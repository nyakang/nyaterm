use std::time::{Duration, Instant};

use gpui::Modifiers;
use nyaterm_core::ConnectionAuth;
use nyaterm_remote_desktop::{
    CursorPosition, KeyMapper, RdpError, RdpErrorKind, RdpInputEvent, RdpServerCapabilities,
    RemoteDesktopViewState, VncServerCapabilities, VncSessionState,
};
use nyaterm_remote_desktop::{
    VncError, VncErrorKind, VncRuntimeEvent, VncSecurityConfig, VncSecurityMode, VncSessionConfig,
};

use super::{
    MAINTENANCE_INTERVAL, POINTER_MOVE_INTERVAL, RESIZE_DEBOUNCE, cancel_rdp_reconnect_schedule,
    clear_rdp_reconnect_after_frame, defer_rdp_pointer_move, inline_remote_desktop_password,
    rdp_error_is_retryable, rdp_key_modifiers, rdp_reconnect_delay,
    record_remote_cursor_position_if_sent, remote_committed_text_supported,
    remote_cursor_repaint_interval, remote_desktop_authentication_disabled,
    remote_desktop_frame_interval, remote_desktop_password_id, remote_desktop_periodic_delay,
    remote_modifier_transitions, remote_state_clears_input, swap_control_and_platform,
    vnc_auth_failure_accepts_password_prompt, vnc_capabilities_for_state, vnc_input_allowed,
    vnc_keysym_for_key, vnc_retry_requires_password,
};
use crate::features::remote_desktop::state::RemoteDesktopSessionState;

#[test]
fn session_toolbar_remote_actions_follow_runtime_state_and_backend_capabilities() {
    use crate::features::layout::title_bar::definition::TitleMenuCommand;
    use crate::features::layout::title_bar::session_toolbar::SessionToolbarAction;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let root = TestConfigDir::new("nyaterm-session-toolbar-remote-states");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
    app.update(&mut cx, |app, cx| {
        let fullscreen = TitleMenuCommand::SessionToolbarAction {
            session_id: "remote".into(),
            action: SessionToolbarAction::Fullscreen,
        };
        let vnc = VncSessionConfig {
            username: String::new(),
            relay: None,
            name: "VNC fixture".into(),
            host: "127.0.0.1".into(),
            port: 1,
            password: None,
            security: Default::default(),
            display: Default::default(),
            clipboard: Default::default(),
            reconnect: Default::default(),
            shared: true,
            view_only: true,
        };
        for config in [
            SessionLaunchConfig::Rdp(fit_window_rdp_config("RDP fixture").into()),
            SessionLaunchConfig::Vnc(vnc),
        ] {
            let is_rdp = matches!(config, SessionLaunchConfig::Rdp(_));
            app.session.metadata_mut("remote").unwrap().launch_config = config;
            app.remote_desktop.insert_disconnected("remote".into());
            for state in [
                RemoteDesktopViewState::Connecting,
                RemoteDesktopViewState::Connected,
                RemoteDesktopViewState::Reconnecting,
                RemoteDesktopViewState::Disconnecting,
                RemoteDesktopViewState::Failed,
                RemoteDesktopViewState::Disconnected,
            ] {
                app.remote_desktop.sessions.get_mut("remote").unwrap().state = state;
                assert_eq!(
                    app.title_menu_command_enabled(&fullscreen, cx),
                    is_rdp && state == RemoteDesktopViewState::Connected,
                    "{state:?}"
                );
            }
            app.remote_desktop.sessions.get_mut("remote").unwrap().state =
                RemoteDesktopViewState::Connected;
            app.remote_desktop
                .helper_launches
                .insert("remote".into(), "pending".into());
            assert!(!app.title_menu_command_enabled(&fullscreen, cx));
            app.remote_desktop.helper_launches.clear();
            app.remote_desktop.remove_session("remote");
            assert!(!app.title_menu_command_enabled(&fullscreen, cx));
        }
        app.session.metadata_mut("remote").unwrap().launch_config =
            SessionLaunchConfig::Rdp(fit_window_rdp_config("RDP fixture").into());
        app.remote_desktop.insert_disconnected("remote".into());
        app.remote_desktop.fullscreen_session = Some("remote".into());
        assert!(
            app.title_menu_command_enabled(&fullscreen, cx),
            "exit fullscreen remains available after a disconnect"
        );
        app.remote_desktop.fullscreen_session = None;
    });
}

#[test]
fn saved_rdp_retry_rebuilds_target_and_drops_previous_inline_password() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let root = TestConfigDir::new("nyaterm-rdp-retry-current-catalog");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| {
        let mut old = fit_window_rdp_config("Old");
        old.password = Some("old-fixture-password".into());
        let metadata = app.session.metadata_mut("rdp").unwrap();
        metadata.launch_config = SessionLaunchConfig::Rdp(old.into());
        metadata.source_connection_id = Some("saved".into());
        metadata.disconnected = true;
        let saved = serde_json::from_value(serde_json::json!({
            "id":"saved", "name":"Updated", "type":"rdp", "host":"127.0.0.2", "port":3391,
            "username":"updated-user", "backend":"builtin"
        }))
        .unwrap();
        app.connection_state.replace_loaded(vec![saved], vec![]);
        app.remote_desktop.insert_disconnected("rdp".into());
        app.retry_rdp_runtime("rdp", cx);
        let SessionLaunchConfig::Rdp(config) = &app.session.metadata("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        assert_eq!(config.session.host, "127.0.0.2");
        assert_eq!(config.session.port, 3391);
        assert_eq!(config.session.username, "updated-user");
        assert!(config.session.password.is_none());
        assert!(config.session.relay.is_none());
        assert_eq!(app.session.session_order_len(), 1);
    });
}

#[test]
fn saved_rdp_retry_keeps_the_password_entered_in_its_prompt() {
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window};
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    struct EmptyView;
    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    let root = TestConfigDir::new("nyaterm-rdp-retry-prompt-password");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| EmptyView);
        nya_root(view, window, cx)
    });
    cx.update(|window, cx| {
        let handle = window.window_handle().downcast().unwrap();
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            let metadata = app.session.metadata_mut("rdp").unwrap();
            metadata.launch_config =
                SessionLaunchConfig::Rdp(fit_window_rdp_config("Saved").into());
            metadata.source_connection_id = Some("saved".into());
            metadata.disconnected = true;
            let saved = serde_json::from_value(serde_json::json!({
                "id":"saved", "name":"Saved", "type":"rdp", "host":"127.0.0.1",
                "port":0, "backend":"builtin", "display":{"mode":"fit-window"}
            }))
            .unwrap();
            app.connection_state.replace_loaded(vec![saved], vec![]);
            app.remote_desktop.insert_disconnected("rdp".into());
            app.retry_rdp_runtime("rdp", cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    cx.simulate_keystrokes("p a s s");
    let (request_id, attempt) = cx.update(|_, cx| {
        let session = &app.read(cx).remote_desktop.sessions["rdp"];
        (session.start_token.clone(), session.start_attempt.clone())
    });
    let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
    cx.simulate_click(confirm.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let SessionLaunchConfig::Rdp(config) =
            &app.read(cx).session.metadata("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        assert_eq!(config.session.password.as_deref(), Some("pass"));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["rdp"].start_token,
            request_id
        );
        assert!(!attempt.is_cancelled());
    });
}

#[test]
fn deleted_saved_remote_desktop_cancels_automatic_reconnect() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let root = TestConfigDir::new("nyaterm-rdp-retry-deleted");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata_mut("rdp").unwrap();
        metadata.launch_config = SessionLaunchConfig::Rdp(fit_window_rdp_config("Old").into());
        metadata.source_connection_id = Some("deleted".into());
        metadata.disconnected = true;
        app.remote_desktop.insert_disconnected("rdp".into());
        app.remote_desktop
            .sessions
            .get_mut("rdp")
            .unwrap()
            .reconnect_at = Some(Instant::now());
        assert!(app.drive_rdp_reconnects(cx));
        let session = &app.remote_desktop.sessions["rdp"];
        assert_eq!(session.state, RemoteDesktopViewState::Failed);
        assert!(session.reconnect_at.is_none());
        assert!(!app.remote_desktop.blocks_configuration_replacement());
    });
}

