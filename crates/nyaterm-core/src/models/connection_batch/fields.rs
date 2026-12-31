use super::{ConnectionBatchKind, RdpBatchFieldGroup};

mod display;
pub use display::field_display_value;

/// Every field the batch editor exposes. Keys double as widget id suffixes.
///
/// The first block is editable and participates in the write patch. The second
/// block mirrors fields that exist in the connection editor but must stay
/// disabled here: they are rendered in place, never patched, and never receive
/// a widget id that could be focused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BatchFieldKey {
    EtServerPath,
    MoshServerPath,
    EtTcpHost,
    MoshUdpHost,
    EtTcpPort,
    MoshPortStart,
    MoshPortEnd,
    MoshPrediction,

    SpiceTcpPort,
    SpiceTlsPort,
    SpiceHttpProxy,
    SpiceCaPem,
    SpiceCertificateSubject,
    SpiceRequireTls,
    SpiceDynamicResolution,
    SpiceFitWindow,
    SpiceViewOnly,
    SpiceClipboardToGuest,
    SpiceClipboardFromGuest,
    SpiceAudioPlayback,
    SpiceFileTransfer,
    SpiceReconnectAttempts,
    Group,
    Description,
    Icon,
    IconAutoDetect,
    Port,
    Username,
    Encoding,
    Backspace,
    SshProfile,
    TerminalType,
    SshCompatibility,
    DynamicTabTitle,
    SftpEnabled,
    SftpCompatibility,
    SftpCwdFollow,
    SftpShellTimeout,
    SftpFilenameEncoding,
    SftpPipelineDepth,
    X11,
    AgentForwarding,
    PostLoginEnabled,
    PostLoginInterpretEscapes,
    PostLoginCommand,
    PostLoginDelay,
    SshAlgorithmMode,
    SshKex,
    SshCiphers,
    SshMacs,
    SshHostKeys,
    AllowShortRsaHostKeys,
    RdpUseNla,
    RdpCertificatePolicy,
    RdpAdminSession,
    VncSecurityMode,

    AdbDirectory,
    AdbScreenQuality,
    AdbScreenMaxSize,
    AdbScreenFps,
    AdbScreenBitRate,
    AdbScreenPowerOn,
    AdbScreenOrientation,
    FtpInitialDirectory,
    FtpLocalInitialDirectory,
    FtpPassiveMode,
    FtpFilenameEncodingMode,
    FtpFilenameEncoding,
    FtpAsciiMode,
    FtpSecurityMode,
    FtpTlsVersion,
    FtpConnectTimeout,

    Name,
    Host,
    AdbSerial,
    Tags,
    Account,
    Password,
    AuthMode,
    Otp,
    OtpAutoFill,
    Key,
    SshAuthAgentEndpoint,
    SshAuthAgentEnvironment,
    SshAuthAgentSocket,
    Proxy,
    ProxyJump,
    ShellPath,
    ShellArgs,
    WorkingDir,
    SerialPort,
    BaudRate,
    DataBits,
    Parity,
    StopBits,
    FlowControl,
    TelnetRawTcp,
    TelnetKeepAlive,
    TelnetLocalEcho,
    TelnetLocalLineEdit,
    TelnetForceChar,
    TelnetSendNaws,
    TelnetSendSga,
    TelnetEnterMode,
    TelnetAutoLoginEnabled,
    TelnetAutoLoginWake,
    TelnetAutoLoginTimeout,
    TelnetAutoLoginRetries,
    TelnetAutoLoginUserPrompt,
    TelnetAutoLoginPasswordPrompt,
    TelnetAutoLoginSuccessPrompt,
    TelnetAutoLoginFailurePrompt,
    RdpDomain,
    RdpBackend,
    RdpDisplayMode,
    RdpWidth,
    RdpHeight,
    RdpWallpaper,
    RdpThemes,
    RdpFontSmoothing,
    RdpDesktopComposition,
    RdpDisableFullWindowDrag,
    RdpDisableMenuAnimations,
    RdpDisableCursorShadow,
    RdpDisableCursorBlinking,
    RdpAutoReconnect,
    RdpReconnectAttempts,
    RdpRedirectClipboard,
    RdpRedirectDrives,
    RdpDriveLetters,
    RdpCustomDrivePath,
    RdpRedirectPrinters,
    RdpRedirectPorts,
    RdpRedirectSmartcards,
    RdpRedirectMicrophone,
    RdpRedirectWebauthn,
    RdpAudio,
    VncScaleMode,
    VncClipboard,
    VncShared,
    VncViewOnly,
    VncReconnect,
    VncReconnectAttempts,
    RecordingUseGlobal,
    RecordingAutoStart,
    RecordingMode,
    AgentExternal,
    AgentStoredKeys,
    AgentPolicy,
    AgentEndpoints,
}

