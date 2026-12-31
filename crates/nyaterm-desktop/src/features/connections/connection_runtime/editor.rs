use crate::features::shell::status::ShellStatus;
use nyaterm_i18n::t;

use gpui::{Context, KeyDownEvent, PathPromptOptions, SharedString, Window};
use nyaterm_core::{
    Group, RdpClipboardSettings, RdpDisplaySettings, RdpReconnectSettings, RdpSecuritySettings,
    SavedConnection, SessionsConfig, VncClipboardSettings, VncDisplaySettings,
    VncReconnectSettings, VncSecuritySettings, uuid,
};
use nyaterm_store::{ConnectionStore, StorageError, StoreDomain};

use super::helpers::{
    ConnectionEditorToggle, ConnectionEditorValidationError, apply_session_defaults,
    build_default_session_settings, build_saved_connection_from_editor,
    connection_editor_from_saved, default_session_settings_kind_id, validate_editor_account,
};
use crate::features::NyaTermApp;
use crate::models::{
    ConnectionEditorCredentialOverlay, ConnectionEditorField, ConnectionEditorForwardingTab,
    ConnectionEditorPasswordSource, ConnectionEditorSelect, ConnectionEditorSshAlgorithmTab,
    ConnectionEditorState, ConnectionKindTab,
};

fn save_editor_connection(
    store: &ConnectionStore,
    mut persisted: SavedConnection,
    pending_group: Option<&Group>,
    password_edit: Option<crate::models::ConnectionPasswordEdit>,
) -> Result<SessionsConfig, StorageError> {
    // Read metadata in the store job so edits cannot restore stale usage or
    // ordering values captured when the editor was opened.
    let previous = store.get_connection(&persisted.id)?;
    if matches!(&persisted.config, nyaterm_core::ConnectionType::Rdp { backend, .. } if backend == "mstsc")
    {
        // Authentication is hidden and unused for an external client. Preserve
        // the stored contract verbatim, including locked and future auth modes.
        if let Some(previous) = previous.as_ref() {
            persisted.auth = previous.auth.clone();
        }
    }
    if password_edit == Some(crate::models::ConnectionPasswordEdit::Keep)
        && let Some(auth) = persisted.auth.as_mut()
        && (auth.mode == "password" || persisted.config.is_ssh_backed())
    {
        // Locking discards plaintext in the UI. Keep the latest stored secret,
        // including its ciphertext marker, rather than serializing the empty input.
        let original = previous.as_ref().and_then(|entry| entry.auth.as_ref());
        auth.password = original.and_then(|auth| auth.password.clone());
        auth.has_password = original.is_some_and(|auth| auth.has_password);
    }
    persisted.tree_order = previous
        .as_ref()
        .filter(|old| old.group_id == persisted.group_id)
        .and_then(|old| old.tree_order);
    persisted.sort_order = if let Some(previous) = previous.as_ref()
        && previous.group_id == persisted.group_id
    {
        previous.sort_order
    } else {
        store
            .list_connections()?
            .iter()
            .filter(|connection| connection.group_id == persisted.group_id)
            .map(|connection| connection.sort_order)
            .max()
            .map_or(0, |order| order.saturating_add(1))
    };
    if let Some(previous) = previous {
        persisted.last_used_at_ms = previous.last_used_at_ms;
        persisted.extensions = previous.extensions;
        persisted.asset = previous.asset;
    }
    if let Some(group) = pending_group {
        store.save_group_and_connection(group, &persisted)?;
    } else {
        store.save_connection(&persisted)?;
    }
    store.load_sessions()
}

#[cfg(test)]
mod tests;

impl NyaTermApp {
    pub(super) fn connection_editor_validation_message(
        &self,
        error: &ConnectionEditorValidationError,
    ) -> String {
        use nyaterm_transport::{SshAlgorithmListKind, SshAlgorithmValidationError};

        let algorithm_kind = |kind: SshAlgorithmListKind| match kind {
            SshAlgorithmListKind::KeyExchange => t!("dialog.algorithmKex"),
            SshAlgorithmListKind::Cipher => t!("dialog.algorithmCiphers"),
            SshAlgorithmListKind::Mac => t!("dialog.algorithmMacs"),
            SshAlgorithmListKind::HostKey => t!("dialog.algorithmHostKeys"),
        };
        match error {
            ConnectionEditorValidationError::EtInvalid(reason)
            | ConnectionEditorValidationError::MoshInvalid(reason) => (*reason).into(),
            ConnectionEditorValidationError::MissingAccount => {
                t!("passwordManager.missingAccount").into()
            }
            ConnectionEditorValidationError::AndroidSettings(error) => {
                crate::features::android::labels::screen_validation_message(*error)
            }
            ConnectionEditorValidationError::AndroidUnsupported => {
                t!("android.unsupportedSettings").into()
            }
            ConnectionEditorValidationError::AndroidDeviceRequired => {
                t!("android.errors.deviceRequired").into()
            }
            ConnectionEditorValidationError::AndroidHostInvalid => {
                t!("android.errors.hostInvalid").into()
            }
            ConnectionEditorValidationError::AndroidDirectoryNul => {
                t!("android.errors.directoryNul").into()
            }
            ConnectionEditorValidationError::AndroidDirectoryInvalid => {
                t!("android.errors.directoryInvalid").into()
            }
            ConnectionEditorValidationError::HostRequired => t!("dialog.hostRequired").into(),
            // The core error already reads as a user-facing sentence such as
            // "scheme `javascript` is not allowed; only http and https ...".
            ConnectionEditorValidationError::BrowserUrl(reason) => reason.clone(),
            ConnectionEditorValidationError::SpiceInvalid(reason) => {
                let key = format!("spice.validation.{reason}");
                t!(&key).to_string()
            }
            ConnectionEditorValidationError::PortInvalid => t!("dialog.portInvalid").into(),
            ConnectionEditorValidationError::TelnetKeepAliveIntervalInvalid => {
                t!("dialog.telnetKeepAliveIntervalInvalid").into()
            }
            ConnectionEditorValidationError::UsernameRequired => {
                t!("dialog.usernameRequired").into()
            }
            ConnectionEditorValidationError::ShellPathRequired => {
                t!("dialog.shellPathRequired").into()
            }
            ConnectionEditorValidationError::SerialPortRequired => {
                t!("dialog.serialPortRequired").into()
            }
            ConnectionEditorValidationError::BaudRateInvalid => {
                t!("dialog.baudRateInvalid", min = "1", max = "4000000").into()
            }
            ConnectionEditorValidationError::RdpWindowsAuthenticationRequired => {
                t!("dialog.rdpWindowsAuthenticationRequired").into()
            }
            ConnectionEditorValidationError::RdpRelayUnsupported => {
                t!("dialog.rdpActiveXRelayUnsupported").into()
            }
            ConnectionEditorValidationError::RouteRequired => {
                t!("network.routeRequired").to_string()
            }
            ConnectionEditorValidationError::RdpMstscRelayUnsupported => {
                t!("dialog.rdpMstscRelayUnsupported").into()
            }
            ConnectionEditorValidationError::RdpMstscHostInvalid => {
                t!("dialog.rdpMstscHostInvalid").into()
            }
            ConnectionEditorValidationError::RdpDisplayWidthInvalid => {
                t!("dialog.rdpDisplayWidthInvalid").into()
            }
            ConnectionEditorValidationError::RdpDisplayHeightInvalid => {
                t!("dialog.rdpDisplayHeightInvalid").into()
            }
            ConnectionEditorValidationError::RdpReconnectAttemptsInvalid => {
                t!("dialog.rdpReconnectAttemptsInvalid").into()
            }
            ConnectionEditorValidationError::VncReconnectAttemptsInvalid => {
                "VNC reconnect attempts must be between 0 and 20".to_string()
            }
            ConnectionEditorValidationError::VncUsernameTooLong => {
                t!("dialog.vncUsernameTooLong").into()
            }
            ConnectionEditorValidationError::VncPasswordTooLong => {
                t!("dialog.vncPasswordTooLong").into()
            }
            ConnectionEditorValidationError::PostLoginCommandRequired => {
                t!("dialog.postLoginCommandRequired").into()
            }
            ConnectionEditorValidationError::PostLoginRulesInvalid => {
                t!("dialog.postLoginRulesInvalid").into()
            }
            ConnectionEditorValidationError::PostLoginDelayInvalid => {
                t!("dialog.postLoginDelayInvalid", min = "0", max = "60000").into()
            }
            ConnectionEditorValidationError::SftpShellDetectionTimeoutInvalid => t!(
                "dialog.sftpShellDetectionTimeoutInvalid",
                min = "100",
                max = "60000"
            )
            .into(),
            ConnectionEditorValidationError::FtpAuthModeUnsupported => {
                t!("dialog.ftpAuthModeUnsupported").into()
            }
            ConnectionEditorValidationError::FtpPassiveModeInvalid => {
                t!("dialog.ftpPassiveModeInvalid").into()
            }
            ConnectionEditorValidationError::FtpFilenameEncodingInvalid => {
                t!("dialog.ftpFilenameEncodingInvalid").into()
            }
            ConnectionEditorValidationError::FtpSecurityModeInvalid => {
                t!("dialog.ftpSecurityModeInvalid").into()
            }
            ConnectionEditorValidationError::FtpTlsVersionInvalid => {
                t!("dialog.ftpTlsVersionInvalid").into()
            }
            ConnectionEditorValidationError::FtpConnectTimeoutInvalid => t!(
                "dialog.ftpConnectTimeoutInvalid",
                min = "1000",
                max = "120000"
            )
            .into(),
            ConnectionEditorValidationError::SshAgentAuthPolicy => {
                t!("dialog.sshAgentAuthPolicyInvalid").into()
            }
            ConnectionEditorValidationError::SshAgentEndpoint(error)
            | ConnectionEditorValidationError::SshAgentForwarding { error, .. } => match error {
                nyaterm_core::SshAgentEndpointValidationError::Empty => {
                    t!("dialog.sshAgentEndpointEmpty").into()
                }
                nyaterm_core::SshAgentEndpointValidationError::Invalid => {
                    t!("dialog.sshAgentEndpointInvalid").into()
                }
                nyaterm_core::SshAgentEndpointValidationError::TooLong => {
                    t!("dialog.sshAgentEndpointTooLong").into()
                }
                nyaterm_core::SshAgentEndpointValidationError::DuplicateEndpoint => {
                    t!("dialog.sshAgentEndpointDuplicate").into()
                }
                nyaterm_core::SshAgentEndpointValidationError::TooManyEndpoints
                | nyaterm_core::SshAgentEndpointValidationError::TooManyIdentities
                | nyaterm_core::SshAgentEndpointValidationError::InvalidFingerprint
                | nyaterm_core::SshAgentEndpointValidationError::DuplicateFingerprint => {
                    t!("dialog.sshAgentEndpointInvalid").into()
                }
            },
            ConnectionEditorValidationError::SshAlgorithms(
                SshAlgorithmValidationError::EmptyList { kind },
            ) => t!(
                "dialog.algorithmListRequired",
                category = algorithm_kind(*kind)
            )
            .into(),
            ConnectionEditorValidationError::SshAlgorithms(
                SshAlgorithmValidationError::Unsupported { kind, algorithm },
            ) => t!(
                "dialog.algorithmUnsupportedError",
                algorithm = algorithm,
                category = algorithm_kind(*kind)
            )
            .into(),
        }
    }

