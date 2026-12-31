use crate::models::ConnectionEditorSection;
/// What the selected connections currently hold for one field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldBasis {
    /// No selected connection supports this field (Local/Serial, non-SSH, ...).
    #[default]
    Inapplicable,
    /// Selected connections differ; Keep preserves each original value.
    Mixed,
    /// Selected connections agree; the draft holds that value.
    Uniform,
}

pub use nyaterm_core::models::connection_batch::fields::{
    BatchFieldAction, BatchFieldKey, DISPLAY_FIELDS, EDITABLE_FIELDS,
};
pub trait BatchFieldSection {
    fn section(self) -> ConnectionEditorSection;
}
impl BatchFieldSection for BatchFieldKey {
    /// The connection-editor section the row belongs to. Exhaustive on purpose:
    /// adding a batch field must place it in a section.
    fn section(self) -> ConnectionEditorSection {
        match self {
            Self::SpiceTcpPort => ConnectionEditorSection::Basic,
            Self::SpiceTlsPort => ConnectionEditorSection::Basic,
            Self::SpiceHttpProxy => ConnectionEditorSection::Network,
            Self::SpiceCaPem => ConnectionEditorSection::Security,
            Self::SpiceCertificateSubject => ConnectionEditorSection::Security,
            Self::SpiceRequireTls => ConnectionEditorSection::Security,
            Self::SpiceDynamicResolution => ConnectionEditorSection::Display,
            Self::SpiceFitWindow => ConnectionEditorSection::Display,
            Self::SpiceViewOnly => ConnectionEditorSection::Session,
            Self::SpiceClipboardToGuest => ConnectionEditorSection::Session,
            Self::SpiceClipboardFromGuest => ConnectionEditorSection::Session,
            Self::SpiceAudioPlayback => ConnectionEditorSection::Session,
            Self::SpiceFileTransfer => ConnectionEditorSection::Session,
            Self::SpiceReconnectAttempts => ConnectionEditorSection::Session,
            Self::Group
            | Self::Description
            | Self::Icon
            | Self::IconAutoDetect
            | Self::Name
            | Self::EtServerPath
            | Self::EtTcpHost
            | Self::EtTcpPort
            | Self::MoshServerPath
            | Self::MoshUdpHost
            | Self::MoshPortStart
            | Self::MoshPortEnd
            | Self::MoshPrediction
            | Self::Host
            | Self::Port
            | Self::Username
            | Self::AdbSerial
            | Self::Tags
            | Self::Account
            | Self::Password
            | Self::AuthMode
            | Self::Otp
            | Self::OtpAutoFill
            | Self::Key
            | Self::SshAuthAgentEndpoint
            | Self::SshAuthAgentEnvironment
            | Self::SshAuthAgentSocket
            | Self::ShellPath
            | Self::ShellArgs
            | Self::WorkingDir
            | Self::SerialPort
            | Self::BaudRate
            | Self::DataBits
            | Self::Parity
            | Self::StopBits
            | Self::FlowControl
            | Self::RdpDomain
            | Self::AdbDirectory => ConnectionEditorSection::Basic,
            Self::Proxy | Self::ProxyJump => ConnectionEditorSection::Network,
            Self::Encoding
            | Self::Backspace
            | Self::SshProfile
            | Self::TerminalType
            | Self::SshCompatibility
            | Self::DynamicTabTitle
            | Self::RecordingUseGlobal
            | Self::RecordingAutoStart
            | Self::RecordingMode => ConnectionEditorSection::Terminal,
            Self::SftpEnabled
            | Self::SftpCompatibility
            | Self::SftpCwdFollow
            | Self::SftpShellTimeout
            | Self::SftpFilenameEncoding
            | Self::SftpPipelineDepth => ConnectionEditorSection::Sftp,
            Self::X11
            | Self::AgentForwarding
            | Self::AgentExternal
            | Self::AgentStoredKeys
            | Self::AgentPolicy
            | Self::AgentEndpoints => ConnectionEditorSection::Forwarding,
            Self::PostLoginEnabled
            | Self::PostLoginInterpretEscapes
            | Self::PostLoginCommand
            | Self::PostLoginDelay => ConnectionEditorSection::PostLogin,
            Self::SshAlgorithmMode
            | Self::SshKex
            | Self::SshCiphers
            | Self::SshMacs
            | Self::SshHostKeys
            | Self::AllowShortRsaHostKeys => ConnectionEditorSection::Algorithms,
            Self::TelnetAutoLoginEnabled
            | Self::TelnetAutoLoginWake
            | Self::TelnetAutoLoginTimeout
            | Self::TelnetAutoLoginRetries
            | Self::TelnetAutoLoginUserPrompt
            | Self::TelnetAutoLoginPasswordPrompt
            | Self::TelnetAutoLoginSuccessPrompt
            | Self::TelnetAutoLoginFailurePrompt => ConnectionEditorSection::AutoLogin,
            Self::TelnetRawTcp
            | Self::TelnetKeepAlive
            | Self::TelnetLocalEcho
            | Self::TelnetLocalLineEdit
            | Self::TelnetForceChar
            | Self::TelnetSendNaws
            | Self::TelnetSendSga
            | Self::TelnetEnterMode => ConnectionEditorSection::Compatibility,
            Self::RdpUseNla
            | Self::RdpCertificatePolicy
            | Self::RdpAdminSession
            | Self::VncSecurityMode => ConnectionEditorSection::Security,
            Self::RdpDisplayMode
            | Self::RdpWidth
            | Self::RdpHeight
            | Self::RdpWallpaper
            | Self::RdpThemes
            | Self::RdpFontSmoothing
            | Self::RdpDesktopComposition
            | Self::RdpDisableFullWindowDrag
            | Self::RdpDisableMenuAnimations
            | Self::RdpDisableCursorShadow
            | Self::RdpDisableCursorBlinking
            | Self::VncScaleMode => ConnectionEditorSection::Display,
            Self::RdpBackend
            | Self::RdpAutoReconnect
            | Self::RdpReconnectAttempts
            | Self::RdpRedirectClipboard
            | Self::RdpRedirectDrives
            | Self::RdpDriveLetters
            | Self::RdpCustomDrivePath
            | Self::RdpRedirectPrinters
            | Self::RdpRedirectPorts
            | Self::RdpRedirectSmartcards
            | Self::RdpRedirectMicrophone
            | Self::RdpRedirectWebauthn
            | Self::RdpAudio
            | Self::VncClipboard
            | Self::VncShared
            | Self::VncViewOnly
            | Self::VncReconnect
            | Self::VncReconnectAttempts => ConnectionEditorSection::Session,
            Self::AdbScreenQuality
            | Self::AdbScreenMaxSize
            | Self::AdbScreenFps
            | Self::AdbScreenBitRate
            | Self::AdbScreenPowerOn
            | Self::AdbScreenOrientation => ConnectionEditorSection::AndroidScreen,
            Self::FtpFilenameEncodingMode | Self::FtpFilenameEncoding => {
                ConnectionEditorSection::Charset
            }
            Self::FtpPassiveMode
            | Self::FtpAsciiMode
            | Self::FtpSecurityMode
            | Self::FtpTlsVersion
            | Self::FtpInitialDirectory
            | Self::FtpLocalInitialDirectory
            | Self::FtpConnectTimeout => ConnectionEditorSection::Advanced,
        }
    }
}

