//! Opt-in interoperability probe for scripts/test/ssh-gm/run.py.
use nyaterm_transport::ssh_execution::exec_ssh_command;
use nyaterm_transport::{
    SshAlgorithmMode, SshAlgorithmPreferences, SshHostKey, SshHostKeyDecision, SshHostKeyVerifier,
    SshKeyAuthConfig, SshSessionConfig, supported_ssh_algorithms,
    validate_ssh_algorithm_preferences,
};
use std::sync::Arc;
use std::time::Duration;

struct PinnedFixtureKey(String, String);

impl SshHostKeyVerifier for PinnedFixtureKey {
    fn verify(&self, key: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        if key.key_type == self.0 && key.key_base64 == self.1 {
            Ok(SshHostKeyDecision::Accept)
        } else {
            Ok(SshHostKeyDecision::Reject("unexpected fixture key".into()))
        }
    }
}

fn config(port_variable: &str) -> SshSessionConfig {
    let (key_type, key_variable) = if port_variable == "NYATERM_GM_PORT" {
        ("sm2", "NYATERM_GM_HOST_KEY")
    } else {
        ("ssh-ed25519", "NYATERM_GM_BASELINE_KEY")
    };
    SshSessionConfig {
        host: "127.0.0.1".into(),
        port: std::env::var(port_variable).unwrap().parse().unwrap(),
        username: "fixture".into(),
        password: Some(std::env::var("NYATERM_GM_PASSWORD").unwrap().into()),
        host_key_verifier: Some(Arc::new(PinnedFixtureKey(
            key_type.into(),
            std::env::var(key_variable).unwrap(),
        ))),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires disposable openEuler SSH fixture; use scripts/test/ssh-gm/run.py"]
async fn openeuler_explicit_gm_password_and_sm2_keys() {
    for mode in [SshAlgorithmMode::Compatible, SshAlgorithmMode::Secure] {
        let mut standard = config("NYATERM_GM_BASELINE_PORT");
        standard.ssh_algorithms = Some(SshAlgorithmPreferences {
            mode,
            ..Default::default()
        });
        let output = exec_ssh_command(
            standard,
            b"printf nyaterm-standard-ok".to_vec(),
            Duration::from_secs(15),
        )
        .await
        .expect("ordinary SSH password authentication and exec");
        assert_eq!(output.exit_status, Some(0));
        assert_eq!(output.stdout, "nyaterm-standard-ok");

        let mut gm = config("NYATERM_GM_PORT");
        gm.ssh_algorithms = Some(SshAlgorithmPreferences {
            mode,
            ..Default::default()
        });
        let error = exec_ssh_command(gm, b"true".to_vec(), Duration::from_secs(15))
            .await
            .expect_err("default preferences must reject a GM-only peer");
        // The application connection adapter currently turns russh's error into text.
        let diagnostic = format!("{error:#}");
        assert!(
            diagnostic.contains("No common Kex algorithm") && diagnostic.contains("sm2-sm3"),
            "expected an algorithm-negotiation error, got {error:#}"
        );
    }

    let preset = &supported_ssh_algorithms().gm;
    let mut gm = config("NYATERM_GM_PORT");
    gm.host_key_verifier = Some(Arc::new(PinnedFixtureKey(
        "sm2".into(),
        std::env::var("NYATERM_GM_HOST_KEY").unwrap(),
    )));
    gm.ssh_algorithms = Some(SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: preset.kex.clone(),
        ciphers: std::env::var("NYATERM_GM_CIPHER")
            .map(|cipher| vec![cipher])
            .unwrap_or_else(|_| preset.ciphers.clone()),
        macs: preset.macs.clone(),
        host_keys: preset.host_keys.clone(),
    });
    validate_ssh_algorithm_preferences(gm.ssh_algorithms.as_ref()).unwrap();
    for auth in ["password", "plain", "encrypted"] {
        let mut connection = gm.clone();
        if auth != "password" {
            connection.password = None;
            let variable = if auth == "plain" {
                "NYATERM_GM_PRIVATE_KEY"
            } else {
                "NYATERM_GM_ENCRYPTED_KEY"
            };
            let public = nyaterm_core::ssh_keys::derive_public_key_for_copy(
                &std::env::var(variable).unwrap(),
            )
            .expect("copy public key without decrypting the container");
            assert!(public.starts_with("sm2 "));
            connection.key_auth = Some(SshKeyAuthConfig {
                key_data: std::env::var(variable).unwrap().into(),
                passphrase: (auth == "encrypted")
                    .then(|| std::env::var("NYATERM_GM_KEY_PASSPHRASE").unwrap().into()),
                cert_data: None,
            });
        }
        let output = exec_ssh_command(
            connection,
            b"printf nyaterm-gm-ok".to_vec(),
            Duration::from_secs(20),
        )
        .await
        .unwrap_or_else(|e| panic!("GM {auth} login failed: {e:#}"));
        assert_eq!(output.stdout, "nyaterm-gm-ok");
        assert_eq!(output.exit_status, Some(0));
    }
    let bulk = exec_ssh_command(
        gm.clone(),
        b"dd if=/dev/zero bs=1024 count=1024 2>/dev/null".to_vec(),
        Duration::from_secs(40),
    )
    .await
    .expect("server-initiated rekey during bulk exec");
    assert_eq!(bulk.stdout.as_bytes(), vec![0; 1024 * 1024]);
    assert_eq!(bulk.exit_status, Some(0));
    let mut wrong = gm.clone();
    wrong.password = Some("invalid fixture password".into());
    assert!(
        exec_ssh_command(wrong, b"true".to_vec(), Duration::from_secs(20))
            .await
            .is_err()
    );
    let mut wrong = gm.clone();
    wrong.host_key_verifier = Some(Arc::new(PinnedFixtureKey("sm2".into(), "mismatch".into())));
    assert!(
        exec_ssh_command(wrong, b"true".to_vec(), Duration::from_secs(20))
            .await
            .is_err()
    );
    let mut cbc = gm.ssh_algorithms.clone().unwrap();
    cbc.ciphers = vec!["sm4-cbc".into()];
    validate_ssh_algorithm_preferences(Some(&cbc)).unwrap();
}

#[test]
#[ignore = "requires disposable openEuler SSH fixture; use scripts/test/ssh-gm/run.py"]
fn gm_terminal_and_exec_share_a_connection_across_rekey() {
    use nyaterm_transport::ssh_execution::SshExecService;
    use nyaterm_transport::{SessionEvent, SessionManager, open_ssh_multiplex_handle};
    use std::time::Instant;
    let mut gm = config("NYATERM_GM_PORT");
    gm.host_key_verifier = Some(Arc::new(PinnedFixtureKey(
        "sm2".into(),
        std::env::var("NYATERM_GM_HOST_KEY").unwrap(),
    )));
    let preset = &supported_ssh_algorithms().gm;
    gm.ssh_algorithms = Some(SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: preset.kex.clone(),
        ciphers: std::env::var("NYATERM_GM_CIPHER")
            .map(|cipher| vec![cipher])
            .unwrap_or_else(|_| preset.ciphers.clone()),
        macs: preset.macs.clone(),
        host_keys: preset.host_keys.clone(),
    });
    gm.deferred_pty = false;
    gm.terminal_shell_integration = false;
    let multiplex = open_ssh_multiplex_handle(gm.clone()).unwrap();
    let sessions = SessionManager::new();
    let session = sessions
        .create_ssh_session_with_multiplex(gm.clone(), multiplex.clone())
        .unwrap();
    // The marker is split in the command so terminal echo cannot satisfy the assertion.
    sessions
        .write(&session.id, b"printf 'gm-terminal-%s\n' ready\n")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut output = Vec::new();
    while Instant::now() < deadline {
        if let Some(event) = sessions.try_recv_event().unwrap() {
            match event {
                SessionEvent::Output { data, .. } => output.extend(data),
                SessionEvent::Error { message, .. } => panic!("fixture terminal failed: {message}"),
                _ => {}
            }
        }
        if output
            .windows(b"gm-terminal-ready".len())
            .any(|bytes| bytes == b"gm-terminal-ready")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        output
            .windows(b"gm-terminal-ready".len())
            .any(|bytes| bytes == b"gm-terminal-ready")
    );
    let exec = SshExecService::with_multiplex(gm, multiplex.clone()).unwrap();
    let bulk = exec
        .run_command(
            "dd if=/dev/zero bs=1024 count=1024 2>/dev/null",
            Duration::from_secs(40),
        )
        .unwrap();
    assert_eq!(bulk.stdout.as_bytes(), vec![0; 1024 * 1024]);
    assert_eq!(
        exec.run_command("printf after-rekey", Duration::from_secs(15))
            .unwrap()
            .stdout,
        "after-rekey"
    );
    assert!(!multiplex.is_closed());
    sessions.close(&session.id).unwrap();
    multiplex.disconnect().unwrap();
}
