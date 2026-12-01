use gpui::Context;
use nyaterm_core::models::connection::validation::{
    self, AccountSelection, ConnectionValidationError,
};
use nyaterm_core::{
    AiExecutionProfile, ConnectionAuth, ConnectionNetwork, ConnectionPostLogin, ConnectionType,
    RdpClipboardSettings, RdpDisplaySettings, RdpReconnectSettings, RdpSecuritySettings,
    SavedConnection, SftpCwdFollowMode, SftpSettings, SshAgentEndpointValidationError,
    SshAgentForwardingConfig, SshAlgorithmMode, SshAlgorithmPreferences, TelnetAutoLoginConfig,
    VncClipboardSettings, VncDisplaySettings, VncReconnectSettings, VncSecuritySettings, uuid,
    validate_ssh_agent_endpoint, validate_ssh_agent_forwarding_config,
};
use nyaterm_store::{StoreDomain, store_request};

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::models::{
    ConnectionEditorField, ConnectionEditorForwardingTab, ConnectionEditorPasswordSource,
    ConnectionEditorSshAlgorithmTab, ConnectionEditorState, ConnectionKindTab,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConnectionEditorValidationError {
    HostRequired,
    EtInvalid(&'static str),
    MoshInvalid(&'static str),
    SpiceInvalid(&'static str),
    AndroidSettings(nyaterm_core::models::android::AndroidScreenValidationError),
    /// A browser start address that is empty or uses a disallowed scheme.
    BrowserUrl(String),
    AndroidDeviceRequired,
    AndroidUnsupported,
    AndroidHostInvalid,
    AndroidDirectoryInvalid,
    PortInvalid,
    TelnetKeepAliveIntervalInvalid,
    UsernameRequired,
    MissingAccount,
    ShellPathRequired,
    SerialPortRequired,
    BaudRateInvalid,
    RdpDisplayWidthInvalid,
    RdpDisplayHeightInvalid,
    RdpReconnectAttemptsInvalid,
    RdpWindowsAuthenticationRequired,
    RdpRelayUnsupported,
    RdpMstscRelayUnsupported,
    RdpMstscHostInvalid,
    VncReconnectAttemptsInvalid,
    VncPasswordTooLong,
    VncUsernameTooLong,
    PostLoginCommandRequired,
    PostLoginDelayInvalid,
    SftpShellDetectionTimeoutInvalid,
    FtpAuthModeUnsupported,
    FtpPassiveModeInvalid,
    FtpFilenameEncodingInvalid,
    FtpSecurityModeInvalid,
    FtpTlsVersionInvalid,
    FtpConnectTimeoutInvalid,
    SshAgentEndpoint(SshAgentEndpointValidationError),
    SshAgentAuthPolicy,
    SshAgentForwarding {
        error: SshAgentEndpointValidationError,
        endpoint_index: Option<usize>,
    },
    SshAlgorithms(nyaterm_transport::SshAlgorithmValidationError),
}

impl From<ConnectionValidationError> for ConnectionEditorValidationError {
    fn from(error: ConnectionValidationError) -> Self {
        match error {
            ConnectionValidationError::PortInvalid => Self::PortInvalid,
            ConnectionValidationError::MissingAccount => Self::MissingAccount,
            ConnectionValidationError::UsernameRequired => Self::UsernameRequired,
            ConnectionValidationError::BaudRateInvalid => Self::BaudRateInvalid,
            ConnectionValidationError::RdpDisplayWidthInvalid => Self::RdpDisplayWidthInvalid,
            ConnectionValidationError::RdpDisplayHeightInvalid => Self::RdpDisplayHeightInvalid,
            ConnectionValidationError::RdpReconnectAttemptsInvalid => {
                Self::RdpReconnectAttemptsInvalid
            }
            ConnectionValidationError::RdpRelayUnsupported => Self::RdpRelayUnsupported,
            ConnectionValidationError::RdpWindowsAuthenticationRequired => {
                Self::RdpWindowsAuthenticationRequired
            }
            ConnectionValidationError::VncUsernameTooLong => Self::VncUsernameTooLong,
            ConnectionValidationError::VncReconnectAttemptsInvalid => {
                Self::VncReconnectAttemptsInvalid
            }
            ConnectionValidationError::VncPasswordTooLong => Self::VncPasswordTooLong,
            ConnectionValidationError::PostLoginCommandRequired => Self::PostLoginCommandRequired,
            ConnectionValidationError::PostLoginDelayInvalid => Self::PostLoginDelayInvalid,
            ConnectionValidationError::SftpShellDetectionTimeoutInvalid => {
                Self::SftpShellDetectionTimeoutInvalid
            }
        }
    }
}

pub(super) fn validate_editor_account(
    editor: &ConnectionEditorState,
    accounts: &[nyaterm_core::SavedPassword],
) -> Result<(), ConnectionEditorValidationError> {
    if editor.uses_mstsc_rdp() {
        return Ok(());
    }
    let identity = matches!(
        editor.kind,
        ConnectionKindTab::Et
            | ConnectionKindTab::Mosh
            | ConnectionKindTab::Ssh
            | ConnectionKindTab::Telnet
    );
    let password_active = editor.auth_mode == "password"
        && !(editor.kind == ConnectionKindTab::Vnc && editor.vnc_security.mode == "none");
    let id = if identity {
        editor.account_id.as_deref()
    } else if password_active {
        editor.password_id.as_deref()
    } else {
        None
    };
    validation::validate_account_selection(
        AccountSelection {
            reference: id,
            require_saved_password: password_active
                && editor.password_source == ConnectionEditorPasswordSource::Saved,
            username: &editor.username,
            username_source: editor.username_source,
            uses_account_identity: identity,
            ssh: editor.kind.is_ssh_backed(),
        },
        accounts,
    )
    .map_err(Into::into)
}

pub(super) fn connection_editor_from_saved(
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
            enabled: false,
            command: String::new(),
            delay_ms: 1000,
        });
    let sftp = connection.sftp.clone();
    let ssh_algorithms = connection.ssh_algorithms.clone().unwrap_or_default();
    let telnet_auto_login = match &connection.config {
        ConnectionType::Telnet { auto_login, .. } => auto_login.clone(),
        _ => TelnetAutoLoginConfig::default(),
    };
    let uses_accounts = matches!(
        connection.config,
        ConnectionType::Et { .. }
            | ConnectionType::Mosh { .. }
            | ConnectionType::Ssh { .. }
            | ConnectionType::Telnet { .. }
            | ConnectionType::Ftp { .. }
    );
    let password_source = if uses_accounts && !auth.uses_account_password()
        || !uses_accounts && (auth.password.is_some() || auth.has_password)
    {
        if auth.password.is_some() || auth.has_password {
            ConnectionEditorPasswordSource::Direct
        } else {
            ConnectionEditorPasswordSource::Ask
        }
    } else if (uses_accounts && auth.account_id.is_some()) || auth.password_id.is_some() {
        ConnectionEditorPasswordSource::Saved
    } else if auth.password.is_some() || auth.has_password {
        ConnectionEditorPasswordSource::Direct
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
        kind: ConnectionKindTab::from_connection_type(&connection.config),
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
        rdp_backend: "builtin".to_string(),
        rdp_security: RdpSecuritySettings::default(),
        rdp_display: RdpDisplaySettings::default(),
        rdp_clipboard: RdpClipboardSettings::default(),
        rdp_redirection: nyaterm_core::RdpRedirectionSettings::default(),
        rdp_reconnect: RdpReconnectSettings::default(),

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
        account_id: if uses_accounts {
            auth.account_id.clone().or_else(|| auth.password_id.clone())
        } else {
            auth.account_id.clone()
        },
        password_id: auth.password_id,
        password: if (auth.mode == "password" || connection.config.is_ssh_backed())
            && password_source == ConnectionEditorPasswordSource::Direct
            && !auth.has_password
        {
            auth.password.clone().unwrap_or_default()
        } else {
            nyaterm_core::SecretString::default()
        },
        existing_password: auth.password.filter(|value| !value.is_empty()),
        existing_password_locked: auth.has_password,
        key_id: auth.key_id,
        otp_id: auth.otp_id,
        auto_fill_otp: auth.auto_fill_otp,
        proxy_id: network.proxy_id,
        proxy_jump_id: network.proxy_jump_id,
        host_key_alias: network.host_key_alias,
        x11_forwarding: false,
        dynamic_tab_title: false,
        agent_endpoint: Default::default(),
        agent_forwarding_config: SshAgentForwardingConfig::default(),
        agent_allow_all_confirmed: false,
        agent_forwarding_endpoint_index: 0,
        agent_auth_policy: Default::default(),
        agent_picker_purpose: Default::default(),
        agent_preview: None,
        agent_preview_loading: false,
        backspace_mode: "del".to_string(),
        encoding: String::new(),
        allow_short_rsa_host_keys: connection.allow_short_rsa_host_keys,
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
        post_login_enabled: post_login.enabled,
        post_login_command: post_login.command,
        post_login_delay_ms: post_login.delay_ms.to_string(),
        recording: connection.recording.clone(),

        forwarding_tab: ConnectionEditorForwardingTab::Agent,

        connect_after_save,
        section: crate::models::ConnectionEditorSection::Basic,
        focused_field: ConnectionEditorField::Name,
        error: None,
    };

    match connection.config {
        // Browser fields are read before the literal above: a URL has no
        // counterpart among the generic host/port fields. The identity is the
        // page's login rather than a transport user, and it is stored, so it
        // must be restored here — the generic default is `root`, which is what
        // made a saved console reopen with the wrong account.
        ConnectionType::Browser {
            username,
            allow_invalid_certificates,
            ..
        } => {
            editor.username = username;
            editor.browser_allow_invalid_certificates = allow_invalid_certificates;
        }
        ConnectionType::Adb {
            device,
            directory,
            screen,
        } => {
            editor.android_mtp = device.is_mtp();
            editor.android_usb = matches!(
                device,
                nyaterm_core::models::android::AdbDeviceSelector::Usb { .. }
            );
            match device {
                nyaterm_core::models::android::AdbDeviceSelector::Unsupported(_) => {
                    editor.android_unsupported = true;
                    editor.host.clear();
                    editor.error = Some("Unsupported Android connection settings".into());
                }
                nyaterm_core::models::android::AdbDeviceSelector::Mtp { id } => {
                    editor.host = id;
                    editor.port.clear();
                }
                nyaterm_core::models::android::AdbDeviceSelector::Usb { serial } => {
                    editor.host = serial;
                    editor.port.clear();
                }
                nyaterm_core::models::android::AdbDeviceSelector::Tcp { host, port } => {
                    editor.host = host;
                    editor.port = port.to_string();
                }
            }
            editor.working_dir = directory;
            editor.android_screen = screen;
        }
        ConnectionType::Et {
            host,
            port,
            username,
            backspace_mode,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            et,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.dynamic_tab_title = dynamic_tab_title;
            editor.et = et.into();
            editor.encoding = encoding;
        }
        ConnectionType::Mosh {
            host,
            port,
            username,
            backspace_mode,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            mosh,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.dynamic_tab_title = dynamic_tab_title;
            editor.mosh = mosh.into();
            editor.encoding = "UTF-8".into();
        }
        ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            x11_forwarding,
            dynamic_tab_title,
            auth_agent_endpoint,
            auth_agent_policy,
            agent_forwarding_config,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.x11_forwarding = x11_forwarding;
            editor.dynamic_tab_title = dynamic_tab_title;
            // Preserve foreign-platform endpoints so editing unrelated fields
            // on another device does not erase the original Agent settings.
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.agent_forwarding_config = agent_forwarding_config.unwrap_or_default();
            editor.agent_allow_all_confirmed = editor.agent_forwarding_config.enabled
                && matches!(
                    editor.agent_forwarding_config.policy,
                    nyaterm_core::SshAgentForwardingPolicy::All
                );
            editor.agent_forwarding_endpoint_index = 0;
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::LocalTerminal {
            shell_path,
            shell_args,
            working_dir,
            encoding,
            ..
        } => {
            editor.shell_path = shell_path;
            editor.shell_args = shell_args;
            editor.working_dir = working_dir.unwrap_or_default();
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::Telnet {
            host,
            port,
            username,
            raw_tcp_cli,
            enter_mode,
            local_echo,
            local_line_edit,
            force_character_at_a_time,
            send_naws,
            send_sga,
            keep_alive_interval_secs,
            backspace_mode,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.raw_tcp_cli = raw_tcp_cli;
            editor.telnet_enter_mode = enter_mode;
            editor.local_echo = local_echo;
            editor.local_line_edit = local_line_edit;
            editor.force_character_at_a_time = force_character_at_a_time;
            editor.send_naws = send_naws;
            editor.send_sga = send_sga;
            editor.telnet_keep_alive_interval_secs = keep_alive_interval_secs.to_string();
            editor.backspace_mode = backspace_mode;
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            parity,
            flow_control,
            stop_bits,
            connect_prompt,
            backspace_mode,
            encoding,
            ..
        } => {
            editor.serial_port = port_name;
            editor.baud_rate = baud_rate.to_string();
            editor.serial_prompt_port = connect_prompt.port;
            editor.serial_prompt_baud_rate = connect_prompt.baud_rate;
            editor.data_bits = data_bits.to_string();
            editor.parity = parity;
            editor.flow_control = flow_control;
            editor.stop_bits = stop_bits;
            editor.backspace_mode = backspace_mode;
            editor.encoding = encoding_to_editor_value(&encoding);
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
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.domain = domain;
            editor.rdp_backend = backend;
            editor.rdp_security = security;
            editor.rdp_display = display;
            editor.rdp_clipboard = clipboard;
            editor.rdp_redirection = redirection;
            editor.rdp_reconnect = reconnect;
        }
        ConnectionType::Spice {
            endpoint,
            username,
            settings,
        } => {
            editor.host = endpoint.host.expose_secret().to_owned();
            editor.username = username;
            editor.spice = crate::models::connections::spice::SpiceEditorDraft::from_saved(
                &endpoint, settings,
            );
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
            editor.username = username;
            editor.host = host;
            editor.port = port.to_string();
            editor.vnc_security = security;
            editor.vnc_display = display;
            editor.vnc_clipboard = clipboard;
            editor.vnc_reconnect = reconnect;
            editor.vnc_shared = shared;
            editor.vnc_view_only = view_only;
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
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.ftp_initial_directory = initial_directory;
            editor.ftp_local_initial_directory = local_initial_directory;
            editor.ftp_passive_mode = passive_mode;
            editor.ftp_filename_encoding_mode = ftp_filename_encoding_mode;
            editor.ftp_filename_encoding = ftp_filename_encoding;
            editor.ftp_ascii_mode = ftp_ascii_mode;
            editor.ftp_security_mode = ftp_security_mode;
            editor.ftp_tls_version = ftp_tls_version;
            editor.ftp_connect_timeout_ms = connect_timeout_ms.to_string();
        }
    }
    editor.normalize_rdp_backend_settings();
    editor
}

// Keep the raw stored label until the user explicitly changes this field.
fn encoding_to_editor_value(value: &str) -> String {
    value.to_string()
}

fn editor_encoding_to_saved(value: &str) -> String {
    value.to_string()
}

fn sftp_cwd_follow_mode_value(value: SftpCwdFollowMode) -> String {
    match value {
        SftpCwdFollowMode::Off => "off",
        SftpCwdFollowMode::ShellIntegration => "shell_integration",
        SftpCwdFollowMode::RcFile => "rc_file",
    }
    .to_string()
}

fn parse_sftp_cwd_follow_mode(value: &str) -> SftpCwdFollowMode {
    match value {
        "off" => SftpCwdFollowMode::Off,
        "rc_file" => SftpCwdFollowMode::RcFile,
        _ => SftpCwdFollowMode::ShellIntegration,
    }
}

fn ssh_algorithm_mode_value(value: SshAlgorithmMode) -> String {
    match value {
        SshAlgorithmMode::Compatible => "compatible",
        SshAlgorithmMode::Secure => "secure",
        SshAlgorithmMode::Custom => "custom",
    }
    .to_string()
}

fn parse_ssh_algorithm_mode(value: &str) -> SshAlgorithmMode {
    match value {
        "secure" => SshAlgorithmMode::Secure,
        "custom" => SshAlgorithmMode::Custom,
        _ => SshAlgorithmMode::Compatible,
    }
}

pub(super) fn build_saved_connection_from_editor(
    editor: &ConnectionEditorState,
) -> Result<SavedConnection, ConnectionEditorValidationError> {
    if editor.android_unsupported {
        return Err(ConnectionEditorValidationError::AndroidUnsupported);
    }
    if editor.kind == ConnectionKindTab::Et {
        let settings = editor
            .et
            .settings()
            .map_err(ConnectionEditorValidationError::EtInvalid)?;
        let mut ssh = editor.clone();
        ssh.kind = ConnectionKindTab::Ssh;
        ssh.ssh_profile = nyaterm_core::SshProfile::Standard;
        ssh.x11_forwarding = false;
        ssh.agent_forwarding_config = Default::default();
        ssh.sftp_cwd_follow_mode = "off".into();
        let mut connection = build_saved_connection_from_editor(&ssh)?;
        let ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            ..
        } = connection.config
        else {
            unreachable!()
        };
        connection.config = ConnectionType::Et {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            et: settings,
            encoding: editor.encoding.clone(),
        };
        return Ok(connection);
    }
    if editor.kind == ConnectionKindTab::Mosh {
        let settings = editor
            .mosh
            .settings()
            .map_err(ConnectionEditorValidationError::MoshInvalid)?;
        let mut ssh = editor.clone();
        ssh.kind = ConnectionKindTab::Ssh;
        ssh.encoding = "UTF-8".into();
        ssh.ssh_profile = nyaterm_core::SshProfile::Standard;
        ssh.x11_forwarding = false;
        ssh.agent_forwarding_config = Default::default();
        ssh.sftp_cwd_follow_mode = "off".into();
        let mut connection = build_saved_connection_from_editor(&ssh)?;
        let ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            ..
        } = connection.config
        else {
            unreachable!()
        };
        connection.config = ConnectionType::Mosh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            mosh: settings,
        };
        return Ok(connection);
    }
    let config = match editor.kind {
        ConnectionKindTab::Et | ConnectionKindTab::Mosh => unreachable!("handled above"),
        ConnectionKindTab::Browser => {
            // Validation happens here rather than in the UI so an imported or
            // pasted address can never reach storage unnormalized.
            let url = nyaterm_core::browser::normalize_browser_url(&editor.browser_url)
                .map_err(|error| {
                    ConnectionEditorValidationError::BrowserUrl(error.to_string())
                })?;
            ConnectionType::Browser {
                url,
                open_mode: editor.browser_open_mode.clone(),
                username: editor.username.trim().to_string(),
                auto_type: Default::default(),
                allow_invalid_certificates: editor.browser_allow_invalid_certificates,
            }
        }
        ConnectionKindTab::Ssh => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            let username = editor.username.trim().to_string();
            if username.is_empty()
                && !(editor.account_id.is_some()
                    && editor.username_source == nyaterm_core::ConnectionUsernameSource::Account)
            {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            ConnectionType::Ssh {
                host,
                port,
                username,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: editor.x11_forwarding,
                auth_agent_policy: editor.agent_auth_policy.clone(),
                auth_agent_endpoint: (editor.auth_mode == "agent"
                    || editor.agent_endpoint != nyaterm_core::SshAgentEndpoint::default())
                .then(|| editor.agent_endpoint.clone()),
                agent_forwarding_config: (editor.agent_forwarding_config
                    != nyaterm_core::SshAgentForwardingConfig::default())
                .then(|| editor.agent_forwarding_config.clone()),
                legacy_agent_forwarding: None,
                encoding: editor_encoding_to_saved(&editor.encoding),
                dynamic_tab_title: editor.dynamic_tab_title,
            }
        }
        ConnectionKindTab::Local => {
            let shell_path = editor.shell_path.trim().to_string();
            if shell_path.is_empty() {
                return Err(ConnectionEditorValidationError::ShellPathRequired);
            }
            ConnectionType::LocalTerminal {
                shell_path,
                shell_args: editor.shell_args.trim().to_string(),
                working_dir: non_empty_optional(&editor.working_dir),
                ai_execution_profile: AiExecutionProfile::Posix,
                encoding: editor_encoding_to_saved(&editor.encoding),
                dynamic_tab_title: editor.dynamic_tab_title,
            }
        }
        ConnectionKindTab::Telnet => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            ConnectionType::Telnet {
                host,
                port,
                username: editor.username.trim().to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                raw_tcp_cli: editor.raw_tcp_cli,
                enter_mode: non_empty_or(editor.telnet_enter_mode.clone(), "cr"),
                local_echo: editor.local_echo,
                local_line_edit: editor.local_line_edit,
                force_character_at_a_time: editor.force_character_at_a_time,
                send_naws: editor.send_naws,
                send_sga: editor.send_sga,
                keep_alive_interval_secs: editor
                    .telnet_keep_alive_interval_secs
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| ConnectionEditorValidationError::TelnetKeepAliveIntervalInvalid)?,
                auto_login: TelnetAutoLoginConfig {
                    enabled: editor.telnet_auto_login_enabled,
                    send_wake_enter: editor.telnet_auto_login_send_wake_enter,
                    timeout_ms: editor
                        .telnet_auto_login_timeout_ms
                        .trim()
                        .parse::<u64>()
                        .unwrap_or(60_000)
                        .clamp(100, 600_000),
                    username_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_username_prompt_regex,
                    ),
                    password_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_password_prompt_regex,
                    ),
                    success_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_success_prompt_regex,
                    ),
                    failure_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_failure_prompt_regex,
                    ),
                    max_retries: editor
                        .telnet_auto_login_max_retries
                        .trim()
                        .parse::<u8>()
                        .unwrap_or(0),
                },
                encoding: editor_encoding_to_saved(&editor.encoding),
            }
        }
        ConnectionKindTab::Serial => {
            let port_name = editor.serial_port.trim().to_string();
            // A deferred port is chosen at connect time; only a connection that
            // never asks needs the device up front.
            if port_name.is_empty() && !editor.serial_prompt_port {
                return Err(ConnectionEditorValidationError::SerialPortRequired);
            }
            let baud_rate = editor
                .baud_rate
                .trim()
                .parse::<u32>()
                .map_err(|_| ConnectionEditorValidationError::BaudRateInvalid)?;
            validation::validate_baud_rate(baud_rate)?;
            let data_bits = editor
                .data_bits
                .trim()
                .parse::<u8>()
                .unwrap_or(8)
                .clamp(5, 8);
            ConnectionType::Serial {
                port_name,
                baud_rate,
                data_bits,
                parity: non_empty_or(editor.parity.clone(), "none"),
                flow_control: editor.flow_control,
                stop_bits: non_empty_or(editor.stop_bits.clone(), "1"),
                connect_prompt: nyaterm_core::models::connection::SerialConnectPrompt {
                    port: editor.serial_prompt_port,
                    baud_rate: editor.serial_prompt_baud_rate,
                },
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                encoding: editor_encoding_to_saved(&editor.encoding),
            }
        }
        ConnectionKindTab::Rdp => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            if !editor.uses_mstsc_rdp() && editor.username.trim().is_empty() {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            if !editor.uses_mstsc_rdp() {
                validation::validate_rdp_display(&editor.rdp_display)?;
                validation::validate_rdp_reconnect(editor.rdp_reconnect.max_attempts)?;
            }
            if editor.uses_mstsc_rdp() {
                if editor.proxy_id.is_some() || editor.proxy_jump_id.is_some() {
                    return Err(ConnectionEditorValidationError::RdpMstscRelayUnsupported);
                }
                crate::platform::mstsc::MstscTarget::new(&host, port)
                    .map_err(|_| ConnectionEditorValidationError::RdpMstscHostInvalid)?;
            }
            if matches!(editor.rdp_backend.as_str(), "windows" | "active-x") {
                validation::validate_native_rdp(
                    editor.proxy_id.is_some() || editor.proxy_jump_id.is_some(),
                    editor.rdp_security.windows_authentication.as_deref(),
                )?;
            }
            ConnectionType::Rdp {
                host,
                port,
                username: editor.username.trim().to_string(),
                domain: editor.domain.trim().to_string(),
                backend: editor.rdp_backend.clone(),
                security: editor.rdp_security.clone(),
                display: editor.rdp_display.clone(),
                clipboard: editor.rdp_clipboard.clone(),
                redirection: editor.rdp_redirection.clone(),
                reconnect: editor.rdp_reconnect.clone(),
            }
        }
        ConnectionKindTab::Adb => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(if editor.android_usb || editor.android_mtp {
                    ConnectionEditorValidationError::AndroidDeviceRequired
                } else {
                    ConnectionEditorValidationError::AndroidHostInvalid
                });
            }
            let device = if editor.android_mtp {
                nyaterm_core::models::android::AdbDeviceSelector::Mtp { id: host }
            } else if editor.android_usb {
                nyaterm_core::models::android::AdbDeviceSelector::Usb { serial: host }
            } else {
                nyaterm_core::models::android::AdbDeviceSelector::Tcp {
                    host,
                    port: parse_port(&editor.port)?,
                }
            };
            device.validate().map_err(|_| {
                if editor.android_usb || editor.android_mtp {
                    ConnectionEditorValidationError::AndroidDeviceRequired
                } else {
                    ConnectionEditorValidationError::AndroidHostInvalid
                }
            })?;
            let directory = if editor.working_dir.is_empty() {
                if editor.android_mtp {
                    "/".into()
                } else {
                    "/sdcard/".into()
                }
            } else {
                editor.working_dir.clone()
            };
            if !directory.starts_with('/') || directory.contains('\0') {
                return Err(ConnectionEditorValidationError::AndroidDirectoryInvalid);
            }
            editor
                .android_screen
                .validate()
                .map_err(ConnectionEditorValidationError::AndroidSettings)?;
            ConnectionType::Adb {
                device,
                directory,
                screen: editor.android_screen,
            }
        }
        ConnectionKindTab::Spice => {
            let (endpoint, settings) = editor
                .spice
                .build(&editor.host)
                .map_err(ConnectionEditorValidationError::SpiceInvalid)?;
            ConnectionType::Spice {
                endpoint,
                username: editor.username.trim().to_owned(),
                settings,
            }
        }
        ConnectionKindTab::Vnc => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            validation::validate_vnc_username(&editor.username)?;
            validation::validate_vnc_reconnect(editor.vnc_reconnect.max_attempts)?;
            if editor.auth_mode == "password"
                && editor.vnc_security.mode != "none"
                && editor.password_source == ConnectionEditorPasswordSource::Direct
                && editor.password_edit == crate::models::ConnectionPasswordEdit::Replace
            {
                validation::validate_vnc_password_length(
                    &editor.vnc_security.mode,
                    editor.password.len(),
                )?;
            }
            ConnectionType::Vnc {
                username: editor.username.trim().to_owned(),
                host,
                port,
                security: editor.vnc_security.clone(),
                display: editor.vnc_display.clone(),
                clipboard: editor.vnc_clipboard.clone(),
                reconnect: editor.vnc_reconnect.clone(),
                shared: editor.vnc_shared,
                view_only: editor.vnc_view_only,
            }
        }
        ConnectionKindTab::Ftp => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            if !matches!(editor.auth_mode.as_str(), "password" | "none") {
                return Err(ConnectionEditorValidationError::FtpAuthModeUnsupported);
            }
            let username = editor.username.trim().to_string();
            if editor.auth_mode == "password"
                && username.is_empty()
                && !(editor.account_id.is_some()
                    && editor.username_source == nyaterm_core::ConnectionUsernameSource::Account)
            {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            let passive_mode = match editor.ftp_passive_mode.trim().to_ascii_lowercase().as_str() {
                "pasv" => "pasv",
                "epsv" => "epsv",
                "auto" => "auto",
                _ => return Err(ConnectionEditorValidationError::FtpPassiveModeInvalid),
            };
            let encoding_mode = match editor
                .ftp_filename_encoding_mode
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "auto" => "auto",
                "utf8" | "utf-8" => "utf8",
                "custom" => "custom",
                _ => return Err(ConnectionEditorValidationError::FtpFilenameEncodingInvalid),
            };
            let security_mode = match editor
                .ftp_security_mode
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "none" => "none",
                "explicit" => "explicit",
                "implicit" => "implicit",
                _ => return Err(ConnectionEditorValidationError::FtpSecurityModeInvalid),
            };
            let tls_version = match editor.ftp_tls_version.trim().to_ascii_lowercase().as_str() {
                "auto" => "auto",
                "ssl3" => "ssl3",
                "tls10" => "tls10",
                "tls11" => "tls11",
                "tls12" => "tls12",
                "tls13" => "tls13",
                _ => return Err(ConnectionEditorValidationError::FtpTlsVersionInvalid),
            };
            let custom_encoding = editor.ftp_filename_encoding.trim().to_string();
            let ftp_filename_encoding = if encoding_mode == "custom" {
                nyaterm_core::character_encoding::CharacterEncoding::parse(&custom_encoding)
                    .map_err(|_| ConnectionEditorValidationError::FtpFilenameEncodingInvalid)?
                    .label()
                    .to_string()
            } else {
                custom_encoding
            };
            let connect_timeout_ms = editor
                .ftp_connect_timeout_ms
                .trim()
                .parse::<u64>()
                .map_err(|_| ConnectionEditorValidationError::FtpConnectTimeoutInvalid)?;
            if !(1_000..=120_000).contains(&connect_timeout_ms) {
                return Err(ConnectionEditorValidationError::FtpConnectTimeoutInvalid);
            }
            ConnectionType::Ftp {
                host,
                port,
                username,
                initial_directory: editor.ftp_initial_directory.trim().to_string(),
                local_initial_directory: editor.ftp_local_initial_directory.trim().to_string(),
                passive_mode: passive_mode.to_string(),
                ftp_filename_encoding_mode: encoding_mode.to_string(),
                ftp_filename_encoding,
                ftp_ascii_mode: editor.ftp_ascii_mode,
                ftp_security_mode: security_mode.to_string(),
                ftp_tls_version: tls_version.to_string(),
                connect_timeout_ms,
            }
        }
    };

    if editor.kind == ConnectionKindTab::Ssh {
        // Endpoint drafts are used only by Agent authentication or forwarding.
        // Hidden values left after changing auth mode must not block saving.
        editor
            .agent_auth_policy
            .validate()
            .map_err(|_| ConnectionEditorValidationError::SshAgentAuthPolicy)?;
        if editor.auth_mode == "agent" {
            validate_ssh_agent_endpoint(&editor.agent_endpoint)
                .map_err(ConnectionEditorValidationError::SshAgentEndpoint)?;
        }
        validate_ssh_agent_forwarding_config(&editor.agent_forwarding_config).map_err(|error| {
            let mut seen = std::collections::HashSet::new();
            let endpoint_index = match error {
                SshAgentEndpointValidationError::Empty
                | SshAgentEndpointValidationError::Invalid
                | SshAgentEndpointValidationError::TooLong
                | SshAgentEndpointValidationError::DuplicateEndpoint => editor
                    .agent_forwarding_config
                    .sources
                    .external_agent_endpoints
                    .iter()
                    .position(|endpoint| {
                        validate_ssh_agent_endpoint(endpoint).is_err()
                            || !seen.insert(nyaterm_core::ssh_agent_endpoint_key(endpoint))
                    }),
                _ => None,
            };
            ConnectionEditorValidationError::SshAgentForwarding {
                error,
                endpoint_index,
            }
        })?;
        validation::validate_post_login_command(
            editor.post_login_enabled,
            &editor.post_login_command,
        )?;
        let delay = editor
            .post_login_delay_ms
            .trim()
            .parse::<u64>()
            .map_err(|_| ConnectionEditorValidationError::PostLoginDelayInvalid)?;
        validation::validate_post_login_delay(delay)?;
        let sftp_timeout = editor
            .sftp_shell_detection_timeout_ms
            .trim()
            .parse::<u64>()
            .map_err(|_| ConnectionEditorValidationError::SftpShellDetectionTimeoutInvalid)?;
        validation::validate_sftp_detection_timeout(sftp_timeout)?;
    }

    let name = if editor.name.trim().is_empty() {
        match &config {
            ConnectionType::Et { host, port, .. }
            | ConnectionType::Mosh { host, port, .. }
            | ConnectionType::Ssh { host, port, .. }
            | ConnectionType::Telnet { host, port, .. }
            | ConnectionType::Rdp { host, port, .. }
            | ConnectionType::Vnc { host, port, .. }
            | ConnectionType::Ftp { host, port, .. } => {
                format!("{host}:{port}")
            }
            ConnectionType::LocalTerminal { .. } => "Local Terminal".to_string(),
            // A browser connection is titled by the host it opens, never by the
            // full address: the path and query routinely carry session tokens.
            ConnectionType::Browser { url, .. } => nyaterm_core::browser::browser_url_host(url)
                .map(str::to_string)
                .unwrap_or_else(|| "Web console".to_string()),
            // The device and rate name the connection, the same way a quick
            // serial link is titled. A connection that asks for the device when
            // connecting has none yet, and an empty title would leave the list
            // showing a blank row.
            ConnectionType::Serial {
                port_name,
                baud_rate,
                ..
            } => crate::models::serial_connection_name(port_name, &baud_rate.to_string())
                .unwrap_or_else(|| crate::models::SERIAL_FALLBACK_NAME.to_string()),
            ConnectionType::Adb { device, .. } => device.serial(),
            ConnectionType::Spice { endpoint, .. } => endpoint.host.expose_secret().to_owned(),
        }
    } else {
        editor.name.trim().to_string()
    };

    let auth = match editor.kind {
        // A browser connection carries the same two answers every other kind
        // does — which method signs in, and where the secret lives — so it
        // shares this arm instead of dropping both on save. Its only modes are
        // `password` and `none`; the arms below filter the rest out by kind.
        ConnectionKindTab::Ssh
        | ConnectionKindTab::Telnet
        | ConnectionKindTab::Rdp
        | ConnectionKindTab::Vnc
        | ConnectionKindTab::Spice
        | ConnectionKindTab::Ftp
        | ConnectionKindTab::Browser => {
            // Whitespace is part of the secret, including at either end.
            let entered_password = editor.password.clone();
            let existing = editor.existing_password.clone();
            let active_mode =
                if editor.kind == ConnectionKindTab::Vnc && editor.vnc_security.mode == "none" {
                    "none"
                } else {
                    editor.auth_mode.as_str()
                };
            let mode = match active_mode {
                "password" => "password".to_string(),
                "agent" if editor.kind == ConnectionKindTab::Ssh => "agent".to_string(),
                "key"
                    if editor.kind == ConnectionKindTab::Ssh
                        && editor
                            .key_id
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty()) =>
                {
                    "key".to_string()
                }
                _ => "none".to_string(),
            };
            // SSH authentication tabs choose what to use, not what to retain.
            let retain_ssh_credentials = editor.kind == ConnectionKindTab::Ssh;
            let (password, has_password) = if (mode == "password" || retain_ssh_credentials)
                && editor.password_source == ConnectionEditorPasswordSource::Direct
            {
                match editor.password_edit {
                    crate::models::ConnectionPasswordEdit::Remove => (None, false),
                    crate::models::ConnectionPasswordEdit::Keep => {
                        let has_password = existing.is_some() && editor.existing_password_locked;
                        (existing, has_password)
                    }
                    crate::models::ConnectionPasswordEdit::Replace => (
                        Some(entered_password).filter(|value| !value.is_empty()),
                        false,
                    ),
                }
            } else {
                (None, false)
            };
            Some(ConnectionAuth {
                account_id: matches!(
                    editor.kind,
                    ConnectionKindTab::Et
                        | ConnectionKindTab::Mosh
                        | ConnectionKindTab::Ssh
                        | ConnectionKindTab::Telnet
                        | ConnectionKindTab::Ftp
                )
                .then(|| editor.account_id.clone())
                .flatten(),
                password_source: matches!(
                    editor.kind,
                    ConnectionKindTab::Et
                        | ConnectionKindTab::Mosh
                        | ConnectionKindTab::Ssh
                        | ConnectionKindTab::Telnet
                        | ConnectionKindTab::Ftp
                )
                .then_some(
                    if (mode == "password" || retain_ssh_credentials)
                        && editor.password_source == ConnectionEditorPasswordSource::Saved
                    {
                        nyaterm_core::models::credentials::ConnectionPasswordSource::Account
                    } else {
                        nyaterm_core::models::credentials::ConnectionPasswordSource::Connection
                    },
                ),
                password_id: (mode == "password" || retain_ssh_credentials)
                    .then(|| editor.password_id.clone())
                    .flatten(),
                username_source: (matches!(
                    editor.kind,
                    ConnectionKindTab::Et
                        | ConnectionKindTab::Mosh
                        | ConnectionKindTab::Ssh
                        | ConnectionKindTab::Telnet
                        | ConnectionKindTab::Ftp
                ) && editor
                    .account_id
                    .as_ref()
                    .is_some_and(|id| !id.trim().is_empty())
                    && editor.username_source
                        == nyaterm_core::ConnectionUsernameSource::Connection)
                    .then_some(nyaterm_core::ConnectionUsernameSource::Connection),
                password,
                key_id: (mode == "key" || retain_ssh_credentials)
                    .then(|| {
                        editor
                            .key_id
                            .clone()
                            .filter(|value| !value.trim().is_empty())
                    })
                    .flatten(),
                otp_id: (editor.kind == ConnectionKindTab::Ssh)
                    .then(|| {
                        editor
                            .otp_id
                            .clone()
                            .filter(|value| !value.trim().is_empty())
                    })
                    .flatten(),
                auto_fill_otp: editor.kind == ConnectionKindTab::Ssh && editor.auto_fill_otp,
                has_password,
                mode,
            })
        }
        _ => None,
    };

    let network = match editor.kind {
        ConnectionKindTab::Ssh
        | ConnectionKindTab::Telnet
        | ConnectionKindTab::Rdp
        | ConnectionKindTab::Vnc
        | ConnectionKindTab::Spice
        | ConnectionKindTab::Ftp => {
            let proxy_id = editor
                .proxy_id
                .clone()
                .filter(|value| !value.trim().is_empty());
            let proxy_jump_id = editor
                .proxy_jump_id
                .clone()
                .filter(|value| !value.trim().is_empty());
            let host_key_alias = editor
                .host_key_alias
                .clone()
                .filter(|value| !value.trim().is_empty());
            if proxy_id.is_some() || proxy_jump_id.is_some() || host_key_alias.is_some() {
                Some(ConnectionNetwork {
                    proxy_id,
                    proxy_jump_id,
                    host_key_alias,
                })
            } else {
                None
            }
        }
        _ => None,
    };

    let post_login = if editor.kind == ConnectionKindTab::Ssh
        && (editor.post_login_enabled || !editor.post_login_command.trim().is_empty())
    {
        let delay_ms = editor
            .post_login_delay_ms
            .trim()
            .parse::<u64>()
            .unwrap_or(1000)
            .min(60_000);
        Some(ConnectionPostLogin {
            enabled: editor.post_login_enabled,
            command: editor.post_login_command.clone(),
            delay_ms,
        })
    } else {
        None
    };
    let ssh_algorithms = if editor.kind == ConnectionKindTab::Ssh {
        let preferences = SshAlgorithmPreferences {
            mode: parse_ssh_algorithm_mode(&editor.ssh_algorithm_mode),
            kex: editor.ssh_algorithm_kex.clone(),
            ciphers: editor.ssh_algorithm_ciphers.clone(),
            macs: editor.ssh_algorithm_macs.clone(),
            host_keys: editor.ssh_algorithm_host_keys.clone(),
        };
        let preferences =
            (preferences != SshAlgorithmPreferences::default()).then_some(preferences);
        let transport_preferences =
            preferences
                .as_ref()
                .map(|preferences| nyaterm_transport::SshAlgorithmPreferences {
                    mode: match preferences.mode {
                        SshAlgorithmMode::Compatible => {
                            nyaterm_transport::SshAlgorithmMode::Compatible
                        }
                        SshAlgorithmMode::Secure => nyaterm_transport::SshAlgorithmMode::Secure,
                        SshAlgorithmMode::Custom => nyaterm_transport::SshAlgorithmMode::Custom,
                    },
                    kex: preferences.kex.clone(),
                    ciphers: preferences.ciphers.clone(),
                    macs: preferences.macs.clone(),
                    host_keys: preferences.host_keys.clone(),
                });
        nyaterm_transport::validate_ssh_algorithm_preferences(transport_preferences.as_ref())
            .map_err(ConnectionEditorValidationError::SshAlgorithms)?;
        preferences
    } else {
        None
    };
    let sftp = if editor.kind == ConnectionKindTab::Ssh {
        SftpSettings {
            compatibility_mode: editor.sftp_compatibility_mode,
            pipeline_depth: editor.sftp_pipeline_depth,
            extra: editor.sftp_extra.clone(),
            enabled: editor.sftp_enabled,
            cwd_follow_mode: parse_sftp_cwd_follow_mode(&editor.sftp_cwd_follow_mode),
            shell_detection_timeout_ms: editor
                .sftp_shell_detection_timeout_ms
                .trim()
                .parse::<u64>()
                .unwrap_or(3000)
                .clamp(100, 60_000),
            filename_encoding: editor.sftp_filename_encoding.clone(),
        }
    } else {
        SftpSettings::default()
    };

    Ok(SavedConnection {
        extensions: Default::default(),
        tags: editor.tags.clone(),
        id: editor.id.clone().unwrap_or_else(uuid),
        name,
        config,
        group_id: editor
            .group_id
            .clone()
            .filter(|value| !value.trim().is_empty()),
        description: non_empty_optional(&editor.description),
        tree_order: None,
        sort_order: 0,
        icon: editor.icon.clone().filter(|value| !value.trim().is_empty()),
        // Only SSH sessions report a remote system, so nothing else can be
        // auto-detected; persist the flag explicitly rather than relying on the
        // "unset means enabled while blank" default, which would flip once the
        // user chose an icon.
        icon_auto_detect: Some(editor.kind == ConnectionKindTab::Ssh && editor.icon_auto_detect),
        auth,
        network,
        post_login,
        // RDP does not expose recording controls, but an existing hidden value
        // remains part of the compatibility-sensitive saved connection.
        recording: editor.recording.clone(),
        ssh_algorithms,
        allow_short_rsa_host_keys: editor.kind == ConnectionKindTab::Ssh
            && editor.allow_short_rsa_host_keys,
        ssh_compatibility_mode: editor.kind == ConnectionKindTab::Ssh
            && editor.ssh_compatibility_mode,
        ssh_profile: if editor.kind == ConnectionKindTab::Ssh {
            editor.ssh_profile
        } else {
            Default::default()
        },
        terminal_type: (editor.kind == ConnectionKindTab::Ssh)
            .then_some(editor.terminal_type)
            .flatten(),
        sftp,
        // The connection editor does not surface asset facts; monitoring
        // populates them separately via the atomic merge storage API, so a
        // freshly built connection starts with no asset metadata.
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    })
}

