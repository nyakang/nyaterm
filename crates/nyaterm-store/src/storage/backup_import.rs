//! Read a `.nya` backup as an import source for the connection wizard.
//!
//! A backup is a whole-profile snapshot, so it can also be restored over the
//! profile. The wizard does not do that: it treats the file like any other
//! source and plans the connections, accounts, SSH keys and terminal
//! credentials inside it against the current catalog, so the user decides
//! record by record and nothing is replaced behind their back.
//!
//! The snapshot is encrypted with the password the backup was written with, and
//! it carries the source vault key wrapped by that same password. Reading the
//! import therefore needs the file password only; the current device's master
//! password plays no part.

use std::collections::HashMap;
use std::path::Path;

use nyaterm_core::{
    CredentialCrypto, Group, OtpEntry, PortableSnapshotError, PreparedSessionConnection,
    PreparedSessionImport, ProxyConfig, ProxyGroup, RawPortableSnapshot, SavedConnection,
    SavedCredential, SavedPassword, SecretString, SessionsConfig, SshKey,
};
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::portable_codec::decode_encrypted_raw_portable_snapshot;

use super::config_backup::{MAX_CONFIG_BACKUP_BYTES, read_config_backup_bytes};
use super::{StorageError, decrypt_legacy_plaintext_secret};

/// A backup that could not become an import.
#[derive(Debug, Error)]
pub enum BackupImportError {
    /// The file opened, but the password did not decrypt it.
    #[error("NyaTerm backup password is incorrect or the file is damaged")]
    PasswordRejected,
    #[error("{0}")]
    Storage(#[from] StorageError),
}

impl BackupImportError {
    /// Whether the user should simply try another password.
    pub fn password_rejected(&self) -> bool {
        matches!(self, Self::PasswordRejected)
    }
}

/// What a backup contributes to the wizard.
pub struct BackupImportSource {
    pub prepared: PreparedSessionImport,
    /// Secrets that were present but did not decode, so the caller can warn
    /// instead of importing half-filled records as if the file had none.
    pub unreadable_secrets: usize,
}

impl std::fmt::Debug for BackupImportSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BackupImportSource")
            .field("prepared", &self.prepared)
            .field("unreadable_secrets", &self.unreadable_secrets)
            .finish()
    }
}

/// Decrypt one backup and turn its records into a prepared import.
pub fn prepare_backup_import(
    path: &Path,
    password: &str,
) -> Result<BackupImportSource, BackupImportError> {
    if password.is_empty() {
        return Err(BackupImportError::PasswordRejected);
    }
    let bytes = read_config_backup_bytes(path, MAX_CONFIG_BACKUP_BYTES, || false)?;
    let snapshot = decode_encrypted_raw_portable_snapshot(&bytes, password).map_err(|error| {
        if is_decrypt_failure(&error) {
            BackupImportError::PasswordRejected
        } else {
            BackupImportError::Storage(StorageError::PortableSnapshot(error))
        }
    })?;

    let mut vault = VaultReader::new(&snapshot, password)?;
    let prepared = snapshot_into_import(&snapshot, &mut vault)?;
    Ok(BackupImportSource {
        prepared,
        unreadable_secrets: vault.unreadable,
    })
}

/// Only an authentication failure means the password was wrong; a corrupt or
/// unsupported file must not read as "try another password".
fn is_decrypt_failure(error: &PortableSnapshotError) -> bool {
    matches!(
        error,
        PortableSnapshotError::Decrypt { .. } | PortableSnapshotError::CiphertextTooShort
    )
}

/// Decrypts the vault-protected fields of a snapshot with the file password.
struct VaultReader {
    crypto: Option<CredentialCrypto>,
    token: Option<String>,
    unreadable: usize,
}

