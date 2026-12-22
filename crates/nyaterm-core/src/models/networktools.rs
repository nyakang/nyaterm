//! Configuration model for the built-in network tools panel.
//!
//! These types carry no IO: the desktop reads and writes them as a settings
//! subtree and hands them to `nyaterm-transport::networktools` when a service
//! starts. Keeping the model here means the transport crate never parses user
//! settings and the store never links a network stack.

use std::fmt;
use std::net::IpAddr;

use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::port_scan::{
    MAX_CONCURRENCY, MAX_CONNECT_TIMEOUT_MS, MIN_CONCURRENCY, MIN_CONNECT_TIMEOUT_MS,
    PortScanSettings,
};

pub const DEFAULT_TFTP_BIND_ADDRESS: &str = "0.0.0.0";
pub const DEFAULT_TFTP_PORT: u16 = 69;
pub const DEFAULT_TFTP_BLOCK_SIZE: u16 = 512;
pub const DEFAULT_TFTP_TIMEOUT_SECS: u8 = 3;
pub const DEFAULT_TFTP_MAX_CONCURRENCY: u16 = 8;
pub const TFTP_BLOCK_SIZE_MIN: u16 = 8;
pub const TFTP_BLOCK_SIZE_MAX: u16 = 65464;
pub const TFTP_MAX_CONCURRENCY_LIMIT: u16 = 64;

pub const DEFAULT_FTP_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_FTP_PORT: u16 = 21;
pub const DEFAULT_FTP_IO_TIMEOUT_SECS: u8 = 30;
pub const DEFAULT_FTP_IDLE_TIMEOUT_SECS: u16 = 300;
pub const DEFAULT_FTP_MAX_CONNECTIONS: u16 = 8;
pub const FTP_MAX_CONNECTIONS_LIMIT: u16 = 64;
pub const FTP_PASSWORD_SALT_BYTES: usize = 16;

pub const DEFAULT_SSH_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_SSH_PORT: u16 = 22;
pub const DEFAULT_SSH_IO_TIMEOUT_SECS: u8 = 30;
pub const DEFAULT_SSH_IDLE_TIMEOUT_SECS: u16 = 600;
pub const DEFAULT_SSH_MAX_CONNECTIONS: u16 = 4;
pub const SSH_MAX_CONNECTIONS_LIMIT: u16 = 16;
pub const DEFAULT_SSH_KEEPALIVE_INTERVAL_SECS: u16 = 30;
pub const DEFAULT_SSH_MAX_AUTH_ATTEMPTS: u8 = 3;
/// Keepalive is sent at most once a minute; 0 disables it.
pub const SSH_KEEPALIVE_INTERVAL_LIMIT_SECS: u16 = 3600;
pub const SSH_MAX_AUTH_ATTEMPTS_LIMIT: u8 = 10;
/// Terminal type advertised to the local shell when the client sends none.
pub const DEFAULT_SSH_TERM: &str = "xterm-256color";

pub const DEFAULT_TELNET_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_TELNET_PORT: u16 = 23;
pub const DEFAULT_TELNET_IDLE_TIMEOUT_SECS: u16 = 600;
pub const DEFAULT_TELNET_MAX_CONNECTIONS: u16 = 4;
pub const TELNET_MAX_CONNECTIONS_LIMIT: u16 = 16;
pub const DEFAULT_TELNET_KEEPALIVE_INTERVAL_SECS: u16 = 30;
pub const TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS: u16 = 3600;
pub const DEFAULT_TELNET_MAX_AUTH_ATTEMPTS: u8 = 3;
pub const TELNET_MAX_AUTH_ATTEMPTS_LIMIT: u8 = 10;
pub const DEFAULT_TELNET_TERM: &str = "xterm-256color";
/// Window used until the client reports its own size through NAWS.
pub const DEFAULT_TELNET_COLS: u16 = 80;
pub const DEFAULT_TELNET_ROWS: u16 = 24;

pub const DEFAULT_HTTP_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_HTTP_PORT: u16 = 8080;
pub const DEFAULT_HTTP_IO_TIMEOUT_SECS: u8 = 30;
pub const DEFAULT_HTTP_IDLE_TIMEOUT_SECS: u16 = 60;
pub const DEFAULT_HTTP_MAX_CONNECTIONS: u16 = 16;
pub const HTTP_MAX_CONNECTIONS_LIMIT: u16 = 64;
/// Files tried in order when a request names a directory.
pub const HTTP_INDEX_FILES: [&str; 2] = ["index.html", "index.htm"];

pub const DEFAULT_NTP_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_NTP_PORT: u16 = 123;
/// Advertised stratum when the service answers from the local system clock.
pub const DEFAULT_NTP_STRATUM: u8 = 2;
/// Advertised reference identifier. Only the first four bytes are used.
pub const DEFAULT_NTP_REFERENCE_ID: &str = "LOCL";
pub const DEFAULT_NTP_PRECISION_EXPONENT: i8 = -20;
pub const DEFAULT_NTP_ROOT_DELAY_MS: u32 = 0;
pub const DEFAULT_NTP_ROOT_DISPERSION_MS: u32 = 1;
/// Per-client token bucket, in requests per second. The listener is stateless
/// otherwise, so this is the only protection against being used as a reflector.
pub const DEFAULT_NTP_MAX_REQUESTS_PER_SEC: u16 = 4;
pub const DEFAULT_NTP_BURST: u16 = 8;
pub const NTP_MAX_REQUESTS_LIMIT: u16 = 1000;
pub const NTP_BURST_LIMIT: u16 = 100;
pub const NTP_STRATUM_MAX: u8 = 15;
pub const NTP_PRECISION_MIN: i8 = -30;
pub const NTP_PRECISION_MAX: i8 = 0;
pub const NTP_ROOT_DELAY_LIMIT_MS: u32 = 60_000;
pub const NTP_ROOT_DISTANCE_LIMIT_MS: u32 = 10_000;
pub const NTP_MAX_OFFSET_LIMIT_MS: u32 = 86_400_000;
pub const NTP_DISPERSION_LIMIT_MS: u32 = 5_000;
pub const NTP_UPSTREAM_LIMIT: usize = 8;
pub const DEFAULT_NTP_UPSTREAM_PORT: u16 = 123;
pub const DEFAULT_NTP_UPSTREAM_MIN_POLL_SECS: u16 = 64;
pub const DEFAULT_NTP_UPSTREAM_MAX_POLL_SECS: u16 = 1024;
/// Polling an upstream more often than this only adds load to public servers.
pub const NTP_UPSTREAM_MIN_POLL_FLOOR_SECS: u16 = 16;
pub const NTP_UPSTREAM_POLL_CEILING_SECS: u16 = 3600;
pub const DEFAULT_NTP_UPSTREAM_TIMEOUT_MS: u16 = 1000;
pub const NTP_UPSTREAM_TIMEOUT_MIN_MS: u16 = 100;
pub const NTP_UPSTREAM_TIMEOUT_MAX_MS: u16 = 5000;
/// Largest root distance accepted from an upstream, in milliseconds.
pub const DEFAULT_NTP_MAX_ROOT_DISTANCE_MS: u32 = 1500;
pub const DEFAULT_NTP_MAX_OFFSET_MS: u32 = 5000;
/// How far apart two upstreams may disagree before one is treated as a falseticker.
pub const DEFAULT_NTP_MAX_DISPERSION_MS: u32 = 200;

/// Root of the `networktools` settings subtree.
///
/// Every field is `serde(default)`, so a document written before a service was
/// added loads as that service's inert defaults: nothing starts listening until
/// the user starts it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkToolsSettings {
    #[serde(default)]
    pub tftp: TftpSettings,
    #[serde(default)]
    pub ftp: FtpSettings,
    #[serde(default)]
    pub http: HttpSettings,
    /// One SSH listener serving both the shell channel and the SFTP subsystem.
    #[serde(default)]
    pub ssh: SshSettings,
    /// A clear-text Telnet listener that only ever runs a local shell.
    #[serde(default)]
    pub telnet: TelnetSettings,
    /// A SNTP listener that answers from the local clock or from upstreams.
    #[serde(default)]
    pub ntp: NtpSettings,
    /// The port scan is a diagnostic tool, not a listening service, but its
    /// edits belong to the same settings subtree.
    #[serde(default)]
    pub port_scan: PortScanSettings,
}

impl NetworkToolsSettings {
    /// Validate every registered tool. Unknown or not-yet-supported subtrees are
    /// ignored so a newer build can add tools without breaking an older one.
    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.tftp.validate()?;
        self.ftp.validate()?;
        self.http.validate()?;
        self.ssh.validate()?;
        self.telnet.validate()?;
        self.ntp.validate()?;
        self.port_scan.validate()
    }
}

/// Read-only HTTP file server configuration.
///
/// The listener serves GET/HEAD only. Directory listing is opt-in, and an index
/// file always takes precedence over a generated listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpSettings {
    #[serde(default = "default_http_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_http_port")]
    pub port: u16,
    /// The user must choose a directory before starting the listener.
    #[serde(default)]
    pub root_dir: String,
    /// A directory without an index file is only listed when this is enabled;
    /// otherwise the request is refused.
    #[serde(default)]
    pub directory_listing: bool,
    #[serde(default = "default_http_io_timeout_secs")]
    pub io_timeout_secs: u8,
    #[serde(default = "default_http_idle_timeout_secs")]
    pub idle_timeout_secs: u16,
    #[serde(default = "default_http_max_connections")]
    pub max_connections: u16,
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            bind_address: default_http_bind_address(),
            port: default_http_port(),
            root_dir: String::new(),
            directory_listing: false,
            io_timeout_secs: default_http_io_timeout_secs(),
            idle_timeout_secs: default_http_idle_timeout_secs(),
            max_connections: default_http_max_connections(),
        }
    }
}

