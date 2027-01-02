//! Every SFTP data channel is opened from the operation's immutable access context.
use super::sudo::{SERVER_COMMAND, SftpSudoError, SftpSudoLease};
use super::{
    OpenSftpConnection, OpenSftpSession, SFTP_COMPATIBILITY_CACHE, endpoint_lane, open_sftp_channel,
};
use nyaterm_transport::ssh_channel::SshChannelConnection;
use nyaterm_transport::ssh_execution::sudo::{SudoError, open_sudo_exec};
use nyaterm_transport::{SshMultiplexHandle, SshSessionConfig};
use russh_sftp::client::{Config, SftpSession};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One authenticated connection reused by every dedicated SFTP channel.
///
/// A profile without a session multiplex handle would otherwise dial,
/// authenticate and disconnect once per directory listing, paying a full
/// handshake for every navigation.
#[derive(Clone, Default)]
pub(super) struct DedicatedConnectionCache {
    owner: Arc<Mutex<Option<Arc<SshChannelConnection>>>>,
}

impl DedicatedConnectionCache {
    fn cached(&self) -> Option<Arc<SshChannelConnection>> {
        self.owner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(Arc::clone)
    }

    fn store(&self, owner: &Arc<SshChannelConnection>) {
        *self
            .owner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(owner));
    }

    fn discard(&self, stale: &Arc<SshChannelConnection>) {
        let mut cached = self
            .owner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cached
            .as_ref()
            .is_some_and(|owner| Arc::ptr_eq(owner, stale))
        {
            *cached = None;
        }
    }
}

impl std::fmt::Debug for DedicatedConnectionCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DedicatedConnectionCache")
    }
}

#[derive(Clone)]
pub(super) struct SftpSessionFactory {
    pub(super) config: SshSessionConfig,
    pub(super) multiplex: Option<SshMultiplexHandle>,
    pub(super) sudo: Option<SftpSudoLease>,
    pub(super) dedicated: Option<DedicatedConnectionCache>,
    /// Set by the paths that open several channels to one endpoint on purpose: a
    /// transfer session pool, and a copy inside one endpoint. Every other
    /// request waits for the endpoint's single channel instead.
    parallel_channel: bool,
    /// Set for a service that only exists to carry SFTP over its own dedicated
    /// connection (an SFTP-only session, or the companion connection of a
    /// browser whose SSH connection refuses extra channels).
    keeps_connection: bool,
    /// Identity of the service that owns the channels this factory opens, so a
    /// lane entry left behind can be swept once that service is gone.
    owner: Option<endpoint_lane::LaneOwner>,
}

impl SftpSessionFactory {
    pub(super) fn new(
        config: SshSessionConfig,
        multiplex: Option<SshMultiplexHandle>,
        sudo: Option<SftpSudoLease>,
        dedicated: Option<DedicatedConnectionCache>,
    ) -> Self {
        Self {
            config,
            multiplex,
            sudo,
            dedicated,
            parallel_channel: false,
            keeps_connection: false,
            owner: None,
        }
    }

    /// Name the service that owns the channels this factory opens, and whether
    /// those channels are the only reason their connection stays up.
    pub(super) fn owned_by(
        mut self,
        owner: endpoint_lane::LaneOwner,
        keeps_connection: bool,
    ) -> Self {
        self.owner = Some(owner);
        self.keeps_connection = keeps_connection;
        self
    }

    /// Allow this factory to open a channel while its endpoint's slot is taken.
    pub(super) fn allowing_parallel_channel(mut self) -> Self {
        self.parallel_channel = true;
        self
    }

    /// Whether both factories reach the same device, which is what makes a copy
    /// between them need two channels at once.
    pub(super) fn shares_endpoint_with(&self, other: &Self) -> bool {
        endpoint_lane::EndpointKey::from_config(&self.config)
            == endpoint_lane::EndpointKey::from_config(&other.config)
    }

    /// Take the reusable dedicated connection, dialing once when there is none.
    async fn dedicated_owner(&self) -> anyhow::Result<Option<Arc<SshChannelConnection>>> {
        let Some(cache) = &self.dedicated else {
            return Ok(None);
        };
        if let Some(owner) = cache.cached() {
            return Ok(Some(owner));
        }
        let owner = Arc::new(SshChannelConnection::connect(&self.config, None).await?);
        cache.store(&owner);
        Ok(Some(owner))
    }

    /// Drop a shared connection whose channel could not be opened, so the next
    /// attempt authenticates afresh instead of reusing a dead session.
    fn discard_dedicated_owner(&self, stale: &Arc<SshChannelConnection>) {
        if let Some(cache) = &self.dedicated {
            cache.discard(stale);
        }
    }