/// Stable storage key for a connection kind's default session settings.
pub(super) fn default_session_settings_kind_id(kind: ConnectionKindTab) -> &'static str {
    kind.persistence_id()
}

/// Build the persisted payload of a "default session settings" draft.
///
/// The shared builder validates identity fields the defaults editor never
/// shows, so placeholder identity values satisfy it and are stripped from the
/// result. Everything the user configured on the non-basic tabs survives.
pub(super) fn build_default_session_settings(
    editor: &ConnectionEditorState,
) -> Result<SavedConnection, ConnectionEditorValidationError> {
    let mut draft = editor.clone();
    if draft.host.trim().is_empty() {
        draft.host = "127.0.0.1".to_string();
    }
    if draft.kind == ConnectionKindTab::Local && draft.shell_path.trim().is_empty() {
        draft.shell_path = "default".to_string();
    }
    if draft.kind == ConnectionKindTab::Serial && draft.serial_port.trim().is_empty() {
        draft.serial_port = "default".to_string();
    }
    let mut built = build_saved_connection_from_editor(&draft)?;
    built.id = editor.id.clone().unwrap_or_else(uuid);
    built.name = String::new();
    built.allow_short_rsa_host_keys = false;
    built.group_id = None;
    built.description = None;
    built.tags = Vec::new();
    built.icon = None;
    built.icon_auto_detect = None;
    built.asset = None;
    built.last_used_at_ms = None;
    Ok(built)
}