impl HttpSettings {
    /// A blank bind address falls back to the loopback default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_HTTP_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if self.io_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidTimeout);
        }
        if self.idle_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidIdleTimeout);
        }
        if self.max_connections == 0 || self.max_connections > HTTP_MAX_CONNECTIONS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidMaxConnections);
        }
        Ok(())
    }
}

/// FTP server configuration.
///
/// The default listener is anonymous and read-only. Password login and uploads
/// need an explicit opt-in, and the password is only ever stored as a salted
/// digest.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FtpSettings {
    #[serde(default = "default_ftp_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_ftp_port")]
    pub port: u16,
    /// The user must choose a directory before starting the listener.
    #[serde(default)]
    pub root_dir: String,
    /// Anonymous login is accepted when this is set.
    #[serde(default = "default_ftp_allow_anonymous")]
    pub allow_anonymous: bool,
    /// Optional named account. Both fields must be set together, and the
    /// password never leaves this struct in plain text.
    #[serde(default)]
    pub username: String,
    /// Versioned Argon2id digest. Unprefixed SHA-256 is accepted for existing settings.
    #[serde(default)]
    pub password_hash: String,
    /// Hex-encoded random salt for [`Self::password_hash`].
    #[serde(default)]
    pub password_salt: String,
    #[serde(default)]
    pub allow_upload: bool,
    #[serde(default)]
    pub allow_overwrite: bool,
    #[serde(default = "default_ftp_io_timeout_secs")]
    pub io_timeout_secs: u8,
    #[serde(default = "default_ftp_idle_timeout_secs")]
    pub idle_timeout_secs: u16,
    #[serde(default = "default_ftp_max_connections")]
    pub max_connections: u16,
    /// Passive data ports. Both zero means "let the OS pick".
    #[serde(default)]
    pub passive_port_min: u16,
    #[serde(default)]
    pub passive_port_max: u16,
}

impl fmt::Debug for FtpSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpSettings")
            .field("port", &self.port)
            .field("allow_anonymous", &self.allow_anonymous)
            .field("allow_upload", &self.allow_upload)
            .field("allow_overwrite", &self.allow_overwrite)
            .finish_non_exhaustive()
    }
}

impl Default for FtpSettings {
    fn default() -> Self {
        Self {
            bind_address: default_ftp_bind_address(),
            port: default_ftp_port(),
            root_dir: String::new(),
            allow_anonymous: default_ftp_allow_anonymous(),
            username: String::new(),
            password_hash: String::new(),
            password_salt: String::new(),
            allow_upload: false,
            allow_overwrite: false,
            io_timeout_secs: default_ftp_io_timeout_secs(),
            idle_timeout_secs: default_ftp_idle_timeout_secs(),
            max_connections: default_ftp_max_connections(),
            passive_port_min: 0,
            passive_port_max: 0,
        }
    }
}

impl FtpSettings {
    /// A blank bind address falls back to the loopback default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_FTP_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    /// The configured named account, if one is complete.
    pub fn credentials_configured(&self) -> bool {
        !self.username.trim().is_empty() && self.stored_digest().is_some()
    }

    /// Replace the stored digest with one for `password`. An empty password
    /// clears the named account so validation can report the half-configured
    /// state instead of leaving a digest nobody can match.
    pub fn set_password(&mut self, password: &str) {
        if password.is_empty() {
            self.password_hash.clear();
            self.password_salt.clear();
            return;
        }
        let salt: [u8; FTP_PASSWORD_SALT_BYTES] = rand::rng().random();
        self.password_salt = hex::encode(salt);
        let digest = password_digest(&salt, password);
        self.password_hash = format!("{ARGON2_PREFIX}{}", hex::encode(digest));
    }

    fn stored_digest(&self) -> Option<([u8; FTP_PASSWORD_SALT_BYTES], [u8; 32], bool)> {
        let mut salt = [0; FTP_PASSWORD_SALT_BYTES];
        let mut digest = [0; 32];
        let hash = self.password_hash.trim();
        let current = hash.strip_prefix(ARGON2_PREFIX);
        hex::decode_to_slice(self.password_salt.trim(), &mut salt).ok()?;
        hex::decode_to_slice(current.unwrap_or(hash), &mut digest).ok()?;
        Some((salt, digest, current.is_some()))
    }

    /// Existing salted SHA-256 records stay readable until the next password change.
    pub fn verify_password(&self, password: &str) -> bool {
        let Some((salt, stored, current)) = self.stored_digest() else {
            return false;
        };
        let digest = if current {
            password_digest(&salt, password)
        } else {
            use sha2::{Digest, Sha256};
            Sha256::new()
                .chain_update(salt)
                .chain_update(password.as_bytes())
                .finalize()
                .into()
        };
        constant_time_eq(&stored, &digest)
    }

    /// Whether a client may log in at all with the current configuration.
    pub fn login_available(&self) -> bool {
        self.allow_anonymous || self.credentials_configured()
    }

    /// Passive data ports to try in order. An empty range means "any free
    /// port", which is the only portable default across platforms.
    pub fn passive_port_range(&self) -> Option<(u16, u16)> {
        (self.passive_port_min != 0).then_some((self.passive_port_min, self.passive_port_max))
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if self.io_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidTimeout);
        }
        if self.idle_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidIdleTimeout);
        }
        if self.max_connections == 0 || self.max_connections > FTP_MAX_CONNECTIONS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidMaxConcurrency);
        }
        if (self.passive_port_min == 0) != (self.passive_port_max == 0)
            || self.passive_port_max < self.passive_port_min
        {
            return Err(NetworkToolsSettingsError::InvalidPassivePorts);
        }
        let named_username = !self.username.trim().is_empty();
        let has_secret =
            !self.password_hash.trim().is_empty() || !self.password_salt.trim().is_empty();
        if (named_username || has_secret) && !self.credentials_configured() {
            return Err(NetworkToolsSettingsError::IncompleteLogin);
        }
        if !self.login_available() {
            return Err(NetworkToolsSettingsError::NoLoginMethod);
        }
        Ok(())
    }
}

/// SSH/SFTP server configuration.
///
/// One listener carries both the shell channel and the SFTP subsystem; each is
/// gated by its own switch. The default listener answers on loopback only, has
/// no login configured and refuses shell sessions, so nothing is reachable
/// until the user opts in. Passwords are stored as a salted digest, and public
/// key login only reads an `authorized_keys` file the user picks.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshSettings {
    #[serde(default = "default_ssh_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// The SFTP jail and the shell working directory. Empty means the user's
    /// home directory for the shell, and SFTP requires a directory.
    #[serde(default)]
    pub root_dir: String,
    #[serde(default = "default_ssh_username")]
    pub username: String,
    /// Versioned Argon2id digest, the same format the FTP service writes.
    #[serde(default)]
    pub password_hash: String,
    /// Hex-encoded random salt for [`Self::password_hash`].
    #[serde(default)]
    pub password_salt: String,
    /// Optional OpenSSH `authorized_keys` file for public key login.
    #[serde(default)]
    pub authorized_keys_path: String,
    /// Shell sessions open a local PTY only when this is enabled.
    #[serde(default)]
    pub allow_shell: bool,
    /// The SFTP subsystem is the read-only default capability.
    #[serde(default = "default_ssh_allow_sftp")]
    pub allow_sftp: bool,
    #[serde(default)]
    pub allow_upload: bool,
    #[serde(default)]
    pub allow_overwrite: bool,
    /// Shell to run for shell sessions. Empty uses the platform default login
    /// shell.
    #[serde(default)]
    pub shell_program: String,
    #[serde(default = "default_ssh_term")]
    pub term: String,
    #[serde(default = "default_ssh_io_timeout_secs")]
    pub io_timeout_secs: u8,
    #[serde(default = "default_ssh_idle_timeout_secs")]
    pub idle_timeout_secs: u16,
    #[serde(default = "default_ssh_max_connections")]
    pub max_connections: u16,
    /// Keepalive interval for idle sessions. Zero disables keepalives.
    #[serde(default = "default_ssh_keepalive_interval_secs")]
    pub keepalive_interval_secs: u16,
    #[serde(default = "default_ssh_max_auth_attempts")]
    pub max_auth_attempts: u8,
    /// Device-local host key. The desktop fills this with a path under its
    /// configuration directory; when empty the transport falls back to the same
    /// platform directory. The file is generated on first start.
    #[serde(default)]
    pub host_key_path: String,
}

impl fmt::Debug for SshSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshSettings")
            .field("port", &self.port)
            .field("allow_shell", &self.allow_shell)
            .field("allow_sftp", &self.allow_sftp)
            .field("allow_upload", &self.allow_upload)
            .field("allow_overwrite", &self.allow_overwrite)
            .finish_non_exhaustive()
    }
}

impl Default for SshSettings {
    fn default() -> Self {
        Self {
            bind_address: default_ssh_bind_address(),
            port: default_ssh_port(),
            root_dir: String::new(),
            username: default_ssh_username(),
            password_hash: String::new(),
            password_salt: String::new(),
            authorized_keys_path: String::new(),
            allow_shell: false,
            allow_sftp: default_ssh_allow_sftp(),
            allow_upload: false,
            allow_overwrite: false,
            shell_program: String::new(),
            term: default_ssh_term(),
            io_timeout_secs: default_ssh_io_timeout_secs(),
            idle_timeout_secs: default_ssh_idle_timeout_secs(),
            max_connections: default_ssh_max_connections(),
            keepalive_interval_secs: default_ssh_keepalive_interval_secs(),
            max_auth_attempts: default_ssh_max_auth_attempts(),
            host_key_path: String::new(),
        }
    }
}

impl SshSettings {
    /// A blank bind address falls back to the loopback default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_SSH_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    /// The configured password account, if one is complete.
    pub fn credentials_configured(&self) -> bool {
        !self.username.trim().is_empty() && self.stored_digest().is_some()
    }