    pub(super) async fn open(&self) -> anyhow::Result<OpenSftpSession> {
        let mut config = Config::default();
        if let Some(depth) = self.config.sftp.pipeline_depth {
            config.max_concurrent_reads = depth.clamp(4, 64) as usize;
            config.max_concurrent_writes = depth.clamp(4, 64) as usize;
        }
        self.open_with_config(config).await
    }

    pub(super) async fn open_with_config(
        &self,
        mut config: Config,
    ) -> anyhow::Result<OpenSftpSession> {
        if let Some(lease) = &self.sudo {
            lease.check()?;
        }
        let cache = SFTP_COMPATIBILITY_CACHE
            .try_with(Clone::clone)
            .ok()
            .flatten();
        if let Some(session) = cache
            .as_ref()
            .and_then(|cache| cache.lock().unwrap_or_else(|e| e.into_inner()).clone())
        {
            return Ok(session);
        }
        // Compatibility and sudo channels carry their own gate and options, so
        // only ordinary channels take part in endpoint-level retention.
        let candidate =
            (cache.is_none() && self.sudo.is_none() && !self.config.sftp.compatibility_mode)
                .then(|| endpoint_lane::EndpointKey::from_config(&self.config));
        // Take the endpoint's single SFTP slot before anything is opened. A
        // second consumer waits for that channel instead of immediately asking
        // the server for another subsystem, which is what upset the device.
        let intent = if self.parallel_channel {
            endpoint_lane::SlotIntent::Parallel
        } else {
            endpoint_lane::SlotIntent::Unique
        };
        let mut slot = endpoint_lane::acquire(candidate.as_ref(), intent).await;
        let lane = slot.key();
        if let Some(mut session) = slot.take_channel() {
            // The reused channel keeps the slot: it is in use again, so nothing
            // else may open a second channel on this endpoint meanwhile.
            let endpoint_id = lane.as_ref().map(endpoint_lane::EndpointKey::log_id);
            tracing::debug!(
                stage = "sftp_channel_reuse",
                endpoint_id = endpoint_id.as_deref(),
                "reusing the endpoint's retained SFTP channel"
            );
            session.lane_permit = slot.permit();
            return Ok(session);
        }
        if let Some(key) = lane.as_ref() {
            tracing::debug!(
                stage = "sftp_channel_open",
                endpoint_id = %key.log_id(),
                "opening a new SFTP subsystem"
            );
        }
        config.max_write_packet_len = config.max_packet_len;
        if self.config.sftp.compatibility_mode {
            config.max_concurrent_reads = 1;
            config.max_concurrent_writes = 1;
        }
        let (sftp, connection) = if let Some(lease) = &self.sudo {
            let multiplex = self.multiplex.as_ref().ok_or(SudoError::ExecUnavailable)?;
            anyhow::ensure!(
                multiplex.same_connection(lease.connection()),
                SudoError::ExecUnavailable
            );
            let channel = match open_sudo_exec(
                &self.config,
                multiplex,
                SERVER_COMMAND,
                lease.password()?,
                lease.cancellation(),
            )
            .await
            {
                Ok(channel) => channel,
                Err(error) => {
                    lease.invalidate();
                    return Err(error.into());
                }
            };
            lease.register_channel(channel.completion())?;
            let status = channel.status();
            let cancellation = lease.cancellation();
            let result = tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Err(SudoError::Cancelled.into()),
                result = tokio::time::timeout(Duration::from_secs(30), SftpSession::new_with_config(channel, config)) => result,
            };
            let sftp = match result {
                Ok(Ok(sftp)) => sftp,
                failure => {
                    lease.invalidate();
                    let error = *status.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(error) = error {
                        return Err(error.into());
                    }
                    return match failure {
                        Err(_) => Err(SftpSudoError::InitializationTimeout.into()),
                        Ok(Err(_)) => Err(SftpSudoError::ProtocolInitialization.into()),
                        Ok(Ok(_)) => unreachable!(),
                    };
                }
            };
            (sftp, OpenSftpConnection::Multiplex)
        } else {
            // A deduplicated attempt on a cached connection, then one fresh dial
            // when that connection turns out to be gone.
            let mut attempt = 0;
            loop {
                attempt += 1;
                let shared = self.dedicated_owner().await?;
                let owner = match &shared {
                    Some(owner) => Arc::clone(owner),
                    None => Arc::new(
                        SshChannelConnection::connect(&self.config, self.multiplex.as_ref())
                            .await?,
                    ),
                };
                let channel =
                    match open_sftp_channel(&owner, self.config.sftp.compatibility_mode).await {
                        Ok(channel) => channel,
                        Err(error) => {
                            let Some(owner) = &shared else {
                                return Err(error);
                            };
                            self.discard_dedicated_owner(owner);
                            if attempt >= 2 {
                                return Err(error);
                            }
                            continue;
                        }
                    };
                if channel.request_subsystem(true, "sftp").await.is_err() {
                    drop(channel.into_stream());
                    if let Some(owner) = &shared {
                        self.discard_dedicated_owner(owner);
                    } else {
                        let _ = owner.close("SFTP startup failed").await;
                    }
                    if attempt >= 2 {
                        anyhow::bail!("failed to start SFTP subsystem");
                    }
                    continue;
                }
                let result = tokio::time::timeout(
                    Duration::from_secs(30),
                    SftpSession::new_with_config(channel.into_stream(), config),
                )
                .await;
                let sftp = match result {
                    Ok(Ok(sftp)) => sftp,
                    failure => {
                        if let Some(owner) = &shared {
                            self.discard_dedicated_owner(owner);
                        } else {
                            let _ = owner.close("SFTP initialization failed").await;
                        }
                        return match failure {
                            Err(_) => Err(anyhow::anyhow!("SFTP initialization timed out")),
                            Ok(Err(error)) => Err(error.into()),
                            Ok(Ok(_)) => unreachable!(),
                        };
                    }
                };
                let connection = match (&shared, self.multiplex.is_some()) {
                    (Some(owner), _) => OpenSftpConnection::Shared(Arc::clone(owner)),
                    (None, true) => OpenSftpConnection::Multiplex,
                    (None, false) => OpenSftpConnection::Dedicated(owner),
                };
                break (sftp, connection);
            }
        };
        let session = OpenSftpSession {
            sftp: Arc::new(sftp),
            connection: Arc::new(Mutex::new(Some(connection))),
            persistent: cache.is_some(),
            lane: lane.clone(),
            lane_handle: self.multiplex.clone(),
            lane_permit: slot.permit(),
            keeps_connection: self.keeps_connection
                || (self.multiplex.is_some()
                    && self.config.runtime_mode
                        == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp),
            owner: self.owner.clone(),
        };
        if let Some(lease) = &self.sudo {
            lease.register(&session.sftp)?;
        }
        if let Some(cache) = cache {
            *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(session.clone());
        }
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SftpService, close_sftp_session, run_sftp_operation};
    use nyaterm_transport::{SshHostKey, SshHostKeyDecision, SshHostKeyVerifier, SshSessionConfig};
    use russh::keys::PrivateKey;
    use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
    use russh::server::{Auth, ChannelOpenHandle, Handler, Msg, Session, run_stream};
    use russh::{Channel, ChannelId};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct AcceptKey;

    impl SshHostKeyVerifier for AcceptKey {
        fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
            Ok(SshHostKeyDecision::Accept)
        }
    }

    /// Accepts everything a file session needs and answers the SFTP version
    /// exchange, without implementing any file operation.
    struct Peer;

    impl Handler for Peer {
        type Error = russh::Error;

        async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            channel: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            if name == "sftp" {
                session.channel_success(channel)?;
            } else {
                session.channel_failure(channel)?;
            }
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            _: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            // SFTP version 3, so the client considers the session initialized.
            session.data(channel, vec![0, 0, 0, 5, 2, 0, 0, 0, 3])?;
            Ok(())
        }
    }

    /// Every directory in a profile without a multiplex handle opens a channel,
    /// so the service must keep one authenticated connection instead of dialing
    /// again — that handshake is what made each listing take hundreds of
    /// milliseconds.
    #[tokio::test]
    async fn dedicated_sftp_channels_reuse_one_authenticated_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&accepted);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut config = russh::server::Config::default();
                    config.keys = vec![
                        PrivateKey::new(
                            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[7; 32])),
                            "session-reuse-test",
                        )
                        .unwrap(),
                    ];
                    config.auth_rejection_time = Duration::ZERO;
                    let config = Arc::new(config);
                    let _ = run_stream(config, socket, Peer).await.unwrap().await;
                });
            }
        });

        let config = SshSessionConfig {
            host: "127.0.0.1".into(),
            port,
            username: "test".into(),
            allow_none_auth: true,
            host_key_verifier: Some(Arc::new(AcceptKey)),
            ..Default::default()
        };
        let service = SftpService::new(config);

        tokio::task::spawn_blocking(move || {
            for _ in 0..3 {
                let factory = service.session_factory();
                let session =
                    run_sftp_operation(async move { factory.open().await }).expect("sftp session");
                run_sftp_operation(async move {
                    close_sftp_session(session).await;
                    Ok(())
                })
                .expect("session closes");
            }
        })
        .await
        .unwrap();

        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    }
}
