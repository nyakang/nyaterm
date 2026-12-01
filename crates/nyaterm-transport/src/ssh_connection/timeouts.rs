use std::future::Future;
use std::time::Duration;

use crate::session_config::SshSessionConfig;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const PROXY_COMMAND_TIMEOUT: Duration = Duration::from_secs(180);

fn uses_proxy_command(config: &SshSessionConfig) -> bool {
    config.proxy_jump.is_none()
        && config
            .proxy
            .as_ref()
            .is_some_and(|proxy| proxy.protocol == "proxycommand")
}

pub(crate) async fn connect_with_timeout<T>(
    config: &SshSessionConfig,
    operation: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    let proxy_command = uses_proxy_command(config);
    let timeout = if proxy_command {
        PROXY_COMMAND_TIMEOUT
    } else {
        CONNECT_TIMEOUT
    };
    tokio::time::timeout(timeout, operation)
        .await
        .map_err(|_| {
            if proxy_command {
                anyhow::anyhow!(
                    "SSH connection via ProxyCommand timed out after 180 seconds; external sign-in may not have completed"
                )
            } else {
                anyhow::anyhow!("SSH connection timed out")
            }
        })?
}

pub(crate) fn tunnel_startup_timeout(mut config: &SshSessionConfig, multiplexed: bool) -> Duration {
    if multiplexed {
        return CONNECT_TIMEOUT;
    }
    // ProxyJump takes precedence over a hop's own proxy. Only the first
    // physical connection can execute a ProxyCommand; later hops use channels.
    while let Some(jump) = config.proxy_jump.as_deref() {
        config = jump;
    }
    if uses_proxy_command(config) {
        CONNECT_TIMEOUT + PROXY_COMMAND_TIMEOUT
    } else {
        CONNECT_TIMEOUT
    }
}

#[cfg(test)]
mod tests;