    /// Whether an `authorized_keys` file is configured for public key login.
    pub fn public_key_auth_available(&self) -> bool {
        !self.authorized_keys_path.trim().is_empty()
    }

    /// Replace the stored digest with one for `password`. An empty password
    /// clears the password account, so validation can report the half-configured
    /// state instead of leaving a digest nobody can match.
    pub fn set_password(&mut self, password: &str) {
        if password.is_empty() {
            self.password_hash.clear();
            self.password_salt.clear();
            return;
        }
        let salt: [u8; FTP_PASSWORD_SALT_BYTES] = rand::rng().random();
        self.password_salt = hex::encode(salt);
        let digest = password_digest(&salt, password);
        self.password_hash = format!("{ARGON2_PREFIX}{}", hex::encode(digest));
    }

    fn stored_digest(&self) -> Option<([u8; FTP_PASSWORD_SALT_BYTES], [u8; 32], bool)> {
        let mut salt = [0; FTP_PASSWORD_SALT_BYTES];
        let mut digest = [0; 32];
        let hash = self.password_hash.trim();
        let current = hash.strip_prefix(ARGON2_PREFIX);
        hex::decode_to_slice(self.password_salt.trim(), &mut salt).ok()?;
        hex::decode_to_slice(current.unwrap_or(hash), &mut digest).ok()?;
        Some((salt, digest, current.is_some()))
    }

    /// Verify a client password in constant time.
    pub fn verify_password(&self, password: &str) -> bool {
        let Some((salt, stored, current)) = self.stored_digest() else {
            return false;
        };
        let digest = if current {
            password_digest(&salt, password)
        } else {
            use sha2::{Digest, Sha256};
            Sha256::new()
                .chain_update(salt)
                .chain_update(password.as_bytes())
                .finalize()
                .into()
        };
        constant_time_eq(&stored, &digest)
    }

    /// Whether a client may authenticate at all with the current configuration.
    /// Validation stays permissive so documents written before this service
    /// existed keep loading; the listener refuses to start without a method.
    pub fn login_available(&self) -> bool {
        self.credentials_configured() || self.public_key_auth_available()
    }

    /// Whether the terminal type is usable for a shell request.
    pub fn effective_term(&self) -> &str {
        let trimmed = self.term.trim();
        if trimmed.is_empty() {
            DEFAULT_SSH_TERM
        } else {
            trimmed
        }
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if self.io_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidTimeout);
        }
        if self.idle_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidIdleTimeout);
        }
        if self.max_connections == 0 || self.max_connections > SSH_MAX_CONNECTIONS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidSshMaxConnections);
        }
        if self.keepalive_interval_secs > SSH_KEEPALIVE_INTERVAL_LIMIT_SECS {
            return Err(NetworkToolsSettingsError::InvalidSshKeepalive);
        }
        if self.max_auth_attempts == 0 || self.max_auth_attempts > SSH_MAX_AUTH_ATTEMPTS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidSshAuthAttempts);
        }
        if !self.allow_shell && !self.allow_sftp {
            return Err(NetworkToolsSettingsError::SshNoSubsystem);
        }
        let named_username = !self.username.trim().is_empty();
        let has_secret =
            !self.password_hash.trim().is_empty() || !self.password_salt.trim().is_empty();
        if (named_username || has_secret) && !self.credentials_configured() {
            return Err(NetworkToolsSettingsError::SshIncompleteLogin);
        }
        Ok(())
    }
}

/// Telnet server configuration.
///
/// Telnet has no encryption and no protocol-level authentication, so the
/// default listener answers on loopback only, asks for a username and password
/// before it opens a shell, and refuses anonymous access unless the listener is
/// bound to loopback. Only the interactive shell is served: no file transfer,
/// forwarding or other subprotocol exists.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelnetSettings {
    #[serde(default = "default_telnet_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_telnet_port")]
    pub port: u16,
    /// Shell working directory. Empty means the user's home directory.
    #[serde(default)]
    pub working_dir: String,
    #[serde(default = "default_telnet_username")]
    pub username: String,
    /// Versioned Argon2id digest, the same format the FTP and SSH services write.
    #[serde(default)]
    pub password_hash: String,
    /// Hex-encoded random salt for [`Self::password_hash`].
    #[serde(default)]
    pub password_salt: String,
    /// Skip the login prompt. Only accepted while bound to loopback.
    #[serde(default)]
    pub allow_anonymous: bool,
    /// Shell to run. Empty uses the platform default login shell.
    #[serde(default)]
    pub shell_program: String,
    #[serde(default = "default_telnet_term")]
    pub term: String,
    #[serde(default = "default_telnet_idle_timeout_secs")]
    pub idle_timeout_secs: u16,
    #[serde(default = "default_telnet_max_connections")]
    pub max_connections: u16,
    /// TCP keepalive interval for idle sessions. Zero disables keepalives.
    #[serde(default = "default_telnet_keepalive_interval_secs")]
    pub keepalive_interval_secs: u16,
    #[serde(default = "default_telnet_max_auth_attempts")]
    pub max_auth_attempts: u8,
}

impl fmt::Debug for TelnetSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelnetSettings")
            .field("port", &self.port)
            .field("allow_anonymous", &self.allow_anonymous)
            .finish_non_exhaustive()
    }
}

impl Default for TelnetSettings {
    fn default() -> Self {
        Self {
            bind_address: default_telnet_bind_address(),
            port: default_telnet_port(),
            working_dir: String::new(),
            username: default_telnet_username(),
            password_hash: String::new(),
            password_salt: String::new(),
            allow_anonymous: false,
            shell_program: String::new(),
            term: default_telnet_term(),
            idle_timeout_secs: default_telnet_idle_timeout_secs(),
            max_connections: default_telnet_max_connections(),
            keepalive_interval_secs: default_telnet_keepalive_interval_secs(),
            max_auth_attempts: default_telnet_max_auth_attempts(),
        }
    }
}

impl TelnetSettings {
    /// A blank bind address falls back to the loopback default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_TELNET_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    /// True when the listener only answers on the loopback interface.
    pub fn listens_on_loopback_only(&self) -> bool {
        self.parsed_bind_address()
            .map(|address| address.is_loopback())
            .unwrap_or(false)
    }

    /// The configured password account, if one is complete.
    pub fn credentials_configured(&self) -> bool {
        !self.username.trim().is_empty() && self.stored_digest().is_some()
    }

    /// Replace the stored digest with one for `password`. An empty password
    /// clears the account so a half-configured state is reported by validation.
    pub fn set_password(&mut self, password: &str) {
        if password.is_empty() {
            self.password_hash.clear();
            self.password_salt.clear();
            return;
        }
        let salt: [u8; FTP_PASSWORD_SALT_BYTES] = rand::rng().random();
        self.password_salt = hex::encode(salt);
        let digest = password_digest(&salt, password);
        self.password_hash = format!("{ARGON2_PREFIX}{}", hex::encode(digest));
    }

    fn stored_digest(&self) -> Option<([u8; FTP_PASSWORD_SALT_BYTES], [u8; 32], bool)> {
        let mut salt = [0; FTP_PASSWORD_SALT_BYTES];
        let mut digest = [0; 32];
        let hash = self.password_hash.trim();
        let current = hash.strip_prefix(ARGON2_PREFIX);
        hex::decode_to_slice(self.password_salt.trim(), &mut salt).ok()?;
        hex::decode_to_slice(current.unwrap_or(hash), &mut digest).ok()?;
        Some((salt, digest, current.is_some()))
    }

    /// Verify a client password in constant time.
    pub fn verify_password(&self, password: &str) -> bool {
        let Some((salt, stored, current)) = self.stored_digest() else {
            return false;
        };
        let digest = if current {
            password_digest(&salt, password)
        } else {
            use sha2::{Digest, Sha256};
            Sha256::new()
                .chain_update(salt)
                .chain_update(password.as_bytes())
                .finalize()
                .into()
        };
        constant_time_eq(&stored, &digest)
    }

    /// Whether a client can get past the login prompt at all. Validation stays
    /// permissive so older documents keep loading; the listener refuses to start
    /// without a method.
    pub fn login_available(&self) -> bool {
        self.allow_anonymous || self.credentials_configured()
    }

    /// Whether the terminal type is usable for the shell.
    pub fn effective_term(&self) -> &str {
        let trimmed = self.term.trim();
        if trimmed.is_empty() {
            DEFAULT_TELNET_TERM
        } else {
            trimmed
        }
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if self.idle_timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidIdleTimeout);
        }
        if self.max_connections == 0 || self.max_connections > TELNET_MAX_CONNECTIONS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidTelnetMaxConnections);
        }
        if self.keepalive_interval_secs > TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS {
            return Err(NetworkToolsSettingsError::InvalidTelnetKeepalive);
        }
        if self.max_auth_attempts == 0 || self.max_auth_attempts > TELNET_MAX_AUTH_ATTEMPTS_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidTelnetAuthAttempts);
        }
        if self.allow_anonymous && !self.listens_on_loopback_only() {
            return Err(NetworkToolsSettingsError::TelnetAnonymousRequiresLoopback);
        }
        let named_username = !self.username.trim().is_empty();
        let has_secret =
            !self.password_hash.trim().is_empty() || !self.password_salt.trim().is_empty();
        if (named_username || has_secret) && !self.credentials_configured() {
            return Err(NetworkToolsSettingsError::TelnetIncompleteLogin);
        }
        Ok(())
    }
}

/// Where the advertised time comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NtpSyncMode {
    /// Answer from the local system clock and advertise the configured stratum.
    #[default]
    Local,
    /// Poll the configured upstreams and answer with their time plus the
    /// measured offset. A document written before this enum existed loads as
    /// [`Self::Local`], so an old configuration never starts polling on its own.
    Upstream,
}

