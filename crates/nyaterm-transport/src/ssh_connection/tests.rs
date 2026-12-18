use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use russh::client::GexParams;
use russh::kex::dh::groups::{DH_GROUP16, DhGroup};
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::{Disconnect, Preferred, kex, server};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

use crate::session_config::{
    SshAlgorithmMode, SshAlgorithmPreferences, SshHostKey, SshHostKeyDecision, SshHostKeyVerifier,
    SshSessionConfig, SshSessionProfile,
};
use crate::ssh_connection::{open_authenticated_ssh_handle, ssh_client_config};

const TEST_TIMEOUT: Duration = Duration::from_secs(10);
// Both peers perform 4096-bit DH in debug builds. Allow the normal SSH connection budget on busy CI workers.
const GEX_TEST_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(unix)]
mod proxy_command;

fn preferences(mode: SshAlgorithmMode) -> SshAlgorithmPreferences {
    SshAlgorithmPreferences {
        mode,
        kex: vec![
            kex::DH_GEX_SHA256.as_ref().into(),
            kex::CURVE25519.as_ref().into(),
        ],
        ciphers: vec!["aes128-ctr".into()],
        macs: vec!["hmac-sha2-256".into()],
        host_keys: vec!["ssh-ed25519".into()],
    }
}

#[test]
fn profiles_and_probe_compatibility_preserve_algorithm_preferences_and_gex_range() {
    for algorithms in [
        None,
        Some(preferences(SshAlgorithmMode::Compatible)),
        Some(preferences(SshAlgorithmMode::Secure)),
        Some(preferences(SshAlgorithmMode::Custom)),
    ] {
        let baseline = SshSessionConfig {
            ssh_algorithms: algorithms,
            ..Default::default()
        };
        let expected = ssh_client_config(&baseline).unwrap();
        for profile in [
            SshSessionProfile::Standard,
            SshSessionProfile::NetworkDevice,
        ] {
            for ssh_compatibility_mode in [false, true] {
                let config = ssh_client_config(&SshSessionConfig {
                    profile,
                    ssh_compatibility_mode,
                    ..baseline.clone()
                })
                .unwrap();
                assert_eq!(config.preferred.kex, expected.preferred.kex);
                assert_eq!(config.preferred.key, expected.preferred.key);
                assert_eq!(config.preferred.cipher, expected.preferred.cipher);
                assert_eq!(config.preferred.mac, expected.preferred.mac);
                assert_eq!(
                    (
                        config.gex.min_group_size(),
                        config.gex.preferred_group_size(),
                        config.gex.max_group_size(),
                    ),
                    (3072, 8192, 8192)
                );
            }
        }
    }
}

#[derive(Default)]
struct Observations {
    connections: AtomicUsize,
    authentication: AtomicUsize,
    gex_requests: Mutex<Vec<(usize, usize, usize)>>,
}

struct Peer(Arc<Observations>);

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_none(&mut self, _: &str) -> Result<server::Auth, Self::Error> {
        self.0.authentication.fetch_add(1, Ordering::SeqCst);
        Ok(server::Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: russh::Channel<server::Msg>,
        _: &str,
        _: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        tokio::spawn(async move {
            let (mut reader, mut writer) = tokio::io::split(channel.into_stream());
            let _ = tokio::io::copy(&mut reader, &mut writer).await;
        });
        Ok(())
    }

    async fn lookup_dh_gex_group(
        &mut self,
        params: &GexParams,
    ) -> Result<Option<DhGroup>, Self::Error> {
        self.0.gex_requests.lock().unwrap().push((
            params.min_group_size(),
            params.preferred_group_size(),
            params.max_group_size(),
        ));
        // Model a server with only a precomputed 4096-bit group available.
        Ok(Some(DH_GROUP16.clone()))
    }
}

struct TestServer {
    config: SshSessionConfig,
    observations: Arc<Observations>,
    task: JoinHandle<()>,
}

impl TestServer {
    async fn start(algorithms: Vec<kex::Name>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let observations = Arc::new(Observations::default());
        let peer_observations = Arc::clone(&observations);
        let config = Arc::new(server::Config {
            keys: vec![
                russh::keys::PrivateKey::new(
                    KeypairData::Ed25519(Ed25519Keypair::from_seed(&[17; 32])),
                    "handshake-test",
                )
                .unwrap(),
            ],
            preferred: Preferred {
                kex: Cow::Owned(algorithms),
                ..Default::default()
            },
            auth_rejection_time: Duration::ZERO,
            auth_rejection_time_initial: Some(Duration::ZERO),
            ..Default::default()
        });
        let task = tokio::spawn(async move {
            let mut sessions = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let (socket, _) = accepted.unwrap();
                        peer_observations.connections.fetch_add(1, Ordering::SeqCst);
                        let config = Arc::clone(&config);
                        let peer = Peer(Arc::clone(&peer_observations));
                        sessions.spawn(async move {
                            if let Ok(session) = server::run_stream(config, socket, peer).await {
                                let _ = session.await;
                            }
                        });
                    }
                    _ = sessions.join_next(), if !sessions.is_empty() => {}
                }
            }
        });
        Self {
            config: SshSessionConfig {
                host: "127.0.0.1".into(),
                port,
                username: "handshake-test".into(),
                allow_none_auth: true,
                host_key_verifier: Some(Arc::new(Verification::Accept)),
                ..Default::default()
            },
            observations,
            task,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum Verification {
    Accept,
    Reject,
    Error,
    Panic,
}

impl SshHostKeyVerifier for Verification {
    fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        match self {
            Self::Accept => Ok(SshHostKeyDecision::Accept),
            Self::Reject => Ok(SshHostKeyDecision::Reject("test rejection".into())),
            Self::Error => Err("test verification error".into()),
            Self::Panic => panic!("test verifier panic"),
        }
    }
}

