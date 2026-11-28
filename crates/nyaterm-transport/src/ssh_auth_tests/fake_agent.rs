//! Isolated Agent protocol fixtures; never connect to a user's real Agent.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use russh::keys::signature::Signer;
use russh::keys::ssh_encoding::Encode;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::{Provider, Scenario, key, password, run_with_config};
use crate::ssh_authentication::{
    SshAuthenticationRequest, SshAuthenticationResponse, SshAuthenticationStage,
};
use crate::{
    ShellEnvironmentCache, SshAgentEndpoint, SshAgentPrompt, SshAgentPromptAction,
    SshAgentPromptProvider, SshAgentPromptRequest, SshCredentialPrompt, SshCredentialProvider,
    SshSessionConfig,
};

fn put_string(frame: &mut Vec<u8>, value: &[u8]) {
    frame.extend_from_slice(&(value.len() as u32).to_be_bytes());
    frame.extend_from_slice(value);
}

fn take_string<'a>(frame: &mut &'a [u8]) -> &'a [u8] {
    let length = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
    let value = &frame[4..4 + length];
    *frame = &frame[4 + length..];
    value
}

async fn serve_agent<S: AsyncRead + AsyncWrite + Unpin>(stream: S, signatures: Arc<AtomicUsize>) {
    serve_agent_keys(stream, signatures, vec![key()]).await;
}

async fn serve_agent_keys<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    signatures: Arc<AtomicUsize>,
    keys: Vec<russh::keys::PrivateKey>,
) {
    let blobs: Vec<_> = keys
        .iter()
        .map(|key| key.public_key().to_bytes().unwrap())
        .collect();
    while let Ok(length) = stream.read_u32().await {
        assert!(length < 4096);
        let mut frame = vec![0; length as usize];
        stream.read_exact(&mut frame).await.unwrap();
        let response = match frame[0] {
            11 => {
                let mut response = vec![12];
                response.extend_from_slice(&(keys.len() as u32).to_be_bytes());
                for blob in &blobs {
                    put_string(&mut response, blob);
                    put_string(&mut response, b"auth-test");
                }
                response
            }
            13 => {
                let mut payload = &frame[1..];
                let requested = take_string(&mut payload);
                let key = &keys[blobs
                    .iter()
                    .position(|blob| blob == requested)
                    .expect("known identity")];
                let data = take_string(&mut payload);
                assert_eq!(payload, [0; 4]);
                signatures.fetch_add(1, Ordering::SeqCst);
                let signature = key.try_sign(data).unwrap();
                let mut encoded = Vec::new();
                signature.encode(&mut encoded).unwrap();
                let mut response = vec![14];
                put_string(&mut response, &encoded);
                response
            }
            other => panic!("unexpected Agent message {other}"),
        };
        stream.write_u32(response.len() as u32).await.unwrap();
        stream.write_all(&response).await.unwrap();
        stream.flush().await.unwrap();
    }
}

#[derive(Default)]
struct PromptSlot {
    finished: Mutex<bool>,
    changed: Condvar,
}

impl SshAgentPromptRequest for PromptSlot {
    fn wait_action(&self) -> Result<SshAgentPromptAction, String> {
        let mut finished = self.finished.lock().unwrap();
        while !*finished {
            finished = self.changed.wait(finished).unwrap();
        }
        Err("prompt finished".into())
    }

    fn mark_failed(&self, _: &SshAgentPrompt) -> Result<(), String> {
        panic!("fixture Agent must sign successfully")
    }

