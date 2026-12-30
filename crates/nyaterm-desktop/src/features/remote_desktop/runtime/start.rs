//! Issuing the RDP connect with the desktop the hosting panel will actually show.

use crate::features::NyaTermApp;
use crate::models::session::RdpLaunchConfig;
use gpui::Context;
#[cfg(windows)]
use nyaterm_remote_desktop::RdpBackend;
use nyaterm_remote_desktop::RdpDisplayConfig;
use nyaterm_remote_desktop::RdpDisplayMetrics;
use nyaterm_remote_desktop::RdpDisplayMode;
use std::time::Duration;
use std::time::Instant;

use super::resize::fit_window_display_metrics;

/// How long a fit-window session waits for its first layout before connecting
/// with the saved size anyway.
///
/// A tab that is on screen is measured within one frame, so this only covers a
/// session started in a tab nobody is looking at; it bounds the delay, never the
/// outcome.
pub(in crate::features::remote_desktop) const FIT_WINDOW_START_TIMEOUT: Duration =
    Duration::from_millis(600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features::remote_desktop) enum RdpStartPlan {
    /// Negotiate this desktop with the server.
    Connect(RdpDisplayConfig),
    /// Hold the connect until the panel has been measured.
    WaitForPanel,
}

/// Decide what the first negotiation should ask for, given what is known about
/// the panel the session will be drawn in.
///
/// Connecting a fit-window session at the saved size and resizing it to the
/// panel a moment later shows the same desktop twice at two scales, which is
/// what reads as a stutter while the tab is still opening. A fixed-size session
/// never resizes, so it has nothing to wait for.
pub(in crate::features::remote_desktop) fn plan_rdp_start(
    display: &RdpDisplayConfig,
    metrics: Option<RdpDisplayMetrics>,
) -> RdpStartPlan {
    if display.mode != RdpDisplayMode::FitWindow {
        return RdpStartPlan::Connect(display.clone());
    }
    let Some(metrics) = metrics else {
        return RdpStartPlan::WaitForPanel;
    };
    let mut display = display.clone();
    display.fit_to_panel(metrics);
    RdpStartPlan::Connect(display)
}

impl NyaTermApp {
    /// Open an RDP session and return the id its tab is registered under.
    ///
    /// `defer_helper` registers the session without launching the helper. The
    /// caller uses it when a password must be collected first: the helper would
    /// otherwise negotiate as TLS-only and a host that requires NLA would reject
    /// the connection before the user ever sees a password prompt.
    pub(in crate::features) fn schedule_rdp_runtime(
        &mut self,
        config: RdpLaunchConfig,
        request_id: String,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
        defer_helper: bool,
        cx: &mut Context<Self>,
    ) -> String {
        let session_id = nyaterm_core::uuid();
        self.remote_desktop
            .insert_connecting_for_request(session_id.clone(), request_id, attempt);
        if !defer_helper {
            self.begin_rdp_runtime(&session_id, config, cx);
        }
        session_id
    }

    /// Start the helper for `session_id`, whose view state must already exist.
    pub(in crate::features) fn begin_rdp_runtime(
        &mut self,
        session_id: &str,
        mut config: RdpLaunchConfig,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        if config.session.backend == RdpBackend::Windows && self.remote_desktop.native_shutting_down
        {
            return;
        }
        config.session.normalize_backend_settings();
        if let Err(error) = config.session.backend.validate_config(&config.session) {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                error.kind,
                error.message,
            );
            return;
        }
        let metrics = self
            .remote_desktop
            .sessions
            .get(session_id)
            .and_then(|session| {
                session.viewport.map(|viewport| {
                    fit_window_display_metrics(viewport, session.viewport_scale_factor)
                })
            });
        match plan_rdp_start(&config.session.display, metrics) {
            RdpStartPlan::WaitForPanel => {
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    session.deferred_start = Some((config, Instant::now()));
                }
                // A session without a helper produces no protocol events, and the
                // fallback deadline is only checked by the maintenance clock.
                self.ensure_presentation_clock(cx);
            }
            RdpStartPlan::Connect(display) => {
                let panel_desktop = metrics.filter(|_| display.mode == RdpDisplayMode::FitWindow);
                config.session.display = display;
                self.launch_rdp_runtime(session_id, config, cx);
                self.ensure_presentation_clock(cx);
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id)
                    && let Some(metrics) = panel_desktop
                {
                    // The size is negotiated by the connect itself; recording it as
                    // an applied resize keeps the layout that follows from asking for
                    // it a second time. Recorded after the launch, because a launch
                    // that never reached a helper replaces this state.
                    session.last_resize = Some(metrics.clamped());
                }
            }
        }
    }

    pub(in crate::features) fn launch_rdp_runtime(
        &mut self,
        session_id: &str,
        mut config: RdpLaunchConfig,
        cx: &mut Context<Self>,
    ) {
        if self
            .cloud_sync
            .operations
            .replacement_gate()
            .block_reason()
            .is_some()
        {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                nyaterm_remote_desktop::RdpErrorKind::Transport,
                nyaterm_i18n::t!("settings.configurationReplacementInProgress").to_string(),
            );
            return;
        }

        #[cfg(windows)]
        if config.session.backend == RdpBackend::Windows && self.remote_desktop.native_shutting_down
        {
            return;
        }
        config.session.normalize_backend_settings();
        if let Err(error) = config.session.backend.validate_config(&config.session) {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                error.kind,
                error.message,
            );
            return;
        }
        #[cfg(windows)]
        if config.session.backend == RdpBackend::Windows {
            if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                session.native_rdp_config = Some(config.session);
                session.set_state(nyaterm_remote_desktop::RemoteDesktopViewState::Connecting);
                session.error = None;
            }
            if let Some(metadata) = self.session.metadata_mut(session_id) {
                metadata.disconnected = false;
            }
            return;
        }

        self.spawn_remote_desktop_helper(
            session_id,
            crate::models::SessionLaunchConfig::Rdp(config),
            cx,
        );
    }

    /// Connect the fit-window sessions whose panel was never measured.
    pub(in crate::features) fn drive_deferred_rdp_starts(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = Instant::now();
        let due = self
            .remote_desktop
            .sessions
            .iter()
            .filter(|(_, session)| {
                session
                    .deferred_start
                    .as_ref()
                    .is_some_and(|(_, queued_at)| now - *queued_at >= FIT_WINDOW_START_TIMEOUT)
            })
            .map(|(session_id, _)| session_id.clone())
            .collect::<Vec<_>>();
        for session_id in &due {
            let deferred = self
                .remote_desktop
                .sessions
                .get_mut(session_id)
                .and_then(|session| session.deferred_start.take());
            let Some((config, _)) = deferred else {
                continue;
            };
            self.launch_rdp_runtime(session_id, config, cx);
        }
        !due.is_empty()
    }
}
