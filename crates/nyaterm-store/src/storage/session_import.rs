use std::collections::{HashMap, HashSet};

use redb::ReadableDatabase;

use nyaterm_core::{
    CatalogFingerprint, Group, ImportAction, ImportCatalog, ImportPlan, PreparedSessionConnection,
    PreparedSessionImport, SavedConnection, SavedPassword, SecretString, SshKey, merge_connection,
    replace_connection,
};

use super::vault::bump_ssh_key_revision;
use super::{
    CONNECTION_PASSWORD_PREFIX, CREDENTIALS_TABLE, ConnectionPasswordRecord, ConnectionStore,
    LEGACY_TEXT_MASTER_KEY, META_MASTER_KEY, META_TABLE, PASSWORD_PREFIX, SSH_KEY_PREFIX,
    StorageError, TEXT_DOCS_TABLE, connection_inline_password_requires_encryption,
    deserialize_json, entity_key, prepare_connections_for_storage, save_connection_in_txn,
    save_group_in_txn, write_json_in_txn,
};

/// Outcome of one import commit, including duplicate resolution counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportCommitSummary {
    /// Records written as new connections.
    pub imported: usize,
    /// Stored connections updated in place by filling empty fields.
    pub merged: usize,
    /// Stored connections overwritten by the imported record.
    pub replaced: usize,
    /// Imported entries whose duplicate was left untouched.
    pub skipped: usize,
    /// Replacements that also changed the stored group.
    pub moved_groups: usize,
    /// Merge entries whose imported record disagreed with the stored one.
    pub field_diffs: usize,
    /// Imported accounts and keys that reused an existing record.
    pub duplicate_credentials: usize,
    /// Proxy chains dropped because their jump host was skipped.
    pub proxy_downgraded: usize,
}

impl ImportCommitSummary {
    pub fn total_written(self) -> usize {
        self.imported + self.merged + self.replaced
    }
}

impl ConnectionStore {
    /// Read-only catalog view shared by the duplicate planner and the commit.
    pub fn import_catalog(&self) -> Result<ImportCatalog, StorageError> {
        Ok(ImportCatalog {
            connections: self.list_connections()?,
            groups: self.list_groups()?,
            passwords: self.list_passwords()?,
            ssh_keys: self.list_ssh_keys()?,
        })
    }

    pub fn commit_session_import(
        &self,
        prepared: PreparedSessionImport,
    ) -> Result<usize, StorageError> {
        let plan = ImportPlan::import_all(prepared.connections.len());
        Ok(self
            .commit_session_import_with_plan(prepared, plan, None)?
            .imported)
    }

