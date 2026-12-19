//! Plain-text login performed before any pseudo terminal exists.
//!
//! Telnet has no protocol-level authentication, so the listener asks for a
//! username and password over the raw stream. Nothing is allocated on behalf of
//! a session until both were accepted, and a rejected attempt never reaches the
//! shell. The password is not echoed, and the echo state of the username mirrors
//! what a classic Telnet server does.

use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::sync::mpsc;

use nyaterm_core::models::networktools::TelnetSettings;

use super::codec::{Decoder, Frame, Options};

const USERNAME_LIMIT: usize = 128;
const PASSWORD_LIMIT: usize = 128;
const READ_CHUNK: usize = 1024;

const LOGIN_PROMPT: &[u8] = b"\r\nlogin: ";
const INCORRECT: &[u8] = b"\r\nLogin incorrect\r\n";
const FAREWELL: &[u8] = b"\r\nConnection closed.\r\n";

#[derive(Debug)]
pub(super) enum Outcome {
    /// Authentication succeeded; these bytes arrived after the password's line
    /// ending and belong to the shell.
    Authenticated { pending: Vec<u8> },
    /// Too many failed attempts. The caller says goodbye and closes.
    Denied,
    /// The client hung up or interrupted the prompt.
    Closed,
}

/// Ask for credentials and verify them.
///
/// The caller bounds this future with its own login deadline; cancelling it
/// leaves the read half usable because `AsyncReadExt::read` is cancel safe.
pub(super) async fn authenticate<R>(
    reader: &mut R,
    decoder: &mut Decoder,
    options: &mut Options,
    out: &mpsc::Sender<Vec<u8>>,
    settings: &TelnetSettings,
) -> Outcome
where
    R: AsyncRead + Unpin,
{
    if !send(out, LOGIN_PROMPT).await {
        return Outcome::Closed;
    }

    let mut stage_username = true;
    let mut attempts = settings.max_auth_attempts;
    let mut username = String::new();
    let mut buffer: Vec<u8> = Vec::new();
    let mut too_long = false;
    let mut skip_lf = false;
    let mut chunk = vec![0u8; READ_CHUNK];

    loop {
        let count = match reader.read(&mut chunk).await {
            Ok(0) => return Outcome::Closed,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Outcome::Closed,
        };

        let frames = decoder.decode(&chunk[..count]);
        for (index, frame) in frames.iter().enumerate() {
            match frame {
                Frame::Negotiation { command, option } => {
                    let reply = options.negotiate(*command, *option);
                    if !reply.is_empty() && !send(out, &reply).await {
                        return Outcome::Closed;
                    }
                }
                Frame::Subnegotiation { option, payload } => {
                    options.subnegotiate(*option, payload);
                }
                Frame::Data(bytes) => {
                    for (offset, &byte) in bytes.iter().enumerate() {
                        if skip_lf {
                            skip_lf = false;
                            if byte == b'\n' {
                                continue;
                            }
                        }
                        match byte {
                            b'\r' => skip_lf = true,
                            b'\n' => {}
                            3 => {
                                let _ = out.send(FAREWELL.to_vec()).await;
                                return Outcome::Closed;
                            }
                            8 | 127 if stage_username => {
                                if buffer.pop().is_some() && !send(out, b"\x08 \x08").await {
                                    return Outcome::Closed;
                                }
                                continue;
                            }
                            8 | 127 => continue,
                            _ => {
                                let limit = if stage_username {
                                    USERNAME_LIMIT
                                } else {
                                    PASSWORD_LIMIT
                                };
                                if buffer.len() < limit {
                                    buffer.push(byte);
                                    if stage_username
                                        && (0x20..=0x7e).contains(&byte)
                                        && !send(out, &[byte]).await
                                    {
                                        return Outcome::Closed;
                                    }
                                } else {
                                    too_long = true;
                                }
                                continue;
                            }
                        }
                        // A line ending: finish this prompt.
                        let line = if too_long {
                            None
                        } else {
                            Some(String::from_utf8_lossy(&buffer).to_string())
                        };
                        buffer.clear();
                        too_long = false;
                        if stage_username {
                            if let Some(line) = line {
                                username = line;
                                stage_username = false;
                                if !send(out, b"\r\nPassword: ").await {
                                    return Outcome::Closed;
                                }
                            } else if !send(out, INCORRECT).await {
                                return Outcome::Closed;
                            } else if !prompt_again(out).await {
                                return Outcome::Closed;
                            }
                            continue;
                        }
                        let accepted = line.as_ref().is_some_and(|password| {
                            username == settings.username.trim()
                                && settings.verify_password(password)
                        });
                        if accepted {
                            if !send(out, b"\r\n").await {
                                return Outcome::Closed;
                            }
                            let mut pending = bytes[offset + 1..].to_vec();
                            // The line ending itself is not shell input.
                            if pending.first() == Some(&b'\n') {
                                pending.remove(0);
                            }
                            for later in &frames[index + 1..] {
                                if let Frame::Data(bytes) = later {
                                    pending.extend_from_slice(bytes);
                                }
                            }
                            return Outcome::Authenticated { pending };
                        }
                        attempts = attempts.saturating_sub(1);

                        if !send(out, INCORRECT).await {
                            return Outcome::Closed;
                        }
                        if attempts == 0 {
                            return Outcome::Denied;
                        }
                        username.clear();
                        stage_username = true;
                        if !send(out, b"login: ").await {
                            return Outcome::Closed;
                        }
                        continue;
                    }
                }
            }
        }
    }
}