    fn finish(&self) {
        *self.finished.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

struct PromptProvider(Arc<PromptSlot>);

impl SshAgentPromptProvider for PromptProvider {
    fn request_action(&self, _: &SshAgentPrompt) -> Result<SshAgentPromptAction, String> {
        panic!("fixture Agent must not require retry")
    }

    fn begin_request(
        &self,
        _: &SshAgentPrompt,
    ) -> Result<Option<Arc<dyn SshAgentPromptRequest>>, String> {
        Ok(Some(self.0.clone()))
    }
}

struct PasswordProvider {
    slot: Arc<PromptSlot>,
    inner: Arc<Provider>,
}

impl SshCredentialProvider for PasswordProvider {
    fn request_secret(&self, _: &SshCredentialPrompt) -> Result<Option<String>, String> {
        panic!("expected structured additional password")
    }

    fn request_authentication(
        &self,
        request: &SshAuthenticationRequest,
    ) -> Result<Option<SshAuthenticationResponse>, String> {
        assert!(*self.slot.finished.lock().unwrap());
        assert_eq!(request.stage, SshAuthenticationStage::AdditionalFactor);
        self.inner.request_authentication(request)
    }

    fn authentication_finished(&self, responses: Option<&[String]>) {
        self.inner.authentication_finished(responses);
    }
}

#[tokio::test]
async fn agent_signs_once_and_dismisses_its_prompt_before_additional_password_retries() {
    for succeeds in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let signatures = Arc::new(AtomicUsize::new(0));
        let observed = signatures.clone();
        #[cfg(unix)]
        let (endpoint, environment, agent) = {
            let path = root.path().join("agent.sock");
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let agent = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                serve_agent(stream, observed).await;
            });
            (
                SshAgentEndpoint::UnixSocket {
                    path: path.to_string_lossy().into_owned(),
                },
                ShellEnvironmentCache::new(),
                agent,
            )
        };
        #[cfg(windows)]
        let (endpoint, environment, agent) = {
            let path = format!(r"\\.\pipe\nyaterm-auth-test-{}", uuid::Uuid::new_v4());
            let pipe = tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(true)
                .create(&path)
                .unwrap();
            let agent = tokio::spawn(async move {
                pipe.connect().await.unwrap();
                serve_agent(pipe, observed).await;
            });
            let environment = ShellEnvironmentCache::with_values_for_test(
                root.path().join("unused-shell"),
                [(
                    "NYATERM_AUTH_TEST_AGENT".into(),
                    crate::EnvironmentValue::new(path),
                )]
                .into_iter()
                .collect(),
            );
            (
                SshAgentEndpoint::Environment {
                    variable: "NYATERM_AUTH_TEST_AGENT".into(),
                },
                environment,
                agent,
            )
        };
        let slot = Arc::new(PromptSlot::default());
        let provider = Arc::new(Provider {
            answers: Mutex::new(if succeeds {
                vec![password("wrong"), password("new")].into()
            } else {
                vec![password("wrong1"), password("wrong2"), password("wrong3")].into()
            }),
            ..Default::default()
        });
        let config = SshSessionConfig {
            agent_auth: true,
            agent_auth_policy:
                nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy::Allowlist {
                    fingerprints: vec![
                        key()
                            .public_key()
                            .fingerprint(russh::keys::HashAlg::Sha256)
                            .to_string(),
                    ],
                },
            agent_endpoint: endpoint,
            agent_prompt_provider: Some(Arc::new(PromptProvider(slot.clone()))),
            credential_provider: Some(Arc::new(PasswordProvider {
                slot,
                inner: provider.clone(),
            })),
            ..Default::default()
        };
        let (success, _, seen) = run_with_config(
            Scenario::KeyPassword,
            config,
            vec![],
            true,
            Some(environment),
        )
        .await;
        assert_eq!(success, succeeds);
        assert_eq!(signatures.load(Ordering::SeqCst), 1);
        assert_eq!(
            seen.iter().filter(|event| event.as_str() == "key").count(),
            1
        );
        assert_eq!(seen.len(), if succeeds { 3 } else { 4 });
        assert_eq!(
            *provider.completions.lock().unwrap(),
            [succeeds.then(Vec::new)]
        );
        agent.await.unwrap();
    }
}

struct IdentityAgent {
    _root: tempfile::TempDir,
    endpoint: SshAgentEndpoint,
    environment: Arc<ShellEnvironmentCache>,
    task: tokio::task::JoinHandle<()>,
    keys: Arc<Mutex<Vec<russh::keys::PrivateKey>>>,
    signatures: Arc<AtomicUsize>,
}

impl IdentityAgent {
    fn start(keys: Vec<russh::keys::PrivateKey>) -> Self {
        let keys = Arc::new(Mutex::new(keys));
        let served_keys = keys.clone();
        let root = tempfile::tempdir().unwrap();
        let signatures = Arc::new(AtomicUsize::new(0));
        let observed = signatures.clone();
        #[cfg(unix)]
        let (endpoint, environment, task) = {
            let path = root.path().join("agent.sock");
            let listener = tokio::net::UnixListener::bind(&path).unwrap();
            let task = tokio::spawn(async move {
                // Preview and retries each open their own connection.
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    let keys = served_keys.lock().unwrap().clone();
                    serve_agent_keys(stream, observed.clone(), keys).await;
                }
            });
            (
                SshAgentEndpoint::UnixSocket {
                    path: path.to_string_lossy().into_owned(),
                },
                ShellEnvironmentCache::new(),
                task,
            )
        };
        #[cfg(windows)]
        let (endpoint, environment, task) = {
            let path = format!(r"\\.\pipe\nyaterm-identities-test-{}", uuid::Uuid::new_v4());
            let mut pipe = tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(true)
                .create(&path)
                .unwrap();
            let next_path = path.clone();
            let task = tokio::spawn(async move {
                loop {
                    pipe.connect().await.unwrap();
                    let next = tokio::net::windows::named_pipe::ServerOptions::new()
                        .create(&next_path)
                        .unwrap();
                    let keys = served_keys.lock().unwrap().clone();
                    serve_agent_keys(pipe, observed.clone(), keys).await;
                    pipe = next;
                }
            });
            let environment = ShellEnvironmentCache::with_values_for_test(
                root.path().join("unused-shell"),
                [(
                    "NYATERM_AUTH_TEST_AGENT".into(),
                    crate::EnvironmentValue::new(path),
                )]
                .into_iter()
                .collect(),
            );
            (
                SshAgentEndpoint::Environment {
                    variable: "NYATERM_AUTH_TEST_AGENT".into(),
                },
                environment,
                task,
            )
        };
        Self {
            _root: root,
            endpoint,
            environment,
            task,
            keys,
            signatures,
        }
    }
}