    /// Commit a prepared import while honouring the user's duplicate decisions.
    ///
    /// `expected_catalog` is the fingerprint the plan was computed from. A
    /// mismatch means another writer touched the catalog while the user was
    /// deciding, so the whole import is rejected instead of overwriting newer
    /// data with stale decisions.
    pub fn commit_session_import_with_plan(
        &self,
        prepared: PreparedSessionImport,
        plan: ImportPlan,
        expected_catalog: Option<CatalogFingerprint>,
    ) -> Result<ImportCommitSummary, StorageError> {
        let mut summary = ImportCommitSummary::default();
        let count = prepared.connections.len();
        if count == 0 {
            return Ok(summary);
        }
        if plan.entries.len() != count {
            return Err(StorageError::InvalidData(
                "import plan does not match the prepared connections".to_string(),
            ));
        }

        let catalog = self.import_catalog()?;
        if let Some(expected) = expected_catalog
            && catalog.fingerprint() != expected
        {
            return Err(StorageError::StaleImportPlan);
        }

        let actions = (0..count)
            .map(|index| {
                plan.entry(index)
                    .map(|entry| entry.action)
                    .unwrap_or(ImportAction::Create)
            })
            .collect::<Vec<_>>();

        let mut groups = catalog.groups.clone();
        let existing_group_count = groups.len();
        let mut path_map = build_group_path_map(&groups);
        let mut next_sort = groups
            .iter()
            .map(|group| group.sort_order)
            .max()
            .unwrap_or(0)
            + 1;
        for group_path in &prepared.groups {
            ensure_group_path(&mut groups, &mut path_map, &mut next_sort, group_path);
        }

        let (passwords, password_remap) =
            dedupe_passwords(prepared.passwords, &catalog.passwords, &mut summary);
        let (ssh_keys, key_remap) =
            dedupe_ssh_keys(prepared.ssh_keys, &catalog.ssh_keys, &mut summary);

        let existing_by_id: HashMap<String, SavedConnection> = catalog
            .connections
            .into_iter()
            .map(|connection| (connection.id.clone(), connection))
            .collect();

        let mut connections: Vec<SavedConnection> = Vec::with_capacity(count);
        let mut final_ids: HashMap<String, String> = HashMap::new();
        let mut skipped_ids: HashSet<String> = HashSet::new();
        let mut preserved_password_ids: HashSet<String> = HashSet::new();

        for ((index, connection), action) in
            prepared.connections.into_iter().enumerate().zip(actions)
        {
            let PreparedSessionConnection {
                saved,
                name,
                config,
                group_path,
                description,
                sort_order,
                icon,
                auth,
            } = connection;
            let group_id = group_path.as_ref().and_then(|segments| {
                ensure_group_path(&mut groups, &mut path_map, &mut next_sort, segments)
            });
            let source_id = saved.as_ref().map(|saved| saved.id.clone());
            let mut imported = match saved {
                Some(mut saved) => {
                    saved.id = uuid::Uuid::new_v4().to_string();
                    saved.group_id.clone_from(&group_id);
                    saved.name = name;
                    saved.tree_order = None;
                    saved.description = description;
                    saved.sort_order = sort_order;
                    saved.icon = icon;
                    saved.auth = auth;
                    saved
                }
                None => SavedConnection {
                    extensions: Default::default(),
                    tags: Vec::new(),
                    id: uuid::Uuid::new_v4().to_string(),
                    name,
                    config,
                    group_id: group_id.clone(),
                    description,
                    tree_order: None,
                    sort_order,
                    icon,
                    icon_auto_detect: None,
                    auth,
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
                },
            };
            remap_auth_credentials(imported.auth.as_mut(), &password_remap, &key_remap);

            let target = plan.entry(index).and_then(|entry| {
                entry
                    .primary()
                    .map(|candidate| candidate.existing_id.clone())
            });
            let existing = target.and_then(|id| existing_by_id.get(&id).cloned());
            let (final_connection, final_action) = match (action, existing) {
                (ImportAction::Skip, _) => {
                    summary.skipped += 1;
                    if let Some(id) = source_id {
                        let resolved = plan
                            .entry(index)
                            .and_then(|entry| entry.primary())
                            .map(|candidate| candidate.existing_id.clone());
                        match resolved {
                            // The duplicate is still stored, so proxy chains that
                            // pointed at the skipped entry can keep working.
                            Some(existing_id) => {
                                final_ids.insert(id, existing_id);
                            }
                            None => {
                                skipped_ids.insert(id);
                            }
                        }
                    }
                    continue;
                }
                (ImportAction::Merge, Some(existing)) => {
                    if plan
                        .entry(index)
                        .and_then(|entry| entry.primary())
                        .is_some_and(|candidate| !candidate.differing_fields.is_empty())
                    {
                        summary.field_diffs += 1;
                    }
                    let existing_group = existing.group_id.clone();
                    let mut merged = merge_connection(&existing, &imported);
                    merged.group_id = existing_group.or(group_id);
                    preserved_password_ids.insert(merged.id.clone());
                    (merged, ImportAction::Merge)
                }
                (ImportAction::Replace, Some(existing)) => {
                    let previous_group = existing.group_id.clone();
                    let replaced = replace_connection(&existing, &imported);
                    if replaced.group_id != previous_group {
                        summary.moved_groups += 1;
                    }
                    preserved_password_ids.insert(replaced.id.clone());
                    (replaced, ImportAction::Replace)
                }
                _ => (imported, ImportAction::Create),
            };

            match final_action {
                ImportAction::Create => summary.imported += 1,
                ImportAction::Merge => summary.merged += 1,
                ImportAction::Replace => summary.replaced += 1,
                ImportAction::Skip => {}
            }
            if let Some(id) = source_id {
                final_ids.insert(id, final_connection.id.clone());
            }
            connections.push(final_connection);
        }

        for connection in &mut connections {
            let Some(network) = connection.network.as_mut() else {
                continue;
            };
            let Some(proxy_jump_id) = network.proxy_jump_id.clone() else {
                continue;
            };
            if let Some(mapped) = final_ids.get(&proxy_jump_id) {
                network.proxy_jump_id = Some(mapped.clone());
            } else if skipped_ids.contains(&proxy_jump_id) {
                network.proxy_jump_id = None;
                summary.proxy_downgraded += 1;
            }
        }

        self.preserve_inline_passwords(&mut connections, &preserved_password_ids)?;

        let crypto = self.credential_crypto()?;
        let needs_master_key = passwords.iter().any(|entry| {
            entry
                .password
                .as_ref()
                .map(SecretString::expose_secret)
                .is_some_and(|value| !value.is_empty())
        }) || ssh_keys.iter().any(ssh_key_has_secret)
            || connections
                .iter()
                .any(connection_inline_password_requires_encryption);
        let existing_master_key = self.load_master_key_token()?;
        let generated_master_key = if needs_master_key && existing_master_key.is_none() {
            Some(crypto.generate_master_key_token()?)
        } else {
            None
        };
        let master_key = existing_master_key
            .as_deref()
            .or(generated_master_key.as_deref());
        let passwords = passwords
            .into_iter()
            .map(|entry| prepare_password(entry, &crypto, master_key))
            .collect::<Result<Vec<_>, _>>()?;
        let ssh_keys = ssh_keys
            .into_iter()
            .map(|entry| prepare_ssh_key(entry, &crypto, master_key))
            .collect::<Result<Vec<_>, _>>()?;
        let prepared_connections =
            prepare_connections_for_storage(&connections, &crypto, master_key)?;

        let txn = self.db.begin_write()?;
        if let Some(token) = generated_master_key.as_deref() {
            txn.open_table(META_TABLE)?.insert(META_MASTER_KEY, token)?;
            txn.open_table(TEXT_DOCS_TABLE)?
                .insert(LEGACY_TEXT_MASTER_KEY, token)?;
        }
        for password in &passwords {
            write_json_in_txn(
                &txn,
                CREDENTIALS_TABLE,
                &entity_key(PASSWORD_PREFIX, &password.id),
                password,
            )?;
        }
        for key in &ssh_keys {
            write_json_in_txn(
                &txn,
                CREDENTIALS_TABLE,
                &entity_key(SSH_KEY_PREFIX, &key.id),
                key,
            )?;
        }
        for group in &groups[existing_group_count..] {
            save_group_in_txn(&txn, group)?;
        }
        for icon in &prepared.custom_icons {
            write_json_in_txn(
                &txn,
                super::CONNECTIONS_TABLE,
                &entity_key("connection_custom_icons/", &icon.id),
                icon,
            )?;
        }
        for connection in &prepared_connections {
            save_connection_in_txn(&txn, connection)?;
        }
        txn.commit()?;
        if !passwords.is_empty() {
            self.invalidate_credential_inputs();
        }
        if !ssh_keys.is_empty() {
            bump_ssh_key_revision();
        }
        Ok(summary)
    }