#[test]
fn fit_window_connect_waits_for_the_panel_then_asks_for_its_size() {
    use super::start::{RdpStartPlan, plan_rdp_start};
    use nyaterm_remote_desktop::{RdpDisplayConfig, RdpDisplayMetrics, RdpDisplayMode};

    let display = RdpDisplayConfig {
        mode: RdpDisplayMode::FitWindow,
        width: 1920,
        height: 1080,
        ..Default::default()
    };
    assert_eq!(
        plan_rdp_start(&display, None),
        RdpStartPlan::WaitForPanel,
        "the saved 1920x1080 must not be negotiated while the panel is still unknown"
    );

    let measured = RdpDisplayMetrics {
        width: 1403,
        height: 749,
        desktop_scale_factor: 150,
        physical_size_mm: None,
    };
    let RdpStartPlan::Connect(negotiated) = plan_rdp_start(&display, Some(measured)) else {
        panic!("a measured panel is enough to connect");
    };
    assert_eq!((negotiated.width, negotiated.height), (1402, 748));
    assert_eq!(negotiated.desktop_scale_factor, 150);
    assert_eq!(negotiated.mode, RdpDisplayMode::FitWindow);
}

#[test]
fn fixed_size_connect_never_waits_and_never_takes_the_panel_size() {
    use super::start::{RdpStartPlan, plan_rdp_start};
    use nyaterm_remote_desktop::{RdpDisplayConfig, RdpDisplayMetrics, RdpDisplayMode};

    let display = RdpDisplayConfig {
        mode: RdpDisplayMode::Fixed,
        width: 1024,
        height: 768,
        ..Default::default()
    };
    assert_eq!(
        plan_rdp_start(&display, None),
        RdpStartPlan::Connect(display.clone())
    );
    let RdpStartPlan::Connect(negotiated) = plan_rdp_start(
        &display,
        Some(RdpDisplayMetrics {
            width: 2560,
            height: 1440,
            desktop_scale_factor: 200,
            physical_size_mm: None,
        }),
    ) else {
        panic!("a fixed size connects without measuring");
    };
    assert_eq!(negotiated, display);
}

/// A fit-window request carrying the saved 1920x1080, which is the desktop the
/// server must stop being asked for once the panel is known.
fn fit_window_rdp_config(name: &str) -> nyaterm_remote_desktop::RdpSessionConfig {
    use nyaterm_remote_desktop::{
        RdpBackend, RdpCertificatePolicy, RdpClipboardConfig, RdpDisplayConfig, RdpDisplayMode,
        RdpReconnectConfig, RdpSessionConfig,
    };

    RdpSessionConfig {
        relay: None,
        backend: RdpBackend::Builtin,
        windows_authentication: None,
        name: name.into(),
        host: "127.0.0.1".into(),
        port: 1,
        username: String::new(),
        domain: String::new(),
        password: None,
        use_nla: false,
        certificate_policy: RdpCertificatePolicy::default(),
        administrative_session: false,
        display: RdpDisplayConfig {
            mode: RdpDisplayMode::FitWindow,
            width: 1920,
            height: 1080,
            ..Default::default()
        },
        clipboard: RdpClipboardConfig::default(),
        reconnect: RdpReconnectConfig::default(),
        redirection: Default::default(),
    }
}

/// The held connect has to be started by a real layout, because that is the only
/// measurement a connecting tab ever gets: the framebuffer canvas, which reports
/// the same bounds, does not exist until a frame arrives.
#[test]
fn a_drawn_connecting_tab_hands_its_panel_to_the_connect() {
    use gpui::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px,
    };
    use nyaterm_core::test_support::TestTempDir;

    use super::resize::fit_window_display_metrics;
    use crate::features::NyaTermApp;
    use crate::models::SessionLaunchConfig;

    struct PanelHost {
        app: Entity<NyaTermApp>,
        session_id: String,
    }

    impl Render for PanelHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let session_id = self.session_id.clone();
            div().w(px(1_281.)).h(px(721.)).child(
                self.app
                    .update(cx, |app, cx| app.remote_desktop_view(session_id, cx)),
            )
        }
    }

    let root = TestTempDir::new("nyaterm-rdp-panel-measurement");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let session_id = "rdp-panel";
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        session_id,
    );
    let config: crate::models::session::RdpLaunchConfig = fit_window_rdp_config("panel").into();
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.session.metadata_mut(session_id).unwrap().launch_config =
            SessionLaunchConfig::Rdp(config.clone());
        app.remote_desktop.insert_connecting(session_id.to_string());
        app.begin_rdp_runtime(session_id, config, cx);
        assert!(
            app.remote_desktop
                .sessions
                .get(session_id)
                .unwrap()
                .deferred_start
                .is_some(),
            "nothing has drawn the tab yet, so the connect is still held"
        );
    });

    let host_app = app.clone();
    let (_host, ref mut vcx) = cx.add_window_view(move |_, _| PanelHost {
        app: host_app,
        session_id: session_id.to_string(),
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }
    vcx.run_until_parked();

    app.update(&mut cx, |app, _| {
        let session = app.remote_desktop.sessions.get(session_id).unwrap();
        let viewport = session
            .viewport
            .expect("the connecting tab reports the panel it was drawn into");
        assert_eq!(
            (
                f32::from(viewport.size.width),
                f32::from(viewport.size.height)
            ),
            (1_281., 721.),
            "the probe takes the panel's own bounds, not the window's"
        );
        assert!(
            session.deferred_start.is_none(),
            "the frame consumed the held launch request"
        );
        assert_eq!(
            session.last_resize,
            Some(fit_window_display_metrics(viewport, session.viewport_scale_factor).clamped()),
            "the desktop is negotiated from the panel that was drawn"
        );
        assert_ne!(
            session
                .last_resize
                .map(|metrics| (metrics.width, metrics.height)),
            Some((1_920, 1_080)),
            "the saved size must not be the first negotiation"
        );
    });
}

#[test]
fn a_collapsed_pane_is_not_taken_for_a_panel_size() {
    use super::resize::panel_is_measurable;
    use gpui::{Bounds, point, px, size};

    assert!(panel_is_measurable(Bounds::new(
        point(px(0.), px(0.)),
        size(px(1_024.), px(640.))
    )));
    for (width, height) in [(1_024., 20.), (20., 640.), (0., 0.)] {
        assert!(
            !panel_is_measurable(Bounds::new(
                point(px(0.), px(0.)),
                size(px(width), px(height))
            )),
            "a {width}x{height} pane must not negotiate or resize the desktop"
        );
    }
}

#[test]
fn an_unmeasured_panel_holds_the_connect_and_the_first_measurement_sizes_it() {
    use gpui::{Bounds, TestAppContext, point, px, size};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RdpDisplayMetrics;

    use crate::models::SessionLaunchConfig;

    let root = TestTempDir::new("nyaterm-rdp-deferred-start");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let session_id = "rdp-deferred";
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        session_id,
    );
    let config: crate::models::session::RdpLaunchConfig = fit_window_rdp_config("deferred").into();
    app.update(&mut cx, |app, cx| {
        app.session.metadata_mut(session_id).unwrap().launch_config =
            SessionLaunchConfig::Rdp(config.clone());
        app.remote_desktop.insert_connecting(session_id.to_string());
        app.begin_rdp_runtime(session_id, config, cx);
    });
    app.update(&mut cx, |app, _| {
        let session = app.remote_desktop.sessions.get(session_id).unwrap();
        assert!(
            session.deferred_start.is_some(),
            "the connect waits for the panel instead of negotiating the saved size"
        );
        assert!(
            app.remote_desktop.manager.state(session_id).is_none(),
            "nothing was negotiated with the server yet"
        );
    });

    // The first layout of the tab, at 150% window scaling.
    let viewport = Bounds::new(point(px(0.), px(0.)), size(px(1_281.), px(721.)));
    app.update(&mut cx, |app, cx| {
        app.update_rdp_viewport(session_id, viewport, 1.5, cx);
    });
    app.update(&mut cx, |app, _| {
        let session = app.remote_desktop.sessions.get(session_id).unwrap();
        assert!(
            session.deferred_start.is_none(),
            "the measurement consumed the held launch request"
        );
        assert_eq!(
            session.last_resize,
            Some(RdpDisplayMetrics {
                width: 1_922,
                height: 1_082,
                desktop_scale_factor: 150,
                physical_size_mm: None,
            }),
            "the panel desktop is the one being negotiated, not one to be resized to later"
        );
        let negotiated_or_reported = app.remote_desktop.manager.state(session_id).is_some()
            || app.remote_desktop.helper_launches.contains_key(session_id)
            || session.state == RemoteDesktopViewState::Failed;
        assert!(
            negotiated_or_reported,
            "the held request was neither connected nor reported as a failure: state={:?} error={:?}",
            session.state,
            session.error
        );
    });
}

