//! Interactive shell sessions bridged onto a local pseudo terminal.
//!
//! The PTY, its child process and every blocking read/write live on owned
//! threads, so no terminal I/O ever runs on the async runtime. The async task
//! only moves bytes between the SSH channel stream and those threads, and owns
//! the child killer so a disconnect can always reclaim the process.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use portable_pty::{CancellableWriter, Child, MasterPty, PtySize, WriteCancellation};
use russh::server::{Handle, Msg};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{mpsc, oneshot, watch};

use super::context::SshContext;

/// Everything the client asked for before requesting a shell.
pub(super) struct PtyRequest {
    pub(super) term: String,
    pub(super) size: PtySize,
}

impl Default for PtyRequest {
    fn default() -> Self {
        Self {
            term: String::new(),
            size: PtySize::default(),
        }
    }
}

/// Commands the handler and the channel reader send to the PTY writer thread.
#[derive(Debug)]
pub(super) enum PtyCommand {
    Input(Vec<u8>),
    Resize(PtySize),
}

struct OpenedShell {
    master: Box<dyn MasterPty + Send>,
    reader: Box<dyn std::io::Read + Send>,
    writer: CancellableWriter,
    cancellation: WriteCancellation,
    child: Box<dyn Child + Send + Sync>,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn serve(
    context: Arc<SshContext>,
    _peer: String,
    channel: ChannelId,
    opened: Channel<Msg>,
    handle: Handle,
    request: PtyRequest,
    commands: mpsc::Sender<PtyCommand>,
    mut command_queue: mpsc::Receiver<PtyCommand>,
    mut scope: watch::Receiver<bool>,
) {
    let term = if request.term.trim().is_empty() {
        context.settings.effective_term().to_string()
    } else {
        request.term.clone()
    };
    let program = context.settings.shell_program.trim().to_string();
    let directory = context.shell_dir.clone();
    let size = request.size;

    let launched =
        tokio::task::spawn_blocking(move || open_shell(&program, &directory, &term, size))
            .await
            .unwrap_or_else(|error| Err(format!("shell task failed: {error}")));
    let shell = match launched {
        Ok(shell) => shell,
        Err(error) => {
            let _ = handle
                .extended_data(channel, 1, format!("{error}\r\n").into_bytes())
                .await;
            let _ = handle.exit_status_request(channel, 1).await;
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
            return;
        }
    };

    let mut killer = shell.child.clone_killer();
    let (exit_tx, mut exit_rx) = oneshot::channel::<u32>();
    let wait = std::thread::Builder::new()
        .name("nyaterm-networktools-ssh-wait".to_string())
        .spawn(move || {
            let mut child = shell.child;
            let code = child.wait().map(|status| status.exit_code()).unwrap_or(1);
            let _ = exit_tx.send(code);
        });
    if wait.is_err() {
        let _ = killer.kill();
        return;
    }

    // The writer thread owns the master handle so a resize takes effect on the
    // live terminal instead of a clone that nothing reads from.
    let writer_thread = {
        let master = shell.master;
        let mut writer = shell.writer;
        std::thread::Builder::new()
            .name("nyaterm-networktools-ssh-pty".to_string())
            .spawn(move || {
                while let Some(command) = command_queue.blocking_recv() {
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
    let read_thread = std::thread::Builder::new()
        .name("nyaterm-networktools-ssh-read".to_string())
        .spawn(move || {
            let mut reader = shell.reader;
            let mut buffer = vec![0u8; 32 * 1024];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if output_tx.blocking_send(buffer[..count].to_vec()).is_err() {
                            break;
                        }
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

    let stream = opened.into_stream();
    let (mut channel_reader, mut channel_writer) = tokio::io::split(stream);
    let input_commands = commands.clone();
    let input_task = tokio::spawn(async move {
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            match channel_reader.read(&mut buffer).await {
                Ok(0) => break,
                Ok(count) => {
                    if input_commands
                        .send(PtyCommand::Input(buffer[..count].to_vec()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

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
                    if channel_writer.write_all(&chunk).await.is_err() {
                        let _ = killer.kill();
                        break;
                    }
                }
                None => break,
            },
        }
    }

    if let Some(code) = exit_code {
        // Drain what the shell wrote before it exited, without letting a wedged
        // reader hold the channel open.
        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        loop {
            match tokio::time::timeout_at(deadline, output_rx.recv()).await {
                Ok(Some(chunk)) => {
                    if channel_writer.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
        let _ = channel_writer.flush().await;
        let _ = handle.exit_status_request(channel, code).await;
        let _ = handle.eof(channel).await;
        let _ = handle.close(channel).await;
    }

    input_task.abort();
    drop(commands);
    // Unblock a writer that is still waiting on a full PTY input buffer.
    cancellation.cancel();
}

fn open_shell(
    program: &str,
    directory: &Path,
    term: &str,
    size: PtySize,
) -> Result<OpenedShell, String> {
    let pty_system = portable_pty::native_pty_system();
    let pair = pty_system
        .openpty(size)
        .map_err(|error| format!("cannot open a pseudo terminal: {error}"))?;
    let command = shell_command(program, directory, term, size);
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

fn shell_command(
    program: &str,
    directory: &Path,
    term: &str,
    size: PtySize,
) -> portable_pty::CommandBuilder {
    let config = crate::LocalSessionConfig {
        post_login: None,
        name: "nyaterm-ssh".to_string(),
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
