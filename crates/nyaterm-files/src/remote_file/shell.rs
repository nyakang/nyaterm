use crate::remote_file::RemoteFileBackendKind;
use nyaterm_transport::ssh_channel::SshChannelConnection;
use nyaterm_transport::{SshMultiplexHandle, SshSessionConfig};
use russh::ChannelMsg;
use std::time::Duration;

const REMOTE_FILE_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// Shell-backed metadata and preview commands are expected to return small
/// responses. Keep a hard cap even when a remote file changes after its
/// metadata probe, so a command such as `cat` cannot grow the process without
/// bound while the channel remains open.
const REMOTE_FILE_COMMAND_OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

/// The server refused the exec request for this channel.
#[derive(Debug, thiserror::Error)]
#[error("remote server refused the command channel")]
pub(super) struct CommandChannelRefused;

pub(super) mod metadata;
mod transfer;

#[derive(Debug, Default)]
pub(super) struct ShellOutput {
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) exit_status: Option<u32>,
    /// The server answered the exec request with a failure code.
    pub(super) request_refused: bool,
}

#[derive(Clone)]
pub(super) struct ShellRemote {
    config: SshSessionConfig,
    multiplex: Option<SshMultiplexHandle>,
    kind: RemoteFileBackendKind,
}

impl ShellRemote {
    pub(super) fn exec_completion(
        &self,
        command: String,
        limit: usize,
        records: Option<(u8, usize)>,
        control: crate::sftp::SftpTransferControl,
        deadline: std::time::Instant,
    ) -> anyhow::Result<(ShellOutput, bool)> {
        let multiplex = self.multiplex.clone();
        let config = self.config.clone();
        let operation = async move {
            let run = async {
                let owner = SshChannelConnection::connect(&config, multiplex.as_ref()).await?;
                let mut channel = owner.open_session().await?;
                let result = async {
                    channel.exec(true, command.into_bytes()).await?;
                    channel.eof().await?;
                    let mut output = ShellOutput::default();
                    let mut eof = false;
                    let mut complete = true;
                    let mut delimiters = 0usize;
                    loop {
                        let message = control.until_cancelled(channel.wait()).await?;
                        let incoming = match &message {
                            Some(
                                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. },
                            ) => data.len(),
                            _ => 0,
                        };
                        if output
                            .stdout
                            .len()
                            .saturating_add(output.stderr.len())
                            .saturating_add(incoming)
                            > limit
                        {
                            // Retain only the bounded stdout prefix; the parser ignores its final partial record.
                            if let Some(ChannelMsg::Data { data }) = &message {
                                let available =
                                    limit.saturating_sub(output.stdout.len() + output.stderr.len());
                                output
                                    .stdout
                                    .extend_from_slice(&data[..available.min(data.len())]);
                            }
                            complete = false;
                            break;
                        }
                        if let (Some((delimiter, maximum)), Some(ChannelMsg::Data { data })) =
                            (records, &message)
                            && let Some(index) = data.iter().position(|byte| {
                                if *byte == delimiter {
                                    delimiters += 1;
                                }
                                delimiters > maximum
                            })
                        {
                            output.stdout.extend_from_slice(&data[..index]);
                            complete = false;
                            break;
                        }
                        if !apply_channel_message(&mut output, &mut eof, message) {
                            break;
                        }
                    }
                    if output.request_refused {
                        return Err(CommandChannelRefused.into());
                    }
                    Ok((output, complete))
                }
                .await;
                let _ = tokio::time::timeout(Duration::from_millis(200), channel.close()).await;
                let _ = tokio::time::timeout(
                    Duration::from_millis(200),
                    owner.close("directory completion completed"),
                )
                .await;
                result
            };
            tokio::time::timeout(
                deadline.saturating_duration_since(std::time::Instant::now()),
                control.until_cancelled(run),
            )
            .await??
        };
        if let Some(multiplex) = self.multiplex.as_ref() {
            multiplex.block_on(operation)
        } else {
            nyaterm_transport::ssh_execution::run_ssh_exec_operation(operation)
        }
    }

    pub(super) fn new(
        config: SshSessionConfig,
        multiplex: Option<SshMultiplexHandle>,
        kind: RemoteFileBackendKind,
    ) -> Self {
        Self {
            config,
            multiplex,
            kind,
        }
    }

    pub(super) fn probe(&self) -> anyhow::Result<()> {
        let command = match self.kind {
            RemoteFileBackendKind::ScpEnhanced => concat!(
                "command -v sh && command -v find && command -v stat && ",
                "command -v tar && command -v cat && command -v mkdir && ",
                "command -v rm && command -v mv && command -v dd"
            ),
            RemoteFileBackendKind::ScpNormal => {
                "command -v ls && command -v cat && command -v mkdir && command -v rm && command -v mv && command -v dd"
            }
            RemoteFileBackendKind::Sftp => anyhow::bail!("invalid shell backend probe"),
        };
        self.exec_ok(command, None)?;
        if self.kind == RemoteFileBackendKind::ScpEnhanced {
            let find = self.exec_ok("LC_ALL=C find . -maxdepth 0 -printf 'x\\0y'", None)?;
            if !find.starts_with(b"x\0y") {
                anyhow::bail!("enhanced SCP requires GNU find -printf with NUL output");
            }
            let stat = self.exec_ok("LC_ALL=C stat --printf 'x\\0y' .", None)?;
            if !stat.starts_with(b"x\0y") {
                anyhow::bail!("enhanced SCP requires GNU stat --printf with NUL output");
            }
        }
        Ok(())
    }

    pub(super) fn kind(&self) -> RemoteFileBackendKind {
        self.kind
    }

    pub(super) fn exec_ok(
        &self,
        command: impl Into<String>,
        stdin: Option<Vec<u8>>,
    ) -> anyhow::Result<Vec<u8>> {
        let output = self.exec(command, stdin)?;
        if output.exit_status != Some(0) {
            let reason = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!(
                "remote file operation failed with status {}: {}",
                output.exit_status.unwrap_or(255),
                reason.trim()
            );
        }
        Ok(output.stdout)
    }

    pub(super) fn exec(
        &self,
        command: impl Into<String>,
        stdin: Option<Vec<u8>>,
    ) -> anyhow::Result<ShellOutput> {
        let command = command.into().into_bytes();
        let multiplex = self.multiplex.clone();
        let config = self.config.clone();
        let operation = async move {
            tokio::time::timeout(REMOTE_FILE_COMMAND_TIMEOUT, async move {
                let owner = SshChannelConnection::connect(&config, multiplex.as_ref()).await?;
                let mut channel = owner.open_session().await?;
                channel.exec(true, command).await?;
                let output = send_stdin_and_collect(&mut channel, stdin.as_deref()).await;
                let _ = owner.close("remote file operation completed").await;
                output
            })
            .await
            .map_err(|_| anyhow::anyhow!("remote file operation timed out"))?
        };
        if let Some(multiplex) = self.multiplex.as_ref() {
            multiplex.block_on(operation)
        } else {
            nyaterm_transport::ssh_execution::run_ssh_exec_operation(operation)
        }
    }
}

