use crate::features::NyaTermApp;
use crate::features::session::session_runtime::start::config::credentials::{
    account_auth_error_message, inline_connection_password,
};
use crate::models::SessionLaunchConfig;
use crate::models::session::RdpLaunchConfig;
use nyaterm_core::models::credentials::{AccountAuthError, ConnectionPasswordSource};
use nyaterm_core::{ConnectionType, SavedConnection};
use nyaterm_remote_desktop::{
    RdpClipboardConfig, RdpDisplayConfig, RdpReconnectConfig, RdpSessionConfig, VncClipboardConfig,
    VncDisplayConfig, VncReconnectConfig, VncSecurityConfig, VncSessionConfig, parse_rdp_backend,
    parse_rdp_certificate_policy, parse_rdp_clipboard_mode, parse_vnc_scale_mode,
    parse_vnc_security_mode,
};

impl NyaTermApp {
    pub(in crate::features) fn saved_remote_desktop_launch_config(
        &self,
        connection: &SavedConnection,
        relay: Option<nyaterm_core::connection_route::RelayEndpoint>,
    ) -> Result<SessionLaunchConfig, String> {
        let auth = connection.auth.as_ref();
        // SPICE has no interactive password prompt, and RDP/VNC restore/retry
        // paths reach this builder without the new-start preflight check.
        if auth.is_some_and(|auth| {
            auth.mode == "password"
                && auth.password_source == Some(ConnectionPasswordSource::Account)
                && auth.saved_account_id().is_none()
        }) {
            return Err(account_auth_error_message(AccountAuthError::MissingAccount));
        }
        if matches!(connection.config, ConnectionType::Spice { .. })
            && auth.is_some_and(|auth| {
                auth.mode == "password" && auth.has_password && auth.saved_account_id().is_none()
            })
        {
            return Err(account_auth_error_message(
                AccountAuthError::LockedConnectionPassword,
            ));
        }
        match connection.config.clone() {
            ConnectionType::Spice {
                endpoint,
                username,
                settings,
            } => {
                if relay.is_some() {
                    return Err("SPICE requires separate routes for TCP and TLS".into());
                }
                let session = nyaterm_remote_desktop::spice::protocol::SpiceSessionConfig {
                    session_id: nyaterm_core::uuid(),
                    endpoint: endpoint.into(),
                    username: username.into(),
                    password: inline_connection_password(connection.auth.as_ref())
                        .unwrap_or_default()
                        .into(),
                    settings: settings.into(),
                    credential_lifetime:
                        nyaterm_remote_desktop::spice::protocol::SpiceCredentialLifetime::Saved,
                    tcp_relay: None,
                    tls_relay: None,
                };
                session.validate().map_err(str::to_owned)?;
                Ok(SessionLaunchConfig::Spice(
                    crate::models::session::SpiceLaunchConfig {
                        name: connection.name.clone(),
                        session,
                    },
                ))
            }
            ConnectionType::Rdp {
                host,
                port,
                username,
                domain,
                backend,
                security,
                display,
                clipboard,
                redirection,
                reconnect,
                swap_control_command,
            } => {
                let backend = parse_rdp_backend(&backend).map_err(|error| error.to_string())?;
                let mut config = RdpSessionConfig {
                    relay: relay.map(Into::into),
                    backend,
                    windows_authentication: security.windows_authentication.clone(),
                    name: connection.name.clone(),
                    host,
                    port,
                    username,
                    domain,
                    password: inline_connection_password(connection.auth.as_ref()).map(Into::into),
                    // "No authentication" explicitly asks for the TLS-only path so
                    // the server can show its own login screen. With the helper's
                    // NLA choice no longer derived from password presence, this
                    // intent has to be sent explicitly.
                    use_nla: security.use_nla
                        && (backend != nyaterm_remote_desktop::RdpBackend::Builtin
                            || !connection
                                .auth
                                .as_ref()
                                .is_some_and(|auth| auth.mode == "none")),
                    certificate_policy: parse_rdp_certificate_policy(&security.certificate_policy),
                    administrative_session: security.administrative_session,
                    display: RdpDisplayConfig::from(&display),
                    clipboard: RdpClipboardConfig {
                        mode: parse_rdp_clipboard_mode(&clipboard.mode),
                    },
                    reconnect: RdpReconnectConfig {
                        enabled: reconnect.enabled,
                        max_attempts: reconnect.max_attempts,
                    },
                    redirection: (&redirection).into(),
                };
                config.normalize_backend_settings();
                Ok(SessionLaunchConfig::Rdp(RdpLaunchConfig::new(
                    config,
                    swap_control_command,
                )))
            }
            ConnectionType::Vnc {
                username,
                host,
                port,
                security,
                display,
                clipboard,
                reconnect,
                shared,
                view_only,
            } => {
                let config = VncSessionConfig {
                    username: username.clone(),
                    relay: relay.map(Into::into),
                    name: connection.name.clone(),
                    host,
                    port,
                    password: inline_connection_password(connection.auth.as_ref()).map(Into::into),
                    security: VncSecurityConfig {
                        mode: parse_vnc_security_mode(&security.mode),
                    },
                    display: VncDisplayConfig {
                        scale_mode: parse_vnc_scale_mode(&display.scale_mode),
                    },
                    clipboard: VncClipboardConfig {
                        enabled: clipboard.enabled,
                    },
                    reconnect: VncReconnectConfig {
                        enabled: reconnect.enabled,
                        max_attempts: reconnect.max_attempts,
                    },
                    shared,
                    view_only,
                };
                Ok(SessionLaunchConfig::Vnc(config))
            }
            _ => Err("connection is not a remote desktop".to_string()),
        }
    }
}