impl VaultReader {
    fn new(snapshot: &RawPortableSnapshot, password: &str) -> Result<Self, BackupImportError> {
        let token: Option<Option<String>> = snapshot
            .entities
            .get("master_key_token")
            .map(|raw| serde_json::from_str(raw))
            .transpose()
            .map_err(StorageError::from)?;
        let Some(token) = token.flatten().filter(|token| !token.trim().is_empty()) else {
            // No vault key: the secrets in the file were written by a build that
            // kept them as plain text.
            return Ok(Self {
                crypto: None,
                token: None,
                unreadable: 0,
            });
        };
        let crypto = CredentialCrypto::new(None, Some(password.to_owned().into()));
        // Prove the key unwraps once, so a wrong password is reported as such
        // instead of turning every record into an unreadable one.
        crypto
            .encrypt_secret(&token, "")
            .map_err(|_| BackupImportError::PasswordRejected)?;
        Ok(Self {
            crypto: Some(crypto),
            token: Some(token),
            unreadable: 0,
        })
    }

    fn secret(&mut self, value: &mut Option<SecretString>) {
        let Some(current) = value.clone().filter(|value| !value.is_empty()) else {
            return;
        };
        let Some(crypto) = self.crypto.as_ref() else {
            return;
        };
        match decrypt_legacy_plaintext_secret(crypto, self.token.as_deref(), &current) {
            Ok(plain) => *value = Some(plain),
            Err(_) => {
                self.unreadable += 1;
                *value = None;
            }
        }
    }
}

fn snapshot_into_import(
    snapshot: &RawPortableSnapshot,
    vault: &mut VaultReader,
) -> Result<PreparedSessionImport, StorageError> {
    let mut sessions: SessionsConfig = entity(snapshot, "sessions")?;
    let paths = group_paths(&sessions.groups);

    let mut connections = Vec::with_capacity(sessions.connections.len());
    for connection in &sessions.connections {
        let mut saved = connection.clone();
        decrypt_connection(&mut saved, vault);
        let group_path = saved
            .group_id
            .as_deref()
            .and_then(|id| paths.get(id))
            .cloned();
        connections.push(PreparedSessionConnection {
            name: saved.name.clone(),
            config: saved.config.clone(),
            group_path,
            description: saved.description.clone(),
            sort_order: saved.sort_order,
            icon: saved.icon.clone(),
            auth: saved.auth.clone(),
            saved: Some(saved),
        });
    }

    let mut groups = paths
        .into_values()
        .filter(|path| !path.is_empty())
        .collect::<Vec<_>>();
    groups.sort();
    groups.dedup();

    let mut passwords: Vec<SavedPassword> = entity_array(snapshot, "passwords", "passwords")?;
    for password in &mut passwords {
        vault.secret(&mut password.password);
    }

    let mut ssh_keys: Vec<SshKey> = entity_array(snapshot, "keys", "keys")?;
    for key in &mut ssh_keys {
        vault.secret(&mut key.key);
        vault.secret(&mut key.cert);
        vault.secret(&mut key.passphrase);
    }

    let mut credentials: Vec<SavedCredential> =
        entity_array(snapshot, "credentials", "credentials")?;
    for credential in &mut credentials {
        vault.secret(&mut credential.password);
    }

    // These entities were added after the first portable backup schema. Older
    // backups simply omit them and therefore contribute no auxiliary records.
    let mut otp_entries: Vec<OtpEntry> = optional_entity_array(snapshot, "otp", "entries")?;
    for entry in &mut otp_entries {
        vault.secret(&mut entry.secret);
        entry.has_secret = false;
    }
    // Proxy passwords are deliberately plaintext inside the encrypted .nya
    // envelope for released-reader compatibility. They must not be passed
    // through the source vault a second time.
    let proxies: Vec<ProxyConfig> = optional_plain_array(snapshot, "proxies")?;
    let proxy_groups: Vec<ProxyGroup> = optional_plain_array(snapshot, "proxy_groups")?;

    Ok(PreparedSessionImport {
        warnings: Vec::new(),
        custom_icons: std::mem::take(&mut sessions.custom_icons),
        groups,
        passwords,
        ssh_keys,
        credentials,
        otp_entries,
        proxies,
        proxy_groups,
        connections,
        notices: Vec::new(),
    })
}

