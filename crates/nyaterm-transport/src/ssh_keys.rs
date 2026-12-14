//! SSH key generation and conversion using the same codecs as authentication.
mod material;
use base64::Engine as _;
pub use material::{
    GeneratedSshKey, SshKeyAlgorithm, SshKeyError, SshPrivateKeyFormat, export_private_key,
    generate_ssh_key,
};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PublicKeyCopyError {
    #[error("a passphrase is required to read this public key")]
    PassphraseRequired,
    #[error("could not decrypt the private key; check the passphrase and file")]
    DecryptionFailed,
    #[error("invalid or unsupported private key")]
    InvalidPrivateKey,
}

pub fn derive_public_key_for_copy(
    content: &str,
    passphrase: Option<&str>,
) -> Result<String, PublicKeyCopyError> {
    if let Ok(public) = nyaterm_core::ssh_keys::derive_public_key_for_copy(content) {
        return Ok(public);
    }
    let encrypted = content
        .lines()
        .any(|line| line.trim() == "-----BEGIN ENCRYPTED PRIVATE KEY-----");
    if encrypted {
        // russh also accepts legacy MIME-width PEM lines. Do not narrow that
        // contract to the strict PEM reader's 64-column wrapping requirement.
        let body = zeroize::Zeroizing::new(
            content
                .lines()
                .skip_while(|line| line.trim() != "-----BEGIN ENCRYPTED PRIVATE KEY-----")
                .skip(1)
                .take_while(|line| !line.trim().starts_with("-----END "))
                .map(str::trim)
                .collect::<String>(),
        );
        let document = zeroize::Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(body.as_bytes())
                .map_err(|_| PublicKeyCopyError::InvalidPrivateKey)?,
        );
        pkcs8::EncryptedPrivateKeyInfoRef::try_from(document.as_slice())
            .map_err(|_| PublicKeyCopyError::InvalidPrivateKey)?;
        if passphrase.is_none() {
            return Err(PublicKeyCopyError::PassphraseRequired);
        }
    }
    let key = russh::keys::decode_secret_key(content, passphrase).map_err(|error| match error {
        russh::keys::Error::KeyIsEncrypted => PublicKeyCopyError::PassphraseRequired,
        russh::keys::Error::Pkcs8(pkcs8::Error::EncryptedPrivateKey(
            pkcs8::pkcs5::Error::DecryptFailed,
        )) if encrypted => PublicKeyCopyError::DecryptionFailed,
        // A wrong password can occasionally produce valid CBC padding. Once the
        // outer envelope is validated, invalid decrypted DER is still a retryable
        // decryption failure, not proof of an unsupported key format.
        russh::keys::Error::Der(_) | russh::keys::Error::Pkcs8(pkcs8::Error::Asn1(_))
            if encrypted =>
        {
            PublicKeyCopyError::DecryptionFailed
        }
        _ => PublicKeyCopyError::InvalidPrivateKey,
    })?;
    key.public_key()
        .to_openssh()
        .map_err(|_| PublicKeyCopyError::InvalidPrivateKey)
}

#[cfg(test)]
mod tests {
    use super::{PublicKeyCopyError, derive_public_key_for_copy};
    use russh::keys::{Algorithm, PrivateKey, ssh_key::LineEnding};

    #[test]
    fn pkcs8_copy_uses_passphrase_but_openssh_copy_does_not() {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let mut plain = Vec::new();
        russh::keys::encode_pkcs8_pem(&key, &mut plain).unwrap();
        let plain = zeroize::Zeroizing::new(String::from_utf8(plain).unwrap());
        let public = key.public_key().to_openssh().unwrap();
        assert_eq!(derive_public_key_for_copy(&plain, None).unwrap(), public);
        assert_eq!(
            derive_public_key_for_copy(&plain, Some("unused saved passphrase")).unwrap(),
            public
        );
        let mut encrypted = Vec::new();
        russh::keys::encode_pkcs8_pem_encrypted(&key, b"fixture", 2048, &mut encrypted).unwrap();
        let encrypted = zeroize::Zeroizing::new(String::from_utf8(encrypted).unwrap());
        assert_eq!(
            derive_public_key_for_copy(&encrypted, None),
            Err(PublicKeyCopyError::PassphraseRequired)
        );
        assert_eq!(
            derive_public_key_for_copy(&encrypted, Some("wrong")),
            Err(PublicKeyCopyError::DecryptionFailed)
        );
        assert_eq!(
            derive_public_key_for_copy(&encrypted, Some("fixture")).unwrap(),
            public
        );
        let openssh = key
            .encrypt(&mut rand::rng(), "fixture")
            .unwrap()
            .to_openssh(LineEnding::LF)
            .unwrap();
        assert_eq!(derive_public_key_for_copy(&openssh, None).unwrap(), public);
        let malformed = "-----BEGIN PRIVATE KEY-----\ninvalid\n-----END PRIVATE KEY-----";
        assert_eq!(
            derive_public_key_for_copy(malformed, None),
            Err(PublicKeyCopyError::InvalidPrivateKey)
        );
        let malformed = malformed.replace("PRIVATE KEY", "ENCRYPTED PRIVATE KEY");
        assert_eq!(
            derive_public_key_for_copy(&malformed, None),
            Err(PublicKeyCopyError::InvalidPrivateKey)
        );
    }
}