impl BatchFieldKey {
    pub fn key(self) -> &'static str {
        match self {
            Self::EtServerPath => "et-server_path",
            Self::MoshServerPath => "mosh-server_path",
            Self::EtTcpHost => "et-tcp_host",
            Self::MoshUdpHost => "mosh-udp_host",
            Self::EtTcpPort => "et-tcp_port",
            Self::MoshPortStart => "mosh-udp_port_start",
            Self::MoshPortEnd => "mosh-udp_port_end",
            Self::MoshPrediction => "mosh-prediction",

            Self::SpiceTcpPort => "spice-tcp-port",
            Self::SpiceTlsPort => "spice-tls-port",
            Self::SpiceHttpProxy => "spice-proxy",
            Self::SpiceCaPem => "spice-ca-pem",
            Self::SpiceCertificateSubject => "spice-certificate-subject",
            Self::SpiceRequireTls => "spice-require-tls",
            Self::SpiceDynamicResolution => "spice-dynamic-resolution",
            Self::SpiceFitWindow => "spice-fit-window",
            Self::SpiceViewOnly => "spice-view-only",
            Self::SpiceClipboardToGuest => "spice-clipboard-to-guest",
            Self::SpiceClipboardFromGuest => "spice-clipboard-from-guest",
            Self::SpiceAudioPlayback => "spice-audio-playback",
            Self::SpiceFileTransfer => "spice-file-transfer",
            Self::SpiceReconnectAttempts => "spice-reconnect-attempts",
            Self::Group => "group",
            Self::Description => "description",
            Self::Icon => "icon",
            Self::IconAutoDetect => "icon-auto-detect",
            Self::Port => "port",
            Self::Username => "username",
            Self::Encoding => "encoding",
            Self::Backspace => "backspace",
            Self::SshProfile => "ssh-profile",
            Self::TerminalType => "terminal-type",
            Self::SshCompatibility => "ssh-compatibility",
            Self::DynamicTabTitle => "dynamic-tab-title",
            Self::SftpEnabled => "sftp-enabled",
            Self::SftpCompatibility => "sftp-compatibility",
            Self::SftpCwdFollow => "sftp-cwd-follow",
            Self::SftpShellTimeout => "sftp-shell-timeout",
            Self::SftpFilenameEncoding => "sftp-filename-encoding",
            Self::SftpPipelineDepth => "sftp-pipeline-depth",
            Self::X11 => "x11",
            Self::AgentForwarding => "agent-forwarding",
            Self::PostLoginEnabled => "post-login-enabled",
            Self::PostLoginInterpretEscapes => "post-login-interpret-escapes",
            Self::PostLoginCommand => "post-login-command",
            Self::PostLoginDelay => "post-login-delay",
            Self::SshAlgorithmMode => "ssh-algorithm-mode",
            Self::SshKex => "ssh-kex",
            Self::SshCiphers => "ssh-ciphers",
            Self::SshMacs => "ssh-macs",
            Self::SshHostKeys => "ssh-host-keys",
            Self::AllowShortRsaHostKeys => "allow-short-rsa-host-keys",
            Self::RdpUseNla => "rdp-use-nla",
            Self::RdpCertificatePolicy => "rdp-certificate-policy",
            Self::RdpAdminSession => "rdp-admin-session",
            Self::VncSecurityMode => "vnc-security-mode",
            Self::AdbDirectory => "adb-directory",
            Self::AdbScreenQuality => "adb-screen-quality",
            Self::AdbScreenMaxSize => "adb-screen-max-size",
            Self::AdbScreenFps => "adb-screen-max-fps",
            Self::AdbScreenBitRate => "adb-screen-bit-rate",
            Self::AdbScreenPowerOn => "adb-screen-power-on",
            Self::AdbScreenOrientation => "adb-screen-orientation",
            Self::FtpInitialDirectory => "ftp-initial-directory",
            Self::FtpLocalInitialDirectory => "ftp-local-initial-directory",
            Self::FtpPassiveMode => "ftp-passive-mode",
            Self::FtpFilenameEncodingMode => "ftp-filename-encoding-mode",
            Self::FtpFilenameEncoding => "ftp-filename-encoding",
            Self::FtpAsciiMode => "ftp-ascii-mode",
            Self::FtpSecurityMode => "ftp-security-mode",
            Self::FtpTlsVersion => "ftp-tls-version",
            Self::FtpConnectTimeout => "ftp-connect-timeout",
            Self::Name => "display.name",
            Self::Host => "display.host",
            Self::AdbSerial => "display.adb-serial",
            Self::Tags => "display.tags",
            Self::Account => "display.account",
            Self::Password => "display.password",
            Self::AuthMode => "display.auth-mode",
            Self::Otp => "display.otp",
            Self::OtpAutoFill => "display.otp-auto-fill",
            Self::Key => "display.key",
            Self::SshAuthAgentEndpoint => "display.ssh-auth-agent-endpoint",
            Self::SshAuthAgentEnvironment => "display.ssh-auth-agent-environment",
            Self::SshAuthAgentSocket => "display.ssh-auth-agent-socket",
            Self::Proxy => "display.proxy",
            Self::ProxyJump => "display.proxy-jump",
            Self::ShellPath => "display.shell-path",
            Self::ShellArgs => "display.shell-args",
            Self::WorkingDir => "display.working-dir",
            Self::SerialPort => "display.serial-port",
            Self::BaudRate => "display.baud-rate",
            Self::DataBits => "display.data-bits",
            Self::Parity => "display.parity",
            Self::StopBits => "display.stop-bits",
            Self::FlowControl => "display.flow-control",
            Self::TelnetRawTcp => "display.telnet-raw-tcp",
            Self::TelnetKeepAlive => "display.telnet-keep-alive",
            Self::TelnetLocalEcho => "display.telnet-local-echo",
            Self::TelnetLocalLineEdit => "display.telnet-local-line-edit",
            Self::TelnetForceChar => "display.telnet-force-char",
            Self::TelnetSendNaws => "display.telnet-send-naws",
            Self::TelnetSendSga => "display.telnet-send-sga",
            Self::TelnetEnterMode => "display.telnet-enter-mode",
            Self::TelnetAutoLoginEnabled => "display.telnet-auto-login-enabled",
            Self::TelnetAutoLoginWake => "display.telnet-auto-login-wake",
            Self::TelnetAutoLoginTimeout => "display.telnet-auto-login-timeout",
            Self::TelnetAutoLoginRetries => "display.telnet-auto-login-retries",
            Self::TelnetAutoLoginUserPrompt => "display.telnet-auto-login-user-prompt",
            Self::TelnetAutoLoginPasswordPrompt => "display.telnet-auto-login-password-prompt",
            Self::TelnetAutoLoginSuccessPrompt => "display.telnet-auto-login-success-prompt",
            Self::TelnetAutoLoginFailurePrompt => "display.telnet-auto-login-failure-prompt",
            Self::RdpDomain => "display.rdp-domain",
            Self::RdpBackend => "display.rdp-backend",
            Self::RdpDisplayMode => "display.rdp-display-mode",
            Self::RdpWidth => "display.rdp-width",
            Self::RdpHeight => "display.rdp-height",
            Self::RdpWallpaper => "display.rdp-wallpaper",
            Self::RdpThemes => "display.rdp-themes",
            Self::RdpFontSmoothing => "display.rdp-font-smoothing",
            Self::RdpDesktopComposition => "display.rdp-desktop-composition",
            Self::RdpDisableFullWindowDrag => "display.rdp-disable-full-window-drag",
            Self::RdpDisableMenuAnimations => "display.rdp-disable-menu-animations",
            Self::RdpDisableCursorShadow => "display.rdp-disable-cursor-shadow",
            Self::RdpDisableCursorBlinking => "display.rdp-disable-cursor-blinking",
            Self::RdpAutoReconnect => "display.rdp-auto-reconnect",
            Self::RdpReconnectAttempts => "display.rdp-reconnect-attempts",
            Self::RdpRedirectClipboard => "display.rdp-redirect-clipboard",
            Self::RdpRedirectDrives => "display.rdp-redirect-drives",
            Self::RdpDriveLetters => "display.rdp-drive-letters",
            Self::RdpCustomDrivePath => "display.rdp-custom-drive-path",
            Self::RdpRedirectPrinters => "display.rdp-redirect-printers",
            Self::RdpRedirectPorts => "display.rdp-redirect-ports",
            Self::RdpRedirectSmartcards => "display.rdp-redirect-smartcards",
            Self::RdpRedirectMicrophone => "display.rdp-redirect-microphone",
            Self::RdpRedirectWebauthn => "display.rdp-redirect-webauthn",
            Self::RdpAudio => "display.rdp-audio",
            Self::VncScaleMode => "display.vnc-scale-mode",
            Self::VncClipboard => "display.vnc-clipboard",
            Self::VncShared => "display.vnc-shared",
            Self::VncViewOnly => "display.vnc-view-only",
            Self::VncReconnect => "display.vnc-reconnect",
            Self::VncReconnectAttempts => "display.vnc-reconnect-attempts",
            Self::RecordingUseGlobal => "display.recording-use-global",
            Self::RecordingAutoStart => "display.recording-auto-start",
            Self::RecordingMode => "display.recording-mode",
            Self::AgentExternal => "display.agent-external",
            Self::AgentStoredKeys => "display.agent-stored-keys",
            Self::AgentPolicy => "display.agent-policy",
            Self::AgentEndpoints => "display.agent-endpoints",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        EDITABLE_FIELDS
            .iter()
            .copied()
            .find(|field| field.key() == key)
    }