fn optional_entity_array<T: DeserializeOwned>(
    snapshot: &RawPortableSnapshot,
    entity: &'static str,
    field: &'static str,
) -> Result<Vec<T>, StorageError> {
    if !snapshot.entities.contains_key(entity) {
        return Ok(Vec::new());
    }
    entity_array(snapshot, entity, field)
}

fn optional_plain_array<T: DeserializeOwned>(
    snapshot: &RawPortableSnapshot,
    entity: &'static str,
) -> Result<Vec<T>, StorageError> {
    let Some(raw) = snapshot.entities.get(entity) else {
        return Ok(Vec::new());
    };
    serde_json::from_str(raw).map_err(StorageError::from)
}

/// A connection may keep its own login secret, and that one is vault-protected
/// like every other stored secret.
fn decrypt_connection(connection: &mut SavedConnection, vault: &mut VaultReader) {
    let Some(auth) = connection.auth.as_mut() else {
        return;
    };
    if !auth.has_password {
        return;
    }
    vault.secret(&mut auth.password);
    // The store encrypts an inline secret exactly when this flag is clear, so
    // the plain value travels on and is written with the current vault key.
    auth.has_password = false;
}

fn entity<T: DeserializeOwned>(
    snapshot: &RawPortableSnapshot,
    entity: &'static str,
) -> Result<T, StorageError> {
    let raw = snapshot
        .entities
        .get(entity)
        .ok_or(StorageError::PortableSnapshotEntity {
            entity: entity.to_string(),
            message: "missing entity".to_string(),
        })?;
    serde_json::from_str(raw).map_err(StorageError::from)
}

/// Vault records travel as `{ "<field>": [ ... ] }` next to the session data.
fn entity_array<T: DeserializeOwned>(
    snapshot: &RawPortableSnapshot,
    entity: &'static str,
    field: &'static str,
) -> Result<Vec<T>, StorageError> {
    let value: serde_json::Value = self::entity(snapshot, entity)?;
    let values = value
        .get(field)
        .and_then(serde_json::Value::as_array)
        .cloned()
        .ok_or(StorageError::PortableSnapshotEntity {
            entity: entity.to_string(),
            message: format!("expected object field '{field}' to be an array"),
        })?;
    values
        .into_iter()
        .map(|value| serde_json::from_value(value).map_err(StorageError::from))
        .collect()
}

