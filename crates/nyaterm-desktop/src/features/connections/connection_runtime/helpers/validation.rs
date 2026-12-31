use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::SshAgentEndpointValidationError;
use nyaterm_core::models::connection::validation;
use nyaterm_core::models::connection::validation::AccountSelection;
use nyaterm_core::models::connection::validation::ConnectionValidationError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::features::connections::connection_runtime) enum ConnectionEditorValidationError {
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
    AndroidDirectoryNul,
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
    RouteRequired,
    RdpMstscRelayUnsupported,
    RdpMstscHostInvalid,
    VncReconnectAttemptsInvalid,
    VncPasswordTooLong,
    VncUsernameTooLong,
    PostLoginCommandRequired,
    PostLoginRulesInvalid,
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
            ConnectionValidationError::PostLoginInteractiveRulesInvalid => {
                Self::PostLoginRulesInvalid
            }
            ConnectionValidationError::SftpShellDetectionTimeoutInvalid => {
                Self::SftpShellDetectionTimeoutInvalid
            }
        }
    }
}

pub(in crate::features::connections::connection_runtime) fn validate_editor_account(
    editor: &ConnectionEditorState,
    accounts: &[nyaterm_core::SavedPassword],
) -> Result<(), ConnectionEditorValidationError> {
    if editor.uses_mstsc_rdp() {
        return Ok(());
    }
    let identity = editor.kind.uses_account_identity();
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

pub(in crate::features::connections::connection_runtime) fn parse_port(
    value: &str,
) -> Result<u16, ConnectionEditorValidationError> {
    validation::parse_port(value).map_err(Into::into)
}