/// What the listener does when it has no validated upstream sample.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NtpUnsynchronized {
    /// Answer with leap indicator 3 and stratum 16 so clients back off honestly.
    #[default]
    Answer,
    /// Say nothing at all.
    Drop,
}

/// One upstream server entry. Host names are resolved by the transport crate;
/// this type only splits `host[:port]` and rejects unusable literals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtpUpstream {
    pub host: String,
    pub port: u16,
}

impl NtpUpstream {
    /// Split `host[:port]` and reject addresses this service can never use.
    pub fn parse(value: &str) -> Result<Self, NetworkToolsSettingsError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(NetworkToolsSettingsError::InvalidNtpUpstream(
                value.to_string(),
            ));
        }
        let (host, port) = Self::split(trimmed)?;
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return Err(NetworkToolsSettingsError::InvalidNtpUpstream(
                value.to_string(),
            ));
        }
        if let Ok(address) = host.parse::<IpAddr>() {
            let unusable = match address {
                IpAddr::V4(address) => {
                    address.is_unspecified() || address.is_multicast() || address.is_broadcast()
                }
                IpAddr::V6(address) => address.is_unspecified() || address.is_multicast(),
            };
            if unusable {
                return Err(NetworkToolsSettingsError::InvalidNtpUpstream(
                    value.to_string(),
                ));
            }
        }
        Ok(Self {
            host: host.to_string(),
            port,
        })
    }

    fn split(value: &str) -> Result<(String, u16), NetworkToolsSettingsError> {
        let invalid = || NetworkToolsSettingsError::InvalidNtpUpstream(value.to_string());
        if let Some(rest) = value.strip_prefix('[') {
            let (host, tail) = rest.split_once(']').ok_or_else(invalid)?;
            let port = match tail.strip_prefix(':') {
                Some(port) => port.parse::<u16>().map_err(|_| invalid())?,
                None if tail.is_empty() => DEFAULT_NTP_UPSTREAM_PORT,
                None => return Err(invalid()),
            };
            return Ok((host.to_string(), port));
        }
        match value.matches(':').count() {
            0 => Ok((value.to_string(), DEFAULT_NTP_UPSTREAM_PORT)),
            // A bare IPv6 literal such as `::1` has no port separator.
            1 => {
                let (host, port) = value.rsplit_once(':').ok_or_else(invalid)?;
                Ok((
                    host.to_string(),
                    port.parse::<u16>().map_err(|_| invalid())?,
                ))
            }
            _ => Ok((value.to_string(), DEFAULT_NTP_UPSTREAM_PORT)),
        }
    }
}

/// NTP (SNTP) server configuration.
///
/// The listener answers time queries only; it never disciplines the system
/// clock. In [`NtpSyncMode::Local`] every answer comes from the local clock and
/// advertises the configured stratum. In [`NtpSyncMode::Upstream`] a background
/// sampler validates replies from the configured servers and every answer is
/// shifted by the measured offset. NTP has no authentication here: validation
/// is protocol-level only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NtpSettings {
    #[serde(default = "default_ntp_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_ntp_port")]
    pub port: u16,
    #[serde(default)]
    pub sync_mode: NtpSyncMode,
    /// `host`, `host:port`, `[v6]` or `[v6]:port`. Port defaults to 123.
    #[serde(default)]
    pub upstreams: Vec<String>,
    #[serde(default = "default_ntp_upstream_min_poll_secs")]
    pub upstream_min_poll_secs: u16,
    #[serde(default = "default_ntp_upstream_max_poll_secs")]
    pub upstream_max_poll_secs: u16,
    #[serde(default = "default_ntp_upstream_timeout_ms")]
    pub upstream_timeout_ms: u16,
    /// Largest root distance accepted from an upstream.
    #[serde(default = "default_ntp_max_root_distance_ms")]
    pub max_root_distance_ms: u32,
    /// Reject samples that disagree with the local clock by more than this.
    #[serde(default = "default_ntp_max_offset_ms")]
    pub max_offset_ms: u32,
    /// How far apart two upstreams may disagree before one is a falseticker.
    #[serde(default = "default_ntp_max_dispersion_ms")]
    pub max_dispersion_ms: u32,
    #[serde(default)]
    pub unsynchronized: NtpUnsynchronized,
    /// Advertised stratum in local mode; also the floor in upstream mode.
    #[serde(default = "default_ntp_stratum")]
    pub stratum: u8,
    /// Advertised reference identifier. Only the first four bytes are used.
    #[serde(default = "default_ntp_reference_id")]
    pub reference_id: String,
    #[serde(default = "default_ntp_precision_exponent")]
    pub precision_exponent: i8,
    #[serde(default = "default_ntp_root_delay_ms")]
    pub root_delay_ms: u32,
    #[serde(default = "default_ntp_root_dispersion_ms")]
    pub root_dispersion_ms: u32,
    #[serde(default = "default_ntp_max_requests_per_sec")]
    pub max_requests_per_second: u16,
    #[serde(default = "default_ntp_burst")]
    pub burst: u16,
}

impl Default for NtpSettings {
    fn default() -> Self {
        Self {
            bind_address: default_ntp_bind_address(),
            port: default_ntp_port(),
            sync_mode: NtpSyncMode::default(),
            upstreams: Vec::new(),
            upstream_min_poll_secs: default_ntp_upstream_min_poll_secs(),
            upstream_max_poll_secs: default_ntp_upstream_max_poll_secs(),
            upstream_timeout_ms: default_ntp_upstream_timeout_ms(),
            max_root_distance_ms: default_ntp_max_root_distance_ms(),
            max_offset_ms: default_ntp_max_offset_ms(),
            max_dispersion_ms: default_ntp_max_dispersion_ms(),
            unsynchronized: NtpUnsynchronized::default(),
            stratum: default_ntp_stratum(),
            reference_id: default_ntp_reference_id(),
            precision_exponent: default_ntp_precision_exponent(),
            root_delay_ms: default_ntp_root_delay_ms(),
            root_dispersion_ms: default_ntp_root_dispersion_ms(),
            max_requests_per_second: default_ntp_max_requests_per_sec(),
            burst: default_ntp_burst(),
        }
    }
}

impl NtpSettings {
    /// A blank bind address falls back to the loopback default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_NTP_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    /// The reference identifier as the four bytes the wire format carries.
    /// Shorter values are padded with spaces and longer ones truncated, so the
    /// form, the settings and the protocol agree on one rule.
    pub fn reference_id_bytes(&self) -> [u8; 4] {
        let mut bytes = [b' '; 4];
        for (slot, byte) in bytes.iter_mut().zip(self.reference_id.trim().bytes()) {
            *slot = byte;
        }
        bytes
    }

    /// Configured upstreams, or an error naming the entry that cannot be used.
    pub fn upstream_entries(&self) -> Result<Vec<NtpUpstream>, NetworkToolsSettingsError> {
        if self.upstreams.len() > NTP_UPSTREAM_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidNtpUpstream(format!(
                "at most {NTP_UPSTREAM_LIMIT} upstreams are supported"
            )));
        }
        self.upstreams
            .iter()
            .map(|entry| NtpUpstream::parse(entry))
            .collect()
    }

    pub fn uses_upstream(&self) -> bool {
        self.sync_mode == NtpSyncMode::Upstream
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if self.stratum == 0 || self.stratum > NTP_STRATUM_MAX {
            return Err(NetworkToolsSettingsError::InvalidNtpStratum);
        }
        if !(NTP_PRECISION_MIN..=NTP_PRECISION_MAX).contains(&self.precision_exponent) {
            return Err(NetworkToolsSettingsError::InvalidNtpPrecision);
        }
        let reference_id = self.reference_id.trim();
        if reference_id.len() > 4
            || !reference_id
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        {
            return Err(NetworkToolsSettingsError::InvalidNtpReferenceId);
        }
        if self.max_requests_per_second == 0
            || self.max_requests_per_second > NTP_MAX_REQUESTS_LIMIT
            || self.burst == 0
            || self.burst > NTP_BURST_LIMIT
        {
            return Err(NetworkToolsSettingsError::InvalidNtpRateLimit);
        }
        if self.root_delay_ms > NTP_ROOT_DELAY_LIMIT_MS
            || self.root_dispersion_ms > NTP_ROOT_DELAY_LIMIT_MS
        {
            return Err(NetworkToolsSettingsError::InvalidNtpRootDelay);
        }
        if self.max_root_distance_ms == 0 || self.max_root_distance_ms > NTP_ROOT_DISTANCE_LIMIT_MS
        {
            return Err(NetworkToolsSettingsError::InvalidNtpRootDistance);
        }
        if self.max_offset_ms == 0 || self.max_offset_ms > NTP_MAX_OFFSET_LIMIT_MS {
            return Err(NetworkToolsSettingsError::InvalidNtpMaxOffset);
        }
        if self.max_dispersion_ms == 0 || self.max_dispersion_ms > NTP_DISPERSION_LIMIT_MS {
            return Err(NetworkToolsSettingsError::InvalidNtpDispersion);
        }
        if !self.uses_upstream() {
            return Ok(());
        }
        let upstreams = self.upstream_entries()?;
        if upstreams.is_empty() {
            return Err(NetworkToolsSettingsError::NtpUpstreamsRequired);
        }
        if self.upstream_min_poll_secs < NTP_UPSTREAM_MIN_POLL_FLOOR_SECS
            || self.upstream_max_poll_secs < self.upstream_min_poll_secs
            || self.upstream_max_poll_secs > NTP_UPSTREAM_POLL_CEILING_SECS
        {
            return Err(NetworkToolsSettingsError::InvalidNtpUpstreamPoll);
        }
        if !(NTP_UPSTREAM_TIMEOUT_MIN_MS..=NTP_UPSTREAM_TIMEOUT_MAX_MS)
            .contains(&self.upstream_timeout_ms)
        {
            return Err(NetworkToolsSettingsError::InvalidNtpUpstreamTimeout);
        }
        // Only literal addresses can be compared here; a host name that
        // resolves to our own listener is caught at start time.
        let own_ip = self.parsed_bind_address()?;
        for upstream in upstreams {
            if upstream.port == self.port
                && upstream
                    .host
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address == own_ip)
            {
                return Err(NetworkToolsSettingsError::NtpUpstreamSelfLoop);
            }
        }
        Ok(())
    }
}