/// Copy saved default session settings onto a fresh new-connection draft.
///
/// Basic info never carries over: identity, addressing, and credentials live
/// on the basic tab, which defaults mode hides on purpose, so every new
/// connection still starts with empty identity fields.
pub(super) fn apply_session_defaults(
    defaults: &ConnectionEditorState,
    editor: &mut ConnectionEditorState,
) {
    if defaults.kind != editor.kind {
        return;
    }
    editor.mosh = defaults.mosh.clone();
    editor.et = defaults.et.clone();
    editor.proxy_id = defaults.proxy_id.clone();
    editor.proxy_jump_id = defaults.proxy_jump_id.clone();
    editor.agent_endpoint = defaults.agent_endpoint.clone();
    editor.agent_forwarding_config = defaults.agent_forwarding_config.clone();
    // A persisted policy never substitutes for consent in this draft.
    editor.agent_allow_all_confirmed = false;
    editor.agent_forwarding_endpoint_index = 0;
    editor.backspace_mode = defaults.backspace_mode.clone();
    editor.encoding = defaults.encoding.clone();
    editor.x11_forwarding = defaults.x11_forwarding;
    editor.dynamic_tab_title = defaults.dynamic_tab_title;
    editor.terminal_type = defaults.terminal_type;
    editor.ssh_compatibility_mode = defaults.ssh_compatibility_mode;
    editor.ssh_profile = defaults.ssh_profile;
    // A template must not opt every new connection into weak host keys.
    editor.allow_short_rsa_host_keys = false;
    editor.sftp_enabled = defaults.sftp_enabled;
    editor.sftp_compatibility_mode = defaults.sftp_compatibility_mode;
    editor.sftp_cwd_follow_mode = defaults.sftp_cwd_follow_mode.clone();
    editor.sftp_shell_detection_timeout_ms = defaults.sftp_shell_detection_timeout_ms.clone();
    editor.sftp_pipeline_depth = defaults.sftp_pipeline_depth;
    editor.sftp_extra = defaults.sftp_extra.clone();
    editor.sftp_filename_encoding = defaults.sftp_filename_encoding.clone();
    editor.ssh_algorithm_mode = defaults.ssh_algorithm_mode.clone();
    editor.ssh_algorithm_kex = defaults.ssh_algorithm_kex.clone();
    editor.ssh_algorithm_ciphers = defaults.ssh_algorithm_ciphers.clone();
    editor.ssh_algorithm_macs = defaults.ssh_algorithm_macs.clone();
    editor.ssh_algorithm_host_keys = defaults.ssh_algorithm_host_keys.clone();
    editor.post_login_enabled = defaults.post_login_enabled;
    editor.post_login_command = defaults.post_login_command.clone();
    editor.post_login_delay_ms = defaults.post_login_delay_ms.clone();
    editor.raw_tcp_cli = defaults.raw_tcp_cli;
    editor.telnet_enter_mode = defaults.telnet_enter_mode.clone();
    editor.local_echo = defaults.local_echo;
    editor.local_line_edit = defaults.local_line_edit;
    editor.force_character_at_a_time = defaults.force_character_at_a_time;
    editor.send_naws = defaults.send_naws;
    editor.send_sga = defaults.send_sga;
    editor.telnet_keep_alive_interval_secs = defaults.telnet_keep_alive_interval_secs.clone();
    editor.telnet_auto_login_enabled = defaults.telnet_auto_login_enabled;
    editor.telnet_auto_login_send_wake_enter = defaults.telnet_auto_login_send_wake_enter;
    editor.telnet_auto_login_timeout_ms = defaults.telnet_auto_login_timeout_ms.clone();
    editor.telnet_auto_login_username_prompt_regex =
        defaults.telnet_auto_login_username_prompt_regex.clone();
    editor.telnet_auto_login_password_prompt_regex =
        defaults.telnet_auto_login_password_prompt_regex.clone();
    editor.telnet_auto_login_success_prompt_regex =
        defaults.telnet_auto_login_success_prompt_regex.clone();
    editor.telnet_auto_login_failure_prompt_regex =
        defaults.telnet_auto_login_failure_prompt_regex.clone();
    editor.telnet_auto_login_max_retries = defaults.telnet_auto_login_max_retries.clone();
    if editor.defaults_mode {
        editor.port = defaults.port.clone();
    }
    editor.baud_rate = defaults.baud_rate.clone();
    editor.data_bits = defaults.data_bits.clone();
    editor.parity = defaults.parity.clone();
    editor.flow_control = defaults.flow_control;
    editor.stop_bits = defaults.stop_bits.clone();
    editor.rdp_security = defaults.rdp_security.clone();
    editor.rdp_display = defaults.rdp_display.clone();
    editor.rdp_clipboard = defaults.rdp_clipboard.clone();
    editor.rdp_redirection = defaults.rdp_redirection.clone();
    editor.rdp_reconnect = defaults.rdp_reconnect.clone();
    editor.vnc_security = defaults.vnc_security.clone();
    editor.vnc_display = defaults.vnc_display.clone();
    editor.vnc_clipboard = defaults.vnc_clipboard.clone();
    editor.vnc_reconnect = defaults.vnc_reconnect.clone();
    editor.vnc_shared = defaults.vnc_shared;
    editor.vnc_view_only = defaults.vnc_view_only;
    editor.android_screen = defaults.android_screen;
    editor.recording = defaults.recording.clone();
}

