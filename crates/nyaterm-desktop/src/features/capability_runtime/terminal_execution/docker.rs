//! The original command remains the only text in command history and audit.
//! Generated relay commands only cross the selected execution boundary.
use anyhow::{Result, anyhow, ensure};
use nyaterm_core::docker_command::{PullCommand, UNSUPPORTED, classify, needs_sudo_approval};
use nyaterm_remote_ops::remote_process::SshProcessService;
use nyaterm_transport::ssh_execution::{
    RemoteCommandOutput,
    streaming::{SshExecEvent, SshExecFailureStage, stream_ssh_command},
};
use nyaterm_transport::{DockerShellEndpoint, SshMultiplexHandle, SshSessionConfig};
use std::borrow::Cow;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const UNAVAILABLE: &str =
    "Docker Relay unavailable for this SSH job. No direct pull was attempted.";

enum Plan<'a> {
    Native(Cow<'a, str>),
    Relay,
}

fn plan<'a>(command: &'a str, config: &SshSessionConfig) -> Result<Plan<'a>, &'static str> {
    if command.contains("__nyaterm_agent_pull") || command.contains("__nyaterm_relay_cli") {
        return Err(UNSUPPORTED);
    }
    let Some(kind) = classify(command) else {
        return Ok(Plan::Native(Cow::Borrowed(command)));
    };
    let enabled = config
        .docker_relay
        .as_ref()
        .is_some_and(|binding| (binding.enabled)());
    if kind == PullCommand::UnsupportedSudo || (kind == PullCommand::Unsupported && enabled) {
        return Err(UNSUPPORTED);
    }
    if enabled {
        return Ok(Plan::Relay);
    }
    if kind == PullCommand::Sudo {
        // Never turn a password challenge into Agent/MCP terminal input.
        let args = command
            .split_ascii_whitespace()
            .skip_while(|arg| *arg != "docker")
            .collect::<Vec<_>>()
            .join(" ");
        return Ok(Plan::Native(Cow::Owned(format!("sudo -n {args}"))));
    }
    Ok(Plan::Native(Cow::Borrowed(command)))
}

pub(super) fn foreground<'a>(
    command: &'a str,
    config: Option<&SshSessionConfig>,
    posix: bool,
) -> Result<Cow<'a, str>, &'static str> {
    let Some(config) = config else {
        return Ok(Cow::Borrowed(command));
    };
    if !posix && needs_sudo_approval(command) {
        return Err(UNAVAILABLE);
    }
    match plan(command, config)? {
        Plan::Native(cmd) => Ok(cmd),
        Plan::Relay if posix => Ok(Cow::Owned(format!(
            "__nyaterm_agent_pull {}",
            command.trim()
        ))),
        Plan::Relay => Err(UNAVAILABLE),
    }
}

struct RelayExec {
    command: String,
    ssh: SshMultiplexHandle,
    _endpoint: DockerShellEndpoint,
}

fn prepare(
    mut config: SshSessionConfig,
    ssh: Option<SshMultiplexHandle>,
    command: &str,
    timeout: Duration,
) -> Result<RelayExec> {
    use nyaterm_transport::session_notice::DockerRelayStatus as Status;
    let started = Instant::now();
    let binding = config
        .docker_relay
        .take()
        .ok_or_else(|| anyhow!(UNAVAILABLE))?;
    ensure!((binding.enabled)(), UNAVAILABLE);
    let ssh = match ssh {
        Some(handle) => handle,
        None => nyaterm_transport::open_ssh_multiplex_handle(config.clone())?,
    };
    ssh.ensure_matches_config(&config)?;
    let endpoint =
        (binding.attach)(config, Some(ssh.clone()))?.ok_or_else(|| anyhow!(UNAVAILABLE))?;
    ensure!(endpoint.initially_enabled, UNAVAILABLE);
    let mut status = endpoint.status.clone();
    ssh.block_on(async move {
        let ready = tokio::time::timeout(
            timeout.saturating_sub(started.elapsed()),
            status.wait_for(|value| !matches!(value, Status::Starting | Status::Pending)),
        )
        .await??;
        ensure!(*ready == Status::Ready, UNAVAILABLE);
        Ok(())
    })?;
    ensure!((binding.enabled)(), UNAVAILABLE);
    Ok(RelayExec {
        command: endpoint.automation_command(command)?,
        ssh,
        _endpoint: endpoint,
    })
}