// The version pins the cost independently of library defaults and untrusted input.
const ARGON2_PREFIX: &str = "argon2id-v1:";
fn password_digest(salt: &[u8; FTP_PASSWORD_SALT_BYTES], password: &str) -> [u8; 32] {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(19 * 1024, 2, 1, Some(32)).expect("fixed Argon2id parameters");
    let mut digest = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut digest)
        .expect("fixed FTP salt and output sizes");
    digest
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |acc, (left, right)| acc | (left ^ right))
        == 0
}

/// TFTP server configuration.
///
/// The default listener is read-only. Uploads and overwrites need an explicit opt-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TftpSettings {
    #[serde(default = "default_bind_address")]
    pub bind_address: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Empty means "use the desktop default directory" and is resolved when the
    /// service starts, so moving the settings between machines stays neutral.
    #[serde(default)]
    pub root_dir: String,
    /// Upper limit for client-requested blksize; clients without the option use 512.
    #[serde(default = "default_block_size")]
    pub block_size: u16,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u8,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: u16,
    #[serde(default)]
    pub allow_upload: bool,
    #[serde(default)]
    pub allow_overwrite: bool,
}

impl Default for TftpSettings {
    fn default() -> Self {
        Self {
            bind_address: default_bind_address(),
            port: default_port(),
            root_dir: String::new(),
            block_size: default_block_size(),
            timeout_secs: default_timeout_secs(),
            max_concurrency: default_max_concurrency(),
            allow_upload: false,
            allow_overwrite: false,
        }
    }
}

impl TftpSettings {
    /// A blank bind address falls back to the wildcard default instead of
    /// failing validation, which matches what the settings form shows.
    pub fn effective_bind_address(&self) -> String {
        let trimmed = self.bind_address.trim();
        if trimmed.is_empty() {
            DEFAULT_TFTP_BIND_ADDRESS.to_string()
        } else {
            trimmed.to_string()
        }
    }

    /// Resolve the address the listener will bind to.
    pub fn parsed_bind_address(&self) -> Result<IpAddr, NetworkToolsSettingsError> {
        self.effective_bind_address()
            .parse::<IpAddr>()
            .map_err(|_| NetworkToolsSettingsError::InvalidBindAddress(self.bind_address.clone()))
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        self.parsed_bind_address()?;
        if self.port == 0 {
            return Err(NetworkToolsSettingsError::InvalidPort);
        }
        if !(TFTP_BLOCK_SIZE_MIN..=TFTP_BLOCK_SIZE_MAX).contains(&self.block_size) {
            return Err(NetworkToolsSettingsError::InvalidBlockSize);
        }
        if self.timeout_secs == 0 {
            return Err(NetworkToolsSettingsError::InvalidTimeout);
        }
        if self.max_concurrency == 0 || self.max_concurrency > TFTP_MAX_CONCURRENCY_LIMIT {
            return Err(NetworkToolsSettingsError::InvalidMaxConcurrency);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkToolsSettingsError {
    InvalidBindAddress(String),
    InvalidPort,
    InvalidBlockSize,
    InvalidTimeout,
    InvalidIdleTimeout,
    InvalidMaxConcurrency,
    InvalidMaxConnections,
    InvalidPassivePorts,
    IncompleteLogin,
    NoLoginMethod,
    SshIncompleteLogin,
    InvalidSshMaxConnections,
    InvalidSshKeepalive,
    InvalidSshAuthAttempts,
    SshNoSubsystem,
    TelnetIncompleteLogin,
    InvalidTelnetMaxConnections,
    InvalidTelnetKeepalive,
    InvalidTelnetAuthAttempts,
    TelnetAnonymousRequiresLoopback,
    InvalidNtpStratum,
    InvalidNtpPrecision,
    InvalidNtpReferenceId,
    InvalidNtpRateLimit,
    InvalidNtpRootDelay,
    InvalidNtpRootDistance,
    InvalidNtpMaxOffset,
    InvalidNtpDispersion,
    NtpUpstreamsRequired,
    InvalidNtpUpstream(String),
    NtpUpstreamSelfLoop,
    InvalidNtpUpstreamPoll,
    InvalidNtpUpstreamTimeout,
    InvalidPortScanTimeout,
    InvalidPortScanConcurrency,
    InvalidPortScanPorts,
}

impl fmt::Display for NetworkToolsSettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBindAddress(value) => {
                write!(f, "invalid bind address: {value}")
            }
            Self::InvalidPort => f.write_str("port must be between 1 and 65535"),
            Self::InvalidBlockSize => write!(
                f,
                "block size must be between {TFTP_BLOCK_SIZE_MIN} and {TFTP_BLOCK_SIZE_MAX}"
            ),
            Self::InvalidTimeout => f.write_str("timeout must be at least 1 second"),
            Self::InvalidIdleTimeout => f.write_str("idle timeout must be at least 1 second"),
            Self::InvalidMaxConcurrency => write!(
                f,
                "max concurrency must be between 1 and {TFTP_MAX_CONCURRENCY_LIMIT}"
            ),
            Self::InvalidMaxConnections => write!(
                f,
                "max connections must be between 1 and {HTTP_MAX_CONNECTIONS_LIMIT}"
            ),
            Self::InvalidPassivePorts => {
                f.write_str("passive port range must end at or above its start")
            }
            Self::IncompleteLogin => {
                f.write_str("an FTP username and password must be set together")
            }
            Self::NoLoginMethod => {
                f.write_str("enable anonymous access or set an FTP username and password")
            }
            Self::SshIncompleteLogin => {
                f.write_str("an SSH username and password must be set together")
            }
            Self::InvalidSshMaxConnections => write!(
                f,
                "SSH max connections must be between 1 and {SSH_MAX_CONNECTIONS_LIMIT}"
            ),
            Self::InvalidSshKeepalive => write!(
                f,
                "SSH keepalive interval must be between 0 and \
                 {SSH_KEEPALIVE_INTERVAL_LIMIT_SECS} seconds"
            ),
            Self::InvalidSshAuthAttempts => write!(
                f,
                "SSH authentication attempts must be between 1 and \
                 {SSH_MAX_AUTH_ATTEMPTS_LIMIT}"
            ),
            Self::SshNoSubsystem => f.write_str("enable the SSH shell or the SFTP subsystem"),
            Self::TelnetIncompleteLogin => {
                f.write_str("a Telnet username and password must be set together")
            }
            Self::InvalidTelnetMaxConnections => write!(
                f,
                "Telnet max connections must be between 1 and {TELNET_MAX_CONNECTIONS_LIMIT}"
            ),
            Self::InvalidTelnetKeepalive => write!(
                f,
                "Telnet keepalive interval must be between 0 and \
                 {TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS} seconds"
            ),
            Self::InvalidTelnetAuthAttempts => write!(
                f,
                "Telnet authentication attempts must be between 1 and \
                 {TELNET_MAX_AUTH_ATTEMPTS_LIMIT}"
            ),
            Self::TelnetAnonymousRequiresLoopback => {
                f.write_str("anonymous Telnet access is only allowed on loopback")
            }
            Self::InvalidNtpStratum => {
                write!(f, "NTP stratum must be between 1 and {NTP_STRATUM_MAX}")
            }
            Self::InvalidNtpPrecision => write!(
                f,
                "NTP precision exponent must be between {NTP_PRECISION_MIN} and \
                 {NTP_PRECISION_MAX}"
            ),
            Self::InvalidNtpReferenceId => {
                f.write_str("NTP reference id must be at most four printable ASCII bytes")
            }
            Self::InvalidNtpRateLimit => write!(
                f,
                "NTP rate limit must be 1..={NTP_MAX_REQUESTS_LIMIT} requests per second \
                 and a burst of 1..={NTP_BURST_LIMIT}"
            ),
            Self::InvalidNtpRootDelay => write!(
                f,
                "NTP root delay and dispersion must be at most {NTP_ROOT_DELAY_LIMIT_MS} ms"
            ),
            Self::InvalidNtpRootDistance => write!(
                f,
                "NTP max root distance must be between 1 and {NTP_ROOT_DISTANCE_LIMIT_MS} ms"
            ),
            Self::InvalidNtpMaxOffset => write!(
                f,
                "NTP max offset must be between 1 and {NTP_MAX_OFFSET_LIMIT_MS} ms"
            ),
            Self::InvalidNtpDispersion => write!(
                f,
                "NTP max dispersion must be between 1 and {NTP_DISPERSION_LIMIT_MS} ms"
            ),
            Self::NtpUpstreamsRequired => {
                f.write_str("upstream sync needs at least one NTP server")
            }
            Self::InvalidNtpUpstream(value) => {
                write!(f, "invalid NTP upstream: {value}")
            }
            Self::NtpUpstreamSelfLoop => {
                f.write_str("an NTP upstream cannot be this listener itself")
            }
            Self::InvalidNtpUpstreamPoll => write!(
                f,
                "NTP upstream poll must be {NTP_UPSTREAM_MIN_POLL_FLOOR_SECS}..=\
                 {NTP_UPSTREAM_POLL_CEILING_SECS} seconds, max at or above min"
            ),
            Self::InvalidNtpUpstreamTimeout => write!(
                f,
                "NTP upstream timeout must be {NTP_UPSTREAM_TIMEOUT_MIN_MS}..=\
                 {NTP_UPSTREAM_TIMEOUT_MAX_MS} ms"
            ),
            Self::InvalidPortScanTimeout => write!(
                f,
                "port scan timeout must be between {MIN_CONNECT_TIMEOUT_MS} and \
                 {MAX_CONNECT_TIMEOUT_MS} ms"
            ),
            Self::InvalidPortScanConcurrency => write!(
                f,
                "port scan concurrency must be between {MIN_CONCURRENCY} and {MAX_CONCURRENCY}"
            ),
            Self::InvalidPortScanPorts => {
                f.write_str("port scan ports must be between 1 and 65535")
            }
        }
    }
}