#[test]
fn vnc_auth_retry_without_password_opens_and_cancels_dialog_without_leasing_root() {
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;

    struct EmptyView;
    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    let root = TestTempDir::new("nyaterm-vnc-retry-password-dialog");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "vnc-retry");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| EmptyView);
        nya_root(view, window, cx)
    });
    cx.update(|window, cx| {
        let handle = window.window_handle().downcast().unwrap();
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            app.session.metadata_mut("vnc-retry").unwrap().launch_config =
                SessionLaunchConfig::Vnc(VncSessionConfig {
                    username: String::new(),
                    relay: None,
                    name: "VNC retry".into(),
                    host: "127.0.0.1".into(),
                    port: 5900,
                    password: None,
                    security: VncSecurityConfig {
                        mode: VncSecurityMode::VncAuth,
                    },
                    display: Default::default(),
                    clipboard: Default::default(),
                    reconnect: Default::default(),
                    shared: true,
                    view_only: false,
                });
            app.remote_desktop.insert_disconnected("vnc-retry".into());
            app.retry_rdp_runtime("vnc-retry", cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["vnc-retry"].state,
            RemoteDesktopViewState::Connecting,
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["vnc-retry"].state,
            RemoteDesktopViewState::Disconnected,
        );
    });
}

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

/// A passwordless `auto` connection reaches the server without a prompt. When that
/// server turns out to demand VNC authentication, the failure must ask for a
/// password instead of parking a dead session (NyaTerm issue #1046).
#[test]
fn vnc_authentication_failure_prompts_for_a_missing_password() {
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;

    struct EmptyView;
    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    let root = TestTempDir::new("nyaterm-vnc-auth-prompt");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "vnc-auth");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| EmptyView);
        nya_root(view, window, cx)
    });
    cx.update(|window, cx| {
        let handle = window.window_handle().downcast().unwrap();
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            app.session.metadata_mut("vnc-auth").unwrap().launch_config =
                SessionLaunchConfig::Vnc(VncSessionConfig {
                    username: String::new(),
                    relay: None,
                    name: "VNC auth".into(),
                    host: "127.0.0.1".into(),
                    port: 5900,
                    password: None,
                    security: VncSecurityConfig {
                        mode: VncSecurityMode::Auto,
                    },
                    display: Default::default(),
                    clipboard: Default::default(),
                    reconnect: Default::default(),
                    shared: true,
                    view_only: false,
                });
            app.remote_desktop.insert_connecting("vnc-auth".into());
            app.apply_vnc_control_event(
                "vnc-auth",
                VncRuntimeEvent::Error {
                    session_id: "vnc-auth".into(),
                    error: VncError {
                        password_required: true,
                        ..VncError::new(VncErrorKind::Authentication, "VNC password required")
                    },
                    fatal: true,
                },
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["vnc-auth"].state,
            RemoteDesktopViewState::Connecting,
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["vnc-auth"].state,
            RemoteDesktopViewState::Disconnected,
        );
    });
}

/// A rejected stored password must surface as an error; prompting again for the
/// same credential would loop.
#[test]
fn vnc_authentication_failure_with_a_stored_password_reports_the_error() {
    assert_vnc_authentication_failure_reports_the_error(Some("wrong"), false);
}

#[test]
fn vnc_security_failure_without_a_password_does_not_prompt() {
    assert_vnc_authentication_failure_reports_the_error(None, false);
}

#[test]
fn vnc_rejected_source_connection_password_does_not_prompt() {
    assert_vnc_authentication_failure_reports_the_error(None, true);
}

fn assert_vnc_authentication_failure_reports_the_error(password: Option<&str>, source: bool) {
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;

    struct EmptyView;
    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    let root = TestTempDir::new("nyaterm-vnc-auth-failure");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "vnc-rejected");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| EmptyView);
        nya_root(view, window, cx)
    });
    cx.update(|window, cx| {
        let handle = window.window_handle().downcast().unwrap();
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            app.session
                .metadata_mut("vnc-rejected")
                .unwrap()
                .launch_config = SessionLaunchConfig::Vnc(VncSessionConfig {
                username: String::new(),
                relay: None,
                name: "VNC rejected".into(),
                host: "127.0.0.1".into(),
                port: 5900,
                password: password.map(|value| value.to_string().into()),
                security: VncSecurityConfig {
                    mode: VncSecurityMode::Auto,
                },
                display: Default::default(),
                clipboard: Default::default(),
                reconnect: Default::default(),
                shared: true,
                view_only: false,
            });
            if source {
                let connection: nyaterm_core::SavedConnection =
                    serde_json::from_value(serde_json::json!({
                        "id": "vnc-source", "name": "Source", "type": "vnc", "host": "127.0.0.1",
                        "auth": { "mode": "password", "password": "wrong", "has_password": false }
                    }))
                    .unwrap();
                assert!(inline_remote_desktop_password(connection.auth.as_ref()).is_some());
                app.connection_state
                    .replace_loaded(vec![connection], vec![]);
                app.session
                    .metadata_mut("vnc-rejected")
                    .unwrap()
                    .source_connection_id = Some("vnc-source".into());
                let (effective, password_id) =
                    app.resolve_vnc_restart_config("vnc-rejected").unwrap();
                assert_eq!(
                    effective.password.as_ref().unwrap().expose_secret(),
                    "wrong"
                );
                assert!(password_id.is_none());
                let SessionLaunchConfig::Vnc(original) =
                    &app.session.metadata("vnc-rejected").unwrap().launch_config
                else {
                    panic!("VNC launch");
                };
                assert!(
                    original.password.is_none(),
                    "inherited secrets stay out of metadata"
                );
            }
            app.remote_desktop.insert_connecting("vnc-rejected".into());
            app.apply_vnc_control_event(
                "vnc-rejected",
                VncRuntimeEvent::Error {
                    session_id: "vnc-rejected".into(),
                    error: VncError::new(VncErrorKind::Authentication, "VNC authentication failed"),
                    fatal: true,
                },
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        assert_eq!(
            app.read(cx).remote_desktop.sessions["vnc-rejected"].state,
            RemoteDesktopViewState::Failed,
        );
    });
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
fn reconnect_password_selection_resolves_locked_values_by_id() {
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        password: Some("masked-or-encrypted".to_string().into()),
        password_id: Some("pw-rdp".to_string()),
        has_password: true,
        ..ConnectionAuth::default()
    };

    assert_eq!(inline_remote_desktop_password(Some(&auth)), None);
    assert_eq!(
        remote_desktop_password_id(Some(&auth)).as_deref(),
        Some("pw-rdp")
    );
}

#[test]
fn reconnect_password_selection_loads_account_id_without_password_id() {
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        account_id: Some("account-rdp".to_string()),
        password_source: Some(nyaterm_core::models::credentials::ConnectionPasswordSource::Account),
        ..ConnectionAuth::default()
    };

    assert_eq!(
        remote_desktop_password_id(Some(&auth)).as_deref(),
        Some("account-rdp")
    );
}

