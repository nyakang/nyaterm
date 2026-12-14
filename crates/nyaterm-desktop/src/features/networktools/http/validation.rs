//! HTTP field rules.
//!
//! Pure checks only: the directory probe is passed in because it is IO.

use nyaterm_core::models::networktools::HTTP_MAX_CONNECTIONS_LIMIT;
use rust_i18n::t;

/// Per-field validation messages. `None` means the field is valid.
#[derive(Default, Clone)]
pub(in crate::features) struct HttpFieldErrors {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub root: Option<String>,
    pub io_timeout: Option<String>,
    pub idle_timeout: Option<String>,
    pub connections: Option<String>,
}

impl HttpFieldErrors {
    pub(in crate::features) fn any(&self) -> bool {
        self.bind.is_some()
            || self.port.is_some()
            || self.root.is_some()
            || self.io_timeout.is_some()
            || self.idle_timeout.is_some()
            || self.connections.is_some()
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::features) fn field_errors(
    bind: &str,
    port: &str,
    root: &str,
    io_timeout: &str,
    idle_timeout: &str,
    connections: &str,
    root_probe: Option<bool>,
) -> HttpFieldErrors {
    let mut errors = HttpFieldErrors::default();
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
        errors.io_timeout = Some(t!("networktools.http.error.timeout").to_string());
    }
    if !matches!(idle_timeout.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.idle_timeout = Some(t!("networktools.http.error.idleTimeout").to_string());
    }
    if !matches!(
        connections.trim().parse::<u16>(),
        Ok(value) if (1..=HTTP_MAX_CONNECTIONS_LIMIT).contains(&value)
    ) {
        errors.connections = Some(
            t!(
                "networktools.http.error.maxConnections",
                max = HTTP_MAX_CONNECTIONS_LIMIT
            )
            .to_string(),
        );
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::field_errors;

    /// The catalog backend is built on a worker with a large enough stack; on
    /// Windows a plain test thread overflows while rust-i18n initializes.
    fn preload() {
        nyaterm_i18n::preload().unwrap();
    }

    #[test]
    fn defaults_are_valid() {
        preload();
        assert!(!field_errors("0.0.0.0", "8080", "/srv/www", "30", "60", "16", None).any());
    }

    #[test]
    fn numeric_fields_reject_impossible_values() {
        preload();
        let errors = field_errors("0.0.0.0", "0", "/srv", "0", "0", "0", None);
        assert!(errors.port.is_some());
        assert!(errors.io_timeout.is_some());
        assert!(errors.idle_timeout.is_some());
        assert!(errors.connections.is_some());

        assert!(
            field_errors("0.0.0.0", "8080", "/srv", "30", "60", "65", None)
                .connections
                .is_some()
        );
    }

    #[test]
    fn an_unreadable_directory_is_reported() {
        preload();
        let errors = field_errors("0.0.0.0", "8080", "/missing", "30", "60", "16", Some(false));
        assert!(errors.root.is_some());
        assert!(
            field_errors("0.0.0.0", "8080", "", "30", "60", "16", None)
                .root
                .is_some()
        );
    }

    #[test]
    fn invalid_bind_addresses_are_rejected_but_blank_means_automatic() {
        preload();
        assert!(
            field_errors("not-an-ip", "8080", "/srv", "30", "60", "16", None)
                .bind
                .is_some()
        );
        assert!(!field_errors("", "8080", "/srv", "30", "60", "16", None).any());
    }
}
