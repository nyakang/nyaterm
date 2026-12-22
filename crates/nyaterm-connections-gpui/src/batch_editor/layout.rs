use super::fields::{BatchFieldAction, BatchFieldKey};
use crate::models::{ConnectionEditorSection, ConnectionKindTab};

/// One row of the batch editor.
///
/// Rows mirror the connection editor's own layout for the same protocol and
/// section: the same fields share a row, and the row keeps the editor's column
/// ratios. A parity test keeps this table in step with `EDITABLE_FIELDS`.
#[derive(Clone, Copy, Debug)]
pub struct BatchRowSpec {
    pub layout: BatchRowLayout,
    pub fields: &'static [BatchFieldSpec],
}

/// How the fields of one row share the horizontal space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchRowLayout {
    /// One field per row.
    Stack,
    /// Equal-width columns, like the editor's `grid_cols(2)`.
    Columns,
    /// The editor's three-column grid (serial data bits/parity/stop bits).
    ThreeColumns,
    /// `flex_1` field plus the 132 px port column used by the SSH editor.
    HostPort,
    /// `flex_1` field plus the 150 px port column used by every other editor.
    HostPortWide,
}

#[derive(Clone, Copy, Debug)]
pub struct BatchFieldSpec {
    pub key: BatchFieldKey,
    pub action: BatchFieldAction,
}

const fn spec(key: BatchFieldKey) -> BatchFieldSpec {
    BatchFieldSpec {
        key,
        action: key.action(),
    }
}

const fn row(layout: BatchRowLayout, fields: &'static [BatchFieldSpec]) -> BatchRowSpec {
    BatchRowSpec { layout, fields }
}

// Basic-section header: icon, name and group share a row, exactly like
// `connection_editor_surface`. Tags and description follow the protocol body.
const BASIC_HEADER: BatchRowSpec = row(
    BatchRowLayout::Columns,
    &[
        spec(BatchFieldKey::Icon),
        spec(BatchFieldKey::Name),
        spec(BatchFieldKey::Group),
    ],
);

const BASIC_TAGS: BatchRowSpec = row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Tags)]);

const BASIC_DESCRIPTION: BatchRowSpec =
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Description)]);

const ET_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::IconAutoDetect)],
    ),
    row(
        BatchRowLayout::HostPort,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEndpoint)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEnvironment)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentSocket)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Key)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Otp)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::OtpAutoFill)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::EtServerPath)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::EtTcpHost)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::EtTcpPort)]),
];

const MOSH_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::IconAutoDetect)],
    ),
    row(
        BatchRowLayout::HostPort,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEndpoint)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEnvironment)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentSocket)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Key)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Otp)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::OtpAutoFill)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::MoshServerPath)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::MoshUdpHost)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::MoshPortStart)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::MoshPortEnd)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::MoshPrediction)],
    ),
];

const SSH_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::IconAutoDetect)],
    ),
    row(
        BatchRowLayout::HostPort,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEndpoint)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentEnvironment)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAuthAgentSocket)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Key)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Otp)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::OtpAutoFill)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const SSH_NETWORK: &[BatchRowSpec] = &[row(
    BatchRowLayout::Columns,
    &[spec(BatchFieldKey::Proxy), spec(BatchFieldKey::ProxyJump)],
)];

const ET_TERMINAL: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Encoding)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Backspace)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::DynamicTabTitle)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
];
const MOSH_TERMINAL: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Backspace)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::DynamicTabTitle)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
];

const SSH_TERMINAL: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::SshProfile),
            spec(BatchFieldKey::TerminalType),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Encoding)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshCompatibility)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::DynamicTabTitle)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Backspace)]),
];

const FILE_ONLY_SFTP: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpCompatibility)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpFilenameEncoding)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpPipelineDepth)],
    ),
];

const MOSH_SFTP: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SftpEnabled)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpCompatibility)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpShellTimeout)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpFilenameEncoding)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpPipelineDepth)],
    ),
];

const SSH_SFTP: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SftpEnabled)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpCompatibility)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SftpCwdFollow)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpShellTimeout)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpFilenameEncoding)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SftpPipelineDepth)],
    ),
];

