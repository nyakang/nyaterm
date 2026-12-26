use crate::sftp::remote_metadata;
use crate::sftp::{SftpRemoteIdentity, SftpService, SftpTransferControl};
use nyaterm_transport::ssh_execution::streaming::{SshExecEvent, stream_ssh_command};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

struct CachedName {
    name: Option<String>,
    expires: Instant,
}

struct CachedCatalog {
    identities: Vec<SftpRemoteIdentity>,
    expires: Instant,
}

#[derive(Default)]
pub(super) struct IdentityCache {
    owners: Mutex<HashMap<u32, CachedName>>,
    groups: Mutex<HashMap<u32, CachedName>>,
    /// Set once the connection has shown it cannot answer an exec probe (refused
    /// command channel or no reply). Retrying it for every directory would make
    /// each listing pay the same stall again.
    unavailable_until: std::sync::Mutex<Option<Instant>>,
    catalogs: std::sync::Mutex<HashMap<&'static str, CachedCatalog>>,
}

/// How long a refused or silent exec probe suppresses further owner/group lookups.
const UNAVAILABLE_BACKOFF: Duration = Duration::from_secs(300);
const CATALOG_TTL: Duration = Duration::from_secs(300);

impl IdentityCache {
    pub(super) fn catalog(
        &self,
        service: &SftpService,
        database: &'static str,
    ) -> anyhow::Result<Vec<SftpRemoteIdentity>> {
        {
            let mut catalogs = self
                .catalogs
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let now = Instant::now();
            catalogs.retain(|_, catalog| catalog.expires > now);
            if let Some(catalog) = catalogs.get(database) {
                return Ok(catalog.identities.clone());
            }
        }
        let identities = match remote_metadata::list_remote_identities(
            &service.config,
            service.multiplex.clone(),
            database,
        ) {
            Ok(identities) => identities,
            Err(error) => return Err(error),
        };
        let mut catalogs = self
            .catalogs
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        catalogs.insert(
            database,
            CachedCatalog {
                identities: identities.clone(),
                expires: Instant::now() + CATALOG_TTL,
            },
        );
        Ok(identities)
    }

    fn enrichment_available(&self) -> bool {
        let mut blocked = self
            .unavailable_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match *blocked {
            Some(until) if until > Instant::now() => false,
            Some(_) => {
                *blocked = None;
                true
            }
            None => true,
        }
    }

    fn suppress_enrichment(&self) {
        let mut blocked = self
            .unavailable_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *blocked = Some(Instant::now() + UNAVAILABLE_BACKOFF);
    }

    pub(super) async fn resolve_listing(
        &self,
        service: &SftpService,
        uids: HashSet<u32>,
        gids: HashSet<u32>,
        control: &SftpTransferControl,
        budget: Duration,
    ) -> (HashMap<u32, String>, HashMap<u32, String>) {
        match tokio::time::timeout(budget, async {
            tokio::join!(
                self.resolve(service, "passwd", uids, control),
                self.resolve(service, "group", gids, control)
            )
        })
        .await
        {
            Ok(names) => names,
            Err(_) => {
                // Dropping the joined futures skips resolve's normal failure path.
                if !control.is_cancelled() {
                    self.suppress_enrichment();
                }
                Default::default()
            }
        }
    }

    async fn resolve(
        &self,
        service: &SftpService,
        database: &'static str,
        ids: HashSet<u32>,
        control: &SftpTransferControl,
    ) -> HashMap<u32, String> {
        if ids.is_empty() {
            return HashMap::new();
        }
        let cache = if database == "passwd" {
            &self.owners
        } else {
            &self.groups
        };
        let Ok(mut cache) = control.until_cancelled(cache.lock()).await else {
            return HashMap::new();
        };
        let now = Instant::now();
        cache.retain(|_, entry| entry.expires > now);
        let mut result = HashMap::new();
        let mut missing = Vec::new();
        for id in ids {
            match cache.get(&id) {
                Some(entry) => {
                    if let Some(name) = &entry.name {
                        result.insert(id, name.clone());
                    }
                }
                None => missing.push(id),
            }
        }
        missing.sort_unstable();
        for batch in missing.chunks(128) {
            if control.is_cancelled() || !self.enrichment_available() {
                break;
            }
            let names = query(service, database, batch, control).await;
            if control.is_cancelled() {
                break;
            }
            let Some(names) = names else {
                // The probe was refused or unanswered: stop paying for it.
                self.suppress_enrichment();
                return result;
            };
            let now = Instant::now();
            for id in batch {
                let name = names.get(id).cloned();
                if let Some(name) = &name {
                    result.insert(*id, name.clone());
                }
                if cache.len() >= 4096 {
                    // Expiry order bounds both positive and negative entries.
                    if let Some(oldest) = cache
                        .iter()
                        .min_by_key(|(_, e)| e.expires)
                        .map(|(id, _)| *id)
                    {
                        cache.remove(&oldest);
                    }
                }
                let ttl = if name.is_some() { 300 } else { 30 };
                cache.insert(
                    *id,
                    CachedName {
                        name,
                        expires: now + Duration::from_secs(ttl),
                    },
                );
            }
        }
        result
    }
}

