//! Interactive shell bridged onto a local pseudo terminal.
//!
//! Every blocking piece of terminal I/O owns a thread: the child wait, the
//! master writer that also applies resizes, and the reader. The async task only
//! shuttles bytes between those threads and the Telnet socket, and it always
//! holds the child killer so a disconnect can reclaim the process.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nyaterm_core::models::networktools::TelnetSettings;
use portable_pty::{CancellableWriter, Child, MasterPty, PtySize, WriteCancellation};
use tokio::sync::{mpsc, oneshot, watch};

use super::codec;
use super::context::{Activity, TelnetContext};

/// Commands the socket reader sends to the thread that owns the master.
pub(super) enum PtyCommand {
    Input(Vec<u8>),
    Resize(PtySize),
}

pub(super) struct OpenedShell {
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn std::io::Read + Send>,
    writer: CancellableWriter,
    cancellation: WriteCancellation,
    child: Box<dyn Child + Send + Sync>,
}

/// How long shell output may still be drained after the child exits.
const DRAIN: Duration = Duration::from_millis(500);

pub(super) fn open(
    settings: &TelnetSettings,
    directory: &Path,
    term: &str,
    size: PtySize,
) -> Result<OpenedShell, String> {
    let pty_system = portable_pty::native_pty_system();
    let pair = pty_system
        .openpty(size)
        .map_err(|error| format!("cannot open a pseudo terminal: {error}"))?;
    let command = shell_command(settings, directory, term, size);
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| format!("cannot start the shell: {error}"))?;
    // Dropping the slave is what lets the reader observe the shell exiting.
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| format!("cannot read the pseudo terminal: {error}"))?;
    let (writer, cancellation) = pair
        .master
        .take_cancellable_writer()
        .map_err(|error| format!("cannot write to the pseudo terminal: {error}"))?;
    Ok(OpenedShell {
        master: pair.master,
        reader,
        writer,
        cancellation,
        child,
    })
}

/// Drive one shell until it exits, the client leaves or the listener stops.
///
/// Returns after the writer thread was released; the caller then flushes the
/// socket writer and closes the connection.
pub(super) async fn serve(
    context: Arc<TelnetContext>,
    shell: OpenedShell,
    mut commands: mpsc::Receiver<PtyCommand>,
    commands_tx: mpsc::Sender<PtyCommand>,
    out: mpsc::Sender<Vec<u8>>,
    mut scope: watch::Receiver<bool>,
    activity: Arc<Activity>,
) {
    let mut killer = shell.child.clone_killer();
    let (exit_tx, mut exit_rx) = oneshot::channel::<u32>();
    let wait = std::thread::Builder::new()
        .name("nyaterm-networktools-telnet-wait".to_string())
        .spawn(move || {
            let mut child = shell.child;
            let code = child.wait().map(|status| status.exit_code()).unwrap_or(1);
            let _ = exit_tx.send(code);
        });
    if wait.is_err() {
        let _ = killer.kill();
        return;
    }

    // The writer thread owns the master so a resize reaches the live terminal.
    let writer_thread = {
        let master = shell.master;
        let mut writer = shell.writer;
        std::thread::Builder::new()
            .name("nyaterm-networktools-telnet-pty".to_string())
            .spawn(move || {
                while let Some(command) = commands.blocking_recv() {
                    match command {
                        PtyCommand::Input(bytes) => {
                            if writer.write_all(&bytes).is_err() {
                                break;
                            }
                        }
                        PtyCommand::Resize(size) => {
                            let _ = master.resize(size);
                        }
                    }
                }
                let _ = writer.flush();
            })
    };
    if writer_thread.is_err() {
        let _ = killer.kill();
        shell.cancellation.cancel();
        return;
    }

    let cancellation = shell.cancellation;
    let (output_tx, mut output_rx) = mpsc::channel::<Vec<u8>>(64);
    let read_activity = Arc::clone(&activity);
    let read_thread = std::thread::Builder::new()
        .name("nyaterm-networktools-telnet-read".to_string())
        .spawn(move || {
            let mut reader = shell.reader;
            let mut buffer = vec![0u8; 32 * 1024];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        // Escaping here keeps every byte the shell produced,
                        // including a literal 0xFF, intact on the wire.
                        let escaped = codec::escape(&buffer[..count]);
                        if output_tx.blocking_send(escaped).is_err() {
                            break;
                        }
                        read_activity.touch();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
    if read_thread.is_err() {
        let _ = killer.kill();
        cancellation.cancel();
        return;
    }

    let idle_timeout = context.idle_timeout();
    let tick = idle_timeout
        .min(Duration::from_secs(1))
        .max(Duration::from_millis(50));
    let mut ticker = tokio::time::interval(tick);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut shutdown = context.shutdown.subscribe();
    let mut exit_code = None;
    loop {
        tokio::select! {
            biased;
            changed = scope.changed() => {
                if changed.is_err() || *scope.borrow() {
                    let _ = killer.kill();
                    break;
                }
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    let _ = killer.kill();
                    break;
                }
            }
            code = &mut exit_rx => {
                exit_code = code.ok();
                break;
            }
            chunk = output_rx.recv() => match chunk {
                Some(chunk) => {
                    activity.touch();
                    if out.send(chunk).await.is_err() {
                        let _ = killer.kill();
                        break;
                    }
                }
                None => break,
            },
            _ = ticker.tick() => {
                if activity.idle() >= idle_timeout {
                    let _ = out.send(b"\r\nSession timed out.\r\n".to_vec()).await;
                    let _ = killer.kill();
                    break;
                }
            }
        }
    }

    if exit_code.is_some() {
        // Drain what the shell wrote before exiting without letting a wedged
        // reader hold the connection open.
        let deadline = tokio::time::Instant::now() + DRAIN;
        loop {
            match tokio::time::timeout_at(deadline, output_rx.recv()).await {
                Ok(Some(chunk)) => {
                    if out.send(chunk).await.is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    drop(commands_tx);
    drop(out);
    // Unblock a writer still waiting on a full PTY input buffer.
    cancellation.cancel();
}

fn shell_command(
    settings: &TelnetSettings,
    directory: &Path,
    term: &str,
    size: PtySize,
) -> portable_pty::CommandBuilder {
    let program = settings.shell_program.trim();
    let config = crate::LocalSessionConfig {
        post_login: None,
        name: "nyaterm-telnet".to_string(),
        shell_path: (!program.is_empty()).then(|| program.to_string()),
        shell_args: Vec::new(),
        working_dir: Some(directory.to_path_buf()),
        encoding: "utf-8".to_string(),
        cols: size.cols,
        rows: size.rows,
        pixel_width: size.pixel_width,
        pixel_height: size.pixel_height,
    };
    let resolved = crate::local_shell::ResolvedLocalShell::resolve(&config);
    let mut command = resolved.command(Some(directory));
    command.env("TERM", term);
    #[cfg(unix)]
    {
        if let Some(home) = dirs::home_dir() {
            command.env("HOME", home);
        }
        command.env("SHELL", &resolved.program);
    }
    #[cfg(windows)]
    {
        if let Ok(comspec) = std::env::var("COMSPEC") {
            command.env("COMSPEC", comspec);
        }
    }
    command
}