async fn prompt_again(out: &mpsc::Sender<Vec<u8>>) -> bool {
    send(out, b"login: ").await
}

async fn send(out: &mpsc::Sender<Vec<u8>>, bytes: &[u8]) -> bool {
    out.send(bytes.to_vec()).await.is_ok()
}

#[cfg(test)]
mod tests {
    use nyaterm_core::models::networktools::TelnetSettings;
    use tokio::sync::mpsc;

    use super::{Outcome, authenticate};
    use crate::networktools::telnet::codec::{Decoder, Options};

    fn settings() -> TelnetSettings {
        let mut settings = TelnetSettings {
            username: "nyaterm".into(),
            max_auth_attempts: 3,
            ..TelnetSettings::default()
        };
        settings.set_password("fixture-password");
        settings
    }

    async fn run(input: &[u8], settings: &TelnetSettings) -> (Outcome, Vec<u8>) {
        let (mut client, mut server) = tokio::io::duplex(8192);
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);
        // Drain the prompt channel concurrently: echoing a long username fills
        // it, and a blocked producer is exactly what the test guards against.
        let collector = tokio::spawn(async move {
            let mut written: Vec<u8> = Vec::new();
            while let Some(chunk) = out_rx.recv().await {
                written.extend_from_slice(&chunk);
            }
            written
        });
        let task = async move {
            let mut decoder = Decoder::default();
            let mut options = Options::new("xterm-256color", 80, 24);
            authenticate(&mut server, &mut decoder, &mut options, &out_tx, settings).await
        };
        let backlog = input.to_vec();
        let writer = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt as _;
            let _ = client.write_all(&backlog).await;
        });
        let outcome = task.await;
        let _ = writer.await;
        let written = collector.await.unwrap_or_default();
        (outcome, written)
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn a_correct_password_authenticates_and_keeps_trailing_bytes() {
        let settings = settings();
        let (outcome, written) =
            block_on(run(b"nyaterm\r\nfixture-password\r\necho hi\r", &settings));
        let Outcome::Authenticated { pending } = outcome else {
            panic!("expected authentication");
        };
        assert_eq!(pending, b"echo hi\r");
        let text = String::from_utf8_lossy(&written);
        assert!(text.contains("login: "));
        assert!(text.contains("Password: "));
        assert!(
            !text.contains("fixture-password"),
            "the password is never echoed"
        );
    }

    #[test]
    fn a_wrong_password_stops_after_the_attempt_limit() {
        let settings = settings();
        let (outcome, written) = block_on(run(
            b"nyaterm\r\nwrong\r\nnyaterm\r\nwrong\r\nnyaterm\r\nwrong\r\n",
            &settings,
        ));
        assert!(matches!(outcome, Outcome::Denied), "got {outcome:?}");
        let text = String::from_utf8_lossy(&written);
        assert_eq!(text.matches("Login incorrect").count(), 3);
        assert_eq!(text.matches("login: ").count(), 3);
    }

    #[test]
    fn backspace_edits_the_username_and_a_control_c_closes() {
        let settings = settings();
        let (outcome, written) = block_on(run(b"nyaX\x08term\r\nfixture-password\r\n", &settings));
        assert!(matches!(outcome, Outcome::Authenticated { .. }));
        assert!(String::from_utf8_lossy(&written).contains('\u{8}'));

        let (outcome, _) = block_on(run(b"nya\x03", &settings));
        assert!(matches!(outcome, Outcome::Closed));
    }

    #[test]
    fn an_overlong_username_is_rejected_without_echoing_forever() {
        let settings = settings();
        let mut input = vec![b'a'; 300];
        input.extend_from_slice(b"\r\n");
        let (outcome, written) = block_on(run(&input, &settings));
        assert!(matches!(outcome, Outcome::Closed | Outcome::Denied));
        assert!(String::from_utf8_lossy(&written).contains("login: "));
    }
}
