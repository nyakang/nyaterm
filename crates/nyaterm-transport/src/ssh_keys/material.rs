use nyaterm_core::SecretString;
use russh::keys::{
    Algorithm, PrivateKey, decode_secret_key,
    ssh_key::{HashAlg, LineEnding, private::RsaKeypair},
};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SshKeyAlgorithm {
    #[default]
    Ed25519,
    Rsa3072,
    Rsa4096,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SshPrivateKeyFormat {
    Original,
    #[default]
    OpenSsh,
    Pkcs8Pem,
}

pub struct GeneratedSshKey {
    pub private_key: SecretString,
    pub public_key: String,
    pub fingerprint: String,
    pub algorithm: SshKeyAlgorithm,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SshKeyError {
    #[error("invalid SSH public key comment")]
    InvalidComment,
    #[error("SSH key generation failed")]
    Generation,
    #[error("private key passphrase required")]
    PassphraseRequired,
    #[error("unable to unlock private key")]
    Decryption,
    #[error("unsupported private key conversion")]
    Unsupported,
    #[error("failed to encode SSH key")]
    Encoding,
}

pub fn generate_ssh_key(
    algorithm: SshKeyAlgorithm,
    comment: &str,
    passphrase: Option<&str>,
) -> Result<GeneratedSshKey, SshKeyError> {
    if comment.chars().any(char::is_control) {
        return Err(SshKeyError::InvalidComment);
    }
    let mut rng = rand::rng();
    let mut key = match algorithm {
        SshKeyAlgorithm::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519),
        SshKeyAlgorithm::Rsa3072 | SshKeyAlgorithm::Rsa4096 => {
            let bits = if algorithm == SshKeyAlgorithm::Rsa3072 {
                3072
            } else {
                4096
            };
            RsaKeypair::random(&mut rng, bits).and_then(|pair| PrivateKey::new(pair.into(), ""))
        }
    }
    .map_err(|_| SshKeyError::Generation)?;
    key.set_comment(comment);
    Ok(GeneratedSshKey {
        public_key: key
            .public_key()
            .to_openssh()
            .map_err(|_| SshKeyError::Encoding)?,
        fingerprint: key.public_key().fingerprint(HashAlg::Sha256).to_string(),
        private_key: openssh(&key, passphrase.filter(|p| !p.is_empty()))?,
        algorithm,
    })
}

fn openssh(key: &PrivateKey, password: Option<&str>) -> Result<SecretString, SshKeyError> {
    let encrypted;
    let key = if let Some(password) = password {
        encrypted = key
            .encrypt(&mut rand::rng(), password)
            .map_err(|_| SshKeyError::Encoding)?;
        &encrypted
    } else {
        key
    };
    let pem = key
        .to_openssh(LineEnding::LF)
        .map_err(|_| SshKeyError::Encoding)?;
    Ok(pem.as_str().into())
}

fn pkcs8_pem(key: &PrivateKey, password: Option<&str>) -> Result<SecretString, SshKeyError> {
    let der = Zeroizing::new(
        russh::keys::pkcs8::encode_pkcs8(key).map_err(|_| SshKeyError::Unsupported)?,
    );
    let mut info =
        pkcs8::PrivateKeyInfoRef::try_from(der.as_slice()).map_err(|_| SshKeyError::Encoding)?;
    // OpenSSL expects PKCS#8 v1, without the optional Ed25519 public key field.
    info.public_key = None;
    let (document, label) = if let Some(password) = password {
        let salt = rand::random::<[u8; 32]>();
        let iv = rand::random::<[u8; 16]>();
        let params =
            pkcs8::pkcs5::pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(600_000, &salt, iv)
                .map_err(|_| SshKeyError::Encoding)?;
        (
            info.encrypt_with_params(params, password)
                .map_err(|_| SshKeyError::Encoding)?,
            "ENCRYPTED PRIVATE KEY",
        )
    } else {
        (
            pkcs8::SecretDocument::encode_msg(&info).map_err(|_| SshKeyError::Encoding)?,
            "PRIVATE KEY",
        )
    };
    let pem = document
        .to_pem(label, pkcs8::LineEnding::LF)
        .map_err(|_| SshKeyError::Encoding)?;
    Ok(pem.as_str().into())
}

/// Preserve encryption even when the caller has a saved passphrase. Original
/// export also works for opaque imports and hardware-backed key references.
pub fn export_private_key(
    content: &str,
    format: SshPrivateKeyFormat,
    passphrase: Option<&str>,
) -> Result<SecretString, SshKeyError> {
    if content.trim().is_empty() {
        return Err(SshKeyError::Unsupported);
    }
    if format == SshPrivateKeyFormat::Original
        || (format == SshPrivateKeyFormat::OpenSsh && PrivateKey::from_openssh(content).is_ok())
    {
        let mut result = SecretString::from(content);
        // The vault historically trims text. OpenSSH requires a final newline.
        if !content.ends_with('\n') {
            result.expose_secret_mut().push('\n');
        }
        return Ok(result);
    }
    let (key, password) = match decode_secret_key(content, None) {
        Ok(key) => (key, None),
        Err(_) => {
            let protected = content.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
                || content.contains("Proc-Type: 4,ENCRYPTED")
                || content
                    .lines()
                    .any(|s| s.starts_with("Encryption: ") && s.trim() != "Encryption: none")
                || PrivateKey::from_openssh(content).is_ok_and(|key| key.is_encrypted());
            if !protected {
                return Err(SshKeyError::Unsupported);
            }
            let password = passphrase
                .filter(|p| !p.is_empty())
                .ok_or(SshKeyError::PassphraseRequired)?;
            (
                decode_secret_key(content, Some(password)).map_err(|_| SshKeyError::Decryption)?,
                Some(password),
            )
        }
    };
    match format {
        SshPrivateKeyFormat::Original => unreachable!(),
        SshPrivateKeyFormat::OpenSsh => openssh(&key, password),
        SshPrivateKeyFormat::Pkcs8Pem => pkcs8_pem(&key, password),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SshKeyAlgorithm, SshKeyError, SshPrivateKeyFormat, export_private_key, generate_ssh_key,
    };
    use russh::keys::{decode_secret_key, ssh_key::HashAlg};

    #[test]
    fn encrypted_conversion_preserves_identity_and_exact_password() {
        let password = Some("  合成 fixture  ");
        let key = generate_ssh_key(SshKeyAlgorithm::Ed25519, "fixture", password).unwrap();
        assert!(key.public_key.ends_with(" fixture"));
        let content = key.private_key.expose_secret().trim();
        for (pass, expected) in [
            (None, SshKeyError::PassphraseRequired),
            (Some("wrong"), SshKeyError::Decryption),
        ] {
            assert!(
                export_private_key(content, SshPrivateKeyFormat::Pkcs8Pem, pass).err()
                    == Some(expected)
            );
        }
        let pem = export_private_key(content, SshPrivateKeyFormat::Pkcs8Pem, password).unwrap();
        let converted = export_private_key(&pem, SshPrivateKeyFormat::OpenSsh, password).unwrap();
        let original = export_private_key(content, SshPrivateKeyFormat::Original, None).unwrap();
        assert!(original.ends_with('\n'));
        for data in [original, pem, converted] {
            assert!(decode_secret_key(&data, None).is_err());
            let loaded = decode_secret_key(&data, password).unwrap();
            assert_eq!(
                loaded.public_key().fingerprint(HashAlg::Sha256).to_string(),
                key.fingerprint
            );
        }
    }

    #[test]
    fn comments_cannot_add_another_public_key_line() {
        assert!(matches!(
            generate_ssh_key(SshKeyAlgorithm::Ed25519, "a\nb", None),
            Err(SshKeyError::InvalidComment)
        ));
        assert!(matches!(
            export_private_key("opaque", SshPrivateKeyFormat::Pkcs8Pem, None),
            Err(SshKeyError::Unsupported)
        ));
    }

    #[test]
    #[ignore = "requires ssh-keygen and openssl, exercises expensive RSA generation"]
    fn external_tools_read_exported_keys() {
        use std::{io::Write, process::Command};
        for algorithm in [
            SshKeyAlgorithm::Ed25519,
            SshKeyAlgorithm::Rsa3072,
            SshKeyAlgorithm::Rsa4096,
        ] {
            let key = generate_ssh_key(algorithm, "", None).unwrap();
            for format in [SshPrivateKeyFormat::OpenSsh, SshPrivateKeyFormat::Pkcs8Pem] {
                let data = export_private_key(&key.private_key, format, None).unwrap();
                let mut file = tempfile::NamedTempFile::new().unwrap();
                file.write_all(data.as_bytes()).unwrap();
                let output = if format == SshPrivateKeyFormat::OpenSsh {
                    Command::new("ssh-keygen")
                        .args(["-y", "-f"])
                        .arg(file.path())
                        .output()
                        .unwrap()
                } else {
                    Command::new("openssl")
                        .args(["pkey", "-pubout", "-in"])
                        .arg(file.path())
                        .output()
                        .unwrap()
                };
                assert!(output.status.success());
                if format == SshPrivateKeyFormat::OpenSsh {
                    assert_eq!(
                        String::from_utf8(output.stdout).unwrap().trim(),
                        key.public_key
                    );
                }
                assert_eq!(
                    decode_secret_key(&data, None)
                        .unwrap()
                        .public_key()
                        .to_openssh()
                        .unwrap(),
                    key.public_key
                );
            }
        }
    }
}