#[test]
fn independent_remote_desktop_password_keeps_spaces_and_takes_precedence_over_account() {
    for password in [" secret ", "   "] {
        let auth = ConnectionAuth {
            mode: "password".into(),
            password: Some(password.into()),
            password_id: Some("account".into()),
            ..ConnectionAuth::default()
        };
        assert_eq!(
            inline_remote_desktop_password(Some(&auth)).as_deref(),
            Some(password)
        );
        assert_eq!(remote_desktop_password_id(Some(&auth)), None);
    }
}

#[test]
fn account_sourced_auth_ignores_retained_inline_remote_desktop_password() {
    let auth = ConnectionAuth {
        mode: "password".into(),
        password_source: Some(nyaterm_core::models::credentials::ConnectionPasswordSource::Account),
        account_id: Some("account".into()),
        password: Some(" stale ".into()),
        ..ConnectionAuth::default()
    };
    assert_eq!(inline_remote_desktop_password(Some(&auth)), None);
}

#[test]
fn no_authentication_mode_skips_the_password_prompt() {
    let none = ConnectionAuth {
        mode: "none".to_string(),
        ..ConnectionAuth::default()
    };
    assert!(remote_desktop_authentication_disabled(Some(&none)));
    assert_eq!(inline_remote_desktop_password(Some(&none)), None);
    assert_eq!(remote_desktop_password_id(Some(&none)), None);

    let password = ConnectionAuth {
        mode: "password".to_string(),
        ..ConnectionAuth::default()
    };
    assert!(!remote_desktop_authentication_disabled(Some(&password)));
    assert!(!remote_desktop_authentication_disabled(None));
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

/// A waiting pointer move is the one thing here that needs a fine cadence.
///
/// Its send is budgeted against `POINTER_MOVE_INTERVAL`, so a flush on any coarser
/// schedule is a visibly late cursor -- which is what the runtime tick's 500ms
/// quiet interval was doing, since `runtime_quiet_tick_allowed` has no
/// remote-desktop term. Everything else here debounces or gates itself.
#[test]
fn a_waiting_pointer_move_gets_the_fine_cadence() {
    assert_eq!(
        remote_desktop_periodic_delay(true, false),
        POINTER_MOVE_INTERVAL,
        "a coalesced pointer move must not wait longer than its own send interval"
    );
    assert_eq!(
        remote_desktop_periodic_delay(false, true),
        POINTER_MOVE_INTERVAL,
        "a deferred cursor repaint must keep the periodic clock at the fine cadence"
    );
    assert_eq!(
        remote_desktop_periodic_delay(false, false),
        MAINTENANCE_INTERVAL
    );
    assert!(
        MAINTENANCE_INTERVAL < RESIZE_DEBOUNCE,
        "the maintenance cadence has to be finer than the shortest thing it              services, or a resize debounce resolves late"
    );
}

#[test]
fn cursor_repaints_follow_the_renderer_budget() {
    assert_eq!(
        remote_cursor_repaint_interval(false),
        Duration::from_millis(8)
    );
    assert_eq!(
        remote_cursor_repaint_interval(true),
        Duration::from_millis(33)
    );
}

#[test]
fn background_publication_follows_the_renderer_budget() {
    assert_eq!(
        remote_desktop_frame_interval(false),
        Duration::from_millis(16)
    );
    assert_eq!(
        remote_desktop_frame_interval(true),
        Duration::from_millis(33)
    );
}

#[test]
fn deferred_rdp_pointer_move_tracks_locally_before_protocol_flush() {
    let mut pending_pointer = Some((3, 4));
    let mut cursor_position = CursorPosition { x: 1, y: 2 };

    defer_rdp_pointer_move(&mut pending_pointer, &mut cursor_position, (9, 7));

    assert_eq!(pending_pointer, Some((9, 7)));
    assert_eq!(cursor_position, CursorPosition { x: 9, y: 7 });
}

#[test]
fn remote_cursor_position_advances_only_after_pointer_send_succeeds() {
    let mut cursor_position = CursorPosition { x: 1, y: 2 };

    assert!(!record_remote_cursor_position_if_sent(
        &mut cursor_position,
        (9, 7),
        false,
    ));
    assert_eq!(cursor_position, CursorPosition { x: 1, y: 2 });

    assert!(record_remote_cursor_position_if_sent(
        &mut cursor_position,
        (9, 7),
        true,
    ));
    assert_eq!(cursor_position, CursorPosition { x: 9, y: 7 });
}

#[test]
fn first_frame_clears_reconnect_attempt_and_error_state() {
    let mut session = RemoteDesktopSessionState {
        reconnect_attempts: 4,
        reconnect_at: Some(Instant::now()),
        error: Some(RdpError::new(RdpErrorKind::Transport, "interrupted").into()),
        ..Default::default()
    };

    clear_rdp_reconnect_after_frame(&mut session);

    assert_eq!(session.reconnect_attempts, 0);
    assert_eq!(session.reconnect_at, None);
    assert_eq!(session.error, None);
}

/// The terminal-error path calls this right after recording the error it just received, so
/// unlike the first-frame reset it must leave `error` in place.
#[test]
fn cancelling_a_pending_retry_keeps_the_error_being_shown() {
    let mut session = RemoteDesktopSessionState {
        reconnect_attempts: 2,
        reconnect_at: Some(Instant::now()),
        error: Some(RdpError::new(RdpErrorKind::Session, "terminated").into()),
        ..Default::default()
    };

    cancel_rdp_reconnect_schedule(&mut session);

    assert_eq!(session.reconnect_attempts, 0);
    assert_eq!(session.reconnect_at, None);
    assert!(session.error.is_some());
}

#[test]
fn committed_text_requires_the_confirmed_protocol_capability() {
    let rdp_supported = RdpServerCapabilities {
        managed_clipboard: true,
        committed_unicode_text: true,
        secure_attention: false,
        frame_update_complete: false,
        server_redirection: false,
    };
    let vnc_supported = VncServerCapabilities {
        committed_unicode_keysyms: true,
    };

    assert!(!remote_committed_text_supported(false, None, None));
    assert!(!remote_committed_text_supported(
        false,
        Some(RdpServerCapabilities::default()),
        None,
    ));
    assert!(remote_committed_text_supported(
        false,
        Some(rdp_supported),
        None,
    ));
    assert!(!remote_committed_text_supported(true, None, None));
    assert!(!remote_committed_text_supported(
        true,
        None,
        Some(VncServerCapabilities::default()),
    ));
    assert!(remote_committed_text_supported(
        true,
        None,
        Some(vnc_supported),
    ));
}

#[test]
fn rdp_shifted_punctuation_keeps_the_reported_modifier_state() {
    let reported = Modifiers::default();
    assert!(rdp_key_modifiers("!", reported, true).shift);
    assert!(rdp_key_modifiers("?", reported, true).shift);
    assert!(!rdp_key_modifiers("!", reported, false).shift);
    assert!(!rdp_key_modifiers("a", reported, true).shift);
}

#[test]
fn modifier_transitions_press_in_order_release_in_reverse_and_toggle_capslock() {
    let pressed = remote_modifier_transitions(
        Modifiers::default(),
        Modifiers {
            control: true,
            shift: true,
            platform: true,
            ..Default::default()
        },
        None,
        Some(true),
    );
    assert_eq!(
        pressed
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![("shift", true), ("control", true), ("platform", true)]
    );

    let released = remote_modifier_transitions(
        Modifiers {
            control: true,
            shift: true,
            platform: true,
            ..Default::default()
        },
        Modifiers::default(),
        Some(true),
        Some(false),
    );
    assert_eq!(
        released
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![
            ("platform", false),
            ("control", false),
            ("shift", false),
            ("capslock", true),
            ("capslock", false),
        ]
    );
}

#[test]
fn saved_command_exchange_only_affects_macos_sessions() {
    let mut config =
        crate::models::session::RdpLaunchConfig::new(fit_window_rdp_config("keys"), true);
    assert!(config.swap_control_command);
    assert_eq!(
        config.swaps_control_and_command(),
        cfg!(target_os = "macos")
    );
    config.swap_control_command = false;
    assert!(!config.swaps_control_and_command());
}

#[test]
fn command_control_exchange_swaps_the_platform_and_control_modifiers() {
    let command = Modifiers {
        platform: true,
        ..Default::default()
    };
    let swapped = swap_control_and_platform(command);
    assert!(swapped.control);
    assert!(!swapped.platform);

    // The exchange is its own inverse, so a release travels under the same
    // modifier the press announced.
    assert_eq!(swap_control_and_platform(swapped), command);

    let pressed = remote_modifier_transitions(Modifiers::default(), swapped, None, None);
    assert_eq!(
        pressed
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![("control", true)],
        "the Command key must reach the guest as Control"
    );

    let released = remote_modifier_transitions(swapped, Modifiers::default(), None, None);
    assert_eq!(
        released
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![("control", false)]
    );

    // The physical Control key takes the Windows role in the same exchange.
    let physical_control = Modifiers {
        control: true,
        ..Default::default()
    };
    let swapped_control = swap_control_and_platform(physical_control);
    assert!(swapped_control.platform);
    assert!(!swapped_control.control);
    let pressed = remote_modifier_transitions(Modifiers::default(), swapped_control, None, None);
    assert_eq!(
        pressed
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![("platform", true)]
    );
}

/// Without the exchange the Command key keeps its Windows meaning, which is
/// what the other macOS RDP clients send.
#[test]
fn command_chord_keeps_its_windows_meaning_without_the_exchange() {
    let command = Modifiers {
        platform: true,
        ..Default::default()
    };
    let pressed = remote_modifier_transitions(Modifiers::default(), command, None, None);
    assert_eq!(
        pressed
            .iter()
            .map(|transition| (transition.key, transition.pressed))
            .collect::<Vec<_>>(),
        vec![("platform", true)]
    );
}

#[test]
fn vnc_capability_cache_only_survives_connected_state() {
    let supported = Some(VncServerCapabilities {
        committed_unicode_keysyms: true,
    });

    assert_eq!(
        vnc_capabilities_for_state(&VncSessionState::Connected, supported),
        supported,
    );
    assert_eq!(
        vnc_capabilities_for_state(&VncSessionState::Reconnecting, supported),
        None,
    );
    assert_eq!(
        vnc_capabilities_for_state(&VncSessionState::Disconnected, supported),
        None,
    );
}

#[test]
fn physical_vnc_key_mapping_preserves_shortcut_and_navigation_keys() {
    assert_eq!(vnc_keysym_for_key("c", Some("c")), Some(u32::from('c')));
    assert_eq!(vnc_keysym_for_key("left", None), Some(0xff51));
    assert_eq!(vnc_keysym_for_key("F12", None), Some(0xffc9));
}

#[test]
fn vnc_view_only_is_rejected_before_manager_dispatch() {
    assert!(vnc_input_allowed(false));
    assert!(!vnc_input_allowed(true));
}

#[test]
fn disconnecting_states_clear_local_composition_and_key_suppression() {
    assert!(!remote_state_clears_input(
        &RemoteDesktopViewState::Connected
    ));
    assert!(remote_state_clears_input(
        &RemoteDesktopViewState::Reconnecting
    ));
    assert!(remote_state_clears_input(
        &RemoteDesktopViewState::Disconnected
    ));
    assert!(remote_state_clears_input(&RemoteDesktopViewState::Failed));
}

#[cfg(windows)]
#[test]
fn native_outcomes_release_startup_restore_after_periodic_maintenance() {
    use crate::features::remote_desktop::native::apply_native_connection_event;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::{RestorableOpenTab, test_support::TestTempDir};
    use nyaterm_remote_desktop::activex::NativeRdpConnectionEvent;
    use nyaterm_ui::nya_root;

    for event in [
        NativeRdpConnectionEvent::Connected,
        NativeRdpConnectionEvent::Failed(RdpError::new(
            RdpErrorKind::ConnectionRefused,
            "first attempt",
        )),
        NativeRdpConnectionEvent::Failed(RdpError::new(RdpErrorKind::Timeout, "timeout")),
        NativeRdpConnectionEvent::Failed(RdpError::new(RdpErrorKind::HelperCrashed, "host exit")),
        NativeRdpConnectionEvent::Failed(RdpError::new(
            RdpErrorKind::Unsupported,
            "control creation",
        )),
    ] {
        let root = TestTempDir::new("nyaterm-native-restore-outcome");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let (_, ref mut cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| gpui::EmptyView);
            nya_root(view, window, cx)
        });
        cx.update(|window, cx| {
            let handle = window.window_handle().downcast().unwrap();
            app.update(cx, |app, cx| {
                app.shell.remember_main_window(handle);
                app.remote_desktop
                    .insert_connecting("restoring-native".into());
                app.remote_desktop.restore_pending = Some("restoring-native".into());
                app.stores.startup_restore.update(cx, |store, _| {
                    store.set_queue(
                        ["ssh", "rdp"]
                            .map(|kind| {
                                serde_json::from_value::<RestorableOpenTab>(serde_json::json!({
                                    "session_type": kind, "connection_id": format!("missing-{kind}")
                                }))
                                .unwrap()
                            })
                            .to_vec(),
                    );
                });
                app.drive_remote_desktop_periodic(window, cx);
                assert!(app.remote_desktop.restore_pending.is_some());
                let session = app
                    .remote_desktop
                    .sessions
                    .get_mut("restoring-native")
                    .unwrap();
                apply_native_connection_event(session, NativeRdpConnectionEvent::Reconnecting);
                app.drive_remote_desktop_periodic(window, cx);
                assert!(app.remote_desktop.restore_pending.is_some());
                assert_eq!(app.stores.startup_restore.read(cx).queue_len(), 2);
                apply_native_connection_event(
                    app.remote_desktop
                        .sessions
                        .get_mut("restoring-native")
                        .unwrap(),
                    event,
                );
                app.drive_remote_desktop_periodic(window, cx);
                assert!(app.remote_desktop.restore_pending.is_none());
                app.drive_remote_desktop_periodic(window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert!(
                    app.session.restore_is_complete(),
                    "later SSH/RDP entries were attempted"
                );
                assert_eq!(app.stores.startup_restore.read(cx).queue_len(), 0);
                assert!(
                    !app.pump_startup_restore_queue_if_ready(window, cx),
                    "must not pump twice"
                );
            });
        });
    }
}

