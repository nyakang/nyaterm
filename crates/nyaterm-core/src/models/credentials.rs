use serde::{Deserialize, Serialize};

use crate::SecretString;

use super::{
    default_auth_mode, default_otp_algorithm, default_otp_digits, default_otp_period,
    default_otp_type, default_true, uuid_v4,
};

/// An explicit edit operation, never part of the persisted account format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordUpdate {
    Keep,
    Replace(SecretString),
    Remove,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionPasswordSource {
    Account,
    Connection,
}

/// Whether an SSH or Telnet connection takes its username from the linked account.
///
/// Absent on older records, which keep the account username when it is non-empty.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionUsernameSource {
    Account,
    Connection,
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum AccountAuthError {
    #[error("saved account was not found")]
    MissingAccount,
    #[error("saved account password is empty or locked")]
    EmptyOrLockedAccountPassword,
    #[error("saved connection password is locked or could not be decrypted")]
    LockedConnectionPassword,
}

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ConnectionAuth {
    #[serde(default = "default_auth_mode")]
    pub mode: String,
    #[serde(default)]
    pub password_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_source: Option<ConnectionPasswordSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username_source: Option<ConnectionUsernameSource>,
    #[serde(default)]
    pub password: Option<SecretString>,
    #[serde(default)]
    pub key_id: Option<String>,
    #[serde(default)]
    pub otp_id: Option<String>,
    #[serde(default)]
    pub auto_fill_otp: bool,
    #[serde(default)]
    pub has_password: bool,
}

impl ConnectionAuth {
    /// New account references take precedence over legacy password-only references.
    pub fn saved_account_id(&self) -> Option<&str> {
        self.account_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .or_else(|| {
                self.password_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
            })
    }

    /// Older records omit the field and still prefer a non-empty account username.
    pub fn follows_account_username(&self) -> bool {
        !matches!(
            self.username_source,
            Some(ConnectionUsernameSource::Connection)
        )
    }

    pub fn uses_account_password(&self) -> bool {
        match self.password_source {
            Some(ConnectionPasswordSource::Account) => true,
            Some(ConnectionPasswordSource::Connection) => false,
            None => self
                .password
                .as_deref()
                .is_none_or(|password| password.is_empty()),
        }
    }

    pub fn resolve_account_auth(
        &self,
        connection_username: &str,
        account: Option<&DecryptedSavedPassword>,
    ) -> Result<(String, Option<SecretString>), AccountAuthError> {
        if let Some(id) = self.saved_account_id()
            && account.is_none_or(|entry| entry.id != id)
        {
            return Err(AccountAuthError::MissingAccount);
        }
        let username = if self.follows_account_username() {
            account
                .map(|entry| entry.username.trim())
                .filter(|username| !username.is_empty())
                .unwrap_or(connection_username)
        } else {
            connection_username
        }
        .to_string();
        // Stored credentials can outlive the selected authentication method.
        // Resolve the identity above, but expose a login password only when selected.
        if self.mode != "password" {
            return Ok((username, None));
        }
        if self.uses_account_password() {
            if let Some(account) = account {
                let password = account
                    .password
                    .clone()
                    .filter(|value| !value.is_empty())
                    .ok_or(AccountAuthError::EmptyOrLockedAccountPassword)?;
                return Ok((username, Some(password)));
            }
            if self.password_source == Some(ConnectionPasswordSource::Account) {
                return Err(AccountAuthError::MissingAccount);
            }
        }
        let password = self.password.clone().filter(|value| !value.is_empty());
        if password.is_some() && self.has_password {
            return Err(AccountAuthError::LockedConnectionPassword);
        }
        Ok((username, password))
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshKey {
    #[serde(default = "uuid_v4")]
    pub id: String,
    #[serde(default)]
    pub sort_order: i32,
    pub name: String,
    #[serde(default)]
    pub key: Option<SecretString>,
    #[serde(default)]
    pub cert: Option<SecretString>,
    #[serde(default)]
    pub passphrase: Option<SecretString>,
    #[serde(default, skip_serializing)]
    pub key_file_path: Option<String>,
    #[serde(default, skip_serializing)]
    pub cert_file_path: Option<String>,
    #[serde(default, skip_serializing)]
    pub has_key_data: bool,
    #[serde(default, skip_serializing)]
    pub has_cert_data: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedSshKey {
    pub id: String,
    pub name: String,
    pub key_data: Option<SecretString>,
    pub cert_data: Option<SecretString>,
    pub passphrase: Option<SecretString>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedPassword {
    #[serde(default = "uuid_v4")]
    pub id: String,
    #[serde(default)]
    pub sort_order: i32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default)]
    pub password: Option<SecretString>,
    #[serde(default, skip_serializing)]
    pub has_password: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedSavedPassword {
    pub id: String,
    pub name: String,
    pub username: String,
    pub password: Option<SecretString>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedCredential {
    #[serde(default = "uuid_v4")]
    pub id: String,
    #[serde(default)]
    pub sort_order: i32,
    pub name: String,
    pub username: String,
    #[serde(default, skip_serializing_if = "CredentialAuthSource::is_direct")]
    pub auth_source: CredentialAuthSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub password: Option<SecretString>,
    #[serde(default)]
    pub username_prompt_regex: Option<String>,
    #[serde(default)]
    pub password_prompt_regex: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing)]
    pub has_password: bool,
}

/// Unknown sources round-trip without becoming an authorization to use a secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum CredentialAuthSource {
    #[default]
    Direct,
    Account,
    AccountGroup,
    Unsupported(String),
}

impl CredentialAuthSource {
    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct)
    }
}

