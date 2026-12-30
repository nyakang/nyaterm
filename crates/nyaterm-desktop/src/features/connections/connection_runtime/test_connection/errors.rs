use nyaterm_i18n::t;
use nyaterm_remote_desktop::probe::ProbeError;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ConnectionTestError {
    Cancelled,
    TimedOut,
    TrustRequired,
    TrustRejected,
    TrustUnavailable,
    Failure(String),
}

impl ConnectionTestError {
    pub(super) fn message(&self) -> String {
        match self {
            Self::Cancelled => t!("dialog.testConnectionCancelled").to_string(),
            Self::TimedOut => t!("dialog.testConnectionTimedOut").to_string(),
            Self::TrustRequired => t!("dialog.testConnectionTrustRequired").to_string(),
            Self::TrustRejected => t!("dialog.testConnectionTrustRejected").to_string(),
            Self::TrustUnavailable => t!("dialog.testConnectionTrustUnavailable").to_string(),
            Self::Failure(message) => message.clone(),
        }
    }
}

impl From<String> for ConnectionTestError {
    fn from(message: String) -> Self {
        // Transport still exposes string errors. Keep the compatibility adapter here.
        if message == "connection attempt cancelled" || message == "connection test cancelled" {
            Self::Cancelled
        } else {
            Self::Failure(message)
        }
    }
}

pub(super) fn test_timeout_error() -> ConnectionTestError {
    ConnectionTestError::TimedOut
}

pub(super) fn adb_test_error(error: &nyaterm_android::error::AdbError) -> ConnectionTestError {
    use nyaterm_android::error::AdbError;
    match error {
        AdbError::Cancelled => ConnectionTestError::Cancelled,
        AdbError::Timeout => ConnectionTestError::TimedOut,
        _ => crate::features::android::labels::adb_error_message(error).into(),
    }
}

pub(super) fn ftp_test_error(error: &nyaterm_files::ftp::FtpError) -> ConnectionTestError {
    use nyaterm_files::ftp::FtpError;
    match error {
        FtpError::Cancelled => ConnectionTestError::Cancelled,
        FtpError::Timeout => ConnectionTestError::TimedOut,
        _ => crate::features::ftp::labels::error_message(error).into(),
    }
}

pub(super) fn probe_error(error: ProbeError) -> ConnectionTestError {
    match error {
        ProbeError::Cancelled => ConnectionTestError::Cancelled,
        ProbeError::TimedOut => ConnectionTestError::TimedOut,
        ProbeError::TrustRequired => ConnectionTestError::TrustRequired,
        ProbeError::TrustRejected => ConnectionTestError::TrustRejected,
        ProbeError::TrustUnavailable => ConnectionTestError::TrustUnavailable,
        ProbeError::Rdp(error) => rdp_probe_error_text(Some(error.kind), &error.message),
        ProbeError::Vnc(error) => classify_vnc_error(&error),
    }
}

#[cfg(windows)]
pub(super) fn native_probe_error(
    error: nyaterm_windows_rdp::NativeRdpProbeError,
) -> ConnectionTestError {
    use nyaterm_windows_rdp::NativeRdpProbeErrorKind;
    match error.kind {
        NativeRdpProbeErrorKind::Cancelled => ConnectionTestError::Cancelled,
        NativeRdpProbeErrorKind::TimedOut => ConnectionTestError::TimedOut,
        NativeRdpProbeErrorKind::InteractionRequired => ConnectionTestError::TrustRequired,
        NativeRdpProbeErrorKind::Connection => rdp_probe_error_text(None, error.message()),
    }
}

pub(super) fn rdp_probe_error_text(
    kind: Option<nyaterm_remote_desktop::RdpErrorKind>,
    message: &str,
) -> ConnectionTestError {
    use nyaterm_remote_desktop::RdpErrorKind;

    if matches!(kind, Some(RdpErrorKind::CertificateRejected)) || mentions_certificate(message) {
        return t!("dialog.testConnectionRdpCertificate").to_string().into();
    }
    match kind {
        Some(RdpErrorKind::Tls) => t!("dialog.testConnectionRdpTls").to_string().into(),
        Some(RdpErrorKind::Authentication) => t!("dialog.testConnectionRdpAuthenticationFailed")
            .to_string()
            .into(),
        Some(RdpErrorKind::Timeout) => test_timeout_error(),
        Some(RdpErrorKind::ConnectionRefused) => t!("dialog.testConnectionConnectionRefused")
            .to_string()
            .into(),
        None => {
            let lower = lowercase(message);
            if lower.contains("timed out") || lower.contains("timeout") {
                test_timeout_error()
            } else if authentication_failure(&lower) {
                t!("dialog.testConnectionRdpAuthenticationFailed")
                    .to_string()
                    .into()
            } else {
                message.to_string().into()
            }
        }
        _ => message.to_string().into(),
    }
}

fn lowercase(message: &str) -> String {
    message.to_ascii_lowercase()
}

fn authentication_failure(lower: &str) -> bool {
    [
        "authentication",
        "authenticate",
        "permission denied",
        "publickey",
        "password rejected",
        "auth failed",
        "access denied",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(super) fn transport_failure_text(message: &str) -> Option<ConnectionTestError> {
    let lower = lowercase(message);
    if lower.contains("cancelled") {
        Some(ConnectionTestError::Cancelled)
    } else if lower.contains("refused") {
        Some(
            t!("dialog.testConnectionConnectionRefused")
                .to_string()
                .into(),
        )
    } else if lower.contains("timed out") || lower.contains("timeout") {
        Some(test_timeout_error())
    } else {
        None
    }
}

pub(super) fn classify_ssh_failure(message: &str) -> ConnectionTestError {
    let lower = lowercase(message);
    if lower.contains("host key") || lower.contains("hostkey") {
        return t!("dialog.testConnectionHostKeyRejected")
            .to_string()
            .into();
    }
    if authentication_failure(&lower) {
        return t!("dialog.testConnectionSshAuthenticationFailed")
            .to_string()
            .into();
    }
    transport_failure_text(message).unwrap_or_else(|| message.to_string().into())
}

pub(super) fn classify_telnet_failure(message: &str) -> ConnectionTestError {
    if let Some(error) = transport_failure_text(message) {
        return error;
    }
    let lower = lowercase(message);
    if lower.contains("auto-login") || authentication_failure(&lower) {
        return t!("dialog.testConnectionTelnetAuthenticationFailed")
            .to_string()
            .into();
    }
    transport_failure_text(message).unwrap_or_else(|| message.to_string().into())
}

pub(super) fn classify_vnc_failure(message: &str) -> ConnectionTestError {
    let lower = lowercase(message);
    if lower.contains("unsupported security type") || lower.contains("security types") {
        return t!("dialog.testConnectionVncUnsupported").to_string().into();
    }
    if authentication_failure(&lower) || lower.contains("password") {
        return t!("dialog.testConnectionVncAuthenticationFailed")
            .to_string()
            .into();
    }
    transport_failure_text(message).unwrap_or_else(|| message.to_string().into())
}

fn classify_vnc_error(error: &nyaterm_remote_desktop::VncError) -> ConnectionTestError {
    use nyaterm_remote_desktop::VncErrorKind;

    match error.kind {
        VncErrorKind::Authentication => t!("dialog.testConnectionVncAuthenticationFailed")
            .to_string()
            .into(),
        VncErrorKind::Timeout => test_timeout_error(),
        _ => classify_vnc_failure(&error.message),
    }
}

fn mentions_certificate(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "certificate",
        "unknownissuer",
        "notvalidforname",
        "invalid peer cert",
        "interactive approval",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}
