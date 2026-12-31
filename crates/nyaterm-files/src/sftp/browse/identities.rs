use crate::sftp::remote_metadata;
use crate::sftp::{SftpRemoteIdentity, SftpService, SftpTransferControl};
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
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
        if service.config.runtime_mode == SshRuntimeMode::Sftp || !self.enrichment_available() {
            return Ok(self.known(database));
        }
        let mut identities = match self.exec_catalog(service, database) {
            Ok(catalog) => catalog,
            Err(error) => {
                let known = self.known(database);
                return if known.is_empty() {
                    Err(error)
                } else {
                    Ok(known)
                };
            }
        };
        // The extension resolves known IDs but cannot enumerate accounts.
        identities.extend(self.known(database));
        identities.sort_by_key(|identity| identity.id);
        identities.dedup_by_key(|identity| identity.id);
        identities.truncate(4096);
        Ok(identities)
    }

    fn exec_catalog(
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
        let identities = remote_metadata::list_remote_identities(
            &service.config,
            service.multiplex.clone(),
            database,
        )?;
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

    fn known(&self, database: &str) -> Vec<SftpRemoteIdentity> {
        let cache = if database == "passwd" {
            &self.owners
        } else {
            &self.groups
        };
        let now = Instant::now();
        let mut known = cache
            .blocking_lock()
            .iter()
            .filter(|(_, entry)| entry.expires > now)
            .filter_map(|(&id, entry)| {
                Some(SftpRemoteIdentity {
                    id,
                    name: entry.name.clone()?,
                })
            })
            .collect::<Vec<_>>();
        known.sort();
        known
    }

    // Use the already-open SFTP channel even when Exec probes are in backoff.
    pub(super) async fn prime(
        &self,
        sftp: &russh_sftp::client::SftpSession,
        uids: &HashSet<u32>,
        gids: &HashSet<u32>,
    ) {
        let missing = |cache: &Mutex<HashMap<u32, CachedName>>, ids: &HashSet<u32>| {
            let Ok(cache) = cache.try_lock() else {
                return Vec::new();
            };
            let now = Instant::now();
            let mut missing = ids
                .iter()
                .copied()
                .filter(|id| {
                    cache
                        .get(id)
                        .is_none_or(|e| e.expires <= now || e.name.is_none())
                })
                .collect::<Vec<_>>();
            missing.sort_unstable();
            missing.truncate(4096);
            missing
        };
        let users = missing(&self.owners, uids);
        let groups = missing(&self.groups, gids);
        for offset in (0..users.len().max(groups.len())).step_by(128) {
            let uids = &users[offset.min(users.len())..(offset + 128).min(users.len())];
            let gids = &groups[offset.min(groups.len())..(offset + 128).min(groups.len())];
            let Ok(Some((owners, groups))) = sftp.users_groups_by_id(uids, gids).await else {
                break;
            };
            for (cache, ids, names) in [(&self.owners, uids, owners), (&self.groups, gids, groups)]
            {
                let Ok(mut cache) = cache.try_lock() else {
                    continue;
                };
                for (&id, bytes) in ids.iter().zip(names) {
                    let Ok(name) = String::from_utf8(bytes) else {
                        continue;
                    };
                    if name.is_empty()
                        || name.len() > 1024
                        || name.trim() != name
                        || name.chars().any(char::is_control)
                    {
                        continue;
                    }
                    remember(&mut cache, id, Some(name));
                }
            }
        }
    }

    pub(super) fn apply_hints(&self, hints: super::ListingHints) {
        for (cache, hints) in [(&self.owners, hints.owners), (&self.groups, hints.groups)] {
            let Ok(mut cache) = cache.try_lock() else {
                continue;
            };
            for (id, name) in hints {
                if cache
                    .get(&id)
                    .is_none_or(|e| e.expires <= Instant::now() || e.name.is_none())
                {
                    remember(&mut cache, id, Some(name));
                }
            }
        }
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
        let deadline = tokio::time::Instant::now() + budget;
        tokio::join!(
            self.resolve(service, "passwd", uids, control, deadline),
            self.resolve(service, "group", gids, control, deadline)
        )
    }

    async fn resolve(
        &self,
        service: &SftpService,
        database: &'static str,
        ids: HashSet<u32>,
        control: &SftpTransferControl,
        deadline: tokio::time::Instant,
    ) -> HashMap<u32, String> {
        if ids.is_empty() {
            return HashMap::new();
        }
        let cache = if database == "passwd" {
            &self.owners
        } else {
            &self.groups
        };
        let Ok(Ok(mut cache)) =
            tokio::time::timeout_at(deadline, control.until_cancelled(cache.lock())).await
        else {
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
        if service.config.runtime_mode == SshRuntimeMode::Sftp {
            return result;
        }
        missing.sort_unstable();
        for batch in missing.chunks(128) {
            if control.is_cancelled() || !self.enrichment_available() {
                break;
            }
            // A stalled fallback must not discard names already resolved via SFTP.
            let names = tokio::time::timeout_at(deadline, query(service, database, batch, control))
                .await
                .ok()
                .flatten();
            if control.is_cancelled() {
                break;
            }
            let Some(names) = names else {
                // The probe was refused or unanswered: stop paying for it.
                self.suppress_enrichment();
                return result;
            };
            for id in batch {
                let name = names.get(id).cloned();
                if let Some(name) = &name {
                    result.insert(*id, name.clone());
                }
                remember(&mut cache, *id, name);
            }
        }
        result
    }
}

fn remember(cache: &mut HashMap<u32, CachedName>, id: u32, name: Option<String>) {
    if cache.len() >= 4096 && !cache.contains_key(&id) {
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
        id,
        CachedName {
            name,
            expires: Instant::now() + Duration::from_secs(ttl),
        },
    );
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
            | SshExecEvent::Failed { .. }
            | SshExecEvent::FailedBeforeStart { .. } => {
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
                let mut config = russh::server::Config::default();
                config.keys = vec![
                    russh::keys::PrivateKey::new(
                        KeypairData::Ed25519(Ed25519Keypair::from_seed(&[24; 32])),
                        "browse-test",
                    )
                    .unwrap(),
                ];
                config.auth_rejection_time = Duration::ZERO;
                let config = Arc::new(config);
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
            let deadline = || tokio::time::Instant::now() + Duration::from_secs(3);
            for _ in 0..2 {
                let names = cache
                    .resolve(
                        &service,
                        "passwd",
                        HashSet::from([1000]),
                        &control,
                        deadline(),
                    )
                    .await;
                assert_eq!(names.get(&1000).map(String::as_str), Some("owner"));
            }
            assert_eq!(commands.load(Ordering::SeqCst), 1);
            for _ in 0..2 {
                assert!(
                    cache
                        .resolve(
                            &service,
                            "passwd",
                            HashSet::from([9999]),
                            &control,
                            deadline()
                        )
                        .await
                        .is_empty()
                );
            }
            assert_eq!(commands.load(Ordering::SeqCst), 2);
            cache.owners.lock().await.get_mut(&1000).unwrap().expires =
                Instant::now() - Duration::from_secs(1);
            assert!(
                cache
                    .resolve(
                        &service,
                        "passwd",
                        HashSet::from([1000]),
                        &control,
                        deadline()
                    )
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
                    .resolve(
                        &isolated,
                        "passwd",
                        HashSet::from([1000]),
                        &control,
                        deadline()
                    )
                    .await
                    .contains_key(&1000)
            );
            assert_eq!(commands.load(Ordering::SeqCst), 4);
            control.cancel();
            assert!(
                cache
                    .resolve(
                        &service,
                        "passwd",
                        HashSet::from([1001]),
                        &control,
                        deadline()
                    )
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
                let mut config = russh::server::Config::default();
                config.keys = vec![
                    russh::keys::PrivateKey::new(
                        KeypairData::Ed25519(Ed25519Keypair::from_seed(&[25; 32])),
                        "browse-refuse-test",
                    )
                    .unwrap(),
                ];
                config.auth_rejection_time = Duration::ZERO;
                let config = Arc::new(config);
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
            let mut hints = crate::sftp::browse::ListingHints::default();
            hints.groups.insert(42, "staff".into());
            cache.apply_hints(hints);
            for _ in 0..3 {
                let (owners, groups) = cache
                    .resolve_listing(
                        &service,
                        HashSet::from([1000]),
                        HashSet::from([42]),
                        &control,
                        Duration::from_secs(1),
                    )
                    .await;
                assert_eq!(groups.get(&42).map(String::as_str), Some("staff"));
                assert!(owners.is_empty());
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
