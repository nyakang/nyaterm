use crate::ssh_authentication::{
    SshAuthMessages, SshAuthenticationMaterial, SshAuthenticationRequest, SshAuthenticationResponse,
};
use nyaterm_core::SecretString;
use std::path::PathBuf;
use std::sync::Arc;

use crate::ssh_auth::format_keyboard_interactive_prompt;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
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

/// Runtime-only SSH Agent forwarding sources.
///
/// Persistent fields remain owned by `nyaterm-core`, keeping the transport
/// crate independent from GPUI and storage implementations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshAgentForwardingSources {
    pub external_agent: bool,
    pub external_agent_endpoints: Vec<SshAgentEndpoint>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAgentForwardingPolicy {
    Allowlist { fingerprints: Vec<String> },
    All,
}

impl Default for SshAgentForwardingPolicy {
    fn default() -> Self {
        Self::Allowlist {
            fingerprints: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SshAgentForwardingConfig {
    pub enabled: bool,
    pub sources: SshAgentForwardingSources,
    pub policy: SshAgentForwardingPolicy,
}

/// A decrypted stored key supplied by the desktop layer.
///
/// Debug output always redacts secret material and Drop clears the plaintext
/// buffers after the broker finishes parsing them.
#[derive(Clone, PartialEq, Eq)]
pub struct SshAgentStoredKey {
    pub key_data: SecretString,
    pub cert_data: Option<SecretString>,
    pub passphrase: Option<SecretString>,
    pub comment: String,
}

impl std::fmt::Debug for SshAgentStoredKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SshAgentStoredKey")
            .field("key_data", &"<redacted>")
            .field("cert_data", &self.cert_data.as_ref().map(|_| "<redacted>"))
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("comment", &self.comment)
            .finish()
    }
}

#[derive(Debug)]
pub struct SshAgentStoredKeySnapshot {
    pub revision: u64,
    pub keys: Vec<SshAgentStoredKey>,
}

pub trait SshAgentStoredKeyProvider: Send + Sync {
    fn revision(&self) -> Result<u64, String>;
    fn load_snapshot(&self) -> Result<SshAgentStoredKeySnapshot, String>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct LocalSessionConfig {
    pub name: String,
    pub shell_path: Option<String>,
    pub shell_args: Vec<String>,
    pub post_login: Option<nyaterm_core::ConnectionPostLogin>,
    pub working_dir: Option<PathBuf>,
    pub encoding: String,
    pub cols: u16,
    pub rows: u16,
    /// Total terminal pixel width (cols * cell_width). Zero means unknown.
    pub pixel_width: u16,
    /// Total terminal pixel height (rows * cell_height). Zero means unknown.
    pub pixel_height: u16,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TelnetEnterMode {
    Crlf,
    #[default]
    Cr,
    Lf,
}

#[derive(Clone)]
pub struct TelnetSessionConfig {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: Option<SecretString>,
    pub proxy: Option<SshProxyConfig>,
    pub proxy_jump: Option<Box<SshSessionConfig>>,
    pub backspace_mode: String,
    pub raw_tcp: bool,
    pub enter_mode: TelnetEnterMode,
    pub local_echo: bool,
    pub local_line_edit: bool,
    pub force_character_at_a_time: bool,
    pub send_naws: bool,
    pub send_sga: bool,
    /// TCP idle seconds before an OS keepalive probe. Zero disables it; Raw TCP ignores it.
    pub keep_alive_interval_secs: u32,
    pub auto_login: TelnetAutoLoginConfig,
    pub encoding: String,
    pub cols: u16,
    pub rows: u16,
}

impl std::fmt::Debug for TelnetSessionConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TelnetSessionConfig")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("proxy", &self.proxy.is_some())
            .field("proxy_jump", &self.proxy_jump.is_some())
            .field("backspace_mode", &self.backspace_mode)
            .field("raw_tcp", &self.raw_tcp)
            .field("enter_mode", &self.enter_mode)
            .field("local_echo", &self.local_echo)
            .field("local_line_edit", &self.local_line_edit)
            .field("force_character_at_a_time", &self.force_character_at_a_time)
            .field("send_naws", &self.send_naws)
            .field("send_sga", &self.send_sga)
            .field("keep_alive_interval_secs", &self.keep_alive_interval_secs)
            .field("auto_login", &self.auto_login)
            .field("encoding", &self.encoding)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetAutoLoginConfig {
    pub enabled: bool,
    pub send_wake_enter: bool,
    pub timeout_ms: u64,
    pub username_prompt_regex: Option<String>,
    pub password_prompt_regex: Option<String>,
    pub success_prompt_regex: Option<String>,
    pub failure_prompt_regex: Option<String>,
    pub max_retries: u8,
}

impl Default for TelnetAutoLoginConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            send_wake_enter: true,
            timeout_ms: 60_000,
            username_prompt_regex: None,
            password_prompt_regex: None,
            success_prompt_regex: None,
            failure_prompt_regex: None,
            max_retries: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SerialPortTransport {
    Usb,
    Pci,
    Bluetooth,
    #[default]
    Unknown,
}

/// One enumerated serial device with the identity users actually recognize.
///
/// Device names move between USB ports and reboots (`COM7` becomes `COM9`,
/// `/dev/ttyUSB0` becomes `/dev/ttyACM0`), so the UI shows the USB product and
/// vendor/product id next to the name. Enumeration never opens a device: opening
/// a port asserts DTR and can reset the attached board.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SerialPortInfo {
    pub port_name: String,
    /// USB product string, already trimmed; empty when the driver reports none.
    pub product: Option<String>,
    pub manufacturer: Option<String>,
    pub usb_vid: Option<u16>,
    pub usb_pid: Option<u16>,
    /// USB serial number. Present only when the bridge exposes one.
    pub usb_serial: Option<String>,
    pub transport: SerialPortTransport,
}

impl SerialPortInfo {
    /// Everything a user might recognise a device by, whether or not the label has
    /// room to show it: name, USB strings, ids in both hex and decimal, serial
    /// number, and the bus. The dropdown's search box matches this text.
    pub fn search_text(&self) -> String {
        let mut parts = vec![self.port_name.clone()];
        if let Some(product) = &self.product {
            parts.push(product.clone());
        }
        if let Some(manufacturer) = &self.manufacturer {
            parts.push(manufacturer.clone());
        }
        if let (Some(vid), Some(pid)) = (self.usb_vid, self.usb_pid) {
            parts.push(format!("{vid:04x}:{pid:04x}"));
        }
        if let Some(vid) = self.usb_vid {
            parts.push(format!("{vid:04x}"));
            parts.push(vid.to_string());
        }
        if let Some(pid) = self.usb_pid {
            parts.push(format!("{pid:04x}"));
            parts.push(pid.to_string());
        }
        if let Some(serial) = &self.usb_serial {
            parts.push(serial.clone());
        }
        match self.transport {
            SerialPortTransport::Usb => parts.push("USB".to_string()),
            SerialPortTransport::Pci => parts.push("PCI".to_string()),
            SerialPortTransport::Bluetooth => parts.push("Bluetooth".to_string()),
            SerialPortTransport::Unknown => {}
        }
        parts.join(" ")
    }