#[cfg(windows)]
#[test]
fn closing_a_native_rdp_session_skips_the_helper_manager() {
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;

    let root = TestTempDir::new("nyaterm-native-close");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            let session = RemoteDesktopSessionState {
                native_rdp_config: Some(fit_window_rdp_config("native")),
                ..Default::default()
            };
            app.remote_desktop
                .sessions
                .insert("native-close".into(), session);
            assert!(
                app.close_rdp_runtime("native-close", cx).is_ok(),
                "native sessions have no helper session to close"
            );
            assert!(!app.remote_desktop.sessions.contains_key("native-close"));
        });
    });
}

pub(super) fn rdp_presentation(
    epoch: u64,
    sequence: u64,
    value: u8,
) -> nyaterm_remote_desktop::presentation::RdpPresentation {
    use nyaterm_remote_desktop::presentation::{
        RemotePresentation, RemotePresentationId, RemoteUploadRegion,
    };
    RemotePresentation {
        id: RemotePresentationId {
            epoch,
            generation: 1,
            sequence,
        },
        width: 8,
        height: 8,
        full: true,
        regions: vec![RemoteUploadRegion {
            rect: nyaterm_remote_desktop::DirtyRect {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            pixels: vec![value; 8 * 8 * 4].into(),
        }],
        completed_at: Instant::now(),
        prepared_at: Instant::now(),
    }
}

#[test]
fn delayed_reset_keeps_an_already_uploaded_remote_surface() {
    use crate::features::remote_desktop::state::frame_source::RemoteDesktopFrameSource;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RDP_FRAMEBUFFER_LIMITS;

    let root = TestTempDir::new("nyaterm-delayed-remote-reset");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
    let (_, ref mut cx) = cx.add_window_view(|_, _| gpui::EmptyView);
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            app.remote_desktop.insert_connecting("remote".into());
            for vnc in [false, true] {
                if vnc {
                    app.reset_vnc_surface("remote", 1, 8, 8, window);
                    app.apply_vnc_presentation("remote", rdp_presentation(2, 1, 7), window);
                } else {
                    app.reset_rdp_framebuffer("remote", 1, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
                    app.apply_rdp_presentation("remote", rdp_presentation(2, 1, 7), window);
                }
                let texture = app.remote_desktop.sessions["remote"].texture;
                assert!(texture.is_some());
                for epoch in [2, 1] {
                    if vnc {
                        app.reset_vnc_surface("remote", epoch, 8, 8, window);
                    } else {
                        app.reset_rdp_framebuffer("remote", epoch, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
                    }
                    let session = &app.remote_desktop.sessions["remote"];
                    assert_eq!(session.texture, texture, "a delayed reset must retain the acknowledged texture");
                    assert!(matches!(session.framebuffer,
                        Some(RemoteDesktopFrameSource::Rdp { id, .. } | RemoteDesktopFrameSource::Vnc { id, .. }) if id.epoch == 2));
                    assert!(!session.texture_dirty);
                }
            }
        });
    });
}

