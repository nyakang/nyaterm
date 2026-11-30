//! One-shot RDP authentication probe used by the connection editor's "test
//! connection" action.
//!
//! The full RDP client runs in the isolated `nyaterm-rdp-helper` process. This
//! probe reuses that helper through [`RdpSessionManager`], waits for the
//! authenticated session to come up, and then tears it down. It never creates a
//! tab and never persists a certificate.
//!
//! The caller checks certificates against its trust store. Approval is always
//! temporary; this probe never changes the configured certificate policy.

use std::time::{Duration, Instant};

use nyaterm_core::plugins::native::NativeLaunch;

use crate::probe::{ProbeError, check_attempt, verify_trust};
use crate::protocol::{
    RdpCertificateRequest, RdpCertificateResponse, RdpError, RdpErrorKind, RdpRuntimeEvent,
    RdpSessionConfig, RdpSessionState,
};
use crate::session::RdpSessionManager;

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Complete a helper-backed RDP connection using the configured security policy.
/// The callback runs on the calling worker and may only grant temporary trust.
pub fn probe_rdp_connection_with_launch(
    mut config: RdpSessionConfig,
    launch: Option<NativeLaunch>,
    timeout: Duration,
    is_cancelled: impl Fn() -> bool,
    mut verify_certificate: impl FnMut(&RdpCertificateRequest) -> Result<(), ProbeError>,
) -> Result<(), ProbeError> {
    let deadline = Instant::now() + timeout;
    check_attempt(deadline, &is_cancelled)?;
    let target = (config.host.clone(), config.port);
    // A test must surface the first failure instead of retrying until the
    // editor's overall timeout expires.
    config.reconnect.enabled = false;
    config.reconnect.max_attempts = 0;

    let manager = RdpSessionManager::new();
    let session_id = match launch {
        Some(launch) => {
            manager.create_session_with_launch(uuid::Uuid::new_v4().to_string(), config, launch)?
        }
        None => manager.create_session(config)?,
    };
    let mut outcome: Option<Result<(), ProbeError>> = None;

    loop {
        if let Err(error) = check_attempt(deadline, &is_cancelled) {
            outcome = Some(Err(error));
            break;
        }

        for event in manager.drain_batch(&session_id).control {
            match event {
                RdpRuntimeEvent::State { state, .. } => match state {
                    RdpSessionState::Connected => {
                        outcome = Some(Ok(()));
                        break;
                    }
                    RdpSessionState::Disconnected => {
                        outcome = Some(Err(RdpError::new(
                            RdpErrorKind::Session,
                            "RDP disconnected before becoming ready",
                        )
                        .into()));
                        break;
                    }
                    RdpSessionState::Failed(error) => {
                        outcome = Some(Err(error.into()));
                        break;
                    }
                    _ => {}
                },
                RdpRuntimeEvent::Error { error, fatal, .. } if fatal => {
                    outcome = Some(Err(error.into()));
                    break;
                }
                RdpRuntimeEvent::CertificateRequest(request) => {
                    let decision = verify_trust(
                        (&target.0, target.1),
                        (&request.host, request.port),
                        deadline,
                        &is_cancelled,
                        || manager.certificate_is_pending(&session_id, &request.request_id),
                        || verify_certificate(&request),
                    );
                    let response = if decision.is_ok()
                        && manager.certificate_is_pending(&session_id, &request.request_id)
                    {
                        RdpCertificateResponse::TrustOnce
                    } else {
                        RdpCertificateResponse::Reject
                    };
                    let sent = manager.respond_certificate(&request.request_id, response);
                    if let Err(error) = decision.and_then(|()| sent.map_err(ProbeError::from)) {
                        outcome = Some(Err(error));
                        break;
                    }
                }
                _ => {}
            }
        }

        if outcome.is_some() {
            break;
        }

        match manager.state(&session_id) {
            Some(RdpSessionState::Connected) => {
                outcome = Some(Ok(()));
                break;
            }
            Some(RdpSessionState::Failed(error)) => {
                outcome = Some(Err(error.into()));
                break;
            }
            _ => {}
        }

        std::thread::sleep(POLL_INTERVAL);
    }

    let _ = manager.close(&session_id);
    drop(manager);

    outcome
        .unwrap_or(Err(ProbeError::TimedOut))
        .and_then(|()| check_attempt(deadline, &is_cancelled))
}