    /// Fields the batch editor can write. Everything else in the enum is
    /// rendered for position parity with the connection editor and is always
    /// disabled, so it must never produce a widget id or a patch.
    pub fn is_editable(self) -> bool {
        EDITABLE_FIELDS.contains(&self)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::EtServerPath => "et.serverPath",
            Self::MoshServerPath => "mosh.serverPath",
            Self::EtTcpHost => "et.tcpHost",
            Self::MoshUdpHost => "mosh.udpHost",
            Self::EtTcpPort => "et.tcpPort",
            Self::MoshPortStart => "mosh.portStart",
            Self::MoshPortEnd => "mosh.portEnd",
            Self::MoshPrediction => "mosh.prediction",

            Self::SpiceTcpPort => "spice.tcpPort",
            Self::SpiceTlsPort => "spice.tlsPort",
            Self::SpiceHttpProxy => "spice.httpProxy",
            Self::SpiceCaPem => "spice.caPem",
            Self::SpiceCertificateSubject => "spice.certificateSubject",
            Self::SpiceRequireTls => "spice.requireTls",
            Self::SpiceDynamicResolution => "spice.dynamicResolution",
            Self::SpiceFitWindow => "spice.fitWindow",
            Self::SpiceViewOnly => "spice.viewOnly",
            Self::SpiceClipboardToGuest => "spice.clipboardToGuest",
            Self::SpiceClipboardFromGuest => "spice.clipboardFromGuest",
            Self::SpiceAudioPlayback => "spice.audioPlayback",
            Self::SpiceFileTransfer => "spice.fileTransfer",
            Self::SpiceReconnectAttempts => "spice.reconnectAttempts",
            Self::Group => "dialog.group",
            Self::Description => "dialog.description",
            Self::Icon => "dialog.icon",
            Self::IconAutoDetect => "dialog.iconAutoDetect",
            Self::Port => "dialog.port",
            Self::Username => "dialog.username",
            Self::Encoding => "connection.encoding",
            Self::Backspace => "dialog.backspaceMode",
            Self::SshProfile => "dialog.sshProfile",
            Self::TerminalType => "dialog.sshTerminalType",
            Self::SshCompatibility => "dialog.sshCompatibilityMode",
            Self::DynamicTabTitle => "dialog.dynamicTabTitle",
            Self::SftpEnabled => "dialog.enabled",
            Self::SftpCompatibility => "dialog.sftpCompatibilityMode",
            Self::SftpCwdFollow => "dialog.sftpCwdFollowMode",
            Self::SftpShellTimeout => "dialog.sftpShellDetectionTimeout",
            Self::SftpFilenameEncoding => "dialog.sftpFilenameEncoding",
            Self::SftpPipelineDepth => "dialog.sftpPipelineDepth",
            Self::X11 => "dialog.x11Forwarding",
            Self::AgentForwarding => "dialog.sshAgentForwarding",
            Self::PostLoginEnabled => "dialog.enabled",
            Self::PostLoginInterpretEscapes => "dialog.interpretEscapes",
            Self::PostLoginCommand => "dialog.postLoginCommandContent",
            Self::PostLoginDelay => "dialog.postLoginDelay",
            Self::SshAlgorithmMode => "dialog.algorithmMode",
            Self::SshKex => "dialog.algorithmKexTab",
            Self::SshCiphers => "dialog.algorithmCiphersTab",
            Self::SshMacs => "dialog.algorithmMacsTab",
            Self::SshHostKeys => "dialog.algorithmHostKeysTab",
            Self::AllowShortRsaHostKeys => "dialog.allowShortRsaHostKeys",
            Self::RdpUseNla => "dialog.rdpUseNla",
            Self::RdpCertificatePolicy => "dialog.rdpCertificatePolicy",
            Self::RdpAdminSession => "dialog.rdpAdministrativeSession",
            Self::VncSecurityMode => "dialog.vncSecurityMode",
            Self::AdbDirectory => "android.directory",
            Self::AdbScreenQuality => "android.qualityPreset",
            Self::AdbScreenMaxSize => "android.maxSize",
            Self::AdbScreenFps => "android.maxFps",
            Self::AdbScreenBitRate => "android.bitRate",
            Self::AdbScreenPowerOn => "android.powerOn",
            Self::AdbScreenOrientation => "android.orientation",
            Self::FtpInitialDirectory => "dialog.ftpInitialDirectory",
            Self::FtpLocalInitialDirectory => "dialog.ftpLocalInitialDirectory",
            Self::FtpPassiveMode => "dialog.ftpPassiveMode",
            Self::FtpFilenameEncodingMode => "dialog.filenameEncodingTitle",
            Self::FtpFilenameEncoding => "dialog.filenameEncodingLabel",
            Self::FtpAsciiMode => "dialog.ftpAsciiMode",
            Self::FtpSecurityMode => "dialog.ftpSecurityMode",
            Self::FtpTlsVersion => "dialog.ftpTlsVersion",
            Self::FtpConnectTimeout => "dialog.ftpConnectTimeout",
            Self::Name => "dialog.connectionName",
            Self::Host => "dialog.host",
            Self::AdbSerial => "android.deviceSerial",
            Self::Tags => "dialog.tags",
            Self::Account => "dialog.account",
            Self::Password => "dialog.password",
            Self::AuthMode => "dialog.authentication",
            Self::Otp => "dialog.selectOtp",
            Self::OtpAutoFill => "dialog.autoFillOtp",
            Self::Key => "dialog.privateKey",
            Self::SshAuthAgentEndpoint => "dialog.sshAgentEndpoint",
            Self::SshAuthAgentEnvironment => "dialog.sshAgentEnvironmentVariable",
            Self::SshAuthAgentSocket => "dialog.sshAgentSocketPath",
            Self::Proxy => "dialog.proxySelect",
            Self::ProxyJump => "dialog.selectProxyJump",
            Self::ShellPath => "dialog.shellPath",
            Self::ShellArgs => "dialog.shellArgs",
            Self::WorkingDir => "dialog.workingDir",
            Self::SerialPort => "dialog.serialPort",
            Self::BaudRate => "dialog.baudRate",
            Self::DataBits => "dialog.dataBits",
            Self::Parity => "dialog.parity",
            Self::StopBits => "dialog.stopBits",
            Self::FlowControl => "dialog.serialFlowControl",
            Self::TelnetRawTcp => "dialog.telnetRawTcpCli",
            Self::TelnetKeepAlive => "dialog.telnetKeepAliveInterval",
            Self::TelnetLocalEcho => "dialog.telnetLocalEcho",
            Self::TelnetLocalLineEdit => "dialog.telnetLocalLineEdit",
            Self::TelnetForceChar => "dialog.telnetForceCharAtATime",
            Self::TelnetSendNaws => "dialog.telnetSendNaws",
            Self::TelnetSendSga => "dialog.telnetSendSga",
            Self::TelnetEnterMode => "dialog.telnetEnterMode",
            Self::TelnetAutoLoginEnabled => "dialog.enabled",
            Self::TelnetAutoLoginWake => "dialog.telnetAutoLoginWakeEnter",
            Self::TelnetAutoLoginTimeout => "dialog.telnetAutoLoginTimeout",
            Self::TelnetAutoLoginRetries => "dialog.telnetAutoLoginMaxRetries",
            Self::TelnetAutoLoginUserPrompt => "dialog.telnetAutoLoginUsernamePrompt",
            Self::TelnetAutoLoginPasswordPrompt => "dialog.telnetAutoLoginPasswordPrompt",
            Self::TelnetAutoLoginSuccessPrompt => "dialog.telnetAutoLoginSuccessPrompt",
            Self::TelnetAutoLoginFailurePrompt => "dialog.telnetAutoLoginFailurePrompt",
            Self::RdpDomain => "dialog.rdpDomain",
            Self::RdpBackend => "dialog.rdpBackend",
            Self::RdpDisplayMode => "dialog.rdpDisplayMode",
            Self::RdpWidth => "dialog.rdpWidth",
            Self::RdpHeight => "dialog.rdpHeight",
            Self::RdpWallpaper => "dialog.rdpWallpaper",
            Self::RdpThemes => "dialog.rdpThemes",
            Self::RdpFontSmoothing => "dialog.rdpFontSmoothing",
            Self::RdpDesktopComposition => "dialog.rdpDesktopComposition",
            Self::RdpDisableFullWindowDrag => "dialog.rdpDisableFullWindowDrag",
            Self::RdpDisableMenuAnimations => "dialog.rdpDisableMenuAnimations",
            Self::RdpDisableCursorShadow => "dialog.rdpDisableCursorShadow",
            Self::RdpDisableCursorBlinking => "dialog.rdpDisableCursorBlinking",
            Self::RdpAutoReconnect => "dialog.rdpAutoReconnect",
            Self::RdpReconnectAttempts => "dialog.rdpReconnectAttempts",
            Self::RdpRedirectClipboard => "dialog.rdpRedirectClipboard",
            Self::RdpRedirectDrives => "dialog.rdpRedirectDrives",
            Self::RdpDriveLetters => "dialog.rdpDriveLetters",
            Self::RdpCustomDrivePath => "dialog.rdpCustomDrive",
            Self::RdpRedirectPrinters => "dialog.rdpRedirectPrinters",
            Self::RdpRedirectPorts => "dialog.rdpRedirectPorts",
            Self::RdpRedirectSmartcards => "dialog.rdpRedirectSmartcards",
            Self::RdpRedirectMicrophone => "dialog.rdpRedirectMicrophone",
            Self::RdpRedirectWebauthn => "dialog.rdpRedirectWebauthn",
            Self::RdpAudio => "dialog.rdpAudio",
            Self::VncScaleMode => "dialog.vncScaleMode",
            Self::VncClipboard => "dialog.vncClipboard",
            Self::VncShared => "dialog.vncSharedSession",
            Self::VncViewOnly => "dialog.vncViewOnly",
            Self::VncReconnect => "dialog.vncReconnect",
            Self::VncReconnectAttempts => "dialog.vncReconnectAttempts",
            Self::RecordingUseGlobal => "dialog.recordingUseGlobal",
            Self::RecordingAutoStart => "dialog.recordingAutoStart",
            Self::RecordingMode => "dialog.recordingMode",
            Self::AgentExternal => "dialog.sshAgentExternalSource",
            Self::AgentStoredKeys => "dialog.sshAgentStoredKeysSource",
            Self::AgentPolicy => "dialog.sshAgentForwardingPolicy",
            Self::AgentEndpoints => "dialog.sshAgentEndpointList",
        }
    }

    pub fn is_bool(self) -> bool {
        matches!(
            self,
            Self::SpiceRequireTls
                | Self::SpiceDynamicResolution
                | Self::SpiceFitWindow
                | Self::SpiceViewOnly
                | Self::SpiceClipboardToGuest
                | Self::SpiceClipboardFromGuest
                | Self::SpiceAudioPlayback
                | Self::SpiceFileTransfer
                | Self::IconAutoDetect
                | Self::DynamicTabTitle
                | Self::SshCompatibility
                | Self::AllowShortRsaHostKeys
                | Self::SftpEnabled
                | Self::SftpCompatibility
                | Self::X11
                | Self::AgentForwarding
                | Self::PostLoginEnabled
                | Self::PostLoginInterpretEscapes
                | Self::RdpUseNla
                | Self::RdpAdminSession
                | Self::OtpAutoFill
                | Self::TelnetRawTcp
                | Self::TelnetLocalEcho
                | Self::TelnetLocalLineEdit
                | Self::TelnetForceChar
                | Self::TelnetSendNaws
                | Self::TelnetSendSga
                | Self::TelnetAutoLoginEnabled
                | Self::TelnetAutoLoginWake
                | Self::RdpWallpaper
                | Self::RdpThemes
                | Self::RdpFontSmoothing
                | Self::RdpDesktopComposition
                | Self::RdpDisableFullWindowDrag
                | Self::RdpDisableMenuAnimations
                | Self::RdpDisableCursorShadow
                | Self::RdpDisableCursorBlinking
                | Self::RdpAutoReconnect
                | Self::RdpRedirectClipboard
                | Self::RdpRedirectDrives
                | Self::RdpRedirectPrinters
                | Self::RdpRedirectPorts
                | Self::RdpRedirectSmartcards
                | Self::RdpRedirectMicrophone
                | Self::RdpRedirectWebauthn
                | Self::VncClipboard
                | Self::VncShared
                | Self::VncViewOnly
                | Self::VncReconnect
                | Self::RecordingUseGlobal
                | Self::RecordingAutoStart
                | Self::AgentExternal
                | Self::AgentStoredKeys
                | Self::AdbScreenPowerOn
                | Self::FtpAsciiMode
        )
    }
}