    /// Re-attach the stored ciphertext of an inline connection password.
    ///
    /// Saving a connection always deletes and rewrites its inline password row.
    /// A merge or replace that keeps the stored login has no plaintext to
    /// encrypt, so the existing ciphertext is carried over verbatim instead of
    /// silently dropping the credential.
    fn preserve_inline_passwords(
        &self,
        connections: &mut [SavedConnection],
        preserved_ids: &HashSet<String>,
    ) -> Result<(), StorageError> {
        if preserved_ids.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_read()?;
        let table = txn.open_table(CREDENTIALS_TABLE)?;
        for connection in connections {
            if !preserved_ids.contains(&connection.id) {
                continue;
            }
            let Some(auth) = connection.auth.as_mut() else {
                continue;
            };
            if auth.has_password
                || auth
                    .password
                    .as_ref()
                    .is_some_and(|password| !password.is_empty())
            {
                continue;
            }
            let Some(raw) =
                table.get(entity_key(CONNECTION_PASSWORD_PREFIX, &connection.id).as_str())?
            else {
                continue;
            };
            let record: ConnectionPasswordRecord = deserialize_json(raw.value())?;
            auth.password = Some(record.password);
            auth.has_password = true;
        }
        Ok(())
    }
}

fn credential_key(name: &str, username: &str) -> Option<(String, String)> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    Some((name, username.trim().to_lowercase()))
}

fn dedupe_passwords(
    entries: Vec<SavedPassword>,
    existing: &[SavedPassword],
    summary: &mut ImportCommitSummary,
) -> (Vec<SavedPassword>, HashMap<String, String>) {
    let mut known: HashMap<(String, String), String> = HashMap::new();
    for password in existing {
        if let Some(key) = credential_key(&password.name, &password.username) {
            known.entry(key).or_insert_with(|| password.id.clone());
        }
    }
    let mut remap = HashMap::new();
    let mut write = Vec::new();
    for entry in entries {
        let existing_id =
            credential_key(&entry.name, &entry.username).and_then(|key| known.get(&key).cloned());
        match existing_id {
            Some(existing_id) => {
                remap.insert(entry.id.clone(), existing_id);
                summary.duplicate_credentials += 1;
            }
            None => {
                if let Some(key) = credential_key(&entry.name, &entry.username) {
                    known.insert(key, entry.id.clone());
                }
                write.push(entry);
            }
        }
    }
    (write, remap)
}

fn dedupe_ssh_keys(
    entries: Vec<SshKey>,
    existing: &[SshKey],
    summary: &mut ImportCommitSummary,
) -> (Vec<SshKey>, HashMap<String, String>) {
    let mut known: HashMap<String, String> = HashMap::new();
    for key in existing {
        let name = key.name.trim().to_lowercase();
        if !name.is_empty() {
            known.entry(name).or_insert_with(|| key.id.clone());
        }
    }
    let mut remap = HashMap::new();
    let mut write = Vec::new();
    for entry in entries {
        let name = entry.name.trim().to_lowercase();
        match (!name.is_empty())
            .then(|| known.get(&name).cloned())
            .flatten()
        {
            Some(existing_id) => {
                remap.insert(entry.id.clone(), existing_id);
                summary.duplicate_credentials += 1;
            }
            None => {
                if !name.is_empty() {
                    known.insert(name, entry.id.clone());
                }
                write.push(entry);
            }
        }
    }
    (write, remap)
}

fn remap_auth_credentials(
    auth: Option<&mut nyaterm_core::ConnectionAuth>,
    passwords: &HashMap<String, String>,
    keys: &HashMap<String, String>,
) {
    let Some(auth) = auth else {
        return;
    };
    for slot in [&mut auth.account_id, &mut auth.password_id] {
        if let Some(remapped) = slot.as_deref().and_then(|id| passwords.get(id)) {
            *slot = Some(remapped.clone());
        }
    }
    if let Some(remapped) = auth.key_id.as_deref().and_then(|id| keys.get(id)) {
        auth.key_id = Some(remapped.clone());
    }
}

fn ssh_key_has_secret(key: &SshKey) -> bool {
    [&key.key, &key.cert, &key.passphrase]
        .into_iter()
        .any(|value| {
            value
                .as_ref()
                .map(SecretString::expose_secret)
                .is_some_and(|value| !value.trim().is_empty())
        })
}

