use nyaterm_core::{AiExecutionProfile, ConnectionType, SavedConnection};
use nyaterm_remote_desktop::{RdpSessionConfig, VncSessionConfig};
use nyaterm_transport::{
    LocalSessionConfig, SerialSessionConfig, SessionKind, SshSessionConfig, TelnetSessionConfig,
};
use std::borrow::Cow;

pub(crate) fn is_playback_session_id(session_id: &str) -> bool {
    session_id.starts_with("playback:")
}

#[derive(Clone)]
pub(crate) struct SessionRuntimeMetadata {
    /// Memory-only charset override; launch configuration remains the restart baseline.
    pub(crate) temporary_encoding: Option<nyaterm_core::character_encoding::CharacterEncoding>,
    /// Set once by the worker confirmation event; never inferred from shared capabilities.
    pub(crate) confirmed_ssh_runtime_mode:
        Option<nyaterm_core::models::ssh_runtime::SshRuntimeMode>,
    /// Delayed PTY registration precedes shell readiness.
    pub(crate) pending_ssh_startup_command: Option<StartupCommandRequest>,
    pub(crate) ssh_config: Option<SshSessionConfig>,
    pub(crate) ssh_multiplex_key: Option<String>,
    pub(crate) source_connection_id: Option<String>,
    pub(crate) ai_execution_profile: AiExecutionProfile,
    pub(crate) launch_config: SessionLaunchConfig,
    /// Backend closed while the tab is kept for reconnect (Tauri disconnected pane).
    pub(crate) disconnected: bool,
}

impl SessionRuntimeMetadata {
    pub(crate) fn effective_encoding(&self) -> Option<&str> {
        self.temporary_encoding
            .map(|encoding| encoding.label())
            .or_else(|| self.launch_config.encoding())
    }

    pub(crate) fn ssh_runtime_mode(
        &self,
    ) -> Option<nyaterm_core::models::ssh_runtime::SshRuntimeMode> {
        self.confirmed_ssh_runtime_mode
            .or_else(|| self.ssh_config.as_ref().map(|config| config.runtime_mode))
    }

    /// A launch snapshot; the stored launch policy remains unchanged.
    pub(crate) fn launch_config_for_restart(&self) -> SessionLaunchConfig {
        let mut config = self.launch_config.clone();
        if let SessionLaunchConfig::Ssh(ssh) = &mut config
            && let Some(mode) = self.ssh_runtime_mode()
        {
            ssh.runtime_mode = mode;
        }
        if let SessionLaunchConfig::Sftp(sftp) = &mut config
            && let Some(mode) = self.ssh_runtime_mode()
        {
            sftp.ssh.runtime_mode = mode;
        }
        config
    }

    pub(crate) fn confirm_ssh_runtime_mode(
        &mut self,
        mode: nyaterm_core::models::ssh_runtime::SshRuntimeMode,
    ) -> bool {
        if self.disconnected
            || self.ssh_config.is_none()
            || self.confirmed_ssh_runtime_mode.is_some()
        {
            return false;
        }
        self.confirmed_ssh_runtime_mode = Some(mode);
        if mode == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp {
            self.ai_execution_profile = AiExecutionProfile::Disabled;
            self.pending_ssh_startup_command = None;
        }
        true
    }
}

#[derive(Clone)]
pub(crate) struct StartupCommandRequest {
    pub(crate) command: String,
    pub(crate) delay_ms: u64,
    pub(crate) origin: StartupCommandOrigin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartupCommandOrigin {
    Explicit,
    /// The token is armed before waiting for SSH mode confirmation, so input
    /// during that wait also cancels the automatic command.
    InheritedDirectory {
        input_token: Option<u64>,
    },
}

impl StartupCommandRequest {
    pub(crate) fn explicit(command: String, delay_ms: u64) -> Self {
        Self {
            command,
            delay_ms,
            origin: StartupCommandOrigin::Explicit,
        }
    }