/// Fields the batch editor writes. Each one keeps its connection-editor
/// position; the connection editor labels stay in place for the rest.
pub const EDITABLE_FIELDS: [BatchFieldKey; 146] = [
    BatchFieldKey::EtServerPath,
    BatchFieldKey::MoshServerPath,
    BatchFieldKey::EtTcpHost,
    BatchFieldKey::MoshUdpHost,
    BatchFieldKey::EtTcpPort,
    BatchFieldKey::MoshPortStart,
    BatchFieldKey::MoshPortEnd,
    BatchFieldKey::MoshPrediction,
    BatchFieldKey::SpiceTcpPort,
    BatchFieldKey::SpiceTlsPort,
    BatchFieldKey::SpiceHttpProxy,
    BatchFieldKey::SpiceCaPem,
    BatchFieldKey::SpiceCertificateSubject,
    BatchFieldKey::SpiceRequireTls,
    BatchFieldKey::SpiceDynamicResolution,
    BatchFieldKey::SpiceFitWindow,
    BatchFieldKey::SpiceViewOnly,
    BatchFieldKey::SpiceClipboardToGuest,
    BatchFieldKey::SpiceClipboardFromGuest,
    BatchFieldKey::SpiceAudioPlayback,
    BatchFieldKey::SpiceFileTransfer,
    BatchFieldKey::SpiceReconnectAttempts,
    BatchFieldKey::Group,
    BatchFieldKey::Description,
    BatchFieldKey::Icon,
    BatchFieldKey::IconAutoDetect,
    BatchFieldKey::Port,
    BatchFieldKey::Username,
    BatchFieldKey::Encoding,
    BatchFieldKey::Backspace,
    BatchFieldKey::SshProfile,
    BatchFieldKey::TerminalType,
    BatchFieldKey::SshCompatibility,
    BatchFieldKey::DynamicTabTitle,
    BatchFieldKey::SftpEnabled,
    BatchFieldKey::SftpCompatibility,
    BatchFieldKey::SftpCwdFollow,
    BatchFieldKey::SftpShellTimeout,
    BatchFieldKey::SftpFilenameEncoding,
    BatchFieldKey::SftpPipelineDepth,
    BatchFieldKey::X11,
    BatchFieldKey::AgentForwarding,
    BatchFieldKey::PostLoginEnabled,
    BatchFieldKey::PostLoginInterpretEscapes,
    BatchFieldKey::PostLoginCommand,
    BatchFieldKey::PostLoginDelay,
    BatchFieldKey::SshAlgorithmMode,
    BatchFieldKey::SshKex,
    BatchFieldKey::SshCiphers,
    BatchFieldKey::SshMacs,
    BatchFieldKey::SshHostKeys,
    BatchFieldKey::AllowShortRsaHostKeys,
    BatchFieldKey::RdpUseNla,
    BatchFieldKey::RdpCertificatePolicy,
    BatchFieldKey::RdpAdminSession,
    BatchFieldKey::VncSecurityMode,
    BatchFieldKey::Tags,
    BatchFieldKey::Account,
    BatchFieldKey::Password,
    BatchFieldKey::AuthMode,
    BatchFieldKey::Otp,
    BatchFieldKey::OtpAutoFill,
    BatchFieldKey::Key,
    BatchFieldKey::SshAuthAgentEndpoint,
    BatchFieldKey::SshAuthAgentEnvironment,
    BatchFieldKey::SshAuthAgentSocket,
    BatchFieldKey::Proxy,
    BatchFieldKey::ProxyJump,
    BatchFieldKey::ShellPath,
    BatchFieldKey::ShellArgs,
    BatchFieldKey::WorkingDir,
    BatchFieldKey::SerialPort,
    BatchFieldKey::BaudRate,
    BatchFieldKey::DataBits,
    BatchFieldKey::Parity,
    BatchFieldKey::StopBits,
    BatchFieldKey::FlowControl,
    BatchFieldKey::TelnetRawTcp,
    BatchFieldKey::TelnetKeepAlive,
    BatchFieldKey::TelnetLocalEcho,
    BatchFieldKey::TelnetLocalLineEdit,
    BatchFieldKey::TelnetForceChar,
    BatchFieldKey::TelnetSendNaws,
    BatchFieldKey::TelnetSendSga,
    BatchFieldKey::TelnetEnterMode,
    BatchFieldKey::TelnetAutoLoginEnabled,
    BatchFieldKey::TelnetAutoLoginWake,
    BatchFieldKey::TelnetAutoLoginTimeout,
    BatchFieldKey::TelnetAutoLoginRetries,
    BatchFieldKey::TelnetAutoLoginUserPrompt,
    BatchFieldKey::TelnetAutoLoginPasswordPrompt,
    BatchFieldKey::TelnetAutoLoginSuccessPrompt,
    BatchFieldKey::TelnetAutoLoginFailurePrompt,
    BatchFieldKey::RdpDomain,
    BatchFieldKey::RdpBackend,
    BatchFieldKey::RdpDisplayMode,
    BatchFieldKey::RdpWidth,
    BatchFieldKey::RdpHeight,
    BatchFieldKey::RdpWallpaper,
    BatchFieldKey::RdpThemes,
    BatchFieldKey::RdpFontSmoothing,
    BatchFieldKey::RdpDesktopComposition,
    BatchFieldKey::RdpDisableFullWindowDrag,
    BatchFieldKey::RdpDisableMenuAnimations,
    BatchFieldKey::RdpDisableCursorShadow,
    BatchFieldKey::RdpDisableCursorBlinking,
    BatchFieldKey::RdpAutoReconnect,
    BatchFieldKey::RdpReconnectAttempts,
    BatchFieldKey::RdpRedirectClipboard,
    BatchFieldKey::RdpRedirectDrives,
    BatchFieldKey::RdpDriveLetters,
    BatchFieldKey::RdpCustomDrivePath,
    BatchFieldKey::RdpRedirectPrinters,
    BatchFieldKey::RdpRedirectPorts,
    BatchFieldKey::RdpRedirectSmartcards,
    BatchFieldKey::RdpRedirectMicrophone,
    BatchFieldKey::RdpRedirectWebauthn,
    BatchFieldKey::RdpAudio,
    BatchFieldKey::VncScaleMode,
    BatchFieldKey::VncClipboard,
    BatchFieldKey::VncShared,
    BatchFieldKey::VncViewOnly,
    BatchFieldKey::VncReconnect,
    BatchFieldKey::VncReconnectAttempts,
    BatchFieldKey::RecordingUseGlobal,
    BatchFieldKey::RecordingAutoStart,
    BatchFieldKey::RecordingMode,
    BatchFieldKey::AgentExternal,
    BatchFieldKey::AgentStoredKeys,
    BatchFieldKey::AgentPolicy,
    BatchFieldKey::AdbDirectory,
    BatchFieldKey::AdbScreenQuality,
    BatchFieldKey::AdbScreenMaxSize,
    BatchFieldKey::AdbScreenFps,
    BatchFieldKey::AdbScreenBitRate,
    BatchFieldKey::AdbScreenPowerOn,
    BatchFieldKey::AdbScreenOrientation,
    BatchFieldKey::FtpInitialDirectory,
    BatchFieldKey::FtpLocalInitialDirectory,
    BatchFieldKey::FtpPassiveMode,
    BatchFieldKey::FtpFilenameEncodingMode,
    BatchFieldKey::FtpFilenameEncoding,
    BatchFieldKey::FtpAsciiMode,
    BatchFieldKey::FtpSecurityMode,
    BatchFieldKey::FtpTlsVersion,
    BatchFieldKey::FtpConnectTimeout,
];