    /// The baseline draft behind every new connection and the default
    /// session settings editor.
    fn new_connection_editor_state(
        &mut self,
        parent_group_id: Option<String>,
        connect_after_save: bool,
    ) -> ConnectionEditorState {
        ConnectionEditorState {
            et: Default::default(),
            mosh: Default::default(),
            defaults_mode: false,
            android_usb: false,
            android_mtp: false,
            android_unsupported: false,
            android_screen: Default::default(),
            id: None,
            kind: ConnectionKindTab::Ssh,
            name: String::new(),
            description: String::new(),
            tags: Vec::new(),
            new_tag: String::new(),
            icon: None,
            // A new connection has no icon yet, so let the first successful
            // SSH session fill one in.
            icon_auto_detect: true,
            group_id: parent_group_id.filter(|value| !value.trim().is_empty()),
            new_group_name: String::new(),
            browser_url: String::new(),
            browser_open_mode: nyaterm_core::browser::BrowserOpenMode::STORED_AUTO.to_string(),
            browser_allow_invalid_certificates: false,
            pending_group_name: None,
            pending_group_parent_id: None,
            host: String::new(),
            port: "22".to_string(),
            username: "root".to_string(),
            domain: String::new(),
            auth_mode: "password".to_string(),
            ftp_initial_directory: String::new(),
            ftp_local_initial_directory: String::new(),
            ftp_passive_mode: "auto".to_string(),
            ftp_filename_encoding_mode: "auto".to_string(),
            ftp_filename_encoding: "UTF-8".to_string(),
            ftp_ascii_mode: false,
            ftp_security_mode: "none".to_string(),
            ftp_tls_version: "auto".to_string(),
            ftp_connect_timeout_ms: "15000".to_string(),
            rdp_backend: "builtin".to_string(),
            rdp_security: RdpSecuritySettings::default(),
            rdp_display: RdpDisplaySettings::default(),
            rdp_clipboard: RdpClipboardSettings::default(),
            rdp_redirection: nyaterm_core::RdpRedirectionSettings::default(),
            rdp_reconnect: RdpReconnectSettings::default(),
            rdp_swap_control_command: false,

            vnc_security: VncSecuritySettings::default(),
            vnc_display: VncDisplaySettings::default(),
            vnc_clipboard: VncClipboardSettings::default(),
            vnc_reconnect: VncReconnectSettings::default(),
            vnc_shared: true,
            vnc_view_only: false,
            spice: Default::default(),
            password_source: ConnectionEditorPasswordSource::Ask,
            password_id: None,
            account_id: None,
            username_source: nyaterm_core::ConnectionUsernameSource::Connection,
            password_source_touched: false,
            password_source_demoted: false,
            password_edit: crate::models::ConnectionPasswordEdit::Keep,
            field_errors: Default::default(),
            password: nyaterm_core::SecretString::default(),
            existing_password: None,
            existing_password_locked: false,
            key_id: None,
            otp_id: None,
            auto_fill_otp: false,
            proxy_id: None,
            proxy_jump_id: None,
            route: Default::default(),
            host_key_alias: None,
            x11_forwarding: false,
            dynamic_tab_title: false,
            agent_endpoint: Default::default(),
            agent_forwarding_config: nyaterm_core::SshAgentForwardingConfig::default(),
            agent_allow_all_confirmed: false,
            agent_forwarding_endpoint_index: 0,
            agent_auth_policy: Default::default(),
            agent_picker_purpose: Default::default(),
            agent_preview: None,
            agent_preview_loading: false,
            backspace_mode: "del".to_string(),
            encoding: String::new(),
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp_enabled: true,
            sftp_compatibility_mode: false,
            sftp_initial_directory: String::new(),
            sftp_local_initial_directory: String::new(),
            sftp_cwd_follow_mode: "shell_integration".to_string(),
            sftp_shell_detection_timeout_ms: "3000".to_string(),
            sftp_pipeline_depth: None,
            sftp_extra: Default::default(),
            sftp_filename_encoding: String::new(),
            ssh_algorithm_mode: "compatible".to_string(),
            ssh_algorithm_kex: Vec::new(),
            ssh_algorithm_ciphers: Vec::new(),
            ssh_algorithm_macs: Vec::new(),
            ssh_algorithm_host_keys: Vec::new(),
            ssh_algorithm_tab: ConnectionEditorSshAlgorithmTab::KeyExchange,
            local_ai_execution_profile: Default::default(),
            shell_path: String::new(),
            shell_args: String::new(),
            working_dir: String::new(),
            serial_port: self
                .connection_state
                .serial_ports()
                .iter()
                .find(|port| !self.serial_port_in_use(&port.port_name))
                .map(|port| port.port_name.clone())
                .unwrap_or_default(),
            baud_rate: "115200".to_string(),
            serial_prompt_port: false,
            serial_prompt_baud_rate: false,
            data_bits: "8".to_string(),
            parity: "none".to_string(),
            flow_control: Default::default(),
            stop_bits: "1".to_string(),
            disable_raw_colors: false,
            raw_tcp_cli: false,
            telnet_enter_mode: "cr".to_string(),
            local_echo: false,
            local_line_edit: false,
            force_character_at_a_time: false,
            send_naws: true,
            send_sga: true,
            telnet_auto_login_enabled: true,
            telnet_auto_login_send_wake_enter: true,
            telnet_keep_alive_interval_secs:
                nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS
                    .to_string(),
            telnet_auto_login_timeout_ms: "60000".to_string(),
            telnet_auto_login_username_prompt_regex: String::new(),
            telnet_auto_login_password_prompt_regex: String::new(),
            telnet_auto_login_success_prompt_regex: String::new(),
            telnet_auto_login_failure_prompt_regex: String::new(),
            telnet_auto_login_max_retries: "0".to_string(),
            post_login_enabled: false,
            post_login_interactive_enabled: false,
            post_login_interpret_escapes: false,
            post_login_command: String::new(),
            post_login_delay_ms: "1000".to_string(),
            post_login_steps: Vec::new(),
            recording: None,

            forwarding_tab: ConnectionEditorForwardingTab::Agent,

            connect_after_save,
            section: crate::models::ConnectionEditorSection::Basic,
            focused_field: ConnectionEditorField::Name,
            error: None,
        }
    }