    pub(crate) fn is_directory_inheritance(&self) -> bool {
        matches!(self.origin, StartupCommandOrigin::InheritedDirectory { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SyncInputGroup {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) color: u32,
    pub(crate) session_ids: Vec<String>,
    pub(crate) paused_session_ids: Vec<String>,
    pub(crate) enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartupCommandAction {
    Duplicate,
    Multiplex,
}

impl StartupCommandAction {
    pub(crate) fn status_opened(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate and run command opened",
            Self::Multiplex => "multiplex and run command opened",
        }
    }

    pub(crate) fn status_cancelled(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate and run command cancelled",
            Self::Multiplex => "multiplex and run command cancelled",
        }
    }
}

#[derive(Clone)]
pub(crate) enum SessionLaunchConfig {
    Mosh(Box<nyaterm_transport::mosh::MoshSessionConfig>),
    Et(Box<nyaterm_transport::et::EtSessionConfig>),
    AdbShell(AndroidSessionConfig),
    AdbFiles(AndroidSessionConfig),
    AdbScreen(AndroidSessionConfig),
    Local(LocalSessionConfig),
    Ssh(Box<SshSessionConfig>),
    /// An SSH transport that never asks for a shell, kept as its own variant so
    /// the two initial directories survive restart and reconnect. Sessions it
    /// launches still report [`SessionKind::Ssh`].
    Sftp(Box<SftpLaunchConfig>),
    Telnet(TelnetSessionConfig),
    Serial(SerialSessionConfig),
    Rdp(RdpLaunchConfig),
    Vnc(VncSessionConfig),
    Spice(SpiceLaunchConfig),
    Ftp(FtpSessionConfig),
}

/// Desktop-side RDP launch settings.
///
/// `RdpSessionConfig` is the payload the helper receives over IPC, so it
/// cannot grow a desktop-only field without breaking the published helper.
/// The macOS key exchange therefore travels beside it, the same way
/// `SpiceLaunchConfig` carries the display name.
#[derive(Clone)]
pub(crate) struct RdpLaunchConfig {
    pub(crate) session: RdpSessionConfig,
    /// Exchange the physical Command and Control keys while the session runs.
    pub(crate) swap_control_command: bool,
}

impl RdpLaunchConfig {
    pub(crate) fn swaps_control_and_command(&self) -> bool {
        cfg!(target_os = "macos") && self.swap_control_command
    }

    pub(crate) fn new(session: RdpSessionConfig, swap_control_command: bool) -> Self {
        Self {
            session,
            swap_control_command,
        }
    }
}

impl From<RdpSessionConfig> for RdpLaunchConfig {
    fn from(session: RdpSessionConfig) -> Self {
        Self::new(session, false)
    }
}

#[derive(Clone)]
pub(crate) struct SpiceLaunchConfig {
    pub(crate) name: String,
    pub(crate) session: nyaterm_remote_desktop::spice::protocol::SpiceSessionConfig,
}

impl SpiceLaunchConfig {
    pub(crate) fn public_endpoint(&self) -> Option<(&str, u16)> {
        use nyaterm_remote_desktop::spice::protocol::SpiceCredentialLifetime;
        if self.session.credential_lifetime == SpiceCredentialLifetime::Temporary {
            return None;
        }
        let endpoint = &self.session.endpoint;
        let port = if self.session.settings.security.require_tls {
            endpoint.tls_port
        } else {
            endpoint.port.or(endpoint.tls_port)
        }?;
        Some((endpoint.host.expose_secret(), port))
    }
}

/// Blocking FTP launch settings; credentials never live in the stored model.
#[derive(Clone)]
pub(crate) struct FtpSessionConfig {
    pub(crate) name: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) username: String,
    pub(crate) initial_directory: String,
    pub(crate) local_initial_directory: String,
    pub(crate) config: nyaterm_files::ftp::FtpConfig,
    pub(crate) login: nyaterm_files::ftp::FtpLogin,
}

/// Launch settings for an SFTP-only session.
///
/// The SSH payload is the ordinary one, already forced to
/// `SshRuntimeMode::Sftp`; the directories are where this connection opens its
/// remote and local panes.
#[derive(Clone)]
pub(crate) struct SftpLaunchConfig {
    pub(crate) ssh: Box<SshSessionConfig>,
    pub(crate) initial_directory: String,
    pub(crate) local_initial_directory: String,
}

#[derive(Clone)]
pub(crate) struct AndroidSessionConfig {
    pub name: String,
    pub temporary: bool,
    pub device_key: String,
    pub device: nyaterm_core::models::android::AdbDeviceSelector,
    pub directory: String,
    pub screen: nyaterm_core::models::android::AndroidScreenSettings,
    pub access: AndroidSessionAccess,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone)]
pub(crate) struct AdbSessionAccess {
    pub binding: nyaterm_android::adb::client::DeviceBinding,
    pub client: nyaterm_android::adb::client::AdbClient,
}
#[derive(Clone)]
pub(crate) enum AndroidSessionAccess {
    UnboundAdb,
    Adb(Box<AdbSessionAccess>),
    Mtp(std::sync::Arc<nyaterm_files::mtp::MtpFileService>),
    DetachedMtp { generation: u64 },
}
impl AndroidSessionConfig {
    pub fn source_connection_id(&self) -> Option<String> {
        (!self.temporary).then(|| self.device_key.clone())
    }

