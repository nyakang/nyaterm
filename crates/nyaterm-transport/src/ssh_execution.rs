//! SSH command execution, cancellation, and runtime adapters.
pub mod streaming;
pub mod sudo;
use crate::{
    SshClientHandler, SshMultiplexHandle, SshSessionConfig, open_authenticated_ssh_handle,
};
use nyaterm_core::agent_capture::local::LocalCommandShell;
use russh::{ChannelMsg, Disconnect, client};
use std::future::Future;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt as _;

const SSH_EXEC_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshExecTransport {
    SharedConnection,
    DedicatedConnection,
}

impl SshExecTransport {
    pub fn for_session(config: &SshSessionConfig) -> Self {
        if config.is_network_device() {
            Self::DedicatedConnection
        } else {
            Self::SharedConnection
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("SSH exec request was rejected")]
pub struct ExecRequestDenied;

/// Common command execution for services that do not own SSH connections.
#[derive(Clone, Debug)]
pub struct SshExecService {
    config: SshSessionConfig,
    multiplex: Option<SshMultiplexHandle>,
}

impl SshExecService {
    pub fn new(config: SshSessionConfig) -> Self {
        Self {
            config,
            multiplex: None,
        }
    }

    pub fn with_multiplex(
        config: SshSessionConfig,
        multiplex: SshMultiplexHandle,
    ) -> anyhow::Result<Self> {
        multiplex.ensure_matches_config(&config)?;
        Ok(Self {
            config,
            multiplex: Some(multiplex),
        })
    }

    pub fn run_command(
        &self,
        command: impl AsRef<str>,
        timeout: Duration,
    ) -> anyhow::Result<RemoteCommandOutput> {
        run_ssh_command(
            self.config.clone(),
            self.multiplex.clone(),
            command.as_ref().as_bytes().to_vec(),
            timeout,
        )
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_status: Option<u32>,
}

pub fn run_local_command(
    command: impl AsRef<str>,
    cwd: Option<PathBuf>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    run_local_shell_command(program, command.as_ref(), cwd, timeout)
}

/// An independent process must not replay interactive startup arguments or
/// silently change host (for example, from a selected WSL distro to Windows).
pub fn run_local_shell_command(
    program: &str,
    command: &str,
    cwd: Option<PathBuf>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    let mut child = tokio::process::Command::new(program);
    match LocalCommandShell::from_program(program) {
        LocalCommandShell::PowerShell => {
            child.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                command,
            ]);
        }
        LocalCommandShell::Cmd => {
            child.args(["/D", "/C", command]);
        }
        LocalCommandShell::Posix => {
            child.args(["-lc", command]);
        }
        _ => anyhow::bail!("This shell requires inline terminal execution."),
    }
    run_ssh_exec_operation(async move {
        tokio::time::timeout(timeout, async move {
            if let Some(cwd) = cwd.filter(|value| !value.as_os_str().is_empty()) {
                child.current_dir(cwd);
            }
            child.kill_on_drop(true);
            child.stdout(Stdio::piped());
            child.stderr(Stdio::piped());
            let mut child = child
                .spawn()
                .map_err(|error| anyhow::anyhow!("failed to run local command: {error}"))?;
            let stdout_pipe = child
                .stdout
                .take()
                .ok_or_else(|| anyhow::anyhow!("local command stdout unavailable"))?;
            let stderr_pipe = child
                .stderr
                .take()
                .ok_or_else(|| anyhow::anyhow!("local command stderr unavailable"))?;
            let read_stream = |stream: tokio::process::ChildStdout| async move {
                let mut bytes = Vec::new();
                stream
                    .take((SSH_EXEC_OUTPUT_LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|error| {
                        anyhow::anyhow!("failed to read local command output: {error}")
                    })?;
                anyhow::ensure!(
                    bytes.len() <= SSH_EXEC_OUTPUT_LIMIT,
                    "local command output exceeds the 16 MiB per-stream limit"
                );
                Ok::<_, anyhow::Error>(bytes)
            };
            let read_stderr = |stream: tokio::process::ChildStderr| async move {
                let mut bytes = Vec::new();
                stream
                    .take((SSH_EXEC_OUTPUT_LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|error| {
                        anyhow::anyhow!("failed to read local command output: {error}")
                    })?;
                anyhow::ensure!(
                    bytes.len() <= SSH_EXEC_OUTPUT_LIMIT,
                    "local command output exceeds the 16 MiB per-stream limit"
                );
                Ok::<_, anyhow::Error>(bytes)
            };
            let wait = async {
                child
                    .wait()
                    .await
                    .map_err(|error| anyhow::anyhow!("failed to wait for local command: {error}"))
            };
            let (stdout, stderr, status) =
                tokio::try_join!(read_stream(stdout_pipe), read_stderr(stderr_pipe), wait,)?;
            Ok(RemoteCommandOutput {
                stdout: String::from_utf8_lossy(&stdout).into_owned(),
                stderr: String::from_utf8_lossy(&stderr).into_owned(),
                exit_status: status.code().and_then(|code| u32::try_from(code).ok()),
            })
        })
        .await
        .map_err(|_| anyhow::anyhow!("local command timed out"))?
    })
}

pub fn run_ssh_exec_operation<T, F>(operation: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: Future<Output = anyhow::Result<T>> + Send + 'static,
{
    // This runtime is created per operation, so its I/O pool must not scale with CPUs.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("nyaterm-ssh-exec")
        .build()
        .map_err(|error| anyhow::anyhow!("failed to start SSH exec runtime: {error}"))?;
    runtime.block_on(operation)
}

pub async fn exec_ssh_command(
    config: SshSessionConfig,
    command: Vec<u8>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    tokio::time::timeout(timeout, async move {
        config.ensure_shell_available()?;
        let (handle, jump_handles) = open_authenticated_ssh_handle(&config).await?;
        let channel = open_exec_channel_on_handle(&handle, command).await?;
        let output = collect_exec_channel(channel).await?;
        let _ = handle
            .disconnect(Disconnect::ByApplication, "ssh exec completed", "en")
            .await;
        for jump_handle in jump_handles {
            let _ = jump_handle
                .disconnect(Disconnect::ByApplication, "ssh exec completed", "en")
                .await;
        }

        Ok(output)
    })
    .await
    .map_err(|_| anyhow::anyhow!("remote command timed out"))?
}

pub fn run_ssh_command(
    config: SshSessionConfig,
    multiplex: Option<SshMultiplexHandle>,
    command: Vec<u8>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    config.ensure_shell_available()?;
    if let Some(multiplex) = multiplex {
        multiplex.ensure_matches_config(&config)?;
        return multiplex.block_on(exec_ssh_command_with_multiplex(
            config,
            multiplex.clone(),
            command,
            timeout,
        ));
    }
    run_ssh_exec_operation(exec_ssh_command(config, command, timeout))
}

/// Execute a command with a separate stdin payload; secrets never enter argv.
pub fn run_ssh_command_with_input(
    config: SshSessionConfig,
    multiplex: Option<SshMultiplexHandle>,
    command: String,
    input: Option<nyaterm_core::SecretString>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    config.ensure_shell_available()?;
    let attempt = multiplex
        .as_ref()
        .map(|m| &m.inner.attempt)
        .unwrap_or(&config.attempt)
        .clone();
    attempt.ensure_shell_available()?;
    let runtime_owner = multiplex.clone();
    let operation = async move {
        config
            .attempt
            .until_cancelled(tokio::time::timeout(timeout, async {
                let (channel, owned) = if let Some(multiplex) = multiplex.as_ref() {
                    let handle = multiplex.exec_target_handle().await;
                    let handle = handle.lock().await;
                    (
                        open_exec_channel_on_handle(&handle, command.into_bytes()).await?,
                        None,
                    )
                } else {
                    let (handle, jumps) = open_authenticated_ssh_handle(&config).await?;
                    let channel =
                        open_exec_channel_on_handle(&handle, command.into_bytes()).await?;
                    (channel, Some((handle, jumps)))
                };
                if let Some(secret) = input {
                    let bytes = zeroize::Zeroizing::new(
                        format!("{}\n", secret.expose_secret()).into_bytes(),
                    );
                    channel.data(&bytes[..]).await?;
                }
                channel.eof().await?;
                let output = collect_exec_channel(channel).await;
                if let Some((handle, jumps)) = owned {
                    let _ = handle
                        .disconnect(Disconnect::ByApplication, "command completed", "en")
                        .await;
                    for jump in jumps {
                        let _ = jump
                            .disconnect(Disconnect::ByApplication, "command completed", "en")
                            .await;
                    }
                }
                output
            }))
            .await
            .map_err(anyhow::Error::msg)?
            .map_err(|_| anyhow::anyhow!("remote command timed out"))?
    };
    if let Some(multiplex) = runtime_owner.as_ref() {
        multiplex.block_on(operation)
    } else {
        run_ssh_exec_operation(operation)
    }
}

pub async fn exec_ssh_command_with_multiplex(
    config: SshSessionConfig,
    multiplex: SshMultiplexHandle,
    command: Vec<u8>,
    timeout: Duration,
) -> anyhow::Result<RemoteCommandOutput> {
    tokio::time::timeout(timeout, async move {
        config.ensure_shell_available()?;
        multiplex.inner.attempt.ensure_shell_available()?;
        let handle = multiplex.exec_target_handle().await;
        let channel = {
            let handle = handle.lock().await;
            open_exec_channel_on_handle(&handle, command).await?
        };
        collect_exec_channel(channel).await
    })
    .await
    .map_err(|_| anyhow::anyhow!("remote command timed out"))?
}

async fn open_exec_channel_on_handle(
    handle: &client::Handle<SshClientHandler>,
    command: Vec<u8>,
) -> anyhow::Result<russh::Channel<client::Msg>> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|error| anyhow::anyhow!("failed to open exec channel: {error}"))?;
    channel
        .exec(true, command)
        .await
        .map_err(|error| anyhow::anyhow!("failed to execute remote command: {error}"))?;
    Ok(channel)
}

async fn collect_exec_channel(
    mut channel: russh::Channel<client::Msg>,
) -> anyhow::Result<RemoteCommandOutput> {
    let mut stdout = String::new();
    let mut stderr = String::new();
    let mut exit_status = None;
    let mut eof_seen = false;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => {}
            Some(ChannelMsg::Failure) => {
                let _ = channel.close().await;
                return Err(ExecRequestDenied.into());
            }
            Some(ChannelMsg::Data { data }) => {
                ensure_exec_output_capacity(stdout.len(), data.len(), "stdout")?;
                let decoded = String::from_utf8_lossy(&data);
                ensure_exec_output_capacity(stdout.len(), decoded.len(), "stdout")?;
                stdout.push_str(&decoded);
            }
            Some(ChannelMsg::ExtendedData { data, .. }) => {
                ensure_exec_output_capacity(stderr.len(), data.len(), "stderr")?;
                let decoded = String::from_utf8_lossy(&data);
                ensure_exec_output_capacity(stderr.len(), decoded.len(), "stderr")?;
                stderr.push_str(&decoded);
            }
            Some(ChannelMsg::ExitStatus {
                exit_status: status,
            }) => {
                exit_status = Some(status);
            }
            Some(ChannelMsg::Eof) => eof_seen = true,
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
        // EOF alone is not process-exit evidence; exit status can arrive later.
        if eof_seen && exit_status.is_some() {
            break;
        }
    }

    let _ = channel.close().await;
    Ok(RemoteCommandOutput {
        stdout,
        stderr,
        exit_status,
    })
}

fn ensure_exec_output_capacity(
    current: usize,
    incoming: usize,
    stream: &str,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        current.saturating_add(incoming) <= SSH_EXEC_OUTPUT_LIMIT,
        "SSH command {stream} exceeds the 16 MiB per-stream limit"
    );
    Ok(())
}

