use crate::features::session::session_runtime::start::config::SshSessionConfigBuildContext;
use nyaterm_core::models::credentials::ConnectionPasswordSource;
use nyaterm_core::{ConnectionAuth, ConnectionType, SavedConnection, SecretString};
use nyaterm_files::ftp::FtpLogin;
use nyaterm_store::{StoreBlockingClient, StoreDomain};
use nyaterm_transport::{
    SshAgentStoredKey, SshAgentStoredKeyProvider, SshAgentStoredKeySnapshot, SshKeyAuthConfig,
};

pub(in crate::features::session::session_runtime::start) fn load_ssh_account_auth_with_context(
    context: &SshSessionConfigBuildContext,
    auth: &ConnectionAuth,
    username: &str,
) -> Result<(String, Option<nyaterm_core::SecretString>), String> {
    let account = if auth.saved_account_id().is_some() {
        let auth = auth.clone();
        context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_account_for_auth(&auth)
            })
            .map_err(|error| error.to_string())?
    } else {
        None
    };
    auth.resolve_account_auth(username, account.as_ref())
        .map_err(account_auth_error_message)
}
pub(in crate::features::session::session_runtime::start) fn account_auth_error_message(
    error: nyaterm_core::models::credentials::AccountAuthError,
) -> String {
    use nyaterm_core::models::credentials::AccountAuthError;
    let key = match error {
        AccountAuthError::MissingAccount => "passwordManager.missingAccount",
        AccountAuthError::EmptyOrLockedAccountPassword => "passwordManager.emptyOrLockedPassword",
        AccountAuthError::LockedConnectionPassword => "passwordManager.lockedConnectionPassword",
    };
    nyaterm_i18n::t!(key).to_string()
}
#[cfg(test)]
pub(in crate::features::session::session_runtime::start) fn load_ssh_connection_password_with_context(
    context: &SshSessionConfigBuildContext,
    auth: &ConnectionAuth,
) -> Result<Option<nyaterm_core::SecretString>, String> {
    load_ssh_account_auth_with_context(context, auth, "root").map(|(_, password)| password)
}
pub(in crate::features::session::session_runtime::start) fn inline_connection_password(
    auth: Option<&ConnectionAuth>,
) -> Option<nyaterm_core::SecretString> {
    let auth = auth?;
    if auth.mode == "none" || auth.uses_account_password() {
        return None;
    }
    if let Some(password) = auth.password.as_deref().filter(|value| !value.is_empty()) {
        return (!auth.has_password).then(|| password.to_owned().into());
    }
    None
}

/// Build an FTP login from an already-resolved password.
///
/// FTP permits an empty password; whether the server accepts it is the
/// server's decision. A locked password is still an error, and whitespace is
/// preserved because it can be part of the secret.
pub(in crate::features::session::session_runtime::start) fn ftp_login_from_auth(
    auth: Option<&ConnectionAuth>,
    username: &str,
    password: Option<SecretString>,
) -> Result<FtpLogin, String> {
    let auth = auth.cloned().unwrap_or_default();
    if auth.mode == "none" {
        return Ok(FtpLogin::anonymous(username.to_string()));
    }
    if auth.has_password {
        return Err(nyaterm_i18n::t!("passwordManager.lockedConnectionPassword").to_string());
    }
    Ok(FtpLogin::password(
        username.to_string(),
        password.unwrap_or_default(),
    ))
}
/// The saved account whose username a Telnet session follows.
///
/// A connection-scoped `password_id` with no explicit account is a direct vault
/// password record, not an account identity. An explicit `account_id` still
/// supplies the username while its password remains connection-scoped.
pub(in crate::features) fn telnet_account_reference_id(auth: &ConnectionAuth) -> Option<&str> {
    let has_explicit_account = auth
        .account_id
        .as_deref()
        .map(str::trim)
        .is_some_and(|id| !id.is_empty());
    let uses_account = has_explicit_account
        || auth.password_source != Some(ConnectionPasswordSource::Connection)
        || auth.mode == "none";
    uses_account.then(|| auth.saved_account_id()).flatten()
}