pub(super) fn parse_port(value: &str) -> Result<u16, ConnectionEditorValidationError> {
    validation::parse_port(value).map_err(Into::into)
}

pub(super) fn non_empty_or(value: String, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::{
        AiExecutionProfile, ConnectionAuth, ConnectionRecordingSettings, ConnectionType,
        RdpClipboardSettings, RdpDisplaySettings, RdpReconnectSettings, RdpSecuritySettings,
        RecordingMode, RecordingRotationPolicy, SavedConnection, SftpCwdFollowMode, SftpSettings,
        SshAgentEndpoint, SshAlgorithmMode, SshAlgorithmPreferences, SshProfile, SshTerminalType,
        VncClipboardSettings, VncDisplaySettings, VncReconnectSettings, VncSecuritySettings,
    };

    use crate::models::{ConnectionEditorPasswordSource, ConnectionKindTab};

    use super::{
        ConnectionEditorValidationError, apply_session_defaults, build_default_session_settings,
        build_saved_connection_from_editor, connection_editor_from_saved, validate_editor_account,
    };

    #[test]
    fn unsupported_android_settings_cannot_be_replaced_by_editing_a_draft() {
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({"id":"android", "name":"Android", "type":"adb", "device":{"kind":"mtp","id":"fixture","future":true}})).unwrap();
        let mut editor = connection_editor_from_saved(saved, false);
        editor.host = "replacement".into();
        editor.error = None;
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::AndroidUnsupported
        );
    }

    #[test]
    fn default_session_settings_builder_strips_identity_and_survives_a_round_trip() {
        let editor = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"defaults", "name":"", "type":"ssh",
                "host":"", "port":22, "username":"root",
                "encoding":"UTF-8",
                "sftp":{"enabled":false,"compatibility_mode":true}
            }))
            .unwrap(),
            false,
        );
        let built = build_default_session_settings(&editor).unwrap();
        assert_eq!(built.name, "");
        // The stored payload must deserialize back into a connection so a
        // later version can seed new drafts from it.
        let value = serde_json::to_value(&built).unwrap();
        let reopened: SavedConnection = serde_json::from_value(value).unwrap();
        assert!(!reopened.sftp.enabled);
        assert!(reopened.sftp.compatibility_mode);
    }

    #[test]
    fn session_defaults_apply_everything_except_basic_info() {
        let defaults = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"defaults", "name":"prod", "type":"ssh",
                "host":"10.0.0.9", "port":2022, "username":"deploy",
                "encoding":"UTF-8",
                "network":{"proxy_id":"proxy-1"},
                "sftp":{"enabled":false,"compatibility_mode":true}
            }))
            .unwrap(),
            false,
        );
        // A fresh new-connection draft: empty identity, stock parameters.
        let mut draft = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"fresh", "name":"", "type":"ssh",
                "host":"", "port":22, "username":"root"
            }))
            .unwrap(),
            false,
        );
        draft.id = None;
        draft.name = String::new();
        apply_session_defaults(&defaults, &mut draft);
        assert_eq!(draft.encoding, "UTF-8");
        assert!(!draft.sftp_enabled);
        assert!(draft.sftp_compatibility_mode);
        assert_eq!(draft.proxy_id.as_deref(), Some("proxy-1"));
        // Basic info stays untouched.
        assert_eq!(draft.host, "");
        assert_eq!(draft.port, "22");
        assert_eq!(draft.username, "root");
        assert_eq!(draft.name, "");
        assert!(draft.id.is_none());
    }

    #[test]
    fn session_defaults_skip_a_draft_of_another_kind() {
        let defaults = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"defaults", "name":"", "type":"ssh",
                "host":"", "port":22, "username":"root",
                "encoding":"UTF-8"
            }))
            .unwrap(),
            false,
        );
        let mut draft = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"fresh", "name":"", "type":"telnet",
                "host":"", "port":23, "username":""
            }))
            .unwrap(),
            false,
        );
        apply_session_defaults(&defaults, &mut draft);
        assert_ne!(draft.encoding, "UTF-8");
    }

    #[test]
    fn android_editor_round_trips_usb_tcp_and_screen_settings() {
        for device in [
            serde_json::json!({"kind":"usb","serial":"fixture-usb"}),
            serde_json::json!({"kind":"tcp","host":"example.test","port":5555}),
        ] {
            let original: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"android", "name":"Android", "type":"adb", "device":device,
                "directory":"/sdcard/", "screen":{"max_size":1920,"max_fps":60,"bit_rate":12_000_000}
            })).unwrap();
            let editor = connection_editor_from_saved(original.clone(), false);
            let saved = build_saved_connection_from_editor(&editor).unwrap();
            assert_eq!(saved.config, original.config);
            let reopened = connection_editor_from_saved(saved, false);
            assert_eq!(reopened.android_screen, editor.android_screen);
            assert_eq!(reopened.android_usb, editor.android_usb);
            assert_eq!(reopened.host, editor.host);
            assert_eq!(reopened.port, editor.port);
        }
    }

    #[test]
    fn ftp_editor_round_trips_protocol_and_charset_settings() {
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"ftp", "name":"FTP", "type":"ftp",
            "host":"ftp.example.test", "port":2121, "username":"deploy",
            "initial_directory":"/pub", "local_initial_directory":"D:/downloads",
            "passive_mode":"epsv",
            "ftp_filename_encoding_mode":"custom",
            "ftp_filename_encoding":"Windows-1252",
            "ftp_ascii_mode":true,
            "ftp_security_mode":"explicit",
            "ftp_tls_version":"tls12",
            "connect_timeout_ms":30000,
            "auth":{"mode":"none"}
        }))
        .unwrap();
        let editor = connection_editor_from_saved(original.clone(), false);
        assert_eq!(editor.host, "ftp.example.test");
        assert_eq!(editor.port, "2121");
        assert_eq!(editor.ftp_passive_mode, "epsv");
        assert_eq!(editor.ftp_filename_encoding_mode, "custom");
        assert_eq!(editor.ftp_filename_encoding, "Windows-1252");
        assert!(editor.ftp_ascii_mode);
        assert_eq!(editor.ftp_security_mode, "explicit");
        assert_eq!(editor.ftp_tls_version, "tls12");
        assert_eq!(editor.ftp_connect_timeout_ms, "30000");
        assert_eq!(editor.auth_mode, "none");

        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(saved.config, original.config);
        assert_eq!(
            saved.auth.as_ref().map(|auth| auth.mode.as_str()),
            Some("none")
        );

        let reopened = connection_editor_from_saved(saved, false);
        assert_eq!(reopened.ftp_initial_directory, editor.ftp_initial_directory);
        assert_eq!(
            reopened.ftp_local_initial_directory,
            editor.ftp_local_initial_directory
        );
        assert_eq!(reopened.ftp_passive_mode, editor.ftp_passive_mode);
        assert_eq!(
            reopened.ftp_filename_encoding_mode,
            editor.ftp_filename_encoding_mode
        );
        assert_eq!(reopened.ftp_filename_encoding, editor.ftp_filename_encoding);
        assert_eq!(reopened.ftp_ascii_mode, editor.ftp_ascii_mode);
        assert_eq!(reopened.ftp_security_mode, editor.ftp_security_mode);
        assert_eq!(reopened.ftp_tls_version, editor.ftp_tls_version);
        assert_eq!(
            reopened.ftp_connect_timeout_ms,
            editor.ftp_connect_timeout_ms
        );
    }

    #[test]
    fn ftp_editor_canonicalizes_custom_charset_aliases() {
        let mut editor = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"ftp", "name":"FTP", "type":"ftp",
                "host":"ftp.example.test", "port":21, "username":"",
                "auth":{"mode":"none"}
            }))
            .unwrap(),
            false,
        );
        editor.ftp_filename_encoding_mode = "custom".to_string();
        editor.ftp_filename_encoding = "cp1252".to_string();
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        match saved.config {
            ConnectionType::Ftp {
                ftp_filename_encoding,
                ..
            } => assert_eq!(ftp_filename_encoding, "Windows-1252"),
            other => panic!("expected FTP config, got {other:?}"),
        }
    }

    #[test]
    fn ftp_editor_rejects_unsupported_auth_and_invalid_advanced_values() {
        let mut editor = connection_editor_from_saved(
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id":"ftp", "name":"FTP", "type":"ftp",
                "host":"ftp.example.test", "port":21, "username":"",
                "auth":{"mode":"none"}
            }))
            .unwrap(),
            false,
        );
        assert!(build_saved_connection_from_editor(&editor).is_ok());

        editor.auth_mode = "key".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpAuthModeUnsupported
        );
        editor.auth_mode = "none".to_string();

        editor.ftp_passive_mode = "active".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpPassiveModeInvalid
        );
        editor.ftp_passive_mode = "auto".to_string();

        editor.ftp_filename_encoding_mode = "custom".to_string();
        editor.ftp_filename_encoding = "not-an-encoding".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpFilenameEncodingInvalid
        );
        editor.ftp_filename_encoding_mode = "auto".to_string();

        editor.ftp_security_mode = "implicit".to_string();
        assert!(build_saved_connection_from_editor(&editor).is_ok());
        editor.ftp_security_mode = "starttls".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpSecurityModeInvalid
        );
        editor.ftp_security_mode = "none".to_string();

        editor.ftp_tls_version = "ssl2".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpTlsVersionInvalid
        );
        editor.ftp_tls_version = "auto".to_string();

        editor.ftp_connect_timeout_ms = "999".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpConnectTimeoutInvalid
        );
        editor.ftp_connect_timeout_ms = "abc".to_string();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::FtpConnectTimeoutInvalid
        );
    }

    #[test]
    fn connection_editor_round_trip_preserves_icon() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-1".to_string(),
            name: "Local".to_string(),
            config: ConnectionType::LocalTerminal {
                shell_path: "bash".to_string(),
                shell_args: String::new(),
                working_dir: None,
                ai_execution_profile: AiExecutionProfile::Posix,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: Some("linux".to_string()),
            icon_auto_detect: None,
            auth: None,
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.icon.as_deref(), Some("linux"));
        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
        assert_eq!(saved.icon.as_deref(), Some("linux"));
    }

    #[test]
    fn connection_editor_round_trip_preserves_saved_password_reference() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-ssh".to_string(),
            name: "SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "root".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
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
                mode: "password".to_string(),
                password_id: Some("password-1".to_string()),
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(
            editor.password_source,
            ConnectionEditorPasswordSource::Saved
        );
        assert_eq!(editor.password_id.as_deref(), Some("password-1"));

        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
        assert_eq!(
            saved.auth.and_then(|auth| auth.password_id).as_deref(),
            Some("password-1")
        );
    }

    #[test]
    fn connection_editor_preserves_direct_password_whitespace_when_saving_and_reopening() {
        for kind in ["ssh", "telnet", "rdp", "vnc"] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id": "password-whitespace", "name": "Password whitespace", "type": kind,
                "host": "example.com", "username": "non-root",
                "auth": {"mode": "password"}
            }))
            .expect("connection");
            for password in [" abc123", "abc123 ", " abc123 ", "\tabc123\t", "  "] {
                let mut editor = connection_editor_from_saved(connection.clone(), false);
                editor.password_source = ConnectionEditorPasswordSource::Direct;
                editor.password = password.into();
                editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
                let saved = build_saved_connection_from_editor(&editor).expect("valid password");
                let auth = saved.auth.as_ref().expect("auth");
                assert_eq!(auth.password.as_deref(), Some(password), "{kind}");
                assert!(!auth.has_password);

                let reopened = connection_editor_from_saved(saved, false);
                assert_eq!(reopened.password.expose_secret(), password);
                assert_eq!(reopened.existing_password.as_deref(), Some(password));
                let saved =
                    build_saved_connection_from_editor(&reopened).expect("unchanged password");
                assert_eq!(
                    saved.auth.expect("auth").password.as_deref(),
                    Some(password)
                );
            }
        }
    }

    #[test]
    fn connection_editor_restores_inactive_direct_passwords_and_hides_account_or_locked_secrets() {
        for auth in [
            serde_json::json!({"mode": "password", "password_source": "account", "account_id": "account", "password": "fixture-secret"}),
            serde_json::json!({"mode": "key", "password": "fixture-secret"}),
            serde_json::json!({"mode": "none", "password": "fixture-secret"}),
            serde_json::json!({"mode": "key", "password": "fixture-secret", "has_password": true}),
        ] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id": "password-prefill", "name": "Password prefill", "type": "ssh",
                "host": "example.com", "username": "non-root", "auth": auth
            }))
            .expect("connection");
            let editor = connection_editor_from_saved(connection, false);
            if editor.password_source == ConnectionEditorPasswordSource::Direct
                && !editor.existing_password_locked
            {
                assert_eq!(editor.password.expose_secret(), "fixture-secret");
            } else {
                assert!(editor.password.is_empty());
            }
        }
    }

    #[test]
    fn connection_editor_preserves_locked_ciphertext_until_password_is_replaced() {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "locked-editor", "name": "Locked SSH", "type": "ssh",
            "host": "example.com", "username": "root",
            "auth": {"mode": "password", "password": "locked-ciphertext", "has_password": true}
        }))
        .expect("connection");
        let editor = connection_editor_from_saved(connection.clone(), false);
        assert!(editor.existing_password_locked);
        assert!(editor.password.is_empty());
        let saved = build_saved_connection_from_editor(&editor).expect("unchanged password");
        let auth = saved.auth.expect("auth");
        assert_eq!(auth.password.as_deref(), Some("locked-ciphertext"));
        assert!(auth.has_password);

        let mut editor = connection_editor_from_saved(connection, false);
        editor.password = "new-secret".to_string().into();
        editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
        let replaced = build_saved_connection_from_editor(&editor).expect("replacement password");
        let auth = replaced.auth.expect("auth");
        assert_eq!(auth.password.as_deref(), Some("new-secret"));
        assert!(!auth.has_password);
    }

    #[test]
    fn connection_password_edits_preserve_or_replace_or_remove_supported_saved_formats() {
        use crate::models::ConnectionPasswordEdit;

        for kind in ["ssh", "telnet", "rdp", "vnc"] {
            for locked in [false, true] {
                let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                    "id": "password-edits", "name": "Password edits", "type": kind,
                    "host": "example.test", "username": "user",
                    "auth": {"mode": "password", "password": "old", "has_password": locked}
                }))
                .unwrap();
                let mut editor = connection_editor_from_saved(connection, false);
                assert_eq!(editor.password.is_empty(), locked);
                assert_eq!(editor.password_edit, ConnectionPasswordEdit::Keep);

                editor.name = "Renamed".into();
                validate_editor_account(&editor, &[]).unwrap();
                let auth = build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap();
                assert_eq!(auth.password.as_deref(), Some("old"));
                assert_eq!(auth.has_password, locked);

                editor.password_edit = ConnectionPasswordEdit::Replace;
                editor.password = " new ".into();
                let auth = build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap();
                assert_eq!(auth.password.as_deref(), Some(" new "));
                assert!(!auth.has_password);

                editor.password = Default::default();
                editor.password_edit = ConnectionPasswordEdit::Remove;
                let auth = build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap();
                assert!(auth.password.is_none());
                assert!(!auth.has_password);

                editor.password_edit = ConnectionPasswordEdit::Keep;
                let auth = build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap();
                assert_eq!(auth.password.as_deref(), Some("old"));
                assert_eq!(auth.has_password, locked);
            }
        }
    }

    #[test]
    fn connection_editor_round_trip_preserves_ssh_agent_authentication() {
        let expected_endpoint = if cfg!(unix) {
            SshAgentEndpoint::WindowsOpenSsh
        } else {
            SshAgentEndpoint::Auto
        };
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-agent".to_string(),
            name: "Agent SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "root".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: false,
                auth_agent_endpoint: Some(expected_endpoint.clone()),
                auth_agent_policy: Default::default(),
                agent_forwarding_config: Some(nyaterm_core::SshAgentForwardingConfig {
                    enabled: true,
                    sources: nyaterm_core::SshAgentForwardingSources {
                        external_agent: true,
                        external_agent_endpoints: vec![expected_endpoint.clone()],
                        stored_keys: false,
                    },
                    policy: nyaterm_core::SshAgentForwardingPolicy::All,
                }),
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
                mode: "agent".to_string(),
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.auth_mode, "agent");
        assert!(editor.agent_forwarding_config.enabled);
        assert_eq!(editor.agent_endpoint, expected_endpoint);
        let saved = build_saved_connection_from_editor(&editor).expect("valid Agent connection");
        assert_eq!(saved.auth.as_ref().expect("auth settings").mode, "agent");
        assert!(matches!(
            saved.config,
            ConnectionType::Ssh {
                auth_agent_endpoint: Some(agent_endpoint),
                ..
            } if agent_endpoint == expected_endpoint
        ));
    }

    #[test]
    fn connection_editor_rejects_invalid_ssh_agent_endpoint_before_save() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-agent-invalid".to_string(),
            name: "Agent SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "root".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: false,
                auth_agent_endpoint: Some(SshAgentEndpoint::Auto),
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
                mode: "agent".to_string(),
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
        let mut editor = connection_editor_from_saved(connection, false);
        editor.agent_endpoint = SshAgentEndpoint::Environment {
            variable: "SSH=AUTH_SOCK".to_string(),
        };
        assert!(matches!(
            build_saved_connection_from_editor(&editor),
            Err(ConnectionEditorValidationError::SshAgentEndpoint(_))
        ));

        // A hidden endpoint draft must not block password authentication.
        editor.auth_mode = "password".to_string();
        assert!(build_saved_connection_from_editor(&editor).is_ok());
    }

    #[test]
    fn connection_editor_round_trip_preserves_ssh_encoding_sftp_and_algorithms() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-ssh".to_string(),
            name: "SSH".to_string(),
            config: ConnectionType::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: "root".to_string(),
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: false,
                auth_agent_endpoint: None,
                auth_agent_policy: Default::default(),
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
                encoding: "GBK".to_string(),
                dynamic_tab_title: false,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            recording: None,
            ssh_algorithms: Some(SshAlgorithmPreferences {
                mode: SshAlgorithmMode::Custom,
                kex: vec!["curve25519-sha256".to_string()],
                ciphers: vec!["aes128-ctr".to_string()],
                macs: vec!["hmac-sha2-256".to_string()],
                host_keys: vec!["ssh-ed25519".to_string()],
            }),
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: SshProfile::NetworkDevice,
            terminal_type: Some(SshTerminalType::Vt220),
            sftp: SftpSettings {
                compatibility_mode: false,
                pipeline_depth: None,
                extra: Default::default(),
                enabled: false,
                cwd_follow_mode: SftpCwdFollowMode::RcFile,
                shell_detection_timeout_ms: 5000,
                filename_encoding: "GB18030".to_string(),
            },
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        };

        for label in [
            "", "global", " GLOBAL ", " CP936 ", "GB2312", "sjis", "euckr", "unknown",
        ] {
            let mut legacy = connection.clone();
            if let ConnectionType::Ssh { encoding, .. } = &mut legacy.config {
                *encoding = label.into();
            }
            legacy.sftp.filename_encoding = label.into();
            let editor = connection_editor_from_saved(legacy.clone(), false);
            let saved = build_saved_connection_from_editor(&editor).unwrap();
            assert_eq!(saved.config, legacy.config);
            assert_eq!(saved.sftp, legacy.sftp);
        }
        let editor = connection_editor_from_saved(connection.clone(), false);
        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");

        assert_eq!(saved.ssh_algorithms, connection.ssh_algorithms);
        assert_eq!(saved.sftp, connection.sftp);
        assert_eq!(saved.ssh_profile, SshProfile::NetworkDevice);
        assert_eq!(saved.terminal_type, Some(SshTerminalType::Vt220));
        let mut invalid = editor.clone();
        invalid.ssh_algorithm_kex = vec!["not-a-kex".to_string()];
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::SshAlgorithms(
                nyaterm_transport::SshAlgorithmValidationError::Unsupported {
                    kind: nyaterm_transport::SshAlgorithmListKind::KeyExchange,
                    algorithm: "not-a-kex".to_string(),
                }
            )
        );
        match saved.config {
            ConnectionType::Ssh { encoding, .. } => assert_eq!(encoding, "GBK"),
            other => panic!("expected SSH connection, got {other:?}"),
        }

        let mut compatible = editor.clone();
        compatible.ssh_algorithm_mode = "compatible".to_string();
        compatible.ssh_algorithm_kex.clear();
        compatible.ssh_algorithm_ciphers.clear();
        compatible.ssh_algorithm_macs.clear();
        compatible.ssh_algorithm_host_keys.clear();
        assert_eq!(
            build_saved_connection_from_editor(&compatible)
                .expect("compatible connection")
                .ssh_algorithms,
            None
        );
    }

    #[test]
    fn short_rsa_opt_in_survives_editor_save_and_can_be_disabled() {
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({
            "name":"legacy", "type":"ssh", "host":"example.invalid", "ssh_profile":"network_device",
            "allow_short_rsa_host_keys":true, "future_field":{"v":7}
        }))
        .unwrap();
        let mut editor = connection_editor_from_saved(saved, false);
        assert!(editor.allow_short_rsa_host_keys);
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert!(saved.allow_short_rsa_host_keys);
        assert!(
            !build_default_session_settings(&editor)
                .unwrap()
                .allow_short_rsa_host_keys
        );
        editor.allow_short_rsa_host_keys = false;
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert!(!saved.allow_short_rsa_host_keys);
        assert!(
            serde_json::to_value(saved)
                .unwrap()
                .get("allow_short_rsa_host_keys")
                .is_none()
        );
    }

    #[test]
    fn connection_editor_round_trip_preserves_telnet_behavior() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-telnet".to_string(),
            name: "Telnet".to_string(),
            config: ConnectionType::Telnet {
                host: "device.local".to_string(),
                port: 2323,
                username: String::new(),
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: "ctrl_h".to_string(),
                raw_tcp_cli: true,
                enter_mode: "lf".to_string(),
                local_echo: true,
                local_line_edit: true,
                force_character_at_a_time: true,
                send_naws: false,
                send_sga: false,
                keep_alive_interval_secs: 45,
                auto_login: Default::default(),
                encoding: String::new(),
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: None,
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.telnet_keep_alive_interval_secs, "45");
        for invalid in ["", "-1", "1.5", "4294967296", "invalid"] {
            let mut invalid_editor = editor.clone();
            invalid_editor.telnet_keep_alive_interval_secs = invalid.into();
            assert_eq!(
                build_saved_connection_from_editor(&invalid_editor).unwrap_err(),
                ConnectionEditorValidationError::TelnetKeepAliveIntervalInvalid
            );
        }
        for valid in [0, 1, 60, u32::MAX] {
            let mut valid_editor = editor.clone();
            valid_editor.telnet_keep_alive_interval_secs = valid.to_string();
            let saved = build_saved_connection_from_editor(&valid_editor).unwrap();
            assert!(
                matches!(saved.config, ConnectionType::Telnet { keep_alive_interval_secs, .. } if keep_alive_interval_secs == valid)
            );
        }
        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
        let ConnectionType::Telnet {
            enter_mode,
            local_line_edit,
            force_character_at_a_time,
            send_naws,
            send_sga,
            keep_alive_interval_secs,
            ..
        } = saved.config
        else {
            panic!("expected telnet connection");
        };
        assert_eq!(enter_mode, "lf");
        assert!(local_line_edit);
        assert!(force_character_at_a_time);
        assert!(!send_naws);
        assert!(!send_sga);
        assert_eq!(keep_alive_interval_secs, 45);
    }

    #[test]
    fn old_windows_connections_preserve_clipboard_settings_through_editor_and_save() {
        for backend in ["windows", "active-x"] {
            for mode in ["text-only", "text-and-files", "disabled"] {
                for authentication in [None, Some("system"), Some("future-auth")] {
                    let mut document = serde_json::json!({
                        "id":"old-windows", "name":"Old Windows", "type":"rdp",
                        "backend":backend, "host":"example.invalid", "username":"user",
                        "security":{"certificate_policy":"strict"},
                        "clipboard":{"mode":mode}
                    });
                    if let Some(authentication) = authentication {
                        document["security"]["windows_authentication"] = authentication.into();
                    }
                    let stored: SavedConnection = serde_json::from_value(document).unwrap();
                    let original = serde_json::to_value(&stored).unwrap();
                    let editor = connection_editor_from_saved(stored.clone(), false);
                    assert_eq!(editor.rdp_clipboard.mode, mode);
                    assert_eq!(editor.rdp_security.certificate_policy, "strict");
                    assert_eq!(
                        editor.rdp_security.windows_authentication.as_deref(),
                        Some(authentication.unwrap_or("system"))
                    );
                    let saved = build_saved_connection_from_editor(&editor);
                    if authentication == Some("future-auth") {
                        assert_eq!(
                            saved.unwrap_err(),
                            ConnectionEditorValidationError::RdpWindowsAuthenticationRequired
                        );
                    } else {
                        let saved = serde_json::to_value(saved.unwrap()).unwrap();
                        assert_eq!(saved["clipboard"]["mode"], mode);
                        assert_eq!(saved["security"]["windows_authentication"], "system");
                        assert_eq!(saved["security"]["certificate_policy"], "strict");
                    }
                    assert_eq!(serde_json::to_value(&stored).unwrap(), original);
                }
            }
        }
    }

    #[test]
    fn connection_editor_round_trip_preserves_rdp_settings_and_auth_mode() {
        let expected_backend = "windows";
        let expected_security = RdpSecuritySettings {
            use_nla: false,
            certificate_policy: "strict".to_string(),
            windows_authentication: Some("system".into()),
            // Opposite of the default, so a silently re-defaulted field fails the assert.
            administrative_session: true,
        };
        let expected_display = RdpDisplaySettings {
            mode: "fixed".to_string(),
            width: 2560,
            height: 1440,
            color_depth: 24,
            // Every option differs from its default to detect re-defaulting.
            graphics_pipeline: true,
            display_wallpaper: false,
            display_themes: false,
            enable_font_smoothing: false,
            enable_desktop_composition: true,
            disable_full_window_drag: false,
            disable_menu_animations: false,
            disable_cursor_shadow: true,
            disable_cursor_blinking: true,
        };
        let expected_clipboard = RdpClipboardSettings {
            mode: "disabled".to_string(),
        };
        let expected_reconnect = RdpReconnectSettings {
            enabled: false,
            max_attempts: 17,
        };
        let expected_redirection = nyaterm_core::RdpRedirectionSettings {
            drives: true,
            drive_letters: "*".to_string(),
            custom_drive_path: String::new(),
            printers: true,
            ports: true,
            smartcards: true,
            microphone: true,
            webauthn: false,
            clipboard: false,
            audio: "remote".to_string(),
        };
        let expected_recording = ConnectionRecordingSettings {
            auto_start: Some(true),
            mode: Some(RecordingMode::Raw),
            path_template: Some("rdp/{session}.bin".to_string()),
            include_timestamps: Some(false),
            rotation: Some(RecordingRotationPolicy::Size { max_bytes: 4096 }),
        };
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-rdp".to_string(),
            name: "RDP".to_string(),
            config: ConnectionType::Rdp {
                host: "desktop.example.com".to_string(),
                port: 3390,
                username: "operator".to_string(),
                domain: "ACME".to_string(),
                backend: expected_backend.to_string(),
                security: expected_security.clone(),
                display: expected_display.clone(),
                clipboard: expected_clipboard.clone(),
                reconnect: expected_reconnect.clone(),
                redirection: expected_redirection.clone(),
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
            recording: Some(expected_recording.clone()),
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.kind, ConnectionKindTab::Rdp);
        assert_eq!(editor.domain, "ACME");
        assert_eq!(editor.auth_mode, "none");
        assert_eq!(editor.rdp_backend, expected_backend);

        let mut invalid = editor.clone();
        invalid.username.clear();
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::UsernameRequired
        );
        invalid.username = "operator".to_string();
        invalid.rdp_display.width = 639;
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::RdpDisplayWidthInvalid
        );
        invalid.rdp_display.width = 2560;
        invalid.rdp_display.height = 4321;
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::RdpDisplayHeightInvalid
        );
        invalid.rdp_display.height = 1440;
        invalid.rdp_reconnect.max_attempts = 21;
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::RdpReconnectAttemptsInvalid
        );

        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
        let ConnectionType::Rdp {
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
        } = saved.config
        else {
            panic!("expected RDP connection");
        };

        assert_eq!(backend, expected_backend);
        assert_eq!(host, "desktop.example.com");
        assert_eq!(port, 3390);
        assert_eq!(username, "operator");
        assert_eq!(domain, "ACME");
        assert_eq!(security, expected_security);
        assert_eq!(display, expected_display);
        assert_eq!(clipboard, expected_clipboard);
        assert_eq!(reconnect, expected_reconnect);
        assert_eq!(redirection, expected_redirection);
        assert_eq!(saved.auth.expect("auth settings").mode, "none");
        assert_eq!(saved.recording, Some(expected_recording));
    }

    #[test]
    fn a_browser_connection_keeps_its_login_certificate_policy_and_auth_mode() {
        // A saved console: an identity, a chosen saved password, and a
        // self-signed certificate the page needs accepted.
        let connection = serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id": "browser-login",
            "name": "switch",
            "type": "browser",
            "url": "https://192.168.1.1/",
            "username": "admin",
            "allow_invalid_certificates": true,
            "auth": { "mode": "password", "password_id": "ops" }
        }))
        .expect("decode");

        let mut editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.kind, ConnectionKindTab::Browser);
        // The generic default is `root`, which is what a saved console used to
        // reopen with no matter what was stored.
        assert_eq!(editor.username, "admin");
        assert_eq!(editor.auth_mode, "password");
        assert_eq!(editor.password_id.as_deref(), Some("ops"));
        assert!(editor.browser_allow_invalid_certificates);

        // An edit to the identity has to reach storage, and has to come back.
        editor.username = "operator".to_string();
        let saved = build_saved_connection_from_editor(&editor).expect("save");
        let ConnectionType::Browser {
            username,
            allow_invalid_certificates,
            ..
        } = &saved.config
        else {
            panic!("expected a browser connection");
        };
        assert_eq!(username, "operator");
        assert!(allow_invalid_certificates);
        let auth = saved.auth.clone().expect("auth settings");
        assert_eq!(auth.mode, "password");
        assert_eq!(auth.password_id.as_deref(), Some("ops"));

        let reopened = connection_editor_from_saved(saved, false);
        assert_eq!(reopened.username, "operator");
        assert_eq!(reopened.password_id.as_deref(), Some("ops"));

        // Turning authentication off keeps the identity but drops the password
        // reference: the record must not point at a secret the page no longer
        // uses.
        editor.auth_mode = "none".to_string();
        let saved = build_saved_connection_from_editor(&editor).expect("save");
        let auth = saved.auth.clone().expect("auth settings");
        assert_eq!(auth.mode, "none");
        assert!(auth.password_id.is_none());
        let reopened = connection_editor_from_saved(saved, false);
        assert_eq!(reopened.auth_mode, "none");
        assert_eq!(reopened.username, "operator");
    }

    #[test]
    fn connection_editor_round_trip_preserves_vnc_settings_and_auth_mode() {
        let expected_security = VncSecuritySettings {
            mode: "vnc-auth".to_string(),
        };
        let expected_display = VncDisplaySettings {
            scale_mode: "actual".to_string(),
        };
        let expected_clipboard = VncClipboardSettings { enabled: false };
        let expected_reconnect = VncReconnectSettings {
            enabled: false,
            max_attempts: 12,
        };
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-vnc".to_string(),
            name: "VNC".to_string(),
            config: ConnectionType::Vnc {
                username: String::new(),
                host: "desktop.example.com".to_string(),
                port: 5901,
                security: expected_security.clone(),
                display: expected_display.clone(),
                clipboard: expected_clipboard.clone(),
                reconnect: expected_reconnect.clone(),
                shared: false,
                view_only: true,
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(ConnectionAuth {
                mode: "password".to_string(),
                has_password: true,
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

        let editor = connection_editor_from_saved(connection, false);
        assert_eq!(editor.kind, ConnectionKindTab::Vnc);
        assert_eq!(editor.auth_mode, "password");
        assert_eq!(
            editor.password_source,
            ConnectionEditorPasswordSource::Direct
        );

        let mut invalid = editor.clone();
        invalid.vnc_reconnect.max_attempts = 21;
        assert_eq!(
            build_saved_connection_from_editor(&invalid).unwrap_err(),
            ConnectionEditorValidationError::VncReconnectAttemptsInvalid
        );

        let mut password_boundary = editor.clone();
        password_boundary.password_source = ConnectionEditorPasswordSource::Direct;
        password_boundary.password_edit = crate::models::ConnectionPasswordEdit::Replace;
        password_boundary.vnc_security.mode = "vnc_auth".to_string();
        password_boundary.password = "12345678".to_string().into();
        assert!(build_saved_connection_from_editor(&password_boundary).is_ok());
        for password in [" 12345678", "12345678 ", "\t12345678\t"] {
            password_boundary.password = password.into();
            assert_eq!(
                build_saved_connection_from_editor(&password_boundary).unwrap_err(),
                ConnectionEditorValidationError::VncPasswordTooLong
            );
        }
        password_boundary.password = "密码密码密".to_string().into();
        assert_eq!(
            build_saved_connection_from_editor(&password_boundary).unwrap_err(),
            ConnectionEditorValidationError::VncPasswordTooLong
        );
        // Existing secrets may predate these limits; an unrelated edit keeps them.
        password_boundary.password_edit = crate::models::ConnectionPasswordEdit::Keep;
        password_boundary.existing_password = Some(password_boundary.password.clone());
        assert!(build_saved_connection_from_editor(&password_boundary).is_ok());

        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
        let ConnectionType::Vnc {
            username,
            host,
            port,
            security,
            display,
            clipboard,
            reconnect,
            shared,
            view_only,
        } = saved.config
        else {
            panic!("expected VNC connection");
        };

        assert!(username.is_empty());
        assert_eq!(host, "desktop.example.com");
        assert_eq!(port, 5901);
        assert_eq!(security, expected_security);
        assert_eq!(display, expected_display);
        assert_eq!(clipboard, expected_clipboard);
        assert_eq!(reconnect, expected_reconnect);
        assert!(!shared);
        assert!(view_only);
        let saved_auth = saved.auth.expect("auth settings");
        assert_eq!(saved_auth.mode, "password");
        assert!(!saved_auth.has_password);
        assert!(saved_auth.password.is_none());
    }

    #[test]
    fn connection_editor_saves_telnet_username_password_and_encoding() {
        let connection = SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: "connection-telnet".to_string(),
            name: "Telnet".to_string(),
            config: ConnectionType::Telnet {
                host: "device.local".to_string(),
                port: 23,
                username: "operator".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: "del".to_string(),
                raw_tcp_cli: false,
                enter_mode: "cr".to_string(),
                local_echo: true,
                local_line_edit: true,
                force_character_at_a_time: false,
                send_naws: true,
                send_sga: true,
                keep_alive_interval_secs:
                    nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS,
                auto_login: Default::default(),
                encoding: "GB18030".to_string(),
            },
            group_id: None,
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: Some(ConnectionAuth {
                mode: "password".to_string(),
                password: Some("secret".to_string().into()),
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

        let editor = connection_editor_from_saved(connection, false);
        let saved = build_saved_connection_from_editor(&editor).expect("valid connection");

        match saved.config {
            ConnectionType::Telnet {
                username,
                encoding,
                local_echo,
                local_line_edit,
                ..
            } => {
                assert_eq!(username, "operator");
                assert_eq!(encoding, "GB18030");
                assert!(local_echo);
                assert!(local_line_edit);
            }
            other => panic!("expected Telnet connection, got {other:?}"),
        }
        assert_eq!(
            saved
                .auth
                .as_ref()
                .and_then(|auth| auth.password.as_deref()),
            Some("secret")
        );
    }
}

pub(super) fn non_empty_optional(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl NyaTermApp {
    pub(in crate::features) fn set_connection_editor_error(
        &mut self,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.set_editor_error(error.clone());
        self.shell.set_status(error);
        cx.notify();
    }

    pub(in crate::features) fn refresh_connection_auth_catalog(&mut self, cx: &mut Context<Self>) {
        self.submit_store_request(
            0,
            store_request(StoreDomain::Security, |store| {
                Ok((
                    store.list_ssh_keys()?,
                    store.list_otp_entries()?,
                    store.list_passwords()?,
                    store.list_credentials()?,
                ))
            }),
            |this, event, cx| match event.outcome {
                Ok(catalog) => {
                    this.security
                        .replace_catalog(catalog.0, catalog.1, catalog.2, catalog.3);
                    cx.notify();
                }
                Err(error) => {
                    let message = format!("failed to refresh authentication catalog: {error}");
                    this.shell.set_status(message.clone());
                    this.settings.update_store_status(message, false);
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(in crate::features) fn serial_ports_in_use(&self) -> std::collections::HashSet<String> {
        self.session.serial_ports_in_use(None, None)
    }

    pub(in crate::features) fn serial_port_in_use(&self, port_name: &str) -> bool {
        self.serial_ports_in_use().contains(port_name.trim())
    }

    pub(in crate::features) fn request_connection_serial_ports_refresh(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let manager = self.session.manager_handle();
        self.request_connection_serial_ports_refresh_with_loader(
            move || {
                manager
                    .list_serial_ports()
                    .map_err(|error| error.to_string())
            },
            cx,
        );
    }

    pub(in crate::features) fn request_connection_serial_ports_refresh_with_loader(
        &mut self,
        loader: impl FnOnce() -> Result<Vec<nyaterm_transport::SerialPortInfo>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.connection_state.begin_serial_ports_refresh() {
            return;
        }
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("connection-serial-ports", move |_| loader());
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(ports) => {
                        this.connection_state.replace_serial_ports(ports);
                        this.seed_serial_connect_prompt_device(cx);
                    }
                    Err(error) => this.connection_state.fail_serial_ports_refresh(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum ConnectionEditorToggle {
    AutoFillOtp,
    DynamicTabTitle,
    X11,
    AgentForwarding,
    AgentExternal,
    AgentStoredKeys,
    SftpEnabled,
    SftpCompatibilityMode,
    FtpAsciiMode,
    SshCompatibilityMode,
    AllowShortRsaHostKeys,
    RawTcp,
    /// Accept the page's certificate even when the platform does not trust it.
    BrowserAllowInvalidCertificates,
    LocalEcho,
    LocalLineEdit,
    ForceCharacterAtATime,
    SendNaws,
    SendSga,
    TelnetAutoLoginEnabled,
    TelnetAutoLoginSendWakeEnter,
    PostLogin,
    RdpUseNla,
    RdpAdministrativeSession,
    RdpRedirectDrives,
    RdpRedirectDriveLetter(char),
    RdpCustomDriveToggled,
    RdpRedirectPrinters,
    RdpRedirectPorts,
    RdpRedirectSmartcards,
    RdpRedirectMicrophone,
    RdpRedirectClipboard,
    RdpReconnect,
    RdpGraphicsPipeline,
    RdpDisplayWallpaper,
    RdpDisplayThemes,
    RdpFontSmoothing,
    RdpDesktopComposition,
    RdpFullWindowDrag,
    RdpMenuAnimations,
    RdpCursorShadow,
    RdpCursorBlinking,
    VncClipboard,
    VncReconnect,
    VncShared,
    VncViewOnly,
    SpiceRequireTls,
    SpiceDynamicResolution,
    SpiceFitWindow,
    SpiceViewOnly,
    SpiceAudio,
    SpiceFileTransfer,
    SpiceClipboardToGuest,
    SpiceClipboardFromGuest,
    RecordingUseGlobal,
    RecordingAutoStart,
}

#[cfg(test)]
mod account_edit_tests {
    use super::{
        ConnectionEditorValidationError, build_saved_connection_from_editor,
        connection_editor_from_saved,
    };
    use crate::models::ConnectionEditorPasswordSource;
    use nyaterm_core::SavedConnection;
    #[test]
    fn account_validation_uses_effective_username_and_preserves_missing_references() {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"account-test", "name":"Account", "type":"ssh", "host":"example.test", "username":"",
            "auth":{"mode":"password", "account_id":"ops", "password_source":"account"}
        })).unwrap();
        let mut editor = connection_editor_from_saved(connection, false);
        let mut account: nyaterm_core::SavedPassword = serde_json::from_value(
            serde_json::json!({"id":"ops", "name":"Ops", "username":"deploy"}),
        )
        .unwrap();
        account.has_password = true;
        assert!(super::validate_editor_account(&editor, &[account.clone()]).is_ok());
        assert_eq!(
            super::validate_editor_account(&editor, &[]),
            Err(ConnectionEditorValidationError::MissingAccount)
        );
        assert_eq!(editor.account_id.as_deref(), Some("ops"));
        account.username.clear();
        assert_eq!(
            super::validate_editor_account(&editor, &[account.clone()]),
            Err(ConnectionEditorValidationError::UsernameRequired)
        );
        editor.username = "manual".into();
        account.has_password = false;
        assert!(super::validate_editor_account(&editor, &[account.clone()]).is_ok());
        editor.password_source = ConnectionEditorPasswordSource::Ask;
        assert!(super::validate_editor_account(&editor, &[account.clone()]).is_ok());
        account.username = "deploy".into();
        editor.username_source = nyaterm_core::ConnectionUsernameSource::Connection;
        editor.username.clear();
        assert_eq!(
            super::validate_editor_account(&editor, &[account.clone()]),
            Err(ConnectionEditorValidationError::UsernameRequired)
        );
        editor.username = "manual".into();
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(
            saved.auth.unwrap().username_source,
            Some(nyaterm_core::ConnectionUsernameSource::Connection)
        );
        editor.username_source = nyaterm_core::ConnectionUsernameSource::Account;
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert!(saved.auth.unwrap().username_source.is_none());
        let mut unlinked = editor.clone();
        unlinked.account_id = None;
        unlinked.username_source = nyaterm_core::ConnectionUsernameSource::Connection;
        assert!(super::validate_editor_account(&unlinked, &[]).is_ok());
    }

    #[test]
    fn vnc_without_authentication_ignores_inactive_password_errors_and_keeps_the_draft() {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"vnc-draft", "name":"VNC", "type":"vnc", "host":"example.test", "port":5900,
            "auth":{"mode":"password", "password_id":"deleted-account"}
        }))
        .unwrap();
        let mut editor = connection_editor_from_saved(connection, false);
        editor.vnc_security.mode = "none".into();
        editor.password = "x".repeat(300).into();
        assert!(super::validate_editor_account(&editor, &[]).is_ok());
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        let auth = saved.auth.unwrap();
        assert_eq!(auth.mode, "none");
        assert!(auth.password.is_none());
        assert!(auth.password_id.is_none());
        assert_eq!(editor.password.len(), 300);
        editor.vnc_security.mode = "auto".into();
        assert_eq!(
            super::validate_editor_account(&editor, &[]),
            Err(ConnectionEditorValidationError::MissingAccount)
        );
    }

    #[test]
    fn ssh_authentication_tabs_retain_credentials_and_honor_explicit_password_edits() {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"active-auth-test", "name":"Active auth", "type":"ssh", "host":"example.test", "username":"user",
            "auth":{"mode":"password", "password_source":"connection", "password":"existing"}
        })).unwrap();
        let mut editor = connection_editor_from_saved(connection, false);
        editor.key_id = Some("saved-key".into());
        editor.password = "new-draft".into();
        editor.agent_endpoint = nyaterm_core::SshAgentEndpoint::Environment {
            variable: "FIXTURE_SSH_AGENT".into(),
        };
        for mode in ["none", "key", "agent", "password"] {
            editor.auth_mode = mode.into();
            let saved = build_saved_connection_from_editor(&editor).unwrap();
            assert!(
                matches!(&saved.config, nyaterm_core::ConnectionType::Ssh { auth_agent_endpoint: Some(endpoint), .. } if endpoint == &editor.agent_endpoint)
            );
            let auth = saved.auth.unwrap();
            assert_eq!(auth.mode, mode);
            assert_eq!(auth.password.as_deref(), Some("existing"));
            assert_eq!(auth.key_id.as_deref(), Some("saved-key"));
            assert_eq!(editor.password.expose_secret(), "new-draft");
            editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
            assert_eq!(
                build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap()
                    .password
                    .as_deref(),
                Some("new-draft")
            );
            editor.password_edit = crate::models::ConnectionPasswordEdit::Remove;
            assert!(
                build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap()
                    .password
                    .is_none()
            );
            editor.password_edit = crate::models::ConnectionPasswordEdit::Keep;
        }
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = crate::models::ConnectionPasswordEdit::Remove;
        assert!(
            build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap()
                .password
                .is_none()
        );
        editor.password_edit = crate::models::ConnectionPasswordEdit::Keep;
        editor.password = Default::default();
        assert_eq!(
            build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap()
                .password
                .as_deref(),
            Some("existing")
        );
    }
    #[test]
    fn mstsc_saves_without_unused_credentials_display_or_reconnect_validation() {
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"mstsc", "name":"System RDP", "type":"rdp", "backend":"mstsc",
            "host":"example.test", "username":"", "domain":"EXAMPLE",
            "auth":{"mode":"password", "password_id":"missing-account"},
            "security":{"use_nla":false, "certificate_policy":"future-policy", "windows_authentication":"future-auth"},
            "display":{"width":1, "height":1}, "reconnect":{"enabled":true, "max_attempts":21}
        })).unwrap();
        let editor = connection_editor_from_saved(original.clone(), false);
        assert!(super::validate_editor_account(&editor, &[]).is_ok());
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(saved.config, original.config);
        assert_eq!(saved.auth, original.auth);
        let mut embedded = editor;
        embedded.rdp_backend = "builtin".into();
        assert_eq!(
            build_saved_connection_from_editor(&embedded).unwrap_err(),
            ConnectionEditorValidationError::UsernameRequired
        );
    }

    #[test]
    fn mstsc_requires_a_valid_direct_target_without_discarding_network_settings() {
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"mstsc", "name":"System RDP", "type":"rdp", "backend":"mstsc", "host":"example.test"
        })).unwrap();
        let mut editor = connection_editor_from_saved(original, false);
        for (proxy, jump) in [(Some("proxy"), None), (None, Some("jump"))] {
            editor.proxy_id = proxy.map(str::to_owned);
            editor.proxy_jump_id = jump.map(str::to_owned);
            assert_eq!(
                build_saved_connection_from_editor(&editor).unwrap_err(),
                ConnectionEditorValidationError::RdpMstscRelayUnsupported
            );
            assert_eq!(editor.proxy_id.as_deref(), proxy);
            assert_eq!(editor.proxy_jump_id.as_deref(), jump);
        }
        editor.proxy_jump_id = None;
        editor.host = "example.test:3390".into();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::RdpMstscHostInvalid
        );
        editor.host = "example.test".into();
        for port in ["0", "65536", "invalid"] {
            editor.port = port.into();
            assert_eq!(
                build_saved_connection_from_editor(&editor).unwrap_err(),
                ConnectionEditorValidationError::PortInvalid
            );
        }
    }

    #[test]
    fn editing_an_unrelated_field_preserves_an_unknown_rdp_backend() {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"future-rdp", "name":"Remote desktop", "type":"rdp",
            "host":"example.invalid", "port":3389, "username":"user", "backend":"future-engine"
        }))
        .unwrap();
        let mut editor = connection_editor_from_saved(connection, false);
        editor.name = "Edited".into();
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert!(
            matches!(saved.config, nyaterm_core::ConnectionType::Rdp { backend, .. } if backend == "future-engine")
        );
    }

    #[test]
    fn legacy_local_password_override_keeps_its_source_until_account_is_reselected() {
        for kind in ["ssh", "telnet", "rdp", "vnc"] {
            for locked in [false, true] {
                let original: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
                        "id":"legacy", "name":"Legacy", "type":kind, "host":"example.test", "username":"user",
                        "auth":{"mode":"password", "account_id": if kind == "ssh" || kind == "telnet" { Some("account") } else { None }, "password_id":"account", "password":"local", "has_password":locked}
                    })).unwrap();
                let editor = super::connection_editor_from_saved(original, false);
                assert_eq!(
                    editor.password_source,
                    crate::models::ConnectionEditorPasswordSource::Direct
                );
                assert_eq!(editor.password.is_empty(), locked);
                let auth = super::build_saved_connection_from_editor(&editor)
                    .unwrap()
                    .auth
                    .unwrap();
                assert_eq!(auth.password.as_deref(), Some("local"));
                assert_eq!(auth.has_password, locked);
                assert_eq!(auth.saved_account_id(), Some("account"));
                assert!(!auth.uses_account_password());
            }
        }
    }

    #[test]
    fn password_only_account_references_survive_empty_passwords_and_report_missing_accounts() {
        for kind in ["ssh", "telnet", "rdp", "vnc"] {
            let original: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"account", "name":"Account", "type":kind, "host":"example.test", "username":"user",
                "auth":{"mode":"password", "password_id":"account"}
            }))
            .unwrap();
            let editor = super::connection_editor_from_saved(original, false);
            let account: nyaterm_core::SavedPassword = serde_json::from_value(serde_json::json!({
                "id":"account", "name":"Account", "username":"user", "has_password":false
            }))
            .unwrap();
            assert!(super::validate_editor_account(&editor, &[account]).is_ok());
            assert_eq!(
                super::validate_editor_account(&editor, &[]),
                Err(super::ConnectionEditorValidationError::MissingAccount)
            );
            let auth = super::build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert_eq!(auth.saved_account_id(), Some("account"));
            assert!(auth.password.is_none());
        }
    }

    /// A serial connection may defer its device to connect time, and only then
    /// may the saved port be empty.
    #[test]
    fn serial_editor_accepts_an_empty_port_only_while_the_device_is_asked_at_connect() {
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"serial", "name":"Board", "type":"serial",
            "port_name":"COM7", "baud_rate":115200
        }))
        .unwrap();
        let mut editor = connection_editor_from_saved(original, false);
        editor.serial_port.clear();
        assert!(matches!(
            build_saved_connection_from_editor(&editor),
            Err(ConnectionEditorValidationError::SerialPortRequired)
        ));

        editor.serial_prompt_port = true;
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        let nyaterm_core::ConnectionType::Serial {
            port_name,
            baud_rate,
            connect_prompt,
            ..
        } = &saved.config
        else {
            panic!("serial connection expected");
        };
        assert_eq!(port_name, "");
        assert_eq!(*baud_rate, 115200);
        assert_eq!(
            *connect_prompt,
            nyaterm_core::models::connection::SerialConnectPrompt {
                port: true,
                baud_rate: false,
            }
        );

        // The intent has to survive being reopened, otherwise the connection
        // silently loses its prompt on the next save.
        let reopened = connection_editor_from_saved(saved, false);
        assert!(reopened.serial_prompt_port);
        assert!(!reopened.serial_prompt_baud_rate);
        assert!(reopened.serial_port.is_empty());

        // Asking only for the baud rate keeps the device mandatory.
        let mut baud_only = connection_editor_from_saved(
            serde_json::from_value(serde_json::json!({
                "id":"serial", "name":"Board", "type":"serial",
                "port_name":"", "baud_rate":9600, "connect_prompt":{"baud_rate":true}
            }))
            .unwrap(),
            false,
        );
        assert!(baud_only.serial_prompt_baud_rate);
        assert!(matches!(
            build_saved_connection_from_editor(&baud_only),
            Err(ConnectionEditorValidationError::SerialPortRequired)
        ));
        baud_only.serial_port = "COM3".into();
        let saved = build_saved_connection_from_editor(&baud_only).unwrap();
        let nyaterm_core::ConnectionType::Serial { connect_prompt, .. } = &saved.config else {
            panic!("serial connection expected");
        };
        assert_eq!(
            *connect_prompt,
            nyaterm_core::models::connection::SerialConnectPrompt {
                port: false,
                baud_rate: true,
            }
        );

        // Turning the prompts back off restores the device requirement, so the
        // editor cannot save a connection that nothing can open.
        baud_only.serial_port.clear();
        baud_only.serial_prompt_baud_rate = false;
        assert!(matches!(
            build_saved_connection_from_editor(&baud_only),
            Err(ConnectionEditorValidationError::SerialPortRequired)
        ));
    }

    /// An unnamed serial connection is titled the way a quick serial link is —
    /// device and rate. A connection that picks the device later still gets a
    /// title the list can show instead of a blank row.
    #[test]
    fn an_unnamed_serial_connection_is_titled_after_its_device() {
        for (port_name, expected) in [
            ("COM7", "COM7 @ 115200"),
            (r"\\.\COM10", "COM10 @ 115200"),
            ("/dev/ttyUSB0", "ttyUSB0 @ 115200"),
        ] {
            let editor = connection_editor_from_saved(
                serde_json::from_value(serde_json::json!({
                    "id":"serial", "name":"", "type":"serial",
                    "port_name": port_name, "baud_rate":115200
                }))
                .unwrap(),
                false,
            );
            assert_eq!(
                build_saved_connection_from_editor(&editor).unwrap().name,
                expected,
                "{port_name}"
            );
        }

        let deferred = connection_editor_from_saved(
            serde_json::from_value(serde_json::json!({
                "id":"serial", "name":"", "type":"serial",
                "port_name":"", "baud_rate":115200, "connect_prompt":{"port":true}
            }))
            .unwrap(),
            false,
        );
        assert_eq!(
            build_saved_connection_from_editor(&deferred).unwrap().name,
            "Serial"
        );
    }
}

