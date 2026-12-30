use crate::features::NyaTermApp;
use crate::features::formatting::{non_empty_string, parse_telnet_enter_mode};
use crate::features::session::SavedConnectionStartOptions;
use crate::features::session::session_runtime::SessionStartFocusTarget;
use crate::features::session::session_runtime::start::config::credentials::{
    account_auth_error_message, ftp_login_from_auth, inline_connection_password,
    saved_connection_password_id, telnet_account_reference_id,
};
use crate::models::{FtpSessionConfig, SessionLaunchConfig};
use gpui::{Context, Window};
use nyaterm_core::terminal::connection_input::{UnclosedShellQuote, parse_shell_args};
use nyaterm_core::{AiExecutionProfile, ConnectionType, SavedConnection};
use nyaterm_i18n::t;
use nyaterm_remote_desktop::parse_rdp_backend;
use nyaterm_store::{StoreDomain, store_request};
use nyaterm_transport::{
    LocalSessionConfig, SerialSessionConfig, TelnetAutoLoginConfig, TelnetSessionConfig,
};
use std::sync::Arc;

impl NyaTermApp {
    pub(in crate::features) fn start_local_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.start_temporary_local_session(None, None, Default::default(), cx) {
            self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
        }
    }

    pub(in crate::features) fn start_temporary_local_session(
        &mut self,
        shell: Option<String>,
        cwd: Option<String>,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(mut config) = self.temporary_local_config(shell, cwd) else {
            let message = t!("dialog.shellArgsUnclosedQuote").to_string();
            self.shell.set_status(message.clone());
            self.notify_operation(
                "shell-arguments",
                nyaterm_ui::notification::NyaNotificationKind::Error,
                message,
                cx,
            );
            return false;
        };
        self.apply_desired_geometry_to_local_config(&mut config);
        self.begin_background_session_start(
            config.name.clone(),
            SessionLaunchConfig::Local(config),
            None,
            AiExecutionProfile::Posix,
            options,
            cx,
        );
        true
    }

    pub(in crate::features) fn temporary_local_config(
        &self,
        shell: Option<String>,
        cwd: Option<String>,
    ) -> Result<LocalSessionConfig, UnclosedShellQuote> {
        // A pending settings edit must never select an executable for an external request.
        let (shell_path, shell_args) = if let Some(program) = shell {
            (Some(program), Vec::new())
        } else {
            let settings = self
                .settings
                .settings_draft_snapshot()
                .map_or_else(|| self.settings.summary(), |base| &base.settings);
            (
                non_empty_string(settings.default_local_shell.clone()),
                parse_shell_args(settings.default_local_shell_args.expose_secret())?,
            )
        };
        Ok(LocalSessionConfig {
            shell_path,
            shell_args,
            working_dir: cwd.map(Into::into),
            ..Default::default()
        })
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

    pub(in crate::features::session::session_runtime::start) fn continue_saved_connection_start_with_launcher(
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
    pub(in crate::features::session::session_runtime::start) fn continue_saved_connection_start_in_app(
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
            ConnectionType::Telnet { .. }
                | ConnectionType::Ftp { .. }
                | ConnectionType::Rdp { .. }
                | ConnectionType::Vnc { .. }
                | ConnectionType::Spice { .. }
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
            let auth = connection.auth.clone().unwrap_or_default();
            let load_account = auth.uses_account_password()
                || (matches!(connection.config, ConnectionType::Telnet { .. })
                    && telnet_account_reference_id(&auth).is_some());
            let connection_name = connection.name.clone();
            self.shell
                .set_status(format!("loading saved credentials for {connection_name}"));
            self.submit_store_request(
                0,
                store_request(StoreDomain::Security, move |store| {
                    if load_account {
                        store.load_account_for_auth(&auth)
                    } else {
                        // Connection-scoped passwords are encrypted records,
                        // not saved accounts, so load them by their own id.
                        store.load_decrypted_password_by_id(&password_id)
                    }
                }),
                move |this, event, cx| {
                    if !this.session.start.request_can_start(&options) { return; }
                    let mut connection = connection;
                    let entry = match event.outcome {
                        Ok(Some(entry)) => entry,
                        Ok(None) => {
                            let message = if load_account {
                                let auth = connection.auth.clone().unwrap_or_default();
                                let username = saved_connection_username(&connection.config);
                                match auth.resolve_account_auth(&username, None) {
                                    Err(error) => account_auth_error_message(error),
                                    Ok(_) => "saved password was not found".to_string(),
                                }
                            } else {
                                "saved password was not found".to_string()
                            };
                            this.fail_start_preparation(&options, message.clone(), cx);
                            this.complete_mcp_session_open_failure(
                                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                                &message,
                            );
                            if load_account {
                                this.shell.set_status(
                                    t!(
                                        "savedConnections.startFailed",
                                        name = connection_name.as_str(),
                                        error = message.as_str()
                                    )
                                    .to_string(),
                                );
                            } else {
                                this.shell.set_status(format!(
                                    "failed to start {connection_name}: saved password was not found"
                                ));
                            }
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
                    if load_account {
                        let auth = connection.auth.clone().unwrap_or_default();
                        let username = saved_connection_username(&connection.config);
                        match auth.resolve_account_auth(&username, Some(&entry)) {
                            Ok((account_username, password)) => {
                                set_saved_connection_username(
                                    &mut connection.config,
                                    account_username,
                                );
                                if let Some(auth) = connection.auth.as_mut() {
                                    if password.is_some() {
                                        auth.password_source = Some(
                                            nyaterm_core::models::credentials::ConnectionPasswordSource::Connection,
                                        );
                                    }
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
                    }
                    // A direct password record belongs to the connection's
                    // configured username. Whitespace is part of a secret;
                    // only a truly empty record is treated as missing.
                    let Some(password) = entry.password.filter(|password| !password.is_empty()) else {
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
                        auth.password_source = Some(
                            nyaterm_core::models::credentials::ConnectionPasswordSource::Connection,
                        );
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
    pub(in crate::features::session::session_runtime::start) fn start_saved_connection_ready(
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
                let inline_password = connection
                    .auth
                    .as_ref()
                    .and_then(|auth| auth.password.clone());
                let login =
                    match ftp_login_from_auth(connection.auth.as_ref(), &username, inline_password)
                    {
                        Ok(login) => login,
                        Err(message) => {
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
                let shell_args = match parse_shell_args(&shell_args) {
                    Ok(args) => args,
                    Err(_) => {
                        let message = nyaterm_i18n::t!("dialog.shellArgsUnclosedQuote").to_string();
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
                    post_login: connection.post_login,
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
            ConnectionType::Sftp {
                initial_directory,
                local_initial_directory,
                ..
            } => {
                // The type is authoritative: force file-only, and drop any
                // inherited start command because there is no shell to type it
                // into.
                let mut options = options;
                options.ssh_runtime_mode =
                    Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp);
                options.startup_command = None;
                self.begin_background_saved_sftp_start(
                    connection,
                    options,
                    (initial_directory, local_initial_directory),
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
                disable_raw_colors,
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
                    disable_raw_colors,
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
                        config.session.backend == nyaterm_remote_desktop::RdpBackend::Builtin
                            && config.session.password.is_none()
                            && config.session.use_nla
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
                        temporary_encoding: None,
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
pub(in crate::features::session::session_runtime::start) fn session_start_focus_target(
    config: &ConnectionType,
) -> SessionStartFocusTarget {
    match config {
        ConnectionType::Rdp { .. } | ConnectionType::Vnc { .. } | ConnectionType::Spice { .. } => {
            SessionStartFocusTarget::RemoteDesktop
        }
        ConnectionType::Adb { .. }
        | ConnectionType::Et { .. }
        | ConnectionType::Mosh { .. }
        | ConnectionType::Browser { .. }
        | ConnectionType::Ssh { .. }
        // An SFTP session opens straight into its file browser, so focus lands
        // on the terminal surface that hosts the dual-pane view.
        | ConnectionType::Sftp { .. }
        | ConnectionType::LocalTerminal { .. }
        | ConnectionType::Telnet { .. }
        | ConnectionType::Serial { .. }
        | ConnectionType::Ftp { .. } => SessionStartFocusTarget::Terminal,
    }
}
pub(in crate::features::session::session_runtime::start) fn resolve_effective_connection_encoding(
    value: &str,
    app: &NyaTermApp,
) -> String {
    if value.trim().is_empty() || value.trim().eq_ignore_ascii_case("global") {
        app.settings.summary().interaction_default_encoding.clone()
    } else {
        value.trim().to_string()
    }
}
pub(in crate::features::session::session_runtime::start) fn map_telnet_auto_login_config(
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

fn saved_connection_username(config: &ConnectionType) -> String {
    match config {
        ConnectionType::Telnet { username, .. }
        | ConnectionType::Ftp { username, .. }
        | ConnectionType::Rdp { username, .. }
        | ConnectionType::Spice { username, .. }
        | ConnectionType::Vnc { username, .. } => username.clone(),
        _ => String::new(),
    }
}

fn set_saved_connection_username(config: &mut ConnectionType, account_username: String) {
    // Only protocols whose editor exposes "follow the saved account username"
    // may replace the configured login identity. RDP, VNC and SPICE keep their
    // own username and take just the saved password.
    match config {
        ConnectionType::Telnet { username, .. } | ConnectionType::Ftp { username, .. } => {
            *username = account_username
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
