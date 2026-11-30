//! Results shared by helper-backed connection tests. Trust remains caller-owned.

use std::time::Instant;

use crate::protocol::{RdpError, VncError};

#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    #[error("connection test cancelled")]
    Cancelled,
    #[error("connection test timed out")]
    TimedOut,
    #[error("server identity needs confirmation through a regular connection")]
    TrustRequired,
    #[error("server identity was rejected")]
    TrustRejected,
    #[error("could not read server trust records")]
    TrustUnavailable,
    #[error(transparent)]
    Rdp(#[from] RdpError),
    #[error(transparent)]
    Vnc(#[from] VncError),
}

pub(crate) fn check_attempt(
    deadline: Instant,
    is_cancelled: &impl Fn() -> bool,
) -> Result<(), ProbeError> {
    if is_cancelled() {
        Err(ProbeError::Cancelled)
    } else if Instant::now() >= deadline {
        Err(ProbeError::TimedOut)
    } else {
        Ok(())
    }
}

/// A blocking trust lookup cannot authorize a request that expired while it ran.
/// Keeping the target and pending checks here gives RDP and VNC the same boundary.
pub(crate) fn verify_trust(
    target: (&str, u16),
    presented: (&str, u16),
    deadline: Instant,
    is_cancelled: &impl Fn() -> bool,
    is_pending: impl Fn() -> bool,
    verify: impl FnOnce() -> Result<(), ProbeError>,
) -> Result<(), ProbeError> {
    check_attempt(deadline, is_cancelled)?;
    if target != presented || !is_pending() {
        return Err(ProbeError::TrustRejected);
    }
    verify()?;
    check_attempt(deadline, is_cancelled)?;
    if !is_pending() {
        return Err(ProbeError::TrustRejected);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ProbeError, verify_trust};
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    #[test]
    fn trust_lookup_cannot_approve_another_target_or_an_expired_request() {
        let deadline = Instant::now() + Duration::from_secs(5);
        for (target, presented, pending) in [
            (("a", 3389), ("b", 3389), true),
            (("a", 3389), ("a", 3390), true),
            (("a", 3389), ("a", 3389), false),
        ] {
            let result = verify_trust(
                target,
                presented,
                deadline,
                &|| false,
                || pending,
                || panic!("invalid request must not reach storage"),
            );
            assert!(matches!(result, Err(ProbeError::TrustRejected)));
        }
        let pending = Cell::new(true);
        let result = verify_trust(
            ("a", 3389),
            ("a", 3389),
            deadline,
            &|| false,
            || pending.get(),
            || {
                pending.set(false);
                Ok(())
            },
        );
        assert!(matches!(result, Err(ProbeError::TrustRejected)));
    }

    #[test]
    fn cancellation_during_trust_lookup_revokes_acceptance() {
        let cancelled = Cell::new(false);
        let result = verify_trust(
            ("a", 5900),
            ("a", 5900),
            Instant::now() + Duration::from_secs(5),
            &|| cancelled.get(),
            || true,
            || {
                cancelled.set(true);
                Ok(())
            },
        );
        assert!(matches!(result, Err(ProbeError::Cancelled)));
    }

    #[test]
    fn expired_deadline_does_not_start_a_trust_lookup() {
        let result = verify_trust(
            ("a", 5900),
            ("a", 5900),
            Instant::now(),
            &|| false,
            || true,
            || panic!("expired"),
        );
        assert!(matches!(result, Err(ProbeError::TimedOut)));
    }
}
