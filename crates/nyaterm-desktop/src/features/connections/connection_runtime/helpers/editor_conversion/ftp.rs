use super::super::validation::ConnectionEditorValidationError;
use super::super::validation::parse_port;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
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
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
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
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}
