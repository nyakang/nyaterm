//! Duplicate detection for credential imports.
//!
//! Connections carry two different kinds of credentials and the import wizard
//! presents them separately, because they are stored and compared differently:
//!
//! * **SSH keys** (`SshKey`, referenced by `ConnectionAuth::key_id`) hold key
//!   material, a certificate and a passphrase.
//! * **Accounts** (`SavedPassword`, referenced by `ConnectionAuth::account_id`
//!   or the legacy `password_id`) are named username/password pairs.
//!
//! Stored records keep their secrets encrypted, so the planner only compares
//! what is readable without a master key: names, usernames and the presence of
//! secret material. A same-name key is therefore `SameNameOnly` and defaults to
//! `Skip`, while a same-name-matching-username account is `Exact`.

use std::collections::HashMap;

use crate::{
    CatalogFingerprint, ImportCatalog, PreparedSessionImport, SavedPassword, SecretString, SshKey,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CredentialKind {
    Account,
    SshKey,
}

impl CredentialKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::SshKey => "ssh_key",
        }
    }
}

/// Normalized identity shared by planning and display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialIdentity {
    pub kind: CredentialKind,
    /// Display name exactly as imported.
    pub name: String,
    /// Comparison discriminator: folded username, or folded name for keys.
    pub discriminator: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialConfidence {
    /// Name and discriminator both match: the records describe the same login.
    Exact,
    /// Only the name matches. SSH keys land here because stored key material is
    /// encrypted and cannot be compared.
    SameNameOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialAction {
    /// Write a new record.
    Create,
    /// Point sessions at an existing record and leave it untouched.
    Reuse(ExistingCredential),
    /// Keep the existing record, filling only its empty fields.
    Merge(ExistingCredential),
    /// Leave both records alone and unlink the imported sessions.
    Skip,
    /// Overwrite the existing record while keeping its id.
    Replace(ExistingCredential),
}

/// Which stored record a decision targets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExistingCredential {
    pub id: String,
    pub name: String,
}

impl CredentialAction {
    pub fn is_duplicate(&self) -> bool {
        !matches!(self, Self::Create)
    }