impl std::fmt::Debug for CredentialAuthSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Direct => "Direct",
            Self::Account => "Account",
            Self::AccountGroup => "AccountGroup",
            Self::Unsupported(_) => "Unsupported([REDACTED])",
        })
    }
}

impl Serialize for CredentialAuthSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Direct => "direct",
            Self::Account => "account",
            Self::AccountGroup => "account_group",
            Self::Unsupported(value) => value,
        })
    }
}

impl<'de> Deserialize<'de> for CredentialAuthSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(
            match Option::<String>::deserialize(deserializer)?
                .as_deref()
                .unwrap_or("direct")
            {
                "direct" => Self::Direct,
                "account" => Self::Account,
                "account_group" => Self::AccountGroup,
                value => Self::Unsupported(value.to_owned()),
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialAccountStatus {
    Direct,
    Available,
    Missing,
    Unsupported,
}

/// Identifies one identity within a credential; never a secret or a persistence key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct CredentialCandidateKey {
    pub credential_id: String,
    pub account_id: Option<String>,
}

impl CredentialCandidateKey {
    pub fn direct(id: impl Into<String>) -> Self {
        Self {
            credential_id: id.into(),
            account_id: None,
        }
    }

    /// A collision-free identity for generic UI request/element registries.
    pub fn ui_key(&self) -> String {
        serde_json::to_string(&(&self.credential_id, &self.account_id)).expect("string tuple")
    }
}

impl std::fmt::Debug for CredentialCandidateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CredentialCandidateKey([REDACTED])")
    }
}

impl From<String> for CredentialCandidateKey {
    fn from(id: String) -> Self {
        Self::direct(id)
    }
}

impl From<&str> for CredentialCandidateKey {
    fn from(id: &str) -> Self {
        Self::direct(id)
    }
}

/// A disposable presentation/matching projection, never a persistence record.
#[derive(Clone, PartialEq, Eq)]
pub struct CredentialPromptMetadata {
    pub auth_source: CredentialAuthSource,
    pub account_id: Option<String>,
    pub id: String,
    pub name: String,
    pub username: String,
    pub username_prompt_regex: Option<String>,
    pub password_prompt_regex: Option<String>,
    pub enabled: bool,
    pub has_password: bool,
    pub account_status: CredentialAccountStatus,
    pub account_name: Option<String>,
}

impl CredentialPromptMetadata {
    pub fn candidate_key(&self) -> CredentialCandidateKey {
        CredentialCandidateKey {
            credential_id: self.id.clone(),
            account_id: self.account_id.clone(),
        }
    }
}

impl SavedCredential {
    pub fn referenced_account_ids(&self) -> Vec<&str> {
        let ids: Vec<&str> = match self.auth_source {
            CredentialAuthSource::Account => self.account_id.as_deref().into_iter().collect(),
            CredentialAuthSource::AccountGroup => {
                self.account_ids.iter().map(String::as_str).collect()
            }
            _ => Vec::new(),
        };
        let mut seen = std::collections::HashSet::new();
        ids.into_iter()
            .filter(|id| !id.is_empty() && seen.insert(*id))
            .collect()
    }

    pub fn references_account(&self, id: &str) -> bool {
        self.referenced_account_ids().contains(&id)
    }

    /// Resolve only non-secret metadata. Each member remains a separate choice.
    pub fn prompt_candidates(&self, accounts: &[SavedPassword]) -> Vec<CredentialPromptMetadata> {
        if self.auth_source == CredentialAuthSource::AccountGroup {
            self.referenced_account_ids()
                .into_iter()
                .map(|id| self.metadata_for_account(Some(id), accounts))
                .collect()
        } else {
            vec![self.prompt_metadata(accounts)]
        }
    }