impl Drop for IdentityAgent {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn other_key(seed: u8) -> russh::keys::PrivateKey {
    use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
    russh::keys::PrivateKey::new(
        KeypairData::Ed25519(Ed25519Keypair::from_seed(&[seed; 32])),
        "other",
    )
    .unwrap()
}

#[tokio::test]
async fn login_allowlist_reaches_thirteenth_identity_without_offering_unselected_keys() {
    use nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy;
    let mut keys: Vec<_> = (1..=12).map(other_key).collect();
    keys.push(key());
    let agent = IdentityAgent::start(keys);
    let target = key()
        .public_key()
        .fingerprint(russh::keys::HashAlg::Sha256)
        .to_string();
    let preview = crate::ssh_agent_preview::preview_login_identities(
        &agent.endpoint,
        agent.environment.clone(),
    )
    .await;
    assert_eq!(preview.identities.len(), 13);
    assert_eq!(preview.identities[12].fingerprint, target);
    assert_eq!(preview.identities[12].algorithm, "ssh-ed25519");
    assert_eq!(agent.signatures.load(Ordering::SeqCst), 0);
    for (policy, expected) in [
        (SshAgentAuthPolicy::All, false),
        (
            SshAgentAuthPolicy::Allowlist {
                fingerprints: vec![target.clone()],
            },
            true,
        ),
        // A missing selected key does not prevent using another selected key.
        (
            SshAgentAuthPolicy::Allowlist {
                fingerprints: vec![
                    other_key(99)
                        .public_key()
                        .fingerprint(russh::keys::HashAlg::Sha256)
                        .to_string(),
                    target.clone(),
                ],
            },
            true,
        ),
    ] {
        let (success, _, seen) = run_with_config(
            Scenario::AgentLimited,
            SshSessionConfig {
                agent_auth: true,
                agent_auth_policy: policy,
                agent_endpoint: agent.endpoint.clone(),
                ..Default::default()
            },
            vec![],
            false,
            Some(agent.environment.clone()),
        )
        .await;
        assert_eq!(success, expected);
        let offers: Vec<_> = seen
            .iter()
            .filter(|event| event.starts_with("offer:"))
            .cloned()
            .collect();
        if expected {
            assert!(!offers.is_empty());
            assert!(
                offers
                    .iter()
                    .all(|offer| offer == &format!("offer:{target}")),
                "{offers:?}"
            );
        } else {
            assert!(
                !offers
                    .iter()
                    .any(|offer| offer == &format!("offer:{target}"))
            );
        }
    }
    assert_eq!(agent.signatures.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn missing_or_invalid_login_allowlist_never_offers_or_signs_another_identity() {
    use nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy;
    let agent = IdentityAgent::start(vec![key()]);
    for fingerprints in [
        vec![],
        vec!["invalid".into()],
        vec![
            other_key(99)
                .public_key()
                .fingerprint(russh::keys::HashAlg::Sha256)
                .to_string(),
        ],
    ] {
        let (success, _, seen) = run_with_config(
            Scenario::AgentLimited,
            SshSessionConfig {
                agent_auth: true,
                agent_auth_policy: SshAgentAuthPolicy::Allowlist { fingerprints },
                agent_endpoint: agent.endpoint.clone(),
                ..Default::default()
            },
            vec![],
            false,
            Some(agent.environment.clone()),
        )
        .await;
        assert!(!success);
        assert!(
            !seen
                .iter()
                .any(|event| event.starts_with("offer:") || event == "key")
        );
    }
    assert_eq!(agent.signatures.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn login_retry_reenumerates_the_agent_without_relaxing_the_allowlist() {
    use nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy;
    let agent = IdentityAgent::start(vec![other_key(1)]);
    let policy = SshAgentAuthPolicy::Allowlist {
        fingerprints: vec![
            key()
                .public_key()
                .fingerprint(russh::keys::HashAlg::Sha256)
                .to_string(),
        ],
    };
    for available in [false, true] {
        if available {
            agent.keys.lock().unwrap().push(key());
        }
        let (success, _, seen) = run_with_config(
            Scenario::AgentLimited,
            SshSessionConfig {
                agent_auth: true,
                agent_auth_policy: policy.clone(),
                agent_endpoint: agent.endpoint.clone(),
                ..Default::default()
            },
            vec![],
            false,
            Some(agent.environment.clone()),
        )
        .await;
        assert_eq!(success, available);
        if !available {
            assert!(!seen.iter().any(|event| event.starts_with("offer:")));
        }
    }
    assert_eq!(agent.signatures.load(Ordering::SeqCst), 1);
}