#[test]
fn returning_from_ssh_to_vnc_wakes_restoration_without_protocol_events() {
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::models::SessionLaunchConfig;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;

    let root = TestTempDir::new("nyaterm-vnc-tab-restoration");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_ssh_session(&mut cx, root.path(), "ssh");
    let (_, ref mut cx) = cx.add_window_view(|_, _| gpui::EmptyView);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut metadata = app.session.metadata("ssh").unwrap().clone();
            metadata.ssh_config = None;
            metadata.launch_config = SessionLaunchConfig::Vnc(VncSessionConfig {
                name: "VNC fixture".into(),
                host: "127.0.0.1".into(),
                port: 1,
                username: String::new(),
                password: None,
                relay: None,
                security: Default::default(),
                display: Default::default(),
                clipboard: Default::default(),
                reconnect: Default::default(),
                shared: true,
                view_only: true,
            });
            app.session.register_session_metadata("vnc", metadata);
            app.remote_desktop.insert_connecting("vnc".into());
            let mut wake = app.remote_desktop.take_wake_receiver().unwrap();
            app.activate_session_id("vnc", cx);
            app.apply_vnc_presentation("vnc", rdp_presentation(1, 1, 7), window);
            assert!(app.remote_desktop.sessions["vnc"].texture.is_some());

            app.remote_desktop.arm_event_wake();
            app.activate_session_id("ssh", cx);
            assert!(
                wake.try_recv().is_ok(),
                "switching away wakes texture disposal"
            );
            assert!(app.remote_desktop.sessions["vnc"].texture.is_none());
            assert!(app.remote_desktop.sessions["vnc"].texture_dirty);
            // Model the event drain finishing while SSH remains active. No
            // disposal or protocol event is left to incidentally wake the UI.
            app.drain_remote_desktop_queues(window, cx);
            assert!(app.remote_desktop.pending_texture_removals.is_empty());
            assert!(wake.try_recv().is_err());

            app.remote_desktop.arm_event_wake();
            app.activate_session_id("vnc", cx);
            assert_eq!(app.session.active_id(), Some("vnc"));
            assert!(
                wake.try_recv().is_ok(),
                "returning to VNC must wake visibility sync without a server event"
            );
        });
    });
}

#[test]
fn texture_failure_isolated_and_inactive_framebuffer_can_rebuild() {
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::{
        CursorShape, RDP_FRAMEBUFFER_LIMITS, RemoteDesktopErrorCategory, RemotePoint,
    };

    let root = TestTempDir::new("nyaterm-remote-texture-failure");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "healthy");
    struct EmptyView;
    impl gpui::Render for EmptyView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
    let (_, ref mut cx) = cx.add_window_view(|_, _| EmptyView);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.remote_desktop.insert_connecting("healthy".into());
            app.remote_desktop.insert_connecting("broken".into());
            app.reset_rdp_framebuffer("healthy", 1, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
            app.apply_rdp_presentation("healthy", rdp_presentation(1, 1, 0), window);
            let texture = app.remote_desktop.sessions["healthy"].texture.unwrap();
            app.remote_desktop.release_inactive_textures("local");
            assert!(app.remote_desktop.sessions["healthy"].texture.is_none());
            assert!(app.remote_desktop.sessions["healthy"].texture_dirty);
            assert_eq!(
                app.remote_desktop.sessions["healthy"]
                    .framebuffer
                    .as_ref()
                    .unwrap()
                    .width(),
                8
            );
            for old in app.remote_desktop.pending_texture_removals.drain(..) {
                old.remove(window, cx);
            }
            app.sync_remote_presentation_visibility(window);
            app.apply_rdp_presentation("healthy", rdp_presentation(1, 2, 1), window);
            assert_ne!(
                app.remote_desktop.sessions["healthy"].texture,
                Some(texture)
            );
            assert!(!app.remote_desktop.sessions["healthy"].texture_dirty);

            let broken = app.remote_desktop.sessions.get_mut("broken").unwrap();
            broken.reconnect_at = Some(Instant::now());
            // Invalid upload data deterministically exercises a platform upload
            // failure without exhausting CPU/GPU resources.
            broken.cursor_shape = Some(CursorShape {
                shape_id: 1,
                width: 1,
                height: 1,
                hotspot: RemotePoint { x: 0, y: 0 },
                pixels: vec![0; 3].into(),
            });
            app.prepare_remote_desktop_textures("broken", window);
            let broken = &app.remote_desktop.sessions["broken"];
            assert!(broken.uploads_stopped);
            assert!(broken.reconnect_at.is_none());
            assert!(broken.framebuffer.is_none());
            assert!(broken.cursor_shape.is_none());
            assert_eq!(broken.state, RemoteDesktopViewState::Failed);
            assert_eq!(
                broken.error.as_ref().unwrap().category,
                RemoteDesktopErrorCategory::ResourceExhausted
            );
            app.reset_rdp_framebuffer("broken", 2, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
            assert!(app.remote_desktop.sessions["broken"].framebuffer.is_none());
            assert!(app.remote_desktop.sessions["healthy"].texture.is_some());
            assert!(!app.remote_desktop.sessions["healthy"].uploads_stopped);
        });
    });
}

#[test]
fn hidden_window_defers_prepared_remote_desktop_uploads() {
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{TestAppContext, WindowVisibility};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RDP_FRAMEBUFFER_LIMITS;

    let root = TestTempDir::new("nyaterm-remote-hidden-upload");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
    struct EmptyView;
    impl gpui::Render for EmptyView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
    let (_, ref mut cx) = cx.add_window_view(|_, _| EmptyView);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.remote_desktop.insert_connecting("remote".into());
            app.observe_remote_desktop_window_visibility(window, cx);
            app.reset_rdp_framebuffer("remote", 1, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
            app.apply_rdp_presentation("remote", rdp_presentation(1, 1, 0), window);
            assert!(app.remote_desktop.sessions["remote"].texture.is_some());
            assert!(!app.remote_desktop.sessions["remote"].texture_dirty);
        });
    });

    // A minimized window never acquires a drawable surface, so every upload
    // queued for it would stay in the renderer until the window is restored.
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    cx.update(|window, cx| {
        assert!(!window.is_visible());
        app.update(cx, |app, _| {
            app.apply_rdp_presentation("remote", rdp_presentation(1, 2, 1), window);
            let session = &app.remote_desktop.sessions["remote"];
            assert!(session.texture.is_some());
            assert!(!session.texture_dirty);
            assert!(matches!(session.framebuffer, Some(crate::features::remote_desktop::state::frame_source::RemoteDesktopFrameSource::Rdp { id, .. }) if id.sequence == 1), "hidden updates must stay in the background worker");
        });
    });

    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.update(|window, cx| {
        assert!(window.is_visible());
        app.update(cx, |app, _| {
            app.apply_rdp_presentation("remote", rdp_presentation(1, 2, 1), window);
            let session = &app.remote_desktop.sessions["remote"];
            assert!(session.texture.is_some());
            assert!(
                !session.texture_dirty,
                "becoming visible must upload the deferred framebuffer"
            );
        });
    });
}

