//! Desktop draft defaults and input registry identity. These do not execute patches.
use super::fields::BatchFieldKey;
use super::{ASSET_BATCH_SELECT_PREFIX, ASSET_BATCH_TEXT_PREFIX};
use crate::models::ConnectionKindTab;
use gpui::SharedString;
use nyaterm_core::models::connection_batch::RdpBatchFieldGroup;

pub(in crate::features) fn batch_field_rdp_group(
    field: BatchFieldKey,
) -> Option<RdpBatchFieldGroup> {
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

pub(in crate::features) fn batch_field_text_input_id(field: BatchFieldKey) -> SharedString {
    SharedString::from(format!("{ASSET_BATCH_TEXT_PREFIX}{}", field.key()))
}

pub(in crate::features) fn batch_field_select_id(field: BatchFieldKey) -> SharedString {
    SharedString::from(format!("{ASSET_BATCH_SELECT_PREFIX}{}", field.key()))
}

pub(in crate::features) fn batch_field_default_value(
    field: BatchFieldKey,
    kind: ConnectionKindTab,
) -> Option<String> {
    let value = match field {
        BatchFieldKey::EtServerPath => "etterminal".to_string(),
        BatchFieldKey::MoshServerPath => "mosh-server".to_string(),
        BatchFieldKey::EtTcpHost => "".to_string(),
        BatchFieldKey::MoshUdpHost => "".to_string(),
        BatchFieldKey::EtTcpPort => "2022".to_string(),
        BatchFieldKey::MoshPortStart => "60000".to_string(),
        BatchFieldKey::MoshPortEnd => "61000".to_string(),
        BatchFieldKey::MoshPrediction => "adaptive".to_string(),

        BatchFieldKey::SpiceTcpPort => return None,
        BatchFieldKey::SpiceTlsPort => return None,
        BatchFieldKey::SpiceHttpProxy => return None,
        BatchFieldKey::SpiceCaPem => return None,
        BatchFieldKey::SpiceCertificateSubject => return None,
        BatchFieldKey::SpiceRequireTls => "true".to_string(),
        BatchFieldKey::SpiceDynamicResolution => "true".to_string(),
        BatchFieldKey::SpiceFitWindow => "true".to_string(),
        BatchFieldKey::SpiceViewOnly => "false".to_string(),
        BatchFieldKey::SpiceClipboardToGuest => "true".to_string(),
        BatchFieldKey::SpiceClipboardFromGuest => "true".to_string(),
        BatchFieldKey::SpiceAudioPlayback => "true".to_string(),
        BatchFieldKey::SpiceFileTransfer => "true".to_string(),
        BatchFieldKey::SpiceReconnectAttempts => "5".to_string(),
        BatchFieldKey::Port => kind.batch_kind().default_port().to_string(),
        BatchFieldKey::Username => {
            if matches!(kind, ConnectionKindTab::Ssh) {
                "root".to_string()
            } else {
                String::new()
            }
        }
        BatchFieldKey::Backspace => match kind {
            ConnectionKindTab::Ssh | ConnectionKindTab::Telnet => "del".to_string(),
            ConnectionKindTab::Serial => "ctrl_h".to_string(),
            _ => return None,
        },
        BatchFieldKey::Encoding
        | BatchFieldKey::SftpFilenameEncoding
        | BatchFieldKey::FtpFilenameEncoding => String::new(),
        BatchFieldKey::SshProfile => "standard".to_string(),
        BatchFieldKey::AuthMode => "password".to_string(),
        BatchFieldKey::TerminalType => String::new(),
        BatchFieldKey::SftpCwdFollow => "rc_file".to_string(),
        BatchFieldKey::SftpPipelineDepth => return None,
        BatchFieldKey::SftpShellTimeout => {
            nyaterm_core::models::default_sftp_shell_detection_timeout_ms().to_string()
        }
        BatchFieldKey::PostLoginDelay => "1000".to_string(),
        BatchFieldKey::SshAlgorithmMode => "secure".to_string(),
        BatchFieldKey::RdpBackend => "builtin".to_string(),
        BatchFieldKey::RdpCertificatePolicy => {
            nyaterm_core::models::default_rdp_certificate_policy()
        }
        BatchFieldKey::RdpDriveLetters => nyaterm_core::models::default_rdp_drive_letters(),
        BatchFieldKey::RdpAudio => nyaterm_core::models::default_rdp_audio_mode(),
        BatchFieldKey::RdpCustomDrivePath => String::new(),
        BatchFieldKey::RdpRedirectClipboard => "true".to_string(),
        BatchFieldKey::RdpDisplayMode => "fit-window".to_string(),
        BatchFieldKey::RdpWidth => nyaterm_core::models::default_rdp_width().to_string(),
        BatchFieldKey::RdpHeight => nyaterm_core::models::default_rdp_height().to_string(),
        BatchFieldKey::RdpReconnectAttempts | BatchFieldKey::VncReconnectAttempts => {
            nyaterm_core::models::default_rdp_reconnect_attempts().to_string()
        }
        BatchFieldKey::VncSecurityMode => nyaterm_core::models::default_vnc_security_mode(),
        BatchFieldKey::VncScaleMode => nyaterm_core::models::default_vnc_scale_mode(),
        BatchFieldKey::TelnetKeepAlive => {
            nyaterm_core::models::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS.to_string()
        }
        BatchFieldKey::TelnetEnterMode => nyaterm_core::models::default_telnet_enter_mode(),
        BatchFieldKey::TelnetAutoLoginTimeout => {
            nyaterm_core::models::default_telnet_auto_login_timeout_ms().to_string()
        }
        BatchFieldKey::TelnetAutoLoginRetries => "0".to_string(),
        BatchFieldKey::BaudRate => "115200".to_string(),
        BatchFieldKey::DataBits => "8".to_string(),
        BatchFieldKey::Parity => "none".to_string(),
        BatchFieldKey::StopBits => "1".to_string(),
        BatchFieldKey::FlowControl => "none".to_string(),
        BatchFieldKey::AdbDirectory => nyaterm_core::models::android::default_android_directory(),
        BatchFieldKey::AdbScreenQuality => "balanced".to_string(),
        BatchFieldKey::AdbScreenMaxSize => "1280".to_string(),
        BatchFieldKey::AdbScreenFps => "30".to_string(),
        BatchFieldKey::AdbScreenBitRate => "8000000".to_string(),
        BatchFieldKey::AdbScreenOrientation => "0".to_string(),
        BatchFieldKey::FtpPassiveMode => "auto".to_string(),
        BatchFieldKey::FtpFilenameEncodingMode => "auto".to_string(),
        BatchFieldKey::FtpSecurityMode => "none".to_string(),
        BatchFieldKey::FtpTlsVersion => "auto".to_string(),
        BatchFieldKey::FtpConnectTimeout => "15000".to_string(),
        _ if field.is_bool() => "false".to_string(),
        _ => return None,
    };
    Some(value)
}