pub fn ensure_remote_command_success(
    output: RemoteCommandOutput,
    context: &str,
) -> anyhow::Result<RemoteCommandOutput> {
    if matches!(output.exit_status, Some(0) | None) {
        return Ok(output);
    }

    let stderr = output.stderr.trim();
    let stdout = output.stdout.trim();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        "remote command failed"
    };

    anyhow::bail!("{context}: {detail}")
}

#[cfg(test)]
mod tests {
    use super::{SshExecTransport, SshSessionConfig};
    use crate::SshSessionProfile;

    #[test]
    fn network_device_sessions_use_dedicated_plugin_exec_transport() {
        let mut config = SshSessionConfig::default();
        assert_eq!(
            SshExecTransport::for_session(&config),
            SshExecTransport::SharedConnection
        );

        config.profile = SshSessionProfile::NetworkDevice;
        assert_eq!(
            SshExecTransport::for_session(&config),
            SshExecTransport::DedicatedConnection
        );
    }

    #[test]
    fn exec_output_capacity_is_bounded_per_stream() {
        assert!(
            super::ensure_exec_output_capacity(super::SSH_EXEC_OUTPUT_LIMIT, 0, "stdout").is_ok()
        );
        assert!(
            super::ensure_exec_output_capacity(super::SSH_EXEC_OUTPUT_LIMIT - 1, 1, "stderr")
                .is_ok()
        );
        assert!(
            super::ensure_exec_output_capacity(super::SSH_EXEC_OUTPUT_LIMIT, 1, "stdout").is_err()
        );
    }
}