/// Fields that exist in the connection editor but cannot be batch-written.
/// They are rendered `disabled` in their original position and never enter a
/// patch, so their value is only ever read for display.
pub const DISPLAY_FIELDS: [BatchFieldKey; 4] = [
    BatchFieldKey::Name,
    BatchFieldKey::Host,
    BatchFieldKey::AdbSerial,
    BatchFieldKey::AgentEndpoints,
];

/// The only row-level actions the batch editor offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchFieldAction {
    /// Text and list fields: deleting the content clears the value.
    None,
    /// Booleans, enums, steppers and dropdowns: writes the documented default.
    ResetDefault,
    /// The inline password row: removes the stored credential.
    ClearPassword,
}

impl BatchFieldKey {
    pub const fn action(self) -> BatchFieldAction {
        match self {
            Self::SpiceTcpPort => BatchFieldAction::None,
            Self::SpiceTlsPort => BatchFieldAction::None,
            Self::SpiceHttpProxy => BatchFieldAction::None,
            Self::SpiceCaPem => BatchFieldAction::None,
            Self::SpiceCertificateSubject => BatchFieldAction::None,
            Self::Password => BatchFieldAction::ClearPassword,
            Self::Group
            | Self::Description
            | Self::Icon
            | Self::Name
            | Self::Host
            | Self::AdbSerial
            | Self::AgentEndpoints
            | Self::Tags
            | Self::PostLoginCommand
            | Self::Account
            | Self::Otp
            | Self::Key
            | Self::SshAuthAgentEndpoint
            | Self::SshAuthAgentEnvironment
            | Self::SshAuthAgentSocket
            | Self::Proxy
            | Self::ProxyJump
            | Self::SshKex
            | Self::SshCiphers
            | Self::SshMacs
            | Self::SshHostKeys
            | Self::ShellPath
            | Self::ShellArgs
            | Self::WorkingDir
            | Self::TelnetAutoLoginUserPrompt
            | Self::TelnetAutoLoginPasswordPrompt
            | Self::TelnetAutoLoginSuccessPrompt
            | Self::TelnetAutoLoginFailurePrompt
            | Self::RdpDomain
            | Self::RdpDriveLetters
            | Self::RdpCustomDrivePath
            | Self::AdbDirectory
            | Self::FtpInitialDirectory
            | Self::FtpLocalInitialDirectory
            | Self::FtpFilenameEncoding => BatchFieldAction::None,
            _ => BatchFieldAction::ResetDefault,
        }
    }
}
pub fn batch_field_rdp_group(field: BatchFieldKey) -> Option<RdpBatchFieldGroup> {
    match field {
        BatchFieldKey::RdpDomain | BatchFieldKey::RdpBackend => Some(RdpBatchFieldGroup::General),
        BatchFieldKey::RdpWidth | BatchFieldKey::RdpHeight => Some(RdpBatchFieldGroup::Dimensions),
        BatchFieldKey::RdpUseNla
        | BatchFieldKey::RdpCertificatePolicy
        | BatchFieldKey::RdpAdminSession
        | BatchFieldKey::RdpDisplayMode
        | BatchFieldKey::RdpWallpaper
        | BatchFieldKey::RdpThemes
        | BatchFieldKey::RdpFontSmoothing
        | BatchFieldKey::RdpDesktopComposition
        | BatchFieldKey::RdpDisableFullWindowDrag
        | BatchFieldKey::RdpDisableMenuAnimations
        | BatchFieldKey::RdpDisableCursorShadow
        | BatchFieldKey::RdpDisableCursorBlinking
        | BatchFieldKey::RdpAutoReconnect
        | BatchFieldKey::RdpReconnectAttempts
        | BatchFieldKey::RdpRedirectClipboard
        | BatchFieldKey::RdpRedirectDrives
        | BatchFieldKey::RdpDriveLetters
        | BatchFieldKey::RdpCustomDrivePath
        | BatchFieldKey::RdpRedirectPrinters
        | BatchFieldKey::RdpRedirectPorts
        | BatchFieldKey::RdpRedirectSmartcards
        | BatchFieldKey::RdpRedirectMicrophone
        | BatchFieldKey::RdpRedirectWebauthn
        | BatchFieldKey::RdpAudio => Some(RdpBatchFieldGroup::SecurityAndDisplay),
        _ => None,
    }
}

