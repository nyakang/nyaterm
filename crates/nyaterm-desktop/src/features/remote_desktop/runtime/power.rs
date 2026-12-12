//! Sleep and resume recovery for remote sessions.
//!
//! A machine that suspends can lose every TCP connection even though the UI
//! thread was never told. Recovery therefore has two sources:
//! - the platform suspend/resume notification, which carries the sleep length;
//! - the maintenance clock's wall-clock gap, for platforms or systems where the
//!   notification never arrives.
//!
//! A short sleep is given a chance to prove the connection is still alive; a
//! long sleep always rebuilds the backend. A rebuild retains the tab, viewport
//! and fullscreen ownership, and invalidates everything that belonged to the
//! previous attempt (start token, certificate prompts, clipboard, pressed keys,
//! frames and reconnect deadlines).

use std::time::{Duration, Instant, SystemTime};

use gpui::Context;
use nyaterm_remote_desktop::RemoteDesktopViewState;

use crate::features::NyaTermApp;

/// Sleep shorter than this leaves the server-side session and its transport
/// plausibly intact; longer sleeps are rebuilt without probing.
pub(in crate::features::remote_desktop) const SHORT_SLEEP_LIMIT: Duration = Duration::from_secs(5);

/// A session that looked connected before a short sleep must produce fresh
/// protocol output within this grace period, or its backend is rebuilt.
pub(in crate::features::remote_desktop) const RESUME_PROBE_GRACE: Duration =
    Duration::from_secs(10);

/// Without a suspend notification, a wall-clock gap at least this large is
/// treated as a long sleep. `Instant` is not required to advance across suspend.
pub(in crate::features::remote_desktop) const MISSING_POWER_EVENT_GAP: Duration =
    Duration::from_secs(30);

/// A resume this soon after suspend means logind canceled the sleep (an
/// inhibitor or the kernel refused it), not that the machine actually slept.
/// Restore the pre-suspend attempt instead of reconnecting immediately.
pub(in crate::features::remote_desktop) const SUSPEND_CANCEL_WINDOW: Duration =
    Duration::from_secs(2);

/// If a suspend notification is followed by no resume notification, the state
/// would stay suspended forever. The UI only ticks while the machine is awake,
/// so this much wall-clock time after the suspend is proof that the wake signal
/// was lost. Kept above logind's default five-second inhibitor delay so the
/// pre-sleep window never looks like a lost wake-up.
pub(in crate::features::remote_desktop) const SUSPEND_WAKE_LOSS_TIMEOUT: Duration =
    Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features::remote_desktop) enum ResumeAction {
    /// Nothing to do: the session had no live backend.
    Ignore,
    /// Keep the connection and wait a bounded time for fresh output.
    Probe,
    /// Reschedule the pending attempt with its remaining budget.
    Reconnect,
    /// Tear down the backend and connect again.
    Rebuild,
}

pub(in crate::features::remote_desktop) fn suspend_canceled(slept: Duration) -> bool {
    slept < SUSPEND_CANCEL_WINDOW
}

/// On Linux the monotonic clock pauses during real suspend while the wall clock
/// keeps moving, so the uncovered gap is the actual sleep. A canceled suspend
/// leaves almost no gap even if logind delayed the freeze for several seconds.
pub(in crate::features::remote_desktop) fn suspend_was_canceled(
    slept: Duration,
    monotonic_slept: Duration,
    monotonic_trusted: bool,
) -> bool {
    if monotonic_trusted {
        slept.saturating_sub(monotonic_slept) < SUSPEND_CANCEL_WINDOW
    } else {
        suspend_canceled(slept)
    }
}

pub(in crate::features::remote_desktop) fn suspend_without_resume_expired(
    suspended_for: Duration,
) -> bool {
    suspended_for >= SUSPEND_WAKE_LOSS_TIMEOUT
}

