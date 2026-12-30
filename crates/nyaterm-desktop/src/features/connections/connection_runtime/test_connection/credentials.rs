use crate::features::formatting::parse_telnet_enter_mode;
use crate::features::session::SshSessionConfigBuildContext;
use crate::features::session::telnet_account_reference_id;
use nyaterm_core::models::credentials::{AccountAuthError, ConnectionPasswordSource};
use nyaterm_core::{ConnectionType, SavedConnection, SecretString};
use nyaterm_files::ftp::FtpLogin;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_transport::TelnetSessionConfig;
use nyaterm_transport::network_route::NetworkRoute;
use std::sync::Arc;

pub(super) fn telnet_config_from_draft(
    connection: &SavedConnection,
    context: &SshSessionConfigBuildContext,
) -> Result<TelnetSessionConfig, String> {
    let ConnectionType::Telnet {
        host,
        port,
        username,
        backspace_mode,
        raw_tcp_cli,
        enter_mode,
        local_echo,
        local_line_edit,
        force_character_at_a_time,
        send_naws,
        send_sga,
        keep_alive_interval_secs,
        auto_login,
        encoding,
        ..
    } = &connection.config
    else {
        return Err("connection is not Telnet".to_string());
    };
    let (username, password) = connection_credentials_from_draft(connection, username, context)?;
    let encoding = if encoding.trim().is_empty() || encoding.trim().eq_ignore_ascii_case("global") {
        context.default_encoding.clone()
    } else {
        encoding.trim().to_string()
    };
    let mut config = TelnetSessionConfig {
        name: connection.name.clone(),
        host: host.clone(),
        port: *port,
        username,
        password,
        proxy: None,
        proxy_jump: None,
        backspace_mode: backspace_mode.clone(),
        raw_tcp: *raw_tcp_cli,
        enter_mode: parse_telnet_enter_mode(enter_mode),
        local_echo: *local_echo,
        local_line_edit: *local_line_edit,
        force_character_at_a_time: *force_character_at_a_time,
        send_naws: *send_naws,
        send_sga: *send_sga,
        keep_alive_interval_secs: *keep_alive_interval_secs,
        auto_login: map_telnet_auto_login_config(auto_login),
        encoding,
        cols: 80,
        rows: 24,
    };
    context.prepare_telnet_network(connection, &mut config)?;
    Ok(config)
}

pub(super) fn connection_credentials_from_draft(
    connection: &SavedConnection,
    connection_username: &str,
    context: &SshSessionConfigBuildContext,
) -> Result<(String, Option<SecretString>), String> {
    let auth = connection.auth.clone().unwrap_or_default();
    let is_telnet = matches!(connection.config, ConnectionType::Telnet { .. });
    let telnet_account_id = is_telnet
        .then(|| telnet_account_reference_id(&auth))
        .flatten();
    if auth.mode == "none" && (!is_telnet || telnet_account_id.is_none()) {
        return Ok((connection_username.to_string(), None));
    }
    if auth.mode != "none"
        && auth.password_source == Some(ConnectionPasswordSource::Account)
        && auth.saved_account_id().is_none()
    {
        return Err(ftp_account_error(AccountAuthError::MissingAccount));
    }
    let load_account = if is_telnet {
        telnet_account_id.is_some()
    } else {
        auth.saved_account_id().is_some() && auth.uses_account_password()
    };
    if load_account {
        let auth_for_store = auth.clone();
        let account = context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_account_for_auth(&auth_for_store)
            })
            .map_err(|error| error.to_string())?;
        let (resolved, password) = auth
            .resolve_account_auth(connection_username, account.as_ref())
            .map_err(ftp_account_error)?;
        // Only protocols whose editor exposes account username following may
        // replace the configured login identity. RDP, VNC and SPICE test with
        // the same username the real session will use.
        let resolved = if matches!(connection.config, ConnectionType::Telnet { .. }) {
            resolved
        } else {
            connection_username.to_string()
        };
        return Ok((resolved, password.filter(|value| !value.is_empty())));
    }
    if !auth.has_password
        && let Some(password) = auth.password.clone().filter(|value| !value.is_empty())
    {
        return Ok((connection_username.to_string(), Some(password)));
    }
    if let Some(password_id) = auth
        .password_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    {
        let entry = context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_decrypted_password_by_id(&password_id)
            })
            .map_err(|error| error.to_string())?;
        let password = entry
            .and_then(|entry| entry.password)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| t!("passwordManager.lockedConnectionPassword").to_string())?;
        return Ok((connection_username.to_string(), Some(password)));
    }
    if auth.has_password {
        return Err(t!("passwordManager.lockedConnectionPassword").to_string());
    }
    Ok((connection_username.to_string(), None))
}

fn map_telnet_auto_login_config(
    config: &nyaterm_core::TelnetAutoLoginConfig,
) -> nyaterm_transport::TelnetAutoLoginConfig {
    nyaterm_transport::TelnetAutoLoginConfig {
        enabled: config.enabled,
        send_wake_enter: config.send_wake_enter,
        timeout_ms: config.timeout_ms,
        username_prompt_regex: config.username_prompt_regex.clone(),
        password_prompt_regex: config.password_prompt_regex.clone(),
        success_prompt_regex: config.success_prompt_regex.clone(),
        failure_prompt_regex: config.failure_prompt_regex.clone(),
        max_retries: config.max_retries,
    }
}