fn is_network_kind(kind: ConnectionBatchKind) -> bool {
    matches!(
        kind,
        ConnectionBatchKind::Et
            | ConnectionBatchKind::Mosh
            | ConnectionBatchKind::Ssh
            | ConnectionBatchKind::Telnet
            | ConnectionBatchKind::Rdp
            | ConnectionBatchKind::Vnc
            | ConnectionBatchKind::Spice
    )
}

/// Fields whose meaning does not depend on the protocol.
pub fn is_kind_independent(field: BatchFieldKey) -> bool {
    matches!(
        field,
        BatchFieldKey::Group
            | BatchFieldKey::Description
            | BatchFieldKey::Icon
            | BatchFieldKey::IconAutoDetect
            | BatchFieldKey::Name
            | BatchFieldKey::Tags
    )
}

/// Whether the field exists in the connection editor for `kind`. Fields that
/// do not exist are skipped; they never add an extra row.
pub fn batch_field_in_kind(
    kind: ConnectionBatchKind,
    field: BatchFieldKey,
    sftp_section: bool,
) -> bool {
    use ConnectionBatchKind::{LocalTerminal, Rdp, Serial, Ssh, Telnet, Vnc};
    if kind == ConnectionBatchKind::Sftp {
        return batch_field_in_kind(Ssh, field, false)
            && sftp_section
            && !matches!(
                field,
                BatchFieldKey::SftpEnabled
                    | BatchFieldKey::SftpCwdFollow
                    | BatchFieldKey::SftpShellTimeout
            );
    }
    if kind == ConnectionBatchKind::Et {
        if matches!(
            field,
            BatchFieldKey::EtServerPath | BatchFieldKey::EtTcpHost | BatchFieldKey::EtTcpPort
        ) {
            return true;
        }
        if field == BatchFieldKey::Encoding {
            return true;
        }
        if matches!(
            field,
            BatchFieldKey::MoshServerPath
                | BatchFieldKey::MoshUdpHost
                | BatchFieldKey::MoshPortStart
                | BatchFieldKey::MoshPortEnd
                | BatchFieldKey::MoshPrediction
        ) {
            return false;
        }
        return batch_field_in_kind(ConnectionBatchKind::Mosh, field, false);
    }
    if kind == ConnectionBatchKind::Mosh {
        if matches!(
            field,
            BatchFieldKey::MoshServerPath
                | BatchFieldKey::MoshUdpHost
                | BatchFieldKey::MoshPortStart
                | BatchFieldKey::MoshPortEnd
                | BatchFieldKey::MoshPrediction
        ) {
            return true;
        }
        if matches!(
            field,
            BatchFieldKey::Encoding
                | BatchFieldKey::SshProfile
                | BatchFieldKey::SshCompatibility
                | BatchFieldKey::TerminalType
                | BatchFieldKey::X11
                | BatchFieldKey::AgentForwarding
                | BatchFieldKey::AgentExternal
                | BatchFieldKey::AgentStoredKeys
                | BatchFieldKey::AgentPolicy
                | BatchFieldKey::AgentEndpoints
                | BatchFieldKey::SftpCwdFollow
        ) {
            return false;
        }
        return batch_field_in_kind(ConnectionBatchKind::Ssh, field, false);
    }
    if is_kind_independent(field) {
        return true;
    }
    match field {
        BatchFieldKey::EtServerPath | BatchFieldKey::EtTcpHost | BatchFieldKey::EtTcpPort => {
            kind == ConnectionBatchKind::Et
        }
        BatchFieldKey::MoshServerPath
        | BatchFieldKey::MoshUdpHost
        | BatchFieldKey::MoshPortStart
        | BatchFieldKey::MoshPortEnd
        | BatchFieldKey::MoshPrediction => kind == ConnectionBatchKind::Mosh,

        BatchFieldKey::Host | BatchFieldKey::Port => {
            (is_network_kind(kind)
                && !(field == BatchFieldKey::Port && kind == ConnectionBatchKind::Spice))
                || matches!(kind, ConnectionBatchKind::Ftp | ConnectionBatchKind::Adb)
        }
        BatchFieldKey::SpiceTcpPort
        | BatchFieldKey::SpiceTlsPort
        | BatchFieldKey::SpiceHttpProxy
        | BatchFieldKey::SpiceCaPem
        | BatchFieldKey::SpiceCertificateSubject
        | BatchFieldKey::SpiceRequireTls
        | BatchFieldKey::SpiceDynamicResolution
        | BatchFieldKey::SpiceFitWindow
        | BatchFieldKey::SpiceViewOnly
        | BatchFieldKey::SpiceClipboardToGuest
        | BatchFieldKey::SpiceClipboardFromGuest
        | BatchFieldKey::SpiceAudioPlayback
        | BatchFieldKey::SpiceFileTransfer
        | BatchFieldKey::SpiceReconnectAttempts => kind == ConnectionBatchKind::Spice,
        BatchFieldKey::Username => is_network_kind(kind) || kind == ConnectionBatchKind::Ftp,
        BatchFieldKey::Account | BatchFieldKey::Password | BatchFieldKey::AuthMode => {
            is_network_kind(kind) || kind == ConnectionBatchKind::Ftp
        }
        BatchFieldKey::Otp
        | BatchFieldKey::OtpAutoFill
        | BatchFieldKey::Key
        | BatchFieldKey::SshAuthAgentEndpoint
        | BatchFieldKey::SshAuthAgentEnvironment
        | BatchFieldKey::SshAuthAgentSocket => kind == Ssh,
        // A browser page can be routed through a shared proxy or an SSH jump
        // host: each tab's loopback relay carries credentials, commands and
        // jump channels on the engine's behalf.
        BatchFieldKey::Proxy | BatchFieldKey::ProxyJump => {
            is_network_kind(kind) || kind == ConnectionBatchKind::Browser
        }
        BatchFieldKey::ShellPath | BatchFieldKey::ShellArgs | BatchFieldKey::WorkingDir => {
            kind == LocalTerminal
        }
        BatchFieldKey::SerialPort
        | BatchFieldKey::BaudRate
        | BatchFieldKey::DataBits
        | BatchFieldKey::Parity
        | BatchFieldKey::StopBits
        | BatchFieldKey::FlowControl => kind == Serial,
        BatchFieldKey::TelnetRawTcp
        | BatchFieldKey::TelnetKeepAlive
        | BatchFieldKey::TelnetLocalEcho
        | BatchFieldKey::TelnetLocalLineEdit
        | BatchFieldKey::TelnetForceChar
        | BatchFieldKey::TelnetSendNaws
        | BatchFieldKey::TelnetSendSga
        | BatchFieldKey::TelnetEnterMode
        | BatchFieldKey::TelnetAutoLoginEnabled
        | BatchFieldKey::TelnetAutoLoginWake
        | BatchFieldKey::TelnetAutoLoginTimeout
        | BatchFieldKey::TelnetAutoLoginRetries
        | BatchFieldKey::TelnetAutoLoginUserPrompt
        | BatchFieldKey::TelnetAutoLoginPasswordPrompt
        | BatchFieldKey::TelnetAutoLoginSuccessPrompt
        | BatchFieldKey::TelnetAutoLoginFailurePrompt => kind == Telnet,
        BatchFieldKey::RdpDomain
        | BatchFieldKey::RdpBackend
        | BatchFieldKey::RdpDisplayMode
        | BatchFieldKey::RdpWidth
        | BatchFieldKey::RdpHeight
        | BatchFieldKey::RdpWallpaper
        | BatchFieldKey::RdpThemes
        | BatchFieldKey::RdpFontSmoothing
        | BatchFieldKey::RdpDesktopComposition
        | BatchFieldKey::RdpDisableFullWindowDrag
        | BatchFieldKey::RdpDisableMenuAnimations
        | BatchFieldKey::RdpDisableCursorShadow
        | BatchFieldKey::RdpDisableCursorBlinking
        | BatchFieldKey::RdpAutoReconnect
        | BatchFieldKey::RdpReconnectAttempts
        | BatchFieldKey::RdpRedirectClipboard
        | BatchFieldKey::RdpRedirectDrives
        | BatchFieldKey::RdpDriveLetters
        | BatchFieldKey::RdpCustomDrivePath
        | BatchFieldKey::RdpRedirectPrinters
        | BatchFieldKey::RdpRedirectPorts
        | BatchFieldKey::RdpRedirectSmartcards
        | BatchFieldKey::RdpRedirectMicrophone
        | BatchFieldKey::RdpRedirectWebauthn
        | BatchFieldKey::RdpAudio => kind == Rdp,
        BatchFieldKey::VncScaleMode
        | BatchFieldKey::VncClipboard
        | BatchFieldKey::VncShared
        | BatchFieldKey::VncViewOnly
        | BatchFieldKey::VncReconnect
        | BatchFieldKey::VncReconnectAttempts => kind == Vnc,
        BatchFieldKey::Encoding => matches!(kind, Ssh | LocalTerminal | Telnet | Serial),
        BatchFieldKey::Backspace => matches!(kind, Ssh | Telnet | Serial),
        BatchFieldKey::DynamicTabTitle => matches!(kind, Ssh | LocalTerminal),
        BatchFieldKey::SshProfile
        | BatchFieldKey::TerminalType
        | BatchFieldKey::SshCompatibility => kind == Ssh,
        BatchFieldKey::PostLoginEnabled
        | BatchFieldKey::PostLoginInterpretEscapes
        | BatchFieldKey::PostLoginCommand
        | BatchFieldKey::PostLoginDelay => matches!(kind, Ssh | LocalTerminal),
        BatchFieldKey::SftpEnabled
        | BatchFieldKey::SftpCompatibility
        | BatchFieldKey::SftpCwdFollow
        | BatchFieldKey::SftpShellTimeout
        | BatchFieldKey::SftpFilenameEncoding
        | BatchFieldKey::SftpPipelineDepth
        | BatchFieldKey::X11
        | BatchFieldKey::AgentForwarding
        | BatchFieldKey::SshAlgorithmMode
        | BatchFieldKey::SshKex
        | BatchFieldKey::SshCiphers
        | BatchFieldKey::SshMacs
        | BatchFieldKey::SshHostKeys
        | BatchFieldKey::AllowShortRsaHostKeys
        | BatchFieldKey::AgentExternal
        | BatchFieldKey::AgentStoredKeys
        | BatchFieldKey::AgentPolicy
        | BatchFieldKey::AgentEndpoints => kind == Ssh,
        BatchFieldKey::RdpUseNla
        | BatchFieldKey::RdpCertificatePolicy
        | BatchFieldKey::RdpAdminSession => kind == Rdp,
        BatchFieldKey::VncSecurityMode => kind == Vnc,
        BatchFieldKey::AdbDirectory
        | BatchFieldKey::AdbSerial
        | BatchFieldKey::AdbScreenQuality
        | BatchFieldKey::AdbScreenMaxSize
        | BatchFieldKey::AdbScreenFps
        | BatchFieldKey::AdbScreenBitRate
        | BatchFieldKey::AdbScreenPowerOn
        | BatchFieldKey::AdbScreenOrientation => kind == ConnectionBatchKind::Adb,
        BatchFieldKey::FtpInitialDirectory
        | BatchFieldKey::FtpLocalInitialDirectory
        | BatchFieldKey::FtpPassiveMode
        | BatchFieldKey::FtpFilenameEncodingMode
        | BatchFieldKey::FtpFilenameEncoding
        | BatchFieldKey::FtpAsciiMode
        | BatchFieldKey::FtpSecurityMode
        | BatchFieldKey::FtpTlsVersion
        | BatchFieldKey::FtpConnectTimeout => kind == ConnectionBatchKind::Ftp,
        BatchFieldKey::Group
        | BatchFieldKey::Description
        | BatchFieldKey::Icon
        | BatchFieldKey::IconAutoDetect
        | BatchFieldKey::Name
        | BatchFieldKey::Tags => true,
        BatchFieldKey::RecordingUseGlobal
        | BatchFieldKey::RecordingAutoStart
        | BatchFieldKey::RecordingMode => matches!(kind, Ssh | LocalTerminal | Telnet | Serial),
    }
}