pub(super) fn run(
    config: SshSessionConfig,
    ssh: Option<SshMultiplexHandle>,
    command: &str,
    timeout: Duration,
    cancel: CancellationToken,
) -> Result<RemoteCommandOutput> {
    let start = Instant::now();
    match plan(command, &config).map_err(|msg| anyhow!(msg))? {
        Plan::Native(cmd) => SshProcessService::new(config).run_command(cmd, timeout),
        Plan::Relay => {
            let job =
                prepare(config.clone(), ssh, command, timeout).map_err(|_| anyhow!(UNAVAILABLE))?;
            let remaining = timeout.saturating_sub(start.elapsed());
            ensure!(!remaining.is_zero(), "Docker Relay setup timed out");
            ensure!(!cancel.is_cancelled(), "Command was cancelled.");
            let handle = job.ssh.clone();
            handle.block_on(async move {
                let (tx, rx) = mpsc::channel(64);
                let execute = stream_ssh_command(
                    config,
                    Some(job.ssh),
                    job.command.into_bytes(),
                    remaining,
                    cancel,
                    tx,
                );
                let (_, result) = tokio::join!(execute, collect_output(rx));
                drop(job._endpoint);
                result
            })
        }
    }
}

// Legacy callers expect one result. A closed stream alone cannot prove success.
async fn collect_output(mut rx: mpsc::Receiver<SshExecEvent>) -> Result<RemoteCommandOutput> {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut status = None;
    while let Some(event) = rx.recv().await {
        match event {
            SshExecEvent::Output {
                data,
                stderr: is_err,
            } => {
                ensure!(
                    stdout.len() + stderr.len() + data.len() <= 4 * 1024 * 1024,
                    "Docker output limit exceeded"
                );
                if is_err {
                    stderr.extend(data)
                } else {
                    stdout.extend(data)
                }
            }
            SshExecEvent::ExitStatus(code) => status = Some(code),
            SshExecEvent::Finished {
                confirmed: true,
                interrupted: false,
            } if status.is_some() => {
                return Ok(RemoteCommandOutput {
                    stdout: String::from_utf8_lossy(&stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&stderr).into_owned(),
                    exit_status: status,
                });
            }
            SshExecEvent::TimedOut => anyhow::bail!("Docker command timed out"),
            SshExecEvent::CancelledBeforeStart | SshExecEvent::InterruptSent => {
                anyhow::bail!("Command was cancelled.")
            }
            SshExecEvent::OutputDropped { .. } => {
                anyhow::bail!("Docker command output was truncated")
            }
            SshExecEvent::Started | SshExecEvent::Closed | SshExecEvent::Eof => {}
            _ => break,
        }
    }
    anyhow::bail!("Docker command completion was not confirmed")
}

