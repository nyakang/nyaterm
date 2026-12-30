use std::collections::HashSet;

use gpui::{
    Bounds, Context, IntoElement, ParentElement as _, Pixels, Styled as _, canvas, div, rgb,
};
use nyaterm_i18n::t;
use nyaterm_remote_desktop::activex::{
    NativeRdpConnectionEvent, NativeRdpDisconnectInfo, NativeRdpRect, NativeRdpSessionDetails,
};
use nyaterm_remote_desktop::{RdpError, RdpErrorKind, RemoteDesktopViewState};
use nyaterm_windows_rdp::NativeRdpControl;
use raw_window_handle::RawWindowHandle;

use crate::features::NyaTermApp;

use super::runtime::fit_window_display_metrics;
use super::state::{RemoteDesktopSessionState, native_rdp_state_is_displayable};

impl NyaTermApp {
    pub(in crate::features) fn hide_native_rdp_for_lock(&mut self) {
        for session in self.remote_desktop.sessions.values_mut() {
            if let Some(native) = session.native_rdp.as_mut() {
                native.set_local_input(true, false);
                native.set_visible(false);
            }
        }
    }

    pub(super) fn native_rdp_view(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let app = cx.entity();
        // A GPUI layer below the ActiveX child window is invisible while the
        // control paints its own black surface during negotiation. Lift the
        // status text into the native overlay scene so it sits above that child
        // window, and only while the session is still connecting: once logged
        // on, the real desktop must show through unobstructed.
        let connecting = self
            .remote_desktop
            .sessions
            .get(&session_id)
            .is_some_and(native_connecting_overlay_visible);
        let mut view = div().size_full().relative().bg(rgb(0x101010)).child(
            canvas(
                move |bounds, window, cx| {
                    let clipped = bounds
                        .intersect(&Bounds::new(gpui::Point::default(), window.viewport_size()));
                    let app = app.clone();
                    let session_id = session_id.clone();
                    let scale = window.scale_factor();
                    window.defer(cx, move |_, cx| {
                        app.update(cx, |this, cx| {
                            this.update_rdp_viewport(&session_id, clipped, scale, cx);
                        });
                    });
                    bounds
                },
                |_, _, _, _| {},
            )
            .size_full(),
        );
        if connecting {
            view = view.child(nyaterm_ui::nya_passive_overlay(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0x999999))
                    .child(nyaterm_i18n::t!("remoteDesktop.connecting").to_string()),
            ));
        }
        view.into_any_element()
    }

    fn ensure_native_rdp(
        &mut self,
        session_id: &str,
        rect: NativeRdpRect,
        parent: isize,
        overlay: NativeRdpOverlayState,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() || self.remote_desktop.native_shutting_down {
            return;
        }
        let Some(session) = self.remote_desktop.sessions.get_mut(session_id) else {
            return;
        };
        if let Some(native) = session.native_rdp.as_mut() {
            native.set_bounds(rect);
            native.set_local_input(overlay.obscured, overlay.restore_focus);
            native.set_visible(native_rdp_surface_visible(true, true, session.state));
            return;
        }
        let Some(mut config) = session.native_rdp_config.take() else {
            return;
        };
        if config.display.mode == nyaterm_remote_desktop::RdpDisplayMode::FitWindow {
            let (width, height) = fit_native_desktop_dimensions(rect);
            config.display.width = width;
            config.display.height = height;
            config.display.desktop_scale_factor = rect.scale_percent;
        }
        match NativeRdpControl::create(parent, rect, &config) {
            Ok(mut native) => {
                native.set_visible(true);
                native.set_local_input(overlay.obscured, overlay.restore_focus);
                session.native_rdp = Some(native);
                session.set_state(RemoteDesktopViewState::Connecting);
                session.native_surface_ready = false;
                session.error = None;
                self.ensure_presentation_clock(cx);
            }
            Err(message) => {
                session.set_state(RemoteDesktopViewState::Failed);
                session.error = Some(RdpError::new(RdpErrorKind::Unsupported, message).into());
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn native_rdp_overlay_state(
        &mut self,
        dialog_open: bool,
        cx: &mut Context<Self>,
    ) -> NativeRdpOverlayState {
        NativeRdpOverlayState {
            obscured: dialog_open || self.root_overlay_visibility(cx).obscures_native_surface(),
            restore_focus: false,
        }
    }

    pub(in crate::features) fn native_rdp_session_details(
        &self,
        session_id: &str,
    ) -> Option<NativeRdpSessionDetails> {
        self.remote_desktop
            .sessions
            .get(session_id)?
            .native_rdp
            .as_ref()
            .map(NativeRdpControl::session_details)
    }

    pub(in crate::features) fn native_rdp_visible_tab_roots(&self) -> HashSet<String> {
        if self.security.screen_locked() {
            return HashSet::new();
        }
        if self.shell.pane_focus_mode() {
            return self
                .active_workspace_tab()
                .filter(|key| crate::models::WorkspaceTabId::from_layout_key(key).is_session())
                .filter(|id| !self.shell.session_tab_is_hidden(id))
                .into_iter()
                .collect();
        }
        self.visible_terminal_session_ids()
            .into_iter()
            .filter(|id| !self.shell.session_tab_is_hidden(id))
            .map(str::to_string)
            .collect()
    }

    /// Shared native-window scope policy; performs no ActiveX operation.
    pub(in crate::features) fn sync_native_child_surface_scope(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let needs_native = self.native_surface_needed();
        if needs_native {
            if let Err(error) = nyaterm_ui::enable_native_child_overlays(window) {
                tracing::warn!(
                    %error,
                    "native child surface overlays unavailable"
                );
                for session in self.remote_desktop.sessions.values_mut() {
                    if session.native_rdp_config.take().is_some() || session.native_rdp.is_some() {
                        session.native_rdp = None;
                        session.set_state(RemoteDesktopViewState::Failed);
                        session.error = Some(RdpError::new(RdpErrorKind::Unsupported,
                            format!("Windows Native presentation unavailable: {error}. Switch to Builtin manually.")).into());
                    }
                }
                // Builtin and ordinary GPUI presentation remain usable after a
                // composition failure. Native owners are retired outside this borrow.
                let _ = window.set_native_child_surface_mode(false);
                // Menus go back to the window scene: an overlay layer without an
                // overlay window is a menu nobody can see.
                self.set_title_menu_above_native(false, cx);
                return true;
            }
            // The scope is up, so a menu can be presented above the child instead
            // of forcing the page to step aside for it.
            self.set_title_menu_above_native(true, cx);
        } else {
            // A native presentation scope must not outlive the surfaces that need
            // it. Left on, it keeps the owned input popup (raised to `HWND_TOP` on
            // every frame) and its low-level mouse hook above every other
            // top-level window. A later modal child window - for example the
            // connection editor opened after the remote session was closed -
            // would then never receive input: the popup forwards its clicks to
            // the disabled owner window and takes foreground focus back, which
            // makes the whole application look unresponsive. Disabling the scope
            // drops the popup and the hook and restores ordinary GPUI
            // composition for the next session.
            let _ = window.set_native_child_surface_mode(false);
            self.set_title_menu_above_native(false, cx);
        }
        false
    }

    pub(super) fn drive_native_rdp_sessions(
        &mut self,
        window: &mut gpui::Window,
        visible_tab_roots: &HashSet<String>,
        obscured: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.remote_desktop.native_shutting_down {
            return false;
        }
        // ActiveX fullscreen is the main window's native fullscreen mode, so
        // native child presentation is always driven from that window.
        // Any other window lacks `native_child_surfaces`, and failing to enable
        // overlays there would fail every native session.
        if self
            .shell
            .main_window()
            .is_some_and(|main| gpui::AnyWindowHandle::from(main) != window.window_handle())
        {
            return false;
        }
        if self.sync_native_child_surface_scope(window, cx) {
            return true;
        }
        let visible: HashSet<String> = self
            .remote_desktop
            .sessions
            .iter()
            .filter(|(id, _)| visible_tab_roots.contains(&self.tab_root_for_session(id)))
            .map(|(id, _)| id.clone())
            .collect();
        // A restored background tab still needs a running session. Its saved
        // dimensions are used after the same bounded layout wait as IronRDP;
        // it stays hidden until the tab has a visible panel.
        if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            let pending: Vec<_> = self
                .remote_desktop
                .sessions
                .iter()
                .filter_map(|(id, session)| {
                    session.native_rdp_config.as_ref().map(|config| {
                        let rect = session
                            .viewport
                            .map(|bounds| native_phys_rect(bounds, window.scale_factor()))
                            .unwrap_or(NativeRdpRect {
                                x: 0,
                                y: 0,
                                width: config.display.width as i32,
                                height: config.display.height as i32,
                                scale_percent: (window.scale_factor() * 100.)
                                    .round()
                                    .clamp(100., 500.)
                                    as u32,
                            });
                        (id.clone(), rect)
                    })
                })
                .collect();
            for (id, rect) in pending {
                self.ensure_native_rdp(
                    &id,
                    rect,
                    handle.hwnd.get(),
                    NativeRdpOverlayState {
                        obscured,
                        restore_focus: true,
                    },
                    cx,
                );
            }
        }
        let mut dirty = false;
        let details_open = self.session.dialog_session_info_is_open();
        let active_session = self.session.active_id().map(str::to_string);
        let mut display_warning = None;
        let mut fullscreen_toggles = Vec::new();
        let mut reconnect_requests = Vec::new();
        for (id, session) in &mut self.remote_desktop.sessions {
            let Some(native) = session.native_rdp.as_mut() else {
                continue;
            };
            let details_changed = native.take_details_changed();
            dirty |= details_changed && details_open;
            if details_changed && let Some(message) = native.session_details().status_text {
                display_warning = Some(message);
            }
            if let Some(bounds) = session.viewport {
                native.set_bounds(native_phys_rect(bounds, window.scale_factor()));
            }
            native.set_visible(native_rdp_surface_visible(
                window.is_visible(),
                visible.contains(id),
                session.state,
            ));
            native.set_local_input(obscured, active_session.as_deref() == Some(id.as_str()));
            let events: Vec<_> = std::iter::from_fn(|| native.poll_connection()).collect();
            for event in events {
                // A transport loss is retryable; a server-side session end is
                // deliberately not, so two clients do not chase each other.
                let retry_error = match &event {
                    NativeRdpConnectionEvent::Disconnected(info) => {
                        let kind = native_disconnect_error_kind(info);
                        retryable_native_error_kind(kind)
                            .then(|| RdpError::new(kind, native_disconnect_message(info)))
                    }
                    NativeRdpConnectionEvent::Failed(error) => {
                        retryable_native_error_kind(error.kind).then(|| error.clone())
                    }
                    _ => None,
                };
                if matches!(event, NativeRdpConnectionEvent::ToggleFullscreen)
                    && active_session.as_deref() == Some(id.as_str())
                {
                    fullscreen_toggles.push(id.clone());
                } else {
                    apply_native_connection_event(session, event);
                    if let Some(error) = retry_error {
                        reconnect_requests.push((id.clone(), error));
                    }
                }
                dirty = true;
            }
        }
        // The ActiveX child HWND consumes Ctrl+Shift+Alt+F11 before GPUI sees
        // it. Toggle after the session borrow ends so the main window can enter
        // or leave native fullscreen.
        for id in fullscreen_toggles {
            if self.has_remote_desktop_fullscreen() {
                self.exit_remote_desktop_fullscreen(cx);
            } else {
                self.toggle_remote_desktop_fullscreen(&id, window, cx);
            }
        }
        if let Some(message) = display_warning {
            self.shell.set_status(message);
            dirty = true;
        }
        for (id, error) in reconnect_requests {
            dirty |= self.schedule_rdp_reconnect(&id, &error);
        }
        dirty
    }
}

/// Retry only documented transport failures. Server session termination,
/// administrative policy, logoff and unknown reasons must not reopen a session.
fn native_disconnect_error_kind(info: &NativeRdpDisconnectInfo) -> RdpErrorKind {
    match info.extended_reason {
        Some(3 | 4) => RdpErrorKind::Timeout,
        Some(0) | None => match info.basic_reason {
            Some(260 | 264 | 516 | 520 | 772 | 776 | 1288) => RdpErrorKind::Transport,
            _ => RdpErrorKind::Session,
        },
        Some(_) => RdpErrorKind::Session,
    }
}

fn retryable_native_error_kind(kind: RdpErrorKind) -> bool {
    matches!(
        kind,
        RdpErrorKind::Timeout
            | RdpErrorKind::ConnectionRefused
            | RdpErrorKind::Tls
            | RdpErrorKind::Transport
    )
}

// Shared by the native event drain and restore/lifecycle regression tests.
pub(super) fn apply_native_connection_event(
    session: &mut RemoteDesktopSessionState,
    event: NativeRdpConnectionEvent,
) {
    // Any control event is evidence the post-wake probe is unnecessary.
    session.resume_probe_at = None;
    match event {
        // Surface readiness hides the overlay before authentication completes.
        NativeRdpConnectionEvent::SurfaceReady => {
            session.native_surface_ready = true;
        }
        NativeRdpConnectionEvent::SurfaceUsable => {
            if matches!(
                session.state,
                RemoteDesktopViewState::Connecting | RemoteDesktopViewState::Reconnecting
            ) {
                session.set_state(RemoteDesktopViewState::Connected);
                session.native_surface_ready = true;
            }
        }
        NativeRdpConnectionEvent::Connected => {
            session.set_state(RemoteDesktopViewState::Connected);
            session.native_surface_ready = true;
            session.error = None;
        }
        NativeRdpConnectionEvent::Reconnecting => {
            session.set_state(RemoteDesktopViewState::Reconnecting);
            session.native_surface_ready = false;
        }
        NativeRdpConnectionEvent::Disconnected(info) => {
            session.set_state(RemoteDesktopViewState::Failed);
            session.error = Some(
                RdpError::new(
                    native_disconnect_error_kind(&info),
                    native_disconnect_message(&info),
                )
                .into(),
            );
            session.native_surface_ready = false;
        }
        NativeRdpConnectionEvent::Failed(error) => {
            session.set_state(RemoteDesktopViewState::Failed);
            session.error = Some(error.into());
            session.native_surface_ready = false;
        }
        // Handled by the event drain, which owns the window and fullscreen
        // state. Reaching this helper is harmless.
        NativeRdpConnectionEvent::ToggleFullscreen => {}
    }
    if !native_rdp_state_is_displayable(session.state)
        && let Some(native) = session.native_rdp.as_mut()
    {
        native.request_shutdown();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) struct NativeRdpOverlayState {
    pub obscured: bool,
    pub restore_focus: bool,
}

/// The connecting overlay must only cover the surface before it is operable.
/// Once `SurfaceReady` arrived, the remote desktop shows through even though
/// OnLoginComplete may never arrive (xrdp logs on inside the remote session).
fn native_connecting_overlay_visible(session: &RemoteDesktopSessionState) -> bool {
    session.state == RemoteDesktopViewState::Connecting && !session.native_surface_ready
}

fn native_rdp_surface_visible(
    window_visible: bool,
    tab_visible: bool,
    state: RemoteDesktopViewState,
) -> bool {
    window_visible && tab_visible && native_rdp_state_is_displayable(state)
}

fn native_disconnect_message(info: &NativeRdpDisconnectInfo) -> String {
    if let Some(description) = info
        .description
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return description.to_string();
    }
    match info.extended_reason {
        Some(5) => t!("remoteDesktop.nativeTakenOver").to_string(),
        Some(3 | 4) => t!("remoteDesktop.nativeTimedOut").to_string(),
        // ActiveX reports API-initiated logoff as 2 and user logoff as 12.
        Some(2 | 12) => t!("remoteDesktop.nativeLoggedOff").to_string(),
        Some(7..=9) => t!("remoteDesktop.nativeDenied").to_string(),
        Some(0) | None => match info.basic_reason {
            Some(3) => t!("remoteDesktop.nativeTakenOverByServer").to_string(),
            Some(2) => t!("remoteDesktop.nativeEndedByRemoteUser").to_string(),
            Some(0) | None => t!("remoteDesktop.nativeEndedUnexpectedly").to_string(),
            Some(code) => t!("remoteDesktop.nativeDisconnectedReason", code = code).to_string(),
        },
        Some(code) => t!("remoteDesktop.nativeEndedReason", code = code).to_string(),
    }
}

fn native_phys_rect(bounds: Bounds<Pixels>, scale: f32) -> NativeRdpRect {
    let metrics = fit_window_display_metrics(bounds, scale);
    NativeRdpRect {
        x: (f32::from(bounds.origin.x) * scale).round() as i32,
        y: (f32::from(bounds.origin.y) * scale).round() as i32,
        width: (f32::from(bounds.size.width) * scale)
            .round()
            .clamp(1., 16384.) as i32,
        height: (f32::from(bounds.size.height) * scale)
            .round()
            .clamp(1., 16384.) as i32,
        scale_percent: metrics.desktop_scale_factor,
    }
}

fn fit_native_desktop_dimensions(rect: NativeRdpRect) -> (u32, u32) {
    (
        (rect.width.clamp(200, 8192) as u32) & !1,
        (rect.height.clamp(200, 8192) as u32) & !1,
    )
}

#[cfg(test)]
mod tests {
    use super::{native_disconnect_message, native_rdp_surface_visible};
    use nyaterm_remote_desktop::RemoteDesktopViewState;
    use nyaterm_remote_desktop::activex::NativeRdpDisconnectInfo;

    #[test]
    fn dismissing_an_overlay_never_resurrects_a_hidden_or_failed_tab() {
        use RemoteDesktopViewState::{Connected, Failed};
        assert!(native_rdp_surface_visible(true, true, Connected));
        assert!(!native_rdp_surface_visible(true, false, Connected));
        assert!(!native_rdp_surface_visible(false, true, Connected));
        assert!(!native_rdp_surface_visible(true, true, Failed));
    }

    #[test]
    fn takeover_disconnects_explain_themselves() {
        let info = NativeRdpDisconnectInfo {
            extended_reason: Some(5),
            ..Default::default()
        };
        assert_eq!(
            native_disconnect_message(&info),
            nyaterm_i18n::t!("remoteDesktop.nativeTakenOver").to_string()
        );
    }

    #[test]
    fn api_and_user_logoff_override_basic_reasons_and_blank_descriptions() {
        for extended_reason in [2, 12] {
            let info = NativeRdpDisconnectInfo {
                basic_reason: Some(516),
                extended_reason: Some(extended_reason),
                description: Some("  \t ".into()),
            };
            assert_eq!(
                native_disconnect_message(&info),
                nyaterm_i18n::t!("remoteDesktop.nativeLoggedOff")
            );
            assert!(!super::retryable_native_error_kind(
                super::native_disconnect_error_kind(&info)
            ));
        }
    }

    #[test]
    fn disconnect_messages_localize_every_reason_branch() {
        for (info, expected) in [
            (
                NativeRdpDisconnectInfo {
                    extended_reason: Some(3),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeTimedOut").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    extended_reason: Some(4),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeTimedOut").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    extended_reason: Some(8),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeDenied").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    basic_reason: Some(3),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeTakenOverByServer").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    basic_reason: Some(2),
                    extended_reason: Some(0),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeEndedByRemoteUser").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    basic_reason: Some(0),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeEndedUnexpectedly").to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    basic_reason: Some(99),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeDisconnectedReason", code = 99).to_string(),
            ),
            (
                NativeRdpDisconnectInfo {
                    extended_reason: Some(99),
                    ..Default::default()
                },
                nyaterm_i18n::t!("remoteDesktop.nativeEndedReason", code = 99).to_string(),
            ),
        ] {
            assert_eq!(native_disconnect_message(&info), expected, "{info:?}");
        }

        let described = NativeRdpDisconnectInfo {
            description: Some("server detail".into()),
            extended_reason: Some(5),
            ..Default::default()
        };
        assert_eq!(native_disconnect_message(&described), "server detail");
    }

    #[test]
    fn disconnect_reasons_separate_transport_loss_from_a_server_session_end() {
        use nyaterm_remote_desktop::RdpErrorKind;
        for (extended, expected) in [
            (Some(3), RdpErrorKind::Timeout),
            (Some(4), RdpErrorKind::Timeout),
            (Some(5), RdpErrorKind::Session),
            (Some(12), RdpErrorKind::Session),
        ] {
            let info = NativeRdpDisconnectInfo {
                extended_reason: extended,
                ..Default::default()
            };
            assert_eq!(super::native_disconnect_error_kind(&info), expected);
        }
        let takeover = NativeRdpDisconnectInfo {
            basic_reason: Some(3),
            ..Default::default()
        };
        assert_eq!(
            super::native_disconnect_error_kind(&takeover),
            RdpErrorKind::Session
        );
    }

    #[test]
    fn a_surface_ready_session_is_no_longer_covered_by_the_connecting_overlay() {
        use super::{RemoteDesktopSessionState, native_connecting_overlay_visible};
        let mut session = RemoteDesktopSessionState::default();
        assert!(native_connecting_overlay_visible(&session));
        super::apply_native_connection_event(
            &mut session,
            super::NativeRdpConnectionEvent::SurfaceReady,
        );
        assert!(!native_connecting_overlay_visible(&session));
        assert_eq!(session.state, RemoteDesktopViewState::Connecting);
    }

    #[test]
    fn controller_surface_usability_promotes_the_view_without_reviving_failed_sessions() {
        use super::{
            NativeRdpConnectionEvent, RemoteDesktopSessionState, apply_native_connection_event,
        };
        let mut session = RemoteDesktopSessionState::default();
        apply_native_connection_event(&mut session, NativeRdpConnectionEvent::SurfaceReady);
        assert_eq!(session.state, RemoteDesktopViewState::Connecting);
        apply_native_connection_event(&mut session, NativeRdpConnectionEvent::SurfaceUsable);
        assert_eq!(session.state, RemoteDesktopViewState::Connected);
        apply_native_connection_event(&mut session, NativeRdpConnectionEvent::Connected);
        assert_eq!(session.state, RemoteDesktopViewState::Connected);
        apply_native_connection_event(
            &mut session,
            NativeRdpConnectionEvent::Disconnected(Default::default()),
        );
        apply_native_connection_event(&mut session, NativeRdpConnectionEvent::SurfaceUsable);
        assert_eq!(session.state, RemoteDesktopViewState::Failed);
        assert!(!session.native_surface_ready);
    }
}