async fn send_stdin_and_collect(
    channel: &mut russh::Channel<russh::client::Msg>,
    stdin: Option<&[u8]>,
) -> anyhow::Result<ShellOutput> {
    if let Some(stdin) = stdin {
        channel.data(stdin).await?;
    }
    channel.eof().await?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_status = None;
    let mut eof_received = false;
    let mut request_refused = false;
    loop {
        let message = channel.wait().await;
        let incoming = match &message {
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => data.len(),
            _ => 0,
        };
        if stdout
            .len()
            .saturating_add(stderr.len())
            .saturating_add(incoming)
            > REMOTE_FILE_COMMAND_OUTPUT_LIMIT
        {
            anyhow::bail!("remote file command output exceeds the 32 MiB limit");
        }
        let mut output = ShellOutput {
            stdout,
            stderr,
            exit_status,
            request_refused,
        };
        let keep_collecting = apply_channel_message(&mut output, &mut eof_received, message);
        stdout = output.stdout;
        stderr = output.stderr;
        exit_status = output.exit_status;
        request_refused = output.request_refused;
        if !keep_collecting {
            break;
        }
    }
    let _ = channel.close().await;
    if request_refused {
        // A refusal is a final answer; the channel is never reused.
        return Err(CommandChannelRefused.into());
    }
    Ok(ShellOutput {
        stdout,
        stderr,
        exit_status,
        request_refused,
    })
}