    pub fn detach_mtp(&mut self) {
        if self.is_mtp() {
            self.access = AndroidSessionAccess::DetachedMtp {
                generation: self.generation(),
            };
        }
    }
    pub fn adb(&self) -> Option<&AdbSessionAccess> {
        if let AndroidSessionAccess::Adb(adb) = &self.access {
            Some(adb.as_ref())
        } else {
            None
        }
    }
    pub fn adb_mut(&mut self) -> Option<&mut AdbSessionAccess> {
        if let AndroidSessionAccess::Adb(adb) = &mut self.access {
            Some(adb.as_mut())
        } else {
            None
        }
    }
    pub fn generation(&self) -> u64 {
        match &self.access {
            AndroidSessionAccess::UnboundAdb => 0,
            AndroidSessionAccess::Adb(adb) => adb.binding.generation,
            AndroidSessionAccess::Mtp(service) => service.client.generation(),
            AndroidSessionAccess::DetachedMtp { generation } => *generation,
        }
    }
    pub fn is_mtp(&self) -> bool {
        matches!(
            self.access,
            AndroidSessionAccess::Mtp(_) | AndroidSessionAccess::DetachedMtp { .. }
        )
    }
}

impl SessionLaunchConfig {
    pub(crate) fn post_login(&self) -> Option<&nyaterm_core::ConnectionPostLogin> {
        match self {
            Self::Mosh(config) => config.ssh.post_login.as_ref(),
            Self::Et(config) => config.ssh.post_login.as_ref(),
            Self::Local(config) => config.post_login.as_ref(),
            Self::Ssh(config) => config.post_login.as_ref(),
            Self::Sftp(_) => None,
            _ => None,
        }
    }

    /// Session kind produced by this launch configuration.
    pub(crate) fn session_kind(&self) -> SessionKind {
        match self {
            Self::Mosh(_) => SessionKind::Mosh,
            Self::Et(_) => SessionKind::Et,
            Self::AdbShell(_) => SessionKind::AdbShell,
            Self::AdbFiles(_) => SessionKind::AdbFiles,
            Self::AdbScreen(_) => SessionKind::AdbScreen,
            Self::Local(_) => SessionKind::LocalPty,
            Self::Ssh(_) => SessionKind::Ssh,
            // An SFTP-only session is still an SSH transport; the confirmed
            // runtime mode drives the file-manager-only presentation.
            Self::Sftp(_) => SessionKind::Ssh,
            Self::Telnet(config) if config.raw_tcp => SessionKind::RawTcp,
            Self::Telnet(_) => SessionKind::Telnet,
            Self::Serial(_) => SessionKind::Serial,
            Self::Rdp(_) => SessionKind::Rdp,
            Self::Vnc(_) => SessionKind::Vnc,
            Self::Spice(_) => SessionKind::Spice,
            Self::Ftp(_) => SessionKind::Ftp,
        }
    }

    pub(crate) fn matches_saved_protocol(&self, config: &ConnectionType) -> bool {
        saved_protocol_matches_kind(config, self.session_kind())
    }

    pub(crate) fn same_saved_remote_endpoint(&self, connection: &SavedConnection) -> bool {
        // Account credentials can replace the configured username. In that case
        // do not carry a previous user's working directory into a new login.
        if connection
            .auth
            .as_ref()
            .is_some_and(|auth| auth.saved_account_id().is_some())
        {
            return false;
        }
        match (self, &connection.config) {
            (
                Self::Ssh(old),
                ConnectionType::Ssh {
                    host,
                    port,
                    username,
                    ..
                },
            ) => (&old.host, old.port, &old.username) == (host, *port, username),
            (
                Self::Sftp(old),
                ConnectionType::Sftp {
                    host,
                    port,
                    username,
                    ..
                },
            ) => (&old.ssh.host, old.ssh.port, &old.ssh.username) == (host, *port, username),
            (
                Self::Telnet(old),
                ConnectionType::Telnet {
                    host,
                    port,
                    username,
                    ..
                },
            ) => (&old.host, old.port, &old.username) == (host, *port, username),
            _ => false,
        }
    }

