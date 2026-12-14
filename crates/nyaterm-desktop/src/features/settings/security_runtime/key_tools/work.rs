use std::{
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use nyaterm_core::{SecretString, SshKey};
use nyaterm_transport::ssh_keys::{
    PublicKeyCopyError, SshKeyAlgorithm, SshKeyError, SshPrivateKeyFormat,
    derive_public_key_for_copy, export_private_key, generate_ssh_key,
};

use super::super::jobs::SecurityStoreProxy;
use crate::features::settings::key_tools::KeySummary;

pub(in crate::features::settings::security_runtime) enum Operation {
    SavePublic(String),
    Generate {
        name: String,
        comment: String,
        algorithm: SshKeyAlgorithm,
        remember: bool,
    },
    Export {
        snapshot: SshKey,
        public: bool,
    },
}

pub(in crate::features::settings::security_runtime) struct Request {
    pub operation: Operation,
    pub password: SecretString,
    pub format: SshPrivateKeyFormat,
}

pub(in crate::features::settings::security_runtime) struct Outcome {
    pub generated: Option<(Option<SshKey>, KeySummary)>,
    pub file: Result<bool, Failure>,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::features::settings::security_runtime) enum Failure {
    Invalid,
    Changed,
    Password,
    Unsupported,
    Exists,
    File,
    Generate,
    Mismatch,
}

impl Failure {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Invalid => "securityAuth.invalidKeyFields",
            Self::Changed => "securityAuth.keyChanged",
            Self::Password => "securityAuth.exportPassphrase",
            Self::Unsupported => "securityAuth.conversionFailed",
            Self::Exists => "securityAuth.keyFileExists",
            Self::File => "securityAuth.keyFileFailed",
            Self::Generate => "securityAuth.generationFailed",
            Self::Mismatch => "securityAuth.passwordMismatch",
        }
    }
}

impl From<SshKeyError> for Failure {
    fn from(error: SshKeyError) -> Self {
        match error {
            SshKeyError::PassphraseRequired | SshKeyError::Decryption => Self::Password,
            SshKeyError::Unsupported => Self::Unsupported,
            SshKeyError::InvalidComment => Self::Invalid,
            _ => Self::Generate,
        }
    }
}

pub(in crate::features::settings::security_runtime) fn validate(
    name: &str,
    comment: &str,
    passphrase: &str,
    confirm: &str,
) -> Result<(), Failure> {
    if name.trim().is_empty() || comment.chars().any(char::is_control) {
        return Err(Failure::Invalid);
    }
    if passphrase != confirm {
        return Err(Failure::Mismatch);
    }
    Ok(())
}

impl Request {
    pub fn run(
        self,
        store: SecurityStoreProxy,
        path: Option<&Path>,
        active: &AtomicBool,
    ) -> Result<Outcome, Failure> {
        let password = (!self.password.is_empty()).then_some(self.password.expose_secret());
        let check = || {
            if active.load(Ordering::Acquire) {
                Ok(())
            } else {
                Err(Failure::Changed)
            }
        };
        check()?;
        match self.operation {
            // The encrypted OpenSSH envelope exposes the key but hides its comment.
            Operation::SavePublic(public) => {
                write_key(
                    path.ok_or(Failure::File)?,
                    format!("{public}\n").as_bytes(),
                    check,
                )?;
                Ok(Outcome {
                    generated: None,
                    file: Ok(true),
                })
            }
            Operation::Generate {
                name,
                comment,
                algorithm,
                remember,
            } => {
                let pair = generate_ssh_key(algorithm, &comment, password)?;
                let draft = SshKey {
                    id: String::new(),
                    name: name.clone(),
                    sort_order: 0,
                    key: Some(pair.private_key.clone()),
                    cert: None,
                    passphrase: password.filter(|_| remember).map(SecretString::from),
                    key_file_path: None,
                    cert_file_path: None,
                    has_key_data: false,
                    has_cert_data: false,
                };
                check()?;
                let id = store.save_ssh_key(draft).map_err(|_| Failure::Generate)?;
                let summary = KeySummary {
                    name,
                    public: pair.public_key,
                    fingerprint: pair.fingerprint,
                };
                // Once committed, an export failure must never offer to generate the same key again.
                let file = path
                    .map(|path| {
                        let data = export_private_key(&pair.private_key, self.format, password)?;
                        write_key(path, data.as_bytes(), check)
                    })
                    .transpose()
                    .map(|done| done.is_some());
                Ok(Outcome {
                    generated: Some((store.stored_key(id).ok().flatten(), summary)),
                    file,
                })
            }
            Operation::Export { snapshot, public } => {
                let revision = store.ssh_key_revision().map_err(|_| Failure::Changed)?;
                if store
                    .stored_key(snapshot.id.clone())
                    .map_err(|_| Failure::Changed)?
                    .as_ref()
                    != Some(&snapshot)
                {
                    return Err(Failure::Changed);
                }
                let key = store
                    .load_decrypted_ssh_key_by_id(&snapshot.id)
                    .map_err(|_| Failure::Changed)?
                    .ok_or(Failure::Changed)?;
                let data = key.key_data.ok_or(Failure::Unsupported)?;
                let password = password.or(key.passphrase.as_deref());
                let output = if public {
                    let public =
                        derive_public_key_for_copy(&data, password).map_err(|e| match e {
                            PublicKeyCopyError::InvalidPrivateKey => Failure::Unsupported,
                            _ => Failure::Password,
                        })?;
                    SecretString::from(format!("{public}\n"))
                } else {
                    export_private_key(&data, self.format, password)?
                };
                write_key(path.ok_or(Failure::File)?, output.as_bytes(), || {
                    if store.ssh_key_revision().ok() != Some(revision) {
                        return Err(Failure::Changed);
                    }
                    check()
                })?;
                Ok(Outcome {
                    generated: None,
                    file: Ok(true),
                })
            }
        }
    }
}

