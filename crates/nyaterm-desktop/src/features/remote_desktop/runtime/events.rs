use super::errors::{format_rdp_error, rdp_error_should_retry_with_nla};
use super::input::POINTER_MOVE_INTERVAL;
use super::lifecycle::cancel_rdp_reconnect_schedule;
use crate::features::NyaTermApp;
use crate::features::remote_desktop::state::resize::should_disable_dynamic_resize_after_state;
use crate::models::{TransferJobKind, TransferJobState, TransferJobStatus};
use futures::StreamExt as _;
use gpui::{ClipboardItem, Context, Window};
use nyaterm_files::sftp_transfer_types::SftpTransferProgress;
use nyaterm_remote_desktop::{
    RDP_FRAMEBUFFER_LIMITS, RdpCapability, RdpClipboardTransferStatus, RdpError, RdpErrorKind,
    RdpFrameEvent, RdpRuntimeEvent, RdpSessionState, RemoteDesktopError, RemoteDesktopViewState,
    VncRuntimeEvent, VncServerCapabilities, VncSessionState,
};
use nyaterm_store::StoreDomain;
use nyaterm_ui::NyaDialogWindowExt as _;
use std::time::{Duration, Instant};

/// Cadence for remote-desktop maintenance when no pointer move is waiting.
///
/// Finer than the shortest thing it services (`RESIZE_DEBOUNCE`), so a debounce still
/// resolves promptly after the user stops; the clipboard and metrics intervals gate
/// themselves, so this only costs a cheap check for those.
pub(super) const MAINTENANCE_INTERVAL: Duration = Duration::from_millis(100);

pub(super) const METRICS_REPORT_INTERVAL: Duration = Duration::from_secs(5);

/// Background compositors publish at the renderer's sustainable cadence.
pub(super) fn remote_desktop_frame_interval(software_renderer: bool) -> Duration {
    Duration::from_millis(if software_renderer { 33 } else { 16 })
}