    pub(crate) fn encoding(&self) -> Option<&str> {
        match self {
            Self::Et(config) => Some(&config.ssh.encoding),
            Self::Mosh(_) | Self::AdbShell(_) => Some("UTF-8"),
            Self::AdbFiles(_) | Self::AdbScreen(_) => None,
            Self::Local(config) => Some(&config.encoding),
            Self::Ssh(config) => Some(&config.encoding),
            Self::Sftp(config) => Some(&config.ssh.encoding),
            Self::Telnet(config) => Some(&config.encoding),
            Self::Serial(config) => Some(&config.encoding),
            Self::Rdp(_) => None,
            Self::Vnc(_) | Self::Spice(_) => None,
            Self::Ftp(_) => None,
        }
    }
}

/// The single protocol table shared by reconnect and failed-start retry checks.
///
/// Every saved protocol must be listed here; a missing entry makes an unchanged
/// connection look like a protocol change and blocks reconnecting it.
pub(crate) fn saved_protocol_matches_kind(config: &ConnectionType, kind: SessionKind) -> bool {
    matches!(
        (config, kind),
        (ConnectionType::LocalTerminal { .. }, SessionKind::LocalPty)
            | (ConnectionType::Ssh { .. }, SessionKind::Ssh)
            | (ConnectionType::Et { .. }, SessionKind::Et)
            | (ConnectionType::Mosh { .. }, SessionKind::Mosh)
            | (
                ConnectionType::Telnet { .. },
                SessionKind::Telnet | SessionKind::RawTcp
            )
            | (ConnectionType::Serial { .. }, SessionKind::Serial)
            | (ConnectionType::Rdp { .. }, SessionKind::Rdp)
            | (ConnectionType::Vnc { .. }, SessionKind::Vnc)
            | (ConnectionType::Spice { .. }, SessionKind::Spice)
            | (ConnectionType::Ftp { .. }, SessionKind::Ftp)
            // An SFTP-only session is an SSH transport with no shell.
            | (ConnectionType::Sftp { .. }, SessionKind::Ssh)
            | (
                ConnectionType::Adb { .. },
                SessionKind::AdbShell | SessionKind::AdbFiles | SessionKind::AdbScreen
            )
    )
}

#[derive(Clone)]
pub(crate) enum QuickSwitchItem {
    Extension {
        contribution: nyaterm_plugin_host::manager::Contribution,
        title: String,
        subtitle: String,
    },
    Session {
        id: String,
        title: String,
        subtitle: String,
        active: bool,
        /// Original endpoint, separate from display text for structured search.
        endpoint: Option<(String, u16)>,
    },
    Connection {
        connection: std::sync::Arc<SavedConnection>,
        title: String,
        subtitle: String,
    },
    Pending {
        request_id: String,
        title: String,
        subtitle: String,
        active: bool,
        failed: bool,
        search_detail: Option<String>,
    },
}

impl QuickSwitchItem {
    pub(crate) fn id(&self) -> String {
        match self {
            Self::Extension { contribution, .. } => format!("extension:{}", contribution.id),
            Self::Session { id, .. } => format!("session:{id}"),
            Self::Connection { connection, .. } => format!("connection:{}", connection.id),
            Self::Pending { request_id, .. } => format!("session:{request_id}"),
        }
    }

    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Extension { title, .. }
            | Self::Session { title, .. }
            | Self::Connection { title, .. }
            | Self::Pending { title, .. } => title,
        }
    }

    pub(crate) fn subtitle(&self) -> &str {
        match self {
            Self::Extension { subtitle, .. }
            | Self::Session { subtitle, .. }
            | Self::Connection { subtitle, .. }
            | Self::Pending { subtitle, .. } => subtitle,
        }
    }

    pub(crate) fn search_text(&self) -> String {
        match self {
            Self::Extension {
                title, subtitle, ..
            } => format!("{title} {subtitle}"),
            Self::Session {
                id,
                title,
                subtitle,
                ..
            } => format!("{title} {subtitle} {id}"),
            Self::Connection {
                connection,
                title,
                subtitle,
            } => format!(
                "{} {} {} {}",
                title,
                subtitle,
                connection.description.clone().unwrap_or_default(),
                connection.endpoint()
            ),
            Self::Pending {
                request_id,
                title,
                subtitle,
                search_detail,
                ..
            } => format!(
                "{title} {subtitle} {request_id} {}",
                search_detail.as_deref().unwrap_or_default()
            ),
        }
    }
}

