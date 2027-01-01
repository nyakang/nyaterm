//! Remote desktop retry and credential policy. The caller owns scheduling and prompts.

use crate::{RdpErrorKind, VncSecurityMode, VncSessionConfig};
use std::time::Duration;

/// Only a connection that was lost may be retried automatically.
///
/// A session the server ended -- most often because another connection took it over --
/// ends its replacement for the same reason, so two NyaTerm clients chasing each other
/// never settles and neither side gets a usable desktop. Those arrive as
/// [`RdpErrorKind::Session`] and wait for the view's manual retry instead.
pub fn rdp_error_is_retryable(kind: RdpErrorKind) -> bool {
    matches!(
        kind,
        RdpErrorKind::Timeout
            | RdpErrorKind::ConnectionRefused
            | RdpErrorKind::Tls
            | RdpErrorKind::Transport
    )
}

/// Whether a retry has to ask for a VNC password before it can start.
///
/// `auto` without a password is a working configuration, not a missing one: the
/// helper lets the server select the `None` security type, which is exactly how a
/// passwordless first connection succeeds. Only an explicit `vnc-auth` connection
/// needs a password up front; an `auto` connection asks for one when the server's
/// security selection actually demands credentials, which the helper reports as a
/// fatal authentication error with `password_required` set.
pub fn vnc_retry_requires_password(config: &VncSessionConfig) -> bool {
    config.password.is_none() && config.security.mode == VncSecurityMode::VncAuth
}

/// Whether prompting for a password can resolve a VNC authentication failure.
///
/// `none` is excluded: a password could never satisfy that policy. A session that
/// already holds a password is also excluded, so a rejected password reports the
/// failure instead of asking for the same credential again.
pub fn vnc_auth_failure_accepts_password_prompt(config: &VncSessionConfig) -> bool {
    config.password.is_none() && config.security.mode != VncSecurityMode::None
}

pub fn rdp_reconnect_delay(attempt: u32, jitter_ms: u64) -> Duration {
    const BACKOFF_SECONDS: [u64; 6] = [1, 2, 4, 8, 15, 30];
    let index = attempt.saturating_sub(1) as usize;
    Duration::from_secs(BACKOFF_SECONDS[index.min(BACKOFF_SECONDS.len() - 1)])
        + Duration::from_millis(jitter_ms.min(249))
}

#[cfg(test)]
mod tests {
    use super::{
        rdp_error_is_retryable, rdp_reconnect_delay, vnc_auth_failure_accepts_password_prompt,
        vnc_retry_requires_password,
    };
    use crate::{RdpErrorKind, VncSecurityConfig, VncSecurityMode, VncSessionConfig};
    use std::time::Duration;

    #[test]
    fn vnc_password_prompts_follow_the_security_policy() {
        let config = |mode, password: Option<&str>| VncSessionConfig {
            username: String::new(),
            relay: None,
            name: "VNC".into(),
            host: "127.0.0.1".into(),
            port: 5900,
            password: password.map(|password| password.to_string().into()),
            security: VncSecurityConfig { mode },
            display: Default::default(),
            clipboard: Default::default(),
            reconnect: Default::default(),
            shared: true,
            view_only: false,
        };

        // Only an explicit `vnc-auth` connection needs a password before it starts.
        assert!(vnc_retry_requires_password(&config(
            VncSecurityMode::VncAuth,
            None
        )));
        assert!(!vnc_retry_requires_password(&config(
            VncSecurityMode::VncAuth,
            Some("secret")
        )));
        assert!(!vnc_retry_requires_password(&config(
            VncSecurityMode::Auto,
            None
        )));
        assert!(!vnc_retry_requires_password(&config(
            VncSecurityMode::None,
            None
        )));

        // A server-reported authentication failure is only worth a prompt where a
        // password could change the outcome.
        assert!(vnc_auth_failure_accepts_password_prompt(&config(
            VncSecurityMode::Auto,
            None
        )));
        assert!(vnc_auth_failure_accepts_password_prompt(&config(
            VncSecurityMode::VncAuth,
            None
        )));
        assert!(!vnc_auth_failure_accepts_password_prompt(&config(
            VncSecurityMode::Auto,
            Some("secret")
        )));
        assert!(!vnc_auth_failure_accepts_password_prompt(&config(
            VncSecurityMode::None,
            None
        )));
    }

    #[test]
    fn reconnect_classification_only_accepts_transient_failures() {
        for kind in [
            RdpErrorKind::Timeout,
            RdpErrorKind::ConnectionRefused,
            RdpErrorKind::Tls,
            RdpErrorKind::Transport,
        ] {
            assert!(rdp_error_is_retryable(kind), "{kind:?}");
        }
        for kind in [
            // The server ended the session and said why, or the session broke in a way that
            // is not a lost connection. Retrying restarts the same decision.
            RdpErrorKind::Session,
            RdpErrorKind::Authentication,
            RdpErrorKind::CertificateRejected,
            RdpErrorKind::Negotiation,
            RdpErrorKind::Clipboard,
            RdpErrorKind::HelperMissing,
            RdpErrorKind::HelperCrashed,
            RdpErrorKind::Ipc,
            RdpErrorKind::Protocol,
            RdpErrorKind::Unsupported,
            RdpErrorKind::ResourceExhausted,
        ] {
            assert!(!rdp_error_is_retryable(kind), "{kind:?}");
        }
    }

    #[test]
    fn reconnect_backoff_caps_and_bounds_jitter() {
        let expected = [1, 2, 4, 8, 15, 30, 30];
        for (index, seconds) in expected.into_iter().enumerate() {
            assert_eq!(
                rdp_reconnect_delay(index as u32 + 1, 0),
                Duration::from_secs(seconds)
            );
        }
        assert_eq!(rdp_reconnect_delay(1, 999), Duration::from_millis(1_249));
    }

    #[test]
    fn reconnect_delay_saturates_at_both_attempt_boundaries() {
        assert_eq!(rdp_reconnect_delay(0, 0), Duration::from_secs(1));
        assert_eq!(
            rdp_reconnect_delay(u32::MAX, u64::MAX),
            Duration::from_millis(30249)
        );
    }
}