    /// Human-facing identity of the device, without the port name itself.
    ///
    /// Preferred order: product → manufacturer → vendor/product id. The USB
    /// number is appended only when it differs from the product string, which is
    /// how some bridges expose a model number instead of a unique serial.
    pub fn detail(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        let label = self
            .product
            .clone()
            .or_else(|| self.manufacturer.clone())
            .or_else(|| match (self.usb_vid, self.usb_pid) {
                (Some(vid), Some(pid)) => Some(format!("USB {vid:04x}:{pid:04x}")),
                (Some(vid), None) => Some(format!("USB {vid:04x}")),
                _ => None,
            });
        if let Some(label) = label {
            parts.push(label);
        }
        if let (Some(vid), Some(pid)) = (self.usb_vid, self.usb_pid)
            && !parts.iter().any(|part| part.contains("USB "))
        {
            parts.push(format!("USB {vid:04x}:{pid:04x}"));
        }
        if !parts.is_empty() {
            return Some(parts.join(" · "));
        }
        match self.transport {
            SerialPortTransport::Pci => Some("PCI".to_string()),
            SerialPortTransport::Bluetooth => Some("Bluetooth".to_string()),
            SerialPortTransport::Usb | SerialPortTransport::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialSessionConfig {
    pub name: String,
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: String,
    pub flow_control: nyaterm_core::models::connection::SerialFlowControl,
    pub stop_bits: String,
    pub backspace_mode: String,
    pub encoding: String,
    /// Presentation policy copied through desktop launch/reconnect state.
    pub disable_raw_colors: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SshAlgorithmMode {
    #[default]
    Compatible,
    Secure,
    Custom,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SshAlgorithmPreferences {
    pub mode: SshAlgorithmMode,
    pub kex: Vec<String>,
    pub ciphers: Vec<String>,
    pub macs: Vec<String>,
    pub host_keys: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SftpCwdFollowMode {
    Off,
    #[default]
    ShellIntegration,
    RcFile,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SshSessionProfile {
    #[default]
    Standard,
    NetworkDevice,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpSettings {
    pub compatibility_mode: bool,
    pub pipeline_depth: Option<u32>,
    pub enabled: bool,
    pub cwd_follow_mode: SftpCwdFollowMode,
    pub shell_detection_timeout_ms: u64,
    pub filename_encoding: String,
}

impl Default for SftpSettings {
    fn default() -> Self {
        Self {
            compatibility_mode: false,
            pipeline_depth: None,
            enabled: true,
            cwd_follow_mode: SftpCwdFollowMode::ShellIntegration,
            shell_detection_timeout_ms: 3000,
            filename_encoding: String::new(),
        }
    }
}

/// A fresh endpoint is acquired for each supported interactive shell.
/// The owner is kept by the worker, never by saved/restart configuration.
pub struct DockerShellEndpoint {
    pub initially_enabled: bool,
    pub status: tokio::sync::watch::Receiver<crate::session_notice::DockerRelayStatus>,
    pub route: String,
    pub lease: std::sync::Arc<dyn Send + Sync>,
}
#[derive(Clone)]
pub struct DockerRelayBinding {
    pub enabled: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
    pub attach: DockerRelayFactory,
}
pub type DockerRelayFactory = std::sync::Arc<
    dyn Fn(
            SshSessionConfig,
            Option<crate::SshMultiplexHandle>,
        ) -> anyhow::Result<Option<DockerShellEndpoint>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct SshSessionConfig {
    pub runtime_mode: nyaterm_core::models::ssh_runtime::SshRuntimeMode,
    pub attempt: crate::connection_attempt::ConnectionAttempt,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub host_key_alias: Option<String>,
    pub username: String,
    pub password: Option<SecretString>,
    pub key_auth: Option<SshKeyAuthConfig>,
    pub security_keys: Option<Arc<crate::security_key::SecurityKeyService>>,
    pub agent_auth: bool,
    pub agent_endpoint: SshAgentEndpoint,
    pub agent_auth_policy: nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy,
    /// Only interactive terminal sessions request forwarding. Shared configs
    /// used by SFTP, tunnels and jump hosts never request it themselves.
    pub agent_forwarding: bool,
    /// Multi-endpoint broker configuration. Legacy callers without this value
    /// are normalized to a compatible runtime configuration at the boundary.
    pub agent_forwarding_config: Option<SshAgentForwardingConfig>,
    pub otp_id: Option<String>,
    pub auto_fill_otp: bool,
    pub proxy_jump: Option<Box<SshSessionConfig>>,
    pub proxy: Option<SshProxyConfig>,
    pub allow_none_auth: bool,
    pub backspace_mode: String,
    pub profile: SshSessionProfile,
    /// Explicit opt-in for insecure 512–1023-bit RSA host keys; defaults off.
    pub allow_short_rsa_host_keys: bool,
    /// Only resource-management services enforce this flag; SSH channels remain available.
    pub ssh_compatibility_mode: bool,
    pub term: String,
    pub x11_forwarding: bool,
    pub x11_display: String,
    /// Ephemeral endpoint and lifetime; never retain in restart configurations.
    pub x11_provider: Option<Arc<dyn nyaterm_core::x11::X11ServerProvider>>,
    pub x11_connection: Option<nyaterm_core::x11::X11Connection>,
    pub encoding: String,
    pub ssh_algorithms: Option<SshAlgorithmPreferences>,
    pub sftp: SftpSettings,
    /// Install shell semantic markers for terminal row highlighting.
    pub terminal_shell_integration: bool,
    /// Session-local endpoint, never persisted.
    pub docker_relay: Option<DockerRelayBinding>,
    pub deferred_pty: bool,
    pub post_login: Option<nyaterm_core::models::sessions::ConnectionPostLogin>,
    /// Seconds between SSH keepalive packets. Zero disables keepalive.
    pub keep_alive_interval_secs: u32,
    pub keep_alive_mode: nyaterm_core::terminal::connection_input::KeepaliveMode,
    pub cols: u16,
    pub rows: u16,
    /// Total terminal pixel width (cols * cell_width). Zero means unknown.
    pub pixel_width: u16,
    /// Total terminal pixel height (rows * cell_height). Zero means unknown.
    pub pixel_height: u16,
    pub host_key_verifier: Option<Arc<dyn SshHostKeyVerifier>>,
    pub credential_provider: Option<Arc<dyn SshCredentialProvider>>,
    pub agent_prompt_provider: Option<Arc<dyn SshAgentPromptProvider>>,
    pub agent_stored_key_provider: Option<Arc<dyn SshAgentStoredKeyProvider>>,
    pub otp_provider: Option<Arc<dyn SshOtpProvider>>,
}

#[derive(Debug, thiserror::Error)]
#[error("Remote resource probes are unavailable because SSH compatibility mode is enabled")]
pub struct SshResourceProbesDisabled;

impl SshSessionConfig {
    pub fn ensure_remote_resource_probes_allowed(&self) -> Result<(), SshResourceProbesDisabled> {
        if self.ssh_compatibility_mode {
            Err(SshResourceProbesDisabled)
        } else {
            Ok(())
        }
    }

    /// Requested policy only. Established sessions report their mode through SessionEvent.
    pub fn effective_runtime_mode(&self) -> nyaterm_core::models::ssh_runtime::SshRuntimeMode {
        self.runtime_mode
    }

    pub(crate) fn ensure_shell_available(
        &self,
    ) -> Result<(), crate::connection_attempt::ShellUnavailable> {
        if self.runtime_mode == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp {
            return Err(crate::connection_attempt::ShellUnavailable);
        }
        self.attempt.ensure_shell_available()
    }

    pub fn apply_runtime_policy(&mut self) -> Result<(), String> {
        use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
        if self.runtime_mode == SshRuntimeMode::Sftp {
            if !self.sftp.enabled {
                return Err("SFTP is disabled for this SSH connection".into());
            }
            self.x11_forwarding = false;
            self.agent_forwarding = false;
            self.agent_forwarding_config = None;
            self.post_login = None;
            self.deferred_pty = false;
        }
        Ok(())
    }

    pub fn bind_attempt(&mut self, attempt: crate::connection_attempt::ConnectionAttempt) {
        self.attempt = attempt.clone();
        if let Some(provider) = self
            .credential_provider
            .as_ref()
            .and_then(|provider| provider.for_attempt(attempt.clone()))
        {
            self.credential_provider = Some(provider);
        }
        if let Some(verifier) = self
            .host_key_verifier
            .as_ref()
            .and_then(|verifier| verifier.for_attempt(attempt.clone()))
        {
            self.host_key_verifier = Some(verifier);
        }
        if let Some(jump) = self.proxy_jump.as_mut() {
            jump.bind_attempt(attempt);
        }
    }

    pub fn is_network_device(&self) -> bool {
        self.profile == SshSessionProfile::NetworkDevice
    }

    pub fn remote_file_browser_enabled(&self) -> bool {
        self.sftp.enabled
            && self.runtime_mode != nyaterm_core::models::ssh_runtime::SshRuntimeMode::Terminal
            && (!self.is_network_device()
                || self.runtime_mode == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp)
    }

    pub fn remote_stats_enabled(&self) -> bool {
        !self.ssh_compatibility_mode
            && !self.is_network_device()
            && self.effective_runtime_mode()
                == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard
    }

    pub fn effective_cwd_follow_mode(&self) -> SftpCwdFollowMode {
        if self.remote_file_browser_enabled()
            && self.effective_runtime_mode()
                == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard
        {
            self.sftp.cwd_follow_mode
        } else {
            SftpCwdFollowMode::Off
        }
    }

    pub fn effective_terminal_shell_integration(&self) -> bool {
        self.terminal_shell_integration
            && !self.is_network_device()
            && self.effective_runtime_mode()
                == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard
    }

    pub fn shell_integration_detection_timeout_ms(
        &self,
        cwd_follow_mode: SftpCwdFollowMode,
    ) -> u64 {
        let configured = self.sftp.shell_detection_timeout_ms.clamp(100, 60_000);
        if matches!(cwd_follow_mode, SftpCwdFollowMode::Off) {
            configured.min(1_000)
        } else {
            configured
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SshProxyConfig {
    pub protocol: String,
    pub host: String,
    pub port: u16,
    pub command: Option<String>,
    pub username: Option<String>,
    pub password: Option<SecretString>,
}

impl std::fmt::Debug for SshProxyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshProxyConfig")
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("command", &self.command.as_ref().map(|_| "<redacted>"))
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SshKeyAuthConfig {
    pub key_data: SecretString,
    pub cert_data: Option<SecretString>,
    pub passphrase: Option<SecretString>,
}

impl std::fmt::Debug for SshKeyAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshKeyAuthConfig")
            .field("key_data", &"<redacted>")
            .field("cert_data", &self.cert_data.as_ref().map(|_| "<redacted>"))
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl std::fmt::Debug for SshSessionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshSessionConfig")
            .field("runtime_mode", &self.runtime_mode)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("host_key_alias", &self.host_key_alias)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("key_auth", &self.key_auth.as_ref().map(|_| "<redacted>"))
            .field("agent_auth", &self.agent_auth)
            .field("agent_endpoint", &self.agent_endpoint)
            .field("agent_auth_policy", &self.agent_auth_policy)
            .field("agent_forwarding", &self.agent_forwarding)
            .field(
                "agent_forwarding_config",
                &self
                    .agent_forwarding_config
                    .as_ref()
                    .map(|_| "<configured>"),
            )
            .field("otp_id", &self.otp_id)
            .field("auto_fill_otp", &self.auto_fill_otp)
            .field("proxy_jump", &self.proxy_jump.is_some())
            .field("proxy", &self.proxy)
            .field("allow_none_auth", &self.allow_none_auth)
            .field("backspace_mode", &self.backspace_mode)
            .field("profile", &self.profile)
            .field("ssh_compatibility_mode", &self.ssh_compatibility_mode)
            .field("term", &self.term)
            .field("x11_forwarding", &self.x11_forwarding)
            .field("x11_display", &self.x11_display)
            .field("encoding", &self.encoding)
            .field("ssh_algorithms", &self.ssh_algorithms)
            .field("sftp", &self.sftp)
            .field("deferred_pty", &self.deferred_pty)
            .field("keep_alive_interval_secs", &self.keep_alive_interval_secs)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("pixel_width", &self.pixel_width)
            .field("pixel_height", &self.pixel_height)
            .field("host_key_verifier", &self.host_key_verifier.is_some())
            .field("credential_provider", &self.credential_provider.is_some())
            .field(
                "agent_prompt_provider",
                &self.agent_prompt_provider.is_some(),
            )
            .field(
                "agent_stored_key_provider",
                &self.agent_stored_key_provider.is_some(),
            )
            .field("otp_provider", &self.otp_provider.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHostKey {
    pub host: String,
    pub port: u16,
    pub host_identifier: String,
    pub key_type: String,
    pub key_base64: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshHostKeyDecision {
    Accept,
    Reject(String),
}

pub trait SshHostKeyVerifier: Send + Sync {
    fn for_attempt(
        &self,
        _attempt: crate::connection_attempt::ConnectionAttempt,
    ) -> Option<Arc<dyn SshHostKeyVerifier>> {
        None
    }

    fn verify(&self, host_key: &SshHostKey) -> Result<SshHostKeyDecision, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SshCredentialPromptKind {
    Password,
    KeyPassphrase,
    SecurityKeyPin,
    KeyboardInteractive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SshCredentialPromptReason {
    MissingPassword,
    AdditionalPasswordRequired,
    PasswordRejected,
    PublickeyRequired,
    PublickeyRejected,
    KeyRejectedPasswordFallback,
    DockerElevation,
    SecurityKeyPinRequired,
    SecurityKeyPinInvalid,
    KeyPassphraseRequired,
    KeyPassphraseRejected,
    KeyboardInteractive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshCredentialPrompt {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub connection_name: String,
    pub kind: SshCredentialPromptKind,
    pub reason: SshCredentialPromptReason,
    pub attempt: u32,
    pub prompt_text: Option<String>,
    pub echo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SshKeyboardInteractivePrompt {
    pub prompt: String,
    pub echo: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SshKeyboardInteractiveRequest {
    pub server: SshAuthMessages,
    /// RFC 4252 password replacement, with local new-password and confirmation fields.
    pub password_change: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub connection_name: String,
    pub name: String,
    pub instructions: String,
    pub round: u32,
    pub prompts: Vec<SshKeyboardInteractivePrompt>,
    pub otp_id: Option<String>,
}

impl std::fmt::Debug for SshKeyboardInteractiveRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshKeyboardInteractiveRequest")
            .field("round", &self.round)
            .field("prompt_count", &self.prompts.len())
            .finish_non_exhaustive()
    }
}

pub trait SshCredentialProvider: Send + Sync {
    /// Final server messages have no retry form. Keep them out of logged errors.
    fn authentication_failed(&self, _host: &str, _port: u16, _messages: SshAuthMessages) {}

    fn for_attempt(
        &self,
        _attempt: crate::connection_attempt::ConnectionAttempt,
    ) -> Option<Arc<dyn SshCredentialProvider>> {
        None
    }

    fn request_secret(&self, prompt: &SshCredentialPrompt) -> Result<Option<String>, String>;

    fn request_authentication(
        &self,
        request: &SshAuthenticationRequest,
    ) -> Result<Option<SshAuthenticationResponse>, String> {
        self.request_secret(&request.prompt).map(|secret| {
            secret.map(|secret| SshAuthenticationResponse {
                material: if request.prompt.kind == SshCredentialPromptKind::KeyPassphrase {
                    SshAuthenticationMaterial::KeyPassphrase(secret.into())
                } else {
                    SshAuthenticationMaterial::Password(secret.into())
                },
                response_id: None,
            })
        })
    }

    /// Called exactly once per authentication, including cancellation. Implementations
    /// must enqueue any persistence work rather than block this notification.
    fn authentication_finished(&self, _successful_responses: Option<&[String]>) {}

    fn request_keyboard_interactive(
        &self,
        request: &SshKeyboardInteractiveRequest,
    ) -> Result<Option<Vec<String>>, String> {
        if request.password_change {
            // Legacy secret providers cannot confirm a replacement explicitly.
            return Ok(None);
        }
        let prompt_count = request.prompts.len();
        let mut responses = Vec::with_capacity(prompt_count);
        for (index, prompt) in request.prompts.iter().enumerate() {
            let response = self.request_secret(&SshCredentialPrompt {
                host: request.host.clone(),
                port: request.port,
                username: request.username.clone(),
                connection_name: request.connection_name.clone(),
                kind: SshCredentialPromptKind::KeyboardInteractive,
                reason: SshCredentialPromptReason::KeyboardInteractive,
                attempt: request.round,
                prompt_text: Some(format_keyboard_interactive_prompt(
                    &request.name,
                    &request.instructions,
                    &prompt.prompt,
                    index,
                    prompt_count,
                )),
                echo: prompt.echo,
            })?;
            let Some(response) = response else {
                return Ok(None);
            };
            responses.push(response);
        }
        Ok(Some(responses))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SshAgentPromptPhase {
    SecurityKeyQueued,
    SecurityKeyTouch,
    SecurityKeySystem,
    Connect,
    ListIdentities,
    SelectIdentities,
    Sign,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshAgentPrompt {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub connection_name: String,
    pub phase: SshAgentPromptPhase,
    pub attempt: u32,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAgentPromptAction {
    Retry,
    Cancel,
}

/// 可在签名过程中更新状态的 SSH Agent 认证提示。
pub trait SshAgentPromptRequest: Send + Sync {
    /// Nonblocking action polling for native hardware operations.
    fn try_action(&self) -> Result<Option<SshAgentPromptAction>, String> {
        Ok(None)
    }

    /// Update a pending operation without turning it into a retryable failure.
    fn update_pending(&self, _prompt: &SshAgentPrompt) -> Result<(), String> {
        Ok(())
    }

    /// Opaque native owner, supplied by desktop when the prompt is displayed.
    fn native_parent_window(&self) -> Option<usize> {
        None
    }

    /// 阻塞等待 UI 提供操作，或直到提示超时。
    fn wait_action(&self) -> Result<SshAgentPromptAction, String>;

    /// 将界面上显示的请求从等待状态更新为失败状态。
    fn mark_failed(&self, prompt: &SshAgentPrompt) -> Result<(), String>;

    /// 完成并从 UI 中移除该请求。
    fn finish(&self);
}

pub trait SshAgentPromptProvider: Send + Sync {
    fn request_action(&self, prompt: &SshAgentPrompt) -> Result<SshAgentPromptAction, String>;

    /// 启动一个可在 Agent 操作期间观察的请求。
    ///
    /// 返回 `Ok(None)` 可兼容只支持“失败后再提示”旧流程的提供者。
    fn begin_request(
        &self,
        _prompt: &SshAgentPrompt,
    ) -> Result<Option<Arc<dyn SshAgentPromptRequest>>, String> {
        Ok(None)
    }
}

pub trait SshOtpProvider: Send + Sync {
    fn request_otp_code(&self, otp_id: &str) -> Result<Option<String>, String>;
}

impl Default for SerialSessionConfig {
    fn default() -> Self {
        Self {
            name: "Serial".to_string(),
            port_name: String::new(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: "none".to_string(),
            flow_control: Default::default(),
            stop_bits: "1".to_string(),
            backspace_mode: "ctrl_h".to_string(),
            encoding: "UTF-8".to_string(),
            disable_raw_colors: false,
        }
    }
}

impl Default for SshSessionConfig {
    fn default() -> Self {
        Self {
            runtime_mode: Default::default(),
            attempt: Default::default(),
            name: "SSH".to_string(),
            host: String::new(),
            port: 22,
            host_key_alias: None,
            username: "root".to_string(),
            password: None,
            key_auth: None,
            security_keys: None,
            agent_auth: false,
            agent_endpoint: SshAgentEndpoint::Auto,
            agent_auth_policy: Default::default(),
            agent_forwarding: false,
            agent_forwarding_config: None,
            otp_id: None,
            auto_fill_otp: false,
            proxy_jump: None,
            proxy: None,
            allow_none_auth: false,
            backspace_mode: "del".to_string(),
            profile: SshSessionProfile::Standard,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            term: "xterm-256color".to_string(),
            x11_forwarding: false,
            x11_display: String::new(),
            x11_provider: None,
            x11_connection: None,
            encoding: "UTF-8".to_string(),
            ssh_algorithms: None,
            sftp: SftpSettings::default(),
            terminal_shell_integration: true,
            docker_relay: None,
            post_login: None,
            deferred_pty: false,
            keep_alive_interval_secs: 30,
            keep_alive_mode: Default::default(),
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
            host_key_verifier: None,
            credential_provider: None,
            agent_prompt_provider: None,
            agent_stored_key_provider: None,
            otp_provider: None,
        }
    }
}

impl Default for TelnetSessionConfig {
    fn default() -> Self {
        Self {
            name: "Telnet".to_string(),
            host: String::new(),
            port: 23,
            username: String::new(),
            password: None,
            proxy: None,
            proxy_jump: None,
            backspace_mode: "del".to_string(),
            raw_tcp: false,
            enter_mode: TelnetEnterMode::Cr,
            local_echo: false,
            local_line_edit: false,
            force_character_at_a_time: false,
            send_naws: true,
            send_sga: true,
            keep_alive_interval_secs:
                nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS,
            auto_login: TelnetAutoLoginConfig::default(),
            encoding: "UTF-8".to_string(),
            cols: 80,
            rows: 24,
        }
    }
}

impl std::fmt::Debug for LocalSessionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSessionConfig")
            .field("shell_arg_count", &self.shell_args.len())
            .field("encoding", &self.encoding)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

impl Default for LocalSessionConfig {
    fn default() -> Self {
        Self {
            name: "Local Terminal".to_string(),
            shell_path: None,
            shell_args: Vec::new(),
            post_login: None,
            working_dir: None,
            encoding: "UTF-8".to_string(),
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SftpCwdFollowMode, SftpSettings, SshSessionConfig, SshSessionProfile, TelnetSessionConfig,
    };
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;

    #[test]
    fn telnet_debug_output_redacts_password() {
        let secret = "nya-telnet-password-never-log";
        let config = TelnetSessionConfig {
            password: Some(secret.to_string().into()),
            ..TelnetSessionConfig::default()
        };
        let output = format!("{config:?}");

        assert!(!output.contains(secret));
        assert!(output.contains("<redacted>"));
    }

    #[test]
    fn terminal_mode_never_enables_file_follow_or_monitor_services() {
        let config = SshSessionConfig {
            runtime_mode: SshRuntimeMode::Terminal,
            ..Default::default()
        };
        assert!(!config.remote_file_browser_enabled());
        assert!(!config.remote_stats_enabled());
        assert!(!config.effective_terminal_shell_integration());
        assert_eq!(config.effective_cwd_follow_mode(), SftpCwdFollowMode::Off);
        config.attempt.record_shell_reply(false);
        assert_eq!(config.effective_runtime_mode(), SshRuntimeMode::Terminal);
    }

    #[test]
    fn file_only_mode_rejects_disabled_sftp_and_clears_shell_side_effects() {
        let mut config = SshSessionConfig {
            runtime_mode: SshRuntimeMode::Sftp,
            x11_forwarding: true,
            agent_forwarding: true,
            deferred_pty: true,
            ..Default::default()
        };
        config.apply_runtime_policy().unwrap();
        assert!(!config.x11_forwarding);
        assert!(!config.agent_forwarding);
        assert!(config.agent_forwarding_config.is_none());
        assert!(config.post_login.is_none());
        assert!(!config.deferred_pty);
        assert!(config.remote_file_browser_enabled());
        assert!(!config.remote_stats_enabled());
        config.sftp.enabled = false;
        assert!(config.apply_runtime_policy().is_err());
    }

    #[test]
    fn shell_denial_does_not_confirm_sftp_mode() {
        let config = SshSessionConfig::default();
        config.attempt.record_shell_reply(false);
        assert_eq!(config.effective_runtime_mode(), SshRuntimeMode::Standard);
        assert_eq!(config.runtime_mode, SshRuntimeMode::Standard);
        assert!(config.remote_file_browser_enabled());
        assert!(config.remote_stats_enabled());
    }

    #[test]
    fn network_device_runtime_capabilities_do_not_mutate_saved_settings() {
        let config = SshSessionConfig {
            profile: SshSessionProfile::NetworkDevice,
            sftp: SftpSettings {
                enabled: true,
                cwd_follow_mode: SftpCwdFollowMode::RcFile,
                ..Default::default()
            },
            ..Default::default()
        };

        assert!(!config.remote_file_browser_enabled());
        assert!(!config.remote_stats_enabled());
        assert_eq!(config.effective_cwd_follow_mode(), SftpCwdFollowMode::Off);
        assert!(!config.effective_terminal_shell_integration());
        assert!(config.sftp.enabled);
        assert_eq!(config.sftp.cwd_follow_mode, SftpCwdFollowMode::RcFile);
    }

    #[test]
    fn standard_runtime_capabilities_remain_enabled() {
        let config = SshSessionConfig::default();
        assert!(config.remote_file_browser_enabled());
        assert!(config.remote_stats_enabled());
        assert_eq!(
            config.effective_cwd_follow_mode(),
            SftpCwdFollowMode::ShellIntegration
        );
        assert!(config.effective_terminal_shell_integration());
        assert_eq!(
            config.shell_integration_detection_timeout_ms(SftpCwdFollowMode::Off),
            1_000
        );
        assert_eq!(
            config.shell_integration_detection_timeout_ms(SftpCwdFollowMode::ShellIntegration),
            3_000
        );
    }
    #[test]
    fn ssh_compatibility_mode_only_changes_resource_probe_capabilities() {
        for profile in [
            SshSessionProfile::Standard,
            SshSessionProfile::NetworkDevice,
        ] {
            for runtime_mode in [
                SshRuntimeMode::Standard,
                SshRuntimeMode::Terminal,
                SshRuntimeMode::Sftp,
            ] {
                let original = SshSessionConfig {
                    profile,
                    runtime_mode,
                    ..Default::default()
                };
                assert!(!original.ssh_compatibility_mode);
                assert!(original.ensure_remote_resource_probes_allowed().is_ok());
                let compatible = SshSessionConfig {
                    allow_short_rsa_host_keys: false,
                    ssh_compatibility_mode: true,
                    ..original.clone()
                };
                assert!(compatible.ensure_remote_resource_probes_allowed().is_err());
                assert!(!compatible.remote_stats_enabled());
                assert_eq!(
                    compatible.remote_file_browser_enabled(),
                    original.remote_file_browser_enabled()
                );
                assert_eq!(
                    compatible.effective_cwd_follow_mode(),
                    original.effective_cwd_follow_mode()
                );
                assert_eq!(
                    compatible.effective_terminal_shell_integration(),
                    original.effective_terminal_shell_integration()
                );
                assert_eq!(
                    compatible.effective_runtime_mode(),
                    original.effective_runtime_mode()
                );
                assert_eq!(
                    compatible.ensure_shell_available().is_ok(),
                    original.ensure_shell_available().is_ok()
                );
            }
        }
    }
}

#[cfg(test)]
mod serial_search_tests {
    use super::{SerialPortInfo, SerialPortTransport};
    fn ftdi_port() -> SerialPortInfo {
        SerialPortInfo {
            port_name: "COM3".into(),
            product: Some("FTDI Serial".into()),
            manufacturer: Some("FTDI".into()),
            usb_vid: Some(0x0403),
            usb_pid: Some(0x6001),
            usb_serial: Some("A1B2".into()),
            transport: SerialPortTransport::Usb,
        }
    }

    /// Searching a long list should reach the identifiers the label leaves out.
    #[test]
    fn a_ports_search_text_carries_all_its_identifiers() {
        let text = ftdi_port().search_text();
        for needle in [
            "COM3",
            "FTDI Serial",
            "FTDI",
            "0403:6001",
            "0403",
            "1027",
            "6001",
            "24577",
            "A1B2",
            "USB",
        ] {
            assert!(text.contains(needle), "missing {needle} in {text}");
        }
    }
}
