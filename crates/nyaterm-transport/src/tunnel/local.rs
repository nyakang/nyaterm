//! Local and SOCKS listeners outlive the SSH connections that serve them.
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use russh::client;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::{interval, sleep, timeout};

use super::{SshTunnelConfig, SshTunnelStatus, StatusPublisher, read_socks5_connect_request};
use crate::connection_attempt::ConnectionAttempt;
use crate::ssh_connection::{
    SshHandleChain, SshLoginFailure, open_authenticated_ssh_handle,
    timeouts::tunnel_startup_timeout,
};
use crate::{SshMultiplexHandle, SshSessionConfig};

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const RETRY_DELAYS: [u64; 8] = [1, 2, 4, 8, 16, 30, 30, 30];

pub(super) enum Connection {
    Owned(SshHandleChain),
    Shared(SshMultiplexHandle),
}

impl Connection {
    pub(super) async fn open(
        config: &SshSessionConfig,
        multiplex: Option<SshMultiplexHandle>,
    ) -> anyhow::Result<Self> {
        match multiplex {
            Some(shared) => Ok(Self::Shared(shared)),
            None => open_authenticated_ssh_handle(config).await.map(Self::Owned),
        }
    }

    fn closed(&self) -> bool {
        match self {
            Self::Owned((target, jumps)) => {
                target.is_closed() || jumps.iter().any(client::Handle::is_closed)
            }
            Self::Shared(shared) => shared.is_closed(),
        }
    }

    async fn channel(
        &self,
        host: String,
        port: u16,
        peer: SocketAddr,
    ) -> Result<russh::Channel<client::Msg>, russh::Error> {
        // Dedicated handles support concurrent opens. Only a borrowed session
        // needs to take the owner's mutex, within the same channel deadline.
        let shared;
        let guard;
        let handle = match self {
            Self::Owned((target, _)) => target,
            Self::Shared(owner) => {
                shared = owner.target_handle();
                guard = shared.lock().await;
                &*guard
            }
        };
        handle
            .channel_open_direct_tcpip(host, port.into(), peer.ip().to_string(), peer.port().into())
            .await
    }

    async fn responsive(&self) -> bool {
        match self {
            Self::Owned((target, _)) => {
                matches!(
                    timeout(Duration::from_secs(3), target.send_ping()).await,
                    Ok(Ok(()))
                ) && !self.closed()
            }
            Self::Shared(_) => !self.closed(),
        }
    }
}

pub(super) async fn run(
    listener: TcpListener,
    config: SshTunnelConfig,
    mut connection: Connection,
    status: &StatusPublisher,
) {
    let target = if config.mode == super::SshTunnelMode::Local {
        config.target_host.zip(config.target_port)
    } else {
        None
    };
    loop {
        let owned = matches!(connection, Connection::Owned(_));
        serve(&listener, Arc::new(connection), &target).await;
        if !owned {
            // The session owner controls authentication and replacement.
            tracing::warn!("Shared SSH tunnel connection closed");
            return;
        }
        status.set(SshTunnelStatus::Retrying);
        tracing::warn!("SSH tunnel connection lost, reconnecting");
        let reconnect = reconnect(&config.ssh_config);
        tokio::pin!(reconnect);
        loop {
            tokio::select! {
                biased;
                result = &mut reconnect => {
                    let Some(next) = result else {
                        tracing::warn!("SSH tunnel recovery failed");
                        return;
                    };
                    connection = next;
                    status.set(SshTunnelStatus::Open);
                    break;
                }
                // Fail fast instead of queuing clients to replay after login.
                result = listener.accept() => {
                    if result.is_err() {
                        sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        }
    }
}

struct CancelDial(ConnectionAttempt);

impl Drop for CancelDial {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

async fn reconnect(config: &SshSessionConfig) -> Option<Connection> {
    for (index, delay) in RETRY_DELAYS.into_iter().enumerate() {
        sleep(Duration::from_secs(delay)).await;
        let mut next = config.clone();
        let cancel = CancelDial(ConnectionAttempt::default());
        next.bind_attempt(cancel.0.clone());
        let deadline = tunnel_startup_timeout(&next, false);
        // Authentication providers may block on a prompt. Keep cancellation
        // and the listener on the supervisor, separate from that task.
        let dial = tokio::spawn(async move { Connection::open(&next, None).await });
        match timeout(deadline, dial).await {
            Ok(Ok(Ok(connection))) => return Some(connection),
            Ok(Ok(Err(error)))
                if error.is::<SshLoginFailure>()
                    || matches!(
                        error.downcast_ref::<russh::Error>(),
                        Some(russh::Error::UnknownKey)
                    ) =>
            {
                tracing::warn!("SSH tunnel login or host key verification failed");
                return None;
            }
            Ok(Ok(Err(_))) if !cancel.0.is_cancelled() => (),
            Ok(_) => return None,
            Err(_) => (),
        }
        tracing::warn!(attempt = index + 1, "SSH tunnel reconnect attempt failed");
    }
    None
}

enum Outcome {
    Done,
    TimedOut,
    Disconnected,
}

async fn serve(
    listener: &TcpListener,
    connection: Arc<Connection>,
    target: &Option<(String, u16)>,
) {
    // Dropping the set aborts all relays for this connection. A stale task
    // cannot signal a failure against the next connection.
    let mut relays = JoinSet::new();
    let mut check = interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = check.tick() => {
                if connection.closed() {
                    return;
                }
            }
            Some(result) = relays.join_next(), if !relays.is_empty() => match result {
                Ok(Outcome::Disconnected) => return,
                Ok(Outcome::TimedOut) => {
                    // A slow destination alone must not tear down healthy streams.
                    if !connection.responsive().await {
                        return;
                    }
                }
                Ok(Outcome::Done) => (),
                Err(_) => tracing::warn!("SSH forwarding task failed"),
            },
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else {
                    sleep(Duration::from_millis(100)).await;
                    continue;
                };
                relays.spawn(forward(stream, peer, connection.clone(), target.clone()));
            }
        }
    }
}

async fn forward(
    mut stream: TcpStream,
    peer: SocketAddr,
    connection: Arc<Connection>,
    target: Option<(String, u16)>,
) -> Outcome {
    let (host, port) = match target {
        Some(target) => target,
        None => match timeout(OPEN_TIMEOUT, read_socks5_connect_request(&mut stream)).await {
            Ok(Ok(target)) => target,
            _ => return Outcome::Done,
        },
    };
    let channel = match timeout(OPEN_TIMEOUT, connection.channel(host, port, peer)).await {
        Ok(Ok(channel)) => channel,
        Ok(Err(russh::Error::ChannelOpenFailure(_))) => {
            tracing::warn!("SSH server rejected forwarding channel");
            return Outcome::Done;
        }
        Ok(Err(_)) => return Outcome::Disconnected,
        Err(_) => {
            tracing::warn!("SSH forwarding channel open timed out");
            return Outcome::TimedOut;
        }
    };
    if let Err(error) = tokio::io::copy_bidirectional(&mut stream, &mut channel.into_stream()).await
    {
        tracing::debug!(kind = ?error.kind(), "SSH forwarding stream ended with an I/O error");
    }
    Outcome::Done
}
