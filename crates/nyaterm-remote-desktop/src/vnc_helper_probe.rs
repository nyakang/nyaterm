//! VNC connection test using the same isolated decoder and security policy as a
//! regular session. The caller owns server-key verification; trust is temporary.

use std::time::{Duration, Instant};

use nyaterm_core::plugins::native::NativeLaunch;

use crate::probe::{ProbeError, check_attempt, verify_trust};
use crate::protocol::{
    VncError, VncErrorKind, VncRuntimeEvent, VncServerKeyRequest, VncSessionConfig, VncSessionState,
};
use crate::vnc::VncSessionManager;

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Connect to a VNC server through the isolated helper, complete whatever
/// security exchange the server offers, then close the throwaway session.
pub fn probe_vnc_connection_with_launch(
    mut config: VncSessionConfig,
    launch: Option<NativeLaunch>,
    timeout: Duration,
    is_cancelled: impl Fn() -> bool,
    mut verify_server_key: impl FnMut(&VncServerKeyRequest) -> Result<(), ProbeError>,
) -> Result<(), ProbeError> {
    let deadline = Instant::now() + timeout;
    check_attempt(deadline, &is_cancelled)?;
    let target = (config.host.clone(), config.port);
    config.reconnect.enabled = false;
    config.reconnect.max_attempts = 0;
    let manager = VncSessionManager::new();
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
                VncRuntimeEvent::State {
                    state: VncSessionState::Connected,
                    ..
                } => {
                    outcome = Some(Ok(()));
                    break;
                }
                VncRuntimeEvent::State {
                    state: VncSessionState::Failed,
                    message,
                    ..
                } => {
                    outcome = Some(Err(VncError::new(
                        VncErrorKind::Protocol,
                        message.unwrap_or_else(|| "VNC authentication failed".to_string()),
                    )
                    .into()));
                    break;
                }
                VncRuntimeEvent::State {
                    state: VncSessionState::Disconnected,
                    ..
                } => {
                    outcome = Some(Err(VncError::new(
                        VncErrorKind::Transport,
                        "VNC disconnected before becoming ready",
                    )
                    .into()));
                    break;
                }
                VncRuntimeEvent::Error { error, fatal, .. } if fatal => {
                    outcome = Some(Err(error.into()));
                    break;
                }
                VncRuntimeEvent::ServerKeyRequest(request) => {
                    let decision = verify_trust(
                        (&target.0, target.1),
                        (&request.host, request.port),
                        deadline,
                        &is_cancelled,
                        || {
                            manager
                                .trust_state(&session_id)
                                .is_some_and(|trust| trust.is_pending(&request))
                        },
                        || verify_server_key(&request),
                    );
                    let sent = manager.respond_server_key(&request, decision.is_ok(), false);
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
            Some(VncSessionState::Connected) => {
                outcome = Some(Ok(()));
                break;
            }
            Some(VncSessionState::Failed) => {
                outcome = Some(Err(VncError::new(
                    VncErrorKind::Authentication,
                    "VNC authentication failed",
                )
                .into()));
                break;
            }
            _ => {}
        }

        std::thread::sleep(POLL_INTERVAL);
    }

    let _ = manager.close(&session_id);
    outcome
        .unwrap_or(Err(ProbeError::TimedOut))
        .and_then(|()| check_attempt(deadline, &is_cancelled))
}