#[cfg(test)]
mod agent_login_policy_tests {
    use super::{
        ConnectionEditorValidationError, build_saved_connection_from_editor,
        connection_editor_from_saved,
    };
    use nyaterm_core::{ConnectionType, SavedConnection};

    #[test]
    fn ssh_and_mosh_editor_preserve_login_policy_across_auth_mode_changes() {
        for kind in ["ssh", "mosh", "et"] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"agent-login", "name":"Agent login", "type":kind, "host":"example.test", "username":"test",
                "auth":{"mode":"agent"},
                "auth_agent_policy":{"mode":"allowlist","fingerprints":[format!("SHA256:{}", "A".repeat(43))]}
            })).unwrap();
            let mut editor = connection_editor_from_saved(connection, false);
            let expected = editor.agent_auth_policy.clone();
            for auth_mode in ["agent", "password", "agent"] {
                editor.auth_mode = auth_mode.into();
                let saved = build_saved_connection_from_editor(&editor).unwrap();
                let ConnectionType::Ssh {
                    auth_agent_policy, ..
                } = saved.config.ssh_bootstrap_config()
                else {
                    panic!("SSH expected")
                };
                assert_eq!(auth_agent_policy, expected);
            }
            editor.agent_auth_policy =
                nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy::Allowlist {
                    fingerprints: Vec::new(),
                };
            assert!(matches!(
                build_saved_connection_from_editor(&editor),
                Err(ConnectionEditorValidationError::SshAgentAuthPolicy)
            ));
        }
    }
}