/// Decide what a session needs after sleeping for `slept`.
pub(in crate::features::remote_desktop) fn resume_action(
    previous: RemoteDesktopViewState,
    slept: Duration,
) -> ResumeAction {
    if slept >= SHORT_SLEEP_LIMIT {
        return match previous {
            RemoteDesktopViewState::Connecting
            | RemoteDesktopViewState::Connected
            | RemoteDesktopViewState::Reconnecting => ResumeAction::Rebuild,
            _ => ResumeAction::Ignore,
        };
    }
    match previous {
        RemoteDesktopViewState::Connected => ResumeAction::Probe,
        RemoteDesktopViewState::Connecting | RemoteDesktopViewState::Reconnecting => {
            ResumeAction::Reconnect
        }
        _ => ResumeAction::Ignore,
    }
}

impl NyaTermApp {
    /// Entry point from the process-wide platform power observer.
    pub(crate) fn handle_system_power_event(
        &mut self,
        event: crate::platform::SystemPowerEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::platform::SystemPowerEvent::Suspended => self.suspend_remote_sessions(cx),
            crate::platform::SystemPowerEvent::Resumed => self.resume_remote_sessions(cx),
        }
    }

    fn suspend_remote_sessions(&mut self, cx: &mut Context<Self>) {
        if self.remote_desktop.suspended_at.is_some() {
            return;
        }
        self.remote_desktop.suspended_at = Some(SystemTime::now());
        self.remote_desktop.suspended_monotonic = Some(Instant::now());
        let ids: Vec<String> = self.remote_desktop.sessions.keys().cloned().collect();
        for id in ids {
            if let Some(session) = self.remote_desktop.sessions.get_mut(&id) {
                session.pre_suspend_state = Some(session.state);
                // A deadline measured before suspend may be in the past already,
                // or on a clock that did not advance. Resume decides again, but a
                // canceled suspend restores the deadline unchanged.
                session.pre_suspend_reconnect_at = session.reconnect_at;
                session.reconnect_at = None;
                session.resume_probe_at = None;
                session.certificate_request = None;
                session.vnc_key_request = None;
                session.pending_pointer = None;
                session.pending_resize = None;
                // A deadline without a wake-up is not a resumable attempt.
                session.resume_reconnect = false;
            }
            // The remote side must not keep a modifier stuck while the machine
            // is asleep, and a clipboard transfer cannot survive the transport.
            self.release_remote_keys(&id);
            self.remote_desktop.revoke_clipboard(Some(&id));
        }
        self.remote_desktop.last_power_check = Some(SystemTime::now());
        cx.notify();
    }

    fn resume_remote_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(suspended) = self.remote_desktop.suspended_at.take() else {
            return;
        };
        let monotonic_slept = self
            .remote_desktop
            .suspended_monotonic
            .take()
            .map(|at| at.elapsed())
            .unwrap_or_default();
        let slept = SystemTime::now()
            .duration_since(suspended)
            .unwrap_or_default();
        // Linux's CLOCK_MONOTONIC stops across a real suspend; elsewhere the
        // elapsed wall time is the only signal available.
        let monotonic_trusted = cfg!(all(target_os = "linux", not(test)));
        if suspend_was_canceled(slept, monotonic_slept, monotonic_trusted) {
            self.restore_canceled_suspend(cx);
            return;
        }
        self.recover_remote_sessions(slept, cx);
    }

    fn recover_remote_sessions(&mut self, slept: Duration, cx: &mut Context<Self>) {
        self.remote_desktop.suspended_at = None;
        self.remote_desktop.suspended_monotonic = None;
        let ids: Vec<String> = self.remote_desktop.sessions.keys().cloned().collect();
        let mut resumed = false;
        for id in ids {
            let Some(session) = self.remote_desktop.sessions.get_mut(&id) else {
                continue;
            };
            let previous = session.pre_suspend_state.take().unwrap_or(session.state);
            // Anything tied to the pre-sleep attempt must not be accepted after
            // wake-up: a late helper can otherwise paint an old desktop.
            self.remote_desktop.renew_start(&id);
            if let Some(session) = self.remote_desktop.sessions.get_mut(&id) {
                session.certificate_request = None;
                session.vnc_key_request = None;
                session.pending_pointer = None;
                session.pending_resize = None;
                session.redirection = Default::default();
                session.resume_probe_at = None;
                session.resume_reconnect = false;
                session.pre_suspend_reconnect_at = None;
            }
            self.release_remote_keys(&id);
            self.remote_desktop.revoke_clipboard(Some(&id));
            match resume_action(previous, slept) {
                ResumeAction::Ignore => {}
                ResumeAction::Probe => {
                    if let Some(session) = self.remote_desktop.sessions.get_mut(&id) {
                        session.reconnect_attempts = 0;
                        session.reconnect_at = None;
                        session.resume_probe_at = Some(Instant::now() + RESUME_PROBE_GRACE);
                        session.state = RemoteDesktopViewState::Connected;
                        session.error = None;
                    }
                    resumed = true;
                }
                ResumeAction::Reconnect => {
                    if let Some(session) = self.remote_desktop.sessions.get_mut(&id) {
                        session.resume_probe_at = None;
                        // Due immediately: the attempt keeps the budget it had,
                        // which the regular reconnect driver enforces.
                        session.reconnect_at = Some(Instant::now());
                        session.resume_reconnect = true;
                        session.state = RemoteDesktopViewState::Reconnecting;
                    }
                    resumed = true;
                }
                ResumeAction::Rebuild => {
                    self.rebuild_remote_desktop_after_sleep(&id, cx);
                    resumed = true;
                }
            }
        }
        self.remote_desktop.last_power_check = Some(SystemTime::now());
        if resumed {
            self.shell
                .set_status(rust_i18n::t!("remoteDesktop.reconnectingAfterSleep").to_string());
            self.ensure_presentation_clock(cx);
            cx.notify();
        }
    }

    /// Called from the maintenance pass: a gap in the wall clock that no power
    /// notification explained is treated as a long sleep.
    pub(super) fn check_missing_power_event(&mut self, cx: &mut Context<Self>) {
        let now = SystemTime::now();
        let previous = self.remote_desktop.last_power_check.replace(now);
        let Some(previous) = previous else {
            return;
        };
        if let Some(suspended) = self.remote_desktop.suspended_at {
            // The app is running while a suspend is outstanding. Normally this
            // is logind's short inhibitor delay before the system freezes; a
            // lost resume signal is the only case that lasts this long.
            let suspended_for = now.duration_since(suspended).unwrap_or_default();
            if suspend_without_resume_expired(suspended_for) {
                tracing::warn!(
                    ?suspended_for,
                    "no resume notification after suspend; recovering sessions"
                );
                self.resume_remote_sessions(cx);
            }
            return;
        }
        if now.duration_since(previous).unwrap_or_default() < MISSING_POWER_EVENT_GAP {
            return;
        }
        // Synthesize the notification pair. Every session is recorded in its
        // current view state and then rebuilt because the gap is a long sleep.
        self.suspend_remote_sessions(cx);
        self.recover_remote_sessions(now.duration_since(previous).unwrap_or_default(), cx);
    }

    /// A canceled suspend never stopped the machine. Put back the reconnect
    /// deadlines captured at suspend without renewing tokens or probing.
    fn restore_canceled_suspend(&mut self, cx: &mut Context<Self>) {
        for session in self.remote_desktop.sessions.values_mut() {
            session.pre_suspend_state = None;
            session.reconnect_at = session.pre_suspend_reconnect_at.take();
        }
        self.remote_desktop.last_power_check = Some(SystemTime::now());
        cx.notify();
    }

    /// Rebuild sessions whose post-wake probe never produced fresh output.
    pub(super) fn drive_resume_probes(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let expired: Vec<String> = self
            .remote_desktop
            .sessions
            .iter()
            .filter(|(_, session)| session.resume_probe_at.is_some_and(|at| now >= at))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &expired {
            if let Some(session) = self.remote_desktop.sessions.get_mut(id) {
                session.resume_probe_at = None;
            }
            self.rebuild_remote_desktop_after_sleep(id, cx);
        }
        !expired.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MISSING_POWER_EVENT_GAP, RESUME_PROBE_GRACE, ResumeAction, SHORT_SLEEP_LIMIT,
        SUSPEND_CANCEL_WINDOW, SUSPEND_WAKE_LOSS_TIMEOUT, resume_action, suspend_canceled,
        suspend_was_canceled, suspend_without_resume_expired,
    };
    use nyaterm_remote_desktop::RemoteDesktopViewState;
    use std::time::{Duration, Instant, SystemTime};

    use gpui::TestAppContext;

    use crate::features::test_support::app_with_visible_local_session;
    use crate::platform::SystemPowerEvent;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn resume_after_a_short_sleep_invalidates_the_previous_attempt() {
        crate::preload_i18n().unwrap();
        let root = TestConfigDir::new("nyaterm-rdp-power-resume");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        let previous_token = app.update(&mut cx, |app, cx| {
            app.remote_desktop.insert_disconnected("rdp".into());
            let session = app.remote_desktop.sessions.get_mut("rdp").unwrap();
            session.state = RemoteDesktopViewState::Connected;
            session.reconnect_at = Some(Instant::now() + Duration::from_secs(30));
            session.reconnect_attempts = 2;
            let token = session.start_token.clone();
            app.handle_system_power_event(SystemPowerEvent::Suspended, cx);
            assert!(app.remote_desktop.suspended_at.is_some());
            let suspended = &app.remote_desktop.sessions["rdp"];
            assert_eq!(
                suspended.pre_suspend_state,
                Some(RemoteDesktopViewState::Connected)
            );
            assert_eq!(suspended.reconnect_at, None);
            // Move the recorded suspend back so this is a real short sleep, not
            // the sub-two-second canceled-suspend path.
            app.remote_desktop.suspended_at = Some(SystemTime::now() - Duration::from_secs(3));
            app.handle_system_power_event(SystemPowerEvent::Resumed, cx);
            token
        });
        app.update(&mut cx, |app, _| {
            let session = &app.remote_desktop.sessions["rdp"];
            assert_ne!(session.start_token, previous_token);
            assert_eq!(session.pre_suspend_state, None);
            assert_eq!(session.state, RemoteDesktopViewState::Connected);
            assert!(session.resume_probe_at.is_some());
            assert_eq!(session.reconnect_attempts, 0);
            assert_eq!(session.reconnect_at, None);
            assert!(app.remote_desktop.suspended_at.is_none());
        });
    }

    #[test]
    fn canceled_suspend_restores_the_pending_attempt_without_restarting_it() {
        crate::preload_i18n().unwrap();
        let root = TestConfigDir::new("nyaterm-rdp-power-canceled");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        let (token, deadline) = app.update(&mut cx, |app, cx| {
            app.remote_desktop.insert_disconnected("rdp".into());
            let session = app.remote_desktop.sessions.get_mut("rdp").unwrap();
            session.state = RemoteDesktopViewState::Reconnecting;
            let deadline = Instant::now() + Duration::from_secs(30);
            session.reconnect_at = Some(deadline);
            session.reconnect_attempts = 2;
            let token = session.start_token.clone();
            app.handle_system_power_event(SystemPowerEvent::Suspended, cx);
            assert_eq!(app.remote_desktop.sessions["rdp"].reconnect_at, None);
            assert_eq!(
                app.remote_desktop.sessions["rdp"].pre_suspend_reconnect_at,
                Some(deadline)
            );
            app.handle_system_power_event(SystemPowerEvent::Resumed, cx);
            (token, deadline)
        });
        app.update(&mut cx, |app, _| {
            let session = &app.remote_desktop.sessions["rdp"];
            assert_eq!(session.start_token, token);
            assert_eq!(session.state, RemoteDesktopViewState::Reconnecting);
            assert_eq!(session.reconnect_at, Some(deadline));
            assert_eq!(session.reconnect_attempts, 2);
            assert_eq!(session.resume_probe_at, None);
            assert_eq!(session.pre_suspend_state, None);
            assert_eq!(session.pre_suspend_reconnect_at, None);
            assert!(app.remote_desktop.suspended_at.is_none());
        });
    }

    #[test]
    fn a_lost_resume_signal_is_recovered_by_the_watchdog() {
        crate::preload_i18n().unwrap();
        let root = TestConfigDir::new("nyaterm-rdp-power-lost-wake");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        app.update(&mut cx, |app, cx| {
            app.remote_desktop.insert_disconnected("rdp".into());
            app.remote_desktop.sessions.get_mut("rdp").unwrap().state =
                RemoteDesktopViewState::Connected;
            app.handle_system_power_event(SystemPowerEvent::Suspended, cx);
            // No Resumed arrives, but maintenance keeps ticking after wake.
            app.remote_desktop.suspended_at =
                Some(SystemTime::now() - SUSPEND_WAKE_LOSS_TIMEOUT - Duration::from_secs(1));
            app.remote_desktop.last_power_check = Some(SystemTime::now());
            app.check_missing_power_event(cx);
            assert!(app.remote_desktop.suspended_at.is_none());
            assert_eq!(app.remote_desktop.sessions["rdp"].pre_suspend_state, None);
        });
    }

    #[test]
    fn missing_power_notifications_invalidate_the_previous_attempt() {
        crate::preload_i18n().unwrap();
        let root = TestConfigDir::new("nyaterm-rdp-power-clock-gap");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        app.update(&mut cx, |app, cx| {
            app.remote_desktop.insert_disconnected("rdp".into());
            let session = app.remote_desktop.sessions.get_mut("rdp").unwrap();
            session.state = RemoteDesktopViewState::Connected;
            let token = session.start_token.clone();
            app.remote_desktop.last_power_check = Some(SystemTime::now() - MISSING_POWER_EVENT_GAP);
            app.check_missing_power_event(cx);
            assert_ne!(app.remote_desktop.sessions["rdp"].start_token, token);
            assert!(app.remote_desktop.suspended_at.is_none());
            assert!(app.remote_desktop.suspended_monotonic.is_none());
            assert_eq!(app.remote_desktop.sessions["rdp"].pre_suspend_state, None);
        });
    }

    #[test]
    fn suspend_cancel_and_lost_wake_thresholds() {
        assert!(suspend_canceled(Duration::ZERO));
        assert!(suspend_canceled(
            SUSPEND_CANCEL_WINDOW - Duration::from_millis(1)
        ));
        assert!(!suspend_canceled(SUSPEND_CANCEL_WINDOW));
        assert!(!suspend_without_resume_expired(
            SUSPEND_WAKE_LOSS_TIMEOUT - Duration::from_millis(1)
        ));
        assert!(suspend_without_resume_expired(SUSPEND_WAKE_LOSS_TIMEOUT));

        // Linux: a long inhibitor delay followed by a cancel leaves both clocks
        // advancing, while a real sleep leaves the monotonic clock behind.
        assert!(suspend_was_canceled(
            Duration::from_secs(5),
            Duration::from_secs(5),
            true
        ));
        assert!(!suspend_was_canceled(
            Duration::from_secs(5),
            Duration::from_millis(100),
            true
        ));
        assert!(!suspend_was_canceled(
            Duration::from_secs(5),
            Duration::from_secs(5),
            false
        ));
    }

    #[test]
    fn a_short_sleep_probes_the_existing_connection() {
        assert_eq!(
            resume_action(RemoteDesktopViewState::Connected, Duration::from_secs(1)),
            ResumeAction::Probe
        );
        assert_eq!(
            resume_action(RemoteDesktopViewState::Reconnecting, Duration::from_secs(1)),
            ResumeAction::Reconnect
        );
        assert_eq!(
            resume_action(RemoteDesktopViewState::Failed, Duration::from_secs(1)),
            ResumeAction::Ignore
        );
    }

    #[test]
    fn a_long_sleep_rebuilds_every_live_session() {
        for state in [
            RemoteDesktopViewState::Connecting,
            RemoteDesktopViewState::Connected,
            RemoteDesktopViewState::Reconnecting,
        ] {
            assert_eq!(
                resume_action(state, SHORT_SLEEP_LIMIT),
                ResumeAction::Rebuild,
                "{state:?}"
            );
        }
        for state in [
            RemoteDesktopViewState::Idle,
            RemoteDesktopViewState::Disconnecting,
            RemoteDesktopViewState::Disconnected,
            RemoteDesktopViewState::Failed,
        ] {
            assert_eq!(
                resume_action(state, SHORT_SLEEP_LIMIT),
                ResumeAction::Ignore,
                "{state:?}"
            );
        }
    }

    #[test]
    fn recovery_thresholds_leave_room_for_a_live_probe() {
        assert!(RESUME_PROBE_GRACE > SHORT_SLEEP_LIMIT);
        assert!(MISSING_POWER_EVENT_GAP > RESUME_PROBE_GRACE);
    }
}
