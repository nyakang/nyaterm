use super::android;
use super::browser;
use super::ftp;
use super::remote_desktop;
use super::ssh;
use super::terminal;
use super::values::sftp_cwd_follow_mode_value;
use super::values::ssh_algorithm_mode_value;
use crate::models::ConnectionEditorField;
use crate::models::ConnectionEditorForwardingTab;
use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionEditorSshAlgorithmTab;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionNetwork;
use nyaterm_core::ConnectionPostLogin;
use nyaterm_core::ConnectionType;
use nyaterm_core::RdpClipboardSettings;
use nyaterm_core::RdpDisplaySettings;
use nyaterm_core::RdpReconnectSettings;
use nyaterm_core::RdpSecuritySettings;
use nyaterm_core::SavedConnection;
use nyaterm_core::SshAgentForwardingConfig;
use nyaterm_core::TelnetAutoLoginConfig;
use nyaterm_core::VncClipboardSettings;
use nyaterm_core::VncDisplaySettings;
use nyaterm_core::VncReconnectSettings;
use nyaterm_core::VncSecuritySettings;

pub(in crate::features::connections::connection_runtime) fn connection_editor_from_saved(
    connection: SavedConnection,
    connect_after_save: bool,
) -> ConnectionEditorState {
    let auth = connection.auth.clone().unwrap_or_default();
    let network = connection.network.clone().unwrap_or(ConnectionNetwork {
        proxy_id: None,
        proxy_jump_id: None,
        host_key_alias: None,
    });
    let post_login = connection
        .post_login
        .clone()
        .unwrap_or(ConnectionPostLogin {
            interpret_escapes: false,
            enabled: false,
            command: String::new(),
            delay_ms: 1000,
            interactive_enabled: false,
            steps: Vec::new(),
        });
    let sftp = connection.sftp.clone();
    let ssh_algorithms = connection.ssh_algorithms.clone().unwrap_or_default();
    let telnet_auto_login = match &connection.config {
        ConnectionType::Telnet { auto_login, .. } => auto_login.clone(),
        _ => TelnetAutoLoginConfig::default(),
    };
    let kind = ConnectionKindTab::from_connection_type(&connection.config);
    let uses_accounts = kind.uses_account_identity();
    let has_connection_secret = auth.password.is_some() || auth.has_password;
    // An account-identity protocol keeps a single account reference. An
    // explicit `account_id` wins; a legacy `password_id` that names the same
    // account is kept as-is for older records, while one naming a *different*
    // account is the leftover that made a connection reference two accounts at
    // once and is dropped here.
    let account_id = if uses_accounts {
        auth.account_id.clone().or_else(|| auth.password_id.clone())
    } else {
        None
    };
    // Saved-password-only protocols use `password_id` for both saved-account
    // and connection-scoped vault references. Select the reference that matches
    // the active credential source so stale `account_id` values neither take
    // over a direct password nor replace a valid connection-scoped record.
    let account_password_selected = if auth.password_source.is_none() && auth.has_password {
        false
    } else {
        auth.uses_account_password()
    };
    let saved_password_id = if uses_accounts {
        auth.password_id
            .clone()
            .filter(|id| account_id.as_deref() == Some(id.as_str()))
    } else if account_password_selected {
        auth.saved_account_id().map(str::to_string)
    } else {
        auth.password_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
    };
    // An explicit connection-password source with no connection secret and an
    // account reference can only be the account, whatever an older record
    // stored. A whitespace password still counts as a connection secret.
    let stale_connection_password_source = uses_accounts
        && !auth.uses_account_password()
        && !has_connection_secret
        && account_id.is_some();
    let password_source = if uses_accounts {
        if stale_connection_password_source {
            ConnectionEditorPasswordSource::Saved
        } else if !auth.uses_account_password() {
            if auth.password.is_some() || auth.has_password {
                ConnectionEditorPasswordSource::Direct
            } else {
                ConnectionEditorPasswordSource::Ask
            }
        } else if account_id.is_some() || saved_password_id.is_some() {
            ConnectionEditorPasswordSource::Saved
        } else if auth.password.is_some() || auth.has_password {
            ConnectionEditorPasswordSource::Direct
        } else {
            ConnectionEditorPasswordSource::Ask
        }
    } else if account_password_selected {
        if saved_password_id.is_some() {
            ConnectionEditorPasswordSource::Saved
        } else {
            ConnectionEditorPasswordSource::Ask
        }
    } else if auth.password.is_some() || auth.has_password {
        ConnectionEditorPasswordSource::Direct
    } else if saved_password_id.is_some() {
        ConnectionEditorPasswordSource::Saved
    } else {
        ConnectionEditorPasswordSource::Ask
    };
    let icon_auto_detect = connection.icon_auto_detect_enabled();
    let (browser_url, browser_open_mode) = match &connection.config {
        ConnectionType::Browser { url, open_mode, .. } => (url.clone(), open_mode.clone()),
        _ => (
            String::new(),
            nyaterm_core::browser::BrowserOpenMode::STORED_AUTO.to_string(),
        ),
    };
    let mut editor = ConnectionEditorState {
        et: Default::default(),
        mosh: Default::default(),
        defaults_mode: false,
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        id: Some(connection.id),
        kind,
        name: connection.name,
        description: connection.description.unwrap_or_default(),
        tags: connection.tags,
        new_tag: String::new(),
        icon: connection.icon,
        icon_auto_detect,
        group_id: connection.group_id,
        new_group_name: String::new(),
        pending_group_name: None,
        pending_group_parent_id: None,
        host: String::new(),
        port: String::new(),
        browser_url,
        browser_open_mode,
        // Restored from the connection below, when there is one.
        browser_allow_invalid_certificates: false,
        username: "root".to_string(),
        domain: String::new(),
        auth_mode: auth.mode.clone(),
        ftp_initial_directory: String::new(),
        ftp_local_initial_directory: String::new(),
        ftp_passive_mode: "auto".to_string(),
        ftp_filename_encoding_mode: "auto".to_string(),
        ftp_filename_encoding: "UTF-8".to_string(),
        ftp_ascii_mode: false,
        ftp_security_mode: "none".to_string(),
        ftp_tls_version: "auto".to_string(),
        ftp_connect_timeout_ms: "15000".to_string(),
        sftp_initial_directory: String::new(),
        sftp_local_initial_directory: String::new(),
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
        password_source,
        username_source: if uses_accounts {
            match auth.username_source {
                Some(nyaterm_core::ConnectionUsernameSource::Connection) => {
                    nyaterm_core::ConnectionUsernameSource::Connection
                }
                Some(nyaterm_core::ConnectionUsernameSource::Account) | None => {
                    if auth.account_id.is_some() || auth.password_id.is_some() {
                        nyaterm_core::ConnectionUsernameSource::Account
                    } else {
                        nyaterm_core::ConnectionUsernameSource::Connection
                    }
                }
            }
        } else {
            nyaterm_core::ConnectionUsernameSource::Connection
        },
        password_source_touched: true,
        password_source_demoted: false,
        field_errors: Default::default(),
        password_edit: crate::models::ConnectionPasswordEdit::Keep,
        account_id,
        password_id: saved_password_id,
        password: if (auth.mode == "password" || connection.config.is_ssh_backed())
            && password_source == ConnectionEditorPasswordSource::Direct
            && !auth.has_password
        {
            auth.password.clone().unwrap_or_default()
        } else {
            nyaterm_core::SecretString::default()
        },
        existing_password: (uses_accounts
            || password_source == ConnectionEditorPasswordSource::Direct)
            .then(|| auth.password.clone())
            .flatten()
            .filter(|value| !value.is_empty()),
        existing_password_locked: (uses_accounts
            || password_source == ConnectionEditorPasswordSource::Direct)
            && auth.has_password,
        key_id: auth.key_id,
        otp_id: auth.otp_id,
        auto_fill_otp: auth.auto_fill_otp,
        route: Default::default(),
        proxy_id: network.proxy_id,
        proxy_jump_id: network.proxy_jump_id,
        host_key_alias: network.host_key_alias,
        x11_forwarding: false,
        dynamic_tab_title: false,
        agent_endpoint: Default::default(),
        agent_forwarding_config: SshAgentForwardingConfig::default(),
        agent_allow_all_confirmed: false,
        agent_auth_policy: Default::default(),
        agent_picker_purpose: Default::default(),
        agent_preview: None,
        agent_preview_loading: false,
        backspace_mode: "del".to_string(),
        encoding: String::new(),
        allow_short_rsa_host_keys: connection.allow_short_rsa_host_keys,
        docker_relay_enabled: connection.extensions.docker_relay_enabled(),
        ssh_compatibility_mode: connection.ssh_compatibility_mode,
        ssh_profile: connection.ssh_profile,
        terminal_type: connection.terminal_type,
        sftp_enabled: sftp.enabled,
        sftp_compatibility_mode: sftp.compatibility_mode,
        sftp_cwd_follow_mode: sftp_cwd_follow_mode_value(sftp.cwd_follow_mode),
        sftp_shell_detection_timeout_ms: sftp.shell_detection_timeout_ms.to_string(),
        sftp_pipeline_depth: sftp.pipeline_depth,
        sftp_extra: sftp.extra.clone(),
        sftp_filename_encoding: sftp.filename_encoding,
        ssh_algorithm_mode: ssh_algorithm_mode_value(ssh_algorithms.mode),
        ssh_algorithm_kex: ssh_algorithms.kex,
        ssh_algorithm_ciphers: ssh_algorithms.ciphers,
        ssh_algorithm_macs: ssh_algorithms.macs,
        ssh_algorithm_host_keys: ssh_algorithms.host_keys,
        ssh_algorithm_tab: ConnectionEditorSshAlgorithmTab::KeyExchange,
        local_ai_execution_profile: Default::default(),
        shell_path: String::new(),
        shell_args: String::new(),
        working_dir: String::new(),
        serial_port: String::new(),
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
        telnet_auto_login_enabled: telnet_auto_login.enabled,
        telnet_auto_login_send_wake_enter: telnet_auto_login.send_wake_enter,
        telnet_keep_alive_interval_secs:
            nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS.to_string(),
        telnet_auto_login_timeout_ms: telnet_auto_login.timeout_ms.to_string(),
        telnet_auto_login_username_prompt_regex: telnet_auto_login
            .username_prompt_regex
            .unwrap_or_default(),
        telnet_auto_login_password_prompt_regex: telnet_auto_login
            .password_prompt_regex
            .unwrap_or_default(),
        telnet_auto_login_success_prompt_regex: telnet_auto_login
            .success_prompt_regex
            .unwrap_or_default(),
        telnet_auto_login_failure_prompt_regex: telnet_auto_login
            .failure_prompt_regex
            .unwrap_or_default(),
        telnet_auto_login_max_retries: telnet_auto_login.max_retries.to_string(),
        post_login_enabled: post_login.enabled || post_login.interactive_enabled,
        post_login_interactive_enabled: post_login.interactive_enabled
            || (!post_login.enabled
                && !post_login.steps.is_empty()
                && post_login.command.trim().is_empty()),
        post_login_interpret_escapes: post_login.interpret_escapes,
        post_login_command: post_login.command,
        post_login_delay_ms: post_login.delay_ms.to_string(),
        post_login_steps: post_login.steps,
        recording: connection.recording.clone(),

        forwarding_tab: ConnectionEditorForwardingTab::Agent,

        connect_after_save,
        section: crate::models::ConnectionEditorSection::Basic,
        focused_field: ConnectionEditorField::Name,
        error: None,
    };

    match connection.config {
        config @ (ConnectionType::Et { .. }
        | ConnectionType::Mosh { .. }
        | ConnectionType::Ssh { .. }
        | ConnectionType::Sftp { .. }) => ssh::restore(&mut editor, config),
        config @ (ConnectionType::LocalTerminal { .. }
        | ConnectionType::Telnet { .. }
        | ConnectionType::Serial { .. }) => terminal::restore(&mut editor, config),
        config @ (ConnectionType::Rdp { .. }
        | ConnectionType::Spice { .. }
        | ConnectionType::Vnc { .. }) => remote_desktop::restore(&mut editor, config),
        config @ ConnectionType::Adb { .. } => android::restore(&mut editor, config),
        config @ ConnectionType::Ftp { .. } => ftp::restore(&mut editor, config),
        config @ ConnectionType::Browser { .. } => browser::restore(&mut editor, config),
    }
    editor.normalize_rdp_backend_settings();
    editor
}
