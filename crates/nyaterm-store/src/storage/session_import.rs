use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use redb::ReadableDatabase;

use nyaterm_core::session_import::{SessionImportNotice, SessionImportNoticeKind};
use nyaterm_core::{
    CatalogFingerprint, ConnectionPasswordSource, ConnectionUsernameSource, CredentialAction,
    CredentialAuthSource, CredentialKind, CredentialPlan, ExistingCredential, Group, ImportAction,
    ImportCatalog, ImportPlan, OtpEntry, PreparedSessionConnection, PreparedSessionImport,
    ProxyConfig, ProxyGroup, SavedConnection, SavedCredential, SavedPassword, SecretString, SshKey,
    credential_login_matches_account, merge_connection, merge_password, merge_ssh_key,
    password_has_secret, replace_connection, replace_password, replace_ssh_key, ssh_key_has_secret,
};

use super::vault::bump_ssh_key_revision;
use super::{
    CONNECTION_PASSWORD_PREFIX, CREDENTIAL_PREFIX, CREDENTIALS_TABLE, ConnectionPasswordRecord,
    ConnectionStore, LEGACY_TEXT_MASTER_KEY, META_MASTER_KEY, META_TABLE, PASSWORD_PREFIX,
    SSH_KEY_PREFIX, StorageError, TEXT_DOCS_TABLE, connection_inline_password_requires_encryption,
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
    /// Imported accounts and keys the user chose not to write.
    pub skipped_credentials: usize,
    /// Session credential references dropped because their record was skipped.
    pub dropped_credentials: usize,
    /// Proxy chains dropped because their jump host was skipped.
    pub proxy_downgraded: usize,
    /// Autofill credentials written next to the accounts they follow.
    pub autofill_credentials: usize,
}

impl ImportCommitSummary {
    pub fn total_written(self) -> usize {
        self.imported + self.merged + self.replaced
    }
}

/// Coarse stages reported while an import is being written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportProgressPhase {
    Preparing,
    Sessions,
    Credentials,
    Proxy,
    Committing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportProgress {
    pub phase: ImportProgressPhase,
    pub done: usize,
    pub total: usize,
}

/// Which prepared collection an outcome row belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportOutcomeTarget {
    Connection,
    Account,
    SshKey,
}

/// What happened to one prepared entry, for the wizard's result table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportOutcomeResult {
    Created {
        id: String,
    },
    Merged {
        id: String,
    },
    Replaced {
        id: String,
    },
    /// Kept an existing record untouched; sessions point at it.
    Reused {
        id: String,
    },
    /// Reported as skipped; the stored record (if any) stays untouched.
    Skipped,
    /// The entry could not be written and the import was rolled back.
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug)]
pub struct ImportOutcome {
    pub target: ImportOutcomeTarget,
    /// Index into the prepared collection for that target.
    pub index: usize,
    /// Display name captured before the prepared import is consumed.
    pub name: String,
    pub result: ImportOutcomeResult,
}

#[derive(Clone, Debug, Default)]
pub struct ImportCommitReport {
    pub summary: ImportCommitSummary,
    pub outcomes: Vec<ImportOutcome>,
    pub notices: Vec<SessionImportNotice>,
}

/// Build a deterministic, secret-free token for the autofill credential
/// catalog. Import plans only need to detect visible identity and routing
/// changes, so encrypted password material is intentionally excluded.
fn credential_catalog_fingerprint(credentials: &[SavedCredential]) -> u64 {
    let mut identities = credentials
        .iter()
        .map(|credential| {
            let auth_source = match &credential.auth_source {
                CredentialAuthSource::Direct => "direct",
                CredentialAuthSource::Account => "account",
                CredentialAuthSource::AccountGroup => "account-group",
                CredentialAuthSource::Unsupported(value) => value.as_str(),
            };
            (
                credential.id.as_str(),
                credential.name.as_str(),
                credential.username.as_str(),
                auth_source,
                credential.account_id.as_deref().unwrap_or_default(),
                credential.account_ids.join("\u{1f}"),
                credential
                    .username_prompt_regex
                    .as_deref()
                    .unwrap_or_default(),
                credential
                    .password_prompt_regex
                    .as_deref()
                    .unwrap_or_default(),
                credential.enabled,
                credential.has_password,
            )
        })
        .collect::<Vec<_>>();
    identities.sort_by(|left, right| left.0.cmp(right.0));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    identities.hash(&mut hasher);
    hasher.finish()
}

impl ConnectionStore {
    /// Read-only catalog view shared by the duplicate planner and the commit.
    pub fn import_catalog(&self) -> Result<ImportCatalog, StorageError> {
        Ok(self.load_import_catalog()?.0)
    }

    /// Load the catalog and the already-redacted credential rows together.
    /// The commit path needs both, and sharing this read avoids querying the
    /// credentials table twice before the transaction starts.
    fn load_import_catalog(&self) -> Result<(ImportCatalog, Vec<SavedCredential>), StorageError> {
        let credentials = self.list_credentials()?;
        let catalog = ImportCatalog {
            connections: self.list_connections()?,
            groups: self.list_groups()?,
            passwords: self.list_passwords()?,
            ssh_keys: self.list_ssh_keys()?,
            otp_entries: self.list_otp_entries()?,
            // Keep proxy secrets ciphertext-only while building the import
            // catalog. Duplicate planning only needs stable ids and routing,
            // and a malformed legacy secret must not block unrelated imports.
            proxies: self.list_json_by_prefix(super::PROXIES_TABLE, super::PROXY_PREFIX)?,
            proxy_groups: self.list_proxy_groups()?,
            credential_fingerprint: credential_catalog_fingerprint(&credentials),
        };
        Ok((catalog, credentials))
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
        Ok(self
            .commit_import_plan(prepared, plan, None, expected_catalog, &mut |_| {})?
            .summary)
    }