    /// Resolve whether saving the editor should start the connection.
    ///
    /// Explicit entry points (for example the command palette's "create and
    /// connect") still win, and editing an existing connection never opens it
    /// just because the preference is on.
    pub(in crate::features) fn connection_editor_connect_after_save(
        &self,
        connection_id: Option<&str>,
        requested: bool,
    ) -> bool {
        requested
            || (connection_id.is_none() && self.settings.summary().open_new_connection_after_save)
    }

    pub(super) fn new_preferred_connection_editor_state(
        &mut self,
        parent_group_id: Option<String>,
        connect_after_save: bool,
        cx: &gpui::App,
    ) -> ConnectionEditorState {
        let kind = ConnectionKindTab::editor_types(
            &self.settings.summary().connection_type_layout,
            false,
            &[],
        )
        .first()
        .copied()
        .unwrap_or(ConnectionKindTab::Ssh);
        let base = self.new_connection_editor_state(parent_group_id, connect_after_save);
        let mut editor =
            crate::features::connections::state::ConnectionFeatureState::prepare_editor_kind(
                base, kind,
            );
        self.apply_default_session_settings(&mut editor, cx);
        editor
    }

    pub(in crate::features) fn open_connection_editor(
        &mut self,
        connection_id: Option<String>,
        parent_group_id: Option<String>,
        connect_after_save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_connection_auth_catalog(cx);
        let connect_after_save =
            self.connection_editor_connect_after_save(connection_id.as_deref(), connect_after_save);
        let editor = if let Some(connection_id) = connection_id {
            let Some(connection) = self
                .connection_state
                .connections()
                .iter()
                .find(|connection| connection.id == connection_id)
                .cloned()
            else {
                self.shell
                    .set_status(t!("dialog.connectionNotFound").to_string());
                cx.notify();
                return;
            };
            connection_editor_from_saved(connection, connect_after_save)
        } else {
            self.new_preferred_connection_editor_state(parent_group_id, connect_after_save, cx)
        };

        let android = editor.kind == ConnectionKindTab::Adb;
        let mtp = editor.android_mtp;
        if editor.kind == ConnectionKindTab::Serial {
            self.request_connection_serial_ports_refresh(cx);
        }
        self.connection_state.begin_editor(editor);
        if android {
            if mtp {
                self.discover_mtp_devices(cx);
            } else {
                self.prepare_android_editor_tracker(cx);
            }
        }
        self.reconcile_open_editor_password_source();
        if self.security_secrets_locked() {
            self.connection_state.clear_editor_secrets(cx);
        }
        // Fields mirror the draft, so they are rebuilt with it.
        self.connection_state.build_editor_fields(cx);
        self.shell
            .set_status(t!("dialog.connectionEditorOpened").to_string());
        if !self.open_connection_editor_window(cx) {
            // Land on the name and select it, so an edit can start by typing.
            match self
                .connection_state
                .editor_fields()
                .get(&ConnectionEditorField::Name)
                .cloned()
            {
                Some(field) => {
                    window.focus(&field.read(cx).focus_handle(), cx);
                    field.update(cx, |field, cx| field.select_all(window, cx));
                }
                None => {
                    let editor_focus = self.connection_state.editor_focus_handle();
                    window.focus(&editor_focus, cx);
                }
            }
        }
        cx.notify();
    }

    /// Open the editor with basic information already filled in.
    ///
    /// This exists for callers that know the target already (the host scan's
    /// "create connection" cells). It derives the draft exactly like "new
    /// connection" — kind preparation, stored default session settings, then the
    /// user's save/save-and-connect behaviour — and only overwrites the identity
    /// and addressing fields afterwards, so nothing else about a new connection
    /// changes.
    pub(in crate::features) fn open_connection_editor_prefilled(
        &mut self,
        seed: crate::models::ConnectionEditorSeed,
        cx: &mut Context<Self>,
    ) {
        self.refresh_connection_auth_catalog(cx);
        let connect_after_save = self.connection_editor_connect_after_save(None, false);
        let base = self.new_connection_editor_state(None, connect_after_save);
        let mut editor =
            crate::features::connections::state::ConnectionFeatureState::prepare_editor_kind(
                base, seed.kind,
            );
        self.apply_default_session_settings(&mut editor, cx);

        editor.kind = seed.kind;
        if let Some(host) = seed.host {
            editor.host = host;
        }
        if let Some(url) = seed.url {
            editor.browser_url = url;
        }
        if let Some(port) = seed.port {
            editor.port = port.to_string();
        }
        if let Some(name) = seed.name {
            editor.name = name;
        }

        let android = editor.kind == ConnectionKindTab::Adb;
        let mtp = editor.android_mtp;
        if editor.kind == ConnectionKindTab::Serial {
            self.request_connection_serial_ports_refresh(cx);
        }
        self.connection_state.begin_editor(editor);
        if android {
            if mtp {
                self.discover_mtp_devices(cx);
            } else {
                self.prepare_android_editor_tracker(cx);
            }
        }
        self.reconcile_open_editor_password_source();
        if self.security_secrets_locked() {
            self.connection_state.clear_editor_secrets(cx);
        }
        self.connection_state.build_editor_fields(cx);
        self.shell
            .set_status(t!("dialog.connectionEditorOpened").to_string());
        self.open_connection_editor_window(cx);
        cx.notify();
    }