const SSH_FORWARDING: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AgentForwarding)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AgentExternal)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AgentEndpoints)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AgentStoredKeys)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AgentPolicy)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::X11)]),
];

const POST_LOGIN: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::PostLoginEnabled)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::PostLoginInterpretEscapes)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::PostLoginCommand)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::PostLoginDelay)],
    ),
];

const SSH_ALGORITHMS: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SshAlgorithmMode)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AllowShortRsaHostKeys)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SshKex)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SshCiphers)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SshMacs)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SshHostKeys)]),
];

const LOCAL_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ShellPath)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ShellArgs)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::WorkingDir)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const LOCAL_TERMINAL: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Encoding)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::DynamicTabTitle)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
];

const TELNET_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::HostPortWide,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const TELNET_NETWORK: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Proxy)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ProxyJump)]),
];

const TELNET_AUTO_LOGIN: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::TelnetAutoLoginEnabled),
            spec(BatchFieldKey::TelnetAutoLoginWake),
        ],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::TelnetAutoLoginTimeout),
            spec(BatchFieldKey::TelnetAutoLoginRetries),
        ],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::TelnetAutoLoginUserPrompt)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::TelnetAutoLoginPasswordPrompt)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::TelnetAutoLoginSuccessPrompt)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::TelnetAutoLoginFailurePrompt)],
    ),
];

const TELNET_TERMINAL: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::Backspace),
            spec(BatchFieldKey::TelnetEnterMode),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Encoding)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
];

const TELNET_COMPATIBILITY: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::TelnetRawTcp)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::TelnetKeepAlive)],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::TelnetLocalEcho),
            spec(BatchFieldKey::TelnetLocalLineEdit),
        ],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::TelnetForceChar),
            spec(BatchFieldKey::TelnetSendNaws),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::TelnetSendSga)]),
];

const SERIAL_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::SerialPort),
            spec(BatchFieldKey::BaudRate),
        ],
    ),
    row(
        BatchRowLayout::ThreeColumns,
        &[
            spec(BatchFieldKey::DataBits),
            spec(BatchFieldKey::Parity),
            spec(BatchFieldKey::StopBits),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::FlowControl)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const SERIAL_TERMINAL: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::Backspace),
            spec(BatchFieldKey::Encoding),
        ],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingUseGlobal)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RecordingAutoStart)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RecordingMode)]),
];

const RDP_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::HostPortWide,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::Username),
            spec(BatchFieldKey::RdpDomain),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const RDP_NETWORK: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Proxy)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ProxyJump)]),
];

const RDP_SECURITY: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RdpUseNla)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpAdminSession)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpCertificatePolicy)],
    ),
];

const RDP_DISPLAY: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDisplayMode)],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::RdpWidth),
            spec(BatchFieldKey::RdpHeight),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RdpWallpaper)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RdpThemes)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpFontSmoothing)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDesktopComposition)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDisableFullWindowDrag)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDisableMenuAnimations)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDisableCursorShadow)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDisableCursorBlinking)],
    ),
];

const RDP_SESSION: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RdpBackend)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpAutoReconnect)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpReconnectAttempts)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectClipboard)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectDrives)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpDriveLetters)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpCustomDrivePath)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectPrinters)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectPorts)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectSmartcards)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectMicrophone)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::RdpRedirectWebauthn)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::RdpAudio)]),
];

const SPICE_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Host)]),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::SpiceTcpPort),
            spec(BatchFieldKey::SpiceTlsPort),
        ],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];
const SPICE_NETWORK: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceHttpProxy)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Proxy)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ProxyJump)]),
];
const SPICE_SECURITY: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SpiceCaPem)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceCertificateSubject)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceRequireTls)],
    ),
];
const SPICE_DISPLAY: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceDynamicResolution)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceFitWindow)],
    ),
];
const SPICE_SESSION: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::SpiceViewOnly)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceClipboardToGuest)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceClipboardFromGuest)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceAudioPlayback)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceFileTransfer)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::SpiceReconnectAttempts)],
    ),
];