impl NyaTermApp {
    /// Deliver RDP and VNC session events as the helper processes produce them.
    ///
    /// Started once at window open. Before this the runtime tick polled every
    /// session queue, which capped remote-desktop framerate at the tick cadence:
    /// `has_protocol_runtime_sessions()` keeps the tick off the 500ms quiet
    /// interval, but that still left 50ms idle / 16ms under pressure, so a helper
    /// delivering 60fps was sampled at 20-60fps.
    ///
    /// Background workers compose ordered pixels independently of these UI
    /// updates. Only controls, cursors and immutable presentations reach the UI;
    /// the wake channel carries no pixel data.
    pub(in crate::features) fn start_remote_desktop_event_drain(&mut self, cx: &mut Context<Self>) {
        let Some(mut wake_rx) = self.remote_desktop.take_wake_receiver() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            loop {
                // Arm before draining, so a frame enqueued in between still
                // signals rather than waiting for the next one.
                let _ = this.update(cx, |this, _| this.remote_desktop.arm_event_wake());
                let drained =
                    NyaTermApp::update_in_remote_desktop_windows(&this, cx, |this, window, cx| {
                        // Any event means a session exists; the periodic clock is scoped
                        // to that, and every reconnect is scheduled from an event handler.
                        this.ensure_presentation_clock(cx);
                        this.drain_remote_desktop_queues(window, cx)
                    });
                match drained {
                    Err(_) => break,
                    Ok(results) if results.iter().any(|dirty| *dirty) => {
                        // Pixel publication is already paced in the workers.
                        // Yield between control batches without imposing another frame delay.
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        continue;
                    }
                    Ok(_) => {}
                }
                if wake_rx.next().await.is_none() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The queue half: everything the helper processes push.
    pub(super) fn drain_remote_desktop_queues(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_remote_presentation_visibility(window);
        if self
            .remote_desktop
            .fullscreen_window
            .is_none_or(|host| host.window_id() != window.window_handle().window_id())
        {
            self.sync_spice_presentation_visibility(window);
        }
        for texture in self.remote_desktop.pending_texture_removals.drain(..) {
            texture.remove(window, cx);
        }
        let mut ids = self
            .remote_desktop
            .sessions
            .keys()
            .filter(|id| self.remote_desktop_session_in_window(id, window))
            .cloned()
            .collect::<Vec<_>>();
        ids.sort_unstable();
        if !ids.is_empty() {
            let offset = self.remote_desktop.drain_cursor % ids.len();
            ids.rotate_left(offset);
        }
        let started = Instant::now();
        let mut dirty = false;
        let mut root_dirty = false;
        for session_id in ids {
            self.remote_desktop.drain_cursor = self.remote_desktop.drain_cursor.wrapping_add(1);
            let spice_dirty = self.drain_spice_events(&session_id, window, cx);
            if spice_dirty {
                dirty = true;
                if let Some(surface) = self.remote_desktop.surfaces.get(&session_id) {
                    surface.update(cx, |_, cx| cx.notify());
                }
            }
            let drain = self.remote_desktop.manager.drain_batch(&session_id);
            let rdp_presentation = self.remote_desktop.manager.take_presentation(&session_id);
            let vnc_drain = self.remote_desktop.vnc_manager.drain_batch(&session_id);
            let presentation = self
                .remote_desktop
                .vnc_manager
                .take_presentation(&session_id);
            if drain.control.is_empty()
                && drain.frames.is_empty()
                && drain.cursors.is_empty()
                && rdp_presentation.is_none()
                && vnc_drain.control.is_empty()
                && vnc_drain.frames.is_empty()
                && vnc_drain.cursors.is_empty()
                && presentation.is_none()
            {
                if started.elapsed() >= Duration::from_millis(4) {
                    break;
                }
                continue;
            }
            let had_protocol_output = !drain.control.is_empty()
                || !vnc_drain.control.is_empty()
                || rdp_presentation.is_some()
                || presentation.is_some();
            if self.remote_desktop.metrics_enabled {
                self.remote_desktop.metrics_control_events += drain.control.len();
                self.remote_desktop.metrics_frame_updates +=
                    usize::from(rdp_presentation.is_some());
                self.remote_desktop.metrics_control_events += vnc_drain.control.len();
                self.remote_desktop.metrics_control_events += vnc_drain.cursors.len();
                self.remote_desktop.metrics_frame_updates += vnc_drain.frames.len();
                self.remote_desktop.metrics_frame_updates += usize::from(presentation.is_some());
            }
            dirty = true;
            root_dirty |= !drain.control.is_empty() || !vnc_drain.control.is_empty();
            let previous_state = self
                .remote_desktop
                .sessions
                .get(&session_id)
                .map(|session| session.state);
            for event in drain.control {
                self.apply_rdp_control_event(&session_id, event, window, cx);
            }
            self.apply_remote_cursor_batch(&session_id, drain.cursors, window);
            if let Some(presentation) = rdp_presentation {
                self.apply_rdp_presentation(&session_id, presentation, window);
            }
            for event in vnc_drain.control {
                self.apply_vnc_control_event(&session_id, event, window, cx);
            }
            self.apply_remote_cursor_batch(&session_id, vnc_drain.cursors, window);
            if let Some(presentation) = presentation {
                self.apply_vnc_presentation(&session_id, presentation, window);
            }
            if had_protocol_output
                && let Some(session) = self.remote_desktop.sessions.get_mut(&session_id)
            {
                // The post-wake probe only exists to detect silence.
                session.resume_probe_at = None;
            }
            root_dirty |= previous_state
                != self
                    .remote_desktop
                    .sessions
                    .get(&session_id)
                    .map(|session| session.state);
            if self.remote_desktop_session_visible(&session_id, window)
                && let Some(surface) = self.remote_desktop.surfaces.get(&session_id)
            {
                surface.update(cx, |_, cx| cx.notify());
            }
            if self
                .remote_desktop
                .sessions
                .get(&session_id)
                .is_some_and(|session| {
                    matches!(
                        session.state,
                        RemoteDesktopViewState::Failed | RemoteDesktopViewState::Disconnected
                    )
                })
            {
                self.remote_desktop.routes.remove(&session_id);
                // Keep the display-only tab, but release its backend ownership.
                // A full reaper queue retains the record and maintenance retries.
                let _ = self.remote_desktop.manager.close_detached(&session_id);
                let _ = self.remote_desktop.vnc_manager.close_detached(&session_id);
            }
            if started.elapsed() >= Duration::from_millis(4) {
                break;
            }
        }
        self.settle_remote_desktop_restore(cx);
        if root_dirty {
            cx.notify();
        }
        dirty
    }

    /// Whether the shared frame clock has any owner left.
    ///
    /// The clock was born as the remote-desktop maintenance pass: a pointer
    /// batch flushes after a hold, a resize is debounced, the reconnect ladder
    /// waits out a backoff, and the clipboard and metrics report on intervals.
    /// All of that is genuinely time-based, so it stays a poll rather than
    /// becoming event-driven.
    ///
    /// An embedded browser needs the same tick — its helper is spawned from a
    /// layout pass and its viewport is corrected there — so the clock belongs to
    /// whichever feature still has a native surface. Gating it on RDP sessions
    /// alone left a browser-only window with no tick at all: the tab appeared,
    /// and nothing ever started the webview behind it.
    pub(in crate::features) fn presentation_clock_needed(&self) -> bool {
        self.remote_desktop.has_sessions() || !self.browser.is_empty()
    }

    /// Arms the frame clock if a feature needs it and it is not running.
    ///
    /// Armed from the remote-desktop event drain and from opening a browser tab.
    /// A reconnect is scheduled by an event handler and a connecting session
    /// always reports a state change, so an event is a reliable point to start
    /// from; a browser tab has no such event, which is why its open path calls
    /// this directly.
    pub(in crate::features) fn ensure_presentation_clock(&mut self, cx: &mut Context<Self>) {
        if self.remote_desktop.periodic_clock_is_armed() || !self.presentation_clock_needed() {
            return;
        }
        self.remote_desktop.set_periodic_clock_armed(true);
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.update(cx, |this, _| {
                    let cursor_repaint_pending = this
                        .remote_desktop
                        .sessions
                        .values()
                        .any(|session| session.cursor_repaint_pending);
                    // Pointer flushes now have their own one-shot short timer.
                    // Keeping them off this clock stops a move burst from
                    // running the whole maintenance pass at 125 Hz.
                    remote_desktop_periodic_delay(false, cursor_repaint_pending)
                }) else {
                    break;
                };
                cx.background_executor().timer(delay).await;
                // `update_in`: keyboard-capture sync needs the window.
                let Ok(keep_running) =
                    NyaTermApp::update_in_remote_desktop_windows(&this, cx, |this, window, cx| {
                        if this.drive_remote_desktop_periodic(window, cx) {
                            cx.notify();
                        }
                        this.presentation_clock_needed()
                    })
                else {
                    break;
                };
                #[cfg(windows)]
                {
                    let operations = this
                        .update(cx, |this, _| {
                            this.remote_desktop
                                .sessions
                                .iter_mut()
                                .filter_map(|(id, session)| {
                                    session
                                        .native_rdp
                                        .as_mut()
                                        .and_then(|native| native.take_operation())
                                        .map(|operation| (id.clone(), operation))
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    for (id, operation) in operations {
                        // COM can dispatch nested window messages. There is no
                        // App/entity/window borrow across this boundary.
                        let result = operation.run();
                        let _ = this.update(cx, |this, _| {
                            if let Some(native) = this
                                .remote_desktop
                                .sessions
                                .get_mut(&id)
                                .and_then(|session| session.native_rdp.as_mut())
                            {
                                native.commit(result);
                            }
                        });
                    }
                    let retained = nyaterm_windows_rdp::maintain_retired(std::time::Instant::now());
                    if retained != 0 {
                        tracing::warn!(
                            count = retained,
                            "retained native RDP callback resources after cleanup deadline"
                        );
                    }
                }
                if !keep_running.into_iter().any(|running| running) {
                    #[cfg(windows)]
                    if nyaterm_windows_rdp::retired_count() != 0 {
                        continue;
                    }
                    let _ = this.update(cx, |this, _| {
                        this.remote_desktop.set_periodic_clock_armed(false)
                    });
                    break;
                }
            }
            // Entity release drops controls without COM. Their creating
            // foreground task must outlive the weak Entity to drain retirement.
            #[cfg(windows)]
            while nyaterm_windows_rdp::retired_count() != 0 {
                let retained = nyaterm_windows_rdp::maintain_retired(Instant::now());
                if retained != 0 {
                    tracing::warn!(
                        count = retained,
                        "retained native RDP resources after Entity release"
                    );
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
    }

    pub(in crate::features) fn drive_remote_desktop_periodic(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Native children, reconnects and job scheduling remain on the main
        // window. Only input/clipboard work follows the focused detached view.
        if self
            .remote_desktop
            .fullscreen_window
            .is_some_and(|host| host.window_id() == window.window_handle().window_id())
        {
            return self.drive_remote_desktop_window_input(window, cx);
        }
        // A suspend notification the platform never delivered still leaves a
        // wall-clock gap. Recover from it before driving the sessions.
        self.check_missing_power_event(cx);
        for (id, session) in &self.remote_desktop.sessions {
            if session.uploads_stopped
                || matches!(
                    session.state,
                    RemoteDesktopViewState::Failed | RemoteDesktopViewState::Disconnected
                )
            {
                let _ = self.remote_desktop.manager.close_detached(id);
                let _ = self.remote_desktop.vnc_manager.close_detached(id);
                let _ = self.remote_desktop.spice_manager.close_detached(id);
            }
        }
        self.drive_rdp_pointer_flush();
        self.flush_pending_remote_cursor_repaint(cx);
        #[cfg(windows)]
        let mut dirty = {
            let dialog_open =
                window.has_active_nya_dialog(cx) || nyaterm_ui::nya_popup_is_active(window, cx);
            let overlay = self.native_rdp_overlay_state(dialog_open, cx);
            let visible_tab_roots = self.native_rdp_visible_tab_roots();
            let mut dirty =
                self.drive_native_rdp_sessions(window, &visible_tab_roots, overlay.obscured, cx);
            // A popup presented on the native overlay surface composes above the
            // page instead of covering it, so only one painted in the window
            // scene still forces the page to step aside.
            let browser_dialog = window.has_active_nya_dialog(cx)
                || nyaterm_ui::nya_popup_obscures_native_surface(window, cx);
            let browser_obscured = self.browser_surface_obscured(browser_dialog, cx);
            dirty |= self.drive_browser_tabs(window, browser_obscured, cx);
            dirty
        };
        #[cfg(not(windows))]
        let mut dirty = false;
        // Browser tabs drive on every platform that can host a webview. The RDP
        // overlay above is Windows-only, so everyone else asks the shared root
        // state: a dialog, a popup, or an overlay that blocks workspace focus
        // (quick switch, screen lock, the quit confirmation) covers the page,
        // and a native child window cannot be painted over, so it has to go.
        #[cfg(not(windows))]
        if nyaterm_core::browser::platform_supports_embedded(nyaterm_core::browser::host_platform())
        {
            let dialog =
                window.has_active_nya_dialog(cx) || nyaterm_ui::nya_popup_is_active(window, cx);
            let obscured = self.browser_surface_obscured(dialog, cx);
            dirty |= self.drive_browser_tabs(window, obscured, cx);
        }
        dirty |= self.drive_deferred_rdp_starts(cx);
        dirty |= self.drive_rdp_resize_debounce();
        self.drive_spice_resize();
        dirty |= self.drive_rdp_reconnects(cx);
        dirty |= self.drive_resume_probes(cx);
        self.settle_remote_desktop_restore(cx);
        dirty |= self.drive_remote_desktop_window_input(window, cx);
        self.report_rdp_metrics();
        dirty
    }

    fn drive_remote_desktop_window_input(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drive_managed_rdp_clipboard(window, cx);
        if cx
            .active_window()
            .is_some_and(|active| active != window.window_handle())
        {
            return false;
        }
        self.sync_rdp_keyboard_capture(window);
        if !window.is_window_active() {
            return false;
        }
        self.poll_active_rdp_clipboard(window, cx)
    }

    pub(super) fn apply_vnc_control_event(
        &mut self,
        session_id: &str,
        event: VncRuntimeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            VncRuntimeEvent::ServerKeyRequest(request) => self.handle_vnc_key_request(request, cx),
            VncRuntimeEvent::ServerKeyAuthenticated(request) => {
                let previous = self
                    .remote_desktop
                    .sessions
                    .get(session_id)
                    .and_then(|session| session.vnc_trust_previous.clone());
                if let Some(trust) = self.remote_desktop.vnc_manager.trust_state(session_id) {
                    self.submit_store_request(
                        0,
                        nyaterm_store::store_mutation(StoreDomain::Security, move |store| {
                            trust
                                .commit_if_current(&request, |current| {
                                    store.remember_vnc_known_host_if_current(
                                        &request.host,
                                        request.port,
                                        &request.sha256_fingerprint,
                                        previous.as_deref(),
                                        current,
                                    )
                                })
                                .transpose()
                                .map(|_| ())
                        }),
                        |_, _, _| {},
                        cx,
                    );
                }
            }

            VncRuntimeEvent::State { state, message, .. } => {
                let vnc_server_capabilities = vnc_capabilities_for_state(
                    &state,
                    self.remote_desktop
                        .vnc_manager
                        .server_capabilities(session_id),
                );
                let state = RemoteDesktopViewState::from(&state);
                if remote_state_clears_input(&state)
                    && let Some(input) = self.remote_desktop.inputs.get(session_id)
                {
                    input.update(cx, |input, cx| input.clear(cx));
                }
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    if remote_state_clears_input(&state) {
                        session.keys = Default::default();
                        session.modifiers = Default::default();
                    }
                    if state != RemoteDesktopViewState::Connected {
                        session.vnc_key_request = None;
                    }
                    session.vnc_server_capabilities = vnc_server_capabilities;
                    session.set_state(state);
                }
                if let Some(message) = message {
                    self.shell.set_status(message);
                }
            }
            VncRuntimeEvent::Frame {
                event:
                    RdpFrameEvent::Reset {
                        epoch,
                        width,
                        height,
                    },
                ..
            } => {
                self.reset_vnc_surface(session_id, epoch, width, height, window);
            }
            VncRuntimeEvent::Frame { .. } => {}
            VncRuntimeEvent::Clipboard { text, .. } => {
                if self.remote_desktop_input_session(window) == Some(session_id)
                    && cx
                        .active_window()
                        .is_none_or(|active| active == window.window_handle())
                {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        ClipboardItem::new_string(text),
                    );
                }
            }
            VncRuntimeEvent::Error { error, fatal, .. } => {
                if fatal && error.kind == nyaterm_remote_desktop::VncErrorKind::ResourceExhausted {
                    self.stop_remote_desktop_uploads(
                        session_id,
                        window,
                        RdpErrorKind::ResourceExhausted,
                        error.message.clone(),
                    );
                }
                let retry = fatal
                    && matches!(
                        error.kind,
                        nyaterm_remote_desktop::VncErrorKind::Timeout
                            | nyaterm_remote_desktop::VncErrorKind::HelperCrashed
                    )
                    && self.schedule_vnc_helper_reconnect(session_id);
                // A server that asks for credentials the session does not hold is not a
                // dead end: ask for a password instead of parking a failed session. This
                // is what keeps an `auto` connection working when the server actually
                // demands VNC authentication. The helper checks the effective credentials,
                // including inherited passwords; generic authentication errors never
                // prompt (NyaTerm issue #1046).
                let prompt = fatal
                    && !retry
                    && error.kind == nyaterm_remote_desktop::VncErrorKind::Authentication
                    && error.password_required
                    && self.vnc_auth_failure_accepts_password_prompt(session_id);
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    session.keys = Default::default();
                    session.modifiers = Default::default();
                    session.vnc_server_capabilities = None;
                    session.vnc_key_request = None;
                    if retry {
                        session.error = Some(error.into());
                    } else if !prompt {
                        set_remote_view_error(session, error.into());
                    }
                }
                if prompt {
                    self.prompt_remote_desktop_password(session_id, false, cx);
                }
            }
        }
    }

    /// Whether the session is a VNC launch that can still be authenticated by asking.
    fn vnc_auth_failure_accepts_password_prompt(&self, session_id: &str) -> bool {
        self.session.metadata(session_id).is_some_and(|metadata| {
            matches!(
                &metadata.launch_config,
                crate::models::SessionLaunchConfig::Vnc(config)
                    if super::lifecycle::vnc_auth_failure_accepts_password_prompt(config)
            )
        })
    }

    pub(super) fn report_rdp_metrics(&mut self) {
        if !self.remote_desktop.metrics_enabled {
            return;
        }
        let now = Instant::now();
        if now.saturating_duration_since(self.remote_desktop.metrics_last_report)
            < METRICS_REPORT_INTERVAL
        {
            return;
        }
        let mut presentation =
            nyaterm_remote_desktop::presentation::RemotePresentationMetrics::default();
        for id in self.remote_desktop.sessions.keys() {
            if let Some(metrics) = self.remote_desktop.manager.presentation_metrics(id) {
                presentation.rectangles += metrics.rectangles;
                presentation.completed_updates += metrics.completed_updates;
                presentation.publications += metrics.publications;
                presentation.replaced_publications += metrics.replaced_publications;
                presentation.packed_bytes += metrics.packed_bytes;
                presentation.compose_nanoseconds = presentation
                    .compose_nanoseconds
                    .saturating_add(metrics.compose_nanoseconds);
                presentation.ingress_items_high_water += metrics.ingress_items_high_water;
                presentation.ingress_bytes_high_water += metrics.ingress_bytes_high_water;
                presentation.ingress_blocked_nanoseconds = presentation
                    .ingress_blocked_nanoseconds
                    .saturating_add(metrics.ingress_blocked_nanoseconds);
            }
        }
        tracing::debug!(
            active_sessions = self.remote_desktop.sessions.len(),
            control_events = self.remote_desktop.metrics_control_events,
            frame_updates = self.remote_desktop.metrics_frame_updates,
            rdp_rectangles = presentation.rectangles,
            rdp_completed_updates = presentation.completed_updates,
            rdp_publications = presentation.publications,
            rdp_replaced_publications = presentation.replaced_publications,
            rdp_packed_bytes = presentation.packed_bytes,
            rdp_compose_ns = presentation.compose_nanoseconds,
            rdp_ingress_items_high_water = presentation.ingress_items_high_water,
            rdp_ingress_bytes_high_water = presentation.ingress_bytes_high_water,
            rdp_ingress_blocked_ns = presentation.ingress_blocked_nanoseconds,
            "RDP runtime metrics"
        );
        self.remote_desktop.metrics_last_report = now;
        self.remote_desktop.metrics_control_events = 0;
        self.remote_desktop.metrics_frame_updates = 0;
    }

    pub(super) fn apply_rdp_control_event(
        &mut self,
        session_id: &str,
        event: RdpRuntimeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            RdpRuntimeEvent::State { state, message, .. } => {
                if !matches!(state, RdpSessionState::Connected) {
                    self.revoke_rdp_clipboard(Some(session_id), cx);
                }

                let server_capabilities = matches!(state, RdpSessionState::Connected)
                    .then(|| self.remote_desktop.manager.server_capabilities(session_id))
                    .flatten();
                let view_state = rdp_view_state(&state);
                if remote_state_clears_input(&view_state)
                    && let Some(input) = self.remote_desktop.inputs.get(session_id)
                {
                    input.update(cx, |input, cx| input.clear(cx));
                }
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    if remote_state_clears_input(&view_state) {
                        session.keys = Default::default();
                        session.modifiers = Default::default();
                    }
                    if should_disable_dynamic_resize_after_state(
                        &state,
                        session.last_resize_sent_at,
                        Instant::now(),
                    ) {
                        session.dynamic_resize_disabled = true;
                        session.pending_resize = None;
                    }
                    if let RdpSessionState::Failed(error) = &state {
                        session.error = Some(error.clone().into());
                    }
                    if matches!(
                        view_state,
                        RemoteDesktopViewState::Failed | RemoteDesktopViewState::Disconnected
                    ) {
                        session.redirection.cancel();
                        session.certificate_request = None;
                    }
                    session.server_capabilities = server_capabilities;
                    session.set_state(view_state);
                }
                if let Some(message) = message {
                    self.shell.set_status(message);
                }
                if matches!(
                    state,
                    RdpSessionState::Disconnected | RdpSessionState::Failed(_)
                ) {
                    self.stop_rdp_clipboard_jobs(session_id, cx);
                }
            }
            RdpRuntimeEvent::Frame {
                event:
                    RdpFrameEvent::Reset {
                        epoch,
                        width,
                        height,
                    },
                ..
            } => {
                self.reset_rdp_framebuffer(
                    session_id,
                    epoch,
                    width,
                    height,
                    RDP_FRAMEBUFFER_LIMITS,
                    window,
                );
            }
            RdpRuntimeEvent::Frame { .. } => {}
            RdpRuntimeEvent::Cursor { event, .. } => {
                self.apply_remote_cursor_batch(session_id, vec![event], window);
            }
            RdpRuntimeEvent::ManagedClipboard { event, .. } => {
                self.drive_managed_rdp_clipboard(window, cx);
                if let Some(worker) = &self.remote_desktop.clipboard_worker
                    && !worker.receive(session_id, event)
                {
                    self.revoke_rdp_clipboard(Some(session_id), cx);
                    self.shell
                        .set_status("RDP clipboard queue is full; copy again to retry");
                }
            }
            RdpRuntimeEvent::Clipboard { .. } => {
                // Managed sessions publish only through the background worker.
            }
            RdpRuntimeEvent::ClipboardTransfer { mut progress, .. } => {
                if self
                    .remote_desktop
                    .clipboard_worker
                    .as_ref()
                    .and_then(|worker| worker.owner())
                    .as_deref()
                    != Some(session_id)
                    && matches!(progress.status, RdpClipboardTransferStatus::Running)
                {
                    progress.status = RdpClipboardTransferStatus::Cancelled;
                    progress.error = Some("RDP clipboard ownership ended".into());
                }
                let status = match progress.status {
                    RdpClipboardTransferStatus::Running => TransferJobStatus::Running,
                    RdpClipboardTransferStatus::Completed => TransferJobStatus::Completed,
                    RdpClipboardTransferStatus::Failed => TransferJobStatus::Failed,
                    RdpClipboardTransferStatus::Cancelled => TransferJobStatus::Cancelled,
                };
                let sample = SftpTransferProgress {
                    phase: None,
                    remote_path: "RDP clipboard".to_string(),
                    local_path: std::path::PathBuf::new(),
                    bytes_transferred: progress.transferred_bytes,
                    total_bytes: Some(progress.total_bytes),
                    item_count_completed: Some(progress.completed_files),
                    item_count_total: Some(progress.total_files),
                };
                if let Some(job) = self.transfer.transfer_job_mut(&progress.id) {
                    if job.status != TransferJobStatus::Cancelled {
                        job.status = status;
                        job.detail = progress.error.unwrap_or_default();
                    }
                    job.update_progress(sample);
                } else {
                    self.transfer.enqueue_transfer_job(TransferJobState {
                        source_type: None,
                        id: progress.id,
                        session_id: Some(session_id.to_string()),
                        kind: TransferJobKind::RdpClipboard {
                            file_name: progress.name.clone(),
                        },
                        status,
                        detail: progress.error.unwrap_or_default(),
                        created_at_ms: TransferJobState::now_ms(),
                        display_name: progress.name,
                        entries: Vec::new(),
                        summary: None,
                        progress: Some(sample),
                        control: None,
                        speed: Default::default(),
                    });
                }
                self.defer_transfer_panel_snapshot_flush(cx);
            }
            RdpRuntimeEvent::RedirectRequest(request) => {
                self.handle_rdp_redirect_request(session_id, request, cx);
            }
            RdpRuntimeEvent::CertificateRequest(request) => {
                self.handle_rdp_certificate_request(session_id, request, cx);
            }
            RdpRuntimeEvent::Capability { capability, .. } => {
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    session.capability = Some(capability);
                }
                if capability == RdpCapability::DynamicResizeUnavailable {
                    self.shell
                        .set_status("RDP server does not support dynamic resize".to_string());
                }
            }
            RdpRuntimeEvent::Error { error, fatal, .. } => {
                if fatal && error.kind == RdpErrorKind::ResourceExhausted {
                    self.stop_remote_desktop_uploads(
                        session_id,
                        window,
                        error.kind,
                        error.message.clone(),
                    );
                }
                if fatal {
                    self.stop_rdp_clipboard_jobs(session_id, cx);
                }
                // Restarting can replace the view state. Retire this attempt before
                // recovery so its error and cancellation never reach the replacement.
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    session.error = Some(error.clone().into());
                    if fatal {
                        session.redirection.cancel();
                        session.certificate_request = None;
                        session.keys = Default::default();
                        session.modifiers = Default::default();
                        session.server_capabilities = None;
                    }
                }
                let should_reconnect = fatal && self.schedule_rdp_reconnect(session_id, &error);
                // A server that demands CredSSP rejects the negotiation before any
                // password is checked. Recover by turning NLA on for this session
                // instead of showing an unreadable "enhanced RDP security" failure.
                // The standard-security-only mismatch is the opposite condition and
                // is deliberately excluded: flipping NLA on there would replay the
                // exact negotiation the server just rejected (see #1451).
                let retried_with_nla = fatal
                    && !should_reconnect
                    && rdp_error_should_retry_with_nla(&error.message)
                    && self.retry_rdp_with_nla(session_id, cx);
                if fatal
                    && !should_reconnect
                    && !retried_with_nla
                    && let Some(session) = self.remote_desktop.sessions.get_mut(session_id)
                {
                    session.set_state(RemoteDesktopViewState::Failed);
                    cancel_rdp_reconnect_schedule(session);
                }
                if !should_reconnect && !retried_with_nla {
                    let auth_disabled = self.rdp_session_auth_disabled(session_id);
                    self.shell
                        .set_status(format_rdp_error(&error, auth_disabled));
                }
            }
        }
    }
}

