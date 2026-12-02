use crate::features::session::session_runtime::start::config::SshSessionConfigBuildContext;
use nyaterm_core::{ConnectionAuth, ConnectionType, SavedConnection};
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
    rust_i18n::t!(key).to_string()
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
    if auth.mode == "none" {
        return None;
    }
    if let Some(password) = auth
        .password
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        return (!auth.has_password).then(|| password.to_owned().into());
    }
    None
}
pub(in crate::features::session::session_runtime::start) fn saved_connection_password_id(
    connection: &SavedConnection,
) -> Option<String> {
    if matches!(connection.config, ConnectionType::Telnet { .. }) {
        return connection
            .auth
            .as_ref()?
            .saved_account_id()
            .map(str::to_string);
    }
    if matches!(connection.config, ConnectionType::Ftp { .. }) {
        return stored_connection_password_id(connection.auth.as_ref());
    }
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
    stored_connection_password_id(connection.auth.as_ref())
}
pub(in crate::features::session::session_runtime::start) fn stored_connection_password_id(
    auth: Option<&ConnectionAuth>,
) -> Option<String> {
    let auth = auth?;
    if auth.mode == "none"
        || auth
            .password
            .as_deref()
            .is_some_and(|password| !password.trim().is_empty() && !auth.has_password)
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
        passphrase: key.passphrase.filter(|value| !value.trim().is_empty()),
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
                passphrase: decrypted
                    .passphrase
                    .filter(|value| !value.trim().is_empty()),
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