const VNC_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::HostPortWide,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const VNC_NETWORK: &[BatchRowSpec] = &[
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Proxy)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::ProxyJump)]),
];

const VNC_SECURITY: &[BatchRowSpec] = &[row(
    BatchRowLayout::Stack,
    &[spec(BatchFieldKey::VncSecurityMode)],
)];

const VNC_DISPLAY: &[BatchRowSpec] = &[row(
    BatchRowLayout::Stack,
    &[spec(BatchFieldKey::VncScaleMode)],
)];

const VNC_SESSION: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::VncClipboard),
            spec(BatchFieldKey::VncShared),
        ],
    ),
    row(
        BatchRowLayout::Columns,
        &[
            spec(BatchFieldKey::VncViewOnly),
            spec(BatchFieldKey::VncReconnect),
        ],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::VncReconnectAttempts)],
    ),
];

const ADB_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::HostPortWide,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AdbSerial)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AdbDirectory)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const ADB_ANDROID_SCREEN: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AdbScreenQuality)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AdbScreenPowerOn)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AdbScreenOrientation)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AdbScreenMaxSize)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AdbScreenFps)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::AdbScreenBitRate)],
    ),
];

const FTP_BASIC: &[BatchRowSpec] = &[
    BASIC_HEADER,
    row(
        BatchRowLayout::HostPortWide,
        &[spec(BatchFieldKey::Host), spec(BatchFieldKey::Port)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Account)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Username)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::AuthMode)]),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::Password)]),
    BASIC_TAGS,
    BASIC_DESCRIPTION,
];

const FTP_CHARSET: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpFilenameEncodingMode)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpFilenameEncoding)],
    ),
];

const FTP_ADVANCED: &[BatchRowSpec] = &[
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpPassiveMode)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::FtpAsciiMode)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpSecurityMode)],
    ),
    row(BatchRowLayout::Stack, &[spec(BatchFieldKey::FtpTlsVersion)]),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpInitialDirectory)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpLocalInitialDirectory)],
    ),
    row(
        BatchRowLayout::Stack,
        &[spec(BatchFieldKey::FtpConnectTimeout)],
    ),
];