fn prepare_password(
    mut entry: SavedPassword,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<SavedPassword, StorageError> {
    entry.password = match entry.password.as_ref().map(SecretString::expose_secret) {
        Some(value) if !value.is_empty() => Some(
            crypto
                .encrypt_secret(master_key.ok_or(StorageError::MissingMasterKey)?, value)?
                .into(),
        ),
        _ => None,
    };
    entry.has_password = entry.password.is_some();
    Ok(entry)
}

fn prepare_ssh_key(
    mut entry: SshKey,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<SshKey, StorageError> {
    entry.key = encrypt_import_secret(entry.key, crypto, master_key)?;
    entry.cert = encrypt_import_secret(entry.cert, crypto, master_key)?;
    entry.passphrase = encrypt_import_secret(entry.passphrase, crypto, master_key)?;
    entry.key_file_path = None;
    entry.cert_file_path = None;
    entry.has_key_data = entry.key.is_some();
    entry.has_cert_data = entry.cert.is_some();
    Ok(entry)
}

fn encrypt_import_secret(
    value: Option<SecretString>,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<Option<SecretString>, StorageError> {
    let Some(value) = value.filter(|value| !value.expose_secret().trim().is_empty()) else {
        return Ok(None);
    };
    Ok(Some(
        crypto
            .encrypt_secret(
                master_key.ok_or(StorageError::MissingMasterKey)?,
                value.expose_secret(),
            )?
            .into(),
    ))
}

fn build_group_path(groups: &[Group], id: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = id;
    let mut visited = HashSet::new();
    loop {
        if !visited.insert(current.to_string()) {
            break;
        }
        let Some(group) = groups.iter().find(|group| group.id == current) else {
            break;
        };
        segments.push(group.name.clone());
        let Some(parent_id) = group.parent_id.as_deref() else {
            break;
        };
        current = parent_id;
    }
    segments.reverse();
    segments
}

fn build_group_path_map(groups: &[Group]) -> HashMap<Vec<String>, String> {
    groups
        .iter()
        .map(|group| (build_group_path(groups, &group.id), group.id.clone()))
        .collect()
}

fn ensure_group_path(
    groups: &mut Vec<Group>,
    path_map: &mut HashMap<Vec<String>, String>,
    next_sort: &mut i32,
    segments: &[String],
) -> Option<String> {
    if segments.is_empty() {
        return None;
    }

    let mut leaf_id = String::new();
    for depth in 1..=segments.len() {
        let prefix = segments[..depth].to_vec();
        if let Some(existing) = path_map.get(&prefix) {
            leaf_id.clone_from(existing);
            continue;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let parent_id = (depth > 1)
            .then(|| path_map.get(&segments[..depth - 1]).cloned())
            .flatten();
        groups.push(Group {
            id: id.clone(),
            name: segments[depth - 1].clone(),
            parent_id,
            tree_order: None,
            sort_order: *next_sort,
            created_at_ms: None,
            updated_at_ms: None,
        });
        *next_sort += 1;
        path_map.insert(prefix, id.clone());
        leaf_id = id;
    }
    Some(leaf_id)
}

#[cfg(test)]
mod tests {
    use nyaterm_core::session_import::{SessionImportError, prepare_session_import};
    use nyaterm_core::{
        AiExecutionProfile, ConnectionAuth, ConnectionNetwork, ConnectionPasswordSource,
        ConnectionType, ConnectionUsernameSource, PreparedSessionConnection, PreparedSessionImport,
        SavedConnection, SavedPassword,
    };

    use super::{ConnectionStore, META_MASTER_KEY, META_TABLE};
    use crate::StorageError;

    fn mobaxterm_fixture(root: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(root).unwrap();
        let path = root.join("MobaXterm.ini");
        std::fs::write(&path, "[Sesspass]\n[Credentials]\nprod=deploy:Lw+8ew2leHRCfHlGFP0SMA==\n[Bookmarks]\nSubRep=Imported\\Moba\nA=#109#0%a.example%22%[prod]%\nB=#91#0%b.example%3389%[prod]%\n").unwrap();
        path
    }

    fn prepare_mobaxterm(path: &std::path::Path) -> PreparedSessionImport {
        nyaterm_core::session_import::prepare_session_import_with_options(
            path,
            nyaterm_core::session_import::SessionImportOptions {
                mobaxterm_master_password: Some("synthetic-master"),
                ..nyaterm_core::session_import::SessionImportOptions::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn mobaxterm_import_reopens_encrypted_accounts_with_shared_ssh_and_rdp_references() {
        let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-mobaxterm-store-roundtrip");
        let path = mobaxterm_fixture(dir.path());
        let prepared = prepare_mobaxterm(&path);
        let account_id = prepared.passwords[0].id.clone();
        let store = ConnectionStore::open(dir.path()).unwrap();
        assert_eq!(store.commit_session_import(prepared).unwrap(), 2);
        drop(store);
        let store = ConnectionStore::open(dir.path()).unwrap();
        let account = store
            .load_decrypted_password_by_id(&account_id)
            .unwrap()
            .unwrap();
        assert_eq!(account.username, "deploy");
        assert_eq!(account.password.as_deref(), Some("synthetic-import"));
        let raw = store.load_password_by_id(&account_id).unwrap().unwrap();
        assert_ne!(raw.password.as_deref(), Some("synthetic-import"));
        assert!(raw.has_password);
        let connections = store.list_connections().unwrap();
        for connection in &connections {
            let auth = connection.auth.as_ref().unwrap();
            assert_eq!(auth.account_id.as_deref(), Some(account_id.as_str()));
            assert_eq!(auth.password_id.as_deref(), Some(account_id.as_str()));
        }
        assert_eq!(store.list_groups().unwrap().len(), 2);
    }

    #[test]
    fn mobaxterm_skipped_password_reopens_real_username_without_creating_accounts() {
        let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-mobaxterm-store-skip");
        let path = mobaxterm_fixture(dir.path());
        let prepared = nyaterm_core::session_import::prepare_session_import_with_options(
            &path,
            nyaterm_core::session_import::SessionImportOptions {
                mobaxterm_skip_encrypted_credentials: true,
                ..nyaterm_core::session_import::SessionImportOptions::default()
            },
        )
        .unwrap();
        let store = ConnectionStore::open(dir.path()).unwrap();
        assert_eq!(store.commit_session_import(prepared).unwrap(), 2);
        drop(store);
        let store = ConnectionStore::open(dir.path()).unwrap();
        assert!(store.list_passwords().unwrap().is_empty());
        let connections = store.list_connections().unwrap();
        assert!(
            matches!(&connections[0].config, ConnectionType::Ssh { username, .. } if username == "deploy")
        );
        assert!(
            matches!(&connections[1].config, ConnectionType::Rdp { username, .. } if username == "deploy")
        );
        for connection in &connections {
            let auth = connection.auth.as_ref().unwrap();
            assert!(auth.account_id.is_none());
            assert!(auth.password_id.is_none());
        }
    }

    #[test]
    fn mobaxterm_challenges_and_wrong_password_leave_existing_data_unchanged() {
        let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-mobaxterm-store-challenge");
        let path = mobaxterm_fixture(dir.path());
        let store = ConnectionStore::open(dir.path()).unwrap();
        store.commit_session_import(prepared_import()).unwrap();
        assert!(matches!(
            prepare_session_import(&path),
            Err(SessionImportError::MobaXtermMasterPasswordRequired)
        ));
        assert!(matches!(
            nyaterm_core::session_import::prepare_session_import_with_options(
                &path,
                nyaterm_core::session_import::SessionImportOptions {
                    mobaxterm_master_password: Some("wrong-password"),
                    ..nyaterm_core::session_import::SessionImportOptions::default()
                }
            ),
            Err(SessionImportError::MobaXtermCredentialDecryptionFailed)
        ));
        assert_eq!(store.list_connections().unwrap().len(), 1);
        assert_eq!(store.list_passwords().unwrap().len(), 1);
        assert_eq!(store.list_groups().unwrap().len(), 1);
    }

    #[test]
    fn mobaxterm_import_rolls_back_all_domains_when_storage_encryption_fails() {
        let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-mobaxterm-store-rollback");
        let path = mobaxterm_fixture(dir.path());
        let store = ConnectionStore::open(dir.path()).unwrap();
        let txn = store.db.begin_write().unwrap();
        txn.open_table(META_TABLE)
            .unwrap()
            .insert(META_MASTER_KEY, "invalid-master-key-token")
            .unwrap();
        txn.commit().unwrap();
        assert!(
            store
                .commit_session_import(prepare_mobaxterm(&path))
                .is_err()
        );
        assert!(store.list_connections().unwrap().is_empty());
        assert!(store.list_passwords().unwrap().is_empty());
        assert!(store.list_groups().unwrap().is_empty());
    }

    fn windterm_fixture(root: &std::path::Path) -> std::path::PathBuf {
        let terminal = root.join("profile/terminal");
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::write(terminal.join("key"), "synthetic-private-key\n").unwrap();
        let path = terminal.join("user.sessions");
        std::fs::write(&path, serde_json::json!([
            {
                "session.protocol": "SSH", "session.target": "password.example", "session.label": "Password",
                "session.group": "Imported > WindTerm",
                "session.autoLogin": r#"{"PasswordEnabled":true,"Password":" import-password "}"#,
            },
            {
                "session.protocol": "SSH", "session.target": "key.example", "session.label": "Key",
                "session.group": "Imported > WindTerm",
                "session.autoLogin": r#"{"Public Key":{"windows.path":"key","windows.pass":" key-passphrase "}}"#,
            },
        ]).to_string()).unwrap();
        path
    }

    #[test]
    fn windterm_import_round_trips_password_key_and_passphrase_through_encrypted_storage() {
        let dir = crate::storage::tests::unique_temp_dir("windterm-import-roundtrip");
        let path = windterm_fixture(&dir);
        let prepared = prepare_session_import(&path).unwrap();
        assert!(prepared.warnings.is_empty());
        let key_id = prepared.ssh_keys[0].id.clone();
        let store = ConnectionStore::open(&dir).unwrap();
        assert_eq!(store.commit_session_import(prepared).unwrap(), 2);
        drop(store);
        let store = ConnectionStore::open(&dir).unwrap();
        let sessions = store.load_sessions().unwrap();
        let password_connection = sessions
            .connections
            .iter()
            .find(|connection| connection.name == "Password")
            .unwrap();
        assert_eq!(
            password_connection
                .auth
                .as_ref()
                .unwrap()
                .password
                .as_deref(),
            Some(" import-password ")
        );
        let record =
            crate::storage::tests::connection_password_record(&store, &password_connection.id);
        assert_ne!(record.password.expose_secret(), " import-password ");
        let key = store
            .load_decrypted_ssh_key_by_id(&key_id)
            .unwrap()
            .unwrap();
        assert_eq!(key.key_data.as_deref(), Some("synthetic-private-key\n"));
        assert_eq!(key.passphrase.as_deref(), Some(" key-passphrase "));
        let stored_key = store.load_ssh_key_by_id(&key_id).unwrap().unwrap();
        assert_ne!(stored_key.key.as_deref(), Some("synthetic-private-key\n"));
        assert_ne!(stored_key.passphrase.as_deref(), Some(" key-passphrase "));
        assert_eq!(sessions.groups.len(), 2);
    }

    #[test]
    fn session_import_preserves_edited_quick_commands_with_conflicting_quickbar_ids() {
        for raw in [
            r#"[{"quick.label":"Original","quick.text":"original","quick.uuid":"existing"}]"#,
            "{invalid",
        ] {
            let dir = crate::storage::tests::unique_temp_dir("windterm-independent-commands");
            let path = windterm_fixture(&dir);
            std::fs::write(path.parent().unwrap().join("quickbar.config"), raw).unwrap();
            let store = ConnectionStore::open(&dir).unwrap();
            let mut config = nyaterm_core::QuickCommandsConfig::default();
            nyaterm_core::quick_command_import::merge_import(
                &mut config,
                nyaterm_core::quick_command_import::parse_nyaterm_import(
                    r#"[{"id":"existing","label":"Edited","command":"edited script"}]"#,
                )
                .unwrap(),
            )
            .unwrap();
            let before = serde_json::to_value(&config).unwrap();
            store.save_quick_commands(config).unwrap();
            let preview =
                nyaterm_core::session_import::prepare_windterm_preview(&path, None).unwrap();
            assert_eq!(store.commit_session_import(preview.prepared).unwrap(), 2);
            assert_eq!(
                serde_json::to_value(store.load_quick_commands().unwrap()).unwrap(),
                before
            );
        }
    }

    #[test]
    fn windterm_import_does_not_write_connections_groups_or_keys_when_encryption_fails() {
        let dir = crate::storage::tests::unique_temp_dir("windterm-import-failure");
        let path = windterm_fixture(&dir);
        let store = ConnectionStore::open(&dir).unwrap();
        let txn = store.db.begin_write().unwrap();
        txn.open_table(META_TABLE)
            .unwrap()
            .insert(META_MASTER_KEY, "invalid-master-key-token")
            .unwrap();
        txn.commit().unwrap();
        assert!(
            store
                .commit_session_import(prepare_session_import(&path).unwrap())
                .is_err()
        );
        assert!(store.list_connections().unwrap().is_empty());
        assert!(store.list_groups().unwrap().is_empty());
        assert!(store.list_ssh_keys().unwrap().is_empty());
    }

    #[test]
    fn windterm_master_password_challenge_leaves_storage_untouched() {
        let dir = crate::storage::tests::unique_temp_dir("windterm-import-challenge");
        let path = windterm_fixture(&dir);
        std::fs::write(
            dir.join("profile/user.config"),
            r#"{"application.masterPassword":true,"application.fingerprint":"test"}"#,
        )
        .unwrap();
        let store = ConnectionStore::open(&dir).unwrap();
        assert!(matches!(
            prepare_session_import(&path),
            Err(SessionImportError::WindTermMasterPasswordRequired)
        ));
        assert!(store.list_connections().unwrap().is_empty());
        assert!(store.list_groups().unwrap().is_empty());
        assert!(store.list_ssh_keys().unwrap().is_empty());
    }

    #[test]
    fn commit_session_import_persists_all_domains_together() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-atomic-success");
        let store = ConnectionStore::open(&dir).expect("open store");

        let count = store
            .commit_session_import(prepared_import())
            .expect("commit import");

        assert_eq!(count, 1);
        assert_eq!(store.list_groups().expect("groups").len(), 1);
        assert_eq!(store.list_connections().expect("connections").len(), 1);
        let passwords = store.list_passwords().expect("passwords");
        assert_eq!(passwords.len(), 1);
        assert!(passwords[0].has_password);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn commit_session_import_keeps_imported_account_references() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-account-link");
        let store = ConnectionStore::open(&dir).expect("open store");
        let mut connection = prepared_saved_ssh("source-account", "Linked", None);
        connection.auth = Some(ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("account-1".to_string()),
            password_source: Some(ConnectionPasswordSource::Account),
            username_source: Some(ConnectionUsernameSource::Account),
            ..ConnectionAuth::default()
        });
        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: vec![SavedPassword {
                sort_order: 0,
                username: "deploy".to_string(),
                id: "account-1".to_string(),
                name: "jump-host".to_string(),
                password: Some("account-secret".to_string().into()),
                has_password: false,
            }],
            ssh_keys: Vec::new(),
            connections: vec![connection],
            notices: Vec::new(),
        };

        store
            .commit_session_import(prepared)
            .expect("commit account import");

        let loaded = store.load_sessions().expect("load sessions");
        let auth = loaded.connections[0].auth.as_ref().expect("auth");
        assert_eq!(auth.account_id.as_deref(), Some("account-1"));
        assert_eq!(
            auth.password_source,
            Some(ConnectionPasswordSource::Account)
        );
        let account = store
            .load_decrypted_password_by_id("account-1")
            .expect("load account")
            .expect("account exists");
        assert_eq!(account.username, "deploy");
        assert_eq!(account.password.as_deref(), Some("account-secret"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn commit_session_import_leaves_database_unchanged_when_secret_validation_fails() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-atomic-failure");
        let store = ConnectionStore::open(&dir).expect("open store");
        let txn = store.db.begin_write().expect("write transaction");
        txn.open_table(META_TABLE)
            .expect("meta table")
            .insert(META_MASTER_KEY, "invalid-master-key-token")
            .expect("insert corrupt token");
        txn.commit().expect("commit corrupt token");

        assert!(store.commit_session_import(prepared_import()).is_err());
        assert!(store.list_groups().expect("groups").is_empty());
        assert!(store.list_connections().expect("connections").is_empty());
        assert!(store.list_passwords().expect("passwords").is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn commit_session_import_remaps_proxy_jump_references_atomically() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-id-remap");
        let store = ConnectionStore::open(&dir).expect("open store");
        let jump = prepared_saved_ssh("source-jump", "Jump", None);
        let target = prepared_saved_ssh("source-target", "Target", Some("source-jump"));
        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            connections: vec![jump, target],
            notices: Vec::new(),
        };

        store
            .commit_session_import(prepared)
            .expect("commit routed import");

        let connections = store.list_connections().expect("connections");
        let jump = connections
            .iter()
            .find(|value| value.name == "Jump")
            .unwrap();
        let target = connections
            .iter()
            .find(|value| value.name == "Target")
            .unwrap();
        assert_ne!(jump.id, "source-jump");
        assert_ne!(target.id, "source-target");
        assert_eq!(
            target
                .network
                .as_ref()
                .and_then(|network| network.proxy_jump_id.as_deref()),
            Some(jump.id.as_str())
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn commit_session_import_encrypts_connection_inline_password() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-inline-password");
        let store = ConnectionStore::open(&dir).expect("open store");
        let mut connection = prepared_saved_ssh("source-secret", "Secret", None);
        connection.auth = Some(ConnectionAuth {
            mode: "password".to_string(),
            password: Some("import-secret".to_string().into()),
            ..ConnectionAuth::default()
        });
        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            connections: vec![connection],
            notices: Vec::new(),
        };

        store
            .commit_session_import(prepared)
            .expect("commit import");

        let loaded = store.load_sessions().expect("load sessions");
        let imported = &loaded.connections[0];
        let auth = imported.auth.as_ref().expect("auth");
        assert_eq!(auth.password.as_deref(), Some("import-secret"));
        assert!(!auth.has_password);
        let record = crate::storage::tests::connection_password_record(&store, &imported.id);
        assert_ne!(record.password.expose_secret(), "import-secret");
        let crypto = store.credential_crypto().expect("crypto");
        let token = store
            .load_master_key_token()
            .expect("load master key")
            .expect("master key");
        assert_eq!(
            crypto
                .decrypt_secret(&token, record.password.expose_secret())
                .expect("decrypt imported password"),
            "import-secret"
        );

        std::fs::remove_dir_all(dir).ok();
    }

    fn prepared_import() -> PreparedSessionImport {
        PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: vec![vec!["Imported".to_string()]],
            passwords: vec![SavedPassword {
                sort_order: 0,
                username: String::new(),
                id: "password-1".to_string(),
                name: "Imported password".to_string(),
                password: Some("secret-value".to_string().into()),
                has_password: false,
            }],
            ssh_keys: Vec::new(),
            connections: vec![PreparedSessionConnection {
                saved: None,
                name: "Imported shell".to_string(),
                config: ConnectionType::LocalTerminal {
                    shell_path: "/bin/sh".to_string(),
                    shell_args: String::new(),
                    working_dir: None,
                    ai_execution_profile: AiExecutionProfile::Auto,
                    encoding: String::new(),
                    dynamic_tab_title: false,
                },
                group_path: Some(vec!["Imported".to_string()]),
                description: None,
                sort_order: 0,
                icon: None,
                auth: None,
            }],
            notices: Vec::new(),
        }
    }

    fn prepared_saved_ssh(
        id: &str,
        name: &str,
        proxy_jump_id: Option<&str>,
    ) -> PreparedSessionConnection {
        let config = ConnectionType::Ssh {
            host: format!("{}.example", name.to_ascii_lowercase()),
            port: 22,
            username: "user".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        };
        let auth = ConnectionAuth {
            mode: "agent".to_string(),
            ..ConnectionAuth::default()
        };
        let network = proxy_jump_id.map(|proxy_jump_id| ConnectionNetwork {
            proxy_id: None,
            proxy_jump_id: Some(proxy_jump_id.to_string()),
            host_key_alias: None,
        });
        let saved = SavedConnection {
            id: id.to_string(),
            name: name.to_string(),
            config: config.clone(),
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(auth.clone()),
            network,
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
            extensions: Default::default(),
            tags: Vec::new(),
        };
        PreparedSessionConnection {
            saved: Some(saved),
            name: name.to_string(),
            config,
            group_path: None,
            description: None,
            sort_order: 0,
            icon: None,
            auth: Some(auth),
        }
    }

    fn single_connection(connection: PreparedSessionConnection) -> PreparedSessionImport {
        PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            connections: vec![connection],
            notices: Vec::new(),
        }
    }

    #[test]
    fn reimporting_the_same_source_skips_duplicates() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-dedupe-skip");
        let store = ConnectionStore::open(&dir).expect("open store");
        store
            .commit_session_import(single_connection(prepared_saved_ssh("source-a", "A", None)))
            .expect("first import");

        let catalog = store.import_catalog().expect("catalog");
        let prepared = single_connection(prepared_saved_ssh("source-a", "A", None));
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        assert!(plan.has_duplicates());
        plan.set_all(nyaterm_core::ImportAction::Skip);

        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("second import");
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.imported, 0);
        assert_eq!(store.list_connections().expect("connections").len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn merge_updates_in_place_and_replace_keeps_identity() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-dedupe-merge");
        let store = ConnectionStore::open(&dir).expect("open store");
        store
            .commit_session_import(single_connection(prepared_saved_ssh("source-a", "A", None)))
            .expect("first import");
        let stored = store.list_connections().expect("connections").remove(0);
        let created_at = stored.created_at_ms;

        let merge_input = || {
            let mut connection = prepared_saved_ssh("source-a", "A", None);
            connection.name = "Renamed".to_string();
            connection.description = Some("filled by merge".to_string());
            connection
        };
        let prepared = single_connection(merge_input());
        let catalog = store.import_catalog().expect("catalog");
        let plan = nyaterm_core::plan_import(&prepared, &catalog);
        assert_eq!(plan.entries[0].action, nyaterm_core::ImportAction::Merge);
        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("merge import");
        assert_eq!(summary.merged, 1);

        let connections = store.list_connections().expect("connections");
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0].id, stored.id);
        assert_eq!(connections[0].name, "A");
        assert_eq!(
            connections[0].description.as_deref(),
            Some("filled by merge")
        );

        let mut replace_input = prepared_saved_ssh(&stored.id, "Renamed", None);
        replace_input.description = None;
        let prepared = single_connection(replace_input);
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(nyaterm_core::ImportAction::Replace);
        assert_eq!(
            plan.entries[0].confidence(),
            Some(nyaterm_core::DuplicateConfidence::ExactSourceId)
        );
        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("replace import");
        assert_eq!(summary.replaced, 1);

        let connections = store.list_connections().expect("connections");
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0].id, stored.id);
        assert_eq!(connections[0].name, "Renamed");
        assert_eq!(connections[0].created_at_ms, created_at);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn stale_catalog_fingerprint_rejects_the_commit() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-stale-plan");
        let store = ConnectionStore::open(&dir).expect("open store");
        let prepared = single_connection(prepared_saved_ssh("source-a", "A", None));
        let catalog = store.import_catalog().expect("catalog");
        let plan = nyaterm_core::plan_import(&prepared, &catalog);

        store
            .commit_session_import(single_connection(prepared_saved_ssh("source-b", "B", None)))
            .expect("concurrent import");

        let result =
            store.commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()));
        assert!(matches!(result, Err(StorageError::StaleImportPlan)));
        assert_eq!(store.list_connections().expect("connections").len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn duplicate_accounts_reuse_the_existing_record() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-account-dedupe");
        let store = ConnectionStore::open(&dir).expect("open store");
        store
            .commit_session_import(prepared_import())
            .expect("first import");
        let passwords = store.list_passwords().expect("passwords");
        assert_eq!(passwords.len(), 1);
        let existing_id = passwords[0].id.clone();

        let mut base = prepared_import();
        let mut connection = base.connections.pop().expect("prepared connection");
        connection.name = "Second shell".to_string();
        if let ConnectionType::LocalTerminal { shell_path, .. } = &mut connection.config {
            *shell_path = "/bin/bash".to_string();
        }
        connection.auth = Some(ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("password-1".to_string()),
            password_source: Some(ConnectionPasswordSource::Account),
            username_source: Some(ConnectionUsernameSource::Account),
            ..ConnectionAuth::default()
        });
        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: base.groups,
            passwords: base.passwords,
            ssh_keys: Vec::new(),
            connections: vec![connection],
            notices: Vec::new(),
        };

        let catalog = store.import_catalog().expect("catalog");
        let plan = nyaterm_core::plan_import(&prepared, &catalog);
        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("second import");

        assert_eq!(summary.duplicate_credentials, 1);
        assert_eq!(store.list_passwords().expect("passwords").len(), 1);
        let loaded = store.load_sessions().expect("load sessions");
        let second = loaded
            .connections
            .iter()
            .find(|connection| connection.name == "Second shell")
            .expect("second shell");
        let auth = second.auth.as_ref().expect("auth");
        assert_eq!(auth.account_id.as_deref(), Some(existing_id.as_str()));
        assert_eq!(
            store
                .load_decrypted_password_by_id(&existing_id)
                .expect("account")
                .expect("account record")
                .password
                .expect("password")
                .expose_secret(),
            "secret-value"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn replacing_a_target_resolves_its_skipped_proxy_jump() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-proxy-jump");
        let store = ConnectionStore::open(&dir).expect("open store");
        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            connections: vec![
                prepared_saved_ssh("source-jump", "Jump", None),
                prepared_saved_ssh("source-target", "Target", Some("source-jump")),
            ],
            notices: Vec::new(),
        };
        store.commit_session_import(prepared).expect("first import");
        let stored = store.list_connections().expect("connections");
        let jump_id = stored
            .iter()
            .find(|connection| connection.name == "Jump")
            .expect("jump")
            .id
            .clone();

        let prepared = PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            connections: vec![
                prepared_saved_ssh("source-jump", "Jump", None),
                prepared_saved_ssh("source-target", "Target", Some("source-jump")),
            ],
            notices: Vec::new(),
        };
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.entries[0].action = nyaterm_core::ImportAction::Skip;
        plan.entries[1].action = nyaterm_core::ImportAction::Replace;

        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("second import");
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.replaced, 1);
        assert_eq!(summary.proxy_downgraded, 0);

        let connections = store.list_connections().expect("connections");
        assert_eq!(connections.len(), 2);
        let target = connections
            .iter()
            .find(|connection| connection.name == "Target")
            .expect("target");
        assert_eq!(
            target
                .network
                .as_ref()
                .and_then(|network| network.proxy_jump_id.as_deref()),
            Some(jump_id.as_str())
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
