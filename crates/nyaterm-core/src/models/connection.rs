pub mod agent_auth;
pub mod agent_endpoints;
pub mod serial_prompt;
pub mod validation;

use self::agent_auth::SshAgentAuthPolicy;

use crate::models::android::{AdbDeviceSelector, AndroidScreenSettings, default_android_directory};
use serde::{Deserialize, Serialize};

use super::{
    SavedConnection, default_backspace_mode_serial, default_backspace_mode_ssh,
    default_backspace_mode_telnet, default_baud_rate, default_data_bits,
    default_ftp_connect_timeout_ms, default_ftp_filename_encoding_mode, default_ftp_passive_mode,
    default_ftp_port, default_ftp_security_mode, default_ftp_tls_version, default_parity,
    default_rdp_audio_mode, default_rdp_backend, default_rdp_certificate_policy,
    default_rdp_clipboard_mode, default_rdp_color_depth, default_rdp_display_mode,
    default_rdp_height, default_rdp_port, default_rdp_reconnect_attempts, default_rdp_width,
    default_sftp_shell_detection_timeout_ms, default_ssh_port, default_ssh_user, default_stop_bits,
    default_telnet_auto_login_timeout_ms, default_telnet_enter_mode, default_telnet_port,
    default_true, default_vnc_port, default_vnc_reconnect_attempts, default_vnc_scale_mode,
    default_vnc_security_mode, deserialize_rdp_backend, is_default_ftp_security_mode,
    is_default_ftp_tls_version, is_default_sftp_shell_detection_timeout_ms,
    is_default_telnet_auto_login_config, serialize_rdp_backend,
};

/// Default TCP idle interval for Telnet socket keepalive, in seconds.
pub const DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS: u32 = 60;

fn default_telnet_keep_alive_interval_secs() -> u32 {
    DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS
}

fn is_default_telnet_keep_alive_interval_secs(value: &u32) -> bool {
    *value == DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SerialFlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

impl SerialFlowControl {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Software => "software",
            Self::Hardware => "hardware",
        }
    }
}

fn is_default_serial_flow_control(value: &SerialFlowControl) -> bool {
    *value == SerialFlowControl::None
}

/// Opt-in connect-time questions for a serial connection.
///
/// Both flags default to `false`, so stored connections keep opening with their
/// saved port and baud rate. When `port` is set the saved `port_name` is only a
/// hint (it may even be empty, which is what cloud sync produces for imported
/// records) and the desktop asks for the real device on every connect. When
/// `baud_rate` is set the saved value becomes the default offered by that
/// dialog. Settings stay out of the transport contract: the desktop resolves a
/// prompt into a concrete `SerialSessionConfig` before scheduling a start.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SerialConnectPrompt {
    #[serde(default, skip_serializing_if = "is_false")]
    pub port: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub baud_rate: bool,
}

impl SerialConnectPrompt {
    /// True when the connection never asks and always uses its saved values.
    pub fn is_disabled(&self) -> bool {
        !self.port && !self.baud_rate
    }