impl std::error::Error for NetworkToolsSettingsError {}

fn default_bind_address() -> String {
    DEFAULT_TFTP_BIND_ADDRESS.to_string()
}

fn default_port() -> u16 {
    DEFAULT_TFTP_PORT
}

fn default_block_size() -> u16 {
    DEFAULT_TFTP_BLOCK_SIZE
}

fn default_timeout_secs() -> u8 {
    DEFAULT_TFTP_TIMEOUT_SECS
}

fn default_max_concurrency() -> u16 {
    DEFAULT_TFTP_MAX_CONCURRENCY
}

fn default_ftp_bind_address() -> String {
    DEFAULT_FTP_BIND_ADDRESS.to_string()
}

fn default_ftp_port() -> u16 {
    DEFAULT_FTP_PORT
}

fn default_ftp_allow_anonymous() -> bool {
    true
}

fn default_ftp_io_timeout_secs() -> u8 {
    DEFAULT_FTP_IO_TIMEOUT_SECS
}

fn default_ftp_idle_timeout_secs() -> u16 {
    DEFAULT_FTP_IDLE_TIMEOUT_SECS
}

fn default_ftp_max_connections() -> u16 {
    DEFAULT_FTP_MAX_CONNECTIONS
}

fn default_http_bind_address() -> String {
    DEFAULT_HTTP_BIND_ADDRESS.to_string()
}
fn default_http_port() -> u16 {
    DEFAULT_HTTP_PORT
}

fn default_http_io_timeout_secs() -> u8 {
    DEFAULT_HTTP_IO_TIMEOUT_SECS
}

fn default_http_idle_timeout_secs() -> u16 {
    DEFAULT_HTTP_IDLE_TIMEOUT_SECS
}

fn default_http_max_connections() -> u16 {
    DEFAULT_HTTP_MAX_CONNECTIONS
}

fn default_ssh_bind_address() -> String {
    DEFAULT_SSH_BIND_ADDRESS.to_string()
}

fn default_ssh_port() -> u16 {
    DEFAULT_SSH_PORT
}

fn default_ssh_username() -> String {
    String::new()
}

fn default_ssh_allow_sftp() -> bool {
    true
}

fn default_ssh_term() -> String {
    DEFAULT_SSH_TERM.to_string()
}

fn default_ssh_io_timeout_secs() -> u8 {
    DEFAULT_SSH_IO_TIMEOUT_SECS
}

fn default_ssh_idle_timeout_secs() -> u16 {
    DEFAULT_SSH_IDLE_TIMEOUT_SECS
}

fn default_ssh_max_connections() -> u16 {
    DEFAULT_SSH_MAX_CONNECTIONS
}

fn default_ssh_keepalive_interval_secs() -> u16 {
    DEFAULT_SSH_KEEPALIVE_INTERVAL_SECS
}

fn default_ssh_max_auth_attempts() -> u8 {
    DEFAULT_SSH_MAX_AUTH_ATTEMPTS
}

fn default_telnet_bind_address() -> String {
    DEFAULT_TELNET_BIND_ADDRESS.to_string()
}

fn default_telnet_port() -> u16 {
    DEFAULT_TELNET_PORT
}

fn default_telnet_username() -> String {
    String::new()
}

fn default_telnet_term() -> String {
    DEFAULT_TELNET_TERM.to_string()
}

fn default_telnet_idle_timeout_secs() -> u16 {
    DEFAULT_TELNET_IDLE_TIMEOUT_SECS
}

fn default_telnet_max_connections() -> u16 {
    DEFAULT_TELNET_MAX_CONNECTIONS
}

fn default_telnet_keepalive_interval_secs() -> u16 {
    DEFAULT_TELNET_KEEPALIVE_INTERVAL_SECS
}

fn default_telnet_max_auth_attempts() -> u8 {
    DEFAULT_TELNET_MAX_AUTH_ATTEMPTS
}

fn default_ntp_bind_address() -> String {
    DEFAULT_NTP_BIND_ADDRESS.to_string()
}

fn default_ntp_port() -> u16 {
    DEFAULT_NTP_PORT
}

fn default_ntp_stratum() -> u8 {
    DEFAULT_NTP_STRATUM
}

fn default_ntp_reference_id() -> String {
    DEFAULT_NTP_REFERENCE_ID.to_string()
}

fn default_ntp_precision_exponent() -> i8 {
    DEFAULT_NTP_PRECISION_EXPONENT
}

fn default_ntp_root_delay_ms() -> u32 {
    DEFAULT_NTP_ROOT_DELAY_MS
}

fn default_ntp_root_dispersion_ms() -> u32 {
    DEFAULT_NTP_ROOT_DISPERSION_MS
}

fn default_ntp_max_requests_per_sec() -> u16 {
    DEFAULT_NTP_MAX_REQUESTS_PER_SEC
}

fn default_ntp_burst() -> u16 {
    DEFAULT_NTP_BURST
}

fn default_ntp_upstream_min_poll_secs() -> u16 {
    DEFAULT_NTP_UPSTREAM_MIN_POLL_SECS
}

fn default_ntp_upstream_max_poll_secs() -> u16 {
    DEFAULT_NTP_UPSTREAM_MAX_POLL_SECS
}

fn default_ntp_upstream_timeout_ms() -> u16 {
    DEFAULT_NTP_UPSTREAM_TIMEOUT_MS
}

fn default_ntp_max_root_distance_ms() -> u32 {
    DEFAULT_NTP_MAX_ROOT_DISTANCE_MS
}

fn default_ntp_max_offset_ms() -> u32 {
    DEFAULT_NTP_MAX_OFFSET_MS
}

