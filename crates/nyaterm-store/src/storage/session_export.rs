//! Read-only, scoped export. Do not use get_connection here: hydration can
//! migrate old password records, and reads secrets even for metadata-only jobs.
use super::{
    CONNECTION_PASSWORD_PREFIX, CONNECTION_PREFIX, CONNECTIONS_TABLE, CREDENTIALS_TABLE,
    ConnectionPasswordRecord, ConnectionStore, GROUP_PREFIX, GROUPS_TABLE, PASSWORD_PREFIX,
    PROXIES_TABLE, PROXY_PREFIX, SSH_KEY_PREFIX, StorageError, decrypt_optional_secret,
    deserialize_json, entity_key,
};
use nyaterm_core::session_export::{
    ExportReferences, SessionExportOptions, SessionExportRow, active_key_id, uses_login_password,
};
use nyaterm_core::{
    ConnectionPasswordSource, ConnectionType, Group, SavedConnection, SavedPassword, SecretString,
    SshKey, migrate_legacy_ssh_agent_settings,
};
use redb::{ReadOnlyTable, ReadableDatabase};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SecretCounts {
    pub passwords: usize,
    pub keys: usize,
    pub passphrases: usize,
}

/// Only counts and an opaque change detector cross the confirmation boundary.
#[derive(Clone)]
pub struct ExportPlan {
    ids: Vec<String>,
    options: SessionExportOptions,
    fingerprint: [u8; 32],
    pub counts: SecretCounts,
}

pub struct ExportData {
    pub rows: Vec<ExportRow>,
    pub keys: Vec<ExportKey>,
    pub options: SessionExportOptions,
}
pub struct ExportRow {
    pub info: SessionExportRow,
    pub password: Option<SecretString>,
    pub key_index: Option<usize>,
}
pub struct ExportKey {
    pub name: String,
    pub key: Option<SecretString>,
    pub passphrase: Option<SecretString>,
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

fn read<T: DeserializeOwned>(
    table: &ReadOnlyTable<&str, &[u8]>,
    prefix: &str,
    id: &str,
    hash: &mut Sha256,
) -> Result<Option<T>, StorageError> {
    let key = entity_key(prefix, id);
    hash.update((key.len() as u64).to_le_bytes());
    hash.update(key.as_bytes());
    let Some(record) = table.get(key.as_str())? else {
        hash.update(0u64.to_le_bytes());
        return Ok(None);
    };
    let bytes = record.value();
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    deserialize_json(bytes).map(Some)
}

fn invalid() -> StorageError {
    StorageError::InvalidData("Export target unavailable".into())
}

fn group_path(
    groups: &ReadOnlyTable<&str, &[u8]>,
    id: &str,
    hash: &mut Sha256,
) -> Result<String, StorageError> {
    let mut names = Vec::new();
    let mut current = Some(id.to_owned());
    let mut seen = HashSet::new();
    while let Some(parent) = current {
        if !seen.insert(parent.clone()) {
            break;
        }
        let Some(group) = read::<Group>(groups, GROUP_PREFIX, &parent, hash)? else {
            break;
        };
        names.push(group.name);
        current = group.parent_id;
    }
    names.reverse();
    Ok(names.join(" / "))
}

#[derive(Deserialize)]
struct AccountName {
    #[serde(default)]
    username: String,
}

// Username and password sources are independent. A password_id on an older
// direct non-SSH login may point at a password row without binding its username.
fn login(
    credentials: &ReadOnlyTable<&str, &[u8]>,
    c: &SavedConnection,
    requested: bool,
    hash: &mut Sha256,
) -> Result<(Option<String>, Option<SecretString>), StorageError> {
    let Some(auth) = &c.auth else {
        return Ok((None, None));
    };
    let include = requested && uses_login_password(c);
    let legacy_direct = !c.config.is_ssh_backed()
        && !matches!(c.config, ConnectionType::Browser { .. })
        && auth.password_source == Some(ConnectionPasswordSource::Connection)
        && auth
            .account_id
            .as_deref()
            .is_none_or(|id| id.trim().is_empty());
    let follows = auth.follows_account_username()
        && !legacy_direct
        && (c.config.is_ssh_backed()
            || matches!(
                c.config,
                ConnectionType::Browser { .. }
                    | ConnectionType::Telnet { .. }
                    | ConnectionType::Ftp { .. }
            ));
    let source = auth.password_source;
    let check_ftp_source = follows
        && matches!(c.config, ConnectionType::Ftp { .. })
        && source.is_none()
        && auth.saved_account_id().is_some();
    let direct =
        if (include || check_ftp_source) && source != Some(ConnectionPasswordSource::Account) {
            if let Some(value) = auth.password.as_ref().filter(|p| !p.is_empty()) {
                Some(value.clone())
            } else {
                let record = read::<ConnectionPasswordRecord>(
                    credentials,
                    CONNECTION_PASSWORD_PREFIX,
                    &c.id,
                    hash,
                )?;
                if record.as_ref().is_some_and(|r| r.connection_id != c.id) {
                    return Err(invalid());
                }
                record.map(|r| r.password).filter(|p| !p.is_empty())
            }
        } else {
            None
        };
    let account_source =
        source == Some(ConnectionPasswordSource::Account) || (source.is_none() && direct.is_none());
    let follow = follows && (!matches!(c.config, ConnectionType::Ftp { .. }) || account_source);
    let Some(reference) = auth.saved_account_id() else {
        if include && source == Some(ConnectionPasswordSource::Account) {
            return Err(invalid());
        }
        return Ok((None, direct.filter(|_| include)));
    };
    if include && (account_source || legacy_direct && direct.is_none()) {
        let entry = read::<SavedPassword>(credentials, PASSWORD_PREFIX, reference, hash)?
            .ok_or_else(invalid)?;
        if entry.id != reference {
            return Err(invalid());
        }
        return Ok((
            follow.then_some(entry.username),
            entry.password.filter(|s| !s.is_empty()),
        ));
    }
    let name = if follow {
        read::<AccountName>(credentials, PASSWORD_PREFIX, reference, hash)?
            .map(|entry| entry.username)
    } else {
        None
    };
    Ok((name, direct.filter(|_| include)))
}

impl ConnectionStore {
    pub fn prepare_session_export(
        &self,
        ids: Vec<String>,
        options: SessionExportOptions,
    ) -> Result<ExportPlan, StorageError> {
        let (data, fingerprint) = self.export_records(&ids, options)?;
        let counts = SecretCounts {
            passwords: data.rows.iter().filter(|r| r.password.is_some()).count(),
            keys: data.keys.iter().filter(|k| k.key.is_some()).count(),
            passphrases: data.keys.iter().filter(|k| k.passphrase.is_some()).count(),
        };
        Ok(ExportPlan {
            ids,
            options,
            fingerprint,
            counts,
        })
    }