    pub fn asks_anything(&self) -> bool {
        self.port || self.baud_rate
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiExecutionProfile {
    #[default]
    Auto,
    Posix,
    Powershell,
    Cmd,
    SendOnly,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SshAlgorithmMode {
    #[default]
    Compatible,
    Secure,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SshAlgorithmPreferences {
    #[serde(default)]
    pub mode: SshAlgorithmMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kex: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ciphers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SshProfile {
    #[default]
    Standard,
    NetworkDevice,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum SshTerminalType {
    #[default]
    #[serde(rename = "xterm-256color")]
    Xterm256Color,
    #[serde(rename = "xterm")]
    Xterm,
    #[serde(rename = "vt100")]
    Vt100,
    #[serde(rename = "vt220")]
    Vt220,
    #[serde(rename = "ansi")]
    Ansi,
    #[serde(rename = "linux")]
    Linux,
}

impl SshTerminalType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Xterm256Color => "xterm-256color",
            Self::Xterm => "xterm",
            Self::Vt100 => "vt100",
            Self::Vt220 => "vt220",
            Self::Ansi => "ansi",
            Self::Linux => "linux",
        }
    }
}

pub fn default_terminal_type_for_profile(profile: SshProfile) -> SshTerminalType {
    match profile {
        SshProfile::Standard => SshTerminalType::Xterm256Color,
        SshProfile::NetworkDevice => SshTerminalType::Vt100,
    }
}

pub fn resolve_ssh_terminal_type(
    profile: SshProfile,
    terminal_type: Option<SshTerminalType>,
) -> SshTerminalType {
    terminal_type.unwrap_or_else(|| default_terminal_type_for_profile(profile))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SftpCwdFollowMode {
    Off,
    #[default]
    ShellIntegration,
    RcFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SshAgentEndpoint {
    #[default]
    Auto,
    Environment {
        variable: String,
    },
    UnixSocket {
        path: String,
    },
    Pageant,
    WindowsOpenSsh,
}

/// Structural validation errors for persisted SSH Agent settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAgentEndpointValidationError {
    /// The environment variable name or Unix socket path is empty.
    Empty,
    /// The value contains a forbidden separator or NUL byte.
    Invalid,
    /// The value exceeds its compatibility limit.
    TooLong,
    /// The forwarding endpoint count exceeds the limit.
    TooManyEndpoints,
    /// A forwarding endpoint is duplicated after normalization.
    DuplicateEndpoint,
    /// The allowlist identity count exceeds the limit.
    TooManyIdentities,
    /// A fingerprint is empty or too long.
    InvalidFingerprint,
    /// An allowlist fingerprint is duplicated.
    DuplicateFingerprint,
}

/// Unix socket path limit retained from the Tauri persistence contract.
///
/// Runtime platform support is checked by the transport layer. Persistence
/// must retain foreign-platform settings instead of silently discarding them.
const SSH_AGENT_UNIX_SOCKET_PATH_MAX_LENGTH: usize = 4096;

/// Validates the persistable shape without probing endpoint availability.
///
pub fn validate_ssh_agent_endpoint(
    endpoint: &SshAgentEndpoint,
) -> Result<(), SshAgentEndpointValidationError> {
    match endpoint {
        SshAgentEndpoint::Environment { variable } => {
            let variable = variable.trim().trim_start_matches('$').trim();
            if variable.is_empty() {
                return Err(SshAgentEndpointValidationError::Empty);
            }
            if variable.contains('=') || variable.contains('\0') {
                return Err(SshAgentEndpointValidationError::Invalid);
            }
            if variable.len() > 255 {
                return Err(SshAgentEndpointValidationError::TooLong);
            }
        }
        SshAgentEndpoint::UnixSocket { path } => {
            if path.trim().is_empty() {
                return Err(SshAgentEndpointValidationError::Empty);
            }
            if path.contains('\0') {
                return Err(SshAgentEndpointValidationError::Invalid);
            }
            if path.len() > SSH_AGENT_UNIX_SOCKET_PATH_MAX_LENGTH {
                return Err(SshAgentEndpointValidationError::TooLong);
            }
        }
        SshAgentEndpoint::Auto | SshAgentEndpoint::Pageant | SshAgentEndpoint::WindowsOpenSsh => {}
    }
    Ok(())
}

/// Returns whether an endpoint type can run on the current desktop platform.
pub fn ssh_agent_endpoint_supported_on_current_platform(endpoint: &SshAgentEndpoint) -> bool {
    match endpoint {
        SshAgentEndpoint::Auto => cfg!(any(unix, windows)),
        SshAgentEndpoint::Environment { .. } | SshAgentEndpoint::UnixSocket { .. } => cfg!(unix),
        SshAgentEndpoint::Pageant | SshAgentEndpoint::WindowsOpenSsh => cfg!(windows),
    }
}

/// Falls back to `Auto` for invalid or unsupported endpoint values.
pub fn normalize_ssh_agent_endpoint(endpoint: SshAgentEndpoint) -> SshAgentEndpoint {
    if ssh_agent_endpoint_supported_on_current_platform(&endpoint)
        && validate_ssh_agent_endpoint(&endpoint).is_ok()
    {
        endpoint
    } else {
        SshAgentEndpoint::Auto
    }
}

/// Maximum number of persisted external Agent endpoints.
pub const MAX_SSH_AGENT_FORWARDING_ENDPOINTS: usize = 16;
/// Shared identity response and allowlist limit.
pub const MAX_SSH_AGENT_FORWARDING_IDENTITIES: usize = 1024;

/// External and stored-key forwarding sources.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshAgentForwardingSources {
    #[serde(default)]
    pub external_agent: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_agent_endpoints: Vec<SshAgentEndpoint>,
    #[serde(default = "default_true")]
    pub stored_keys: bool,
}

impl Default for SshAgentForwardingSources {
    fn default() -> Self {
        Self {
            external_agent: false,
            external_agent_endpoints: Vec::new(),
            stored_keys: true,
        }
    }
}

/// Identity exposure policy for Agent forwarding.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SshAgentForwardingPolicy {
    Allowlist {
        #[serde(default)]
        fingerprints: Vec<String>,
    },
    All,
}

impl Default for SshAgentForwardingPolicy {
    fn default() -> Self {
        Self::Allowlist {
            fingerprints: Vec::new(),
        }
    }
}

/// SSH Agent forwarding configuration, independent from login authentication.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SshAgentForwardingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub sources: SshAgentForwardingSources,
    #[serde(default)]
    pub policy: SshAgentForwardingPolicy,
}

/// Returns a normalized comparison key without exposing secret values.
pub fn ssh_agent_endpoint_key(endpoint: &SshAgentEndpoint) -> String {
    match endpoint {
        SshAgentEndpoint::Auto if cfg!(unix) => "environment:SSH_AUTH_SOCK".to_string(),
        SshAgentEndpoint::Auto => "auto".to_string(),
        SshAgentEndpoint::Environment { variable } => format!(
            "environment:{}",
            normalize_ssh_agent_environment_variable(variable)
                .unwrap_or_else(|| variable.trim().to_string())
        ),
        SshAgentEndpoint::UnixSocket { path } => format!("unix_socket:{path}"),
        SshAgentEndpoint::Pageant => "pageant".to_string(),
        SshAgentEndpoint::WindowsOpenSsh => "windows_open_ssh".to_string(),
    }
}

fn normalize_ssh_agent_environment_variable(value: &str) -> Option<String> {
    let variable = value.trim().trim_start_matches('$').trim();
    if variable.is_empty() || variable.contains('=') || variable.contains('\0') {
        return None;
    }
    Some(variable.to_string())
}

/// Validates cross-platform structure without requiring local endpoint support.
pub fn validate_ssh_agent_forwarding_shape(
    config: &SshAgentForwardingConfig,
) -> Result<(), SshAgentEndpointValidationError> {
    if config.sources.external_agent_endpoints.len() > MAX_SSH_AGENT_FORWARDING_ENDPOINTS {
        return Err(SshAgentEndpointValidationError::TooManyEndpoints);
    }

    let mut endpoint_keys = std::collections::HashSet::new();
    for endpoint in &config.sources.external_agent_endpoints {
        validate_ssh_agent_endpoint(endpoint)?;
        if !endpoint_keys.insert(ssh_agent_endpoint_key(endpoint)) {
            return Err(SshAgentEndpointValidationError::DuplicateEndpoint);
        }
    }

    if let SshAgentForwardingPolicy::Allowlist { fingerprints } = &config.policy {
        if fingerprints.len() > MAX_SSH_AGENT_FORWARDING_IDENTITIES {
            return Err(SshAgentEndpointValidationError::TooManyIdentities);
        }
        let mut seen = std::collections::HashSet::new();
        for fingerprint in fingerprints {
            if fingerprint.is_empty() || fingerprint.len() > 255 {
                return Err(SshAgentEndpointValidationError::InvalidFingerprint);
            }
            if !seen.insert(fingerprint) {
                return Err(SshAgentEndpointValidationError::DuplicateFingerprint);
            }
        }
    }
    Ok(())
}

/// Validates forwarding persistence while preserving foreign-platform values.
pub fn validate_ssh_agent_forwarding_config(
    config: &SshAgentForwardingConfig,
) -> Result<(), SshAgentEndpointValidationError> {
    validate_ssh_agent_forwarding_shape(config)
}

/// Migrates legacy GPUI/Tauri fields to the canonical Agent configuration.
///
/// Migration is idempotent and canonical configuration always takes precedence.
pub fn migrate_legacy_ssh_agent_settings(connection: &mut SavedConnection) -> bool {
    let auth_mode = connection.auth.as_ref().map(|auth| auth.mode.as_str());
    let ConnectionType::Ssh {
        auth_agent_endpoint,
        legacy_agent_forwarding,
        agent_forwarding_config,
        ..
    } = &mut connection.config
    else {
        return false;
    };

    let mut changed = false;
    if agent_forwarding_config.is_none() && *legacy_agent_forwarding == Some(true) {
        let endpoint = auth_agent_endpoint.clone().unwrap_or_default();
        agent_forwarding_config.replace(SshAgentForwardingConfig {
            enabled: true,
            sources: SshAgentForwardingSources {
                external_agent: true,
                external_agent_endpoints: vec![endpoint],
                stored_keys: false,
            },
            policy: SshAgentForwardingPolicy::All,
        });
        changed = true;
    }

    if legacy_agent_forwarding.take().is_some() {
        changed = true;
    }
    // Authentication selection must not discard a saved endpoint for later reuse.
    if auth_mode == Some("agent") && auth_agent_endpoint.is_none() {
        auth_agent_endpoint.replace(SshAgentEndpoint::Auto);
        changed = true;
    }
    changed
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SftpSettings {
    #[serde(default, skip_serializing_if = "is_false")]
    pub compatibility_mode: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub cwd_follow_mode: SftpCwdFollowMode,
    #[serde(
        default = "default_sftp_shell_detection_timeout_ms",
        skip_serializing_if = "is_default_sftp_shell_detection_timeout_ms"
    )]
    pub shell_detection_timeout_ms: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filename_encoding: String,
    #[serde(
        default,
        deserialize_with = "deserialize_sftp_pipeline_depth",
        skip_serializing_if = "Option::is_none"
    )]
    pub pipeline_depth: Option<u32>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for SftpSettings {
    fn default() -> Self {
        Self {
            compatibility_mode: false,
            pipeline_depth: None,
            extra: Default::default(),
            enabled: true,
            cwd_follow_mode: SftpCwdFollowMode::ShellIntegration,
            shell_detection_timeout_ms: default_sftp_shell_detection_timeout_ms(),
            filename_encoding: String::new(),
        }
    }
}

