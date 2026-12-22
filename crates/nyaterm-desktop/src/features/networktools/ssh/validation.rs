//! SSH field rules.
//!
//! Pure checks only: the directory probe and the stored password digest are
//! passed in because they are IO and state, not derived values. Login is
//! optional in the saved settings (so older documents stay valid), but the form
//! refuses to save a listener that nobody could authenticate against.

use nyaterm_core::models::networktools::{
    SSH_KEEPALIVE_INTERVAL_LIMIT_SECS, SSH_MAX_AUTH_ATTEMPTS_LIMIT, SSH_MAX_CONNECTIONS_LIMIT,
};
use rust_i18n::t;

/// Per-field validation messages. `None` means the field is valid.
#[derive(Default, Clone)]
pub(in crate::features) struct SshFieldErrors {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub root: Option<String>,
    pub io_timeout: Option<String>,
    pub idle_timeout: Option<String>,
    pub connections: Option<String>,
    pub keepalive: Option<String>,
    pub auth_attempts: Option<String>,
    pub login: Option<String>,
    pub capability: Option<String>,
}

impl SshFieldErrors {
    pub(in crate::features) fn any(&self) -> bool {
        self.bind.is_some()
            || self.port.is_some()
            || self.root.is_some()
            || self.io_timeout.is_some()
            || self.idle_timeout.is_some()
            || self.connections.is_some()
            || self.keepalive.is_some()
            || self.auth_attempts.is_some()
            || self.login.is_some()
            || self.capability.is_some()
    }
}

/// Validate the SSH form's current values.
///
/// `password_configured` is true when a digest is already stored or a new
/// password was typed. An empty `authorized_keys` file path means key login is
/// unavailable, which is fine as long as a password account exists.
#[allow(clippy::too_many_arguments)]
pub(in crate::features) fn field_errors(
    bind: &str,
    port: &str,
    root: &str,
    username: &str,
    password_configured: bool,
    authorized_keys: &str,
    allow_shell: bool,
    allow_sftp: bool,
    io_timeout: &str,
    idle_timeout: &str,
    connections: &str,
    keepalive: &str,
    auth_attempts: &str,
    root_probe: Option<bool>,
) -> SshFieldErrors {
    let mut errors = SshFieldErrors::default();
    let bind = bind.trim();
    if !bind.is_empty() && bind.parse::<std::net::IpAddr>().is_err() {
        errors.bind = Some(t!("networktools.common.error.bind").to_string());
    }
    if !matches!(port.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.port = Some(t!("networktools.common.error.port").to_string());
    }
    if allow_sftp && root.trim().is_empty() {
        errors.root = Some(t!("networktools.ssh.error.rootDirRequired").to_string());
    } else if root_probe == Some(false) && !root.trim().is_empty() {
        errors.root = Some(t!("networktools.common.error.rootDirUnreadable").to_string());
    }
    if !matches!(io_timeout.trim().parse::<u8>(), Ok(value) if value != 0) {
        errors.io_timeout = Some(t!("networktools.ssh.error.timeout").to_string());
    }
    if !matches!(idle_timeout.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.idle_timeout = Some(t!("networktools.ssh.error.idleTimeout").to_string());
    }
    if !matches!(
        connections.trim().parse::<u16>(),
        Ok(value) if (1..=SSH_MAX_CONNECTIONS_LIMIT).contains(&value)
    ) {
        errors.connections = Some(
            t!(
                "networktools.ssh.error.maxConnections",
                max = SSH_MAX_CONNECTIONS_LIMIT
            )
            .to_string(),
        );
    }
    if !matches!(
        keepalive.trim().parse::<u16>(),
        Ok(value) if value <= SSH_KEEPALIVE_INTERVAL_LIMIT_SECS
    ) {
        errors.keepalive = Some(t!("networktools.ssh.error.keepalive").to_string());
    }
    if !matches!(
        auth_attempts.trim().parse::<u8>(),
        Ok(value) if (1..=SSH_MAX_AUTH_ATTEMPTS_LIMIT).contains(&value)
    ) {
        errors.auth_attempts = Some(t!("networktools.ssh.error.authAttempts").to_string());
    }
    let named_login = !username.trim().is_empty();
    // Key login still needs the account name: the handler only accepts the key
    // reference for the configured user. Either a password or a key file makes
    // the account usable; neither makes the form unsavable.
    if !named_login || (!password_configured && authorized_keys.trim().is_empty()) {
        errors.login = Some(t!("networktools.ssh.error.login").to_string());
    }
    if !allow_shell && !allow_sftp {
        errors.capability = Some(t!("networktools.ssh.error.capability").to_string());
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::field_errors;

    /// Translation lookups recurse until the catalog is loaded, so every test
    /// that reaches an error message initializes it first.
    fn preload() {
        nyaterm_i18n::preload().expect("catalog");
    }

    #[test]
    fn a_password_account_with_sftp_is_valid() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "22",
            "/srv/files",
            "nyaterm",
            true,
            "",
            false,
            true,
            "30",
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(!errors.any());
    }

    #[test]
    fn a_keys_only_listener_is_valid_without_a_password() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "22",
            "",
            "nyaterm",
            false,
            "/home/nyaterm/.ssh/authorized_keys",
            true,
            false,
            "30",
            "600",
            "4",
            "0",
            "3",
            None,
        );
        assert!(!errors.any());
    }

    #[test]
    fn a_half_configured_login_is_reported() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "22",
            "/srv/files",
            "nyaterm",
            false,
            "",
            false,
            true,
            "30",
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(errors.login.is_some());
    }

    #[test]
    fn sftp_needs_a_directory_and_a_capability() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "22",
            "",
            "nyaterm",
            true,
            "",
            false,
            true,
            "30",
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(errors.root.is_some());

        let errors = field_errors(
            "127.0.0.1",
            "22",
            "/srv",
            "nyaterm",
            true,
            "",
            false,
            false,
            "30",
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(errors.capability.is_some());
    }

    #[test]
    fn numeric_fields_reject_impossible_values() {
        preload();
        let errors = field_errors(
            "0.0.0.0", "0", "/srv", "nyaterm", true, "", false, true, "0", "0", "0", "4000", "0",
            None,
        );
        assert!(errors.port.is_some());
        assert!(errors.io_timeout.is_some());
        assert!(errors.idle_timeout.is_some());
        assert!(errors.connections.is_some());
        assert!(errors.keepalive.is_some());
        assert!(errors.auth_attempts.is_some());
    }
}