    pub fn session_export_current(&self, plan: &ExportPlan) -> Result<bool, StorageError> {
        Ok(self.export_records(&plan.ids, plan.options)?.1 == plan.fingerprint)
    }

    /// No cached unlock state can authorize a plaintext export. None means
    /// verification failed, including when the master password has been removed.
    pub fn load_session_export(
        &self,
        plan: &ExportPlan,
        password: Option<&SecretString>,
    ) -> Result<Option<ExportData>, StorageError> {
        if plan.options.secrets.any() {
            let Some(password) = password.filter(|p| !p.is_empty()) else {
                return Ok(None);
            };
            if self.master_password_matches(password.expose_secret())? != Some(true) {
                return Ok(None);
            }
        }
        let (mut data, fingerprint) = self.export_records(&plan.ids, plan.options)?;
        if fingerprint != plan.fingerprint {
            return Err(invalid());
        }
        if plan.options.secrets.any() {
            let crypto = self.credential_crypto()?;
            let token = self.load_master_key_token()?;
            let decrypt = |value: &mut Option<SecretString>| -> Result<(), StorageError> {
                *value = decrypt_optional_secret(&crypto, token.as_deref(), value)?;
                Ok(())
            };
            for row in &mut data.rows {
                decrypt(&mut row.password)?;
            }
            for key in &mut data.keys {
                decrypt(&mut key.key)?;
                decrypt(&mut key.passphrase)?;
            }
        }
        Ok(Some(data))
    }

