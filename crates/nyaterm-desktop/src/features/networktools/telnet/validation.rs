//! Telnet field rules.
//!
//! Pure checks only: the working-directory probe and the stored password digest
//! are passed in because they are IO and state. The saved settings stay
//! permissive, but this form refuses a listener that nobody could log into.

use nyaterm_core::models::networktools::{
    TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS, TELNET_MAX_AUTH_ATTEMPTS_LIMIT,
    TELNET_MAX_CONNECTIONS_LIMIT,
};
use rust_i18n::t;

/// Per-field validation messages. `None` means the field is valid.
#[derive(Default, Clone)]
pub(in crate::features) struct TelnetFieldErrors {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub working_dir: Option<String>,
    pub idle_timeout: Option<String>,
    pub connections: Option<String>,
    pub keepalive: Option<String>,
    pub auth_attempts: Option<String>,
    pub login: Option<String>,
}

impl TelnetFieldErrors {
    pub(in crate::features) fn any(&self) -> bool {
        self.bind.is_some()
            || self.port.is_some()
            || self.working_dir.is_some()
            || self.idle_timeout.is_some()
            || self.connections.is_some()
            || self.keepalive.is_some()
            || self.auth_attempts.is_some()
            || self.login.is_some()
    }
}

/// Validate the Telnet form's current values.
///
/// `password_configured` is true when a digest is already stored or a new
/// password was typed. Anonymous access is only offered on loopback, because
/// Telnet is sent in the clear.
#[allow(clippy::too_many_arguments)]
pub(in crate::features) fn field_errors(
    bind: &str,
    port: &str,
    working_dir: &str,
    username: &str,
    password_configured: bool,
    allow_anonymous: bool,
    idle_timeout: &str,
    connections: &str,
    keepalive: &str,
    auth_attempts: &str,
    working_dir_probe: Option<bool>,
) -> TelnetFieldErrors {
    let mut errors = TelnetFieldErrors::default();
    let bind = bind.trim();
    let parsed_bind = bind.parse::<std::net::IpAddr>();
    if !bind.is_empty() && parsed_bind.is_err() {
        errors.bind = Some(t!("networktools.common.error.bind").to_string());
    }
    if !matches!(port.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.port = Some(t!("networktools.common.error.port").to_string());
    }
    if working_dir_probe == Some(false) && !working_dir.trim().is_empty() {
        errors.working_dir = Some(t!("networktools.common.error.rootDirUnreadable").to_string());
    }
    if !matches!(idle_timeout.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.idle_timeout = Some(t!("networktools.telnet.error.idleTimeout").to_string());
    }
    if !matches!(
        connections.trim().parse::<u16>(),
        Ok(value) if (1..=TELNET_MAX_CONNECTIONS_LIMIT).contains(&value)
    ) {
        errors.connections = Some(
            t!(
                "networktools.telnet.error.maxConnections",
                max = TELNET_MAX_CONNECTIONS_LIMIT
            )
            .to_string(),
        );
    }
    if !matches!(
        keepalive.trim().parse::<u16>(),
        Ok(value) if value <= TELNET_KEEPALIVE_INTERVAL_LIMIT_SECS
    ) {
        errors.keepalive = Some(t!("networktools.telnet.error.keepalive").to_string());
    }
    if !matches!(
        auth_attempts.trim().parse::<u8>(),
        Ok(value) if (1..=TELNET_MAX_AUTH_ATTEMPTS_LIMIT).contains(&value)
    ) {
        errors.auth_attempts = Some(t!("networktools.telnet.error.authAttempts").to_string());
    }
    let loopback = parsed_bind
        .as_ref()
        .is_ok_and(|address| address.is_loopback());
    if allow_anonymous {
        if !loopback {
            errors.login = Some(t!("networktools.telnet.error.anonymousLoopback").to_string());
        }
    } else if username.trim().is_empty() || !password_configured {
        errors.login = Some(t!("networktools.telnet.error.login").to_string());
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
    fn a_loopback_password_account_is_valid() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "23",
            "",
            "nyaterm",
            true,
            false,
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(!errors.any());
    }

    #[test]
    fn anonymous_access_needs_loopback() {
        preload();
        let errors = field_errors(
            "0.0.0.0", "23", "", "", false, true, "600", "4", "30", "3", None,
        );
        assert!(errors.login.is_some());

        let errors = field_errors(
            "127.0.0.1",
            "23",
            "",
            "",
            false,
            true,
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(!errors.any());
    }

    #[test]
    fn a_login_without_a_password_is_reported() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "23",
            "",
            "nyaterm",
            false,
            false,
            "600",
            "4",
            "30",
            "3",
            None,
        );
        assert!(errors.login.is_some());
    }

    #[test]
    fn numeric_fields_reject_impossible_values() {
        preload();
        let errors = field_errors(
            "0.0.0.0", "0", "", "nyaterm", true, false, "0", "0", "4000", "0", None,
        );
        assert!(errors.port.is_some());
        assert!(errors.idle_timeout.is_some());
        assert!(errors.connections.is_some());
        assert!(errors.keepalive.is_some());
        assert!(errors.auth_attempts.is_some());
    }

    #[test]
    fn an_unreadable_working_directory_is_reported() {
        preload();
        let errors = field_errors(
            "127.0.0.1",
            "23",
            "/missing",
            "nyaterm",
            true,
            false,
            "600",
            "4",
            "30",
            "3",
            Some(false),
        );
        assert!(errors.working_dir.is_some());
    }
}