#[test]
fn hidden_window_does_not_create_remote_desktop_textures() {
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{TestAppContext, WindowVisibility};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RDP_FRAMEBUFFER_LIMITS;

    let root = TestTempDir::new("nyaterm-remote-hidden-create");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
    struct EmptyView;
    impl gpui::Render for EmptyView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
    let (_, ref mut cx) = cx.add_window_view(|_, _| EmptyView);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.remote_desktop.insert_connecting("remote".into());
            app.observe_remote_desktop_window_visibility(window, cx);
        });
    });

    cx.simulate_visibility_change(WindowVisibility::Hidden);
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            app.reset_rdp_framebuffer("remote", 1, 8, 8, RDP_FRAMEBUFFER_LIMITS, window);
            assert!(app.remote_desktop.sessions["remote"].texture.is_none());
            app.apply_rdp_presentation("remote", rdp_presentation(1, 1, 0), window);
            assert!(app.remote_desktop.sessions["remote"].texture.is_none());
        });
    });

    cx.simulate_visibility_change(WindowVisibility::Visible);
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            assert!(app.remote_desktop.sessions["remote"].texture.is_none());
            app.apply_rdp_presentation("remote", rdp_presentation(1, 1, 0), window);
            assert!(app.remote_desktop.sessions["remote"].texture.is_some());
            assert!(!app.remote_desktop.sessions["remote"].texture_dirty);
        });
    });
}

#[test]
fn unsupported_activex_never_queues_a_helper_or_waits_for_layout_on_start_or_retry() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RdpBackend;
    let root = TestTempDir::new("nyaterm-activex-unsupported");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "unsupported");
    app.update(&mut cx, |app, cx| {
        let mut config: crate::models::session::RdpLaunchConfig =
            fit_window_rdp_config("unsupported").into();
        config.session.backend = RdpBackend::Windows;
        config.session.windows_authentication = Some("future-auth".into());
        for relay in [
            None,
            Some(nyaterm_core::connection_route::RelayEndpoint {
                address: "127.0.0.1:1".parse().unwrap(),
                token: "12345678901234567890123456789012".into(),
            }),
        ] {
            config.session.relay = relay.map(Into::into);
            app.session
                .metadata_mut("unsupported")
                .unwrap()
                .launch_config = SessionLaunchConfig::Rdp(config.clone());
            app.remote_desktop.insert_connecting("unsupported".into());
            app.begin_rdp_runtime("unsupported", config.clone(), cx);
            for retry in [false, true] {
                if retry {
                    app.retry_rdp_runtime("unsupported", cx);
                }
                let session = &app.remote_desktop.sessions["unsupported"];
                assert_eq!(session.state, RemoteDesktopViewState::Failed);
                assert!(session.deferred_start.is_none());
                assert!(session.reconnect_at.is_none());
                assert!(app.remote_desktop.manager.state("unsupported").is_none());
                #[cfg(windows)]
                {
                    assert!(session.native_rdp.is_none());
                    assert!(session.native_rdp_config.is_none());
                }
            }
        }
    });
}

#[cfg(windows)]
#[test]
fn native_shutdown_cancels_pending_initialization_and_rejects_late_launches() {
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RdpBackend;

    let root = TestTempDir::new("nyaterm-native-shutdown-pending");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "pending-native",
    );
    let mut config: crate::models::session::RdpLaunchConfig =
        fit_window_rdp_config("pending-native").into();
    config.session.backend = RdpBackend::Windows;
    config.session.windows_authentication = Some("system".into());
    config.session.clipboard.mode = nyaterm_remote_desktop::RdpClipboardMode::Disabled;
    config
        .session
        .backend
        .validate_config(&config.session)
        .unwrap();
    cx.update_entity(&app, |app, cx| {
        app.remote_desktop
            .insert_connecting("pending-native".into());
        app.begin_rdp_runtime("pending-native", config.clone(), cx);
        assert!(
            app.remote_desktop.sessions["pending-native"]
                .deferred_start
                .is_some()
        );
        app.remote_desktop.insert_connecting("queued-native".into());
        app.launch_rdp_runtime("queued-native", config.clone(), cx);
        assert!(
            app.remote_desktop.sessions["queued-native"]
                .native_rdp_config
                .is_some()
        );
        assert!(
            app.remote_desktop
                .take_native_hosts_for_shutdown()
                .is_empty()
        );
        assert!(app.remote_desktop.native_shutting_down);
        assert!(
            app.remote_desktop.sessions["pending-native"]
                .deferred_start
                .is_none()
        );
        assert!(
            app.remote_desktop.sessions["queued-native"]
                .native_rdp_config
                .is_none()
        );
        app.begin_rdp_runtime("pending-native", config.clone(), cx);
        app.launch_rdp_runtime("queued-native", config, cx);
        assert!(
            app.remote_desktop.sessions["pending-native"]
                .deferred_start
                .is_none()
        );
        assert!(
            app.remote_desktop.sessions["queued-native"]
                .native_rdp_config
                .is_none()
        );
        assert!(
            app.remote_desktop
                .take_native_hosts_for_shutdown()
                .is_empty()
        );
    });
}

#[cfg(windows)]
#[test]
fn legacy_native_settings_are_normalized_before_start_launch_and_retry() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::{RdpBackend, RdpClipboardMode};

    let root = TestTempDir::new("nyaterm-native-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "legacy-native");
    app.update(&mut cx, |app, cx| {
        for mode in [
            RdpClipboardMode::Disabled,
            RdpClipboardMode::TextOnly,
            RdpClipboardMode::TextAndFiles,
        ] {
            let mut config: crate::models::session::RdpLaunchConfig =
                fit_window_rdp_config("legacy-native").into();
            config.session.backend = RdpBackend::Windows;
            config.session.clipboard.mode = mode;
            config.session.password = Some("offline-fixture".into());
            app.session
                .metadata_mut("legacy-native")
                .unwrap()
                .launch_config = SessionLaunchConfig::Rdp(config.clone());
            app.remote_desktop.insert_connecting("legacy-native".into());
            app.begin_rdp_runtime("legacy-native", config.clone(), cx);
            let deferred = &app.remote_desktop.sessions["legacy-native"]
                .deferred_start
                .as_ref()
                .unwrap()
                .0;
            assert_eq!(
                deferred.session.clipboard.mode,
                RdpClipboardMode::TextAndFiles
            );
            assert_eq!(
                deferred.session.windows_authentication.as_deref(),
                Some("system")
            );
            app.launch_rdp_runtime("legacy-native", config, cx);
            let native = app.remote_desktop.sessions["legacy-native"]
                .native_rdp_config
                .as_ref()
                .unwrap();
            assert_eq!(native.clipboard.mode, RdpClipboardMode::TextAndFiles);
            assert_eq!(native.windows_authentication.as_deref(), Some("system"));
            app.remote_desktop
                .insert_disconnected("legacy-native".into());
            app.retry_rdp_runtime("legacy-native", cx);
            let SessionLaunchConfig::Rdp(launch) =
                &app.session.metadata("legacy-native").unwrap().launch_config
            else {
                panic!("RDP metadata");
            };
            assert_eq!(
                launch.session.clipboard.mode,
                RdpClipboardMode::TextAndFiles
            );
            assert_eq!(
                launch.session.windows_authentication.as_deref(),
                Some("system")
            );
            let session = &app.remote_desktop.sessions["legacy-native"];
            assert_eq!(session.state, RemoteDesktopViewState::Connecting);
            assert!(session.error.is_none());
            assert!(session.deferred_start.is_some());
            assert!(app.remote_desktop.manager.state("legacy-native").is_none());
        }
    });
}