pub fn batch_field_is_select(field: BatchFieldKey) -> bool {
    matches!(
        field,
        BatchFieldKey::MoshPrediction
            | BatchFieldKey::AuthMode
            | BatchFieldKey::Group
            | BatchFieldKey::Icon
            | BatchFieldKey::Encoding
            | BatchFieldKey::Backspace
            | BatchFieldKey::SshProfile
            | BatchFieldKey::TerminalType
            | BatchFieldKey::SftpCwdFollow
            | BatchFieldKey::SftpFilenameEncoding
            | BatchFieldKey::SftpPipelineDepth
            | BatchFieldKey::SshAlgorithmMode
            | BatchFieldKey::RdpCertificatePolicy
            | BatchFieldKey::VncSecurityMode
            | BatchFieldKey::SshAuthAgentEndpoint
            | BatchFieldKey::Account
            | BatchFieldKey::Key
            | BatchFieldKey::Otp
            | BatchFieldKey::Proxy
            | BatchFieldKey::ProxyJump
            | BatchFieldKey::SerialPort
            | BatchFieldKey::BaudRate
            | BatchFieldKey::DataBits
            | BatchFieldKey::Parity
            | BatchFieldKey::StopBits
            | BatchFieldKey::FlowControl
            | BatchFieldKey::TelnetEnterMode
            | BatchFieldKey::RdpBackend
            | BatchFieldKey::RdpDisplayMode
            | BatchFieldKey::RdpAudio
            | BatchFieldKey::VncScaleMode
            | BatchFieldKey::RecordingMode
            | BatchFieldKey::AgentPolicy
            | BatchFieldKey::AdbScreenQuality
            | BatchFieldKey::AdbScreenOrientation
            | BatchFieldKey::FtpPassiveMode
            | BatchFieldKey::FtpFilenameEncodingMode
            | BatchFieldKey::FtpFilenameEncoding
            | BatchFieldKey::FtpSecurityMode
            | BatchFieldKey::FtpTlsVersion
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_batch_field_label_exists_in_all_supported_locales() {
        use super::{DISPLAY_FIELDS, EDITABLE_FIELDS};
        use rust_i18n::Backend as _;
        nyaterm_i18n::preload().unwrap();
        for locale in nyaterm_i18n::available_locales() {
            for field in DISPLAY_FIELDS.into_iter().chain(EDITABLE_FIELDS) {
                let key = field.label_key();
                assert!(
                    nyaterm_i18n::SharedCatalogBackend
                        .translate(&locale, key)
                        .is_some(),
                    "{locale}: {key}"
                );
            }
            for (key, placeholders) in [
                ("saved", &["updated", "unchanged", "skippedFields"][..]),
                ("fieldApplicability", &["applicable", "total"][..]),
                ("skipProtocol", &["count"][..]),
                ("skipMstsc", &["count"][..]),
                ("skipNonFixed", &["count"][..]),
                ("skipGlobalRecording", &["count"][..]),
            ] {
                let value = nyaterm_i18n::SharedCatalogBackend
                    .translate(&locale, &format!("assets.batch.{key}"))
                    .unwrap();
                for placeholder in placeholders {
                    assert!(
                        value.contains(&format!("%{{{placeholder}}}")),
                        "{locale}: {key}: {placeholder}"
                    );
                }
            }
        }
    }
}
