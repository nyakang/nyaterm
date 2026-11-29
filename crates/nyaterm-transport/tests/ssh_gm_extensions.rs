//! Product-pinned PKCS#8 and CBC acceptance checks. No private fixtures are committed.
use nyaterm_core::SecretString;
use nyaterm_transport::ssh_execution::exec_ssh_command;
use nyaterm_transport::ssh_keys::{PublicKeyCopyError, derive_public_key_for_copy};
use nyaterm_transport::{
    SshAlgorithmMode, SshAlgorithmPreferences, SshHostKey, SshHostKeyDecision, SshHostKeyVerifier,
    SshKeyAuthConfig, SshSessionConfig,
};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os("GM_EXT_FIXTURES").unwrap())
}
fn imported(name: &str) -> SecretString {
    fs::read_to_string(root().join("imported").join(name))
        .unwrap()
        .into()
}

#[test]
#[ignore = "requires scripts/test/ssh-gm/extensions/run.py"]
fn pkcs8_copy_and_independent_openssl_formats() {
    let password: SecretString = fs::read_to_string(root().join("password")).unwrap().into();
    let expected = derive_public_key_for_copy(imported("plain.pem").expose_secret(), None).unwrap();
    assert!(expected.starts_with("sm2 "));
    fs::write(root().join("client.pub"), &expected).unwrap();
    for stem in ["plain", "aes256-sha256", "aes128-sha256", "scrypt-aes256"] {
        for extension in ["pem", "der"] {
            let content = imported(&format!("{stem}.{extension}"));
            let pass = (stem != "plain").then_some(password.expose_secret());
            assert_eq!(
                derive_public_key_for_copy(content.expose_secret(), pass).unwrap(),
                expected
            );
            if pass.is_some() {
                assert_eq!(
                    derive_public_key_for_copy(content.expose_secret(), None),
                    Err(PublicKeyCopyError::PassphraseRequired)
                );
                assert_eq!(
                    derive_public_key_for_copy(
                        content.expose_secret(),
                        Some("wrong fixture passphrase")
                    ),
                    Err(PublicKeyCopyError::DecryptionFailed)
                );
            }
        }
    }
    for name in ["aes256-sha1.pem", "sm4-sha256.pem"] {
        let content: SecretString = fs::read_to_string(root().join(name)).unwrap().into();
        assert_eq!(
            derive_public_key_for_copy(content.expose_secret(), Some(password.expose_secret())),
            Err(PublicKeyCopyError::InvalidPrivateKey)
        );
    }
}

struct PinnedHost(String);
impl SshHostKeyVerifier for PinnedHost {
    fn verify(&self, key: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        Ok(if key.key_type == "sm2" && key.key_base64 == self.0 {
            SshHostKeyDecision::Accept
        } else {
            SshHostKeyDecision::Reject("unexpected fixture key".into())
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires scripts/test/ssh-gm/extensions/run.py"]
async fn sm4_cbc_persisted_pkcs8_keys_authenticate() {
    let password: SecretString = fs::read_to_string(root().join("password")).unwrap().into();
    let host = fs::read_to_string(root().join("host.pub"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    for stem in ["plain", "aes256-sha256", "aes128-sha256", "scrypt-aes256"] {
        for extension in ["pem", "der"] {
            let config = SshSessionConfig {
                host: "127.0.0.1".into(),
                port: std::env::var("GM_EXT_PORT").unwrap().parse().unwrap(),
                username: "fixture".into(),
                key_auth: Some(SshKeyAuthConfig {
                    key_data: imported(&format!("{stem}.{extension}")),
                    passphrase: (stem != "plain").then(|| password.clone()),
                    cert_data: None,
                }),
                host_key_verifier: Some(Arc::new(PinnedHost(host.clone()))),
                ssh_algorithms: Some(SshAlgorithmPreferences {
                    mode: SshAlgorithmMode::Custom,
                    kex: vec!["sm2-sm3".into()],
                    ciphers: vec!["sm4-cbc".into()],
                    macs: vec!["hmac-sm3".into()],
                    host_keys: vec!["sm2".into()],
                }),
                ..Default::default()
            };
            let output = exec_ssh_command(
                config,
                b"dd if=/dev/zero bs=1024 count=1024 2>/dev/null; printf after-rekey".to_vec(),
                Duration::from_secs(60),
            )
            .await
            .unwrap();
            assert_eq!(output.exit_status, Some(0));
            assert_eq!(output.stdout.len(), 1024 * 1024 + "after-rekey".len());
            assert!(
                output.stdout.as_bytes()[..1024 * 1024]
                    .iter()
                    .all(|byte| *byte == 0)
            );
            assert!(output.stdout.ends_with("after-rekey"));
        }
    }
}

impl russh::client::Handler for PinnedHost {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(
            matches!(key, russh::keys::PublicKeyOrCertificate::PublicKey { key, .. }
            if key.to_openssh().is_ok_and(|line| line.split_whitespace().nth(1) == Some(self.0.as_str()))),
        )
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires scripts/test/ssh-gm/extensions/run.py"]
async fn sm4_cbc_client_rekeys_preserve_exec_channels() {
    use russh::keys::{Algorithm, PrivateKeyWithHashAlg};
    use russh::{ChannelMsg, Preferred, cipher, client, kex, mac};
    use std::borrow::Cow;
    let host = fs::read_to_string(root().join("host.pub"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_owned();
    let key = russh::keys::decode_secret_key(imported("plain.der").expose_secret(), None).unwrap();
    let config = client::Config {
        preferred: Preferred {
            kex: Cow::Owned(vec![kex::SM2_SM3]),
            key: Cow::Owned(vec![Algorithm::Sm2]),
            cipher: Cow::Owned(vec![cipher::SM4_CBC]),
            mac: Cow::Owned(vec![mac::HMAC_SM3]),
            ..Default::default()
        },
        ..Default::default()
    };
    tokio::time::timeout(Duration::from_secs(90), async {
        let mut handle = client::connect(
            Arc::new(config),
            (
                "127.0.0.1",
                std::env::var("GM_EXT_PORT")
                    .unwrap()
                    .parse::<u16>()
                    .unwrap(),
            ),
            PinnedHost(host),
        )
        .await
        .unwrap();
        assert!(
            handle
                .authenticate_publickey("fixture", PrivateKeyWithHashAlg::new(Arc::new(key), None))
                .await
                .unwrap()
                .success()
        );
        for _ in 0..3 {
            handle.rekey_soon().await.unwrap();
            let mut channel = handle.channel_open_session().await.unwrap();
            channel
                .exec(true, "printf after-client-rekey")
                .await
                .unwrap();
            let mut output = Vec::new();
            while let Some(message) = channel.wait().await {
                if let ChannelMsg::Data { data } = message {
                    output.extend_from_slice(&data);
                }
            }
            assert_eq!(output, b"after-client-rekey");
        }
        handle
            .disconnect(russh::Disconnect::ByApplication, "done", "")
            .await
            .unwrap();
    })
    .await
    .unwrap();
}