pub const BATCH_KINDS: [ConnectionBatchKind; 12] = [
    ConnectionBatchKind::Ssh,
    ConnectionBatchKind::Sftp,
    ConnectionBatchKind::Mosh,
    ConnectionBatchKind::Et,
    ConnectionBatchKind::Telnet,
    ConnectionBatchKind::Rdp,
    ConnectionBatchKind::Vnc,
    ConnectionBatchKind::Spice,
    ConnectionBatchKind::Adb,
    ConnectionBatchKind::Ftp,
    ConnectionBatchKind::LocalTerminal,
    ConnectionBatchKind::Serial,
];

pub fn batch_kind_value(kind: ConnectionBatchKind) -> &'static str {
    match kind {
        ConnectionBatchKind::Ssh => "ssh",
        ConnectionBatchKind::Sftp => "sftp",
        ConnectionBatchKind::Et => "et",
        ConnectionBatchKind::Mosh => "mosh",
        ConnectionBatchKind::Telnet => "telnet",
        ConnectionBatchKind::Rdp => "rdp",
        ConnectionBatchKind::Vnc => "vnc",
        ConnectionBatchKind::Spice => "spice",
        ConnectionBatchKind::Adb => "adb",
        ConnectionBatchKind::LocalTerminal => "local",
        ConnectionBatchKind::Serial => "serial",
        ConnectionBatchKind::Ftp => "ftp",
        ConnectionBatchKind::Browser => "browser",
    }
}

pub fn parse_batch_kind(value: &str) -> Option<ConnectionBatchKind> {
    BATCH_KINDS
        .into_iter()
        .find(|kind| batch_kind_value(*kind) == value)
}