#[tokio::test]
async fn legacy_profiles_connect_to_gex_only_4096_bit_servers_without_retry() {
    for (profile, compatibility) in [
        (SshSessionProfile::Standard, true),
        (SshSessionProfile::NetworkDevice, false),
    ] {
        let mut server = TestServer::start(vec![kex::DH_GEX_SHA256]).await;
        server.config.profile = profile;
        server.config.ssh_compatibility_mode = compatibility;
        let (handle, _) = timeout(
            GEX_TEST_TIMEOUT,
            open_authenticated_ssh_handle(&server.config),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(server.observations.connections.load(Ordering::SeqCst), 1);
        assert_eq!(
            *server.observations.gex_requests.lock().unwrap(),
            [(3072, 8192, 8192)]
        );
        handle
            .disconnect(Disconnect::ByApplication, "", "")
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn legacy_profiles_prefer_gex_over_group1_when_both_are_available() {
    for gex in [kex::DH_GEX_SHA1, kex::DH_GEX_SHA256] {
        let mut server = TestServer::start(vec![kex::DH_G1_SHA1, gex]).await;
        server.config.profile = SshSessionProfile::NetworkDevice;
        server.config.ssh_compatibility_mode = true;
        let (handle, _) = timeout(
            GEX_TEST_TIMEOUT,
            open_authenticated_ssh_handle(&server.config),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(server.observations.connections.load(Ordering::SeqCst), 1);
        assert_eq!(server.observations.gex_requests.lock().unwrap().len(), 1);
        handle
            .disconnect(Disconnect::ByApplication, "", "")
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn only_explicit_host_key_acceptance_allows_authentication() {
    for decision in [
        Some(Verification::Accept),
        Some(Verification::Reject),
        Some(Verification::Error),
        Some(Verification::Panic),
        None,
    ] {
        let accepted = matches!(decision, Some(Verification::Accept));
        let mut server = TestServer::start(vec![kex::CURVE25519]).await;
        server.config.profile = SshSessionProfile::NetworkDevice;
        server.config.host_key_verifier =
            decision.map(|decision| Arc::new(decision) as Arc<dyn SshHostKeyVerifier>);
        let result = timeout(TEST_TIMEOUT, open_authenticated_ssh_handle(&server.config))
            .await
            .unwrap();
        assert_eq!(result.is_ok(), accepted);
        assert_eq!(server.observations.connections.load(Ordering::SeqCst), 1);
        assert_eq!(
            server.observations.authentication.load(Ordering::SeqCst),
            usize::from(accepted)
        );
        if let Ok((handle, _)) = result {
            handle
                .disconnect(Disconnect::ByApplication, "", "")
                .await
                .unwrap();
        }
    }
}

struct BlockingVerifier {
    entered: Notify,
    finished: Notify,
    release: Mutex<mpsc::Receiver<()>>,
}

impl SshHostKeyVerifier for BlockingVerifier {
    fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        self.entered.notify_one();
        // Bounded even if an assertion fails or verification regresses to inline execution.
        let result = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5));
        self.finished.notify_one();
        result
            .map(|()| SshHostKeyDecision::Accept)
            .map_err(|error| error.to_string())
    }
}

struct ReleaseOnDrop(Option<mpsc::Sender<()>>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(());
        }
    }
}

async fn blocked_connection() -> (
    TestServer,
    Arc<BlockingVerifier>,
    ReleaseOnDrop,
    JoinHandle<bool>,
) {
    let mut server = TestServer::start(vec![kex::CURVE25519]).await;
    let (sender, receiver) = mpsc::channel();
    let verifier = Arc::new(BlockingVerifier {
        entered: Notify::new(),
        finished: Notify::new(),
        release: Mutex::new(receiver),
    });
    server.config.host_key_verifier = Some(verifier.clone());
    let config = server.config.clone();
    let connection = tokio::spawn(async move {
        match open_authenticated_ssh_handle(&config).await {
            Ok((handle, _)) => {
                handle
                    .disconnect(Disconnect::ByApplication, "", "")
                    .await
                    .unwrap();
                true
            }
            Err(_) => false,
        }
    });
    (server, verifier, ReleaseOnDrop(Some(sender)), connection)
}

#[tokio::test(flavor = "current_thread")]
async fn blocking_host_key_verification_allows_other_runtime_tasks_to_progress() {
    let (_server, verifier, release, connection) = blocked_connection().await;
    timeout(Duration::from_secs(2), verifier.entered.notified())
        .await
        .unwrap();
    assert!(!connection.is_finished());
    // This task cannot run while inline verification blocks the sole runtime thread.
    tokio::spawn(async move { drop(release) }).await.unwrap();
    assert!(timeout(TEST_TIMEOUT, connection).await.unwrap().unwrap());
}

#[tokio::test(flavor = "current_thread")]
async fn cancelling_during_host_key_verification_returns_without_waiting_for_the_verifier() {
    let (server, verifier, release, connection) = blocked_connection().await;
    timeout(Duration::from_secs(2), verifier.entered.notified())
        .await
        .unwrap();
    server.config.attempt.cancel();
    assert!(
        !timeout(Duration::from_secs(2), connection)
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(server.observations.authentication.load(Ordering::SeqCst), 0);
    drop(release);
    timeout(Duration::from_secs(2), verifier.finished.notified())
        .await
        .unwrap();
}