fn default_ntp_max_dispersion_ms() -> u32 {
    DEFAULT_NTP_MAX_DISPERSION_MS
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_FTP_IDLE_TIMEOUT_SECS, DEFAULT_FTP_PORT, DEFAULT_HTTP_IDLE_TIMEOUT_SECS,
        DEFAULT_HTTP_PORT, DEFAULT_NTP_REFERENCE_ID, DEFAULT_NTP_STRATUM,
        DEFAULT_SSH_MAX_AUTH_ATTEMPTS, DEFAULT_SSH_MAX_CONNECTIONS, DEFAULT_SSH_PORT,
        DEFAULT_TELNET_MAX_AUTH_ATTEMPTS, DEFAULT_TELNET_MAX_CONNECTIONS, DEFAULT_TELNET_PORT,
        DEFAULT_TFTP_BLOCK_SIZE, FtpSettings, HttpSettings, NTP_UPSTREAM_TIMEOUT_MAX_MS,
        NetworkToolsSettings, NetworkToolsSettingsError, NtpSettings, NtpSyncMode,
        NtpUnsynchronized, SSH_KEEPALIVE_INTERVAL_LIMIT_SECS, SSH_MAX_CONNECTIONS_LIMIT,
        SshSettings, TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS, TELNET_MAX_CONNECTIONS_LIMIT,
        TelnetSettings, TftpSettings,
    };

    #[test]
    fn defaults_listen_on_all_interfaces_but_stay_read_only() {
        let settings = NetworkToolsSettings::default();
        assert_eq!(settings.tftp.bind_address, "0.0.0.0");
        assert_eq!(settings.tftp.port, 69);
        assert!(!settings.tftp.allow_upload);
        assert!(!settings.tftp.allow_overwrite);
        assert_eq!(settings.ftp.bind_address, "127.0.0.1");
        assert_eq!(settings.ftp.port, DEFAULT_FTP_PORT);
        assert!(settings.ftp.allow_anonymous);
        assert!(!settings.ftp.allow_upload);
        assert!(!settings.ftp.allow_overwrite);
        assert!(settings.ftp.root_dir.is_empty());
        assert_eq!(settings.http.port, DEFAULT_HTTP_PORT);
        assert!(!settings.http.directory_listing);
        assert!(settings.http.root_dir.is_empty());
        settings.validate().expect("defaults are valid");
    }

    #[test]
    fn blank_document_loads_as_defaults() {
        let settings: NetworkToolsSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, NetworkToolsSettings::default());
    }

    #[test]
    fn unknown_keys_and_tools_are_ignored() {
        let settings: NetworkToolsSettings = serde_json::from_str(
            r#"{"smb":{"port":445},"tftp":{"port":6969,"future_option":true}}"#,
        )
        .unwrap();
        assert_eq!(settings.tftp.port, 6969);
        assert_eq!(settings.tftp.block_size, DEFAULT_TFTP_BLOCK_SIZE);
    }

    #[test]
    fn a_document_written_before_ftp_existed_loads_inert_ftp_defaults() {
        let settings: NetworkToolsSettings =
            serde_json::from_str(r#"{"tftp":{"port":1069}}"#).unwrap();
        assert_eq!(settings.tftp.port, 1069);
        assert_eq!(settings.ftp, FtpSettings::default());
        settings.validate().expect("legacy documents stay valid");
    }

    #[test]
    fn a_document_written_before_http_existed_loads_inert_http_defaults() {
        let settings: NetworkToolsSettings =
            serde_json::from_str(r#"{"tftp":{"port":1069},"ftp":{"port":2121}}"#).unwrap();
        assert_eq!(settings.http, HttpSettings::default());
        assert!(!settings.http.directory_listing);
        settings.validate().expect("legacy documents stay valid");
    }

    #[test]
    fn a_document_written_before_port_scan_existed_loads_the_default_catalogue() {
        let settings: NetworkToolsSettings =
            serde_json::from_str(r#"{"tftp":{"port":1069},"ftp":{"port":2121}}"#).unwrap();
        assert_eq!(
            settings.port_scan,
            crate::models::port_scan::PortScanSettings::default()
        );
        settings.validate().expect("legacy documents stay valid");

        let mut next = settings.clone();
        next.port_scan.custom_input = "8080, 1024-1026".into();
        let encoded = serde_json::to_string(&next).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.port_scan.custom_input, "8080, 1024-1026");
        decoded.validate().unwrap();
    }

    #[test]
    fn http_round_trip_keeps_explicit_values() {
        let http = HttpSettings {
            bind_address: "127.0.0.1".into(),
            port: 8088,
            root_dir: "/srv/www".into(),
            directory_listing: true,
            io_timeout_secs: 10,
            idle_timeout_secs: 20,
            max_connections: 4,
        };
        let settings = NetworkToolsSettings {
            http,
            ..NetworkToolsSettings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
    }

    #[test]
    fn http_limits_are_validated() {
        let mut settings = HttpSettings {
            port: 0,
            ..HttpSettings::default()
        };
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidPort)
        );

        settings.port = 8080;
        settings.io_timeout_secs = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTimeout)
        );

        settings.io_timeout_secs = 30;
        settings.idle_timeout_secs = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidIdleTimeout)
        );

        settings.idle_timeout_secs = DEFAULT_HTTP_IDLE_TIMEOUT_SECS;
        settings.max_connections = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidMaxConnections)
        );

        settings.max_connections = 65;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidMaxConnections)
        );

        settings.max_connections = 16;
        settings.bind_address = "not-an-ip".into();
        assert!(matches!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidBindAddress(_))
        ));

        settings.bind_address = "  ".into();
        assert_eq!(settings.effective_bind_address(), "127.0.0.1");
        settings.validate().unwrap();
    }

    #[test]
    fn round_trip_keeps_explicit_values() {
        let mut ftp = FtpSettings {
            bind_address: "127.0.0.1".into(),
            port: 2121,
            root_dir: "/srv/ftp".into(),
            allow_anonymous: false,
            username: "nyaterm".into(),
            allow_upload: true,
            allow_overwrite: true,
            io_timeout_secs: 15,
            idle_timeout_secs: 90,
            max_connections: 4,
            passive_port_min: 50000,
            passive_port_max: 50100,
            ..FtpSettings::default()
        };
        ftp.set_password("fixture-password");
        let settings = NetworkToolsSettings {
            tftp: TftpSettings {
                bind_address: "0.0.0.0".into(),
                port: 1069,
                root_dir: "/srv/tftp".into(),
                block_size: 1468,
                timeout_secs: 5,
                max_concurrency: 4,
                allow_upload: true,
                allow_overwrite: true,
            },
            ftp,
            ..NetworkToolsSettings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert!(decoded.ftp.verify_password("fixture-password"));
    }

    #[test]
    fn stored_passwords_are_salted_digests_and_never_the_plaintext() {
        let mut first = FtpSettings {
            username: "nyaterm".into(),
            ..FtpSettings::default()
        };
        first.set_password("same-password");
        let mut second = FtpSettings {
            username: "nyaterm".into(),
            ..FtpSettings::default()
        };
        second.set_password("same-password");

        assert!(!first.password_hash.contains("same-password"));
        assert!(!first.password_salt.is_empty());
        assert_ne!(first.password_hash, second.password_hash);
        assert!(first.verify_password("same-password"));
        assert!(!first.verify_password("other-password"));
        assert!(!first.verify_password(""));

        first.set_password("");
        assert!(first.password_hash.is_empty());
        assert!(first.password_salt.is_empty());
        assert!(!first.verify_password("same-password"));
    }

    #[test]
    fn ftp_legacy_digest_survives_load_and_upgrades_on_password_change() {
        use sha2::{Digest, Sha256};
        let salt = [8u8; 16];
        let digest = Sha256::new()
            .chain_update(salt)
            .chain_update(b"fixture")
            .finalize();
        let mut settings: FtpSettings = serde_json::from_value(serde_json::json!({
            "username":"test", "allow_anonymous":false, "password_hash":hex::encode(digest),
            "password_salt":hex::encode(salt), "bind_address":"0.0.0.0"
        }))
        .unwrap();
        assert!(settings.verify_password("fixture"));
        assert!(!settings.verify_password("different"));
        assert_eq!(settings.effective_bind_address(), "0.0.0.0");
        settings.set_password("replacement");
        assert!(settings.password_hash.starts_with("argon2id-v1:"));
        assert!(settings.verify_password("replacement"));
        let debug = format!("{settings:?}");
        assert!(!debug.contains(&settings.password_hash));
        assert!(!debug.contains(&settings.password_salt));
        settings.password_salt.clear();
        assert!(settings.validate().is_err());
        assert!(!settings.verify_password("replacement"));
        settings.password_hash = "unknown-v2:invalid".into();
        assert!(!settings.verify_password("replacement"));
    }

    #[test]
    fn ftp_login_requires_an_available_method() {
        let anonymous = FtpSettings::default();
        anonymous.validate().unwrap();

        let mut closed = FtpSettings {
            allow_anonymous: false,
            ..FtpSettings::default()
        };
        assert_eq!(
            closed.validate(),
            Err(NetworkToolsSettingsError::NoLoginMethod)
        );

        closed.username = "nyaterm".into();
        assert_eq!(
            closed.validate(),
            Err(NetworkToolsSettingsError::IncompleteLogin)
        );

        closed.set_password("fixture-password");
        closed.validate().unwrap();
        assert!(closed.credentials_configured());
        assert!(closed.login_available());
    }

    #[test]
    fn ftp_limits_are_validated() {
        let mut settings = FtpSettings {
            io_timeout_secs: 0,
            ..FtpSettings::default()
        };
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTimeout)
        );

        settings.io_timeout_secs = 30;
        settings.idle_timeout_secs = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidIdleTimeout)
        );

        settings.idle_timeout_secs = DEFAULT_FTP_IDLE_TIMEOUT_SECS;
        settings.max_connections = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidMaxConcurrency)
        );

        settings.max_connections = 8;
        settings.passive_port_min = 50100;
        settings.passive_port_max = 50000;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidPassivePorts)
        );

        settings.passive_port_max = 50100;
        settings.validate().unwrap();
        assert_eq!(settings.passive_port_range(), Some((50100, 50100)));

        settings.passive_port_min = 0;
        settings.passive_port_max = 0;
        assert_eq!(settings.passive_port_range(), None);
    }

    #[test]
    fn ssh_defaults_answer_on_loopback_with_sftp_only() {
        let settings = SshSettings::default();
        assert_eq!(settings.bind_address, "127.0.0.1");
        assert_eq!(settings.port, 22);
        assert_eq!(settings.port, DEFAULT_SSH_PORT);
        assert!(settings.root_dir.is_empty());
        assert!(settings.username.is_empty());
        assert!(!settings.allow_shell);
        assert!(settings.allow_sftp);
        assert!(!settings.allow_upload);
        assert!(!settings.allow_overwrite);
        assert_eq!(settings.max_connections, DEFAULT_SSH_MAX_CONNECTIONS);
        assert_eq!(settings.effective_term(), "xterm-256color");
        assert!(!settings.login_available());
        // Inert defaults must stay valid so older documents still load.
        settings.validate().unwrap();
    }

    #[test]
    fn a_document_written_before_ssh_existed_loads_inert_ssh_defaults() {
        let settings: NetworkToolsSettings = serde_json::from_str(
            r#"{"tftp":{"port":1069},"ftp":{"port":2121},"http":{"port":8088}}"#,
        )
        .unwrap();
        assert_eq!(settings.ssh, SshSettings::default());
        settings.validate().expect("legacy documents stay valid");
    }

    #[test]
    fn ssh_round_trip_keeps_explicit_values_and_hashes_passwords() {
        let mut ssh = SshSettings {
            bind_address: "0.0.0.0".into(),
            port: 2222,
            root_dir: "/srv/files".into(),
            username: "nyaterm".into(),
            authorized_keys_path: "/home/nyaterm/.ssh/authorized_keys".into(),
            allow_shell: true,
            allow_sftp: true,
            allow_upload: true,
            allow_overwrite: true,
            shell_program: "/bin/zsh".into(),
            max_connections: 2,
            keepalive_interval_secs: 15,
            max_auth_attempts: 5,
            host_key_path: "/tmp/ssh_host_ed25519".into(),
            ..SshSettings::default()
        };
        ssh.set_password("fixture-password");
        assert!(!ssh.password_hash.contains("fixture-password"));
        assert!(ssh.verify_password("fixture-password"));
        assert!(!ssh.verify_password("wrong"));
        ssh.validate().unwrap();

        let settings = NetworkToolsSettings {
            ssh,
            ..NetworkToolsSettings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert!(decoded.ssh.verify_password("fixture-password"));
        assert_eq!(decoded.ssh.max_auth_attempts, 5);
        let debug = format!("{:?}", decoded.ssh);
        assert!(!debug.contains("fixture-password"));
        assert!(!debug.contains(&decoded.ssh.password_hash));
    }

    #[test]
    fn ssh_login_and_limits_are_validated() {
        let mut settings = SshSettings::default();
        settings.validate().unwrap();

        settings.username = "nyaterm".into();
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::SshIncompleteLogin)
        );
        settings.set_password("fixture-password");
        settings.validate().unwrap();
        assert!(settings.login_available());

        settings.allow_sftp = false;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::SshNoSubsystem)
        );
        settings.allow_sftp = true;

        settings.max_connections = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidSshMaxConnections)
        );
        settings.max_connections = SSH_MAX_CONNECTIONS_LIMIT + 1;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidSshMaxConnections)
        );
        settings.max_connections = DEFAULT_SSH_MAX_CONNECTIONS;

        settings.max_auth_attempts = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidSshAuthAttempts)
        );
        settings.max_auth_attempts = DEFAULT_SSH_MAX_AUTH_ATTEMPTS;

        settings.keepalive_interval_secs = SSH_KEEPALIVE_INTERVAL_LIMIT_SECS + 1;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidSshKeepalive)
        );

        settings.keepalive_interval_secs = 0;
        settings.bind_address = "not-an-ip".into();
        assert!(matches!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidBindAddress(_))
        ));
    }

    #[test]
    fn telnet_defaults_answer_on_loopback_without_a_login() {
        let settings = TelnetSettings::default();
        assert_eq!(settings.bind_address, "127.0.0.1");
        assert_eq!(settings.port, 23);
        assert_eq!(settings.port, DEFAULT_TELNET_PORT);
        assert!(settings.username.is_empty());
        assert!(!settings.allow_anonymous);
        assert!(!settings.login_available());
        assert_eq!(settings.max_connections, DEFAULT_TELNET_MAX_CONNECTIONS);
        assert_eq!(settings.effective_term(), "xterm-256color");
        // Inert defaults must stay valid so older documents still load.
        settings.validate().unwrap();
    }

    #[test]
    fn a_document_written_before_telnet_existed_loads_inert_telnet_defaults() {
        let settings: NetworkToolsSettings = serde_json::from_str(
            r#"{"tftp":{"port":1069},"ftp":{"port":2121},"http":{"port":8088},"ssh":{"port":2222}}"#,
        )
        .unwrap();
        assert_eq!(settings.telnet, TelnetSettings::default());
        settings.validate().expect("legacy documents stay valid");
    }

    #[test]
    fn telnet_round_trip_keeps_explicit_values_and_hashes_passwords() {
        let mut telnet = TelnetSettings {
            bind_address: "127.0.0.1".into(),
            port: 2323,
            working_dir: "/srv/shell".into(),
            username: "nyaterm".into(),
            shell_program: "/bin/zsh".into(),
            max_connections: 2,
            keepalive_interval_secs: 15,
            max_auth_attempts: 5,
            ..TelnetSettings::default()
        };
        telnet.set_password("fixture-password");
        assert!(!telnet.password_hash.contains("fixture-password"));
        assert!(telnet.verify_password("fixture-password"));
        assert!(!telnet.verify_password("wrong"));
        telnet.validate().unwrap();

        let settings = NetworkToolsSettings {
            telnet,
            ..NetworkToolsSettings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert!(decoded.telnet.verify_password("fixture-password"));
        let debug = format!("{:?}", decoded.telnet);
        assert!(!debug.contains("fixture-password"));
        assert!(!debug.contains(&decoded.telnet.password_hash));
    }

    #[test]
    fn telnet_login_and_limits_are_validated() {
        let mut settings = TelnetSettings::default();
        settings.validate().unwrap();

        settings.username = "nyaterm".into();
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::TelnetIncompleteLogin)
        );
        settings.set_password("fixture-password");
        settings.validate().unwrap();
        assert!(settings.login_available());

        settings.max_connections = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTelnetMaxConnections)
        );
        settings.max_connections = TELNET_MAX_CONNECTIONS_LIMIT + 1;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTelnetMaxConnections)
        );
        settings.max_connections = DEFAULT_TELNET_MAX_CONNECTIONS;

        settings.max_auth_attempts = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTelnetAuthAttempts)
        );
        settings.max_auth_attempts = DEFAULT_TELNET_MAX_AUTH_ATTEMPTS;

        settings.keepalive_interval_secs = TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS + 1;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTelnetKeepalive)
        );
        settings.keepalive_interval_secs = 0;

        settings.idle_timeout_secs = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidIdleTimeout)
        );
        settings.idle_timeout_secs = 600;

        settings.bind_address = "not-an-ip".into();
        assert!(matches!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidBindAddress(_))
        ));
    }

    #[test]
    fn anonymous_telnet_access_is_confined_to_loopback() {
        let mut settings = TelnetSettings {
            allow_anonymous: true,
            ..TelnetSettings::default()
        };
        settings.validate().unwrap();

        settings.bind_address = "0.0.0.0".into();
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::TelnetAnonymousRequiresLoopback)
        );
    }

    #[test]
    fn empty_bind_address_falls_back_to_the_default_interface() {
        let settings = TftpSettings {
            bind_address: "  ".into(),
            ..TftpSettings::default()
        };
        assert_eq!(settings.effective_bind_address(), "0.0.0.0");
        settings.validate().unwrap();

        let ftp = FtpSettings {
            bind_address: "  ".into(),
            ..FtpSettings::default()
        };
        assert_eq!(ftp.effective_bind_address(), "127.0.0.1");
        ftp.validate().unwrap();
    }

    #[test]
    fn invalid_values_are_rejected() {
        let mut settings = TftpSettings {
            port: 0,
            ..TftpSettings::default()
        };
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidPort)
        );

        settings.port = 69;
        settings.block_size = 4;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidBlockSize)
        );

        settings.block_size = 512;
        settings.timeout_secs = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidTimeout)
        );

        settings.timeout_secs = 3;
        settings.max_concurrency = 0;
        assert_eq!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidMaxConcurrency)
        );

        settings.max_concurrency = 8;
        settings.bind_address = "not-an-ip".into();
        assert!(matches!(
            settings.validate(),
            Err(NetworkToolsSettingsError::InvalidBindAddress(_))
        ));
    }

    #[test]
    fn ntp_defaults_answer_on_loopback_from_the_local_clock() {
        let settings = NetworkToolsSettings::default();
        assert_eq!(settings.ntp.bind_address, "127.0.0.1");
        assert_eq!(settings.ntp.port, 123);
        assert_eq!(settings.ntp.sync_mode, NtpSyncMode::Local);
        assert!(settings.ntp.upstreams.is_empty());
        assert_eq!(settings.ntp.stratum, DEFAULT_NTP_STRATUM);
        assert_eq!(settings.ntp.reference_id, DEFAULT_NTP_REFERENCE_ID);
        assert_eq!(settings.ntp.reference_id_bytes(), *b"LOCL");
        assert_eq!(settings.ntp.unsynchronized, NtpUnsynchronized::Answer);
        settings.validate().expect("defaults are valid");
    }

    #[test]
    fn a_document_written_before_ntp_existed_loads_inert_ntp_defaults() {
        let settings: NetworkToolsSettings =
            serde_json::from_str(r#"{"tftp":{"port":1069},"telnet":{"port":2323}}"#).unwrap();
        assert_eq!(settings.ntp, NtpSettings::default());
        assert!(!settings.ntp.uses_upstream());
        settings.validate().expect("legacy documents stay valid");
    }

    #[test]
    fn ntp_round_trip_keeps_explicit_values_and_upstreams() {
        let settings = NetworkToolsSettings {
            ntp: NtpSettings {
                sync_mode: NtpSyncMode::Upstream,
                upstreams: vec!["pool.ntp.org".into(), "[::1]:123".into()],
                unsynchronized: NtpUnsynchronized::Drop,
                stratum: 5,
                ..NtpSettings::default()
            },
            ..NetworkToolsSettings::default()
        };
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: NetworkToolsSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert_eq!(decoded.ntp.upstream_entries().unwrap().len(), 2);
        decoded.validate().unwrap();
    }

    #[test]
    fn ntp_limits_and_reference_id_are_validated() {
        let mut ntp = NtpSettings {
            stratum: 0,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpStratum)
        );
        ntp.stratum = 16;
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpStratum)
        );

        let ntp = NtpSettings {
            precision_exponent: 1,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpPrecision)
        );

        let mut ntp = NtpSettings {
            reference_id: "LOCAL".into(),
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpReferenceId)
        );
        ntp.reference_id = "LO\nC".into();
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpReferenceId)
        );

        let ntp = NtpSettings {
            burst: 0,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpRateLimit)
        );

        let ntp = NtpSettings {
            max_root_distance_ms: 0,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpRootDistance)
        );

        let ntp = NtpSettings {
            max_offset_ms: 0,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpMaxOffset)
        );

        let ntp = NtpSettings {
            max_dispersion_ms: 0,
            ..Default::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpDispersion)
        );
    }

    #[test]
    fn ntp_upstreams_are_required_and_self_loops_are_refused() {
        let mut ntp = NtpSettings {
            sync_mode: NtpSyncMode::Upstream,
            ..NtpSettings::default()
        };
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::NtpUpstreamsRequired)
        );

        ntp.upstreams = vec!["   ".into()];
        assert!(matches!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpUpstream(_))
        ));

        ntp.upstreams = vec!["127.0.0.1:123".into()];
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::NtpUpstreamSelfLoop)
        );

        ntp.upstreams = vec!["127.0.0.1:1123".into()];
        ntp.validate().expect("a different port is not a loop");

        ntp.upstream_timeout_ms = NTP_UPSTREAM_TIMEOUT_MAX_MS + 1;
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpUpstreamTimeout)
        );
        ntp.upstream_timeout_ms = 1000;

        ntp.upstream_min_poll_secs = 8;
        assert_eq!(
            ntp.validate(),
            Err(NetworkToolsSettingsError::InvalidNtpUpstreamPoll)
        );
    }

    #[test]
    fn reference_id_is_normalised_to_four_printable_bytes() {
        let mut ntp = NtpSettings {
            reference_id: "L".into(),
            ..Default::default()
        };
        assert_eq!(ntp.reference_id_bytes(), *b"L   ");
        ntp.reference_id = "GPS ".into();
        assert_eq!(ntp.reference_id_bytes(), *b"GPS ");
        ntp.reference_id = String::new();
        assert_eq!(ntp.reference_id_bytes(), *b"    ");
    }
}