pub(super) fn ftp_login_from_draft(
    connection: &SavedConnection,
    username: &str,
    context: &SshSessionConfigBuildContext,
) -> Result<FtpLogin, String> {
    let auth = connection.auth.clone().unwrap_or_default();
    if auth.mode == "none" {
        return Ok(FtpLogin::anonymous(username.to_string()));
    }
    if auth.password_source == Some(ConnectionPasswordSource::Account)
        && auth.saved_account_id().is_none()
    {
        return Err(ftp_account_error(AccountAuthError::MissingAccount));
    }
    if auth.uses_account_password() && auth.saved_account_id().is_some() {
        let auth_for_store = auth.clone();
        let account = context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_account_for_auth(&auth_for_store)
            })
            .map_err(|error| error.to_string())?;
        let (resolved_username, password) = auth
            .resolve_account_auth(username, account.as_ref())
            .map_err(ftp_account_error)?;
        let password = password
            .filter(|value| !value.is_empty())
            .ok_or_else(|| t!("dialog.ftpPasswordRequired").to_string())?;
        return Ok(FtpLogin::password(resolved_username, password));
    }
    if let Some(password) = auth.password.clone().filter(|value| !value.is_empty()) {
        if auth.has_password {
            return Err(t!("passwordManager.lockedConnectionPassword").to_string());
        }
        return Ok(FtpLogin::password(username.to_string(), password));
    }
    if let Some(password_id) = auth
        .password_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    {
        let entry = context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_decrypted_password_by_id(&password_id)
            })
            .map_err(|error| error.to_string())?;
        let password = entry
            .and_then(|entry| entry.password)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| t!("passwordManager.lockedConnectionPassword").to_string())?;
        return Ok(FtpLogin::password(username.to_string(), password));
    }
    if auth.has_password {
        return Err(t!("passwordManager.lockedConnectionPassword").to_string());
    }
    // FTP permits an empty password; whether it is accepted is the server's
    // decision. The editor labels the field as optional, so do not turn an
    // empty draft into a local validation failure.
    Ok(FtpLogin::password(username.to_string(), ""))
}

fn ftp_account_error(error: AccountAuthError) -> String {
    let key = match error {
        AccountAuthError::MissingAccount => "passwordManager.missingAccount",
        AccountAuthError::EmptyOrLockedAccountPassword => "passwordManager.emptyOrLockedPassword",
        AccountAuthError::LockedConnectionPassword => "passwordManager.lockedConnectionPassword",
    };
    t!(key).to_string()
}

#[cfg(test)]
pub(super) fn vnc_password_from_draft(
    connection: &SavedConnection,
    context: &SshSessionConfigBuildContext,
) -> Result<Option<SecretString>, String> {
    let ConnectionType::Vnc { username, .. } = &connection.config else {
        return Ok(None);
    };
    let (_, password) = connection_credentials_from_draft(connection, username, context)?;
    Ok(password)
}

pub(super) fn vnc_session_config_from_draft(
    connection: &SavedConnection,
    relay: Option<nyaterm_core::connection_route::RelayEndpoint>,
    context: &SshSessionConfigBuildContext,
) -> Result<nyaterm_remote_desktop::VncSessionConfig, String> {
    let ConnectionType::Vnc {
        username,
        host,
        port,
        security,
        display,
        clipboard,
        shared,
        view_only,
        ..
    } = &connection.config
    else {
        return Err("connection is not VNC".to_string());
    };
    let (username, password) = connection_credentials_from_draft(connection, username, context)?;
    Ok(nyaterm_remote_desktop::VncSessionConfig {
        username,
        relay: relay.map(Into::into),
        name: connection.name.clone(),
        host: host.clone(),
        port: *port,
        password: password.map(Into::into),
        security: nyaterm_remote_desktop::VncSecurityConfig {
            mode: nyaterm_remote_desktop::parse_vnc_security_mode(&security.mode),
        },
        display: nyaterm_remote_desktop::VncDisplayConfig {
            scale_mode: nyaterm_remote_desktop::parse_vnc_scale_mode(&display.scale_mode),
        },
        clipboard: nyaterm_remote_desktop::VncClipboardConfig {
            enabled: clipboard.enabled,
        },
        reconnect: nyaterm_remote_desktop::VncReconnectConfig {
            enabled: false,
            max_attempts: 0,
        },
        shared: *shared,
        view_only: *view_only,
    })
}

pub(super) fn start_test_route(
    connection: &SavedConnection,
    host: &str,
    port: u16,
    context: &SshSessionConfigBuildContext,
) -> Result<Option<Arc<NetworkRoute>>, String> {
    if !has_network_route(connection) {
        return Ok(None);
    }
    let config = context.network_route_config(connection, host.to_string(), port)?;
    NetworkRoute::start_with_attempt(config, context.attempt.clone())
        .map(Some)
        .map_err(|error| error.to_string())
}

fn has_network_route(connection: &SavedConnection) -> bool {
    connection.network.as_ref().is_some_and(|network| {
        network
            .proxy_id
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            || network
                .proxy_jump_id
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
    })
}
