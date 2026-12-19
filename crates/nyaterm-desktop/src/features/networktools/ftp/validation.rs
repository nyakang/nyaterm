//! FTP field rules.
//!
//! Pure checks only: the directory probe and the stored password digest are
//! passed in because they are IO and state, not derived values.

use nyaterm_core::models::networktools::FTP_MAX_CONNECTIONS_LIMIT;
use rust_i18n::t;

/// Per-field validation messages. `None` means the field is valid.
#[derive(Default, Clone)]
pub(in crate::features) struct FtpFieldErrors {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub root: Option<String>,
    pub io_timeout: Option<String>,
    pub idle_timeout: Option<String>,
    pub connections: Option<String>,
    pub passive: Option<String>,
    pub login: Option<String>,
}

impl FtpFieldErrors {
    pub(in crate::features) fn any(&self) -> bool {
        self.bind.is_some()
            || self.port.is_some()
            || self.root.is_some()
            || self.io_timeout.is_some()
            || self.idle_timeout.is_some()
            || self.connections.is_some()
            || self.passive.is_some()
            || self.login.is_some()
    }
}

/// Validate the FTP form's current values.
///
/// `password_configured` is true when a digest is already stored or a new
/// password was typed, so an untouched password field does not look like a
/// missing credential.
#[allow(clippy::too_many_arguments)]
pub(in crate::features) fn field_errors(
    bind: &str,
    port: &str,
    root: &str,
    username: &str,
    password_configured: bool,
    allow_anonymous: bool,
    io_timeout: &str,
    idle_timeout: &str,
    connections: &str,
    passive_min: &str,
    passive_max: &str,
    root_probe: Option<bool>,
) -> FtpFieldErrors {
    let mut errors = FtpFieldErrors::default();
    let bind = bind.trim();
    if !bind.is_empty() && bind.parse::<std::net::IpAddr>().is_err() {
        errors.bind = Some(t!("networktools.common.error.bind").to_string());
    }
    if !matches!(port.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.port = Some(t!("networktools.common.error.port").to_string());
    }
    if root.trim().is_empty() {
        errors.root = Some(t!("networktools.common.error.rootDirRequired").to_string());
    } else if root_probe == Some(false) {
        errors.root = Some(t!("networktools.common.error.rootDirUnreadable").to_string());
    }
    if !matches!(io_timeout.trim().parse::<u8>(), Ok(value) if value != 0) {
        errors.io_timeout = Some(t!("networktools.ftp.error.timeout").to_string());
    }
    if !matches!(idle_timeout.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.idle_timeout = Some(t!("networktools.ftp.error.idleTimeout").to_string());
    }
    if !matches!(
        connections.trim().parse::<u16>(),
        Ok(value) if (1..=FTP_MAX_CONNECTIONS_LIMIT).contains(&value)
    ) {
        errors.connections = Some(
            t!(
                "networktools.ftp.error.maxConnections",
                max = FTP_MAX_CONNECTIONS_LIMIT
            )
            .to_string(),
        );
    }
    if !matches!((passive_min.trim().parse::<u16>(), passive_max.trim().parse::<u16>()),
        (Ok(min), Ok(max)) if (min == 0 && max == 0) || (min > 0 && min <= max))
    {
        errors.passive = Some(t!("networktools.ftp.error.passiveRange").to_string());
    }
    if (username.trim().is_empty() && !allow_anonymous)
        || (!username.trim().is_empty() && !password_configured)
    {
        errors.login = Some(t!("networktools.ftp.error.login").to_string());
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

    fn valid() -> super::FtpFieldErrors {
        field_errors(
            "127.0.0.1",
            "2121",
            "/srv/ftp",
            "",
            false,
            true,
            "30",
            "300",
            "8",
            "0",
            "0",
            None,
        )
    }

    #[test]
    fn anonymous_defaults_are_valid() {
        preload();
        assert!(!valid().any());
    }

    #[test]
    fn named_login_needs_both_halves() {
        preload();
        let errors = field_errors(
            "0.0.0.0", "21", "/srv/ftp", "nyaterm", false, false, "30", "300", "8", "0", "0", None,
        );
        assert!(errors.login.is_some());

        let errors = field_errors(
            "0.0.0.0", "21", "/srv/ftp", "nyaterm", true, false, "30", "300", "8", "0", "0", None,
        );
        assert!(!errors.any());
    }

    #[test]
    fn numeric_fields_reject_impossible_values() {
        preload();
        let errors = field_errors(
            "0.0.0.0", "0", "/srv", "", false, true, "0", "0", "0", "0", "0", None,
        );
        assert!(errors.port.is_some());
        assert!(errors.io_timeout.is_some());
        assert!(errors.idle_timeout.is_some());
        assert!(errors.connections.is_some());

        let errors = field_errors(
            "0.0.0.0", "21", "/srv", "", false, true, "30", "300", "65", "0", "0", None,
        );
        assert!(errors.connections.is_some());
    }

    #[test]
    fn the_passive_range_must_be_ordered_but_may_stay_automatic() {
        preload();
        let automatic = field_errors(
            "0.0.0.0", "21", "/srv", "", false, true, "30", "300", "8", "0", "0", None,
        );
        assert!(automatic.passive.is_none());

        for (min, max) in [("0", "21"), ("abc", "0"), ("0", "65536"), ("10", "")] {
            let errors = field_errors(
                "127.0.0.1",
                "21",
                "/srv",
                "",
                false,
                true,
                "30",
                "300",
                "8",
                min,
                max,
                None,
            );
            assert!(errors.passive.is_some());
        }

        let inverted = field_errors(
            "0.0.0.0", "21", "/srv", "", false, true, "30", "300", "8", "50100", "50000", None,
        );
        assert!(inverted.passive.is_some());

        let ordered = field_errors(
            "0.0.0.0", "21", "/srv", "", false, true, "30", "300", "8", "50000", "50100", None,
        );
        assert!(ordered.passive.is_none());
    }

    #[test]
    fn an_unreadable_directory_is_reported() {
        preload();
        let errors = field_errors(
            "0.0.0.0",
            "21",
            "/missing",
            "",
            false,
            true,
            "30",
            "300",
            "8",
            "0",
            "0",
            Some(false),
        );
        assert!(errors.root.is_some());
    }
}