pub(super) async fn stream(
    config: SshSessionConfig,
    ssh: Option<SshMultiplexHandle>,
    command: String,
    timeout: Duration,
    interrupt: CancellationToken,
    events: mpsc::Sender<SshExecEvent>,
) {
    let begin = Instant::now();
    let failed = || SshExecEvent::FailedBeforeStart {
        stage: SshExecFailureStage::ExecRequest,
    };
    let plan = plan(&command, &config);
    match plan {
        Ok(Plan::Native(cmd)) => {
            stream_ssh_command(
                config,
                ssh,
                cmd.into_owned().into_bytes(),
                timeout,
                interrupt,
                events,
            )
            .await
        }
        Err(_) => {
            let _ = events.send(failed()).await;
        }
        Ok(Plan::Relay) => {
            if interrupt.is_cancelled() || timeout.is_zero() || events.is_closed() {
                let _ = events
                    .send(if timeout.is_zero() {
                        SshExecEvent::TimedOut
                    } else {
                        SshExecEvent::CancelledBeforeStart
                    })
                    .await;
                return;
            }
            let snapshot = config.clone();
            let setup =
                tokio::task::spawn_blocking(move || prepare(snapshot, ssh, &command, timeout));
            let job = tokio::select! {
                biased;
                _=events.closed()=>return,
                _=interrupt.cancelled()=>{let _=events.send(SshExecEvent::CancelledBeforeStart).await;return;}
                result=tokio::time::timeout(timeout,setup)=>match result{
                    Ok(Ok(Ok(job)))=>job,
                    Err(_)=>{let _=events.send(SshExecEvent::TimedOut).await;return;}
                    _=>{let _=events.send(failed()).await;return;}
                }
            };
            stream_ssh_command(
                config,
                Some(job.ssh),
                job.command.into_bytes(),
                timeout.saturating_sub(begin.elapsed()),
                interrupt,
                events,
            )
            .await;
            drop(job._endpoint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{foreground, stream};
    use nyaterm_transport::{
        DockerRelayBinding, SshSessionConfig, ssh_execution::streaming::SshExecEvent,
    };
    use std::{sync::Arc, time::Duration};
    use tokio_util::sync::CancellationToken;

    fn config(enabled: bool) -> SshSessionConfig {
        SshSessionConfig {
            docker_relay: Some(DockerRelayBinding {
                enabled: Arc::new(move || enabled),
                attach: Arc::new(|_, _| panic!("unexpected setup")),
            }),
            ..Default::default()
        }
    }
    #[test]
    fn docker_relay_foreground_respects_policy_and_never_prompts() {
        let on = config(true);
        let off = config(false);
        let cmd = "sudo docker pull alpine";
        assert_eq!(
            foreground(cmd, Some(&on), true).unwrap(),
            "__nyaterm_agent_pull sudo docker pull alpine"
        );
        assert_eq!(
            foreground(cmd, Some(&off), true).unwrap(),
            "sudo -n docker pull alpine"
        );
        for cfg in [&on, &off] {
            for text in [
                "git -C /srv/docker pull",
                "grep pull docker.log",
                "echo 'sudo docker pull alpine'",
            ] {
                assert_eq!(foreground(text, Some(cfg), true).unwrap(), text);
            }
            assert!(foreground(cmd, Some(cfg), false).is_err());
            assert!(foreground("sudo -S docker pull alpine", Some(cfg), true).is_err());
            assert_eq!(
                foreground("docker ps", Some(cfg), true).unwrap(),
                "docker ps"
            );
        }
        assert!(foreground("__nyaterm_relay_cli docker pull alpine", Some(&on), true).is_err());
        assert!(foreground("docker pull $VAR", Some(&on), true).is_err());
        assert_eq!(
            foreground("docker pull alpine", Some(&off), true).unwrap(),
            "docker pull alpine"
        );
    }
    #[test]
    fn docker_relay_requires_exit_evidence() {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                for confirmed in [false, true] {
                    let (tx, rx) = tokio::sync::mpsc::channel(4);
                    tx.send(SshExecEvent::Output {
                        data: b"denied".to_vec(),
                        stderr: true,
                    })
                    .await
                    .unwrap();
                    if confirmed {
                        tx.send(SshExecEvent::ExitStatus(7)).await.unwrap();
                    }
                    tx.send(SshExecEvent::Finished {
                        confirmed,
                        interrupted: false,
                    })
                    .await
                    .unwrap();
                    drop(tx);
                    let result = super::collect_output(rx).await;
                    if confirmed {
                        let result = result.unwrap();
                        assert_eq!(result.stderr, "denied");
                        assert_eq!(result.exit_status, Some(7));
                    } else {
                        assert!(result.is_err());
                    }
                }
            });
    }

    #[test]
    fn docker_relay_rejects_before_dial() {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(async {
                for (cmd, cancelled) in [("docker pull x; id", false), ("docker pull x", true)] {
                    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
                    let token = CancellationToken::new();
                    if cancelled {
                        token.cancel();
                    }
                    stream(
                        config(true),
                        None,
                        cmd.into(),
                        Duration::from_secs(1),
                        token,
                        tx,
                    )
                    .await;
                    assert!(matches!(
                        (cancelled, rx.recv().await),
                        (true, Some(SshExecEvent::CancelledBeforeStart))
                            | (false, Some(SshExecEvent::FailedBeforeStart { .. }))
                    ));
                }
            });
    }
}
