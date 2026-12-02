use std::sync::Arc;

use futures::channel::oneshot;
use gpui::{Context, Window};
use nyaterm_core::{
    AiExecutionProfile, ConnectionAuth, ConnectionType, SavedConnection, SftpCwdFollowMode,
    SftpSettings, SshAgentForwardingConfig as CoreSshAgentForwardingConfig, SshAlgorithmMode,
    SshAlgorithmPreferences, SshProfile, normalize_ssh_agent_endpoint, resolve_ssh_terminal_type,
    uuid,
};
use nyaterm_remote_desktop::{
    RdpClipboardConfig, RdpDisplayConfig, RdpReconnectConfig, RdpSessionConfig, VncClipboardConfig,
    VncDisplayConfig, VncReconnectConfig, VncSecurityConfig, VncSessionConfig, parse_rdp_backend,
    parse_rdp_certificate_policy, parse_rdp_clipboard_mode, parse_vnc_scale_mode,
    parse_vnc_security_mode,
};
use nyaterm_store::{StoreBlockingClient, StoreDomain, store_request};
use nyaterm_transport::{
    LocalSessionConfig, SerialSessionConfig, SessionKind, SshAgentStoredKey,
    SshAgentStoredKeyProvider, SshAgentStoredKeySnapshot, SshKeyAuthConfig, SshProxyConfig,
    SshSessionConfig, SshSessionProfile, TelnetAutoLoginConfig, TelnetSessionConfig,
    open_ssh_multiplex_handle,
};
use rust_i18n::t;

use super::super::NativeHostKeyVerifier;
use super::{PendingSessionStartRegistration, SessionStartFocusTarget};
use crate::features::formatting::{non_empty_string, parse_telnet_enter_mode};
use crate::features::{
    NyaTermApp, runtime_jobs::SessionStartSuccess, runtime_jobs::submit_session_start_job,
    session::AgentPromptBroker, session::CredentialPromptBroker, session::HostKeyPromptBroker,
    session::NativeOtpProvider, session::SavedConnectionStartOptions,
};
use crate::models::{FtpSessionConfig, SessionLaunchConfig};

fn session_start_focus_target(config: &ConnectionType) -> SessionStartFocusTarget {
    match config {
        ConnectionType::Rdp { .. } | ConnectionType::Vnc { .. } | ConnectionType::Spice { .. } => {
            SessionStartFocusTarget::RemoteDesktop
        }
        ConnectionType::Adb { .. }
        | ConnectionType::Et { .. }
        | ConnectionType::Mosh { .. }
        | ConnectionType::Browser { .. }
        | ConnectionType::Ssh { .. }
        | ConnectionType::LocalTerminal { .. }
        | ConnectionType::Telnet { .. }
        | ConnectionType::Serial { .. }
        | ConnectionType::Ftp { .. } => SessionStartFocusTarget::Terminal,
    }
}

#[derive(Clone)]
pub(in crate::features) struct SshSessionConfigBuildContext {
    pub attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    pub(in crate::features) store: StoreBlockingClient,
    pub(in crate::features) host_key_policy: String,
    /// Connection tests may validate trust but never change it, including on jump hosts.
    pub(in crate::features) persist_known_hosts: bool,
    pub(in crate::features) x11_display: String,
    pub(in crate::features) default_encoding: String,
    pub(in crate::features) keep_alive_interval_secs: u32,
    pub(in crate::features) keep_alive_mode:
        nyaterm_core::terminal::connection_input::KeepaliveMode,
    pub(in crate::features) terminal_shell_integration: bool,
    pub(in crate::features) host_key_prompts: Arc<HostKeyPromptBroker>,
    pub(in crate::features) credential_prompts: Arc<CredentialPromptBroker>,
    pub(in crate::features) agent_prompts: Arc<AgentPromptBroker>,
    pub(in crate::features) security_keys: Arc<nyaterm_transport::security_key::SecurityKeyService>,
    pub(in crate::features) otp_provider: Arc<NativeOtpProvider>,
}

impl SshSessionConfigBuildContext {
    pub(in crate::features) fn prepare_spice_routes(
        &self,
        connection: &SavedConnection,
        config: &mut nyaterm_remote_desktop::spice::protocol::SpiceSessionConfig,
    ) -> Result<Vec<Arc<nyaterm_transport::network_route::NetworkRoute>>, String> {
        use nyaterm_transport::network_route::NetworkRoute;
        self.attempt.check()?;
        if !connection
            .network
            .as_ref()
            .is_some_and(|n| n.proxy_id.is_some() || n.proxy_jump_id.is_some())
        {
            return Ok(Vec::new());
        }
        let endpoint = &config.endpoint;
        let proxy_target = endpoint
            .proxy
            .as_ref()
            .map(|value| {
                let url =
                    url::Url::parse(value.expose_secret()).map_err(|_| "invalid SPICE proxy")?;
                Ok::<_, &str>((
                    url.host_str().ok_or("missing SPICE proxy host")?.to_owned(),
                    url.port_or_known_default()
                        .ok_or("missing SPICE proxy port")?,
                ))
            })
            .transpose()?;
        let mut routes: Vec<Arc<NetworkRoute>> = Vec::new();
        let mut destinations = Vec::new();
        for (enabled_port, relay) in [
            (
                endpoint
                    .port
                    .filter(|_| !config.settings.security.require_tls),
                &mut config.tcp_relay,
            ),
            (endpoint.tls_port, &mut config.tls_relay),
        ] {
            let Some(port) = enabled_port else {
                continue;
            };
            let destination = proxy_target
                .clone()
                .unwrap_or_else(|| (endpoint.host.expose_secret().to_owned(), port));
            self.attempt.check()?;
            let index = if let Some(index) = destinations.iter().position(|d| d == &destination) {
                index
            } else {
                routes.push(
                    NetworkRoute::start(self.network_route_config(
                        connection,
                        destination.0.clone(),
                        destination.1,
                    )?)
                    .map_err(|_| "could not prepare SPICE route")?,
                );
                destinations.push(destination);
                routes.len() - 1
            };
            *relay = Some(routes[index].endpoint.clone().into());
        }
        self.attempt.check()?;
        Ok(routes)
    }

    pub(in crate::features) fn build_config(
        &self,
        connection: &SavedConnection,
    ) -> Result<SshSessionConfig, String> {
        build_ssh_session_config_with_context(connection, &mut Vec::new(), self)
    }

    pub(in crate::features) fn prepare_telnet_network(
        &self,
        connection: &SavedConnection,
        config: &mut TelnetSessionConfig,
    ) -> Result<(), String> {
        self.attempt.check()?;
        config.proxy_jump = load_proxy_jump_config_with_context(self, connection, &mut Vec::new())?;
        // Match RDP/VNC: only the jump's own proxy participates when a jump is selected.
        config.proxy = if config.proxy_jump.is_none() {
            load_proxy_config_with_context(self, connection)?
        } else {
            None
        };
        self.attempt.check()
    }

    /// Resolve the same proxy/jump route the real session would use.
    ///
    /// Connection tests call this for non-SSH protocols so a configured route
    /// is exercised instead of silently testing a direct connection.
    pub(in crate::features) fn network_route_config(
        &self,
        connection: &SavedConnection,
        host: String,
        port: u16,
    ) -> Result<nyaterm_transport::network_route::NetworkRouteConfig, String> {
        self.attempt.check()?;
        let jump = load_proxy_jump_config_with_context(self, connection, &mut Vec::new())?
            .map(|jump| *jump);
        let proxy = if jump.is_none() {
            load_proxy_config_with_context(self, connection)?
        } else {
            None
        };
        self.attempt.check()?;
        Ok(nyaterm_transport::network_route::NetworkRouteConfig {
            host,
            port,
            proxy,
            jump,
        })
    }
}

/// Loads stored SSH keys only when the transport broker needs identities.
#[derive(Clone)]
struct StoreSshAgentKeyProvider {
    store: StoreBlockingClient,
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

impl NyaTermApp {
    pub(in crate::features) fn start_local_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut config = LocalSessionConfig::default();
        self.apply_desired_geometry_to_local_config(&mut config);
        let name = config.name.clone();
        self.begin_background_session_start(
            name,
            SessionLaunchConfig::Local(config),
            None,
            AiExecutionProfile::Posix,
            SavedConnectionStartOptions::default(),
            cx,
        );
        self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
    }

    pub(in crate::features) fn start_saved_connection(
        &mut self,
        connection: SavedConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_saved_connection_with_options(
            connection,
            SavedConnectionStartOptions::default(),
            window,
            cx,
        );
    }

    pub(in crate::features) fn start_saved_connection_with_options(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let external_rdp =
            matches!(&connection.config, ConnectionType::Rdp { backend, .. } if backend == "mstsc");
        // Both of these hand the user to another application. Pulling focus back
        // to a terminal input would take it away from the window that just opened.
        let opens_outside_app =
            external_rdp || matches!(&connection.config, ConnectionType::Browser { .. });
        let focus_target = session_start_focus_target(&connection.config);
        // A connect-time serial dialog owns focus until it resolves.
        if self.continue_saved_connection_start(connection, options, cx) && !opens_outside_app {
            self.focus_user_started_session_surface(focus_target, window, cx);
        }
    }