    pub fn existing(&self) -> Option<&ExistingCredential> {
        match self {
            Self::Reuse(existing) | Self::Merge(existing) | Self::Replace(existing) => {
                Some(existing)
            }
            Self::Create | Self::Skip => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CredentialCandidate {
    pub existing: ExistingCredential,
    pub confidence: CredentialConfidence,
    /// Field names that differ, for the merge/replace explanation.
    pub differing_fields: Vec<&'static str>,
}

#[derive(Clone, Debug)]
pub struct PlannedCredential {
    pub kind: CredentialKind,
    /// Index into `PreparedSessionImport::passwords` or `::ssh_keys`.
    pub index: usize,
    pub identity: CredentialIdentity,
    pub candidates: Vec<CredentialCandidate>,
    pub action: CredentialAction,
}

impl PlannedCredential {
    pub fn confidence(&self) -> Option<CredentialConfidence> {
        self.candidates
            .first()
            .map(|candidate| candidate.confidence)
    }

    pub fn primary(&self) -> Option<&CredentialCandidate> {
        self.candidates.first()
    }
}

/// Credential half of an import plan. Mirrors [`crate::ImportPlan`] so the
/// wizard can treat both tables identically.
#[derive(Clone, Debug)]
pub struct CredentialPlan {
    pub entries: Vec<PlannedCredential>,
    pub fingerprint: CatalogFingerprint,
}

impl CredentialPlan {
    pub fn empty(fingerprint: CatalogFingerprint) -> Self {
        Self {
            entries: Vec::new(),
            fingerprint,
        }
    }

    pub fn has_duplicates(&self) -> bool {
        self.entries.iter().any(|entry| entry.action.is_duplicate())
    }

    pub fn entry(&self, kind: CredentialKind, index: usize) -> Option<&PlannedCredential> {
        self.entries
            .iter()
            .find(|entry| entry.kind == kind && entry.index == index)
    }

    pub fn entry_mut(
        &mut self,
        kind: CredentialKind,
        index: usize,
    ) -> Option<&mut PlannedCredential> {
        self.entries
            .iter_mut()
            .find(|entry| entry.kind == kind && entry.index == index)
    }

    pub fn set_entry(
        &mut self,
        kind: CredentialKind,
        index: usize,
        action: CredentialAction,
    ) -> bool {
        let Some(entry) = self.entry_mut(kind, index) else {
            return false;
        };
        if entry.candidates.is_empty() && !matches!(action, CredentialAction::Skip) {
            return false;
        }
        entry.action = action;
        true
    }

    /// Apply one action to every entry.
    ///
    /// Entries without a candidate can only be created or skipped, so merge,
    /// reuse and replace degrade to `Create` for them.
    pub fn set_all(&mut self, action: CredentialAction) {
        for entry in &mut self.entries {
            entry.action = match entry.primary() {
                Some(primary) => derived_action(&action, primary),
                None => match action {
                    CredentialAction::Skip => CredentialAction::Skip,
                    _ => CredentialAction::Create,
                },
            };
        }
    }
}

fn derived_action(
    template: &CredentialAction,
    candidate: &CredentialCandidate,
) -> CredentialAction {
    let existing = candidate.existing.clone();
    match template {
        CredentialAction::Create | CredentialAction::Skip => CredentialAction::Skip,
        CredentialAction::Reuse(_) => CredentialAction::Reuse(existing),
        CredentialAction::Merge(_) => CredentialAction::Merge(existing),
        CredentialAction::Replace(_) => CredentialAction::Replace(existing),
    }
}

/// True when a credential carries exactly the login of `account`.
///
/// Linking a credential to an account is an authorization to use that account's
/// secret, not a convenience: the wizard and the store share this rule so a
/// credential only rides along with an account when its own username and
/// password match that account's character for character. Everything else -
/// including a credential that has no login of its own and merely points at an
/// account - is written standalone with the account's login filled in.
pub fn credential_login_matches_account(
    credential: &crate::SavedCredential,
    account: &SavedPassword,
) -> bool {
    let username = credential.username.trim();
    if username.is_empty() {
        return false;
    }
    let Some(credential_password) = credential
        .password
        .as_ref()
        .map(SecretString::expose_secret)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    let Some(account_password) = account.password.as_ref().map(SecretString::expose_secret) else {
        return false;
    };
    username == account.username.trim() && credential_password == account_password
}

pub fn plan_credentials(
    prepared: &PreparedSessionImport,
    catalog: &ImportCatalog,
) -> CredentialPlan {
    let mut accounts_by_key: HashMap<(String, String), usize> = HashMap::new();
    let mut accounts_by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (position, password) in catalog.passwords.iter().enumerate() {
        match credential_key(&password.name, &password.username) {
            Some(key) => {
                accounts_by_key.entry(key).or_insert(position);
            }
            None => continue,
        }
        accounts_by_name
            .entry(fold(&password.name))
            .or_default()
            .push(position);
    }
    let mut keys_by_name: HashMap<String, usize> = HashMap::new();
    for (position, key) in catalog.ssh_keys.iter().enumerate() {
        let name = fold(&key.name);
        if !name.is_empty() {
            keys_by_name.entry(name).or_insert(position);
        }
    }

    let mut entries = Vec::new();
    for (index, password) in prepared.passwords.iter().enumerate() {
        let identity = CredentialIdentity {
            kind: CredentialKind::Account,
            name: password.name.clone(),
            discriminator: fold(&password.username),
        };
        let mut candidates = Vec::new();
        if let Some(position) = credential_key(&password.name, &password.username)
            .and_then(|key| accounts_by_key.get(&key).copied())
        {
            candidates.push(account_candidate(
                password,
                &catalog.passwords[position],
                CredentialConfidence::Exact,
            ));
        } else {
            for position in accounts_by_name
                .get(&fold(&password.name))
                .into_iter()
                .flatten()
            {
                candidates.push(account_candidate(
                    password,
                    &catalog.passwords[*position],
                    CredentialConfidence::SameNameOnly,
                ));
            }
        }
        entries.push(PlannedCredential {
            kind: CredentialKind::Account,
            index,
            identity,
            action: default_action(candidates.first()),
            candidates,
        });
    }

    for (index, key) in prepared.ssh_keys.iter().enumerate() {
        let identity = CredentialIdentity {
            kind: CredentialKind::SshKey,
            name: key.name.clone(),
            discriminator: fold(&key.name),
        };
        let candidates = keys_by_name
            .get(&fold(&key.name))
            .map(|position| vec![key_candidate(key, &catalog.ssh_keys[*position])])
            .unwrap_or_default();
        entries.push(PlannedCredential {
            kind: CredentialKind::SshKey,
            index,
            identity,
            action: default_action(candidates.first()),
            candidates,
        });
    }

    CredentialPlan {
        entries,
        fingerprint: catalog.fingerprint(),
    }
}

fn default_action(candidate: Option<&CredentialCandidate>) -> CredentialAction {
    match candidate.map(|candidate| candidate.confidence) {
        Some(CredentialConfidence::Exact) => candidate
            .map(|candidate| CredentialAction::Merge(candidate.existing.clone()))
            .unwrap_or(CredentialAction::Create),
        // A same-name-only key may describe a different key; skipping keeps the
        // stored record intact until the user opts into merge or replace.
        Some(CredentialConfidence::SameNameOnly) => CredentialAction::Skip,
        None => CredentialAction::Create,
    }
}

fn account_candidate(
    prepared: &SavedPassword,
    existing: &SavedPassword,
    confidence: CredentialConfidence,
) -> CredentialCandidate {
    let mut differing_fields = Vec::new();
    if prepared.name.trim() != existing.name.trim() {
        differing_fields.push("name");
    }
    if fold(&prepared.username) != fold(&existing.username) {
        differing_fields.push("username");
    }
    if existing.password.is_none() && prepared.password.is_some() {
        differing_fields.push("password");
    }
    CredentialCandidate {
        existing: ExistingCredential {
            id: existing.id.clone(),
            name: existing.name.clone(),
        },
        confidence,
        differing_fields,
    }
}

fn key_candidate(prepared: &SshKey, existing: &SshKey) -> CredentialCandidate {
    let mut differing_fields = Vec::new();
    if prepared.name.trim() != existing.name.trim() {
        differing_fields.push("name");
    }
    if existing.key.is_none() && prepared.key.is_some() {
        differing_fields.push("key");
    }
    if existing.cert.is_none() && prepared.cert.is_some() {
        differing_fields.push("cert");
    }
    if existing.passphrase.is_none() && prepared.passphrase.is_some() {
        differing_fields.push("passphrase");
    }
    CredentialCandidate {
        existing: ExistingCredential {
            id: existing.id.clone(),
            name: existing.name.clone(),
        },
        confidence: CredentialConfidence::SameNameOnly,
        differing_fields,
    }
}

/// Merge an imported account into a stored one, keeping the stored identity and
/// filling only what the stored record lacks.
pub fn merge_password(existing: &SavedPassword, imported: &SavedPassword) -> SavedPassword {
    let mut merged = existing.clone();
    if merged.name.trim().is_empty() {
        merged.name.clone_from(&imported.name);
    }
    if merged.username.trim().is_empty() {
        merged.username.clone_from(&imported.username);
    }
    if merged.password.is_none() {
        merged.password = imported.password.clone();
    }
    merged
}

pub fn replace_password(existing: &SavedPassword, imported: &SavedPassword) -> SavedPassword {
    SavedPassword {
        id: existing.id.clone(),
        sort_order: existing.sort_order,
        name: imported.name.clone(),
        username: imported.username.clone(),
        password: imported.password.clone(),
        has_password: imported.has_password,
    }
}

pub fn merge_ssh_key(existing: &SshKey, imported: &SshKey) -> SshKey {
    let mut merged = existing.clone();
    if merged.name.trim().is_empty() {
        merged.name.clone_from(&imported.name);
    }
    if merged.key.is_none() {
        merged.key = imported.key.clone();
    }
    if merged.cert.is_none() {
        merged.cert = imported.cert.clone();
    }
    if merged.passphrase.is_none() {
        merged.passphrase = imported.passphrase.clone();
    }
    merged
}

pub fn replace_ssh_key(existing: &SshKey, imported: &SshKey) -> SshKey {
    let mut replaced = imported.clone();
    replaced.id.clone_from(&existing.id);
    replaced.sort_order = existing.sort_order;
    replaced
}

/// True when the record carries any secret the store has to encrypt.
pub fn password_has_secret(password: &SavedPassword) -> bool {
    password
        .password
        .as_ref()
        .map(SecretString::expose_secret)
        .is_some_and(|value| !value.is_empty())
}

pub fn ssh_key_has_secret(key: &SshKey) -> bool {
    [&key.key, &key.cert, &key.passphrase]
        .into_iter()
        .any(|value| {
            value
                .as_ref()
                .map(SecretString::expose_secret)
                .is_some_and(|value| !value.trim().is_empty())
        })
}

fn fold(value: &str) -> String {
    value.trim().to_lowercase()
}

fn credential_key(name: &str, username: &str) -> Option<(String, String)> {
    let name = fold(name);
    (!name.is_empty()).then(|| (name, fold(username)))
}

#[cfg(test)]
mod tests {
    use super::{
        CredentialAction, CredentialConfidence, CredentialKind, ExistingCredential, SecretString,
        merge_password, plan_credentials, replace_password,
    };
    use crate::ImportCatalog;
    use crate::models::{SavedPassword, SshKey};
    use crate::session_import::PreparedSessionImport;

    fn account(id: &str, name: &str, username: &str, password: Option<&str>) -> SavedPassword {
        SavedPassword {
            id: id.to_string(),
            sort_order: 0,
            name: name.to_string(),
            username: username.to_string(),
            password: password.map(|value| value.to_string().into()),
            has_password: false,
        }
    }

    fn key(id: &str, name: &str, secret: Option<&str>) -> SshKey {
        SshKey {
            id: id.to_string(),
            sort_order: 0,
            name: name.to_string(),
            key: secret.map(|value| value.to_string().into()),
            cert: None,
            passphrase: None,
            key_file_path: None,
            cert_file_path: None,
            has_key_data: secret.is_some(),
            has_cert_data: false,
        }
    }

    fn catalog(passwords: Vec<SavedPassword>, ssh_keys: Vec<SshKey>) -> ImportCatalog {
        ImportCatalog {
            connections: Vec::new(),
            groups: Vec::new(),
            passwords,
            ssh_keys,
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
            credential_fingerprint: 0,
        }
    }

    fn prepared(passwords: Vec<SavedPassword>, ssh_keys: Vec<SshKey>) -> PreparedSessionImport {
        PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords,
            ssh_keys,
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
            connections: Vec::new(),
            notices: Vec::new(),
        }
    }

    #[test]
    fn same_name_and_username_defaults_to_merge() {
        let stored = catalog(
            vec![account("stored-1", "prod", "root", Some("old"))],
            Vec::new(),
        );
        let plan = plan_credentials(
            &prepared(
                vec![account("new-1", "Prod", "ROOT", Some("new"))],
                Vec::new(),
            ),
            &stored,
        );
        assert!(plan.has_duplicates());
        let entry = plan.entry(CredentialKind::Account, 0).expect("entry");
        assert_eq!(entry.confidence(), Some(CredentialConfidence::Exact));
        assert_eq!(
            entry.action.existing().map(|existing| existing.id.as_str()),
            Some("stored-1")
        );
    }

    #[test]
    fn same_name_with_another_user_defaults_to_skip() {
        let stored = catalog(vec![account("stored-1", "prod", "root", None)], Vec::new());
        let plan = plan_credentials(
            &prepared(vec![account("new-1", "prod", "deploy", None)], Vec::new()),
            &stored,
        );
        let entry = plan.entry(CredentialKind::Account, 0).expect("entry");
        assert_eq!(entry.confidence(), Some(CredentialConfidence::SameNameOnly));
        assert_eq!(entry.action, CredentialAction::Skip);
        assert_eq!(
            entry
                .primary()
                .map(|candidate| candidate.differing_fields.clone()),
            Some(vec!["username"])
        );
    }

    #[test]
    fn unmatched_and_ssh_keys_resolve_to_create_or_skip() {
        let stored = catalog(
            vec![account("stored-1", "prod", "root", None)],
            vec![key("stored-key", "deploy", None)],
        );
        let plan = plan_credentials(
            &prepared(
                vec![account("new-1", "other", "root", None)],
                vec![key("new-key", "Deploy", Some("secret"))],
            ),
            &stored,
        );
        assert_eq!(
            plan.entry(CredentialKind::Account, 0)
                .expect("account")
                .action,
            CredentialAction::Create
        );
        let ssh = plan.entry(CredentialKind::SshKey, 0).expect("key");
        assert_eq!(ssh.confidence(), Some(CredentialConfidence::SameNameOnly));
        assert_eq!(ssh.action, CredentialAction::Skip);
    }

    #[test]
    fn set_all_rebinds_candidates_and_keeps_creates_without_candidates() {
        let stored = catalog(
            vec![
                account("stored-1", "a", "root", None),
                account("stored-2", "b", "root", None),
            ],
            Vec::new(),
        );
        let mut plan = plan_credentials(
            &prepared(
                vec![
                    account("new-1", "a", "root", None),
                    account("new-2", "b", "other", None),
                    account("new-3", "c", "root", None),
                ],
                Vec::new(),
            ),
            &stored,
        );
        plan.set_all(CredentialAction::Replace(ExistingCredential {
            id: "ignored".to_string(),
            name: String::new(),
        }));
        assert_eq!(
            plan.entry(CredentialKind::Account, 0).expect("a").action,
            CredentialAction::Replace(ExistingCredential {
                id: "stored-1".to_string(),
                name: "a".to_string(),
            })
        );
        assert_eq!(
            plan.entry(CredentialKind::Account, 1).expect("b").action,
            CredentialAction::Replace(ExistingCredential {
                id: "stored-2".to_string(),
                name: "b".to_string(),
            })
        );
        // No candidate: replace degrades to create, skip stays skip.
        assert_eq!(
            plan.entry(CredentialKind::Account, 2).expect("c").action,
            CredentialAction::Create
        );
        plan.set_all(CredentialAction::Skip);
        assert_eq!(
            plan.entry(CredentialKind::Account, 2).expect("c").action,
            CredentialAction::Skip
        );
    }

    #[test]
    fn merge_fills_only_missing_fields() {
        let existing = account("stored-1", "prod", "root", Some("old"));
        let merged = merge_password(&existing, &account("new-1", "prod", "", Some("new")));
        assert_eq!(merged.id, "stored-1");
        assert_eq!(merged.username, "root");
        assert_eq!(
            merged.password.as_ref().map(SecretString::expose_secret),
            Some("old")
        );

        let replaced = replace_password(&existing, &account("new-1", "prod", "", Some("new")));
        assert_eq!(replaced.id, "stored-1");
        assert_eq!(replaced.username, "");
    }
}