fn write_key(
    path: &Path,
    data: &[u8],
    authorize: impl FnOnce() -> Result<(), Failure>,
) -> Result<(), Failure> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Failure::File)?)
        .map_err(|_| Failure::File)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|_| Failure::File)?;
    }
    #[cfg(windows)]
    crate::platform::windows_acl::set_current_user_only(file.path(), false)
        .map_err(|_| Failure::File)?;
    file.write_all(data)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| Failure::File)?;
    authorize()?;
    file.persist_noclobber(path).map_err(|err| {
        if err.error.kind() == io::ErrorKind::AlreadyExists {
            Failure::Exists
        } else {
            Failure::File
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::super::jobs::SecurityStoreLocation;
    use super::{Failure, Operation, Request, validate, write_key};
    use nyaterm_store::{ConnectionStore, StoreRuntime};
    use nyaterm_transport::ssh_keys::{
        SshKeyAlgorithm, SshPrivateKeyFormat, derive_public_key_for_copy,
    };
    use std::sync::atomic::AtomicBool;

    #[test]
    fn failed_file_export_keeps_the_same_encrypted_key_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let runtime =
            StoreRuntime::spawn_opened(ConnectionStore::open(dir.path()).unwrap()).unwrap();
        let location = SecurityStoreLocation::new(runtime.blocking_client());
        let path = dir.path().join("existing");
        std::fs::write(&path, b"unchanged").unwrap();
        let active = AtomicBool::new(true);
        let request = Request {
            operation: Operation::Generate {
                name: "fixture".into(),
                comment: "fixture".into(),
                algorithm: SshKeyAlgorithm::Ed25519,
                remember: false,
            },
            password: " fixture ".into(),
            format: SshPrivateKeyFormat::OpenSsh,
        };
        let outcome = request
            .run(location.open().unwrap(), Some(&path), &active)
            .unwrap();
        assert_eq!(outcome.file, Err(Failure::Exists));
        assert_eq!(std::fs::read(&path).unwrap(), b"unchanged");
        let (snapshot, summary) = outcome.generated.unwrap();
        let snapshot = snapshot.unwrap();
        let store = location.open().unwrap();
        let loaded = store
            .load_decrypted_ssh_key_by_id(&snapshot.id)
            .unwrap()
            .unwrap();
        assert!(loaded.passphrase.is_none());
        let key = loaded.key_data.unwrap();
        assert!(russh::keys::decode_secret_key(&key, None).is_err());
        assert!(russh::keys::decode_secret_key(&key, Some(" fixture ")).is_ok());
        assert!(snapshot.key.as_ref() != Some(&key));
        let retry = Request {
            operation: Operation::Export {
                snapshot,
                public: false,
            },
            password: Default::default(),
            format: SshPrivateKeyFormat::Original,
        };
        let out = dir.path().join("retry");
        retry
            .run(location.open().unwrap(), Some(&out), &active)
            .unwrap();
        let exported = nyaterm_core::SecretString::from(std::fs::read_to_string(out).unwrap());
        assert_eq!(
            derive_public_key_for_copy(&exported, None).unwrap(),
            derive_public_key_for_copy(&key, None).unwrap()
        );
        let unlocked = russh::keys::decode_secret_key(&exported, Some(" fixture ")).unwrap();
        assert_eq!(unlocked.public_key().to_openssh().unwrap(), summary.public);
        let public_file = dir.path().join("retry.pub");
        Request {
            operation: Operation::SavePublic(summary.public.clone()),
            password: Default::default(),
            format: Default::default(),
        }
        .run(location.open().unwrap(), Some(&public_file), &active)
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(public_file).unwrap(),
            format!("{}\n", summary.public)
        );
        assert_eq!(store.list_ssh_keys().unwrap().len(), 1);
    }

    #[test]
    fn generation_requires_exact_confirmation_and_a_single_line_comment() {
        assert_eq!(validate(" ", "", "", ""), Err(Failure::Invalid));
        assert_eq!(validate("a", "b\nc", "", ""), Err(Failure::Invalid));
        assert_eq!(validate("a", "", " x ", "x"), Err(Failure::Mismatch));
        assert!(validate("a", "", " x ", " x ").is_ok());
    }
    #[test]
    fn publication_is_private_cancellable_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key");
        assert_eq!(
            write_key(&path, b"first", || Err(Failure::Changed)),
            Err(Failure::Changed)
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        write_key(&path, b"first", || Ok(())).unwrap();
        assert_eq!(write_key(&path, b"second", || Ok(())), Err(Failure::Exists));
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        #[cfg(windows)]
        crate::platform::windows_acl::assert_current_user_only(&path, false);
    }
}