/// Folder ids are local to the file, so connections are re-grouped by path.
fn group_paths(groups: &[Group]) -> HashMap<String, Vec<String>> {
    fn resolve(
        group: &Group,
        by_id: &HashMap<&str, &Group>,
        memo: &mut HashMap<String, Vec<String>>,
        depth: usize,
    ) -> Vec<String> {
        if let Some(path) = memo.get(&group.id) {
            return path.clone();
        }
        let mut path = Vec::new();
        if depth < 32
            && let Some(parent) = group.parent_id.as_deref().and_then(|id| by_id.get(id))
        {
            path = resolve(parent, by_id, memo, depth + 1);
        }
        path.push(group.name.clone());
        memo.insert(group.id.clone(), path.clone());
        path
    }

    let by_id: HashMap<&str, &Group> = groups
        .iter()
        .map(|group| (group.id.as_str(), group))
        .collect();
    let mut memo = HashMap::new();
    for group in groups {
        resolve(group, &by_id, &mut memo, 0);
    }
    memo
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::prepare_backup_import;
    use crate::ConnectionStore;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_core::{
        ConnectionAuth, ConnectionNetwork, ConnectionPostLogin, ConnectionType,
        CredentialAuthSource, Group, OtpEntry, PostLoginCandidate, PostLoginSend, PostLoginStep,
        ProxyConfig, ProxyGroup, SavedConnection, SavedCredential, SavedPassword, SessionsConfig,
    };

    const PASSWORD: &str = "backup-fixture-password";

    fn local_connection(name: &str, group_id: Option<&str>) -> SavedConnection {
        SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: format!("conn-{}", name.to_lowercase()),
            name: name.to_string(),
            config: ConnectionType::LocalTerminal {
                shell_path: "bash".to_string(),
                shell_args: String::new(),
                working_dir: None,
                ai_execution_profile: Default::default(),
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: group_id.map(str::to_string),
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            network: None,
            post_login: None,
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        }
    }

    /// Write a backup from a seeded store, so the file is exactly what the
    /// product would produce.
    fn seeded_backup(dir: &Path) -> std::path::PathBuf {
        let store = ConnectionStore::open(&dir.join("store")).expect("store");
        let mut box_connection = local_connection("Box", Some("group-leaf"));
        box_connection.auth = Some(ConnectionAuth {
            otp_id: Some("otp-1".to_string()),
            ..ConnectionAuth::default()
        });
        box_connection.network = Some(ConnectionNetwork {
            proxy_id: Some("proxy-1".to_string()),
            ..ConnectionNetwork::default()
        });
        box_connection.post_login = Some(ConnectionPostLogin {
            interactive_enabled: true,
            steps: vec![PostLoginStep {
                candidates: vec![PostLoginCandidate {
                    send: PostLoginSend::Otp {
                        otp_id: "otp-1".to_string(),
                    },
                    ..PostLoginCandidate::default()
                }],
                ..PostLoginStep::default()
            }],
            ..ConnectionPostLogin::default()
        });
        store
            .replace_sessions(&SessionsConfig {
                custom_icons: Vec::new(),
                groups: vec![
                    Group {
                        id: "group-root".to_string(),
                        name: "Work".to_string(),
                        ..Default::default()
                    },
                    Group {
                        id: "group-leaf".to_string(),
                        name: "Prod".to_string(),
                        parent_id: Some("group-root".to_string()),
                        ..Default::default()
                    },
                ],
                connections: vec![box_connection, local_connection("Loose", None)],
            })
            .expect("seed sessions");
        store
            .save_otp_entry(OtpEntry {
                id: "otp-1".to_string(),
                otp_type: "totp".to_string(),
                issuer: "Example".to_string(),
                username: "root".to_string(),
                prompt_regex: None,
                secret: Some("otp-secret".to_string().into()),
                algorithm: "SHA1".to_string(),
                digits: 6,
                period: 30,
                counter: 0,
                has_secret: false,
            })
            .expect("seed otp");
        store
            .replace_proxy_groups(&[ProxyGroup {
                id: "proxy-group-1".to_string(),
                name: "Gateways".to_string(),
                sort_order: 0,
            }])
            .expect("seed proxy group");
        store
            .replace_proxies(&[ProxyConfig {
                id: "proxy-1".to_string(),
                name: "Jump".to_string(),
                host: "proxy.example".to_string(),
                password: Some("proxy-secret".to_string().into()),
                group_id: Some("proxy-group-1".to_string()),
                ..ProxyConfig::default()
            }])
            .expect("seed proxy");
        store
            .save_password(SavedPassword {
                id: "account-1".to_string(),
                sort_order: 0,
                name: "box login".to_string(),
                username: "root".to_string(),
                password: Some("account-secret".to_string().into()),
                has_password: false,
            })
            .expect("seed account");
        store
            .save_credential(SavedCredential {
                id: "credential-1".to_string(),
                sort_order: 0,
                name: "box autofill".to_string(),
                username: "root".to_string(),
                auth_source: CredentialAuthSource::Account,
                account_id: Some("account-1".to_string()),
                account_ids: Vec::new(),
                password: None,
                username_prompt_regex: Some("(?i)login:".to_string()),
                password_prompt_regex: Some("(?i)password:".to_string()),
                enabled: true,
                has_password: false,
            })
            .expect("seed credential");
        let path = dir.join("backup.nya");
        store
            .export_encrypted_portable_snapshot_from_open_store(&path, "test", "2.2.0", PASSWORD)
            .expect("export backup");
        path
    }

    #[test]
    fn a_backup_imports_its_records_with_decrypted_secrets() {
        let dir = TestTempDir::new("nyaterm-backup-import");
        std::fs::create_dir_all(dir.path()).unwrap();
        let path = seeded_backup(dir.path());

        let source = prepare_backup_import(&path, PASSWORD).expect("prepare import");
        assert_eq!(source.unreadable_secrets, 0);
        let prepared = source.prepared;
        assert_eq!(prepared.connections.len(), 2);
        assert_eq!(
            prepared
                .connections
                .iter()
                .find(|connection| connection.name == "Box")
                .and_then(|connection| connection.group_path.clone()),
            Some(vec!["Work".to_string(), "Prod".to_string()])
        );
        assert!(
            prepared
                .groups
                .contains(&vec!["Work".to_string(), "Prod".to_string()])
        );
        assert_eq!(prepared.passwords.len(), 1);
        assert_eq!(
            prepared.passwords[0].password.as_deref(),
            Some("account-secret")
        );
        // The flag travels cleared, so writing the import re-encrypts with the
        // local vault key instead of storing ciphertext from another device.
        assert!(!prepared.passwords[0].has_password);
        assert_eq!(prepared.credentials.len(), 1);
        assert_eq!(prepared.otp_entries.len(), 1);
        assert_eq!(
            prepared.otp_entries[0].secret.as_deref(),
            Some("otp-secret")
        );
        assert_eq!(prepared.proxies.len(), 1);
        assert_eq!(
            prepared.proxies[0].password.as_deref(),
            Some("proxy-secret")
        );
        assert_eq!(prepared.proxy_groups.len(), 1);
        let target = ConnectionStore::open(&dir.path().join("target")).expect("target store");
        target
            .commit_session_import(prepared.clone())
            .expect("commit imported auxiliary records");
        let imported = target
            .list_connections()
            .expect("connections")
            .into_iter()
            .find(|connection| connection.name == "Box")
            .expect("imported box");
        let auth = imported.auth.as_ref().expect("imported auth");
        let otp_id = auth.otp_id.as_deref().expect("otp reference");
        assert_eq!(
            target
                .load_decrypted_otp_entry_by_id(otp_id)
                .expect("otp")
                .expect("otp entry")
                .secret
                .as_deref(),
            Some("otp-secret")
        );
        assert!(matches!(
            imported
                .post_login
                .as_ref()
                .and_then(|post_login| post_login.steps.first())
                .and_then(|step| step.candidates.first())
                .map(|candidate| &candidate.send),
            Some(PostLoginSend::Otp { otp_id: post_otp_id }) if post_otp_id == otp_id
        ));
        let proxy_id = imported
            .network
            .as_ref()
            .and_then(|network| network.proxy_id.as_deref())
            .expect("proxy reference");
        assert_eq!(
            target
                .list_proxies()
                .expect("proxies")
                .into_iter()
                .find(|proxy| proxy.id == proxy_id)
                .and_then(|proxy| proxy.password)
                .as_deref(),
            Some("proxy-secret")
        );
        assert_eq!(
            prepared.credentials[0].username_prompt_regex.as_deref(),
            Some("(?i)login:")
        );
        assert_eq!(
            prepared.credentials[0].password_prompt_regex.as_deref(),
            Some("(?i)password:")
        );
        assert_eq!(
            prepared.credentials[0].account_id.as_deref(),
            Some("account-1")
        );
    }

    #[test]
    fn a_wrong_password_is_reported_as_a_rejected_password() {
        let dir = TestTempDir::new("nyaterm-backup-import-rejected");
        std::fs::create_dir_all(dir.path()).unwrap();
        let path = seeded_backup(dir.path());

        let error = prepare_backup_import(&path, "not-the-password").expect_err("reject");
        assert!(error.password_rejected());
        let error = prepare_backup_import(&path, "").expect_err("reject empty");
        assert!(error.password_rejected());
    }
}