    /// Commit a prepared import while honouring both duplicate plans.
    ///
    /// `credential_plan` resolves accounts and SSH keys; `None` keeps the legacy
    /// behaviour of reusing the first same-name record. `progress` is invoked
    /// from the writing thread with coarse stage updates so the wizard can show
    /// a progress bar without a second transaction.
    pub fn commit_import_plan(
        &self,
        mut prepared: PreparedSessionImport,
        plan: ImportPlan,
        credential_plan: Option<CredentialPlan>,
        expected_catalog: Option<CatalogFingerprint>,
        progress: &mut dyn FnMut(ImportProgress),
    ) -> Result<ImportCommitReport, StorageError> {
        let mut summary = ImportCommitSummary::default();
        let mut outcomes = Vec::new();
        let mut notices = std::mem::take(&mut prepared.notices);
        let count = prepared.connections.len();
        if plan.entries.len() != count {
            return Err(StorageError::InvalidData(
                "import plan does not match the prepared connections".to_string(),
            ));
        }
        progress(ImportProgress {
            phase: ImportProgressPhase::Preparing,
            done: 0,
            total: count,
        });

        let (catalog, stored_credentials) = self.load_import_catalog()?;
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
        // Groups are materialised only for connections this commit really
        // writes: a folder whose every connection was skipped or left
        // unchecked must not be left behind empty.
        fn resolve_group(
            groups: &mut Vec<Group>,
            path_map: &mut HashMap<Vec<String>, String>,
            next_sort: &mut i32,
            group_path: Option<&Vec<String>>,
        ) -> Option<String> {
            group_path.and_then(|segments| ensure_group_path(groups, path_map, next_sort, segments))
        }

        // Imported accounts keyed by their source id: a credential whose
        // account is not written still needs that account's login to fill
        // itself in.
        let source_accounts: HashMap<String, SavedPassword> = prepared
            .passwords
            .iter()
            .map(|password| (password.id.clone(), password.clone()))
            .collect();
        let (passwords, password_remap, unlinked_ids) = resolve_accounts(
            prepared.passwords,
            &catalog.passwords,
            credential_plan.as_ref(),
            &mut summary,
            &mut outcomes,
        );
        // Accounts a credential may legitimately point at once this import is
        // written: the stored ones plus the ones this commit creates. A plan
        // entry can name a record that is gone by the time we commit, and a
        // credential must never be linked to an account that does not exist.
        // The records themselves travel along because the link needs their
        // login, not just their id.
        let linked_accounts: HashMap<&str, &SavedPassword> = catalog
            .passwords
            .iter()
            .chain(passwords.iter())
            .map(|password| (password.id.as_str(), password))
            .collect();
        let (ssh_keys, key_remap, unlinked_key_ids) = resolve_ssh_keys(
            prepared.ssh_keys,
            &catalog.ssh_keys,
            credential_plan.as_ref(),
            &mut summary,
            &mut outcomes,
        );
        let unlinked_ids = unlinked_ids
            .into_iter()
            .chain(unlinked_key_ids)
            .collect::<HashSet<_>>();
        let (credentials, credential_remap) = resolve_credentials(
            std::mem::take(&mut prepared.credentials),
            &password_remap,
            &unlinked_ids,
            &stored_credentials,
            &source_accounts,
            &linked_accounts,
        );
        summary.autofill_credentials = credentials.len();
        progress(ImportProgress {
            phase: ImportProgressPhase::Credentials,
            done: outcomes.len(),
            total: outcomes.len(),
        });

        let existing_by_id: HashMap<String, SavedConnection> = catalog
            .connections
            .into_iter()
            .map(|connection| (connection.id.clone(), connection))
            .collect();

        let mut connections: Vec<SavedConnection> = Vec::with_capacity(count);
        let mut final_ids: HashMap<String, String> = HashMap::new();
        let mut skipped_ids: HashSet<String> = HashSet::new();
        let mut preserved_password_ids: HashSet<String> = HashSet::new();

        let (otp_entries, otp_remap) = resolve_otp_entries(
            std::mem::take(&mut prepared.otp_entries),
            &catalog.otp_entries,
        );
        let (mut proxies, proxy_remap) = resolve_proxies(
            std::mem::take(&mut prepared.proxies),
            &catalog.proxies,
            &password_remap,
        );
        let (proxy_groups, proxy_group_remap) = resolve_proxy_groups(
            std::mem::take(&mut prepared.proxy_groups),
            &catalog.proxy_groups,
        );
        for proxy in &mut proxies {
            if let Some(group_id) = proxy.group_id.clone() {
                if let Some(mapped) = proxy_group_remap.get(&group_id) {
                    proxy.group_id = Some(mapped.clone());
                } else {
                    proxy.group_id = None;
                    notices.push(SessionImportNotice {
                        session_name: proxy.name.clone(),
                        kind: SessionImportNoticeKind::MissingProxyGroupReference,
                    });
                }
            }
        }

        for ((index, connection), action) in
            prepared.connections.into_iter().enumerate().zip(actions)
        {
            let display_name = connection.name.clone();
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
            let source_id = saved.as_ref().map(|saved| saved.id.clone());
            let mut imported = match saved {
                Some(mut saved) => {
                    saved.id = uuid::Uuid::new_v4().to_string();
                    saved.group_id = None;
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
                    group_id: None,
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
            remap_auth_credentials(
                imported.auth.as_mut(),
                &password_remap,
                &key_remap,
                &otp_remap,
                &display_name,
                &mut notices,
            );
            remap_connection_network(
                imported.network.as_mut(),
                &proxy_remap,
                &display_name,
                &mut notices,
            );
            remap_post_login(
                imported.post_login.as_mut(),
                &otp_remap,
                &credential_remap,
                &password_remap,
                &display_name,
                &mut notices,
            );

            let target = plan.entry(index).and_then(|entry| {
                entry
                    .primary()
                    .map(|candidate| candidate.existing_id.clone())
            });
            let existing = target.and_then(|id| existing_by_id.get(&id).cloned());
            let (final_connection, final_action) = match (action, existing) {
                (ImportAction::Skip, _) => {
                    summary.skipped += 1;
                    outcomes.push(ImportOutcome {
                        target: ImportOutcomeTarget::Connection,
                        index,
                        name: display_name,
                        result: ImportOutcomeResult::Skipped,
                    });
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
                    merged.group_id = match existing_group {
                        Some(group_id) => Some(group_id),
                        None => resolve_group(
                            &mut groups,
                            &mut path_map,
                            &mut next_sort,
                            group_path.as_ref(),
                        ),
                    };
                    preserved_password_ids.insert(merged.id.clone());
                    (merged, ImportAction::Merge)
                }
                (ImportAction::Replace, Some(existing)) => {
                    imported.group_id = resolve_group(
                        &mut groups,
                        &mut path_map,
                        &mut next_sort,
                        group_path.as_ref(),
                    );
                    let previous_group = existing.group_id.clone();
                    let replaced = replace_connection(&existing, &imported);
                    if replaced.group_id != previous_group {
                        summary.moved_groups += 1;
                    }
                    preserved_password_ids.insert(replaced.id.clone());
                    (replaced, ImportAction::Replace)
                }
                _ => {
                    imported.group_id = resolve_group(
                        &mut groups,
                        &mut path_map,
                        &mut next_sort,
                        group_path.as_ref(),
                    );
                    (imported, ImportAction::Create)
                }
            };

            match final_action {
                ImportAction::Create => summary.imported += 1,
                ImportAction::Merge => summary.merged += 1,
                ImportAction::Replace => summary.replaced += 1,
                ImportAction::Skip => {}
            }
            let result = match final_action {
                ImportAction::Create => ImportOutcomeResult::Created {
                    id: final_connection.id.clone(),
                },
                ImportAction::Merge => ImportOutcomeResult::Merged {
                    id: final_connection.id.clone(),
                },
                ImportAction::Replace => ImportOutcomeResult::Replaced {
                    id: final_connection.id.clone(),
                },
                ImportAction::Skip => ImportOutcomeResult::Skipped,
            };
            outcomes.push(ImportOutcome {
                target: ImportOutcomeTarget::Connection,
                index,
                name: display_name,
                result,
            });
            if let Some(id) = source_id {
                final_ids.insert(id, final_connection.id.clone());
            }
            connections.push(final_connection);
            if index % 64 == 0 {
                progress(ImportProgress {
                    phase: ImportProgressPhase::Sessions,
                    done: index,
                    total: count,
                });
            }
        }
        progress(ImportProgress {
            phase: ImportProgressPhase::Sessions,
            done: count,
            total: count,
        });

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

        progress(ImportProgress {
            phase: ImportProgressPhase::Proxy,
            done: connections.len(),
            total: connections.len(),
        });
        summary.dropped_credentials = strip_unlinked_credentials(&mut connections, &unlinked_ids);

        self.preserve_inline_passwords(&mut connections, &preserved_password_ids)?;

        let crypto = self.credential_crypto()?;
        let needs_master_key = passwords.iter().any(password_has_secret)
            || ssh_keys.iter().any(ssh_key_has_secret)
            || credentials.iter().any(credential_has_secret)
            || otp_entries.iter().any(|entry| entry.secret.is_some())
            || proxies.iter().any(|proxy| proxy.password.is_some())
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
        let credentials = credentials
            .into_iter()
            .map(|entry| prepare_credential(entry, &crypto, master_key))
            .collect::<Result<Vec<_>, _>>()?;
        let otp_entries = otp_entries
            .into_iter()
            .map(|entry| prepare_otp(entry, &crypto, master_key))
            .collect::<Result<Vec<_>, _>>()?;
        let proxies = proxies
            .into_iter()
            .map(|entry| prepare_proxy(entry, &crypto, master_key))
            .collect::<Result<Vec<_>, _>>()?;
        let prepared_connections =
            prepare_connections_for_storage(&connections, &crypto, master_key)?;

        progress(ImportProgress {
            phase: ImportProgressPhase::Committing,
            done: 0,
            total: prepared_connections.len(),
        });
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
        for credential in &credentials {
            write_json_in_txn(
                &txn,
                CREDENTIALS_TABLE,
                &entity_key(CREDENTIAL_PREFIX, &credential.id),
                credential,
            )?;
        }
        for entry in &otp_entries {
            write_json_in_txn(
                &txn,
                super::OTP_ACCOUNTS_TABLE,
                &entity_key(super::OTP_PREFIX, &entry.id),
                entry,
            )?;
        }
        for proxy in &proxies {
            write_json_in_txn(
                &txn,
                super::PROXIES_TABLE,
                &entity_key(super::PROXY_PREFIX, &proxy.id),
                proxy,
            )?;
        }
        if !proxy_group_remap.is_empty() || !proxy_groups.is_empty() {
            let groups = catalog
                .proxy_groups
                .iter()
                .cloned()
                .chain(proxy_groups.iter().cloned())
                .collect::<Vec<_>>();
            write_json_in_txn(
                &txn,
                super::SETTINGS_TABLE,
                super::SETTINGS_PROXY_GROUPS,
                &serde_json::json!({ "groups": groups }),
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
        if !credentials.is_empty() {
            self.invalidate_credential_inputs();
        }
        if !otp_entries.is_empty() {
            self.invalidate_credential_inputs();
        }
        if !ssh_keys.is_empty() {
            bump_ssh_key_revision();
        }
        Ok(ImportCommitReport {
            summary,
            outcomes,
            notices,
        })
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

/// Resolve imported accounts against the stored ones using the wizard's plan.
///
/// Returns the records to write, the id remap for session references, and the
/// imported ids that were skipped without a target (their references are
/// stripped from the sessions afterwards).
/// Resolve the autofill credentials of this import.
///
/// A credential is linked to an account only when it carries exactly that
/// account's username and password itself: linking grants the terminal the
/// right to answer a prompt with the account's secret, so it is never implied by
/// a mere pointer. Every other credential - including one that only references
/// an account - is written standalone, carrying the login it can offer (its own,
/// or the imported account's when it has none) plus its prompt patterns, which
/// is what the terminal needs to answer a login prompt at all. No account is
/// ever created, merged or replaced just to give a credential something to point
/// at.
fn resolve_credentials(
    entries: Vec<SavedCredential>,
    account_remap: &HashMap<String, String>,
    unlinked_accounts: &HashSet<String>,
    existing: &[SavedCredential],
    source_accounts: &HashMap<String, SavedPassword>,
    linked_accounts: &HashMap<&str, &SavedPassword>,
) -> (Vec<SavedCredential>, HashMap<String, String>) {
    if entries.is_empty() {
        return (Vec::new(), HashMap::new());
    }
    let referenced: HashSet<&str> = existing
        .iter()
        .filter_map(|credential| credential.account_id.as_deref())
        .collect();
    let mut standalone_known: HashSet<(String, String)> = existing
        .iter()
        .filter(|credential| credential.auth_source.is_direct())
        .map(|credential| {
            (
                fold_credential_key(&credential.name),
                fold_credential_key(&credential.username),
            )
        })
        .collect();
    let mut next_order = existing
        .iter()
        .map(|credential| credential.sort_order)
        .max()
        .unwrap_or(-1);
    let mut write = Vec::new();
    let mut remap = existing
        .iter()
        .map(|credential| (credential.id.clone(), credential.id.clone()))
        .collect::<HashMap<_, _>>();
    for mut entry in entries {
        let source_id = entry.account_id.clone();
        let source_credential_id = entry.id.clone();
        // The account this credential could point at: a stored record the plan
        // named, or a newly written account that keeps its source id. It only
        // becomes a link when the credential carries that account's exact login.
        let candidate_account = source_id.as_deref().and_then(|id| {
            if unlinked_accounts.contains(id) {
                return None;
            }
            match account_remap.get(id) {
                Some(target) => linked_accounts.get(target.as_str()).copied(),
                None => source_accounts
                    .get(id)
                    .filter(|account| linked_accounts.contains_key(account.id.as_str())),
            }
        });
        let linked_account =
            candidate_account.filter(|account| credential_login_matches_account(&entry, account));
        match linked_account {
            Some(account) => {
                let account_id = account.id.clone();
                if referenced.contains(account_id.as_str()) {
                    continue;
                }
                entry.auth_source = CredentialAuthSource::Account;
                entry.account_id = Some(account_id);
                entry.account_ids.clear();
                entry.username.clear();
                entry.password = None;
                entry.has_password = false;
            }
            None => {
                // An unknown source never becomes an authorization to use a
                // secret, so it is not turned into a standalone credential.
                if matches!(entry.auth_source, CredentialAuthSource::Unsupported(_)) {
                    continue;
                }
                // Nothing to point at: fill the login in from the imported
                // account so the credential stands on its own.
                let account = source_id.as_deref().and_then(|id| source_accounts.get(id));
                if entry.username.trim().is_empty()
                    && let Some(account) = account
                {
                    entry.username.clone_from(&account.username);
                }
                if entry.password.is_none() {
                    entry.password = account.and_then(|account| account.password.clone());
                }
                entry.auth_source = CredentialAuthSource::Direct;
                entry.account_id = None;
                entry.account_ids.clear();
                let key = (
                    fold_credential_key(&entry.name),
                    fold_credential_key(&entry.username),
                );
                if !standalone_known.insert(key) {
                    continue;
                }
            }
        }
        entry.id = uuid::Uuid::new_v4().to_string();
        remap.insert(source_credential_id, entry.id.clone());
        next_order += 1;
        entry.sort_order = next_order;
        write.push(entry);
    }
    (write, remap)
}

fn fold_credential_key(value: &str) -> String {
    value.trim().to_lowercase()
}

fn resolve_accounts(
    entries: Vec<SavedPassword>,
    existing: &[SavedPassword],
    plan: Option<&CredentialPlan>,
    summary: &mut ImportCommitSummary,
    outcomes: &mut Vec<ImportOutcome>,
) -> (Vec<SavedPassword>, HashMap<String, String>, HashSet<String>) {
    let by_id: HashMap<String, &SavedPassword> = existing
        .iter()
        .map(|password| (password.id.clone(), password))
        .collect();
    let mut known: HashMap<(String, String), String> = HashMap::new();
    for password in existing {
        if let Some(key) = credential_key(&password.name, &password.username) {
            known.entry(key).or_insert_with(|| password.id.clone());
        }
    }

    let mut remap = HashMap::new();
    let mut unlinked = HashSet::new();
    let mut write = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        let name = entry.name.clone();
        let source_id = entry.id.clone();
        let planned = plan.and_then(|plan| plan.entry(CredentialKind::Account, index));
        let action = match planned {
            Some(planned) => Some(planned.action.clone()),
            None => credential_key(&entry.name, &entry.username)
                .and_then(|key| known.get(&key).cloned())
                .map(|id| {
                    CredentialAction::Reuse(ExistingCredential {
                        id,
                        name: entry.name.clone(),
                    })
                }),
        };

        let result = match action {
            Some(CredentialAction::Reuse(existing)) => {
                summary.duplicate_credentials += 1;
                if by_id.contains_key(&existing.id) {
                    remap.insert(source_id, existing.id.clone());
                    ImportOutcomeResult::Reused { id: existing.id }
                } else {
                    // The record the plan named is gone, so nothing can point
                    // at it: sessions and credentials fall back to their own
                    // data instead of a dangling reference.
                    unlinked.insert(source_id);
                    ImportOutcomeResult::Skipped
                }
            }
            Some(CredentialAction::Merge(existing)) => {
                summary.duplicate_credentials += 1;
                match by_id.get(&existing.id) {
                    Some(stored) => {
                        remap.insert(source_id, existing.id.clone());
                        let merged = merge_password(stored, &entry);
                        let id = merged.id.clone();
                        write.push(merged);
                        ImportOutcomeResult::Merged { id }
                    }
                    None => {
                        unlinked.insert(source_id);
                        ImportOutcomeResult::Skipped
                    }
                }
            }
            Some(CredentialAction::Replace(existing)) => {
                summary.duplicate_credentials += 1;
                match by_id.get(&existing.id) {
                    Some(stored) => {
                        remap.insert(source_id, existing.id.clone());
                        let replaced = replace_password(stored, &entry);
                        let id = replaced.id.clone();
                        write.push(replaced);
                        ImportOutcomeResult::Replaced { id }
                    }
                    None => {
                        unlinked.insert(source_id);
                        ImportOutcomeResult::Skipped
                    }
                }
            }
            Some(CredentialAction::Skip) => {
                summary.skipped_credentials += 1;
                match planned.and_then(|planned| planned.primary()) {
                    // The stored duplicate still exists, so sessions keep a
                    // working login instead of losing their account.
                    Some(candidate) if by_id.contains_key(&candidate.existing.id) => {
                        remap.insert(source_id, candidate.existing.id.clone());
                        ImportOutcomeResult::Reused {
                            id: candidate.existing.id.clone(),
                        }
                    }
                    _ => {
                        unlinked.insert(source_id);
                        ImportOutcomeResult::Skipped
                    }
                }
            }
            Some(CredentialAction::Create) | None => {
                if let Some(key) = credential_key(&entry.name, &entry.username) {
                    known.insert(key, entry.id.clone());
                }
                let id = entry.id.clone();
                write.push(entry);
                ImportOutcomeResult::Created { id }
            }
        };
        outcomes.push(ImportOutcome {
            target: ImportOutcomeTarget::Account,
            index,
            name,
            result,
        });
    }
    (write, remap, unlinked)
}

fn resolve_ssh_keys(
    entries: Vec<SshKey>,
    existing: &[SshKey],
    plan: Option<&CredentialPlan>,
    summary: &mut ImportCommitSummary,
    outcomes: &mut Vec<ImportOutcome>,
) -> (Vec<SshKey>, HashMap<String, String>, HashSet<String>) {
    let by_id: HashMap<String, &SshKey> =
        existing.iter().map(|key| (key.id.clone(), key)).collect();
    let mut known: HashMap<String, String> = HashMap::new();
    for key in existing {
        let name = key.name.trim().to_lowercase();
        if !name.is_empty() {
            known.entry(name).or_insert_with(|| key.id.clone());
        }
    }

    let mut remap = HashMap::new();
    let mut unlinked = HashSet::new();
    let mut write = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        let name = entry.name.clone();
        let source_id = entry.id.clone();
        let planned = plan.and_then(|plan| plan.entry(CredentialKind::SshKey, index));
        let action = match planned {
            Some(planned) => Some(planned.action.clone()),
            None => {
                let folded = entry.name.trim().to_lowercase();
                (!folded.is_empty())
                    .then(|| known.get(&folded).cloned())
                    .flatten()
                    .map(|id| {
                        CredentialAction::Reuse(ExistingCredential {
                            id,
                            name: entry.name.clone(),
                        })
                    })
            }
        };

        let result = match action {
            Some(CredentialAction::Reuse(existing)) => {
                summary.duplicate_credentials += 1;
                remap.insert(source_id, existing.id.clone());
                ImportOutcomeResult::Reused { id: existing.id }
            }
            Some(CredentialAction::Merge(existing)) => {
                summary.duplicate_credentials += 1;
                remap.insert(source_id, existing.id.clone());
                match by_id.get(&existing.id) {
                    Some(stored) => {
                        let merged = merge_ssh_key(stored, &entry);
                        let id = merged.id.clone();
                        write.push(merged);
                        ImportOutcomeResult::Merged { id }
                    }
                    None => ImportOutcomeResult::Skipped,
                }
            }
            Some(CredentialAction::Replace(existing)) => {
                summary.duplicate_credentials += 1;
                remap.insert(source_id, existing.id.clone());
                match by_id.get(&existing.id) {
                    Some(stored) => {
                        let replaced = replace_ssh_key(stored, &entry);
                        let id = replaced.id.clone();
                        write.push(replaced);
                        ImportOutcomeResult::Replaced { id }
                    }
                    None => ImportOutcomeResult::Skipped,
                }
            }
            Some(CredentialAction::Skip) => {
                summary.skipped_credentials += 1;
                match planned.and_then(|planned| planned.primary()) {
                    Some(candidate) => {
                        remap.insert(source_id, candidate.existing.id.clone());
                        ImportOutcomeResult::Reused {
                            id: candidate.existing.id.clone(),
                        }
                    }
                    None => {
                        unlinked.insert(source_id);
                        ImportOutcomeResult::Skipped
                    }
                }
            }
            Some(CredentialAction::Create) | None => {
                let folded = entry.name.trim().to_lowercase();
                if !folded.is_empty() {
                    known.insert(folded, entry.id.clone());
                }
                let id = entry.id.clone();
                write.push(entry);
                ImportOutcomeResult::Created { id }
            }
        };
        outcomes.push(ImportOutcome {
            target: ImportOutcomeTarget::SshKey,
            index,
            name,
            result,
        });
    }
    (write, remap, unlinked)
}

/// Drop session references to imported credentials that were skipped without a
/// replacement record, so no connection points at a missing id.
fn strip_unlinked_credentials(
    connections: &mut [SavedConnection],
    unlinked: &HashSet<String>,
) -> usize {
    if unlinked.is_empty() {
        return 0;
    }
    let mut dropped = 0;
    for connection in connections {
        let Some(auth) = connection.auth.as_mut() else {
            continue;
        };
        for slot in [
            &mut auth.account_id,
            &mut auth.password_id,
            &mut auth.key_id,
        ] {
            if slot.as_deref().is_some_and(|id| unlinked.contains(id)) {
                *slot = None;
                dropped += 1;
            }
        }
        // Credential-source hints without a referenced record would leave the
        // session pointing at nothing, so drop them with the reference.
        if auth.account_id.is_none() && auth.password_id.is_none() {
            if matches!(
                auth.password_source,
                Some(ConnectionPasswordSource::Account)
            ) {
                auth.password_source = None;
            }
            if matches!(
                auth.username_source,
                Some(ConnectionUsernameSource::Account)
            ) {
                auth.username_source = None;
            }
        }
    }
    dropped
}

fn remap_auth_credentials(
    auth: Option<&mut nyaterm_core::ConnectionAuth>,
    passwords: &HashMap<String, String>,
    keys: &HashMap<String, String>,
    otps: &HashMap<String, String>,
    session_name: &str,
    notices: &mut Vec<SessionImportNotice>,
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
    if let Some(id) = auth.otp_id.clone() {
        if let Some(remapped) = otps.get(&id) {
            auth.otp_id = Some(remapped.clone());
        } else {
            auth.otp_id = None;
            notices.push(SessionImportNotice {
                session_name: session_name.to_string(),
                kind: SessionImportNoticeKind::MissingOtpReference,
            });
        }
    }
}

fn remap_connection_network(
    network: Option<&mut nyaterm_core::ConnectionNetwork>,
    proxies: &HashMap<String, String>,
    session_name: &str,
    notices: &mut Vec<SessionImportNotice>,
) {
    let Some(network) = network else { return };
    if let Some(id) = network.proxy_id.clone() {
        if let Some(remapped) = proxies.get(&id) {
            network.proxy_id = Some(remapped.clone());
        } else {
            network.proxy_id = None;
            notices.push(SessionImportNotice {
                session_name: session_name.to_string(),
                kind: SessionImportNoticeKind::MissingProxyReference,
            });
        }
    }
    if let Some(id) = network.proxy_jump_id.clone()
        && let Some(remapped) = proxies.get(&id)
    {
        network.proxy_jump_id = Some(remapped.clone());
    }
}

fn remap_post_login(
    post_login: Option<&mut nyaterm_core::ConnectionPostLogin>,
    otps: &HashMap<String, String>,
    credentials: &HashMap<String, String>,
    passwords: &HashMap<String, String>,
    session_name: &str,
    notices: &mut Vec<SessionImportNotice>,
) {
    let Some(post_login) = post_login else { return };
    for step in &mut post_login.steps {
        for candidate in &mut step.candidates {
            match &mut candidate.send {
                nyaterm_core::PostLoginSend::Otp { otp_id } => {
                    if let Some(remapped) = otps.get(otp_id) {
                        *otp_id = remapped.clone();
                    } else {
                        candidate.send = nyaterm_core::PostLoginSend::Literal(String::new());
                        notices.push(SessionImportNotice {
                            session_name: session_name.to_string(),
                            kind: SessionImportNoticeKind::MissingOtpReference,
                        });
                    }
                }
                nyaterm_core::PostLoginSend::Password {
                    credential_id,
                    account_id,
                } => {
                    if let Some(remapped) = credentials.get(credential_id) {
                        *credential_id = remapped.clone();
                    } else {
                        candidate.send = nyaterm_core::PostLoginSend::Literal(String::new());
                        notices.push(SessionImportNotice {
                            session_name: session_name.to_string(),
                            kind: SessionImportNoticeKind::MissingCredentialReference,
                        });
                        continue;
                    }
                    if let Some(id) = account_id.as_deref().and_then(|id| passwords.get(id)) {
                        *account_id = Some(id.clone());
                    }
                }
                nyaterm_core::PostLoginSend::Literal(_) => {}
            }
        }
    }
}

fn resolve_otp_entries(
    entries: Vec<OtpEntry>,
    existing: &[OtpEntry],
) -> (Vec<OtpEntry>, HashMap<String, String>) {
    let existing_ids: HashSet<&str> = existing.iter().map(|entry| entry.id.as_str()).collect();
    let mut write = Vec::new();
    let mut remap = existing
        .iter()
        .map(|entry| (entry.id.clone(), entry.id.clone()))
        .collect::<HashMap<_, _>>();
    for mut entry in entries {
        let source = entry.id.clone();
        if existing_ids.contains(source.as_str()) {
            remap.insert(source, entry.id.clone());
        } else {
            entry.id = uuid::Uuid::new_v4().to_string();
            remap.insert(source, entry.id.clone());
            write.push(entry);
        }
    }
    (write, remap)
}

fn resolve_proxies(
    entries: Vec<ProxyConfig>,
    existing: &[ProxyConfig],
    passwords: &HashMap<String, String>,
) -> (Vec<ProxyConfig>, HashMap<String, String>) {
    let existing_ids: HashSet<&str> = existing.iter().map(|entry| entry.id.as_str()).collect();
    let mut remap = existing
        .iter()
        .map(|entry| (entry.id.clone(), entry.id.clone()))
        .collect::<HashMap<_, _>>();
    let mut write = Vec::new();
    for mut entry in entries {
        let source = entry.id.clone();
        if existing_ids.contains(source.as_str()) {
            remap.insert(source, entry.id.clone());
            continue;
        }
        entry.id = uuid::Uuid::new_v4().to_string();
        if let Some(id) = entry
            .password_id
            .as_deref()
            .and_then(|id| passwords.get(id))
        {
            entry.password_id = Some(id.clone());
        } else if entry.password_id.is_some() {
            entry.password_id = None;
        }
        remap.insert(source, entry.id.clone());
        write.push(entry);
    }
    (write, remap)
}

fn resolve_proxy_groups(
    entries: Vec<ProxyGroup>,
    existing: &[ProxyGroup],
) -> (Vec<ProxyGroup>, HashMap<String, String>) {
    let existing_ids: HashSet<&str> = existing.iter().map(|entry| entry.id.as_str()).collect();
    let mut remap = existing
        .iter()
        .map(|entry| (entry.id.clone(), entry.id.clone()))
        .collect::<HashMap<_, _>>();
    let mut write = Vec::new();
    for mut entry in entries {
        let source = entry.id.clone();
        if existing_ids.contains(source.as_str()) {
            remap.insert(source, entry.id.clone());
        } else {
            entry.id = uuid::Uuid::new_v4().to_string();
            remap.insert(source, entry.id.clone());
            write.push(entry);
        }
    }
    (write, remap)
}

fn prepare_otp(
    mut entry: OtpEntry,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<OtpEntry, StorageError> {
    entry.secret = encrypt_import_secret(entry.secret, crypto, master_key)?;
    entry.has_secret = entry.secret.is_some();
    Ok(entry)
}

fn prepare_proxy(
    mut entry: ProxyConfig,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<ProxyConfig, StorageError> {
    if let Some(password) = entry.password.take().filter(|value| !value.is_empty()) {
        let encrypted = crypto.encrypt_secret(
            master_key.ok_or(StorageError::MissingMasterKey)?,
            password.expose_secret(),
        )?;
        entry.password = Some(format!("{}{}", super::PROXY_SECRET_PREFIX, encrypted).into());
    }
    Ok(entry)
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

/// True when a credential stores a secret of its own, which only standalone
/// credentials do: an account-linked one keeps the secret on the account.
fn credential_has_secret(entry: &SavedCredential) -> bool {
    entry.auth_source.is_direct()
        && entry
            .password
            .as_ref()
            .is_some_and(|value| !value.expose_secret().trim().is_empty())
}

/// Encrypt what a standalone credential carries; an account-linked credential
/// must never keep a secret of its own.
fn prepare_credential(
    mut entry: SavedCredential,
    crypto: &nyaterm_core::CredentialCrypto,
    master_key: Option<&str>,
) -> Result<SavedCredential, StorageError> {
    if !entry.auth_source.is_direct() {
        entry.password = None;
        entry.has_password = false;
        return Ok(entry);
    }
    entry.password = encrypt_import_secret(entry.password, crypto, master_key)?;
    entry.has_password = entry.password.is_some();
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
        ConnectionType, ConnectionUsernameSource, CredentialAuthSource, ImportAction,
        PreparedSessionConnection, PreparedSessionImport, SavedConnection, SavedCredential,
        SavedPassword,
    };

    use super::{
        ConnectionStore, ImportOutcomeResult, ImportOutcomeTarget, ImportProgressPhase,
        META_MASTER_KEY, META_TABLE,
    };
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
    fn a_skipped_connection_does_not_leave_its_group_behind() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-skip-empty-group");
        let store = ConnectionStore::open(&dir).expect("open store");
        let prepared = prepared_import();
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(nyaterm_core::ImportAction::Skip);

        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("skip import");
        assert_eq!(summary.skipped, 1);
        assert!(
            store.list_groups().expect("groups").is_empty(),
            "a folder whose only connection was skipped must not be created"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn only_written_connections_bring_their_folder() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-skip-group-subtree");
        let store = ConnectionStore::open(&dir).expect("open store");
        let mut prepared = prepared_import();
        let mut skipped = prepared.connections[0].clone();
        skipped.name = "Skipped shell".to_string();
        skipped.group_path = Some(vec!["Imported".to_string(), "Skipped".to_string()]);
        prepared.connections.push(skipped);
        prepared
            .groups
            .push(vec!["Imported".to_string(), "Skipped".to_string()]);
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(nyaterm_core::ImportAction::Create);
        assert!(plan.set_entry(1, nyaterm_core::ImportAction::Skip));

        let summary = store
            .commit_session_import_with_plan(prepared, plan, Some(catalog.fingerprint()))
            .expect("mixed import");
        assert_eq!(summary.imported, 1);
        assert_eq!(summary.skipped, 1);
        let groups = store.list_groups().expect("groups");
        assert_eq!(groups.len(), 1, "only the written row's folder is created");
        assert_eq!(groups[0].name, "Imported");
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
    fn credential_catalog_change_rejects_a_stale_import_plan() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-stale-credential");
        let store = ConnectionStore::open(&dir).expect("open store");
        let mut prepared = single_connection(prepared_saved_ssh("source", "Imported", None));
        prepared.credentials.push(SavedCredential {
            id: uuid::Uuid::new_v4().to_string(),
            sort_order: 0,
            name: "prod-login".to_string(),
            username: "deploy".to_string(),
            auth_source: CredentialAuthSource::Direct,
            account_id: None,
            account_ids: Vec::new(),
            password: Some("secret".to_string().into()),
            username_prompt_regex: None,
            password_prompt_regex: None,
            enabled: true,
            has_password: true,
        });
        let catalog = store.import_catalog().expect("catalog");
        let plan = nyaterm_core::plan_import(&prepared, &catalog);
        let credential_plan = nyaterm_core::plan_credentials(&prepared, &catalog);
        let expected = catalog.fingerprint();

        store
            .save_credential(SavedCredential {
                id: String::new(),
                sort_order: 0,
                name: "created-while-wizard-open".to_string(),
                username: "deploy".to_string(),
                auth_source: CredentialAuthSource::Direct,
                account_id: None,
                account_ids: Vec::new(),
                password: Some("other-secret".to_string().into()),
                username_prompt_regex: None,
                password_prompt_regex: None,
                enabled: true,
                has_password: true,
            })
            .expect("save concurrent credential");

        let result = store.commit_import_plan(
            prepared,
            plan,
            Some(credential_plan),
            Some(expected),
            &mut |_| {},
        );
        assert!(matches!(result, Err(StorageError::StaleImportPlan)));
        assert_eq!(store.list_connections().expect("connections").len(), 0);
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
    fn credential_plan_merges_accounts_and_reports_progress() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-credential-merge");
        let store = ConnectionStore::open(&dir).expect("open store");
        store
            .commit_session_import(prepared_import())
            .expect("first import");
        let existing_id = store.list_passwords().expect("passwords")[0].id.clone();

        let prepared = second_import_with_account();
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(ImportAction::Create);
        let credentials = nyaterm_core::plan_credentials(&prepared, &catalog);
        assert!(credentials.has_duplicates());

        let mut phases = Vec::new();
        let report = store
            .commit_import_plan(
                prepared,
                plan,
                Some(credentials),
                Some(catalog.fingerprint()),
                &mut |progress| phases.push(progress.phase),
            )
            .expect("commit with credential plan");

        assert_eq!(report.summary.duplicate_credentials, 1);
        assert_eq!(report.summary.imported, 1);
        assert_eq!(store.list_passwords().expect("passwords").len(), 1);
        assert!(report.outcomes.iter().any(|outcome| {
            outcome.target == ImportOutcomeTarget::Account
                && outcome.result
                    == ImportOutcomeResult::Merged {
                        id: existing_id.clone(),
                    }
        }));
        assert!(phases.contains(&ImportProgressPhase::Sessions));
        assert!(phases.contains(&ImportProgressPhase::Credentials));
        assert_eq!(
            *phases.last().expect("last phase"),
            ImportProgressPhase::Committing
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn skipped_credentials_keep_or_drop_session_references() {
        let dir = crate::storage::tests::unique_temp_dir("session-import-credential-skip");
        let store = ConnectionStore::open(&dir).expect("open store");
        store
            .commit_session_import(prepared_import())
            .expect("first import");
        let existing_id = store.list_passwords().expect("passwords")[0].id.clone();

        // Skip with a stored duplicate: sessions keep pointing at the record.
        let prepared = second_import_with_account();
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(ImportAction::Create);
        let mut credentials = nyaterm_core::plan_credentials(&prepared, &catalog);
        credentials.set_all(nyaterm_core::CredentialAction::Skip);
        let report = store
            .commit_import_plan(
                prepared,
                plan,
                Some(credentials),
                Some(catalog.fingerprint()),
                &mut |_| {},
            )
            .expect("commit skipped account");

        assert_eq!(report.summary.skipped_credentials, 1);
        assert_eq!(report.summary.dropped_credentials, 0);
        assert_eq!(store.list_passwords().expect("passwords").len(), 1);
        let loaded = store.load_sessions().expect("load sessions");
        let second = loaded
            .connections
            .iter()
            .find(|connection| connection.name == "Second shell")
            .expect("second shell");
        assert_eq!(
            second.auth.as_ref().expect("auth").account_id.as_deref(),
            Some(existing_id.as_str())
        );

        // Skip without any stored candidate: the session loses the reference.
        let mut prepared = second_import_with_account();
        prepared.passwords[0].name = "Brand new account".to_string();
        prepared.connections[0].name = "Third shell".to_string();
        let catalog = store.import_catalog().expect("catalog");
        let mut plan = nyaterm_core::plan_import(&prepared, &catalog);
        plan.set_all(ImportAction::Create);
        let mut credentials = nyaterm_core::plan_credentials(&prepared, &catalog);
        credentials.set_all(nyaterm_core::CredentialAction::Skip);
        let report = store
            .commit_import_plan(
                prepared,
                plan,
                Some(credentials),
                Some(catalog.fingerprint()),
                &mut |_| {},
            )
            .expect("commit unlinked account");

        assert_eq!(report.summary.dropped_credentials, 1);
        assert_eq!(store.list_passwords().expect("passwords").len(), 1);
        let loaded = store.load_sessions().expect("load sessions");
        let third = loaded
            .connections
            .iter()
            .find(|connection| connection.name == "Third shell")
            .expect("third shell");
        let auth = third.auth.as_ref().expect("auth");
        assert_eq!(auth.account_id, None);
        assert_eq!(auth.password_source, None);
        std::fs::remove_dir_all(dir).ok();
    }

    fn second_import_with_account() -> PreparedSessionImport {
        let mut base = prepared_import();
        let mut connection = base.connections.pop().expect("prepared connection");
        connection.name = "Second shell".to_string();
        connection.auth = Some(ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("password-1".to_string()),
            password_source: Some(ConnectionPasswordSource::Account),
            username_source: Some(ConnectionUsernameSource::Account),
            ..ConnectionAuth::default()
        });
        PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: base.groups,
            passwords: base.passwords,
            ssh_keys: Vec::new(),
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
            connections: vec![connection],
            notices: Vec::new(),
        }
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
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