pub const MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS: u64 = 100;
pub const MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS: u64 = 60_000;

pub fn validate_sftp_settings(settings: &SftpSettings) -> Result<(), String> {
    if !(MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS..=MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS)
        .contains(&settings.shell_detection_timeout_ms)
    {
        return Err(format!(
            "SFTP shell detection timeout must be between {} and {} ms",
            MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS, MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TelnetAutoLoginConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub send_wake_enter: bool,
    #[serde(default = "default_telnet_auto_login_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username_prompt_regex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_prompt_regex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_prompt_regex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_prompt_regex: Option<String>,
    #[serde(default)]
    pub max_retries: u8,
}

impl Default for TelnetAutoLoginConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            send_wake_enter: true,
            timeout_ms: default_telnet_auto_login_timeout_ms(),
            username_prompt_regex: None,
            password_prompt_regex: None,
            success_prompt_regex: None,
            failure_prompt_regex: None,
            max_retries: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectionType {
    Et {
        host: String,
        #[serde(default = "default_ssh_port")]
        port: u16,
        #[serde(default = "default_ssh_user")]
        username: String,
        #[serde(default = "default_backspace_mode_ssh")]
        backspace_mode: String,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_agent_endpoint: Option<SshAgentEndpoint>,
        #[serde(default, skip_serializing_if = "SshAgentAuthPolicy::is_all")]
        auth_agent_policy: SshAgentAuthPolicy,
        #[serde(default, skip_serializing_if = "is_false")]
        dynamic_tab_title: bool,
        #[serde(default)]
        et: crate::et::EtSettings,
        #[serde(default)]
        encoding: String,
    },
    Mosh {
        host: String,
        #[serde(default = "default_ssh_port")]
        port: u16,
        #[serde(default = "default_ssh_user")]
        username: String,
        #[serde(default = "default_backspace_mode_ssh")]
        backspace_mode: String,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_agent_endpoint: Option<SshAgentEndpoint>,
        #[serde(default, skip_serializing_if = "SshAgentAuthPolicy::is_all")]
        auth_agent_policy: SshAgentAuthPolicy,
        #[serde(default, skip_serializing_if = "is_false")]
        dynamic_tab_title: bool,
        #[serde(default)]
        mosh: crate::mosh::MoshSettings,
    },
    Adb {
        device: AdbDeviceSelector,
        #[serde(default = "default_android_directory")]
        directory: String,
        #[serde(default)]
        screen: AndroidScreenSettings,
    },
    Ssh {
        host: String,
        #[serde(default = "default_ssh_port")]
        port: u16,
        #[serde(default = "default_ssh_user")]
        username: String,
        #[serde(default = "default_backspace_mode_ssh")]
        backspace_mode: String,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default)]
        x11_forwarding: bool,
        #[serde(
            default,
            alias = "agent_endpoint",
            skip_serializing_if = "Option::is_none"
        )]
        auth_agent_endpoint: Option<SshAgentEndpoint>,
        #[serde(default, skip_serializing_if = "SshAgentAuthPolicy::is_all")]
        auth_agent_policy: SshAgentAuthPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_forwarding_config: Option<SshAgentForwardingConfig>,
        #[serde(rename = "agent_forwarding", default, skip_serializing)]
        legacy_agent_forwarding: Option<bool>,
        #[serde(default)]
        encoding: String,
        #[serde(default, skip_serializing_if = "is_false")]
        dynamic_tab_title: bool,
    },
    LocalTerminal {
        #[serde(default)]
        shell_path: String,
        #[serde(default)]
        shell_args: String,
        #[serde(default)]
        working_dir: Option<String>,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default)]
        encoding: String,
        #[serde(default, skip_serializing_if = "is_false")]
        dynamic_tab_title: bool,
    },
    Telnet {
        host: String,
        #[serde(default = "default_telnet_port")]
        port: u16,
        #[serde(default)]
        username: String,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default = "default_backspace_mode_telnet")]
        backspace_mode: String,
        #[serde(default)]
        raw_tcp_cli: bool,
        #[serde(default = "default_telnet_enter_mode")]
        enter_mode: String,
        #[serde(default)]
        local_echo: bool,
        #[serde(default)]
        local_line_edit: bool,
        #[serde(default)]
        force_character_at_a_time: bool,
        #[serde(default = "default_true")]
        send_naws: bool,
        #[serde(default = "default_true")]
        send_sga: bool,
        #[serde(
            default = "default_telnet_keep_alive_interval_secs",
            skip_serializing_if = "is_default_telnet_keep_alive_interval_secs"
        )]
        keep_alive_interval_secs: u32,
        #[serde(default, skip_serializing_if = "is_default_telnet_auto_login_config")]
        auto_login: TelnetAutoLoginConfig,
        #[serde(default)]
        encoding: String,
    },
    Serial {
        /// Saved device hint. Empty means "no port chosen yet" and is only
        /// reachable when `connect_prompt.port` asks for one at connect time.
        #[serde(default)]
        port_name: String,
        #[serde(default = "default_baud_rate")]
        baud_rate: u32,
        #[serde(default = "default_data_bits")]
        data_bits: u8,
        #[serde(default = "default_parity")]
        parity: String,
        #[serde(default, skip_serializing_if = "is_default_serial_flow_control")]
        flow_control: SerialFlowControl,
        #[serde(default = "default_stop_bits")]
        stop_bits: String,
        #[serde(default, skip_serializing_if = "SerialConnectPrompt::is_disabled")]
        connect_prompt: SerialConnectPrompt,
        #[serde(default)]
        ai_execution_profile: AiExecutionProfile,
        #[serde(default = "default_backspace_mode_serial")]
        backspace_mode: String,
        #[serde(default)]
        encoding: String,
        /// Ignore remote ANSI foreground/background colors and inverse video
        /// while keeping the rest of the terminal control sequences active.
        #[serde(default, skip_serializing_if = "is_false")]
        disable_raw_colors: bool,
    },
    Rdp {
        host: String,
        #[serde(default = "default_rdp_port")]
        port: u16,
        #[serde(default)]
        username: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        domain: String,
        /// Explicit client: `builtin`, `windows`, or external `mstsc`; unknown names are retained.
        #[serde(
            default = "default_rdp_backend",
            deserialize_with = "deserialize_rdp_backend",
            serialize_with = "serialize_rdp_backend"
        )]
        backend: String,
        #[serde(default)]
        security: RdpSecuritySettings,
        #[serde(default)]
        display: RdpDisplaySettings,
        #[serde(default)]
        clipboard: RdpClipboardSettings,
        #[serde(default)]
        redirection: RdpRedirectionSettings,
        #[serde(default)]
        reconnect: RdpReconnectSettings,
        /// Exchange the physical Command and Control keys while an RDP session
        /// runs on macOS, so the Command chord reaches the guest as Control.
        ///
        /// The flag is kept on every platform because the setting travels with
        /// the connection through cloud sync; only macOS offers the switch.
        #[serde(default, skip_serializing_if = "is_false")]
        swap_control_command: bool,
    },
    Spice {
        endpoint: crate::spice::settings::SpiceEndpoint,
        #[serde(default)]
        username: String,
        #[serde(default)]
        settings: crate::spice::settings::SpiceSettings,
    },
    Vnc {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        username: String,
        host: String,
        #[serde(default = "default_vnc_port")]
        port: u16,
        #[serde(default)]
        security: VncSecuritySettings,
        #[serde(default)]
        display: VncDisplaySettings,
        #[serde(default)]
        clipboard: VncClipboardSettings,
        #[serde(default)]
        reconnect: VncReconnectSettings,
        #[serde(default = "default_true")]
        shared: bool,
        #[serde(default)]
        view_only: bool,
    },
    Ftp {
        host: String,
        #[serde(default = "default_ftp_port")]
        port: u16,
        #[serde(default)]
        username: String,
        #[serde(default)]
        initial_directory: String,
        #[serde(default)]
        local_initial_directory: String,
        #[serde(default = "default_ftp_passive_mode")]
        passive_mode: String,
        #[serde(default = "default_ftp_filename_encoding_mode")]
        ftp_filename_encoding_mode: String,
        #[serde(default)]
        ftp_filename_encoding: String,
        /// Keep the control and data channels on the FTP transfer type that
        /// matches the local text files instead of always using binary.
        #[serde(default, skip_serializing_if = "is_false")]
        ftp_ascii_mode: bool,
        /// `none` for plain FTP, `explicit` for FTPS through `AUTH TLS`.
        #[serde(
            default = "default_ftp_security_mode",
            skip_serializing_if = "is_default_ftp_security_mode"
        )]
        ftp_security_mode: String,
        /// `auto` keeps the TLS backend defaults; the other values pin the
        /// minimum and maximum protocol version to the selected one.
        #[serde(
            default = "default_ftp_tls_version",
            skip_serializing_if = "is_default_ftp_tls_version"
        )]
        ftp_tls_version: String,
        #[serde(default = "default_ftp_connect_timeout_ms")]
        connect_timeout_ms: u64,
    },
    /// A file-transfer-only SSH session.
    ///
    /// The transport is the ordinary SSH connection; the start path forces
    /// [`crate::models::ssh_runtime::SshRuntimeMode::Sftp`] so no shell or PTY is
    /// requested. SFTP tuning (compatibility mode, pipeline depth, filename
    /// encoding) lives on [`crate::SavedConnection::sftp`] like every other
    /// SSH-backed protocol, and is always enabled for this type.
    Sftp {
        host: String,
        #[serde(default = "default_ssh_port")]
        port: u16,
        #[serde(default = "default_ssh_user")]
        username: String,
        /// Remote directory the file browser opens at. Empty means the login
        /// directory reported by the server.
        #[serde(default)]
        initial_directory: String,
        /// Local directory for the right pane. Empty keeps the default.
        #[serde(default)]
        local_initial_directory: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_agent_endpoint: Option<SshAgentEndpoint>,
        #[serde(default, skip_serializing_if = "SshAgentAuthPolicy::is_all")]
        auth_agent_policy: SshAgentAuthPolicy,
        #[serde(default)]
        encoding: String,
    },
    /// A saved web console address.
    ///
    /// Every field except `url` is optional so a record written before a field
    /// existed still decodes, and `open_mode` keeps unknown values verbatim the
    /// same way `Rdp::backend` does.
    Browser {
        url: String,
        /// `auto` | `embedded` | `external`. Unknown values resolve to `auto`.
        #[serde(default)]
        open_mode: String,
        #[serde(default)]
        username: String,
        #[serde(default)]
        auto_type: BrowserAutoType,
        /// Accept the server certificate even though the platform does not
        /// trust its issuer.
        ///
        /// Appliance consoles (switches, BMCs, hypervisor hosts) routinely
        /// serve a self-signed certificate, and WebView2 refuses those outright
        /// with `CERTIFICATE_IS_INVALID`, leaving a blank page and no way in.
        /// Opt-in per connection: accepting an untrusted certificate is a
        /// decision about one site, never a default for every page.
        #[serde(default, skip_serializing_if = "is_false")]
        allow_invalid_certificates: bool,
    },
}