    pub(in crate::features) fn close_connection_editor(&mut self, cx: &mut Context<Self>) {
        if self.connection_state.editor_save_in_flight() {
            return;
        }
        self.connection_state.close_editor();
        self.connection_state.clear_editor_fields();
        // The tab was what kept discovery (and our adb server) alive.
        self.sync_android_discovery(cx);
        self.shell
            .set_status(t!("dialog.connectionEditorClosed").to_string());
        cx.notify();
    }

    /// "文件 > 默认会话设置": the new-connection surface minus the basic-info
    /// tab. Saved parameters seed every future new connection.
    pub(in crate::features) fn open_default_session_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_connection_auth_catalog(cx);
        let mut editor = self.new_connection_editor_state(None, false);
        editor.defaults_mode = true;
        self.apply_default_session_settings(&mut editor, cx);
        editor.section = crate::models::ConnectionEditorSection::for_kind(editor.kind, true)
            .first()
            .copied()
            .unwrap_or(crate::models::ConnectionEditorSection::Network);
        editor.focused_field = ConnectionEditorField::Port;

        let android = editor.kind == ConnectionKindTab::Adb;
        let mtp = editor.android_mtp;
        self.connection_state.begin_editor(editor);
        if android {
            if mtp {
                self.discover_mtp_devices(cx);
            } else {
                self.prepare_android_editor_tracker(cx);
            }
        }
        self.connection_state.build_editor_fields(cx);
        if !self.open_connection_editor_window(cx) {
            let editor_focus = self.connection_state.editor_focus_handle();
            window.focus(&editor_focus, cx);
        }
        cx.notify();
    }

    /// The stored default session settings for a connection kind, if any.
    fn stored_default_session_settings(
        &self,
        kind: ConnectionKindTab,
        cx: &gpui::App,
    ) -> Option<SavedConnection> {
        let state = self.process_state.read(cx);
        let stored = state.snapshot().default_session_settings.as_ref()?;
        let entry = stored.get(default_session_settings_kind_id(kind))?;
        serde_json::from_value(entry.clone()).ok()
    }

    /// Seed a fresh new-connection draft with the stored defaults. Basic info
    /// (identity, addressing, credentials) is intentionally untouched.
    fn apply_default_session_settings(
        &mut self,
        editor: &mut ConnectionEditorState,
        cx: &gpui::App,
    ) {
        let Some(stored) = self.stored_default_session_settings(editor.kind, cx) else {
            let state = self.process_state.read(cx);
            if let Some(catalog) = &state.snapshot().default_session_settings
                && (!catalog.is_object()
                    || catalog
                        .get(default_session_settings_kind_id(editor.kind))
                        .is_some())
            {
                editor.error = Some(t!("dialog.defaultSessionSettingsUnsupported").to_string());
            }
            return;
        };
        let defaults = connection_editor_from_saved(stored, false);
        apply_session_defaults(&defaults, editor);
    }

    fn save_default_session_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection_state.editor_save_in_flight() {
            return;
        }
        let drafts = self.connection_state.modified_default_drafts();
        if drafts.is_empty() {
            self.close_connection_editor(cx);
            return;
        }
        let mut values = Vec::with_capacity(drafts.len());
        for editor in drafts {
            let built = match build_default_session_settings(&editor).and_then(|built| {
                validate_editor_account(&editor, self.security.passwords()).map(|()| built)
            }) {
                Ok(built) => built,
                Err(error) => {
                    self.set_connection_editor_kind(editor.kind, cx);
                    let message = self.connection_editor_validation_message(&error);
                    let location = error.location(&editor);
                    self.reveal_connection_editor_validation(location, message, window, cx);
                    return;
                }
            };
            if editor.agent_forwarding_config.enabled
                && matches!(
                    editor.agent_forwarding_config.policy,
                    nyaterm_core::SshAgentForwardingPolicy::All
                )
                && !editor.agent_allow_all_confirmed
            {
                self.set_connection_editor_kind(editor.kind, cx);
                self.ensure_editor_agent_consent(&editor, window, cx);
                return;
            }
            match serde_json::to_value(built) {
                Ok(value) => values.push((
                    default_session_settings_kind_id(editor.kind).to_string(),
                    value,
                )),
                Err(error) => {
                    self.set_connection_editor_error(
                        t!("dialog.connectionSaveFailed", error = error).to_string(),
                        cx,
                    );
                    return;
                }
            }
        }
        let Some(save_generation) = self.connection_state.begin_editor_save() else {
            return;
        };
        let saved_status = t!("dialog.defaultSessionSettingsSaved").to_string();
        self.shell.set_operation(ShellStatus::SavingDefaults);
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.save_default_session_settings_batch(&values)
            }),
            move |this, event, cx| match event.outcome {
                Ok(()) => {
                    if this
                        .connection_state
                        .finish_editor_save_request(save_generation)
                    {
                        this.close_connection_editor(cx);
                        this.shell.set_status(saved_status);
                        cx.notify();
                    }
                }
                Err(error) => {
                    if !this
                        .connection_state
                        .finish_editor_save_request(save_generation)
                    {
                        return;
                    }
                    let message = t!("dialog.connectionSaveFailed", error = error).to_string();
                    this.set_connection_editor_error(message, cx);
                }
            },
            cx,
        );
        if !submitted {
            self.connection_state
                .finish_editor_save_request(save_generation);
        }
        cx.notify();
    }

    pub(in crate::features) fn set_connection_icon_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_icon_picker_open(open) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_agent_identity_picker_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.connection_state.set_editor_agent_picker_purpose(
                crate::models::connections::AgentIdentityPickerPurpose::Forwarding,
            );
        }
        if self
            .connection_state
            .set_editor_agent_identity_picker_open(open)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn open_connection_editor_auth_identity_picker(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.set_editor_agent_picker_purpose(
            crate::models::connections::AgentIdentityPickerPurpose::Authentication,
        );
        self.connection_state
            .set_editor_agent_identity_picker_open(true);
        self.refresh_connection_editor_agent_preview(cx);
        cx.notify();
    }

    pub(in crate::features) fn set_connection_editor_agent_auth_restricted(
        &mut self,
        restricted: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_agent_auth_restricted(restricted)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_credential_overlay(
        &mut self,
        overlay: Option<ConnectionEditorCredentialOverlay>,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_credential_overlay(overlay) {
            self.refresh_connection_auth_catalog(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_baud_popover_open(
        &mut self,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_baud_popover_open(open) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_baud_rate(
        &mut self,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.connection_state
            .set_editor_field_text(ConnectionEditorField::BaudRate, value.clone());
        self.connection_state
            .reset_editor_field(ConnectionEditorField::BaudRate, &value, cx);
        // Choosing a rate is an explicit decision, so the deferred option and
        // the rate cannot both be in effect.
        self.connection_state
            .set_editor_serial_prompt_baud_rate(false);
        self.connection_state.set_editor_baud_popover_open(false);
        cx.notify();
    }

    /// Defer the baud rate to the moment a serial session connects.
    pub(in crate::features) fn set_connection_editor_baud_prompt(
        &mut self,
        ask: bool,
        cx: &mut Context<Self>,
    ) {
        self.connection_state
            .set_editor_serial_prompt_baud_rate(ask);
        // Picking from the popover always closes it, even when the answer was
        // already the current one.
        self.connection_state.set_editor_baud_popover_open(false);
        cx.notify();
    }

    pub(in crate::features) fn toggle_connection_group_select(&mut self, cx: &mut Context<Self>) {
        self.connection_state.toggle_editor_group_select();
        cx.notify();
    }

    pub(in crate::features) fn close_connection_group_select(&mut self, cx: &mut Context<Self>) {
        self.connection_state.close_editor_group_select();
        cx.notify();
    }

    pub(in crate::features) fn set_connection_group_select_trigger_bounds(
        &mut self,
        bounds: gpui::Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_group_select_trigger_bounds(bounds)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn add_connection_editor_tag(&mut self, cx: &mut Context<Self>) {
        if self.connection_state.add_editor_tag(cx) {
            self.connection_state
                .reset_editor_field(ConnectionEditorField::NewTag, "", cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn remove_connection_editor_tag(
        &mut self,
        tag: &str,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.remove_editor_tag(tag, cx) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_icon(
        &mut self,
        icon: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.set_editor_icon(icon);
        cx.notify();
    }

    pub(in crate::features) fn set_connection_editor_icon_auto_detect(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_icon_auto_detect(enabled) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_select_value(
        &mut self,
        select: ConnectionEditorSelect,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            select,
            ConnectionEditorSelect::Authentication
                | ConnectionEditorSelect::SavedPassword
                | ConnectionEditorSelect::Account
                | ConnectionEditorSelect::SshKey
                | ConnectionEditorSelect::Otp
        ) {
            self.connection_state.hide_editor_secrets(cx);
        }
        let account_selection = select == ConnectionEditorSelect::Account
            || (select == ConnectionEditorSelect::SavedPassword
                && self
                    .connection_state
                    .active_editor_draft()
                    .is_some_and(|editor| editor.kind.uses_account_identity()));
        let previous_account = account_selection.then(|| {
            let id = self
                .connection_state
                .active_editor_draft()
                .and_then(|editor| editor.account_id.clone());
            let username = id.as_ref().and_then(|id| {
                self.security
                    .passwords()
                    .iter()
                    .find(|entry| entry.id == *id)
                    .map(|entry| entry.username.clone())
            });
            (id, username)
        });
        self.connection_state
            .set_editor_select_value(select, value.map(ToOwned::to_owned));
        if let Some((previous_id, previous_username)) = previous_account {
            let selected = value.and_then(|id| {
                self.security
                    .passwords()
                    .iter()
                    .find(|entry| entry.id == id)
                    .cloned()
            });
            self.connection_state.apply_editor_account_selection(
                previous_id.as_deref(),
                previous_username.as_deref(),
                selected.as_ref(),
                cx,
            );
        }

        if matches!(
            select,
            ConnectionEditorSelect::Account | ConnectionEditorSelect::SavedPassword
        ) {
            let id = self
                .connection_state
                .active_editor_draft()
                .and_then(|draft| draft.password_account_id().map(str::to_owned));
            let source = if let Some(id) = id {
                match self
                    .security
                    .passwords()
                    .iter()
                    .find(|entry| entry.id == id)
                {
                    Some(entry) if !entry.has_password => ConnectionEditorPasswordSource::Ask,
                    _ => ConnectionEditorPasswordSource::Saved,
                }
            } else {
                ConnectionEditorPasswordSource::Direct
            };
            self.connection_state.set_editor_password_source(source);
            self.connection_state.sync_editor_password_input(cx);
        }

        cx.notify();
    }

    pub(in crate::features) fn use_connection_editor_username(&mut self, cx: &mut Context<Self>) {
        let username = self.editor_bound_account().and_then(|account| {
            let username = account.username.trim();
            (!username.is_empty()).then(|| username.to_string())
        });
        self.connection_state
            .use_connection_username(username.as_deref(), cx);
        cx.notify();
    }

    pub(in crate::features) fn follow_connection_editor_account_username(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.follow_account_username();
        cx.notify();
    }

    pub(in crate::features) fn editor_account_username_if_following(
        &self,
        id: &str,
    ) -> Option<String> {
        let editor = self.connection_state.active_editor_draft()?;
        if !editor.kind.uses_account_identity() {
            return None;
        }
        if editor.account_id.as_deref() != Some(id)
            || editor.username_source != nyaterm_core::ConnectionUsernameSource::Account
        {
            return None;
        }
        let username = self
            .security
            .passwords()
            .iter()
            .find(|entry| entry.id == id)?
            .username
            .trim();
        (!username.is_empty()).then(|| username.to_string())
    }

    pub(in crate::features) fn adopt_released_account_username(
        &mut self,
        username: &str,
        cx: &mut Context<Self>,
    ) {
        self.connection_state
            .use_connection_username(Some(username), cx);
        cx.notify();
    }

    pub(in crate::features) fn reconcile_open_editor_password_source(&mut self) {
        let Some(editor) = self.connection_state.active_editor_draft() else {
            return;
        };
        if editor.password_source != ConnectionEditorPasswordSource::Saved {
            return;
        }
        let id = if editor.kind.uses_account_identity() {
            editor.account_id.clone()
        } else {
            editor.password_id.clone()
        };
        let account = id.as_ref().and_then(|id| {
            self.security
                .passwords()
                .iter()
                .find(|entry| entry.id == *id)
        });
        if let Some(account) = account {
            self.connection_state
                .demote_saved_password_if_unavailable(account.has_password);
        }
    }

    fn editor_bound_account(&self) -> Option<nyaterm_core::SavedPassword> {
        let id = self
            .connection_state
            .active_editor_draft()?
            .account_id
            .clone()?;
        self.security
            .passwords()
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    }

    pub(in crate::features) fn set_connection_editor_ssh_algorithm_tab(
        &mut self,
        tab: ConnectionEditorSshAlgorithmTab,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_ssh_algorithm_tab(tab) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_ssh_algorithm_enabled(
        &mut self,
        tab: ConnectionEditorSshAlgorithmTab,
        id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_ssh_algorithm_enabled(tab, id, enabled)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn move_connection_editor_ssh_algorithm(
        &mut self,
        tab: ConnectionEditorSshAlgorithmTab,
        id: &str,
        direction: i8,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .move_editor_ssh_algorithm(tab, id, direction)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn add_connection_editor_agent_endpoint(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.add_editor_agent_endpoint() {
            self.connection_state
                .rebuild_editor_forwarding_endpoint_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn remove_connection_editor_agent_endpoint(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.remove_editor_agent_endpoint(index) {
            self.connection_state
                .rebuild_editor_forwarding_endpoint_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn select_connection_editor_agent_endpoint(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.select_editor_agent_endpoint(index) {
            self.connection_state.sync_editor_fields_from_draft(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_agent_endpoint_type(
        &mut self,
        index: usize,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_agent_endpoint_type(index, value)
        {
            self.connection_state
                .rebuild_editor_forwarding_endpoint_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_agent_endpoint_field(
        &mut self,
        index: usize,
        field: ConnectionEditorField,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_agent_endpoint_field(index, field, text)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn move_connection_editor_agent_endpoint(
        &mut self,
        index: usize,
        direction: i8,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .move_editor_agent_endpoint(index, direction)
        {
            // The fields are keyed by index, so a reorder must rebuild them
            // rather than rely on the render-time draft mirror.
            self.connection_state
                .rebuild_editor_forwarding_endpoint_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_connection_editor_agent_allowlist_fingerprint(
        &mut self,
        fingerprint: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .toggle_editor_agent_allowlist_fingerprint(fingerprint)
        {
            cx.notify();
        }
    }

    /// Take an edit from a field widget into the draft.
    pub(in crate::features) fn apply_connection_editor_field_text(
        &mut self,
        field: ConnectionEditorField,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.set_editor_field_text(field, text);
        cx.notify();
    }

    pub(in crate::features) fn commit_connection_editor_new_group(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let required_message = t!("dialog.groupNameRequired").to_string();
        if self
            .connection_state
            .commit_editor_new_group(required_message)
        {
            // The draft's copy is cleared by the commit; the box the name was
            // typed into holds its own buffer and has to be told.
            self.connection_state
                .reset_editor_field(ConnectionEditorField::NewGroupName, "", cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_kind(
        &mut self,
        kind: ConnectionKindTab,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.editor_save_in_flight() {
            return;
        }
        let draft = self.connection_state.active_editor_draft();
        if let Some(current) = draft
            .as_ref()
            .filter(|draft| draft.defaults_mode || draft.id.is_none())
        {
            if current.kind == kind {
                return;
            }
            self.connection_state.remember_editor_kind();
            let restored = self.connection_state.take_editor_kind(kind);
            let mut next = restored.unwrap_or_else(|| {
                let mut next = self.new_connection_editor_state(current.group_id.clone(), current.connect_after_save);
                next.defaults_mode = current.defaults_mode;
                next = crate::features::connections::state::ConnectionFeatureState::prepare_editor_kind(next, kind);
                self.apply_default_session_settings(&mut next, cx);
                if !current.defaults_mode {
                    next.inherit_new_connection_identity(current);
                }
                self.connection_state.register_default_kind_baseline(&next);
                next
            });
            next.section =
                crate::models::ConnectionEditorSection::initial_for_kind(kind, next.defaults_mode);
            // A serial draft may be titled after its device; that title belongs
            // to the device, not to the kind the user switched to.
            if current.kind == ConnectionKindTab::Serial && kind != ConnectionKindTab::Serial {
                crate::features::connections::state::drop_device_name(
                    &mut next,
                    &current.serial_port,
                    &current.baud_rate,
                );
            }
            // The first device in the list counts as picked, so the serial tab
            // opens with a title instead of an empty name box. A draft that was
            // built before the device list arrived gets that device now.
            if kind == ConnectionKindTab::Serial {
                if next.serial_port.trim().is_empty() && !next.defaults_mode && next.id.is_none() {
                    next.serial_port = self
                        .connection_state
                        .serial_ports()
                        .iter()
                        .find(|port| !self.serial_port_in_use(&port.port_name))
                        .map(|port| port.port_name.clone())
                        .unwrap_or_default();
                }
                crate::features::connections::state::adopt_serial_device_name(&mut next);
            }
            self.connection_state.replace_editor_kind(next);
            self.connection_state.hide_editor_secrets(cx);
            self.dismiss_connection_editor_menus(cx);
            self.connection_state.sync_editor_fields_from_draft(cx);
        }
        if draft
            .as_ref()
            .is_none_or(|draft| !draft.defaults_mode && draft.id.is_some())
            && self.connection_state.set_editor_kind(kind)
        {
            self.connection_state.hide_editor_secrets(cx);
            self.connection_state
                .select_editor_section(crate::models::ConnectionEditorSection::Basic);
            self.dismiss_connection_editor_menus(cx);
            // Switching kind rewrites the default port on the draft; the box has
            // to be told, or it keeps showing the other protocol's.
            self.connection_state.sync_editor_fields_from_draft(cx);
            let kind_label = match kind {
                ConnectionKindTab::Ssh => "SSH",
                ConnectionKindTab::Et => "ET",
                ConnectionKindTab::Mosh => "Mosh",
                ConnectionKindTab::Local => &t!("dialog.localTerminal"),
                ConnectionKindTab::Telnet => "Telnet",
                ConnectionKindTab::Serial => &t!("dialog.serial"),
                ConnectionKindTab::Rdp => "RDP",
                ConnectionKindTab::Vnc => "VNC",
                ConnectionKindTab::Spice => "SPICE",
                ConnectionKindTab::Adb => "Android",
                ConnectionKindTab::Ftp => "FTP",
                ConnectionKindTab::Sftp => "SFTP",
                ConnectionKindTab::Browser => "Browser",
            };
            self.shell
                .set_status(t!("dialog.connectionTypeChanged", "type" => kind_label));
        }
        if kind == ConnectionKindTab::Adb {
            self.prepare_android_editor_tracker(cx);
        } else {
            // Leaving the Android tab releases the device list's adb server.
            self.sync_android_discovery(cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn prompt_connection_editor_shell_path(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("dialog.selectShellExecutable").to_string(),
            )),
        };
        let cancelled_status = t!("dialog.shellPathSelectionCancelled").to_string();
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status(t!("dialog.selectingShellExecutable").to_string());
        cx.spawn(async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = selected {
                    let path = path.display().to_string();
                    this.connection_state.apply_editor_shell_path(path.clone());
                    this.connection_state.reset_editor_field(
                        ConnectionEditorField::ShellPath,
                        &path,
                        cx,
                    );
                    this.shell
                        .set_status(t!("dialog.shellPathSelected", path = path).to_string());
                } else {
                    this.shell.set_status(cancelled_status);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn prompt_connection_editor_working_dir(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("dialog.selectWorkingDirectory").to_string(),
            )),
        };
        let cancelled_status = t!("dialog.workingDirectorySelectionCancelled").to_string();
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status(t!("dialog.selectingWorkingDirectory").to_string());
        cx.spawn(async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = selected {
                    let path = path.display().to_string();
                    this.connection_state.apply_editor_working_dir(path.clone());
                    this.connection_state.reset_editor_field(
                        ConnectionEditorField::WorkingDir,
                        &path,
                        cx,
                    );
                    this.shell
                        .set_status(t!("dialog.workingDirectorySelected", path = path).to_string());
                } else {
                    this.shell.set_status(cancelled_status);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn prompt_connection_editor_custom_drive_path(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("dialog.rdpCustomDrivePickPrompt").to_string(),
            )),
        };
        let cancelled_status = t!("dialog.rdpCustomDriveSelectionCancelled").to_string();
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status(t!("dialog.rdpCustomDriveSelecting").to_string());
        cx.spawn(async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = selected {
                    let path = path.display().to_string();
                    this.connection_state
                        .apply_editor_custom_drive_path(path.clone());
                    this.connection_state.reset_editor_field(
                        ConnectionEditorField::RdpCustomDrivePath,
                        &path,
                        cx,
                    );
                    this.shell
                        .set_status(t!("dialog.rdpCustomDriveSelected", path = path).to_string());
                } else {
                    this.shell.set_status(cancelled_status);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn toggle_connection_editor_flag(
        &mut self,
        flag: ConnectionEditorToggle,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.toggle_editor_flag(flag);
        self.connection_state
            .sync_telnet_keep_alive_field_disabled(cx);
        if flag == ConnectionEditorToggle::PostLogin {
            self.connection_state.ensure_editor_post_login_fields(cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn apply_connection_editor_rdp_display_preset(
        &mut self,
        preset: nyaterm_core::models::connection::RdpDisplayPreset,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .apply_editor_rdp_display_preset(preset)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_post_login_interactive(
        &mut self,
        interactive: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .set_editor_post_login_interactive(interactive)
        {
            self.connection_state.ensure_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn add_connection_editor_post_login_step(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.add_editor_post_login_step() {
            self.connection_state.ensure_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn move_connection_editor_post_login_step(
        &mut self,
        index: usize,
        direction: i8,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .move_editor_post_login_step(index, direction)
        {
            self.connection_state.rebuild_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn remove_connection_editor_post_login_step(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.remove_editor_post_login_step(index) {
            self.connection_state.rebuild_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn add_connection_editor_post_login_candidate(
        &mut self,
        step_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .add_editor_post_login_candidate(step_index)
        {
            self.connection_state.ensure_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn move_connection_editor_post_login_candidate(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        direction: i8,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.move_editor_post_login_candidate(
            step_index,
            candidate_index,
            direction,
        ) {
            self.connection_state.rebuild_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn remove_connection_editor_post_login_candidate(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .remove_editor_post_login_candidate(step_index, candidate_index)
        {
            self.connection_state.rebuild_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_connection_editor_post_login_optional(
        &mut self,
        step_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .toggle_editor_post_login_optional(step_index)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_post_login_candidate_mode(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        mode: nyaterm_core::PostLoginMatchMode,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_post_login_candidate_mode(
            step_index,
            candidate_index,
            mode,
        ) {
            self.connection_state.ensure_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_post_login_credential(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_post_login_credential(
            step_index,
            candidate_index,
            value,
        ) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_post_login_send_kind(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        kind: &str,
        cx: &mut Context<Self>,
    ) {
        let preferred_account = self
            .connection_state
            .active_editor_draft()
            .and_then(|draft| draft.account_id.or(draft.password_id));
        let password_candidates = self
            .security
            .credentials()
            .iter()
            .flat_map(|entry| entry.prompt_candidates(self.security.passwords()))
            .filter(|entry| entry.enabled && entry.has_password)
            .collect::<Vec<_>>();
        let default_password = preferred_account
            .as_deref()
            .and_then(|preferred| {
                password_candidates
                    .iter()
                    .find(|entry| entry.account_id.as_deref() == Some(preferred))
            })
            .or_else(|| password_candidates.first())
            .map(|entry| (entry.id.clone(), entry.account_id.clone()));
        let preferred_otp = self
            .connection_state
            .active_editor_draft()
            .and_then(|draft| draft.otp_id);
        let otp_entries = self
            .security
            .otp_entries()
            .iter()
            .filter(|entry| entry.has_secret)
            .collect::<Vec<_>>();
        let default_otp = preferred_otp
            .as_deref()
            .and_then(|preferred| otp_entries.iter().find(|entry| entry.id == preferred))
            .or_else(|| otp_entries.first())
            .map(|entry| entry.id.clone());

        if self.connection_state.set_editor_post_login_send_kind(
            step_index,
            candidate_index,
            kind,
            default_password,
            default_otp,
        ) {
            self.connection_state.ensure_editor_post_login_fields(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_connection_editor_post_login_append_enter(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .toggle_editor_post_login_append_enter(step_index, candidate_index)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_connection_editor_post_login_interpret_escapes(
        &mut self,
        step_index: usize,
        candidate_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .toggle_editor_post_login_interpret_escapes(step_index, candidate_index)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn normalize_connection_editor_post_login_field(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .connection_state
            .normalize_editor_post_login_field(key, cx)
        {
            cx.notify();
        }
    }

    pub(in crate::features) fn apply_connection_editor_post_login_field(
        &mut self,
        key: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.set_editor_post_login_field(key, text) {
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_section(
        &mut self,
        section: crate::models::ConnectionEditorSection,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.select_editor_section(section) {
            self.connection_state.hide_editor_secrets(cx);
            self.dismiss_connection_editor_menus(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn set_connection_editor_forwarding_tab(
        &mut self,
        x11: bool,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.select_editor_forwarding_tab(x11);
        cx.notify();
    }

    pub(in crate::features) fn handle_connection_editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.alt || keystroke.modifiers.function {
            return false;
        }

        match keystroke.key.as_str() {
            "escape" => {
                if self.connection_state.editor_agent_identity_picker_is_open() {
                    self.set_connection_editor_agent_identity_picker_open(false, cx);
                    self.connection_state
                        .editor_focus_handle()
                        .focus(window, cx);
                    return true;
                }
                if let Some(overlay) = self.connection_state.editor_credential_overlay() {
                    self.connection_state.set_editor_credential_overlay(None);
                    self.refresh_connection_auth_catalog(cx);
                    let select = match overlay {
                        ConnectionEditorCredentialOverlay::Passwords => {
                            ConnectionEditorSelect::SavedPassword
                        }
                        ConnectionEditorCredentialOverlay::Keys => ConnectionEditorSelect::SshKey,
                    };
                    self.focus_connection_editor_select(select, window, cx);
                    cx.notify();
                    return true;
                }
                if self.connection_state.editor_baud_popover_is_open() {
                    self.connection_state.set_editor_baud_popover_open(false);
                    cx.notify();
                    return true;
                }
                if self.connection_state.editor_icon_picker_is_open() {
                    self.connection_state.close_editor_icon_picker();
                    cx.notify();
                    return true;
                }
                if self.connection_state.editor_group_select_is_open() {
                    self.connection_state.close_editor_group_select();
                    cx.notify();
                    return true;
                }
                self.close_connection_editor(cx);
                return true;
            }
            "enter" => {
                if self.connection_state.editor_credential_overlay().is_some()
                    || self.connection_state.editor_agent_identity_picker_is_open()
                {
                    return true;
                }
                if let Some(input) = self
                    .connection_state
                    .editor_fields()
                    .get(&ConnectionEditorField::PostLoginCommand)
                    .cloned()
                    .filter(|input| input.read(cx).component_focus_handle(cx).is_focused(window))
                    && (input.update(cx, |input, cx| input.is_composing(window, cx))
                        || (!keystroke.modifiers.platform && !keystroke.modifiers.control))
                {
                    // The script editor owns newlines and IME confirmation;
                    // only the explicit save shortcut may submit this field.
                    return false;
                }
                if !keystroke.modifiers.platform
                    && !keystroke.modifiers.control
                    && self.connection_state.editor_tag_field_is_focused(cx)
                {
                    self.add_connection_editor_tag(cx);
                    return true;
                }
                if !keystroke.modifiers.platform
                    && !keystroke.modifiers.control
                    && self.connection_state.editor_description_is_focused()
                {
                    self.connection_state.insert_editor_description_newline();
                    cx.notify();
                    return true;
                }
                if self.connection_state.editor_new_group_field_is_focused(cx) {
                    self.commit_connection_editor_new_group(cx);
                    return true;
                }
                let input_focused = self
                    .connection_state
                    .editor_fields()
                    .values()
                    .any(|field| field.read(cx).component_focus_handle(cx).is_focused(window))
                    || self
                        .connection_state
                        .editor_number_fields()
                        .values()
                        .any(|field| field.read(cx).component_focus_handle(cx).is_focused(window));
                if input_focused
                    || self
                        .connection_state
                        .editor_focus_handle()
                        .is_focused(window)
                {
                    self.save_connection_editor(window, cx);
                    return true;
                }
                return false;
            }
            "tab" if !keystroke.modifiers.platform && !keystroke.modifiers.control => {
                if keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                return true;
            }
            _ => {}
        }

        false
    }

    pub(super) fn reveal_connection_editor_validation(
        &mut self,
        location: super::validation::ConnectionEditorValidationLocation,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::models::ConnectionEditorFocusTarget;
        self.set_connection_editor_section(location.section, cx);
        self.connection_state
            .set_editor_validation_location(location, message);
        let token = self.connection_state.editor_token();
        let app = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = app.update(cx, |this, cx| {
                    if this.connection_state.editor_token() != token
                        || !this
                            .connection_state
                            .active_editor_draft()
                            .is_some_and(|editor| editor.section == location.section)
                    {
                        return;
                    }
                    let focus = match location.target {
                        ConnectionEditorFocusTarget::Field(field) => this
                            .connection_state
                            .editor_fields()
                            .get(&field)
                            .map(|input| input.read(cx).component_focus_handle(cx))
                            .or_else(|| {
                                this.connection_state
                                    .editor_number_fields()
                                    .get(&field)
                                    .map(|input| input.read(cx).component_focus_handle(cx))
                            }),
                        ConnectionEditorFocusTarget::Select(select) => {
                            this.focus_connection_editor_select(select, window, cx);
                            None
                        }
                        ConnectionEditorFocusTarget::ForwardingEndpoint { index, field } => this
                            .connection_state
                            .editor_forwarding_endpoint_fields()
                            .get(&(index, field))
                            .map(|input| input.read(cx).component_focus_handle(cx)),
                        ConnectionEditorFocusTarget::Heading => {
                            Some(this.connection_state.editor_section_focus())
                        }
                    };
                    if let Some(focus) = focus {
                        window.focus(&focus, cx);
                    }
                    this.connection_state
                        .editor_anchor(location.target)
                        .scroll_to(window, cx);
                    cx.notify();
                });
            });
        });
    }

    fn ensure_editor_agent_consent(
        &mut self,
        editor: &ConnectionEditorState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if editor.agent_forwarding_config.enabled
            && matches!(
                editor.agent_forwarding_config.policy,
                nyaterm_core::SshAgentForwardingPolicy::All
            )
            && !editor.agent_allow_all_confirmed
        {
            self.open_confirm_dialog(
                (
                    t!("dialog.sshAgentAllowAllConfirmTitle").to_string(),
                    t!("dialog.sshAgentAllowAllConfirmMessage").to_string(),
                    t!("dialog.sshAgentAllowAllConfirmAction").to_string(),
                    true,
                    |this: &mut NyaTermApp, window, cx| {
                        this.connection_state.confirm_editor_agent_allow_all();
                        this.save_connection_editor(window, cx);
                        true
                    },
                ),
                window,
                cx,
            );
            return false;
        }
        true
    }

    pub(in crate::features) fn save_connection_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut editor) = self.connection_state.active_editor_draft() else {
            return;
        };
        if self.connection_state.editor_save_in_flight() {
            return;
        }
        if editor.defaults_mode {
            self.save_default_session_settings(window, cx);
            return;
        }
        if !self.ensure_editor_agent_consent(&editor, window, cx) {
            return;
        }
        let pending_group = editor.pending_group_name.as_ref().map(|name| Group {
            id: uuid(),
            name: name.clone(),
            parent_id: editor.pending_group_parent_id.clone(),
            tree_order: None,
            sort_order: self.connection_state.groups().len() as i32,
            created_at_ms: None,
            updated_at_ms: None,
        });
        if let Some(group) = pending_group.as_ref() {
            editor.group_id = Some(group.id.clone());
        }

        let built = match build_saved_connection_from_editor(&editor).and_then(|built| {
            validate_editor_account(&editor, self.security.passwords()).map(|()| built)
        }) {
            Ok(connection) => connection,
            Err(error) => {
                let message = self.connection_editor_validation_message(&error);
                let location = error.location(&editor);
                self.reveal_connection_editor_validation(location, message, window, cx);
                cx.notify();
                return;
            }
        };

        let Some(save_generation) = self.connection_state.begin_editor_save() else {
            return;
        };
        let origin_window = window.window_handle();
        let saved_id = built.id.clone();
        let mut persisted = built.clone();
        let password_edit = (editor.password_source == ConnectionEditorPasswordSource::Direct)
            .then_some(editor.password_edit);
        let account_id = (!editor.uses_mstsc_rdp())
            .then(|| {
                built
                    .auth
                    .as_ref()
                    .and_then(|auth| auth.saved_account_id())
                    .map(str::to_owned)
            })
            .flatten();
        let account_password = built
            .auth
            .as_ref()
            .is_some_and(|auth| auth.mode == "password" && auth.uses_account_password());
        let inspect_password =
            !self.settings.summary().has_master_password || self.security.secrets_unlocked();
        let follow_account_username =
            editor.username_source == nyaterm_core::ConnectionUsernameSource::Account;
        let ssh_username_required =
            editor.kind == ConnectionKindTab::Ssh && editor.username.trim().is_empty();
        let missing_account = t!("passwordManager.missingAccount").to_string();
        let missing_password = t!("authForm.accountPasswordMissing").to_string();
        let invalid_password = t!("authForm.accountPasswordUnreadable").to_string();
        let missing_username = t!("dialog.usernameRequired").to_string();
        let connect_after_save = editor.connect_after_save;
        self.shell.set_operation(ShellStatus::SavingConnection);
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Connections, move |store| {
                if let Some(id) = account_id.as_deref() {
                    let Some(account) = store.load_password_by_id(id)? else {
                        return Ok(Err((ConnectionEditorField::Username, missing_account)));
                    };
                    if ssh_username_required
                        && (!follow_account_username || account.username.trim().is_empty())
                    {
                        return Ok(Err((ConnectionEditorField::Username, missing_username)));
                    }
                    if account_password
                        && !account.has_password
                        && let Some(auth) = persisted.auth.as_mut()
                        && auth.account_id.is_some()
                    {
                        auth.password_source = Some(
                            nyaterm_core::models::credentials::ConnectionPasswordSource::Connection,
                        );
                    }
                    if account_password && account.has_password && inspect_password {
                        match store.load_decrypted_password_by_id(id) {
                            Ok(Some(entry))
                                if entry
                                    .password
                                    .as_deref()
                                    .is_some_and(|value| !value.is_empty()) => {}
                            Ok(_) => {
                                return Ok(Err((
                                    ConnectionEditorField::Password,
                                    missing_password,
                                )));
                            }
                            Err(_) => {
                                return Ok(Err((
                                    ConnectionEditorField::Password,
                                    invalid_password,
                                )));
                            }
                        }
                    }
                }
                save_editor_connection(store, persisted, pending_group.as_ref(), password_edit)
                    .map(Ok)
            }),
            move |this, event, cx| match event.outcome {
                Ok(Err((_field, message))) => {
                    if this
                        .connection_state
                        .finish_editor_save_request(save_generation)
                    {
                        let app = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = origin_window.update(cx, |_, window, cx| {
                                let _ = app.update(cx, |this, cx| {
                                    if this.connection_state.editor_token() != Some(save_generation)
                                    {
                                        return;
                                    }
                                    let select =
                                        if this.connection_state.active_editor_draft().is_some_and(
                                            |editor| editor.kind.uses_account_identity(),
                                        ) {
                                            ConnectionEditorSelect::Account
                                        } else {
                                            ConnectionEditorSelect::SavedPassword
                                        };
                                    this.reveal_connection_editor_validation(
                                        super::validation::ConnectionEditorValidationLocation {
                                            section: crate::models::ConnectionEditorSection::Basic,
                                            target:
                                                crate::models::ConnectionEditorFocusTarget::Select(
                                                    select,
                                                ),
                                            algorithm_tab: None,
                                        },
                                        message,
                                        window,
                                        cx,
                                    );
                                });
                            });
                        });
                        cx.notify();
                    }
                }
                Ok(Ok(sessions)) => {
                    let saved = sessions
                        .connections
                        .iter()
                        .find(|connection| connection.id == saved_id)
                        .cloned();
                    this.apply_loaded_sessions(sessions, cx);
                    if !this
                        .connection_state
                        .finish_editor_save_request(save_generation)
                    {
                        cx.notify();
                        return;
                    }
                    let Some(saved) = saved else {
                        this.set_connection_editor_error(
                            "saved connection was not returned by storage".to_string(),
                            cx,
                        );
                        return;
                    };
                    this.connection_state
                        .finish_editor_save(saved.id.clone(), saved.group_id.clone());
                    this.shell
                        .set_status(t!("dialog.connectionSaved").to_string());
                    if connect_after_save {
                        this.continue_saved_connection_start(saved, Default::default(), cx);
                    } else {
                        cx.notify();
                    }
                }
                Err(error) => {
                    if !this
                        .connection_state
                        .finish_editor_save_request(save_generation)
                    {
                        return;
                    }
                    let message = t!("dialog.connectionSaveFailed", error = error).to_string();
                    this.set_connection_editor_error(message, cx);
                }
            },
            cx,
        );
        if !submitted {
            self.connection_state
                .finish_editor_save_request(save_generation);
        }
        cx.notify();
    }
}