pub(crate) const BRACKETED_PASTE_START: &str = "\x1b[200~";
pub(crate) const BRACKETED_PASTE_END: &str = "\x1b[201~";

/// Clipboard sources can include bracketed-paste framing as literal bytes.
/// Remove every marker, not only an edge pair: a body end marker would
/// otherwise terminate the wrapper early on the remote side. Newlines and
/// ordinary text, including a trailing newline, are preserved.
pub(crate) fn strip_bracketed_paste_markers(text: &str) -> Cow<'_, str> {
    if !text.contains(BRACKETED_PASTE_START) && !text.contains(BRACKETED_PASTE_END) {
        return Cow::Borrowed(text);
    }
    // Keep the output marker-free after every character. Deleting an inner
    // marker can join two fragments into another marker; checking the output
    // suffix catches it when its final character arrives. Fixed-size suffix
    // checks keep deeply nested input linear without repeated full-text scans.
    let mut cleaned = String::with_capacity(text.len());
    for ch in text.chars() {
        cleaned.push(ch);
        if ch == '~' {
            if cleaned.ends_with(BRACKETED_PASTE_START) {
                cleaned.truncate(cleaned.len() - BRACKETED_PASTE_START.len());
            } else if cleaned.ends_with(BRACKETED_PASTE_END) {
                cleaned.truncate(cleaned.len() - BRACKETED_PASTE_END.len());
            }
        }
    }
    Cow::Owned(cleaned)
}

