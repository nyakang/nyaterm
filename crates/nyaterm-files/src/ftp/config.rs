use std::time::Duration;

use nyaterm_core::SecretString;
use nyaterm_core::character_encoding::CharacterEncoding;

use crate::ftp::error::FtpError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtpPassiveMode {
    Auto,
    Pasv,
    Epsv,
}

impl FtpPassiveMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "pasv" => Self::Pasv,
            "epsv" => Self::Epsv,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtpFilenameEncodingMode {
    Auto,
    Utf8,
    Custom,
}

impl FtpFilenameEncodingMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "utf8" | "utf-8" => Self::Utf8,
            "custom" => Self::Custom,
            _ => Self::Auto,
        }
    }
}

/// Whether the control and data channels use FTPS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FtpSecurityMode {
    /// Plain FTP.
    #[default]
    None,
    /// `AUTH TLS` followed by `PBSZ 0` and `PROT P`.
    Explicit,
    /// TLS is negotiated immediately after the TCP connection.
    Implicit,
}

impl FtpSecurityMode {
    pub fn parse(value: &str) -> Result<Self, FtpError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "none" => Ok(Self::None),
            "explicit" => Ok(Self::Explicit),
            "implicit" => Ok(Self::Implicit),
            _ => Err(FtpError::UnsupportedSettings),
        }
    }
}

/// Pinned TLS protocol version for explicit FTPS.
///
/// `Auto` leaves the native TLS backend defaults in place. The remaining
/// values set both the minimum and maximum protocol version, so an obsolete
/// protocol is either negotiated or rejected instead of silently falling back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FtpTlsVersion {
    #[default]
    Auto,
    Ssl3,
    Tls10,
    Tls11,
    Tls12,
    Tls13,
}

impl FtpTlsVersion {
    pub fn parse(value: &str) -> Result<Self, FtpError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(Self::Auto),
            "ssl3" => Ok(Self::Ssl3),
            "tls10" => Ok(Self::Tls10),
            "tls11" => Ok(Self::Tls11),
            "tls12" => Ok(Self::Tls12),
            "tls13" => Ok(Self::Tls13),
            _ => Err(FtpError::UnsupportedSettings),
        }
    }
}

/// Immutable connection settings for one FTP session.
#[derive(Clone, Debug)]
pub struct FtpConfig {
    pub host: String,
    pub port: u16,
    pub initial_directory: String,
    pub connect_timeout: Duration,
    pub passive_mode: FtpPassiveMode,
    pub filename_encoding_mode: FtpFilenameEncodingMode,
    pub filename_encoding: String,
    pub ascii_mode: bool,
    pub security_mode: FtpSecurityMode,
    pub tls_version: FtpTlsVersion,
}

impl FtpConfig {
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: 21,
            initial_directory: String::new(),
            connect_timeout: Duration::from_secs(15),
            passive_mode: FtpPassiveMode::Auto,
            filename_encoding_mode: FtpFilenameEncodingMode::Auto,
            filename_encoding: String::new(),
            ascii_mode: false,
            security_mode: FtpSecurityMode::None,
            tls_version: FtpTlsVersion::Auto,
        }
    }

    pub fn resolve_filename_encoding(
        &self,
        local_encoding: CharacterEncoding,
        server_supports_utf8: bool,
    ) -> Result<CharacterEncoding, FtpError> {
        match self.filename_encoding_mode {
            FtpFilenameEncodingMode::Auto => Ok(if server_supports_utf8 {
                CharacterEncoding::Utf8
            } else {
                local_encoding
            }),
            FtpFilenameEncodingMode::Utf8 => Ok(CharacterEncoding::Utf8),
            FtpFilenameEncodingMode::Custom => CharacterEncoding::parse(&self.filename_encoding)
                .map_err(|_| FtpError::UnsupportedEncoding),
        }
    }
}

/// Username every FTP server treats as the anonymous account when the caller
/// does not name one. `ftp` is the other conventional spelling, so it is kept
/// when a connection asks for it explicitly.
const ANONYMOUS_USERNAME: &str = "anonymous";

/// Credentials used for one FTP login.
#[derive(Clone, Debug)]
pub enum FtpLogin {
    Anonymous {
        username: String,
    },
    Password {
        username: String,
        password: SecretString,
    },
}

impl FtpLogin {
    /// An anonymous login.
    ///
    /// Only the conventional anonymous names survive: a connection that still
    /// carries an old named user while its authentication mode is "anonymous"
    /// must not send that name, because servers reject it instead of falling
    /// back to the anonymous account.
    pub fn anonymous(username: impl Into<String>) -> Self {
        let username = username.into();
        let username = if is_anonymous_username(&username) {
            username.trim().to_string()
        } else {
            ANONYMOUS_USERNAME.to_string()
        };
        Self::Anonymous { username }
    }

    pub fn password(username: impl Into<String>, password: impl Into<SecretString>) -> Self {
        Self::Password {
            username: username.into(),
            password: password.into(),
        }
    }

    /// The value sent as `USER`.
    ///
    /// A blank username means the anonymous account in every FTP client, and
    /// `USER` without an argument is a protocol error, so a named login that
    /// lost its username is sent as anonymous rather than as an empty one.
    pub fn username(&self) -> &str {
        let username = match self {
            Self::Anonymous { username } | Self::Password { username, .. } => username.trim(),
        };
        if username.is_empty() {
            ANONYMOUS_USERNAME
        } else {
            username
        }
    }

    /// Whether the server will treat this login as the anonymous account.
    ///
    /// Login failures of an anonymous attempt mean the server has anonymous
    /// access disabled; they are not a wrong-password report.
    pub fn is_anonymous(&self) -> bool {
        matches!(self, Self::Anonymous { .. }) || is_anonymous_username(self.username())
    }

    /// The password sent as `PASS`. Anonymous logins send the empty password
    /// and let the server decide whether it wants a mail address instead.
    pub fn password_secret(&self) -> &str {
        match self {
            Self::Anonymous { .. } => "",
            Self::Password { password, .. } => password.expose_secret(),
        }
    }
}

fn is_anonymous_username(username: &str) -> bool {
    let username = username.trim();
    username.is_empty()
        || username.eq_ignore_ascii_case(ANONYMOUS_USERNAME)
        || username.eq_ignore_ascii_case("ftp")
}