/// The rows the batch editor renders for one protocol tab and section.
///
/// Ordering, row grouping and column ratios follow the connection editor's
/// section body (`ssh.rs`, `local.rs`, `telnet.rs`, `serial.rs`, `rdp.rs`,
/// `vnc.rs`, `android.rs`, `ftp.rs`). Empty means the editor renders nothing
/// for that pair.
pub fn batch_rows(
    kind: ConnectionKindTab,
    section: ConnectionEditorSection,
) -> &'static [BatchRowSpec] {
    match (kind, section) {
        (ConnectionKindTab::Et, ConnectionEditorSection::Basic) => ET_BASIC,
        (ConnectionKindTab::Mosh, ConnectionEditorSection::Basic) => MOSH_BASIC,
        (ConnectionKindTab::Ssh | ConnectionKindTab::Sftp, ConnectionEditorSection::Basic) => {
            SSH_BASIC
        }
        (
            ConnectionKindTab::Et
            | ConnectionKindTab::Mosh
            | ConnectionKindTab::Ssh
            | ConnectionKindTab::Sftp,
            ConnectionEditorSection::Network,
        ) => SSH_NETWORK,
        (ConnectionKindTab::Et, ConnectionEditorSection::Terminal) => ET_TERMINAL,
        (ConnectionKindTab::Mosh, ConnectionEditorSection::Terminal) => MOSH_TERMINAL,
        (ConnectionKindTab::Ssh, ConnectionEditorSection::Terminal) => SSH_TERMINAL,
        (ConnectionKindTab::Et | ConnectionKindTab::Mosh, ConnectionEditorSection::Sftp) => {
            MOSH_SFTP
        }
        // File-only sessions always enable SFTP and never follow a shell.
        (ConnectionKindTab::Sftp, ConnectionEditorSection::Sftp) => FILE_ONLY_SFTP,
        (ConnectionKindTab::Ssh, ConnectionEditorSection::Sftp) => SSH_SFTP,
        (ConnectionKindTab::Ssh, ConnectionEditorSection::Forwarding) => SSH_FORWARDING,
        (
            ConnectionKindTab::Et
            | ConnectionKindTab::Mosh
            | ConnectionKindTab::Ssh
            | ConnectionKindTab::Local,
            ConnectionEditorSection::PostLogin,
        ) => POST_LOGIN,
        (
            ConnectionKindTab::Et
            | ConnectionKindTab::Mosh
            | ConnectionKindTab::Ssh
            | ConnectionKindTab::Sftp,
            ConnectionEditorSection::Algorithms,
        ) => SSH_ALGORITHMS,
        (ConnectionKindTab::Local, ConnectionEditorSection::Basic) => LOCAL_BASIC,
        (ConnectionKindTab::Local, ConnectionEditorSection::Terminal) => LOCAL_TERMINAL,
        (ConnectionKindTab::Telnet, ConnectionEditorSection::Basic) => TELNET_BASIC,
        (ConnectionKindTab::Telnet, ConnectionEditorSection::Network) => TELNET_NETWORK,
        (ConnectionKindTab::Telnet, ConnectionEditorSection::AutoLogin) => TELNET_AUTO_LOGIN,
        (ConnectionKindTab::Telnet, ConnectionEditorSection::Terminal) => TELNET_TERMINAL,
        (ConnectionKindTab::Telnet, ConnectionEditorSection::Compatibility) => TELNET_COMPATIBILITY,
        (ConnectionKindTab::Serial, ConnectionEditorSection::Basic)
        | (ConnectionKindTab::Serial, ConnectionEditorSection::Serial) => SERIAL_BASIC,
        (ConnectionKindTab::Serial, ConnectionEditorSection::Terminal) => SERIAL_TERMINAL,
        (ConnectionKindTab::Rdp, ConnectionEditorSection::Basic) => RDP_BASIC,
        (ConnectionKindTab::Rdp, ConnectionEditorSection::Network) => RDP_NETWORK,
        (ConnectionKindTab::Rdp, ConnectionEditorSection::Security) => RDP_SECURITY,
        (ConnectionKindTab::Rdp, ConnectionEditorSection::Display) => RDP_DISPLAY,
        (ConnectionKindTab::Rdp, ConnectionEditorSection::Session) => RDP_SESSION,
        (ConnectionKindTab::Vnc, ConnectionEditorSection::Basic) => VNC_BASIC,
        (ConnectionKindTab::Spice, ConnectionEditorSection::Basic) => SPICE_BASIC,
        (ConnectionKindTab::Spice, ConnectionEditorSection::Network) => SPICE_NETWORK,
        (ConnectionKindTab::Spice, ConnectionEditorSection::Security) => SPICE_SECURITY,
        (ConnectionKindTab::Spice, ConnectionEditorSection::Display) => SPICE_DISPLAY,
        (ConnectionKindTab::Spice, ConnectionEditorSection::Session) => SPICE_SESSION,
        (ConnectionKindTab::Vnc, ConnectionEditorSection::Network) => VNC_NETWORK,
        (ConnectionKindTab::Vnc, ConnectionEditorSection::Security) => VNC_SECURITY,
        (ConnectionKindTab::Vnc, ConnectionEditorSection::Display) => VNC_DISPLAY,
        (ConnectionKindTab::Vnc, ConnectionEditorSection::Session) => VNC_SESSION,
        (ConnectionKindTab::Adb, ConnectionEditorSection::Basic) => ADB_BASIC,
        (ConnectionKindTab::Adb, ConnectionEditorSection::AndroidScreen) => ADB_ANDROID_SCREEN,
        (ConnectionKindTab::Ftp, ConnectionEditorSection::Basic) => FTP_BASIC,
        (ConnectionKindTab::Ftp, ConnectionEditorSection::Charset) => FTP_CHARSET,
        (ConnectionKindTab::Ftp, ConnectionEditorSection::Advanced) => FTP_ADVANCED,
        _ => &[],
    }
}