fn default_browser_auto_type_sequence() -> String {
    "{USERNAME}{TAB}{PASSWORD}{ENTER}".to_string()
}

fn default_browser_auto_type_delay_ms() -> u64 {
    2000
}

/// Auto-Type settings for a browser connection opened in the system browser.
///
/// Embedded sessions are driven by the host webview instead, so this only
/// applies to the external path.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserAutoType {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_browser_auto_type_sequence")]
    pub sequence: String,
    /// Countdown before the first keystroke, giving the user time to cancel.
    #[serde(default = "default_browser_auto_type_delay_ms")]
    pub delay_ms: u64,
    /// Fallback channel for keyboard layouts where synthesized keys land wrong.
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_clipboard: bool,
}

impl Default for BrowserAutoType {
    fn default() -> Self {
        Self {
            enabled: true,
            sequence: default_browser_auto_type_sequence(),
            delay_ms: default_browser_auto_type_delay_ms(),
            use_clipboard: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpSecuritySettings {
    #[serde(default = "default_true")]
    pub use_nla: bool,
    #[serde(default = "default_rdp_certificate_policy")]
    pub certificate_policy: String,
    /// System authentication marker for the explicitly selected Windows backend.
    /// Older data may omit it; runtime policy supplies it without changing stored data.
    /// Unknown modes are preserved and rejected, never inferred from fingerprint policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_authentication: Option<String>,
    /// Request an administrative session. The server determines the actual
    /// session assignment; this does not guarantee access to a console session.
    #[serde(default)]
    pub administrative_session: bool,
}

impl Default for RdpSecuritySettings {
    fn default() -> Self {
        Self {
            use_nla: true,
            certificate_policy: default_rdp_certificate_policy(),
            windows_authentication: None,
            administrative_session: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpDisplaySettings {
    #[serde(default = "default_rdp_display_mode")]
    pub mode: String,
    #[serde(default = "default_rdp_width")]
    pub width: u32,
    #[serde(default = "default_rdp_height")]
    pub height: u32,
    #[serde(default = "default_rdp_color_depth")]
    pub color_depth: u8,
    /// Persisted request for RDPEGFX at 32-bit color depth. Older helpers may
    /// retain the request without enabling the graphics channel.
    #[serde(default)]
    pub graphics_pipeline: bool,
    /// mRemoteNG `DisplayWallpaper`. Polarity is the client's: false means the
    /// server is told not to send wallpaper at all.
    #[serde(default = "default_true")]
    pub display_wallpaper: bool,
    /// mRemoteNG `DisplayThemes`, same inverted polarity.
    #[serde(default = "default_true")]
    pub display_themes: bool,
    /// mRemoteNG `EnableFontSmoothing`. This one is not inverted.
    #[serde(default = "default_true")]
    pub enable_font_smoothing: bool,
    /// mRemoteNG `EnableDesktopComposition`. Not inverted.
    #[serde(default)]
    pub enable_desktop_composition: bool,
    /// The four below carry mRemoteNG's `DisableXxx` names and are inverted like
    /// it: true asks the server to turn that effect off.
    #[serde(default = "default_true")]
    pub disable_full_window_drag: bool,
    #[serde(default = "default_true")]
    pub disable_menu_animations: bool,
    #[serde(default)]
    pub disable_cursor_shadow: bool,
    #[serde(default)]
    pub disable_cursor_blinking: bool,
}

impl Default for RdpDisplaySettings {
    fn default() -> Self {
        Self {
            mode: default_rdp_display_mode(),
            width: default_rdp_width(),
            height: default_rdp_height(),
            color_depth: default_rdp_color_depth(),
            graphics_pipeline: false,
            display_wallpaper: true,
            display_themes: true,
            enable_font_smoothing: true,
            enable_desktop_composition: false,
            disable_full_window_drag: true,
            disable_menu_animations: true,
            disable_cursor_shadow: false,
            disable_cursor_blinking: false,
        }
    }
}

/// Visual-experience presets derived from the eight RDP visual effect flags.
///
/// Presets are never persisted independently: they project onto and are
/// inferred from [`RdpDisplaySettings`], leaving display mode, resolution,
/// color depth, and RDPEGFX untouched so server compatibility is preserved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdpDisplayPreset {
    Performance,
    Balanced,
    HighQuality,
    Custom,
}

impl RdpDisplayPreset {
    pub fn from_settings(settings: &RdpDisplaySettings) -> Self {
        let flags = (
            settings.display_wallpaper,
            settings.display_themes,
            settings.enable_font_smoothing,
            settings.enable_desktop_composition,
            settings.disable_full_window_drag,
            settings.disable_menu_animations,
            settings.disable_cursor_shadow,
            settings.disable_cursor_blinking,
        );
        match flags {
            (false, false, false, false, true, true, true, false) => Self::Performance,
            (true, true, true, false, true, true, false, false) => Self::Balanced,
            (true, true, true, true, false, false, false, false) => Self::HighQuality,
            _ => Self::Custom,
        }
    }

    pub fn apply_to(self, settings: &mut RdpDisplaySettings) {
        match self {
            Self::Performance => {
                settings.display_wallpaper = false;
                settings.display_themes = false;
                settings.enable_font_smoothing = false;
                settings.enable_desktop_composition = false;
                settings.disable_full_window_drag = true;
                settings.disable_menu_animations = true;
                settings.disable_cursor_shadow = true;
                settings.disable_cursor_blinking = false;
            }
            Self::Balanced => {
                settings.display_wallpaper = true;
                settings.display_themes = true;
                settings.enable_font_smoothing = true;
                settings.enable_desktop_composition = false;
                settings.disable_full_window_drag = true;
                settings.disable_menu_animations = true;
                settings.disable_cursor_shadow = false;
                settings.disable_cursor_blinking = false;
            }
            Self::HighQuality => {
                settings.display_wallpaper = true;
                settings.display_themes = true;
                settings.enable_font_smoothing = true;
                settings.enable_desktop_composition = true;
                settings.disable_full_window_drag = false;
                settings.disable_menu_animations = false;
                settings.disable_cursor_shadow = false;
                settings.disable_cursor_blinking = false;
            }
            Self::Custom => {}
        }
    }
}

#[cfg(test)]
mod rdp_display_preset_tests {
    use super::{RdpDisplayPreset, RdpDisplaySettings};

    #[test]
    fn rdp_display_preset_matches_defaults_and_preserves_non_visual_fields() {
        let mut settings = RdpDisplaySettings::default();
        assert_eq!(
            RdpDisplayPreset::from_settings(&settings),
            RdpDisplayPreset::Balanced
        );

        settings.mode = "fixed".to_string();
        settings.width = 2560;
        settings.height = 1440;
        settings.graphics_pipeline = true;

        for preset in [
            RdpDisplayPreset::Performance,
            RdpDisplayPreset::Balanced,
            RdpDisplayPreset::HighQuality,
        ] {
            preset.apply_to(&mut settings);
            assert_eq!(RdpDisplayPreset::from_settings(&settings), preset);
            assert_eq!(settings.mode, "fixed");
            assert_eq!(settings.width, 2560);
            assert_eq!(settings.height, 1440);
            assert!(settings.graphics_pipeline);
        }

        settings.disable_cursor_blinking = true;
        assert_eq!(
            RdpDisplayPreset::from_settings(&settings),
            RdpDisplayPreset::Custom
        );
    }
}

/// Retained for saved-connection and backup compatibility; runtime always enables RDP clipboard.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpClipboardSettings {
    #[serde(default = "default_rdp_clipboard_mode")]
    pub mode: String,
}

impl Default for RdpClipboardSettings {
    fn default() -> Self {
        Self {
            mode: default_rdp_clipboard_mode(),
        }
    }
}

/// Local resource redirection settings shared by both RDP backends.
///
/// Every device redirect is off by default to preserve the historical behavior;
/// clipboard is the only one enabled by default. `audio` uses the editor values
/// `no_audio`, `local` and `remote` (see `RdpAudioMode` in the protocol crate).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpRedirectionSettings {
    #[serde(default)]
    pub drives: bool,
    /// Drive letters to redirect: `"*"` means all local drives (the legacy
    /// behavior), an empty string means none, and uppercase letters such as
    /// `"CD"` select individual drives. Kept as text so the editor can persist
    /// an explicit picker result without a schema migration.
    #[serde(default = "default_rdp_drive_letters")]
    pub drive_letters: String,
    /// An optional local directory mapped as an extra named RDP drive.
    /// Empty means no custom directory. On Windows this is the editor's
    /// "custom directory" checkbox; on Linux/macOS this is the single
    /// configured directory (empty falls back to the user's home).
    #[serde(default)]
    pub custom_drive_path: String,
    #[serde(default)]
    pub printers: bool,
    #[serde(default)]
    pub ports: bool,
    #[serde(default)]
    pub smartcards: bool,
    #[serde(default)]
    pub microphone: bool,
    #[serde(default)]
    pub webauthn: bool,
    /// Kept in sync with `RdpClipboardSettings::mode`; `true` by default.
    #[serde(default = "default_true")]
    pub clipboard: bool,
    #[serde(default = "default_rdp_audio_mode")]
    pub audio: String,
}

impl Default for RdpRedirectionSettings {
    fn default() -> Self {
        Self {
            drives: false,
            drive_letters: default_rdp_drive_letters(),
            custom_drive_path: String::new(),
            printers: false,
            ports: false,
            smartcards: false,
            microphone: false,
            webauthn: false,
            clipboard: true,
            audio: default_rdp_audio_mode(),
        }
    }
}

/// Default drive selection: all local drives, matching the pre-picker behavior.
pub fn default_rdp_drive_letters() -> String {
    "*".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpReconnectSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_rdp_reconnect_attempts")]
    pub max_attempts: u32,
}

impl Default for RdpReconnectSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_attempts: default_rdp_reconnect_attempts(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VncSecuritySettings {
    #[serde(default = "default_vnc_security_mode")]
    pub mode: String,
}

impl Default for VncSecuritySettings {
    fn default() -> Self {
        Self {
            mode: default_vnc_security_mode(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VncDisplaySettings {
    #[serde(default = "default_vnc_scale_mode")]
    pub scale_mode: String,
}

impl Default for VncDisplaySettings {
    fn default() -> Self {
        Self {
            scale_mode: default_vnc_scale_mode(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VncClipboardSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for VncClipboardSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VncReconnectSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_vnc_reconnect_attempts")]
    pub max_attempts: u32,
}

impl Default for VncReconnectSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_attempts: default_vnc_reconnect_attempts(),
        }
    }
}

// ── Static asset metadata ─────────────────────────────────────────────────
//
// These types mirror the Tauri persistence contract (`AssetMetadata` and
// friends). Field names, enum snake_case renamings, and the `Option`-based
// "field is present" semantics must stay compatible so that connections written
// by the Tauri edition round-trip unchanged: every field is optional and skips
// serialization when absent, and unknown values are preserved rather than
// discarded.

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetDeviceType {
    Physical,
    Virtual,
    Cloud,
    Network,
    Storage,
    Embedded,
    Other,
}

impl ConnectionType {
    pub fn is_ssh_backed(&self) -> bool {
        matches!(
            self,
            Self::Ssh { .. } | Self::Mosh { .. } | Self::Et { .. } | Self::Sftp { .. }
        )
    }

    /// Authentication view only; never serialize this in place of the saved protocol.
    pub fn ssh_bootstrap_config(&self) -> Self {
        if let Self::Sftp {
            host,
            port,
            username,
            auth_agent_endpoint,
            auth_agent_policy,
            encoding,
            ..
        } = self
        {
            // An SFTP connection is an SSH connection that never asks for a
            // shell. Everything the SSH start path needs (identity, Agent
            // policy, proxy, jump host, host-key policy) comes from the shared
            // SSH fields, so the bootstrap view is a plain SSH config.
            return Self::Ssh {
                host: host.clone(),
                port: *port,
                username: username.clone(),
                backspace_mode: default_backspace_mode_ssh(),
                ai_execution_profile: AiExecutionProfile::Disabled,
                auth_agent_endpoint: auth_agent_endpoint.clone(),
                auth_agent_policy: auth_agent_policy.clone(),
                dynamic_tab_title: false,
                encoding: encoding.clone(),
                x11_forwarding: false,
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
            };
        }
        if let Self::Et {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            encoding,
            ..
        } = self
        {
            return Self::Ssh {
                host: host.clone(),
                port: *port,
                username: username.clone(),
                backspace_mode: backspace_mode.clone(),
                ai_execution_profile: *ai_execution_profile,
                auth_agent_endpoint: auth_agent_endpoint.clone(),
                auth_agent_policy: auth_agent_policy.clone(),
                dynamic_tab_title: *dynamic_tab_title,
                encoding: encoding.clone(),
                x11_forwarding: false,
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
            };
        }
        if let Self::Mosh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            ..
        } = self
        {
            Self::Ssh {
                host: host.clone(),
                port: *port,
                username: username.clone(),
                backspace_mode: backspace_mode.clone(),
                ai_execution_profile: *ai_execution_profile,
                auth_agent_endpoint: auth_agent_endpoint.clone(),
                auth_agent_policy: auth_agent_policy.clone(),
                dynamic_tab_title: *dynamic_tab_title,
                x11_forwarding: false,
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
                encoding: "UTF-8".into(),
            }
        } else {
            self.clone()
        }
    }

    pub fn dynamic_tab_title_enabled(&self) -> bool {
        match self {
            Self::Et {
                dynamic_tab_title, ..
            }
            | Self::Mosh {
                dynamic_tab_title, ..
            }
            | Self::Ssh {
                dynamic_tab_title, ..
            }
            | Self::LocalTerminal {
                dynamic_tab_title, ..
            } => *dynamic_tab_title,
            _ => false,
        }
    }

    /// Start URL of a browser connection, already stored normalized.
    pub fn browser_url(&self) -> Option<&str> {
        match self {
            Self::Browser { url, .. } => Some(url.as_str()),
            _ => None,
        }
    }

    /// How a browser connection asked to be opened, before platform resolution.
    ///
    /// Unknown stored values resolve to `auto` rather than failing: a record
    /// written by a newer build must still open somewhere sensible.
    pub fn browser_open_mode(&self) -> Option<crate::browser::BrowserOpenMode> {
        match self {
            Self::Browser { open_mode, .. } => {
                Some(crate::browser::BrowserOpenMode::from_stored(open_mode))
            }
            _ => None,
        }
    }

    /// Auto-Type settings of a browser connection.
    pub fn browser_auto_type(&self) -> Option<&BrowserAutoType> {
        match self {
            Self::Browser { auto_type, .. } => Some(auto_type),
            _ => None,
        }
    }

    /// Whether a browser connection accepted an untrusted server certificate.
    ///
    /// Anything that is not a browser connection answers `false`: the setting
    /// only ever relaxes certificate checking for a page, and no other kind of
    /// connection has a certificate to relax.
    pub fn browser_allow_invalid_certificates(&self) -> bool {
        match self {
            Self::Browser {
                allow_invalid_certificates,
                ..
            } => *allow_invalid_certificates,
            _ => false,
        }
    }

    /// Identity a browser connection signs in to the page with, as stored.
    ///
    /// Empty for every other kind of connection: this is the page's login, not a
    /// transport user.
    pub fn browser_username(&self) -> Option<&str> {
        match self {
            Self::Browser { username, .. } => Some(username.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AssetAcceleratorType {
    Gpu,
    Npu,
    #[default]
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetAccelerator {
    #[serde(default)]
    pub r#type: AssetAcceleratorType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetDiskKind {
    Hdd,
    Ssd,
    Nvme,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AssetDiskPurpose {
    System,
    Data,
    Cache,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetDisk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AssetDiskKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<AssetDiskPurpose>,
}

/// Static, user- or monitoring-populated asset facts for a saved connection.
///
/// `accelerators` and `disks` distinguish "absent" (`None`) from "explicitly
/// empty" (`Some(vec![])`); the monitoring merge and JSON round-trip rely on
/// that distinction, so neither is collapsed to the other.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AssetMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<AssetDeviceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_sockets: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accelerators: Option<Vec<AssetAccelerator>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disks: Option<Vec<AssetDisk>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl AssetMetadata {
    /// Applies a monitoring-derived patch onto `self` in place.
    ///
    /// Only fields present in `patch` overwrite the target, so operator-entered
    /// facts that monitoring never reports (device type, tags, notes, socket and
    /// thread counts, OS/kernel version) survive a merge. Accelerators are
    /// merged per-type: any accelerator type included in the patch replaces the
    /// current entries of that type while leaving other types untouched. This
    /// mirrors the Tauri `merge_monitoring_asset_patch` contract exactly.
    pub fn merge_monitoring_patch(&mut self, patch: AssetMetadata) {
        if patch.hostname.is_some() {
            self.hostname = patch.hostname;
        }
        if patch.os_name.is_some() {
            self.os_name = patch.os_name;
        }
        if patch.architecture.is_some() {
            self.architecture = patch.architecture;
        }
        if patch.cpu_model.is_some() {
            self.cpu_model = patch.cpu_model;
        }
        if patch.cpu_cores.is_some() {
            self.cpu_cores = patch.cpu_cores;
        }
        if patch.memory_bytes.is_some() {
            self.memory_bytes = patch.memory_bytes;
        }
        if patch.disks.is_some() {
            self.disks = patch.disks;
        }
        if patch.updated_at.is_some() {
            self.updated_at = patch.updated_at;
        }
        if let Some(accelerators) = patch.accelerators {
            self.accelerators = Some(merge_monitoring_accelerators(
                self.accelerators.take(),
                accelerators,
            ));
        }
    }
}

/// Replaces every accelerator whose type appears in `patch` with the patch
/// entries, preserving accelerator types the patch does not mention.
fn merge_monitoring_accelerators(
    current: Option<Vec<AssetAccelerator>>,
    patch: Vec<AssetAccelerator>,
) -> Vec<AssetAccelerator> {
    if patch.is_empty() {
        return current.unwrap_or_default();
    }

    let patch_types: Vec<AssetAcceleratorType> = patch
        .iter()
        .map(|accelerator| accelerator.r#type.clone())
        .collect();
    let mut merged = current.unwrap_or_default();
    merged.retain(|accelerator| !patch_types.contains(&accelerator.r#type));
    merged.extend(patch);
    merged
}

/// Match the supported Tauri pipeline range while accepting legacy invalid values.
fn deserialize_sftp_pipeline_depth<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| {
        value
            .as_i64()
            .map(|number| number.clamp(4, 64) as u32)
            .or_else(|| value.as_u64().map(|number| number.clamp(4, 64) as u32))
    }))
}

#[cfg(test)]
mod rdp_swap_control_command_compatibility_tests {
    use super::ConnectionType;

    fn legacy_record() -> serde_json::Value {
        serde_json::json!({
            "type": "rdp",
            "host": "desktop.example.com",
            "port": 3389,
            "username": "operator",
            "domain": "ACME",
            "backend": "builtin",
            "security": {},
            "display": {},
            "clipboard": {},
            "redirection": {},
            "reconnect": {}
        })
    }

    #[test]
    fn a_record_written_before_the_setting_decodes_with_the_exchange_off() {
        let config: ConnectionType = serde_json::from_value(legacy_record()).expect("RDP record");
        let ConnectionType::Rdp {
            swap_control_command,
            ..
        } = config
        else {
            panic!("RDP record");
        };
        assert!(!swap_control_command);
    }

    #[test]
    fn the_exchange_is_only_written_when_it_is_enabled() {
        let mut record = legacy_record();
        record["swap_control_command"] = serde_json::json!(true);
        let config: ConnectionType = serde_json::from_value(record).expect("RDP record");
        let ConnectionType::Rdp {
            swap_control_command,
            ..
        } = &config
        else {
            panic!("RDP record");
        };
        assert!(*swap_control_command);

        let value = serde_json::to_value(&config).expect("RDP record");
        assert_eq!(value["swap_control_command"], serde_json::json!(true));

        let mut disabled = legacy_record();
        disabled["swap_control_command"] = serde_json::json!(false);
        let config: ConnectionType = serde_json::from_value(disabled).expect("RDP record");
        let value = serde_json::to_value(&config).expect("RDP record");
        assert!(
            value.get("swap_control_command").is_none(),
            "the default must not be written back to disk"
        );
    }
}

#[cfg(test)]
mod sftp_connection_type_tests {
    use super::ConnectionType;

    #[test]
    fn a_record_with_only_a_host_gets_the_ssh_defaults() {
        let config: ConnectionType = serde_json::from_value(serde_json::json!({
            "type": "sftp",
            "host": "files.example.com"
        }))
        .expect("SFTP record");
        let ConnectionType::Sftp {
            port,
            username,
            initial_directory,
            local_initial_directory,
            ..
        } = config
        else {
            panic!("SFTP record");
        };
        assert_eq!(port, super::default_ssh_port());
        assert_eq!(username, super::default_ssh_user());
        assert!(initial_directory.is_empty());
        assert!(local_initial_directory.is_empty());
    }

    #[test]
    fn startup_directories_round_trip() {
        let record = serde_json::json!({
            "type": "sftp",
            "host": "files.example.com",
            "port": 2222,
            "username": "deploy",
            "initial_directory": "/var/www",
            "local_initial_directory": "D:/srv"
        });
        let config: ConnectionType = serde_json::from_value(record.clone()).expect("SFTP record");
        assert!(config.is_ssh_backed());
        // `encoding` is always written, like the SSH record it shares fields with.
        let mut expected = record;
        expected["encoding"] = serde_json::json!("");
        assert_eq!(
            serde_json::to_value(&config).expect("SFTP record"),
            expected
        );
    }
}

#[cfg(test)]
mod rdp_clipboard_compatibility_tests {
    use super::RdpClipboardSettings;

    #[test]
    fn legacy_clipboard_modes_round_trip_and_new_settings_enable_text_and_files() {
        assert_eq!(RdpClipboardSettings::default().mode, "text-and-files");
        let missing: RdpClipboardSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.mode, "text-and-files");
        for mode in [
            "disabled",
            "off",
            "text-only",
            "text-and-files",
            "future-mode",
        ] {
            let value = serde_json::json!({"mode": mode});
            let settings: RdpClipboardSettings = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(serde_json::to_value(settings).unwrap(), value);
        }
    }
}