    // All referenced rows come from a single redb snapshot. Secrets stay
    // encrypted here, including during the final pre-publication recheck.
    fn export_records(
        &self,
        ids: &[String],
        options: SessionExportOptions,
    ) -> Result<(ExportData, [u8; 32]), StorageError> {
        let txn = self.db.begin_read()?;
        let connections = txn.open_table(CONNECTIONS_TABLE)?;
        let credentials = txn.open_table(CREDENTIALS_TABLE)?;
        let groups = txn.open_table(GROUPS_TABLE)?;
        let proxies = txn.open_table(PROXIES_TABLE)?;
        let mut hash = Sha256::new();
        let requested = options.secrets;
        if requested.any() {
            hash.update(self.load_encrypted_master_password()?.unwrap_or_default());
            hash.update(self.load_master_key_token()?.unwrap_or_default());
        }
        let mut rows = Vec::with_capacity(ids.len());
        let mut paths = HashMap::new();
        let mut keys = Vec::new();
        let mut key_refs = HashMap::new();
        for id in ids {
            let mut c: SavedConnection =
                read(&connections, CONNECTION_PREFIX, id, &mut hash)?.ok_or_else(invalid)?;
            if c.id != *id {
                return Err(invalid());
            }
            migrate_legacy_ssh_agent_settings(&mut c);
            let group = match &c.group_id {
                Some(group_id) => {
                    if !paths.contains_key(group_id) {
                        paths.insert(group_id.clone(), group_path(&groups, group_id, &mut hash)?);
                    }
                    paths[group_id].clone()
                }
                None => String::new(),
            };
            let (account, password) = login(&credentials, &c, requested.passwords, &mut hash)?;
            let mut key_index = None;
            let mut key_name = "";
            if let Some(key_id) = active_key_id(&c)
                .filter(|_| options.details || requested.keys || requested.passphrases)
            {
                if !key_refs.contains_key(key_id) {
                    let (name, index) = if requested.keys || requested.passphrases {
                        let key = read::<SshKey>(&credentials, SSH_KEY_PREFIX, key_id, &mut hash)?
                            .ok_or_else(invalid)?;
                        if key.id != key_id {
                            return Err(invalid());
                        }
                        let index = keys.len();
                        keys.push(ExportKey {
                            name: key.name.clone(),
                            key: key.key.filter(|v| requested.keys && !v.is_empty()),
                            passphrase: key
                                .passphrase
                                .filter(|v| requested.passphrases && !v.is_empty()),
                        });
                        (key.name, Some(index))
                    } else {
                        let name = read::<Name>(&credentials, SSH_KEY_PREFIX, key_id, &mut hash)?
                            .map(|entry| entry.name)
                            .unwrap_or_default();
                        (name, None)
                    };
                    key_refs.insert(key_id.to_owned(), (name, index));
                }
                let (name, index) = &key_refs[key_id];
                key_name = name;
                key_index = *index;
            }
            let mut jump = String::new();
            let mut proxy = String::new();
            if options.details
                && matches!(c.config, ConnectionType::Ssh { .. })
                && let Some(network) = &c.network
            {
                if let Some(id) = &network.proxy_jump_id
                    && let Some(entry) =
                        read::<Name>(&connections, CONNECTION_PREFIX, id, &mut hash)?
                {
                    jump = entry.name;
                }
                if let Some(id) = &network.proxy_id
                    && let Some(entry) = read::<Name>(&proxies, PROXY_PREFIX, id, &mut hash)?
                {
                    proxy = entry.name;
                }
            }
            let info = SessionExportRow::project(
                &c,
                group,
                ExportReferences {
                    account_username: account.as_deref(),
                    key_name,
                    jump_name: &jump,
                    proxy_name: &proxy,
                },
                options,
            );
            rows.push(ExportRow {
                info,
                password,
                key_index,
            });
        }
        Ok((
            ExportData {
                rows,
                keys,
                options,
            },
            hash.finalize().into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::ConnectionStore;
    use crate::storage::{CREDENTIALS_TABLE, PASSWORD_PREFIX, entity_key, write_json_in_txn};
    use nyaterm_core::{
        SavedConnection, SecretString,
        session_export::{SessionExportOptions, SessionExportSecretOptions},
        test_support::TestTempDir,
    };
    use serde_json::{Value, json};

    fn save(store: &ConnectionStore, id: &str, auth: Value) {
        let entry: SavedConnection = serde_json::from_value(json!({
            "id":id,"name":"node","type":"ssh","host":"host","username":"user",
            "auth":auth,"group_id":"sub","unknown":{"x":123}
        }))
        .unwrap();
        store.save_connection(&entry).unwrap();
    }

    fn options(passwords: bool, keys: bool, passphrases: bool) -> SessionExportOptions {
        SessionExportOptions {
            secrets: SessionExportSecretOptions {
                passwords,
                keys,
                passphrases,
            },
            ..Default::default()
        }
    }

    #[test]
    fn export_requires_fresh_verification_and_only_resolves_the_active_password_source() {
        let dir = TestTempDir::new("nyaterm-session-export-auth");
        let db = ConnectionStore::open_with_portable_key_path(&dir, Some(dir.join("portable.key")))
            .unwrap();
        db.save_group(&serde_json::from_value(json!({"id":"root","name":"Root"})).unwrap())
            .unwrap();
        db.save_group(
            &serde_json::from_value(json!({"id":"sub","parent_id":"root","name":"子"})).unwrap(),
        )
        .unwrap();
        db.save_password(
            serde_json::from_value(
                json!({"id":"p","name":"account","username":"linked","password":"synthetic-vault"}),
            )
            .unwrap(),
        )
        .unwrap();
        save(&db, "legacy", json!({"mode":"password","password_id":"p"}));
        save(
            &db,
            "own",
            json!({"mode":"password","account_id":"p","password_source":"connection","password":"synthetic-own"}),
        );
        save(
            &db,
            "inactive",
            json!({"mode":"agent","password_id":"p","username_source":"connection"}),
        );
        let ids = vec!["legacy".into(), "own".into(), "inactive".into()];
        let master = SecretString::from("synthetic-master");
        let first = db
            .prepare_session_export(ids.clone(), options(true, false, false))
            .unwrap();
        assert!(
            db.load_session_export(&first, Some(&master))
                .unwrap()
                .is_none()
        );
        db.save_master_password(Some(master.expose_secret()))
            .unwrap();
        let before = db.list_connections().unwrap();
        let plain = db
            .prepare_session_export(ids.clone(), Default::default())
            .unwrap();
        let public = db.load_session_export(&plain, None).unwrap().unwrap();
        assert_eq!(public.rows[0].info.group, "Root / 子");
        assert_eq!(public.rows[0].info.username, "linked");
        assert_eq!(public.rows[2].info.username, "user");
        assert!(public.rows.iter().all(|r| r.password.is_none()));
        let plan = db
            .prepare_session_export(ids, options(true, false, false))
            .unwrap();
        assert_eq!(plan.counts.passwords, 2);
        assert!(
            db.load_session_export(&plan, Some(&"wrong".into()))
                .unwrap()
                .is_none()
        );
        let data = db
            .load_session_export(&plan, Some(&master))
            .unwrap()
            .unwrap();
        assert!(data.rows[0].password.as_deref() == Some("synthetic-vault"));
        assert!(data.rows[1].password.as_deref() == Some("synthetic-own"));
        assert!(data.rows[2].password.is_none());
        assert!(db.session_export_current(&plan).unwrap());
        assert!(db.list_connections().unwrap() == before);
        db.save_password(
            serde_json::from_value(json!({"id":"p","name":"account","password":"replacement"}))
                .unwrap(),
        )
        .unwrap();
        assert!(!db.session_export_current(&plan).unwrap());
        assert!(db.load_session_export(&plan, Some(&master)).is_err());
    }

    #[test]
    fn unreadable_password_only_blocks_requested_secret_and_is_never_rewritten() {
        let dir = TestTempDir::new("nyaterm-session-export-corrupt");
        let db = ConnectionStore::open_with_portable_key_path(&dir, Some(dir.join("portable.key")))
            .unwrap();
        let master = SecretString::from("synthetic-master");
        db.save_master_password(Some(master.expose_secret()))
            .unwrap();
        save(&db, "a", json!({"mode":"password","password_id":"p"}));
        let key = entity_key(PASSWORD_PREFIX, "p");
        let account = json!({"id":"p","name":"fixture","username":"linked","password":"enc:v1:invalid-ciphertext"});
        let txn = db.db.begin_write().unwrap();
        write_json_in_txn(&txn, CREDENTIALS_TABLE, &key, &account).unwrap();
        txn.commit().unwrap();
        let plan = |passwords| {
            db.prepare_session_export(vec!["a".into()], options(passwords, false, false))
                .unwrap()
        };
        let public = db.load_session_export(&plan(false), None).unwrap().unwrap();
        assert_eq!(public.rows[0].info.username, "linked");
        assert!(public.rows[0].password.is_none());
        assert!(db.load_session_export(&plan(true), Some(&master)).is_err());
        assert!(
            db.read_json_table::<Value>(CREDENTIALS_TABLE, &key)
                .unwrap()
                == Some(account)
        );
    }

    #[test]
    fn key_and_passphrase_have_independent_permissions_and_shared_keys_are_not_duplicated() {
        let dir = TestTempDir::new("nyaterm-session-export-key");
        let db = ConnectionStore::open_with_portable_key_path(&dir, Some(dir.join("portable.key")))
            .unwrap();
        let master = SecretString::from("synthetic-master");
        db.save_master_password(Some(master.expose_secret()))
            .unwrap();
        db.save_ssh_key(
            serde_json::from_value(
                json!({"id":"k","name":"fixture","key":"synthetic\nkey","passphrase":" p "}),
            )
            .unwrap(),
        )
        .unwrap();
        for id in ["A", "B"] {
            save(&db, id, json!({"mode":"key","key_id":"k"}));
        }
        for (keys, passphrases) in [(false, false), (true, false), (false, true), (true, true)] {
            let plan = db
                .prepare_session_export(
                    vec!["A".into(), "B".into()],
                    options(false, keys, passphrases),
                )
                .unwrap();
            let data = db
                .load_session_export(&plan, Some(&master))
                .unwrap()
                .unwrap();
            assert_eq!(data.keys.len(), usize::from(keys || passphrases));
            if let Some(key) = data.keys.first() {
                assert!(key.key.as_deref() == keys.then_some("synthetic\nkey"));
                assert!(key.passphrase.as_deref() == passphrases.then_some(" p "));
                assert!(data.rows.iter().all(|r| r.key_index == Some(0)));
            }
        }
    }
}