pub(super) fn set_rdp_view_error(
    session: &mut crate::features::remote_desktop::state::RemoteDesktopSessionState,
    kind: RdpErrorKind,
    message: String,
) {
    let error = RdpError::new(kind, message);
    session.error = Some(error.into());
    session.set_state(RemoteDesktopViewState::Failed);
}

pub(super) fn set_remote_view_error(
    session: &mut crate::features::remote_desktop::state::RemoteDesktopSessionState,
    error: RemoteDesktopError,
) {
    session.error = Some(error);
    session.set_state(RemoteDesktopViewState::Failed);
}

pub(super) fn vnc_capabilities_for_state(
    state: &VncSessionState,
    capabilities: Option<VncServerCapabilities>,
) -> Option<VncServerCapabilities> {
    matches!(state, VncSessionState::Connected)
        .then_some(capabilities)
        .flatten()
}

pub(super) fn remote_state_clears_input(state: &RemoteDesktopViewState) -> bool {
    matches!(
        state,
        RemoteDesktopViewState::Reconnecting
            | RemoteDesktopViewState::Disconnecting
            | RemoteDesktopViewState::Disconnected
            | RemoteDesktopViewState::Failed
    )
}

pub(super) fn rdp_view_state(state: &RdpSessionState) -> RemoteDesktopViewState {
    state.into()
}
/// How long before the next remote-desktop maintenance pass.
///
/// A waiting pointer move gets `POINTER_MOVE_INTERVAL`, because that is the interval
/// its own send is budgeted against and a late flush is a visibly late cursor.
/// Everything else is happy on the coarser maintenance cadence.
pub(super) fn remote_desktop_periodic_delay(
    pointer_flush_pending: bool,
    cursor_repaint_pending: bool,
) -> Duration {
    if pointer_flush_pending || cursor_repaint_pending {
        POINTER_MOVE_INTERVAL
    } else {
        MAINTENANCE_INTERVAL
    }
}