    pub(in crate::features) fn focus_user_started_session_surface(
        &self,
        target: SessionStartFocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = match target {
            SessionStartFocusTarget::Terminal => self.terminal.input_focus().clone(),
            SessionStartFocusTarget::RemoteDesktop => self.remote_desktop.focus().clone(),
        };
        window.focus(&focus, cx);

        // Menu dismissal can restore its previous focus after the click handler.
        // Re-apply this user-requested handoff at the end of the same event cycle.
        let window = window.window_handle();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
        });
    }

    pub(in crate::features) fn continue_saved_connection_start(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        self.continue_saved_connection_start_with_launcher(
            connection,
            options,
            crate::platform::mstsc::launch,
            cx,
        )
    }

    /// A script controls text login and post-login commands, while SSH keeps its
    /// normal authentication, host-key and credential providers.
    pub(in crate::features) fn start_script_saved_connection(
        &mut self,
        mut connection: SavedConnection,
        operation: u64,
        cx: &mut Context<Self>,
    ) {
        connection.post_login = None;
        if let ConnectionType::Telnet { auto_login, .. } = &mut connection.config {
            auto_login.enabled = false;
            auto_login.send_wake_enter = false;
            connection.auth = None;
        }
        let mut options = self.prepare_session_start_options(SavedConnectionStartOptions {
            ssh_runtime_mode: Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Terminal),
            suppress_serial_prompt: true,
            ..Default::default()
        });
        let request = self
            .session
            .start
            .begin_saved_preparation(&connection, &options);
        options.request_id = Some(request.clone());
        self.bind_script_start(operation, request.clone());
        if !self.continue_saved_connection_start(connection, options, cx) {
            self.complete_script_start(&request, None, cx);
        }
    }

    fn continue_saved_connection_start_with_launcher(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        launcher: impl FnOnce(
            crate::platform::mstsc::MstscTarget,
        ) -> Result<(), crate::platform::mstsc::MstscError>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(connection.config, ConnectionType::LocalTerminal { .. })
            && self.remote_start_blocked_by_configuration_replacement(cx)
        {
            self.complete_mcp_session_open_failure(
                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                &t!("settings.configurationReplacementInProgress"),
            );
            return false;
        }

        // A serial connection can defer its device and framing to this moment.
        // Answering the dialog re-enters this function with `serial_selection`
        // set, which is what stops it from asking twice.
        let serial_prompt = match &connection.config {
            ConnectionType::Serial {
                port_name,
                baud_rate,
                connect_prompt,
                ..
            } if connect_prompt.asks_anything() && options.serial_selection.is_none() => {
                Some((*connect_prompt, port_name.clone(), *baud_rate))
            }
            _ => None,
        };
        if let Some((prompt, port_hint, baud_hint)) = serial_prompt {
            if options.suppress_serial_prompt {
                // Saved defaults are hints, not unattended authorization to open
                // a device. A resolved retry bypasses this saved-start path.
                let message = t!(
                    "serialPrompt.selectionRequiredUnattended",
                    name = connection.name.as_str()
                )
                .to_string();
                self.fail_start_preparation(&options, message.clone(), cx);
                self.complete_mcp_session_open_failure(
                    options.mcp_open_operation_id.as_deref().unwrap_or(""),
                    &message,
                );
                self.shell.set_status(message);
                cx.notify();
                return false;
            }
            return self
                .open_serial_connect_prompt(connection, options, prompt, port_hint, baud_hint, cx);
        }

        if matches!(connection.config, ConnectionType::Adb { .. }) {
            let kind = options.android_view;
            self.start_android_connection(connection, options, kind, cx);
            return true;
        }

        // External clients own no application tab, credential request, or Relay.
        if matches!(&connection.config, ConnectionType::Rdp { backend, .. } if backend == "mstsc") {
            self.start_mstsc_connection(connection, launcher, cx);
            return true;
        }
        // Same for a browser connection: the page opens in another application,
        // so there is no tab to place and no pending entry to show.
        if matches!(connection.config, ConnectionType::Browser { .. }) {
            self.open_browser_connection(&connection, &options, cx);
            return true;
        }
        self.continue_saved_connection_start_in_app(connection, options, cx);
        true
    }

    fn continue_saved_connection_start_in_app(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        if !self.session.start.request_can_start(&options) {
            return;
        }
        if options
            .reconnect_session_id
            .as_ref()
            .is_some_and(|id| self.session.start_reconnect_is_pending(id))
            && options.request_id.is_none()
        {
            return;
        }
        let mut options = self.prepare_session_start_options(options);
        options.request_id = Some(
            self.session
                .start
                .begin_saved_preparation(&connection, &options),
        );
        self.shell.show_workspace();
        self.ensure_pending_session_status_clock(cx);
        cx.notify();
        if let ConnectionType::Rdp { backend, .. } = &connection.config {
            let has_relay = connection.network.as_ref().is_some_and(|network| {
                network.proxy_id.is_some() || network.proxy_jump_id.is_some()
            });
            if let Err(error) =
                parse_rdp_backend(backend).and_then(|backend| backend.validate_route(has_relay))
            {
                let message = error.to_string();
                self.fail_start_preparation(&options, message.clone(), cx);
                self.complete_mcp_session_open_failure(
                    options.mcp_open_operation_id.as_deref().unwrap_or(""),
                    &message,
                );
                self.shell.set_status(message.clone());
                self.notify_operation(
                    "rdp-backend",
                    nyaterm_ui::notification::NyaNotificationKind::Error,
                    message,
                    cx,
                );
                return;
            }
        }
        if matches!(
            connection.config,
            ConnectionType::Telnet { .. } | ConnectionType::Ftp { .. }
        ) && connection.auth.as_ref().is_some_and(|auth| {
            auth.mode == "password"
                && auth.password_source
                    == Some(nyaterm_core::models::credentials::ConnectionPasswordSource::Account)
                && auth.saved_account_id().is_none()
        }) {
            let message = account_auth_error_message(
                nyaterm_core::models::credentials::AccountAuthError::MissingAccount,
            );
            self.complete_mcp_session_open_failure(
                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                &message,
            );
            self.fail_start_preparation(&options, message.clone(), cx);
            self.shell.set_status(message);
            cx.notify();
            return;
        }
        if let Some(password_id) = saved_connection_password_id(&connection) {
            let telnet_auth = matches!(
                connection.config,
                ConnectionType::Telnet { .. } | ConnectionType::Ftp { .. }
            )
            .then(|| connection.auth.clone().unwrap_or_default());
            // FTP connection-scoped passwords are encrypted password records,
            // not saved accounts, so they must be loaded by their own id.
            let ftp_direct_password = matches!(connection.config, ConnectionType::Ftp { .. })
                && connection
                    .auth
                    .as_ref()
                    .is_some_and(|auth| !auth.uses_account_password());
            let connection_name = connection.name.clone();
            self.shell
                .set_status(format!("loading saved credentials for {connection_name}"));
            self.submit_store_request(
                0,
                store_request(StoreDomain::Security, move |store| {
                    if ftp_direct_password {
                        store.load_decrypted_password_by_id(&password_id)
                    } else if let Some(auth) = telnet_auth {
                        store.load_account_for_auth(&auth)
                    } else {
                        store.load_decrypted_password_by_id(&password_id)
                    }
                }),
                move |this, event, cx| {
                    if !this.session.start.request_can_start(&options) { return; }
                    let mut connection = connection;
                    let password = match event.outcome {
                        Ok(Some(entry)) => {
                            if ftp_direct_password {
                                // Vault passwords are entry-scoped; FTP keeps its
                                // configured username and only takes the secret.
                                if let Some(auth) = connection.auth.as_mut() {
                                    auth.password = entry.password.clone();
                                    auth.has_password = false;
                                }
                                entry.password.filter(|password| !password.trim().is_empty())
                            } else if let ConnectionType::Telnet { username, .. }
                            | ConnectionType::Ftp { username, .. } = &mut connection.config
                            {
                                let auth = connection.auth.clone().unwrap_or_default();
                                match auth.resolve_account_auth(username, Some(&entry)) {
                                    Ok((account_username, password)) => {
                                        *username = account_username;
                                        if let Some(auth) = connection.auth.as_mut() {
                                            auth.password = password;
                                            auth.has_password = false;
                                        }
                                        this.start_saved_connection_ready(connection, options, None, cx);
                                    }
                                    Err(error) => {
                                        let error = account_auth_error_message(error);
                                        this.fail_start_preparation(&options, error.clone(), cx);
                                        this.complete_mcp_session_open_failure(options.mcp_open_operation_id.as_deref().unwrap_or(""), &error);
                                        this.shell.set_status(
                                            t!(
                                                "savedConnections.startFailed",
                                                name = connection_name.as_str(),
                                                error = error.as_str()
                                            )
                                            .to_string(),
                                        );
                                        cx.notify();
                                    }
                                }
                                return;
                            } else {
                                entry.password.filter(|password| !password.trim().is_empty())
                            }
                        },
                        Ok(None) => {
                            this.fail_start_preparation(&options, "saved password was not found".to_string(), cx);
                            this.complete_mcp_session_open_failure(
                                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                                "saved password was not found",
                            );
                            this.shell.set_status(format!(
                                "failed to start {connection_name}: saved password was not found"
                            ));
                            cx.notify();
                            return;
                        }
                        Err(error) => {
                            this.fail_start_preparation(&options, format!("could not load saved password: {error}"), cx);
                            this.complete_mcp_session_open_failure(
                                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                                &format!("could not load saved password: {error}"),
                            );
                            this.shell.set_status(format!(
                                "failed to start {connection_name}: could not load saved password: {error}"
                            ));
                            cx.notify();
                            return;
                        }
                    };
                    let Some(password) = password else {
                        this.fail_start_preparation(&options, "saved password is empty or locked".to_string(), cx);
                        this.complete_mcp_session_open_failure(
                            options.mcp_open_operation_id.as_deref().unwrap_or(""),
                            "saved password is empty or locked",
                        );
                        this.shell.set_status(format!(
                            "failed to start {connection_name}: saved password is empty or locked"
                        ));
                        cx.notify();
                        return;
                    };
                    if let Some(auth) = connection.auth.as_mut() {
                        auth.password = Some(password);
                        auth.has_password = false;
                    }
                    this.start_saved_connection_ready(connection, options, None, cx);
                },
                cx,
            );
            cx.notify();
            return;
        }

        self.start_saved_connection_ready(connection, options, None, cx);
    }

    fn start_saved_connection_ready(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        route: Option<Arc<nyaterm_transport::network_route::NetworkRoute>>,
        cx: &mut Context<Self>,
    ) {
        if !self.session.start.request_can_start(&options) {
            return;
        }
        let options = self.prepare_session_start_options(options);
        if matches!(
            connection.config,
            ConnectionType::Rdp { .. } | ConnectionType::Vnc { .. }
        ) && connection
            .network
            .as_ref()
            .is_some_and(|network| network.proxy_id.is_some() || network.proxy_jump_id.is_some())
            && route.is_none()
        {
            let attempt = self
                .session
                .start
                .attempt(options.request_id.as_deref().expect("saved request"));
            self.prepare_remote_route(
                connection.clone(),
                attempt,
                move |app, result, cx| {
                    if !app.session.start.request_can_start(&options) {
                        return;
                    }
                    match result {
                        Ok(route) => app.start_saved_connection_ready(
                            connection.clone(),
                            options.clone(),
                            Some(route),
                            cx,
                        ),
                        Err(error) => {
                            app.fail_start_preparation(&options, error.clone(), cx);
                            app.shell.set_status(error.clone());
                            app.notify_operation(
                                "remote-route",
                                nyaterm_ui::notification::NyaNotificationKind::Error,
                                error,
                                cx,
                            );
                        }
                    }
                },
                cx,
            );
            return;
        }
        let workspace_split = options.workspace_split.clone();
        let tab_placement = options.tab_placement;
        let fallback_insert_index = options.insert_index.filter(|_| tab_placement.is_none());
        match connection.config.clone() {
            ConnectionType::Adb { .. } => {
                unreachable!("Android start is routed before credential resolution")
            }
            ConnectionType::Browser { .. } => {
                unreachable!("browser connections are opened before session preparation")
            }
            ConnectionType::Ftp {
                host,
                port,
                username,
                initial_directory,
                local_initial_directory,
                passive_mode,
                ftp_filename_encoding_mode,
                ftp_filename_encoding,
                ftp_ascii_mode,
                ftp_security_mode,
                ftp_tls_version,
                connect_timeout_ms,
            } => {
                let auth = connection.auth.clone().unwrap_or_default();
                let login = if auth.mode == "none" {
                    nyaterm_files::ftp::FtpLogin::anonymous(username.clone())
                } else {
                    match inline_connection_password(connection.auth.as_ref()) {
                        Some(password) => {
                            nyaterm_files::ftp::FtpLogin::password(username.clone(), password)
                        }
                        None => {
                            let message = rust_i18n::t!("dialog.ftpPasswordRequired").to_string();
                            self.fail_start_preparation(&options, message.clone(), cx);
                            self.complete_mcp_session_open_failure(
                                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                                &message,
                            );
                            self.shell.set_status(message);
                            cx.notify();
                            return;
                        }
                    }
                };
                let (security_mode, tls_version) = match (
                    nyaterm_files::ftp::FtpSecurityMode::parse(&ftp_security_mode),
                    nyaterm_files::ftp::FtpTlsVersion::parse(&ftp_tls_version),
                ) {
                    (Ok(security), Ok(tls)) => (security, tls),
                    _ => {
                        let message = crate::features::ftp::labels::error_message(
                            &nyaterm_files::ftp::FtpError::UnsupportedSettings,
                        );
                        self.fail_start_preparation(&options, message.clone(), cx);
                        self.complete_mcp_session_open_failure(
                            options.mcp_open_operation_id.as_deref().unwrap_or(""),
                            &message,
                        );
                        self.shell.set_status(message);
                        cx.notify();
                        return;
                    }
                };
                let config = FtpSessionConfig {
                    name: connection.name.clone(),
                    host: host.clone(),
                    port,
                    username: username.trim().to_string(),
                    initial_directory: initial_directory.clone(),
                    local_initial_directory: local_initial_directory.clone(),
                    config: nyaterm_files::ftp::FtpConfig {
                        host,
                        port,
                        initial_directory,
                        connect_timeout: std::time::Duration::from_millis(
                            connect_timeout_ms.clamp(1_000, 120_000),
                        ),
                        passive_mode: nyaterm_files::ftp::FtpPassiveMode::parse(&passive_mode),
                        filename_encoding_mode: nyaterm_files::ftp::FtpFilenameEncodingMode::parse(
                            &ftp_filename_encoding_mode,
                        ),
                        filename_encoding: ftp_filename_encoding,
                        ascii_mode: ftp_ascii_mode,
                        security_mode,
                        tls_version,
                    },
                    login,
                };
                self.begin_background_session_start(
                    connection.name,
                    SessionLaunchConfig::Ftp(config),
                    Some(connection.id),
                    AiExecutionProfile::Disabled,
                    options,
                    cx,
                );
            }
            ConnectionType::LocalTerminal {
                shell_path,
                shell_args,
                working_dir,
                ai_execution_profile,
                encoding,
                ..
            } => {
                let shell_args =
                    match nyaterm_core::terminal::connection_input::parse_shell_args(&shell_args) {
                        Ok(args) => args,
                        Err(_) => {
                            let message =
                                rust_i18n::t!("dialog.shellArgsUnclosedQuote").to_string();
                            self.fail_start_preparation(&options, message.clone(), cx);
                            self.complete_mcp_session_open_failure(
                                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                                &message,
                            );
                            self.shell.set_status(message.clone());
                            self.notify_operation(
                                "shell-arguments",
                                nyaterm_ui::notification::NyaNotificationKind::Error,
                                message,
                                cx,
                            );
                            cx.notify();
                            return;
                        }
                    };
                let encoding = resolve_effective_connection_encoding(&encoding, self);
                let mut config = LocalSessionConfig {
                    name: connection.name.clone(),
                    shell_path: non_empty_string(shell_path),
                    shell_args,
                    working_dir: working_dir
                        .filter(|value| !value.trim().is_empty())
                        .map(Into::into),
                    encoding,
                    cols: 80,
                    rows: 24,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                self.apply_desired_geometry_to_local_config(&mut config);
                self.begin_background_session_start(
                    connection.name,
                    SessionLaunchConfig::Local(config),
                    Some(connection.id),
                    ai_execution_profile,
                    options,
                    cx,
                );
            }
            ConnectionType::Telnet {
                host,
                port,
                ai_execution_profile,
                raw_tcp_cli,
                enter_mode,
                force_character_at_a_time,
                send_naws,
                send_sga,
                keep_alive_interval_secs,
                username,
                backspace_mode,
                auto_login,
                encoding,
                local_echo,
                local_line_edit,
                ..
            } => {
                let password = inline_connection_password(connection.auth.as_ref());
                let encoding = resolve_effective_connection_encoding(&encoding, self);
                let config = TelnetSessionConfig {
                    name: connection.name.clone(),
                    host,
                    port,
                    username,
                    password,
                    proxy: None,
                    proxy_jump: None,
                    backspace_mode,
                    raw_tcp: raw_tcp_cli,
                    enter_mode: parse_telnet_enter_mode(&enter_mode),
                    local_echo,
                    local_line_edit,
                    force_character_at_a_time,
                    send_naws,
                    send_sga,
                    keep_alive_interval_secs,
                    auto_login: map_telnet_auto_login_config(&auto_login),
                    encoding,
                    cols: 80,
                    rows: 24,
                };
                self.begin_background_saved_telnet_start(
                    connection,
                    config,
                    ai_execution_profile,
                    options,
                    cx,
                );
            }
            ConnectionType::Et {
                ai_execution_profile,
                ..
            }
            | ConnectionType::Mosh {
                ai_execution_profile,
                ..
            }
            | ConnectionType::Ssh {
                ai_execution_profile,
                ..
            } => {
                self.begin_background_saved_ssh_start(
                    connection,
                    ai_execution_profile,
                    options,
                    cx,
                );
            }
            ConnectionType::Serial {
                port_name,
                baud_rate,
                data_bits,
                parity,
                flow_control,
                stop_bits,
                connect_prompt: _,
                ai_execution_profile,
                backspace_mode,
                encoding,
            } => {
                // The tab is named after the device this session opens, not the
                // one saved with the connection: the connect prompt may have
                // replaced it, and a board that came back as another port would
                // otherwise leave a tab titled after a device nobody opened.
                let selection = options.serial_selection.clone();
                let (opened_port, opened_baud_rate) = selection
                    .as_ref()
                    .map_or((port_name.as_str(), baud_rate), |selection| {
                        (selection.port_name.as_str(), selection.baud_rate)
                    });
                let session_title = crate::models::serial_session_title(
                    &connection.name,
                    &port_name,
                    baud_rate,
                    opened_port,
                    opened_baud_rate,
                );
                let (port_name, baud_rate) = selection
                    .map_or((port_name, baud_rate), |selection| {
                        (selection.port_name, selection.baud_rate)
                    });
                if port_name.trim().is_empty() {
                    // Only reachable for non-interactive starts: the prompt is
                    // the interactive way to fill this in.
                    let message = t!(
                        "serialPrompt.portRequiredUnattended",
                        name = connection.name.as_str()
                    )
                    .to_string();
                    self.fail_start_preparation(&options, message.clone(), cx);
                    self.complete_mcp_session_open_failure(
                        options.mcp_open_operation_id.as_deref().unwrap_or(""),
                        &message,
                    );
                    self.shell.set_status(message);
                    cx.notify();
                    return;
                }
                let encoding = resolve_effective_connection_encoding(&encoding, self);
                let config = SerialSessionConfig {
                    name: session_title.clone(),
                    port_name,
                    baud_rate,
                    data_bits,
                    parity,
                    flow_control,
                    stop_bits,
                    backspace_mode,
                    encoding,
                };
                self.begin_background_session_start(
                    session_title,
                    SessionLaunchConfig::Serial(config),
                    Some(connection.id),
                    ai_execution_profile,
                    options,
                    cx,
                );
            }
            ConnectionType::Rdp { .. }
            | ConnectionType::Vnc { .. }
            | ConnectionType::Spice { .. } => {
                let relay = route.as_ref().map(|route| route.endpoint.clone());
                let config = match self.saved_remote_desktop_launch_config(&connection, relay) {
                    Ok(config) => config,
                    Err(error) => {
                        self.fail_start_preparation(&options, error.clone(), cx);
                        self.shell.set_status(error);
                        cx.notify();
                        return;
                    }
                };
                // An explicit "no authentication" connection is allowed to open a
                // TLS-only session and let the server show its own login screen.
                // Every other RDP connection without a secret must ask first:
                // launching the helper now would silently drop CredSSP and a host
                // that requires NLA would reject the negotiation (issue #1407).
                let rdp_password_required = match &config {
                    SessionLaunchConfig::Rdp(config) => {
                        config.backend == nyaterm_remote_desktop::RdpBackend::Builtin
                            && config.password.is_none()
                            && config.use_nla
                            && !connection
                                .auth
                                .as_ref()
                                .is_some_and(|auth| auth.mode == "none")
                    }
                    _ => false,
                };
                let request_id = options.request_id.as_deref().expect("saved request");
                let crate::features::session::SessionStartEventRequest::Pending {
                    pending: Some(pending),
                    was_active,
                } = self.session.start.take_event_request(request_id)
                else {
                    return;
                };
                let session_id = match &config {
                    SessionLaunchConfig::Rdp(config) => self.schedule_rdp_runtime(
                        config.clone(),
                        request_id.to_string(),
                        pending.attempt.clone(),
                        rdp_password_required,
                        cx,
                    ),
                    SessionLaunchConfig::Spice(config) => self.schedule_spice_runtime(
                        config.clone(),
                        connection.clone(),
                        request_id.to_string(),
                        pending.attempt.clone(),
                        cx,
                    ),
                    SessionLaunchConfig::Vnc(config) => self.schedule_vnc_runtime(
                        config.clone(),
                        request_id.to_string(),
                        pending.attempt.clone(),
                        cx,
                    ),
                    _ => unreachable!("remote desktop config"),
                };
                if let Some(route) = route {
                    self.remote_desktop.routes.insert(session_id.clone(), route);
                }
                self.register_session_for_start(
                    &session_id,
                    crate::models::SessionRuntimeMetadata {
                        confirmed_ssh_runtime_mode: None,
                        pending_ssh_startup_command: None,
                        ssh_config: None,
                        ssh_multiplex_key: None,
                        source_connection_id: Some(connection.id.clone()),
                        ai_execution_profile: AiExecutionProfile::Disabled,
                        launch_config: config,
                        disconnected: false,
                    },
                    tab_placement,
                    fallback_insert_index,
                );
                if rdp_password_required {
                    // The session and its launch config are registered now, so the
                    // dialog can fill the secret and restart exactly this session.
                    self.prompt_remote_desktop_password(&session_id, false, cx);
                }
                if let Some(name) = pending.custom_name {
                    self.session.set_custom_name(session_id.clone(), name);
                }
                self.session.set_tab_color(&session_id, pending.tab_color);
                self.session.set_tab_locked(&session_id, pending.locked);
                self.persist_connection_used(connection.id, cx);
                if self.session_start_should_activate(was_active) {
                    self.activate_session_id(&session_id, cx);
                }
                self.apply_workspace_split_for_duplicate(cx, workspace_split, &session_id);
                self.shell
                    .set_status(format!("connecting {}", connection.name));
                self.settle_session_start_tab_placements_if_idle();
                cx.notify();
            }
        }
    }

    pub(in crate::features) fn saved_remote_desktop_launch_config(
        &self,
        connection: &SavedConnection,
        relay: Option<nyaterm_core::connection_route::RelayEndpoint>,
    ) -> Result<SessionLaunchConfig, String> {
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
                Ok(SessionLaunchConfig::Rdp(config))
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

    pub(in crate::features) fn prepare_remote_route(
        &mut self,
        connection: SavedConnection,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
        callback: impl Fn(
            &mut Self,
            Result<Arc<nyaterm_transport::network_route::NetworkRoute>, String>,
            &mut Context<Self>,
        ) + 'static,
        cx: &mut Context<Self>,
    ) {
        let mut context = self.ssh_session_config_build_context();
        context.attempt = attempt;
        context.host_key_prompts = Arc::new(
            context
                .host_key_prompts
                .for_attempt(context.attempt.clone()),
        );
        context.credential_prompts = Arc::new(
            context
                .credential_prompts
                .for_attempt(context.attempt.clone()),
        );
        let task = self
            .blocking_jobs
            .submit_task("remote-desktop-route", move |_| {
                context.attempt.check()?;
                let (host, port) = match &connection.config {
                    ConnectionType::Rdp { host, port, .. }
                    | ConnectionType::Vnc { host, port, .. } => (host.clone(), *port),
                    _ => return Err("connection is not a remote desktop".into()),
                };
                let jump =
                    load_proxy_jump_config_with_context(&context, &connection, &mut Vec::new())?
                        .map(|jump| *jump);
                let proxy = if jump.is_none() {
                    load_proxy_config_with_context(&context, &connection)?
                } else {
                    None
                };
                let route = nyaterm_transport::network_route::NetworkRoute::start(
                    nyaterm_transport::network_route::NetworkRouteConfig {
                        host,
                        port,
                        jump,
                        proxy,
                    },
                )
                .map_err(|error| error.to_string())?;
                context.attempt.check()?;
                Ok(route)
            });
        cx.spawn(async move |this, cx| {
            let result = crate::features::runtime_jobs::await_blocking_job(task)
                .await
                .and_then(|result| result);
            let _ = this.update(cx, |app, cx| callback(app, result, cx));
        })
        .detach();
    }

    pub(in crate::features) fn begin_background_saved_ssh_start(
        &mut self,
        connection: SavedConnection,
        ai_execution_profile: AiExecutionProfile,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        if self.remote_start_blocked_by_configuration_replacement(cx) {
            self.complete_mcp_session_open_failure(
                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                "configuration replacement",
            );
            self.fail_start_preparation(&options, "configuration replacement".into(), cx);
            return;
        }

        let SavedConnectionStartOptions {
            android_view: _,
            mcp_open_operation_id,
            ssh_runtime_mode,
            custom_name,
            tab_color,
            locked,
            after_session_id,
            insert_index,
            seed_output,
            startup_command,
            reconnect_session_id,
            workspace_split,
            tab_placement,
            serial_selection: _,
            suppress_serial_prompt: _,
            request_id,
        } = options;
        let is_et = matches!(connection.config, ConnectionType::Et { .. });
        let is_mosh = matches!(connection.config, ConnectionType::Mosh { .. });
        let kind = if is_et {
            SessionKind::Et
        } else if is_mosh {
            SessionKind::Mosh
        } else {
            SessionKind::Ssh
        };
        let connection_name = connection.name.clone();
        let source_connection_id = Some(connection.id.clone());
        let geometry_session_hint = after_session_id
            .as_deref()
            .or(reconnect_session_id.as_deref());
        let desired_geometry =
            self.desired_terminal_resize_geometry_for_session_hint(geometry_session_hint);
        let mut build_context = self.ssh_session_config_build_context();
        let multiplex_key = format!("ssh-session:{}", uuid());
        let request_id = self.register_pending_session_start(
            PendingSessionStartRegistration {
                request_id,
                mcp_open_operation_id,
                requested_ssh_runtime_mode: ssh_runtime_mode,
                connection_name: connection_name.clone(),
                launch_config: None,
                kind,
                ai_execution_profile,
                custom_name,
                tab_color,
                locked,
                after_session_id,
                insert_index,
                seed_output,
                startup_command,
                multiplex_key: Some(multiplex_key.clone()),
                source_connection_id,
                reconnect_session_id,
                workspace_split,
                tab_placement,
                status_message: format!("connecting to {connection_name}"),
                append_start_log: true,
            },
            cx,
        );

        let session_manager = self.session.manager_handle();
        let ssh_connections = self.session.ssh_connection_pool();
        let session_start_tx = self.session.start.sender();
        build_context.attempt = self.session.start.attempt(&request_id);
        build_context.host_key_prompts = Arc::new(
            build_context
                .host_key_prompts
                .for_attempt(build_context.attempt.clone()),
        );
        build_context.credential_prompts = Arc::new(
            build_context
                .credential_prompts
                .for_attempt(build_context.attempt.clone()),
        );
        let request_id_for_worker = request_id.clone();
        let x11 = self.x11_startup(cx);
        submit_session_start_job(
            &self.blocking_jobs,
            "ssh-session-start",
            request_id_for_worker,
            connection_name,
            kind,
            session_start_tx,
            move || {
                let et_settings = if is_et {
                    let id = connection.id.clone();
                    let fresh = build_context
                        .store
                        .request_fn(nyaterm_store::StoreDomain::Connections, move |store| {
                            store.get_connection(&id)
                        })
                        .map_err(|error| error.to_string())?;
                    match fresh.as_ref().unwrap_or(&connection).config.clone() {
                        ConnectionType::Et { et, .. } => Some(et),
                        _ => return Err("saved connection protocol changed".into()),
                    }
                } else {
                    None
                };
                let mosh_settings = if is_mosh {
                    let id = connection.id.clone();
                    let fresh = build_context
                        .store
                        .request_fn(nyaterm_store::StoreDomain::Connections, move |store| {
                            store.get_connection(&id)
                        })
                        .map_err(|error| error.to_string())?;
                    match fresh.as_ref().unwrap_or(&connection).config.clone() {
                        ConnectionType::Mosh { mosh, .. } => Some(mosh),
                        _ => return Err("saved connection protocol changed".into()),
                    }
                } else {
                    None
                };
                let mut config = build_ssh_session_config_with_context(
                    &connection,
                    &mut Vec::new(),
                    &build_context,
                )?;
                if let Some(mode) = ssh_runtime_mode.filter(|_| !is_mosh && !is_et) {
                    config.runtime_mode = mode;
                }
                if is_mosh || is_et {
                    config.runtime_mode =
                        nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard;
                }
                config.deferred_pty = true;
                config.apply_runtime_policy()?;
                x11.prepare(&mut config)?;
                if let Some(geometry) = desired_geometry {
                    config.cols = geometry.cols;
                    config.rows = geometry.rows;
                    config.pixel_width = geometry.pixel_width;
                    config.pixel_height = geometry.pixel_height;
                }
                if is_mosh || is_et {
                    config.deferred_pty = false;
                    config.terminal_shell_integration = false;
                    config.sftp.cwd_follow_mode = nyaterm_transport::SftpCwdFollowMode::Off;
                    if is_mosh {
                        config.encoding = "UTF-8".into();
                    }
                }
                let multiplex =
                    open_ssh_multiplex_handle(config.clone()).map_err(|error| error.to_string())?;
                let connection = ssh_connections.register(multiplex_key, multiplex);
                if let Some(settings) = et_settings {
                    let et = nyaterm_transport::et::EtSessionConfig {
                        ssh: config,
                        settings,
                    };
                    let info = session_manager
                        .create_et_session(et.clone(), connection.handle())
                        .map_err(|error| error.to_string())?;
                    return Ok(SessionStartSuccess::ssh(
                        Arc::clone(&session_manager),
                        info,
                        connection,
                        Some(SessionLaunchConfig::Et(Box::new(et))),
                    ));
                }
                if let Some(settings) = mosh_settings {
                    let mosh = nyaterm_transport::mosh::MoshSessionConfig {
                        ssh: config,
                        settings,
                    };
                    let info = session_manager
                        .create_mosh_session(mosh.clone(), connection.handle())
                        .map_err(|error| error.to_string())?;
                    return Ok(SessionStartSuccess::ssh(
                        Arc::clone(&session_manager),
                        info,
                        connection,
                        Some(SessionLaunchConfig::Mosh(Box::new(mosh))),
                    ));
                }
                let session_info = session_manager
                    .create_ssh_session_with_multiplex(config.clone(), connection.handle())
                    .map_err(|error| error.to_string())?;
                config.x11_connection = None;
                config.x11_provider = None;
                Ok(SessionStartSuccess::ssh(
                    Arc::clone(&session_manager),
                    session_info,
                    connection,
                    Some(SessionLaunchConfig::Ssh(Box::new(config))),
                ))
            },
        );
    }

    pub(in crate::features) fn ssh_session_config_build_context(
        &self,
    ) -> SshSessionConfigBuildContext {
        let keep_alive_interval_secs =
            if self.settings.summary().terminal_keep_alive_mode == "disabled" {
                0
            } else {
                self.settings.summary().terminal_keep_alive_interval
            };
        SshSessionConfigBuildContext {
            attempt: Default::default(),
            store: self.store_blocking_client(),
            host_key_policy: self.settings.summary().host_key_policy.clone(),
            persist_known_hosts: true,
            x11_display: self.settings.summary().x11_display.clone(),
            default_encoding: self.settings.summary().interaction_default_encoding.clone(),
            keep_alive_interval_secs,
            keep_alive_mode: nyaterm_core::terminal::connection_input::KeepaliveMode::parse(
                &self.settings.summary().terminal_keep_alive_mode,
            ),
            terminal_shell_integration: true,
            host_key_prompts: self.session.prompts.host_key_broker(),
            credential_prompts: self.session.prompts.credential_broker(),
            agent_prompts: self.session.prompts.agent_broker(),
            security_keys: self.session.security_keys.clone(),
            otp_provider: self.session.prompts.otp_provider(),
        }
    }

    pub(in crate::features) fn persist_connection_used(
        &mut self,
        connection_id: String,
        cx: &mut Context<Self>,
    ) {
        let request_id = connection_id.clone();
        self.submit_store_request(
            0,
            store_request(StoreDomain::Connections, move |store| {
                store.mark_connection_used(&request_id)?;
                store.get_connection(&request_id)
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok(Some(updated)) => {
                        this.connection_state.update_connection(updated);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        let message = format!(
                            "failed to record recently used connection '{connection_id}': {error}"
                        );
                        this.shell.set_status(message.clone());
                        this.settings.update_store_status(message, false);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn refresh_connection_editor_agent_preview(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some((generation, editor)) = self.connection_state.begin_editor_agent_preview() else {
            return;
        };
        let runtime_config = map_agent_forwarding_config(editor.agent_forwarding_config);
        let provider: Arc<dyn SshAgentStoredKeyProvider> = Arc::new(StoreSshAgentKeyProvider {
            store: self.store_blocking_client(),
        });
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        if let Err(error) = self
            .blocking_jobs
            .submit_detached("ssh-agent-preview", move |_| {
                let preview = match editor.agent_picker_purpose {
                    crate::models::connections::AgentIdentityPickerPurpose::Authentication => {
                        nyaterm_transport::ssh_agent_preview::preview_login_identities_blocking(
                            &map_login_agent_endpoint(editor.agent_endpoint),
                        )
                    }
                    crate::models::connections::AgentIdentityPickerPurpose::Forwarding => {
                        nyaterm_transport::preview_identities_blocking(
                            &runtime_config,
                            Some(provider),
                        )
                    }
                };
                let _ = sender.send(preview);
            })
        {
            tracing::error!(%error, "failed to queue SSH Agent preview job");
            self.connection_state.set_editor_agent_preview(
                generation,
                nyaterm_transport::SshAgentIdentityPreviewResponse::default(),
            );
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let preview = receiver.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this
                    .connection_state
                    .set_editor_agent_preview(generation, preview)
                {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::features) fn apply_desired_geometry_to_local_config(
        &self,
        config: &mut LocalSessionConfig,
    ) {
        if let Some(geometry) = self.desired_terminal_resize_geometry() {
            config.cols = geometry.cols;
            config.rows = geometry.rows;
            config.pixel_width = geometry.pixel_width;
            config.pixel_height = geometry.pixel_height;
        }
    }
}

pub(in crate::features) fn build_ssh_session_config_with_context(
    connection: &SavedConnection,
    visited_proxy_jumps: &mut Vec<String>,
    context: &SshSessionConfigBuildContext,
) -> Result<SshSessionConfig, String> {
    // Resolve saved connections afresh, including reconnects and jump hosts.
    // Capture the optimistic-write baseline in the same store-owner request.
    let id = connection.id.clone();
    let (fresh, snapshot) = context
        .store
        .request_fn(StoreDomain::Security, move |store| {
            let fresh = store.get_connection(&id)?;
            let snapshot = if fresh.is_some() {
                Some(store.runtime_connection_snapshot(&id)?)
            } else {
                None
            };
            Ok((fresh, snapshot))
        })
        .map_err(|error| error.to_string())?;
    let connection = fresh.as_ref().unwrap_or(connection);
    let ConnectionType::Ssh {
        host,
        port,
        username,
        backspace_mode,
        ai_execution_profile: _,
        x11_forwarding,
        auth_agent_endpoint,
        auth_agent_policy,
        agent_forwarding_config,
        encoding,
        ..
    } = connection.config.ssh_bootstrap_config()
    else {
        return Err("only SSH connections can be used for SSH sessions".to_string());
    };
    let auth = connection.auth.clone().unwrap_or_default();
    let allow_none_auth = auth.mode == "none";
    let (username, password) = load_ssh_account_auth_with_context(context, &auth, &username)?;
    let key_auth = load_ssh_key_auth_with_context(context, auth.key_id.as_deref(), &auth.mode)?;
    let proxy_jump = load_proxy_jump_config_with_context(context, connection, visited_proxy_jumps)?;
    let proxy = load_proxy_config_with_context(context, connection)?;
    let encoding = nyaterm_core::character_encoding::CharacterEncoding::resolve_connection(
        &encoding,
        &context.default_encoding,
    )
    .map_err(crate::features::terminal::encoding_error_text)?
    .label()
    .to_string();
    let host_key_alias = connection.network.as_ref().and_then(|network| {
        network
            .host_key_alias
            .clone()
            .filter(|value| !value.trim().is_empty())
    });

    Ok(SshSessionConfig {
        runtime_mode: Default::default(),
        attempt: context.attempt.clone(),
        name: connection.name.clone(),
        host,
        port,
        host_key_alias,
        username,
        password,
        key_auth: key_auth.clone(),
        security_keys: Some(context.security_keys.clone()),
        agent_auth: auth.mode == "agent",
        agent_auth_policy: auth_agent_policy,
        agent_endpoint: map_login_agent_endpoint(auth_agent_endpoint.unwrap_or_default()),
        agent_forwarding: agent_forwarding_config
            .as_ref()
            .is_some_and(|config| config.enabled),
        agent_forwarding_config: agent_forwarding_config.map(map_agent_forwarding_config),
        otp_id: auth.otp_id.clone().filter(|value| !value.trim().is_empty()),
        auto_fill_otp: auth.auto_fill_otp,
        proxy_jump,
        proxy,
        allow_none_auth,
        backspace_mode,
        allow_short_rsa_host_keys: connection.allow_short_rsa_host_keys,
        ssh_compatibility_mode: connection.ssh_compatibility_mode,
        profile: match connection.ssh_profile {
            SshProfile::Standard => SshSessionProfile::Standard,
            SshProfile::NetworkDevice => SshSessionProfile::NetworkDevice,
        },
        term: resolve_ssh_terminal_type(connection.ssh_profile, connection.terminal_type)
            .as_str()
            .to_string(),
        x11_forwarding,
        x11_display: context.x11_display.clone(),
        x11_provider: None,
        x11_connection: None,
        encoding,
        ssh_algorithms: connection
            .ssh_algorithms
            .as_ref()
            .map(map_ssh_algorithm_preferences),
        sftp: map_sftp_settings(&connection.sftp),
        terminal_shell_integration: context.terminal_shell_integration,
        deferred_pty: true,
        keep_alive_interval_secs: context.keep_alive_interval_secs,
        keep_alive_mode: context.keep_alive_mode,
        post_login: connection.post_login.clone(),
        cols: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
        host_key_verifier: Some(Arc::new(NativeHostKeyVerifier {
            store: context.store.clone(),
            policy: context.host_key_policy.clone(),
            prompt_broker: context.host_key_prompts.clone(),
            persist_known_hosts: context.persist_known_hosts,
        })),
        credential_provider: Some(Arc::new(
            context
                .credential_prompts
                .for_attempt(context.attempt.clone())
                .for_connection(
                    snapshot,
                    auth.saved_account_id().map(str::to_owned),
                    auth.key_id.clone(),
                    key_auth,
                ),
        )),
        agent_prompt_provider: Some(context.agent_prompts.clone()),
        agent_stored_key_provider: Some(Arc::new(StoreSshAgentKeyProvider {
            store: context.store.clone(),
        })),
        otp_provider: Some(context.otp_provider.clone()),
    })
}

fn load_ssh_account_auth_with_context(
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

fn account_auth_error_message(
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
fn load_ssh_connection_password_with_context(
    context: &SshSessionConfigBuildContext,
    auth: &ConnectionAuth,
) -> Result<Option<nyaterm_core::SecretString>, String> {
    load_ssh_account_auth_with_context(context, auth, "root").map(|(_, password)| password)
}

fn map_agent_forwarding_config(
    config: CoreSshAgentForwardingConfig,
) -> nyaterm_transport::SshAgentForwardingConfig {
    nyaterm_transport::SshAgentForwardingConfig {
        enabled: config.enabled,
        sources: nyaterm_transport::SshAgentForwardingSources {
            external_agent: config.sources.external_agent,
            external_agent_endpoints: config
                .sources
                .external_agent_endpoints
                .into_iter()
                .map(map_runtime_agent_endpoint)
                .collect(),
            stored_keys: config.sources.stored_keys,
        },
        policy: match config.policy {
            nyaterm_core::SshAgentForwardingPolicy::All => {
                nyaterm_transport::SshAgentForwardingPolicy::All
            }
            nyaterm_core::SshAgentForwardingPolicy::Allowlist { fingerprints } => {
                nyaterm_transport::SshAgentForwardingPolicy::Allowlist { fingerprints }
            }
        },
    }
}

fn map_runtime_agent_endpoint(
    endpoint: nyaterm_core::SshAgentEndpoint,
) -> nyaterm_transport::SshAgentEndpoint {
    match endpoint {
        nyaterm_core::SshAgentEndpoint::Auto => nyaterm_transport::SshAgentEndpoint::Auto,
        nyaterm_core::SshAgentEndpoint::Environment { variable } => {
            nyaterm_transport::SshAgentEndpoint::Environment { variable }
        }
        nyaterm_core::SshAgentEndpoint::UnixSocket { path } => {
            nyaterm_transport::SshAgentEndpoint::UnixSocket { path }
        }
        nyaterm_core::SshAgentEndpoint::Pageant => nyaterm_transport::SshAgentEndpoint::Pageant,
        nyaterm_core::SshAgentEndpoint::WindowsOpenSsh => {
            nyaterm_transport::SshAgentEndpoint::WindowsOpenSsh
        }
    }
}

fn inline_connection_password(auth: Option<&ConnectionAuth>) -> Option<nyaterm_core::SecretString> {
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

fn saved_connection_password_id(connection: &SavedConnection) -> Option<String> {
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

fn stored_connection_password_id(auth: Option<&ConnectionAuth>) -> Option<String> {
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

fn resolve_effective_connection_encoding(value: &str, app: &NyaTermApp) -> String {
    if value.trim().is_empty() || value.trim().eq_ignore_ascii_case("global") {
        app.settings.summary().interaction_default_encoding.clone()
    } else {
        value.trim().to_string()
    }
}

fn map_ssh_algorithm_preferences(
    preferences: &SshAlgorithmPreferences,
) -> nyaterm_transport::SshAlgorithmPreferences {
    nyaterm_transport::SshAlgorithmPreferences {
        mode: match preferences.mode {
            SshAlgorithmMode::Compatible => nyaterm_transport::SshAlgorithmMode::Compatible,
            SshAlgorithmMode::Secure => nyaterm_transport::SshAlgorithmMode::Secure,
            SshAlgorithmMode::Custom => nyaterm_transport::SshAlgorithmMode::Custom,
        },
        kex: preferences.kex.clone(),
        ciphers: preferences.ciphers.clone(),
        macs: preferences.macs.clone(),
        host_keys: preferences.host_keys.clone(),
    }
}

fn map_sftp_settings(settings: &SftpSettings) -> nyaterm_transport::SftpSettings {
    nyaterm_transport::SftpSettings {
        compatibility_mode: settings.compatibility_mode,
        pipeline_depth: settings.pipeline_depth,
        enabled: settings.enabled,
        cwd_follow_mode: match settings.cwd_follow_mode {
            SftpCwdFollowMode::Off => nyaterm_transport::SftpCwdFollowMode::Off,
            SftpCwdFollowMode::ShellIntegration => {
                nyaterm_transport::SftpCwdFollowMode::ShellIntegration
            }
            SftpCwdFollowMode::RcFile => nyaterm_transport::SftpCwdFollowMode::RcFile,
        },
        shell_detection_timeout_ms: settings.shell_detection_timeout_ms,
        filename_encoding: settings.filename_encoding.clone(),
    }
}

fn map_telnet_auto_login_config(
    config: &nyaterm_core::TelnetAutoLoginConfig,
) -> TelnetAutoLoginConfig {
    TelnetAutoLoginConfig {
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

fn load_ssh_key_auth_with_context(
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

fn load_proxy_config_with_context(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
) -> Result<Option<SshProxyConfig>, String> {
    let Some(proxy_id) = connection
        .network
        .as_ref()
        .and_then(|network| network.proxy_id.as_deref())
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(None);
    };
    let proxy = context
        .store
        .request_fn(StoreDomain::Tunnels, |store| store.list_proxies())
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|proxy| proxy.id == proxy_id)
        .ok_or_else(|| format!("Proxy '{proxy_id}' was not found"))?;
    let protocol = match proxy.protocol.as_str() {
        "http" | "proxycommand" => proxy.protocol,
        _ => "socks5".to_string(),
    };
    Ok(Some(SshProxyConfig {
        protocol,
        host: proxy.host,
        port: proxy.port,
        command: proxy.command.filter(|value| !value.trim().is_empty()),
        username: proxy.username.filter(|value| !value.trim().is_empty()),
        password: proxy.password.filter(|value| !value.is_empty()),
    }))
}

fn load_proxy_jump_config_with_context(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
    visited_proxy_jumps: &mut Vec<String>,
) -> Result<Option<Box<SshSessionConfig>>, String> {
    let Some(proxy_jump_id) = connection
        .network
        .as_ref()
        .and_then(|network| network.proxy_jump_id.as_deref())
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(None);
    };
    if visited_proxy_jumps
        .iter()
        .any(|visited| visited == proxy_jump_id)
    {
        return Err(format!(
            "ProxyJump chain contains a cycle at '{proxy_jump_id}'"
        ));
    }
    visited_proxy_jumps.push(proxy_jump_id.to_string());
    let proxy_jump_id = proxy_jump_id.to_string();
    let jump_connection = context
        .store
        .request_fn(StoreDomain::Connections, move |store| {
            store.get_connection(&proxy_jump_id)
        })
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "ProxyJump connection was not found".to_string())?;
    if !matches!(jump_connection.config, ConnectionType::Ssh { .. }) {
        return Err("Only SSH connections can be used as jump hosts".to_string());
    }
    let jump_config =
        build_ssh_session_config_with_context(&jump_connection, visited_proxy_jumps, context)?;
    visited_proxy_jumps.pop();
    Ok(Some(Box::new(jump_config)))
}

#[cfg(test)]
mod mstsc_tests;

#[cfg(test)]
mod request_tests;

fn map_login_agent_endpoint(
    endpoint: nyaterm_core::SshAgentEndpoint,
) -> nyaterm_transport::SshAgentEndpoint {
    match normalize_ssh_agent_endpoint(endpoint) {
        nyaterm_core::SshAgentEndpoint::Auto => nyaterm_transport::SshAgentEndpoint::Auto,
        nyaterm_core::SshAgentEndpoint::Environment { variable } => {
            nyaterm_transport::SshAgentEndpoint::Environment { variable }
        }
        nyaterm_core::SshAgentEndpoint::UnixSocket { path } => {
            nyaterm_transport::SshAgentEndpoint::UnixSocket { path }
        }
        nyaterm_core::SshAgentEndpoint::Pageant => nyaterm_transport::SshAgentEndpoint::Pageant,
        nyaterm_core::SshAgentEndpoint::WindowsOpenSsh => {
            nyaterm_transport::SshAgentEndpoint::WindowsOpenSsh
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use gpui::{
        AppContext as _, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, div,
    };
    use nyaterm_core::{
        AiExecutionProfile, AppRuntime, ConnectionAuth, ConnectionType, RuntimeMode,
        SavedConnection, SftpCwdFollowMode, SftpSettings, SshAlgorithmMode,
        SshAlgorithmPreferences, SshProfile, SshTerminalType,
    };
    use nyaterm_store::StoreDomain;
    use nyaterm_transport::SshSessionProfile;

    use super::{
        SessionStartFocusTarget, SshSessionConfigBuildContext,
        build_ssh_session_config_with_context, inline_connection_password,
        load_ssh_connection_password_with_context, saved_connection_password_id,
        session_start_focus_target, stored_connection_password_id,
    };
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::{
        NyaTermApp, session::AgentPromptBroker, session::CredentialPromptBroker,
        session::HostKeyPromptBroker, session::NativeOtpProvider,
    };
    use crate::test_support::{TestConfigDir, blocking_test_store};

    struct FocusHost {
        app: Entity<NyaTermApp>,
    }

    impl Render for FocusHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let app = self.app.read(cx);
            div()
                .size_full()
                .child(div().track_focus(app.terminal.input_focus()))
                .child(div().track_focus(app.remote_desktop.focus()))
        }
    }

    fn unique_temp_dir(name: &str) -> TestConfigDir {
        TestConfigDir::new(&format!("nyaterm-desktop-{name}"))
    }

    fn test_ssh_build_context(root: &Path) -> SshSessionConfigBuildContext {
        let store = blocking_test_store(root);
        SshSessionConfigBuildContext {
            attempt: Default::default(),
            store: store.clone(),
            host_key_policy: "accept".to_string(),
            persist_known_hosts: true,
            x11_display: String::new(),
            default_encoding: "UTF-8".to_string(),
            terminal_shell_integration: true,
            keep_alive_interval_secs: 30,
            keep_alive_mode: Default::default(),
            host_key_prompts: Arc::new(HostKeyPromptBroker::default()),
            credential_prompts: Arc::new(CredentialPromptBroker::default()),
            agent_prompts: Arc::new(AgentPromptBroker::default()),
            security_keys: Default::default(),
            otp_provider: Arc::new(NativeOtpProvider::new(store)),
        }
    }

    #[test]
    fn connection_test_trust_is_read_only_for_every_protocol_and_jump_level() {
        use nyaterm_transport::{SshHostKey, SshHostKeyDecision, TelnetSessionConfig};
        let dir = unique_temp_dir("test-route-trust");
        let mut context = test_ssh_build_context(dir.path());
        context.persist_known_hosts = false;
        for (id, next) in [("jump-a", Some("jump-b")), ("jump-b", None)] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":id, "name":id, "type":"ssh", "host":id, "username":"user",
                "auth":{"mode":"none"}, "network":{"proxy_jump_id":next}
            }))
            .unwrap();
            context
                .store
                .request_mutation_fn(StoreDomain::Connections, move |store| {
                    store.save_connection(&connection)
                })
                .unwrap();
        }
        // A stored key must not be replaced, and a new host must not be inserted.
        context
            .store
            .request_mutation_fn(StoreDomain::Security, |store| {
                store.upsert_known_host("jump-a ssh-ed25519 AAAA")
            })
            .unwrap();
        let before = context
            .store
            .request_fn(StoreDomain::Security, |store| {
                store.render_known_hosts_export()
            })
            .unwrap();
        for protocol in ["ssh", "mosh", "telnet", "rdp", "vnc", "spice"] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"draft", "name":"draft", "type":protocol, "host":"destination",
                "endpoint":{"host":"destination", "port":5900},
                "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"jump-a"}
            }))
            .unwrap();
            let config = if matches!(protocol, "ssh" | "mosh") {
                context.build_config(&connection).unwrap()
            } else if protocol == "telnet" {
                let mut telnet = TelnetSessionConfig::default();
                context
                    .prepare_telnet_network(&connection, &mut telnet)
                    .unwrap();
                *telnet.proxy_jump.unwrap()
            } else {
                // Both SPICE's enabled transports and RDP/VNC use this route builder.
                context
                    .network_route_config(&connection, "destination".into(), 3389)
                    .unwrap()
                    .jump
                    .unwrap()
            };
            let mut current = Some(&config);
            while let Some(config) = current {
                let key = SshHostKey {
                    host: config.host.clone(),
                    port: config.port,
                    host_identifier: config.host.clone(),
                    key_type: "ssh-ed25519".into(),
                    key_base64: "BBBB".into(),
                    fingerprint: "test-fingerprint".into(),
                };
                assert_eq!(
                    config
                        .host_key_verifier
                        .as_ref()
                        .unwrap()
                        .verify(&key)
                        .unwrap(),
                    SshHostKeyDecision::Accept
                );
                current = config.proxy_jump.as_deref();
            }
        }
        let after = context
            .store
            .request_fn(StoreDomain::Security, |store| {
                store.render_known_hosts_export()
            })
            .unwrap();
        assert_eq!(
            serde_json::to_value(before).unwrap(),
            serde_json::to_value(after).unwrap()
        );
        // The ordinary connection path still persists trust.
        context.persist_known_hosts = true;
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({"id":"ordinary", "name":"ordinary", "type":"ssh", "host":"ordinary", "auth":{"mode":"none"}})).unwrap();
        let config = context.build_config(&connection).unwrap();
        let key = SshHostKey {
            host: "ordinary".into(),
            port: 22,
            host_identifier: "ordinary".into(),
            key_type: "ssh-ed25519".into(),
            key_base64: "BBBB".into(),
            fingerprint: "test".into(),
        };
        config.host_key_verifier.unwrap().verify(&key).unwrap();
        assert!(matches!(
            context
                .store
                .request_fn(StoreDomain::Security, |store| store.check_known_host(
                    "ordinary",
                    "ssh-ed25519",
                    "BBBB"
                ))
                .unwrap(),
            nyaterm_store::KnownHostCheck::Match
        ));
    }

    #[test]
    fn telnet_network_preparation_loads_shared_routes_and_reports_invalid_references() {
        use nyaterm_transport::TelnetSessionConfig;
        let dir = unique_temp_dir("telnet-route-preparation");
        let context = test_ssh_build_context(dir.path());
        context
            .store
            .request_fn(StoreDomain::Tunnels, |store| {
                store.replace_proxies(&[nyaterm_core::ProxyConfig {
                    id: "proxy".into(),
                    name: "Proxy".into(),
                    host: "127.0.0.1".into(),
                    port: 1080,
                    ..Default::default()
                }])
            })
            .unwrap();
        for json in [
            serde_json::json!({"id":"jump", "name":"Jump", "type":"ssh", "host":"jump.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_id":"proxy", "host_key_alias":"jump-alias"}}),
            serde_json::json!({"id":"not-ssh", "name":"Telnet", "type":"telnet", "host":"device.internal"}),
            serde_json::json!({"id":"cycle-a", "name":"A", "type":"ssh", "host":"a.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"cycle-b"}}),
            serde_json::json!({"id":"cycle-b", "name":"B", "type":"ssh", "host":"b.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"cycle-a"}}),
        ] {
            let connection: SavedConnection = serde_json::from_value(json).unwrap();
            context
                .store
                .request_fn(StoreDomain::Connections, move |store| {
                    store.save_connection(&connection)
                })
                .unwrap();
        }
        for (network, error) in [
            (
                serde_json::json!({"proxy_id":"missing"}),
                Some("was not found"),
            ),
            (
                serde_json::json!({"proxy_jump_id":"missing"}),
                Some("was not found"),
            ),
            (
                serde_json::json!({"proxy_jump_id":"not-ssh"}),
                Some("Only SSH"),
            ),
            (
                serde_json::json!({"proxy_jump_id":"cycle-a"}),
                Some("cycle"),
            ),
            (serde_json::json!({"proxy_id":"proxy"}), None),
            (
                serde_json::json!({"proxy_id":"missing", "proxy_jump_id":"jump"}),
                None,
            ),
        ] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"telnet", "name":"Telnet", "type":"telnet", "host":"device.internal", "network":network
            })).unwrap();
            let mut config = TelnetSessionConfig::default();
            let result = context.prepare_telnet_network(&connection, &mut config);
            if let Some(error) = error {
                assert!(result.unwrap_err().contains(error));
            } else {
                result.unwrap();
                if let Some(jump) = config.proxy_jump {
                    assert!(config.proxy.is_none());
                    assert_eq!(jump.host_key_alias.as_deref(), Some("jump-alias"));
                    assert!(jump.proxy.is_some());
                    assert!(jump.host_key_verifier.is_some());
                    assert!(jump.credential_provider.is_some());
                } else {
                    assert!(config.proxy.is_some());
                }
            }
        }
        context.attempt.cancel();
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({"id":"cancelled", "name":"Cancelled", "type":"telnet", "host":"device.internal"})).unwrap();
        assert!(
            context
                .prepare_telnet_network(&connection, &mut TelnetSessionConfig::default())
                .unwrap_err()
                .contains("cancelled")
        );
    }

    #[test]
    fn session_start_focus_target_matches_protocol_surface() {
        let config = |json| serde_json::from_value::<ConnectionType>(json).unwrap();

        for terminal in [
            config(serde_json::json!({"type": "ssh", "host": "host"})),
            config(serde_json::json!({"type": "local_terminal"})),
            config(serde_json::json!({"type": "telnet", "host": "host"})),
            config(serde_json::json!({"type": "serial", "port_name": "COM1"})),
        ] {
            assert_eq!(
                session_start_focus_target(&terminal),
                SessionStartFocusTarget::Terminal
            );
        }
        for remote in [
            config(serde_json::json!({"type": "rdp", "host": "host"})),
            config(serde_json::json!({"type": "vnc", "host": "host"})),
        ] {
            assert_eq!(
                session_start_focus_target(&remote),
                SessionStartFocusTarget::RemoteDesktop
            );
        }
    }

    #[test]
    fn user_started_session_focus_handoff_targets_the_requested_surface() {
        let dir = unique_temp_dir("session-start-focus");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            dir.path().to_path_buf(),
            dir.path().join("config"),
            dir.path().join("logs"),
            dir.path().join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        let host_app = app.clone();
        let (_, cx) = cx.add_window_view(move |_, _| FocusHost { app: host_app });

        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                app.focus_user_started_session_surface(
                    SessionStartFocusTarget::Terminal,
                    window,
                    cx,
                );
                // Model a menu restoring its old focus after its action returns.
                window.focus(app.remote_desktop.focus(), cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
            app.update(cx, |app, cx| {
                app.focus_user_started_session_surface(
                    SessionStartFocusTarget::RemoteDesktop,
                    window,
                    cx,
                );
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(app.read(cx).remote_desktop.focus().is_focused(window));
            let focus = app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
    }

    #[test]
    fn ssh_password_loader_uses_decrypted_inline_password() {
        let dir = unique_temp_dir("ssh-inline-password");
        let context = test_ssh_build_context(dir.path());
        let auth = ConnectionAuth {
            mode: "password".to_string(),
            password: Some("secret".to_string().into()),
            has_password: false,
            ..ConnectionAuth::default()
        };

        let password = load_ssh_connection_password_with_context(&context, &auth).unwrap();

        assert_eq!(password.as_deref(), Some("secret"));
    }

    #[test]
    fn ssh_password_loader_resolves_saved_password_id() {
        let dir = unique_temp_dir("ssh-password-id");
        let context = test_ssh_build_context(dir.path());
        let password_id = context
            .store
            .request_fn(StoreDomain::Security, |store| {
                store.save_password(nyaterm_core::SavedPassword {
                    sort_order: 0,
                    username: String::new(),
                    id: "pw-1".to_string(),
                    name: "Primary".to_string(),
                    password: Some("stored-secret".to_string().into()),
                    has_password: false,
                })
            })
            .expect("save password");
        let auth = ConnectionAuth {
            mode: "password".to_string(),
            password_id: Some(password_id),
            ..ConnectionAuth::default()
        };

        let password = load_ssh_connection_password_with_context(&context, &auth).unwrap();

        assert_eq!(password.as_deref(), Some("stored-secret"));
    }

    #[test]
    fn non_ssh_password_selection_never_treats_locked_values_as_plaintext() {
        let inline = ConnectionAuth {
            mode: "password".to_string(),
            password: Some("plain-secret".to_string().into()),
            password_id: Some("pw-inline".to_string()),
            has_password: false,
            ..ConnectionAuth::default()
        };
        assert_eq!(
            inline_connection_password(Some(&inline)).as_deref(),
            Some("plain-secret")
        );
        assert_eq!(stored_connection_password_id(Some(&inline)), None);

        let locked = ConnectionAuth {
            mode: "password".to_string(),
            password: Some("masked-or-encrypted".to_string().into()),
            password_id: Some("pw-stored".to_string()),
            has_password: true,
            ..ConnectionAuth::default()
        };
        assert_eq!(inline_connection_password(Some(&locked)), None);
        assert_eq!(
            stored_connection_password_id(Some(&locked)).as_deref(),
            Some("pw-stored")
        );
    }

    #[test]
    fn ssh_password_loader_rejects_locked_inline_password() {
        let dir = unique_temp_dir("ssh-locked-password");
        let context = test_ssh_build_context(dir.path());
        let auth = ConnectionAuth {
            mode: "password".to_string(),
            password: Some("encrypted".to_string().into()),
            has_password: true,
            ..ConnectionAuth::default()
        };

        let error = load_ssh_connection_password_with_context(&context, &auth).unwrap_err();

        assert!(error.contains("locked"));
    }

    #[test]
    fn ssh_session_config_uses_only_selected_credentials_after_reload_and_for_jump_hosts() {
        let dir = unique_temp_dir("ssh-inactive-credentials");
        let context = test_ssh_build_context(dir.path());
        context
            .store
            .request_fn(StoreDomain::Security, |store| {
                store.save_ssh_key(
                    serde_json::from_value(serde_json::json!({
                        "id":"fixture-key", "name":"Fixture key", "key":"fixture-key-data"
                    }))
                    .unwrap(),
                )
            })
            .unwrap();
        for mode in ["password", "key", "agent", "none"] {
            for locked in [false, true] {
                if mode == "password" && locked {
                    continue;
                }
                let saved: SavedConnection = serde_json::from_value(serde_json::json!({
                    "id":"jump", "name":"Jump", "type":"ssh", "host":"jump.example.test", "username":"user",
                    "auth":{"mode":mode, "password_source":"connection", "password":if locked { "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" } else { "fixture-password" }, "has_password":locked, "key_id":"fixture-key"}
                })).unwrap();
                let to_save = saved.clone();
                context
                    .store
                    .request_fn(StoreDomain::Connections, move |store| {
                        store.save_connection(&to_save)
                    })
                    .unwrap();
                // The builder must read the newly selected mode instead of stale reconnect state.
                let mut stale = saved;
                stale.auth.as_mut().unwrap().mode = "password".into();
                let config =
                    build_ssh_session_config_with_context(&stale, &mut Vec::new(), &context)
                        .unwrap();
                assert_eq!(
                    config.password.as_deref(),
                    (mode == "password").then_some("fixture-password")
                );
                assert_eq!(config.key_auth.is_some(), mode == "key");
                assert_eq!(config.agent_auth, mode == "agent");
                assert_eq!(config.allow_none_auth, mode == "none");

                let parent: SavedConnection = serde_json::from_value(serde_json::json!({
                    "id":"parent", "name":"Parent", "type":"ssh", "host":"parent.example.test", "username":"user",
                    "auth":{"mode":"none"}, "network":{"proxy_jump_id":"jump"}
                })).unwrap();
                let parent =
                    build_ssh_session_config_with_context(&parent, &mut Vec::new(), &context)
                        .unwrap();
                assert!(Arc::ptr_eq(
                    parent.security_keys.as_ref().unwrap(),
                    &context.security_keys,
                ));
                let jump = parent.proxy_jump.unwrap();
                assert!(Arc::ptr_eq(
                    jump.security_keys.as_ref().unwrap(),
                    &context.security_keys,
                ));
                assert_eq!(
                    jump.password.as_deref(),
                    (mode == "password").then_some("fixture-password")
                );
                assert_eq!(jump.key_auth.is_some(), mode == "key");
                assert_eq!(jump.agent_auth, mode == "agent");
                assert_eq!(jump.allow_none_auth, mode == "none");
            }
        }
    }

    #[test]
    fn ftp_saved_password_ids_load_connection_and_account_credentials() {
        use nyaterm_core::models::credentials::ConnectionPasswordSource;

        let connection = |auth: ConnectionAuth| SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "ftp-1".to_string(),
            name: "FTP".to_string(),
            config: ConnectionType::Ftp {
                host: "example.com".to_string(),
                port: 21,
                username: "user".to_string(),
                initial_directory: String::new(),
                local_initial_directory: String::new(),
                passive_mode: "auto".to_string(),
                ftp_filename_encoding_mode: "auto".to_string(),
                ftp_filename_encoding: "UTF-8".to_string(),
                ftp_ascii_mode: false,
                ftp_security_mode: "none".to_string(),
                ftp_tls_version: "auto".to_string(),
                connect_timeout_ms: 15_000,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(auth),
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        };

        let direct = connection(ConnectionAuth {
            mode: "password".to_string(),
            password_id: Some("connection-password".to_string()),
            password_source: Some(ConnectionPasswordSource::Connection),
            has_password: true,
            ..ConnectionAuth::default()
        });
        assert_eq!(
            saved_connection_password_id(&direct).as_deref(),
            Some("connection-password")
        );

        let account = connection(ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("account-password".to_string()),
            password_id: Some("account-password".to_string()),
            password_source: Some(ConnectionPasswordSource::Account),
            ..ConnectionAuth::default()
        });
        assert_eq!(
            saved_connection_password_id(&account).as_deref(),
            Some("account-password")
        );
    }

    #[test]
    fn login_identity_policy_is_reloaded_for_ssh_mosh_and_each_jump_host() {
        use nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy;
        let dir = unique_temp_dir("ssh-login-policy");
        let context = test_ssh_build_context(dir.path());
        let jump_policy = SshAgentAuthPolicy::Allowlist {
            fingerprints: vec![format!("SHA256:{}", "A".repeat(43))],
        };
        let target_policy = SshAgentAuthPolicy::Allowlist {
            fingerprints: vec![format!("SHA256:{}A", "B".repeat(42))],
        };
        let jump: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"jump-policy", "name":"Jump", "type":"ssh", "host":"jump.example.test", "username":"test",
            "auth":{"mode":"agent"}, "auth_agent_policy":jump_policy
        })).unwrap();
        context
            .store
            .request_fn(StoreDomain::Connections, move |store| {
                store.save_connection(&jump)
            })
            .unwrap();
        for kind in ["ssh", "mosh", "et"] {
            let saved: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"target-policy", "name":"Target", "type":kind, "host":"target.example.test", "username":"test",
                "auth":{"mode":"agent"}, "auth_agent_policy":target_policy,
                "network":{"proxy_jump_id":"jump-policy"}
            })).unwrap();
            let copy = saved.clone();
            context
                .store
                .request_fn(StoreDomain::Connections, move |store| {
                    store.save_connection(&copy)
                })
                .unwrap();
            let mut stale = saved;
            match &mut stale.config {
                ConnectionType::Ssh {
                    auth_agent_policy, ..
                }
                | ConnectionType::Et {
                    auth_agent_policy, ..
                }
                | ConnectionType::Mosh {
                    auth_agent_policy, ..
                } => *auth_agent_policy = SshAgentAuthPolicy::All,
                _ => unreachable!(),
            }
            let config =
                build_ssh_session_config_with_context(&stale, &mut Vec::new(), &context).unwrap();
            assert_eq!(config.agent_auth_policy, target_policy);
            assert!(config.agent_auth);
            let jump = config.proxy_jump.as_ref().unwrap();
            assert_eq!(jump.agent_auth_policy, jump_policy);
            assert!(jump.agent_auth);
        }
    }

    #[test]
    fn ssh_session_config_uses_context_keep_alive_interval() {
        let dir = unique_temp_dir("ssh-keepalive");
        let mut context = test_ssh_build_context(dir.path());
        context.keep_alive_interval_secs = 45;
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "conn-1".to_string(),
            name: "SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "user".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Posix,
                x11_forwarding: false,
                auth_agent_endpoint: None,
                auth_agent_policy: Default::default(),
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(ConnectionAuth {
                mode: "none".to_string(),
                ..ConnectionAuth::default()
            }),
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        };

        let config =
            build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();

        assert_eq!(config.keep_alive_interval_secs, 45);
    }

    #[test]
    fn ssh_session_config_maps_encoding_algorithms_and_sftp_settings() {
        let dir = unique_temp_dir("ssh-mapping");
        let mut context = test_ssh_build_context(dir.path());
        context.default_encoding = "GB18030".to_string();
        let mut connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "conn-1".to_string(),
            name: "SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "user".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Posix,
                x11_forwarding: false,
                auth_agent_endpoint: None,
                auth_agent_policy: Default::default(),
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(ConnectionAuth {
                mode: "none".to_string(),
                ..ConnectionAuth::default()
            }),
            recording: None,
            ssh_algorithms: Some(SshAlgorithmPreferences {
                mode: SshAlgorithmMode::Secure,
                ..Default::default()
            }),
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: SshProfile::NetworkDevice,
            terminal_type: None,
            sftp: SftpSettings {
                compatibility_mode: false,
                pipeline_depth: None,
                extra: Default::default(),
                enabled: true,
                cwd_follow_mode: SftpCwdFollowMode::RcFile,
                shell_detection_timeout_ms: 5000,
                filename_encoding: "GBK".to_string(),
            },
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        };

        let config =
            build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();

        assert_eq!(config.encoding, "GB18030");
        assert_eq!(
            config
                .ssh_algorithms
                .as_ref()
                .map(|preferences| preferences.mode),
            Some(nyaterm_transport::SshAlgorithmMode::Secure)
        );
        assert!(config.sftp.enabled);
        assert_eq!(
            config.sftp.cwd_follow_mode,
            nyaterm_transport::SftpCwdFollowMode::RcFile
        );
        assert_eq!(config.sftp.shell_detection_timeout_ms, 5000);
        assert_eq!(config.sftp.filename_encoding, "GBK");
        assert_eq!(config.profile, SshSessionProfile::NetworkDevice);
        assert_eq!(config.term, "vt100");
        assert!(!config.remote_file_browser_enabled());
        assert!(!config.remote_stats_enabled());

        connection.terminal_type = Some(SshTerminalType::Ansi);
        let explicit =
            build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();
        assert_eq!(explicit.term, "ansi");
        for profile in [SshProfile::Standard, SshProfile::NetworkDevice] {
            connection.ssh_profile = profile;
            for enabled in [false, true] {
                connection.ssh_compatibility_mode = enabled;
                let config =
                    build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context)
                        .unwrap();
                assert_eq!(config.ssh_compatibility_mode, enabled);
                assert_eq!(
                    config.remote_stats_enabled(),
                    !enabled && profile == SshProfile::Standard
                );
                assert_eq!(
                    config.remote_file_browser_enabled(),
                    profile == SshProfile::Standard
                );
            }
        }
    }
}