pub(crate) fn normalize_paste_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::{
        BRACKETED_PASTE_END, BRACKETED_PASTE_START, SessionLaunchConfig,
        strip_bracketed_paste_markers,
    };
    use nyaterm_transport::SshSessionConfig;

    #[test]
    fn bracketed_paste_markers_are_stripped_from_pasted_text() {
        assert_eq!(
            strip_bracketed_paste_markers("\x1b[200~one\n二\x1b[201~"),
            "one\n二"
        );
        assert_eq!(
            strip_bracketed_paste_markers("\x1b[200~ls\x1b[201~\r\n"),
            "ls\r\n"
        );
        assert_eq!(
            strip_bracketed_paste_markers("\x1b[200~only start"),
            "only start"
        );
        assert_eq!(
            strip_bracketed_paste_markers("only end\x1b[201~"),
            "only end"
        );
        assert_eq!(
            strip_bracketed_paste_markers("\x1b[200~\x1b[200~nested\x1b[201~\x1b[201~"),
            "nested"
        );
        assert_eq!(strip_bracketed_paste_markers("\x1b[200~\x1b[201~"), "");
        assert_eq!(strip_bracketed_paste_markers("plain"), "plain");
        assert_eq!(
            strip_bracketed_paste_markers("prefix \x1b[200~middle\x1b[201~ suffix"),
            "prefix middle suffix"
        );
    }

    #[test]
    fn bracketed_paste_stripping_removes_markers_reconstructed_at_every_split() {
        for outer in [BRACKETED_PASTE_START, BRACKETED_PASTE_END] {
            for inner in [BRACKETED_PASTE_START, BRACKETED_PASTE_END] {
                for split in 1..outer.len() {
                    let text = format!("前{}{}{}后\r\n", &outer[..split], inner, &outer[split..]);
                    let cleaned = strip_bracketed_paste_markers(&text);
                    assert_eq!(cleaned, "前后\r\n", "split {split}, input {text:?}");
                    assert_eq!(strip_bracketed_paste_markers(&cleaned), cleaned);
                }
            }
        }
    }

    #[test]
    fn bracketed_paste_stripping_handles_deeply_embedded_markers() {
        let text = format!(
            "{}{}{}",
            "\x1b[20".repeat(16_384),
            BRACKETED_PASTE_END,
            "1~".repeat(16_384),
        );
        assert!(strip_bracketed_paste_markers(&text).is_empty());
    }

    #[test]
    fn bracketed_paste_stripping_preserves_other_escapes_and_partial_markers() {
        let text = "前\x1b[31m红\x1b[0m\r\n\x1b[200\x1b[201\\x1b[201~后";
        assert_eq!(strip_bracketed_paste_markers(text), text);
        let framed = format!("{BRACKETED_PASTE_START}{text}{BRACKETED_PASTE_END}");
        assert_eq!(strip_bracketed_paste_markers(&framed), text);
    }

    #[test]
    fn reconnect_cwd_is_only_reused_for_the_same_remote_login() {
        let old = SessionLaunchConfig::Ssh(Box::new(SshSessionConfig {
            host: "host.example".into(),
            port: 22,
            username: "alice".into(),
            ..Default::default()
        }));
        let saved = |host, port, username| {
            serde_json::from_value(serde_json::json!({
            "id":"saved", "name":"SSH", "type":"ssh", "host":host, "port":port, "username":username
        })).unwrap()
        };
        assert!(old.same_saved_remote_endpoint(&saved("host.example", 22, "alice")));
        assert!(!old.same_saved_remote_endpoint(&saved("other.example", 22, "alice")));
        assert!(!old.same_saved_remote_endpoint(&saved("host.example", 2222, "alice")));
        assert!(!old.same_saved_remote_endpoint(&saved("host.example", 22, "bob")));
    }

    #[test]
    fn saved_protocol_table_accepts_every_protocol_and_rejects_cross_protocol_kinds() {
        use super::saved_protocol_matches_kind;
        use nyaterm_core::ConnectionType;
        use nyaterm_transport::SessionKind;

        let connection =
            |value: serde_json::Value| -> ConnectionType { serde_json::from_value(value).unwrap() };
        let cases = [
            (
                connection(serde_json::json!({"type":"local_terminal"})),
                SessionKind::LocalPty,
            ),
            (
                connection(serde_json::json!({"type":"ssh","host":"h"})),
                SessionKind::Ssh,
            ),
            (
                connection(serde_json::json!({"type":"et","host":"h"})),
                SessionKind::Et,
            ),
            (
                connection(serde_json::json!({"type":"mosh","host":"h"})),
                SessionKind::Mosh,
            ),
            (
                connection(serde_json::json!({"type":"telnet","host":"h"})),
                SessionKind::Telnet,
            ),
            (
                connection(serde_json::json!({"type":"telnet","host":"h","raw_tcp_cli":true})),
                SessionKind::RawTcp,
            ),
            (
                connection(serde_json::json!({"type":"serial"})),
                SessionKind::Serial,
            ),
            (
                connection(serde_json::json!({"type":"rdp","host":"h"})),
                SessionKind::Rdp,
            ),
            (
                connection(serde_json::json!({"type":"vnc","host":"h"})),
                SessionKind::Vnc,
            ),
            (
                connection(serde_json::json!({"type":"spice","endpoint":{"host":"h"}})),
                SessionKind::Spice,
            ),
            (
                connection(serde_json::json!({"type":"ftp","host":"h"})),
                SessionKind::Ftp,
            ),
            (
                connection(serde_json::json!({
                    "type":"adb","device":{"kind":"usb","serial":"device"}
                })),
                SessionKind::AdbShell,
            ),
        ];
        for (config, kind) in &cases {
            assert!(
                saved_protocol_matches_kind(config, *kind),
                "{config:?} must produce {kind:?}"
            );
            let other = if *kind == SessionKind::LocalPty {
                SessionKind::Ssh
            } else {
                SessionKind::LocalPty
            };
            assert!(
                !saved_protocol_matches_kind(config, other),
                "{config:?} must not produce {other:?}"
            );
        }
        // Telnet mode changes and ADB views stay within the same saved protocol.
        assert!(saved_protocol_matches_kind(
            &connection(serde_json::json!({"type":"telnet","host":"h"})),
            SessionKind::RawTcp
        ));
        assert!(saved_protocol_matches_kind(
            &connection(serde_json::json!({
                "type":"adb","device":{"kind":"usb","serial":"device"}
            })),
            SessionKind::AdbFiles
        ));
        // Browser links open outside the application and produce no session kind.
        assert!(!saved_protocol_matches_kind(
            &connection(serde_json::json!({"type":"browser","url":"https://example.test"})),
            SessionKind::LocalPty
        ));
    }
}