async fn query(
    service: &SftpService,
    database: &str,
    ids: &[u32],
    control: &SftpTransferControl,
) -> Option<HashMap<u32, String>> {
    let keys = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
    let (tx, mut rx) = mpsc::channel(32);
    let cancel = CancellationToken::new();
    let _cancel_on_drop = cancel.clone().drop_guard();
    let task = tokio::spawn(stream_ssh_command(
        service.config.clone(),
        service.multiplex.clone(),
        format!("getent {database} {keys}").into_bytes(),
        Duration::from_secs(10),
        cancel,
        tx,
    ));
    let mut output = Vec::new();
    let mut status = None;
    let mut valid = true;
    while let Ok(Some(event)) = control.until_cancelled(rx.recv()).await {
        match event {
            SshExecEvent::Output {
                data,
                stderr: false,
            } if output.len() + data.len() <= 1024 * 1024 => output.extend(data),
            SshExecEvent::Output { stderr: false, .. }
            | SshExecEvent::OutputDropped { .. }
            | SshExecEvent::TimedOut
            | SshExecEvent::Failed
            | SshExecEvent::FailedBeforeStart => {
                valid = false;
                break;
            }
            SshExecEvent::ExitStatus(code) => status = Some(code),
            _ => {}
        }
    }
    // Closing delivery stops the exec helper and closes its channel, including on cancellation.
    drop(rx);
    let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
    if !valid || !matches!(status, Some(0 | 2)) || control.is_cancelled() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                fields.next()?;
                let id = fields.next()?.parse::<u32>().ok()?;
                ids.contains(&id).then(|| (id, name.to_string()))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use crate::sftp::{SftpService, SftpTransferControl};
    use nyaterm_transport::{
        SshHostKey, SshHostKeyDecision, SshHostKeyVerifier, SshSessionConfig,
        open_ssh_multiplex_handle,
    };
    use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
    use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
    use russh::{Channel, ChannelId};
    use std::collections::HashSet;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::{Duration, Instant};

    struct AcceptKey;
    impl SshHostKeyVerifier for AcceptKey {
        fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
            Ok(SshHostKeyDecision::Accept)
        }
    }
    struct Peer {
        commands: Arc<AtomicUsize>,
        channels: std::collections::HashMap<ChannelId, Channel<Msg>>,
    }
    impl russh::server::Handler for Peer {
        type Error = russh::Error;
        async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }
        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }
        async fn exec_request(
            &mut self,
            id: ChannelId,
            command: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.commands.fetch_add(1, Ordering::SeqCst);
            session.channel_success(id)?;
            let found = command == b"getent passwd 1000";
            if found {
                session.data(id, b"owner:x:1000:100:Test:/home/test:/bin/sh\n".to_vec())?;
            }
            session.eof(id)?;
            session.exit_status_request(id, if found { 0 } else { 2 })?;
            session.close(id)?;
            Ok(())
        }
    }

    #[tokio::test]
    async fn identities_cache_positive_negative_and_expired_queries_without_cross_service_reuse() {
        tokio::time::timeout(Duration::from_secs(15), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let commands = Arc::new(AtomicUsize::new(0));
            let peer_commands = commands.clone();
            let server = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let config = Arc::new(russh::server::Config {
                    keys: vec![
                        russh::keys::PrivateKey::new(
                            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[24; 32])),
                            "browse-test",
                        )
                        .unwrap(),
                    ],
                    auth_rejection_time: Duration::ZERO,
                    ..Default::default()
                });
                let _ = russh::server::run_stream(
                    config,
                    socket,
                    Peer {
                        commands: peer_commands,
                        channels: Default::default(),
                    },
                )
                .await
                .unwrap()
                .await;
            });
            let service = tokio::task::spawn_blocking(move || {
                let config = SshSessionConfig {
                    host: "127.0.0.1".into(),
                    port,
                    username: "test".into(),
                    allow_none_auth: true,
                    host_key_verifier: Some(Arc::new(AcceptKey)),
                    ..Default::default()
                };
                let multiplex = open_ssh_multiplex_handle(config.clone()).unwrap();
                SftpService::with_multiplex(config, multiplex).unwrap()
            })
            .await
            .unwrap();
            let control = SftpTransferControl::new();
            let cache = &service.browse.identities;
            for _ in 0..2 {
                let names = cache
                    .resolve(&service, "passwd", HashSet::from([1000]), &control)
                    .await;
                assert_eq!(names.get(&1000).map(String::as_str), Some("owner"));
            }
            assert_eq!(commands.load(Ordering::SeqCst), 1);
            for _ in 0..2 {
                assert!(
                    cache
                        .resolve(&service, "passwd", HashSet::from([9999]), &control)
                        .await
                        .is_empty()
                );
            }
            assert_eq!(commands.load(Ordering::SeqCst), 2);
            cache.owners.lock().await.get_mut(&1000).unwrap().expires =
                Instant::now() - Duration::from_secs(1);
            assert!(
                cache
                    .resolve(&service, "passwd", HashSet::from([1000]), &control)
                    .await
                    .contains_key(&1000)
            );
            assert_eq!(commands.load(Ordering::SeqCst), 3);
            let isolated = SftpService::with_multiplex(
                service.config.clone(),
                service.multiplex.clone().unwrap(),
            )
            .unwrap();
            assert!(
                isolated
                    .browse
                    .identities
                    .resolve(&isolated, "passwd", HashSet::from([1000]), &control)
                    .await
                    .contains_key(&1000)
            );
            assert_eq!(commands.load(Ordering::SeqCst), 4);
            control.cancel();
            assert!(
                cache
                    .resolve(&service, "passwd", HashSet::from([1001]), &control)
                    .await
                    .is_empty()
            );
            assert_eq!(commands.load(Ordering::SeqCst), 4);
            server.abort();
            tokio::task::spawn_blocking(move || drop((isolated, service)))
                .await
                .unwrap();
        })
        .await
        .unwrap();
    }

    struct RefusingPeer {
        silent: bool,
        commands: Arc<AtomicUsize>,
        channels: std::collections::HashMap<ChannelId, Channel<Msg>>,
    }
    impl russh::server::Handler for RefusingPeer {
        type Error = russh::Error;
        async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }
        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            reply: ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }
        async fn exec_request(
            &mut self,
            id: ChannelId,
            _: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.commands.fetch_add(1, Ordering::SeqCst);
            // Servers without a command channel refuse instead of answering.
            if !self.silent {
                session.channel_failure(id)?;
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn refused_exec_suppresses_later_identity_lookups() {
        check_backoff(false).await;
    }

    #[tokio::test]
    async fn silent_exec_suppresses_later_identity_lookups() {
        check_backoff(true).await;
    }

    async fn check_backoff(silent: bool) {
        tokio::time::timeout(Duration::from_secs(15), async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let commands = Arc::new(AtomicUsize::new(0));
            let peer_commands = commands.clone();
            let server = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let config = Arc::new(russh::server::Config {
                    keys: vec![
                        russh::keys::PrivateKey::new(
                            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[25; 32])),
                            "browse-refuse-test",
                        )
                        .unwrap(),
                    ],
                    auth_rejection_time: Duration::ZERO,
                    ..Default::default()
                });
                let _ = russh::server::run_stream(
                    config,
                    socket,
                    RefusingPeer {
                        silent,
                        commands: peer_commands,
                        channels: Default::default(),
                    },
                )
                .await
                .unwrap()
                .await;
            });
            let service = tokio::task::spawn_blocking(move || {
                let config = SshSessionConfig {
                    host: "127.0.0.1".into(),
                    port,
                    username: "test".into(),
                    allow_none_auth: true,
                    host_key_verifier: Some(Arc::new(AcceptKey)),
                    ..Default::default()
                };
                let multiplex = open_ssh_multiplex_handle(config.clone()).unwrap();
                SftpService::with_multiplex(config, multiplex).unwrap()
            })
            .await
            .unwrap();
            let control = SftpTransferControl::new();
            let cache = &service.browse.identities;
            for _ in 0..3 {
                assert!(
                    cache
                        .resolve_listing(
                            &service,
                            HashSet::from([1000]),
                            HashSet::new(),
                            &control,
                            Duration::from_secs(1)
                        )
                        .await
                        .0
                        .is_empty()
                );
            }
            // The refusal is remembered instead of being retried per directory.
            assert_eq!(commands.load(Ordering::SeqCst), 1);
            server.abort();
            tokio::task::spawn_blocking(move || drop(service))
                .await
                .unwrap();
        })
        .await
        .unwrap();
    }
}