#[test]
fn builtin_legacy_clipboard_modes_enable_full_clipboard_before_start_and_retry() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use gpui::TestAppContext;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_remote_desktop::RdpClipboardMode;

    let root = TestTempDir::new("nyaterm-builtin-clipboard-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "legacy-builtin");
    app.update(&mut cx, |app, cx| {
        for mode in [
            RdpClipboardMode::Disabled,
            RdpClipboardMode::TextOnly,
            RdpClipboardMode::TextAndFiles,
        ] {
            let mut config: crate::models::session::RdpLaunchConfig =
                fit_window_rdp_config("legacy-builtin").into();
            config.session.clipboard.mode = mode;
            config.session.password = Some("offline-fixture".into());
            app.session
                .metadata_mut("legacy-builtin")
                .unwrap()
                .launch_config = SessionLaunchConfig::Rdp(config.clone());
            app.remote_desktop
                .insert_connecting("legacy-builtin".into());
            app.begin_rdp_runtime("legacy-builtin", config, cx);
            let deferred = &app.remote_desktop.sessions["legacy-builtin"]
                .deferred_start
                .as_ref()
                .unwrap()
                .0;
            assert_eq!(
                deferred.session.clipboard.mode,
                RdpClipboardMode::TextAndFiles
            );
            app.remote_desktop
                .insert_disconnected("legacy-builtin".into());
            app.retry_rdp_runtime("legacy-builtin", cx);
            let SessionLaunchConfig::Rdp(launch) = &app
                .session
                .metadata("legacy-builtin")
                .unwrap()
                .launch_config
            else {
                panic!("RDP metadata");
            };
            assert_eq!(
                launch.session.clipboard.mode,
                RdpClipboardMode::TextAndFiles
            );
            let deferred = &app.remote_desktop.sessions["legacy-builtin"]
                .deferred_start
                .as_ref()
                .unwrap()
                .0;
            assert_eq!(
                deferred.session.clipboard.mode,
                RdpClipboardMode::TextAndFiles
            );
            assert!(app.remote_desktop.manager.state("legacy-builtin").is_none());
        }
    });
}

#[test]
fn temporary_rdp_retry_rejects_a_stale_relay_without_falling_back_to_direct() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let root = TestConfigDir::new("nyaterm-rdp-stale-route");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| {
        let mut config: crate::models::session::RdpLaunchConfig =
            fit_window_rdp_config("Broker").into();
        config.session.relay = Some(
            nyaterm_core::connection_route::RelayEndpoint {
                address: "127.0.0.1:12345".parse().unwrap(),
                token: "0123456789abcdef0123456789abcdef".into(),
            }
            .into(),
        );
        let original_host = config.session.host.clone();
        app.session.metadata_mut("rdp").unwrap().launch_config = SessionLaunchConfig::Rdp(config);
        app.remote_desktop.insert_disconnected("rdp".into());
        app.restart_rdp_runtime("rdp", true, cx);
        let session = &app.remote_desktop.sessions["rdp"];
        assert_eq!(session.state, RemoteDesktopViewState::Failed);
        assert!(
            session
                .error
                .as_ref()
                .unwrap()
                .message
                .contains("original RDP route")
        );
        assert!(app.remote_desktop.manager.state("rdp").is_none());
        let SessionLaunchConfig::Rdp(config) = &app.session.metadata("rdp").unwrap().launch_config
        else {
            panic!("RDP")
        };
        assert_eq!(config.session.host, original_host);
        assert!(config.session.relay.is_some());
    });
}

/// The frame clock used to be gated on RDP sessions alone, so a window with only
/// an embedded browser tab had no tick and never started its webview.
#[test]
fn a_browser_tab_keeps_the_shared_frame_clock_alive() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let root = TestConfigDir::new("nyaterm-browser-frame-clock");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
    app.update(&mut cx, |app, _| {
        assert!(!app.remote_desktop.has_sessions());
        assert!(
            !app.presentation_clock_needed(),
            "an idle app must not keep ticking"
        );
        app.browser.open("switch", "switch", "https://192.168.1.1/");
        assert!(
            app.presentation_clock_needed(),
            "the browser driver rides the same clock as remote desktop"
        );
        app.browser.remove("switch");
        assert!(
            !app.presentation_clock_needed(),
            "the clock may stop once the last native surface is gone"
        );
    });
}

/// A Command chord must reach the guest as Ctrl+C once the exchange is on.
///
/// The guest receives the modifier press and the letter key as separate scan
/// code events, so the whole chord is asserted on the mapper that produces
/// them: Control down, the letter, the letter up, Control up.
#[test]
fn an_exchanged_command_chord_reaches_the_guest_as_ctrl_c() {
    let mut mapper = KeyMapper::default();
    let mut scan_codes = Vec::new();

    // Command down: macOS reports the platform modifier, the exchange turns it
    // into Control.
    let command = Modifiers {
        platform: true,
        ..Default::default()
    };
    let exchanged = swap_control_and_platform(command);
    for transition in remote_modifier_transitions(Modifiers::default(), exchanged, None, None) {
        scan_codes.push(mapper_event(
            &mut mapper,
            transition.key,
            transition.pressed,
        ));
    }

    // The letter key follows while Command is held.
    scan_codes.push(mapper.key_down("c", false).expect("letter down"));
    scan_codes.push(mapper.key_up("c").expect("letter up"));

    // Command up releases Control again.
    for transition in remote_modifier_transitions(exchanged, Modifiers::default(), None, None) {
        scan_codes.push(mapper_event(
            &mut mapper,
            transition.key,
            transition.pressed,
        ));
    }

    assert_eq!(
        scan_codes
            .into_iter()
            .map(|event| match event {
                RdpInputEvent::KeyDown { scan_code, .. } => (scan_code, true),
                RdpInputEvent::KeyUp { scan_code, .. } => (scan_code, false),
                other => panic!("unexpected input event {other:?}"),
            })
            .collect::<Vec<_>>(),
        vec![(0x1d, true), (0x2e, true), (0x2e, false), (0x1d, false)],
        "the guest must see Ctrl+C"
    );
}

/// Without the exchange the same chord stays a Windows chord, matching the
/// other macOS RDP clients.
#[test]
fn an_unchanged_command_chord_reaches_the_guest_as_win_c() {
    let mut mapper = KeyMapper::default();
    let mut scan_codes = Vec::new();

    let command = Modifiers {
        platform: true,
        ..Default::default()
    };
    for transition in remote_modifier_transitions(Modifiers::default(), command, None, None) {
        scan_codes.push(mapper_event(
            &mut mapper,
            transition.key,
            transition.pressed,
        ));
    }
    scan_codes.push(mapper.key_down("c", false).expect("letter down"));
    scan_codes.push(mapper.key_up("c").expect("letter up"));
    for transition in remote_modifier_transitions(command, Modifiers::default(), None, None) {
        scan_codes.push(mapper_event(
            &mut mapper,
            transition.key,
            transition.pressed,
        ));
    }

    assert_eq!(
        scan_codes
            .into_iter()
            .map(|event| match event {
                RdpInputEvent::KeyDown { scan_code, .. } => (scan_code, true),
                RdpInputEvent::KeyUp { scan_code, .. } => (scan_code, false),
                other => panic!("unexpected input event {other:?}"),
            })
            .collect::<Vec<_>>(),
        vec![(0x5b, true), (0x2e, true), (0x2e, false), (0x5b, false)],
        "the guest must see Win+C"
    );
}

fn mapper_event(mapper: &mut KeyMapper, key: &str, pressed: bool) -> RdpInputEvent {
    if pressed {
        mapper.key_down(key, false).expect("modifier down")
    } else {
        mapper.key_up(key).expect("modifier up")
    }
}