fn apply_channel_message(
    output: &mut ShellOutput,
    eof_received: &mut bool,
    message: Option<ChannelMsg>,
) -> bool {
    match message {
        Some(ChannelMsg::Data { data }) => output.stdout.extend_from_slice(&data),
        Some(ChannelMsg::ExtendedData { data, ext: 1 }) => output.stderr.extend_from_slice(&data),
        Some(ChannelMsg::ExitStatus { exit_status }) => {
            output.exit_status = Some(exit_status);
            if *eof_received {
                return false;
            }
        }
        // RFC 4254 permits exit-status after EOF. Some servers use exactly
        // that order, so EOF only closes the data stream, not the channel.
        Some(ChannelMsg::Eof) => {
            *eof_received = true;
            if output.exit_status.is_some() {
                return false;
            }
        }
        // A refusal answers the exec request itself. Servers that do not offer a
        // command channel keep the session alive afterwards, so waiting for EOF
        // would block until the operation deadline.
        Some(ChannelMsg::Failure) => {
            output.request_refused = true;
            return false;
        }
        Some(ChannelMsg::Close) | None => return false,
        Some(_) => {}
    }
    true
}

pub(super) fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        "''".to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(super) fn shell_quote_path(path: &str) -> String {
    // BSD chmod does not accept GNU's post-mode `--`. Protect relative
    // filenames from option parsing without relying on an option terminator.
    if path.starts_with('-') {
        shell_quote(&format!("./{path}"))
    } else {
        shell_quote(path)
    }
}

/// Check the referent immediately before reading; never stream directories or
/// special files merely because a prior metadata query described a regular file.
pub(super) fn download_command(path: &str, size: Option<u64>) -> String {
    let path = shell_quote_path(path);
    let Some(size) = size else {
        return format!("test -f {path} && cat {path}");
    };
    // Limit the remote read itself so an active log cannot extend the transfer
    // indefinitely. Both POSIX dd calls share one open file and its offset;
    // neither GNU head -c nor GNU dd byte-count flags are required.
    let blocks = size / 65536;
    let remainder = size % 65536;
    let read = match (blocks, remainder) {
        (0, 0) => "dd bs=1 count=0".to_string(),
        (0, remainder) => format!("dd bs={remainder} count=1"),
        (blocks, 0) => format!("dd bs=65536 count={blocks}"),
        (blocks, remainder) => {
            format!("dd bs=65536 count={blocks} && dd bs={remainder} count=1")
        }
    };
    format!("test -f {path} && {{ {read}; }} < {path}")
}

#[cfg(test)]
mod tests {
    use super::{ShellOutput, apply_channel_message, shell_quote, shell_quote_path};
    use russh::ChannelMsg;

    #[test]
    fn quotes_posix_shell_paths() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn protects_leading_dash_paths_without_changing_other_paths() {
        assert_eq!(shell_quote_path("-a'b [*]"), "'./-a'\\''b [*]'");
        assert_eq!(shell_quote_path("--"), "'./--'");
        assert_eq!(shell_quote_path("/tmp/-file"), "'/tmp/-file'");
        assert_eq!(shell_quote_path("dir/-file"), "'dir/-file'");
        assert_eq!(shell_quote_path(""), "''");
    }

    #[test]
    fn keeps_collecting_exit_status_after_eof() {
        let mut output = ShellOutput::default();
        let mut eof_received = false;

        assert!(apply_channel_message(
            &mut output,
            &mut eof_received,
            Some(ChannelMsg::Eof)
        ));
        assert!(!apply_channel_message(
            &mut output,
            &mut eof_received,
            Some(ChannelMsg::ExitStatus { exit_status: 0 })
        ));
        assert_eq!(output.exit_status, Some(0));
    }
}