pub(in crate::features::session::session_runtime::start) fn saved_connection_password_id(
    connection: &SavedConnection,
) -> Option<String> {
    if !matches!(
        &connection.config,
        ConnectionType::Telnet { .. }
            | ConnectionType::Rdp { .. }
            | ConnectionType::Vnc { .. }
            | ConnectionType::Spice { .. }
            | ConnectionType::Ftp { .. }
    ) {
        return None;
    }
    let auth = connection.auth.as_ref()?;
    let telnet_account_id = matches!(connection.config, ConnectionType::Telnet { .. })
        .then(|| telnet_account_reference_id(auth))
        .flatten();
    if auth.mode == "none" {
        return telnet_account_id.map(str::to_string);
    }
    // Telnet references accounts through account_id, even when the password
    // source is connection-scoped: the account still supplies the username,
    // while resolve_account_auth decides whether its password is used.
    if let Some(id) = telnet_account_id {
        return Some(id.to_string());
    }
    // Newer account references take precedence over legacy password records,
    // so an account_id-only reference still loads its password.
    if auth.uses_account_password()
        && let Some(id) = auth.saved_account_id()
    {
        return Some(id.to_string());
    }
    // A usable inline password wins over the connection's stored reference.
    // Whitespace can be part of a secret; only an empty input means "unset".
    if auth
        .password
        .as_deref()
        .is_some_and(|password| !password.is_empty() && !auth.has_password)
    {
        return None;
    }
    auth.password_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}
#[cfg(test)]
pub(in crate::features::session::session_runtime::start) fn stored_connection_password_id(
    auth: Option<&ConnectionAuth>,
) -> Option<String> {
    let auth = auth?;
    if auth.mode == "none"
        || auth
            .password
            .as_deref()
            .is_some_and(|password| !password.is_empty() && !auth.has_password)
    {
        return None;
    }
    auth.password_id
        .as_deref()
        .map(str::trim)
        .filter(|password_id| !password_id.is_empty())
        .map(ToString::to_string)
}
pub(in crate::features::session::session_runtime::start) fn load_ssh_key_auth_with_context(
    context: &SshSessionConfigBuildContext,
    key_id: Option<&str>,
    auth_mode: &str,
) -> Result<Option<SshKeyAuthConfig>, String> {
    if auth_mode != "key" {
        return Ok(None);
    }
    let key_id = key_id
        .filter(|key_id| !key_id.trim().is_empty())
        .ok_or_else(|| "connection is set to key auth but has no key_id".to_string())?;
    let key_id = key_id.to_string();
    let key = context
        .store
        .request_fn(StoreDomain::Security, move |store| {
            store.load_decrypted_ssh_key_by_id(&key_id)
        })
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "SSH key was not found".to_string())?;
    let key_data = key
        .key_data
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("SSH key '{}' has no private key data", key.name))?;
    Ok(Some(SshKeyAuthConfig {
        key_data,
        cert_data: key.cert_data.filter(|value| !value.trim().is_empty()),
        passphrase: key.passphrase.filter(|value| !value.is_empty()),
    }))
}
/// Loads stored SSH keys only when the transport broker needs identities.
#[derive(Clone)]
pub(in crate::features::session::session_runtime::start) struct StoreSshAgentKeyProvider {
    pub(in crate::features::session::session_runtime::start) store: StoreBlockingClient,
}

impl SshAgentStoredKeyProvider for StoreSshAgentKeyProvider {
    fn revision(&self) -> Result<u64, String> {
        self.store
            .request_fn(StoreDomain::Security, |store| Ok(store.ssh_key_revision()))
            .map_err(|error| error.to_string())
    }

    fn load_snapshot(&self) -> Result<SshAgentStoredKeySnapshot, String> {
        let revision = self.revision()?;
        let keys = self
            .store
            .request_fn(StoreDomain::Security, |store| store.list_ssh_keys())
            .map_err(|error| error.to_string())?;
        let mut result = Vec::new();
        for key in keys {
            let key_id = key.id.clone();
            let Some(decrypted) = self
                .store
                .request_fn(StoreDomain::Security, move |store| {
                    store.load_decrypted_ssh_key_by_id(&key_id)
                })
                .map_err(|error| error.to_string())?
            else {
                continue;
            };
            let Some(key_data) = decrypted.key_data.filter(|value| !value.trim().is_empty()) else {
                continue;
            };
            result.push(SshAgentStoredKey {
                key_data,
                cert_data: decrypted.cert_data.filter(|value| !value.trim().is_empty()),
                passphrase: decrypted.passphrase.filter(|value| !value.is_empty()),
                comment: decrypted.name,
            });
        }
        if self.revision()? != revision {
            return Err("stored SSH keys changed while loading".to_string());
        }
        Ok(SshAgentStoredKeySnapshot {
            revision,
            keys: result,
        })
    }
}
