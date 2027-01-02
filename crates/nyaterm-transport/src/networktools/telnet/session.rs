//! One accepted Telnet connection: negotiate, log in, then bridge a shell.
//!
//! The socket is split once. A writer task owns the write half and serialises
//! every byte, so negotiation replies, prompt echo and shell output cannot
//! interleave mid-sequence. The read half is used by the login prompt first and
//! then handed to the input task.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use nyaterm_core::diagnostics::log_redacted_id;
use nyaterm_core::models::networktools::{DEFAULT_TELNET_COLS, DEFAULT_TELNET_ROWS};

use super::codec::{Decoder, InputNormalizer, Options};
use super::context::{Activity, TelnetContext};
use super::login::{self, Outcome};
use super::pty::{self, PtyCommand};

/// How long a client has to finish the login prompts.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) async fn serve(
    context: Arc<TelnetContext>,
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
) {
    let _ = stream.set_nodelay(true);
    let (mut reader, writer) = tokio::io::split(stream);
    let (out, out_rx) = mpsc::channel::<Vec<u8>>(128);
    let writer_task = tokio::spawn(write_loop(writer, out_rx));

    let mut decoder = Decoder::default();
    let mut options = Options::new(
        context.settings.effective_term(),
        DEFAULT_TELNET_COLS,
        DEFAULT_TELNET_ROWS,
    );
    if !send(&out, &options.initial()).await {
        writer_task.abort();
        return;
    }

    let activity = Activity::new();
    let mut pending = Vec::new();
    if !context.settings.allow_anonymous {
        let login = tokio::time::timeout(
            LOGIN_TIMEOUT,
            login::authenticate(
                &mut reader,
                &mut decoder,
                &mut options,
                &out,
                &context.settings,
            ),
        )
        .await;
        match login {
            Ok(Outcome::Authenticated { pending: rest }) => pending = rest,
            Ok(Outcome::Denied) | Ok(Outcome::Closed) | Err(_) => {
                drop(out);
                let _ = tokio::time::timeout(Duration::from_secs(1), writer_task).await;
                return;
            }
        }
    }

    let size = portable_pty::PtySize {
        rows: options.rows(),
        cols: options.cols(),
        pixel_width: 0,
        pixel_height: 0,
    };
    let term = options.term().to_string();
    let settings = context.settings.clone();
    let directory = context.shell_dir.clone();
    let peer_id = log_redacted_id("telnet_peer", &peer.to_string());
    tracing::info!(
        target: "nyaterm::networktools::telnet",
        peer_id = %peer_id,
        "telnet shell session opened"
    );
    let opened =
        tokio::task::spawn_blocking(move || pty::open(&settings, &directory, &term, size)).await;
    let shell = match opened {
        Ok(Ok(shell)) => shell,
        Ok(Err(error)) => {
            tracing::warn!(
                target: "nyaterm::networktools::telnet",
                peer_id = %peer_id,
                %error,
                "telnet shell could not start"
            );
            let _ = out
                .send(format!("\r\nCannot start the shell: {error}\r\n").into_bytes())
                .await;
            drop(out);
            let _ = tokio::time::timeout(Duration::from_secs(1), writer_task).await;
            return;
        }
        Err(error) => {
            let _ = out
                .send(format!("\r\nCannot start the shell: {error}\r\n").into_bytes())
                .await;
            drop(out);
            let _ = tokio::time::timeout(Duration::from_secs(1), writer_task).await;
            return;
        }
    };

    let (commands_tx, commands_rx) = mpsc::channel::<PtyCommand>(64);
    let input_activity = Arc::clone(&activity);
    let input_out = out.clone();
    let input_commands = commands_tx.clone();
    let scope = context.shutdown.child_token();
    let on_disconnect = scope.clone().drop_guard();
    let input_task = tokio::spawn(async move {
        let _on_disconnect = on_disconnect;
        input_loop(
            reader,
            decoder,
            options,
            input_commands,
            input_out,
            input_activity,
            pending,
        )
        .await;
    });

    pty::serve(
        Arc::clone(&context),
        shell,
        commands_rx,
        commands_tx,
        out.clone(),
        scope,
        activity,
    )
    .await;

    input_task.abort();
    drop(out);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer_task).await;
    tracing::info!(
        target: "nyaterm::networktools::telnet",
        peer_id = %peer_id,
        "telnet shell session closed"
    );
}

async fn write_loop(mut writer: WriteHalf<TcpStream>, mut out: mpsc::Receiver<Vec<u8>>) {
    while let Some(chunk) = out.recv().await {
        if writer.write_all(&chunk).await.is_err() {
            break;
        }
        if writer.flush().await.is_err() {
            break;
        }
    }
    let _ = writer.shutdown().await;
}

#[allow(clippy::too_many_arguments)]
async fn input_loop(
    mut reader: ReadHalf<TcpStream>,
    mut decoder: Decoder,
    mut options: Options,
    commands: mpsc::Sender<PtyCommand>,
    out: mpsc::Sender<Vec<u8>>,
    activity: Arc<Activity>,
    pending: Vec<u8>,
) {
    let mut normalizer = InputNormalizer::default();
    let mut buffer = vec![0u8; 16 * 1024];
    if !pending.is_empty() {
        let bytes = normalizer.normalize(&pending);
        if !bytes.is_empty() && commands.send(PtyCommand::Input(bytes)).await.is_err() {
            return;
        }
    }
    loop {
        let count = match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        activity.touch();
        for frame in decoder.decode(&buffer[..count]) {
            match frame {
                super::codec::Frame::Negotiation { command, option } => {
                    let reply = options.negotiate(command, option);
                    if !reply.is_empty() && out.send(reply).await.is_err() {
                        return;
                    }
                }
                super::codec::Frame::Subnegotiation { option, payload } => {
                    if options.subnegotiate(option, &payload) {
                        let size = portable_pty::PtySize {
                            rows: options.rows(),
                            cols: options.cols(),
                            pixel_width: 0,
                            pixel_height: 0,
                        };
                        if commands.send(PtyCommand::Resize(size)).await.is_err() {
                            return;
                        }
                    }
                }
                super::codec::Frame::Data(bytes) => {
                    let bytes = normalizer.normalize(&bytes);
                    if !bytes.is_empty() && commands.send(PtyCommand::Input(bytes)).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

async fn send(out: &mpsc::Sender<Vec<u8>>, bytes: &[u8]) -> bool {
    out.send(bytes.to_vec()).await.is_ok()
}