    /// Legacy single-identity projection. Groups deliberately have no default member.
    pub fn prompt_metadata(&self, accounts: &[SavedPassword]) -> CredentialPromptMetadata {
        self.metadata_for_account(
            (self.auth_source == CredentialAuthSource::Account)
                .then_some(self.account_id.as_deref())
                .flatten(),
            accounts,
        )
    }

    fn metadata_for_account(
        &self,
        account_id: Option<&str>,
        accounts: &[SavedPassword],
    ) -> CredentialPromptMetadata {
        let account = account_id.and_then(|id| accounts.iter().find(|account| account.id == id));
        let (username, has_password, account_status) = match &self.auth_source {
            CredentialAuthSource::Direct => (
                self.username.clone(),
                self.has_password,
                CredentialAccountStatus::Direct,
            ),
            CredentialAuthSource::Account | CredentialAuthSource::AccountGroup => match account {
                Some(account) => (
                    account.username.clone(),
                    account.has_password,
                    CredentialAccountStatus::Available,
                ),
                None => (String::new(), false, CredentialAccountStatus::Missing),
            },
            CredentialAuthSource::Unsupported(_) => {
                (String::new(), false, CredentialAccountStatus::Unsupported)
            }
        };
        CredentialPromptMetadata {
            auth_source: self.auth_source.clone(),
            account_id: account_id.map(str::to_owned),
            account_name: account.map(|account| account.name.clone()),
            id: self.id.clone(),
            name: self.name.clone(),
            username,
            username_prompt_regex: self.username_prompt_regex.clone(),
            password_prompt_regex: self.password_prompt_regex.clone(),
            enabled: self.enabled && account_status != CredentialAccountStatus::Unsupported,
            has_password,
            account_status,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CredentialResolveError {
    #[error("credential changed after it was selected")]
    Changed,
    #[error("referenced account is missing")]
    MissingAccount,
    #[error("credential password is unavailable")]
    MissingPassword,
    #[error("an account must be selected for this credential group")]
    AccountSelectionRequired,
    #[error("credential authentication source is unsupported")]
    UnsupportedSource,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedSavedCredential {
    pub id: String,
    pub sort_order: i32,
    pub name: String,
    pub username: String,
    pub password: Option<SecretString>,
    pub username_prompt_regex: Option<String>,
    pub password_prompt_regex: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OtpEntry {
    #[serde(default = "uuid_v4")]
    pub id: String,
    #[serde(default = "default_otp_type")]
    pub otp_type: String,
    #[serde(default)]
    pub issuer: String,
    #[serde(default)]
    pub username: String,
    /// Prompt pattern that offers this entry in the terminal, the same way a
    /// saved credential's password pattern does. Empty means the entry is only
    /// available through an explicit bind: a connection's `otp_id` and its
    /// keyboard-interactive prompt.
    #[serde(default)]
    pub prompt_regex: Option<String>,
    #[serde(default)]
    pub secret: Option<SecretString>,
    #[serde(default = "default_otp_algorithm")]
    pub algorithm: String,
    #[serde(default = "default_otp_digits")]
    pub digits: u8,
    #[serde(default = "default_otp_period")]
    pub period: u64,
    #[serde(default)]
    pub counter: u64,
    #[serde(default, skip_serializing)]
    pub has_secret: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedOtpEntry {
    pub id: String,
    pub otp_type: String,
    pub issuer: String,
    pub username: String,
    pub prompt_regex: Option<String>,
    pub secret: Option<SecretString>,
    pub algorithm: String,
    pub digits: u8,
    pub period: u64,
    pub counter: u64,
}

macro_rules! impl_redacted_debug {
    ($type:ident, safe { $($safe:ident),* $(,)? }, secret { $($secret:ident),* $(,)? }) => {
        impl std::fmt::Debug for $type {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let mut debug = formatter.debug_struct(stringify!($type));
                $(debug.field(stringify!($safe), &self.$safe);)*
                $(debug.field(
                    stringify!($secret),
                    &self.$secret.as_ref().map(|_| "<redacted>"),
                );)*
                debug.finish()
            }
        }
    };
}

impl_redacted_debug!(
    ConnectionAuth,
    safe {
        mode,
        password_id,
        account_id,
        password_source,
        username_source,
        key_id,
        otp_id,
        auto_fill_otp,
        has_password
    },
    secret { password }
);
impl_redacted_debug!(
    SshKey,
    safe {
        id,
        name,
        key_file_path,
        cert_file_path,
        has_key_data,
        has_cert_data
    },
    secret {
        key,
        cert,
        passphrase
    }
);
impl_redacted_debug!(
    DecryptedSshKey,
    safe { id, name },
    secret {
        key_data,
        cert_data,
        passphrase
    }
);
impl_redacted_debug!(
    SavedPassword,
    safe {
        id,
        name,
        username,
        has_password
    },
    secret { password }
);
impl_redacted_debug!(
    DecryptedSavedPassword,
    safe { id, name, username },
    secret { password }
);
impl_redacted_debug!(
    SavedCredential,
    safe {
        id,
        sort_order,
        name,
        username,
        username_prompt_regex,
        password_prompt_regex,
        enabled,
        has_password
    },
    secret { password }
);
impl_redacted_debug!(
    DecryptedSavedCredential,
    safe {
        id,
        sort_order,
        name,
        username,
        username_prompt_regex,
        password_prompt_regex,
        enabled
    },
    secret { password }
);
impl_redacted_debug!(
    OtpEntry,
    safe {
        id,
        otp_type,
        issuer,
        username,
        prompt_regex,
        algorithm,
        digits,
        period,
        counter,
        has_secret
    },
    secret { secret }
);
impl_redacted_debug!(
    DecryptedOtpEntry,
    safe {
        id,
        otp_type,
        issuer,
        username,
        prompt_regex,
        algorithm,
        digits,
        period,
        counter
    },
    secret { secret }
);

#[cfg(test)]
mod connection_password_tests {
    use super::{ConnectionAuth, ConnectionPasswordSource, DecryptedSavedPassword};

    #[test]
    fn account_password_resolution_preserves_spaces() {
        let account = DecryptedSavedPassword {
            id: "account".into(),
            name: "Fixture account".into(),
            username: "account-user".into(),
            password: Some("   ".into()),
        };
        let auth = ConnectionAuth {
            mode: "password".into(),
            account_id: Some("account".into()),
            password_source: Some(ConnectionPasswordSource::Account),
            ..ConnectionAuth::default()
        };
        let (username, resolved) = auth.resolve_account_auth("user", Some(&account)).unwrap();
        assert_eq!(username, "account-user");
        assert_eq!(resolved.as_deref(), Some("   "));
    }

    #[test]
    fn independent_password_resolution_preserves_spaces() {
        for password in [" secret ", "   "] {
            let auth = ConnectionAuth {
                mode: "password".into(),
                password_source: Some(ConnectionPasswordSource::Connection),
                password: Some(password.into()),
                ..ConnectionAuth::default()
            };
            let (_, resolved) = auth.resolve_account_auth("user", None).unwrap();
            assert_eq!(resolved.as_deref(), Some(password));
        }
    }

    #[test]
    fn whitespace_inline_password_is_an_independent_secret_when_source_is_unset() {
        for password in [" secret ", "   "] {
            let auth = ConnectionAuth {
                mode: "password".into(),
                password: Some(password.into()),
                password_id: Some("account".into()),
                ..ConnectionAuth::default()
            };
            assert!(
                !auth.uses_account_password(),
                "{password:?} must win over an inferred account password"
            );
        }
    }

    #[test]
    fn saved_account_id_trims_and_falls_back_to_password_id() {
        let auth = ConnectionAuth {
            account_id: Some("   ".into()),
            password_id: Some(" direct ".into()),
            ..ConnectionAuth::default()
        };
        assert_eq!(auth.saved_account_id(), Some("direct"));
    }

    #[test]
    fn inactive_passwords_do_not_enter_authentication_or_block_identity_resolution() {
        let account = DecryptedSavedPassword {
            id: "account".into(),
            name: "Fixture account".into(),
            username: "account-user".into(),
            password: None,
        };
        for mode in ["key", "agent", "none"] {
            for source in [
                ConnectionPasswordSource::Connection,
                ConnectionPasswordSource::Account,
            ] {
                for locked in [false, true] {
                    let auth = ConnectionAuth {
                        mode: mode.into(),
                        account_id: Some(account.id.clone()),
                        password_source: Some(source),
                        password: Some("fixture-inactive-secret".into()),
                        has_password: locked,
                        ..ConnectionAuth::default()
                    };
                    let (username, password) =
                        auth.resolve_account_auth("user", Some(&account)).unwrap();
                    assert_eq!(username, "account-user");
                    assert!(password.is_none());
                    assert!(auth.password.is_some());
                }
            }
        }
    }
}

#[cfg(test)]
mod reference_tests;

#[cfg(test)]
mod group_tests;
