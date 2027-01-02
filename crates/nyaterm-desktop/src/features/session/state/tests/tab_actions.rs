use std::time::Instant;

use gpui::{AppContext as _, MouseButton, TestAppContext};
use nyaterm_transport::{LocalSessionConfig, SessionInfo, SessionKind};

use crate::features::runtime_jobs::{SessionStartResult, SessionStartSuccess};
use crate::features::shell::tab_mouse::{TAB_MOUSE_ACTIONS, TabActionTarget};
use crate::features::test_support::{app_with_visible_local_session, session_focus_test_window};
use crate::models::SessionLaunchConfig;
use crate::test_support::TestConfigDir;

use super::super::{
    SavedConnectionStartOptions, SessionStartEndReason, SessionStartEventRequest,
    SessionStartFeatureState,
};
use super::{failed_start, pending};

#[test]
fn start_tab_cancellation_retains_metadata_and_discards_the_old_worker_result() {
    let mut starts = SessionStartFeatureState::new();
    let placement = starts.allocate_tab_placement(3);
    let mut request = pending("connection");
    request.tab_placement = Some(placement);
    request.custom_name = Some("custom".into());
    request.source_connection_id = Some("saved".into());
    request.tab_color = Some(0x123456);
    request.locked = true;
    let attempt = request.attempt.clone();
    starts.register_pending("old".into(), request);
    assert!(starts.cancel_pending("old", "cancelled".into()));
    assert!(!starts.cancel_pending("old", "cancelled again".into()));
    assert!(attempt.check().is_err());
    assert_eq!(starts.active_failed_request_id(), Some("old"));
    let failed = starts.failed("old").unwrap();
    assert_eq!(failed.reason, SessionStartEndReason::Cancelled);
    assert_eq!(failed.pending.custom_name.as_deref(), Some("custom"));
    assert_eq!(failed.pending.tab_color, Some(0x123456));
    assert!(failed.pending.locked);
    assert_eq!(
        failed.pending.tab_placement.unwrap().request_sequence,
        placement.request_sequence
    );
    let mut request = starts.take_failed_for_retry("old").unwrap().pending;
    request.attempt = Default::default();
    starts.begin_preparation("new".into(), request);
    assert!(matches!(
        starts.take_event_request("old"),
        SessionStartEventRequest::Cancelled
    ));
    assert!(starts.failed("old").is_none());
    assert!(starts.attempt("new").check().is_ok());
    assert_eq!(starts.pending_count(), 1);
}

#[test]
fn start_tab_cancellation_releases_only_its_own_preparation_and_invalidates_callbacks() {
    for owns_reservation in [true, false] {
        let mut starts = SessionStartFeatureState::new();
        let placement = starts.allocate_tab_placement(0);
        let other = starts.allocate_tab_placement(1);
        if !owns_reservation {
            let mut sibling = pending("sibling");
            sibling.source_connection_id = Some("saved".into());
            sibling.tab_placement = Some(other);
            starts.begin_preparation("sibling".into(), sibling);
        }
        let mut request = pending("connection");
        request.tab_placement = Some(placement);
        request.source_connection_id = Some("saved".into());
        starts.begin_preparation("preparing".into(), request);
        let options = SavedConnectionStartOptions {
            request_id: Some("preparing".into()),
            ..Default::default()
        };
        assert!(starts.cancel_pending("preparing", "cancelled".into()));
        assert!(!starts.request_can_start(&options));
        assert_eq!(
            starts.saved_connection_is_preparing("saved"),
            !owns_reservation
        );
        assert!(
            !starts.has_cancelled_results(),
            "preparation has no worker to reap"
        );
        starts.close_failed("preparing").unwrap();
        assert!(!starts.has_failed());
    }
}

#[test]
fn start_tab_cancelled_worker_failure_cannot_replace_a_fresh_retry() {
    let root = TestConfigDir::new("nyaterm-start-tab-stale-failure");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    app.update(&mut cx, |app, cx| {
        let mut request = pending("original");
        request.custom_name = Some("renamed".into());
        app.session.start.register_pending("old".into(), request);
        let target = app.session.start_request_target("old").unwrap();
        assert!(app.session.start.cancel_pending("old", "cancelled".into()));
        let mut request = app
            .session
            .start
            .take_failed_for_retry("old")
            .unwrap()
            .pending;
        request.attempt = Default::default();
        app.session.start.begin_preparation("new".into(), request);
        let now = Instant::now();
        app.apply_session_start_event(
            SessionStartResult {
                request_id: "old".into(),
                connection_name: "stale".into(),
                kind: SessionKind::LocalPty,
                worker_started_at: now,
                worker_finished_at: now,
                result: Err("late failure".into()),
            },
            cx,
        );
        assert!(!app.session.start.has_failed());
        assert_eq!(app.session.start.pending_count(), 1);
        assert_eq!(app.session.start_action_request(&target).unwrap().0, "new");
        assert_eq!(
            app.session.tab_action_display_name(&target).as_deref(),
            Some("renamed")
        );
        assert!(app.session.start.attempt("new").check().is_ok());
    });
}

#[test]
fn start_tab_saved_ssh_address_and_restart_capability_follow_available_configuration() {
    let root = TestConfigDir::new("nyaterm-start-tab-ssh-config");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    app.update(&mut cx, |app, _| {
        let connection = serde_json::from_value::<nyaterm_core::SavedConnection>(serde_json::json!({
            "id": "saved", "name": "SSH", "type": "ssh", "host": "saved.example", "port": 22, "username": "user"
        })).unwrap();
        app.connection_state.replace_loaded(vec![connection], Vec::new());
        failed_start(app, "failed", 1, None);
        app.session.start.failed.get_mut("failed").unwrap().pending.source_connection_id = Some("saved".into());
        let target = app.session.start_request_target("failed").unwrap();
        let context = app.start_tab_action_context(&target).unwrap();
        assert!(context.can_restart);
        assert_eq!(context.ssh_host.as_deref(), Some("saved.example"));
        app.connection_state.replace_loaded(Vec::new(), Vec::new());
        let context = app.start_tab_action_context(&target).unwrap();
        assert!(!context.can_restart);
        assert!(context.ssh_host.is_none());
        app.session.start.failed.get_mut("failed").unwrap().pending.launch_config = Some(
            SessionLaunchConfig::Ssh(Box::new(nyaterm_transport::SshSessionConfig {
                host: "retained.example".into(), ..Default::default()
            })));
        let context = app.start_tab_action_context(&target).unwrap();
        assert!(context.can_restart);
        assert_eq!(context.ssh_host.as_deref(), Some("retained.example"));
    });
}

fn success(request_id: &str, session_id: &str, config: SessionLaunchConfig) -> SessionStartResult {
    let now = Instant::now();
    SessionStartResult {
        request_id: request_id.into(),
        connection_name: "connected".into(),
        kind: SessionKind::LocalPty,
        worker_started_at: now,
        worker_finished_at: now,
        result: Ok(SessionStartSuccess {
            session_info: SessionInfo {
                id: session_id.into(),
                name: "connected".into(),
                kind: SessionKind::LocalPty,
                working_dir: None,
                cols: 80,
                rows: 24,
            },
            multiplex_handle: None,
            launch_config: Some(config),
            cleanup: None,
            ftp_service: None,
        }),
    }
}

#[test]
fn start_tab_rename_follows_retry_and_success_without_changing_the_active_other_session() {
    let root = TestConfigDir::new("nyaterm-start-tab-rename");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let config = SessionLaunchConfig::Local(LocalSessionConfig::default());
            failed_start(app, "failed", 1, Some(config.clone()));
            let target = app.session.start_request_target("failed").unwrap();
            app.session
                .dialogs
                .open_tab_rename(target.clone(), "before");
            let failed = app.session.start.take_failed_for_retry("failed").unwrap();
            app.session
                .start
                .begin_preparation("retry".into(), failed.pending);
            let options = SavedConnectionStartOptions {
                custom_name: Some("stale snapshot".into()),
                request_id: Some("retry".into()),
                ..Default::default()
            };
            app.session
                .dialogs
                .apply_text_input("rename", "  during preparation  ".into());
            assert!(app.submit_rename_session(cx));
            assert_eq!(
                app.prepare_session_start_options(options)
                    .custom_name
                    .as_deref(),
                Some("during preparation")
            );
            app.session
                .dialogs
                .open_tab_rename(target.clone(), "during preparation");
            app.session
                .dialogs
                .apply_text_input("rename", "after success".into());
            app.apply_session_start_event(success("retry", "connected", config), cx);
            assert_eq!(
                app.session.custom_name("connected"),
                Some("during preparation")
            );
            app.select_session("other".into(), cx);
            assert!(app.submit_rename_session(cx));
            assert_eq!(app.session.custom_name("connected"), Some("after success"));
            assert_eq!(app.session.custom_name("other"), None);
            assert_eq!(app.session.active_id(), Some("other"));
            app.session.dialogs.open_tab_rename(
                TabActionTarget::Session("connected".into()),
                "after success",
            );
            app.session.remove_session_catalog("connected");
            app.session
                .dialogs
                .apply_text_input("rename", String::new());
            assert!(
                app.submit_rename_session(cx),
                "closing the target also ends an empty rename"
            );
            assert!(app.session.dialogs.rename_target().is_none());
            assert_eq!(app.session.custom_name("other"), None);
        })
    });
}

#[test]
fn start_tab_actions_follow_state_and_configuration_and_never_fall_back_to_another_session() {
    let root = TestConfigDir::new("nyaterm-start-tab-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            failed_start(
                app,
                "failed",
                1,
                Some(SessionLaunchConfig::Local(LocalSessionConfig::default())),
            );
            let target = app.session.start_request_target("failed").unwrap();
            let expected = [false, true, true, false, true, false, true, false, true];
            for (action, enabled) in TAB_MOUSE_ACTIONS.iter().zip(expected) {
                assert_eq!(
                    app.tab_target_action_enabled(&target, action),
                    enabled,
                    "failed: {action}"
                );
            }
            let failed = app.session.start.take_failed_for_retry("failed").unwrap();
            app.session
                .start
                .begin_preparation("retry".into(), failed.pending);
            let expected = [false, true, true, false, false, false, false, true, true];
            for (action, enabled) in TAB_MOUSE_ACTIONS.iter().zip(expected) {
                assert_eq!(
                    app.tab_target_action_enabled(&target, action),
                    enabled,
                    "pending: {action}"
                );
            }
            // A submitted worker can race with cancellation; preparation callbacks
            // are covered separately by request_can_start.
            app.session.start.pending.get_mut("retry").unwrap().preparing = false;
            app.run_tab_target_action(target.clone(), "disconnect_session", window, cx);
            assert!(app.session.start_request_cancelled("retry"));
            assert!(app.quick_switch_items().iter().any(|item| matches!(item,
                crate::models::QuickSwitchItem::Pending { request_id, subtitle, .. }
                    if request_id == "retry" && subtitle.starts_with(nyaterm_i18n::t!("terminal.connectionCancelled").as_ref()))));
            assert!(app.tab_target_action_enabled(&target, "reconnect_session"));
            app.apply_session_start_event(
                success(
                    "retry",
                    "late",
                    SessionLaunchConfig::Local(LocalSessionConfig::default()),
                ),
                cx,
            );
            assert!(!app.session.has_session("late"));
            assert!(app.session.start_request_cancelled("retry"));
            app.run_tab_target_action(target.clone(), "close_tab", window, cx);
            for action in TAB_MOUSE_ACTIONS {
                assert!(
                    !app.tab_target_action_enabled(&target, action),
                    "closed: {action}"
                );
                app.run_tab_target_action(target.clone(), action, window, cx);
            }
            assert!(app.session.has_session("other"));
            assert!(app.session.custom_name("other").is_none());
            assert!(!app.session.is_disconnected("other"));
        })
    });
}

struct StartTabActionsHost {
    app: gpui::Entity<crate::features::NyaTermApp>,
}

impl gpui::Render for StartTabActionsHost {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement as _, Styled as _};
        self.app.update(cx, |app, cx| {
            gpui::div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .child(app.session_tab_strip(cx))
                .child(app.tab_actions_overlay(window, cx))
        })
    }
}

#[test]
fn start_tab_mouse_buttons_open_and_dismiss_menus_and_middle_click_can_close() {
    let root = TestConfigDir::new("nyaterm-start-tab-mouse");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    app.update(&mut cx, |app, cx| {
        failed_start(app, "failed", 1, None);
        app.settings.set_tab_right_click_action("none".into());
        app.settings.set_tab_middle_click_action("close_tab".into());
        app.sync_component_theme(cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let focus = fixture_app.read(cx).terminal.input_focus().clone();
        window.focus(&focus, cx);
        StartTabActionsHost { app: fixture_app }
    });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let tab = cx.debug_bounds("failed-session-tab-failed").unwrap();
    cx.simulate_mouse_down(tab.center(), MouseButton::Right, Default::default());
    cx.simulate_mouse_up(tab.center(), MouseButton::Right, Default::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(cx.debug_bounds("start-tab-actions-menu").is_some());
    // An unavailable action is visibly present and cannot close the menu or launch a job.
    let disabled = cx.debug_bounds("tab-ctx-reconnect").unwrap();
    cx.simulate_click(disabled.center(), Default::default());
    app.read_with(cx, |app, _| {
        assert!(app.session.dialog_tab_actions_target().is_some());
        assert!(!app.session.start.has_pending());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(app.read(cx).session.dialog_tab_actions_target().is_none());
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
        let _ = window.draw(cx);
    });
    // An unavailable configured right-click action falls back to the same menu.
    app.update(cx, |app, _| {
        app.settings
            .set_tab_right_click_action("multiplex_ssh".into())
    });
    cx.simulate_mouse_down(tab.center(), MouseButton::Right, Default::default());
    cx.simulate_mouse_up(tab.center(), MouseButton::Right, Default::default());
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.session.dialog_tab_actions_target().is_some())
    });
    // Changing phase dismisses a menu captured against the old request.
    app.update(cx, |app, cx| {
        let failed = app.session.start.take_failed_for_retry("failed").unwrap();
        app.session
            .start
            .begin_preparation("retry".into(), failed.pending);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    app.read_with(cx, |app, _| {
        assert!(app.session.dialog_tab_actions_target().is_none())
    });
    let tab = cx.debug_bounds("pending-session-tab-retry").unwrap();
    cx.simulate_mouse_down(tab.center(), MouseButton::Middle, Default::default());
    cx.simulate_mouse_up(tab.center(), MouseButton::Middle, Default::default());
    app.read_with(cx, |app, _| {
        assert!(!app.session.start.has_pending());
        assert!(!app.session.start.has_failed());
        assert!(app.session.has_session("other"));
    });
}

#[test]
fn start_tab_duplicate_and_retry_keep_the_source_group_while_a_sibling_is_connecting() {
    let root = TestConfigDir::new("nyaterm-start-tab-duplicate");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.reconcile_terminal_windows();
            let group = app.current_terminal_group().unwrap();
            let placement = failed_start(
                app,
                "failed",
                0,
                Some(SessionLaunchConfig::Local(LocalSessionConfig {
                    encoding: "invalid-test-encoding".into(),
                    ..Default::default()
                })),
            );
            app.shell
                .reserve_terminal_start_group(placement.request_sequence, group.clone());
            let target = app.session.start_request_target("failed").unwrap();
            app.run_tab_target_action(target.clone(), "duplicate_session", window, cx);
            assert!(app.session.start.failed("failed").is_some());
            let tabs = app.session_strip_tabs(&Some(group));
            let index = tabs
                .iter()
                .position(|tab| tab.request_id.as_deref() == Some("failed"))
                .unwrap();
            let duplicate = tabs[index + 1].request_id.as_deref().unwrap();
            assert_ne!(duplicate, "failed");
            assert_eq!(
                app.session
                    .start
                    .failed(duplicate)
                    .unwrap()
                    .pending
                    .custom_name
                    .as_deref(),
                Some("custom failed")
            );
            assert!(!app.session.start.failed(duplicate).unwrap().pending.locked);
            let source = app.session.start.failed.get_mut("failed").unwrap();
            source.pending.source_connection_id = Some("saved".into());
            let saved = serde_json::from_value(serde_json::json!({
                "id":"saved", "name":"saved local", "type":"local_terminal", "encoding":"invalid-test-encoding"
            })).unwrap();
            app.connection_state.replace_loaded(vec![saved], Vec::new());
            let mut other = pending("another");
            other.source_connection_id = Some("saved".into());
            app.session.start.register_pending("busy".into(), other);
            assert!(app.tab_target_action_enabled(&target, "duplicate_session"));
            assert!(app.tab_target_action_enabled(&target, "reconnect_session"));
            let before = app.session_strip_tabs(&None).len();
            app.run_tab_target_action(target.clone(), "duplicate_session", window, cx);
            assert_eq!(app.session_strip_tabs(&None).len(), before + 1);
            assert_eq!(app.session.start.pending_count(), 1);
            app.run_tab_target_action(target.clone(), "reconnect_session", window, cx);
            assert_eq!(app.session_strip_tabs(&None).len(), before + 1);
            assert!(app.session.start_action_request(&target).unwrap().2.is_some());
            assert!(app.session.start.attempt("busy").check().is_ok());
            assert_eq!(app.session.start.pending_count(), 1);
        })
    });
}

#[test]
fn start_tab_double_click_respects_settings_and_close_buttons_stop_propagation() {
    use gpui::{MouseDownEvent, MouseUpEvent};
    for (connecting, action, close_button) in [
        (false, "close_tab", false),
        (true, "disconnect_session", false),
        (false, "multiplex_ssh", false),
        (true, "disconnect_session", true),
    ] {
        let root = TestConfigDir::new("nyaterm-start-tab-double-click");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "other");
        app.update(&mut cx, |app, cx| {
            failed_start(app, "target", 1, None);
            if connecting {
                let failed = app.session.start.take_failed_for_retry("target").unwrap();
                app.session
                    .start
                    .begin_preparation("target".into(), failed.pending);
            }
            app.settings.set_tab_double_click_action(action.into());
            app.sync_component_theme(cx);
        });
        let fixture_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, cx| {
            cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
            StartTabActionsHost { app: fixture_app }
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let selector = match (connecting, close_button) {
            (true, true) => "pending-session-tab-close-target",
            (true, false) => "pending-session-tab-target",
            (false, _) => "failed-session-tab-target",
        };
        let position = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 2,
        });
        app.read_with(cx, |app, _| {
            assert!(!app.session.start.has_pending());
            assert_eq!(
                app.session.start.has_failed(),
                !close_button && action != "close_tab"
            );
            assert_eq!(
                app.session.start_request_cancelled("target"),
                connecting && !close_button
            );
            assert!(app.session.has_session("other"));
            assert!(!app.session.is_disconnected("other"));
            if action == "multiplex_ssh" {
                assert_eq!(app.session.active_failed_request_id(), Some("target"));
            }
        });
    }
}

#[test]
fn tab_context_submenus_close_over_plain_rows_and_remain_usable_when_entered() {
    use crate::models::TabActionsSubmenu;

    let root = TestConfigDir::new("nyaterm-tab-submenu-hover");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "target");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |_, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        StartTabActionsHost { app: fixture_app }
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_tab_actions_at("target".into(), Some((8., 8.)), window, cx);
        });
        let _ = window.draw(cx);
    });

    for (trigger, submenu) in [
        ("tab-ctx-set-color", TabActionsSubmenu::Color),
        ("tab-ctx-ai", TabActionsSubmenu::Ai),
        ("tab-ctx-move-window", TabActionsSubmenu::MoveWindow),
    ] {
        for plain_row in [
            "tab-ctx-copy-name",
            "tab-ctx-rename",
            "tab-ctx-close-others",
        ] {
            let trigger_bounds = cx.debug_bounds(trigger).unwrap();
            cx.simulate_mouse_move(trigger_bounds.center(), None, Default::default());
            cx.run_until_parked();
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            assert_eq!(
                app.read_with(cx, |app, _| app.session.dialog_tab_actions_submenu()),
                Some(submenu)
            );

            // Cross the Rename row on the way to a lower color swatch.
            if submenu == TabActionsSubmenu::Color && plain_row == "tab-ctx-rename" {
                let rename = cx.debug_bounds(plain_row).unwrap();
                let crossing = gpui::point(rename.right() - gpui::px(12.), rename.center().y);
                cx.simulate_mouse_move(crossing, None, Default::default());
                cx.run_until_parked();
                assert_eq!(
                    app.read_with(cx, |app, _| app.session.dialog_tab_actions_submenu()),
                    Some(submenu),
                    "the diagonal path must not dismiss the color panel"
                );
                let panel = cx.debug_bounds("tab-actions-submenu").unwrap();
                cx.simulate_mouse_move(panel.center(), None, Default::default());
                cx.advance_clock(std::time::Duration::from_millis(350));
                assert_eq!(
                    app.read_with(cx, |app, _| app.session.dialog_tab_actions_submenu()),
                    Some(submenu)
                );
                cx.simulate_mouse_move(trigger_bounds.center(), None, Default::default());
            }
            let gutter = gpui::point(
                trigger_bounds.right() + gpui::px(2.),
                trigger_bounds.center().y,
            );
            cx.simulate_mouse_move(gutter, None, Default::default());
            cx.run_until_parked();
            assert_eq!(
                app.read_with(cx, |app, _| app.session.dialog_tab_actions_submenu()),
                Some(submenu),
                "crossing the menu gutter toward a submenu must keep it open"
            );

            let panel = cx.debug_bounds("tab-actions-submenu").unwrap();
            cx.simulate_mouse_move(panel.center(), None, Default::default());
            cx.run_until_parked();
            assert_eq!(
                app.read_with(cx, |app, _| app.session.dialog_tab_actions_submenu()),
                Some(submenu),
                "entering a submenu must keep it open"
            );

            let position = cx.debug_bounds(plain_row).unwrap().center();
            cx.simulate_mouse_move(position, None, Default::default());
            cx.run_until_parked();
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            app.read_with(cx, |app, _| {
                assert_eq!(
                    app.session.dialog_tab_actions_submenu(),
                    None,
                    "{trigger} must close when hovering {plain_row}, including disabled rows"
                );
                assert_eq!(app.session.dialog_tab_actions_session_id(), Some("target"));
            });
            assert!(cx.debug_bounds("tab-actions-submenu").is_none());
        }
    }
}

#[test]
fn tab_rename_dialog_focuses_and_selects_all_once_when_opened_from_the_context_menu() {
    use nyaterm_ui::NyaDialogWindowExt as _;

    let root = TestConfigDir::new("nyaterm-tab-rename-focus");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "target");
    app.update(&mut cx, |app, cx| {
        app.settings.set_tab_right_click_action("none".into());
        app.sync_component_theme(cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(move |cx| {
            cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
            StartTabActionsHost { app: fixture_app }
        });
        nyaterm_ui::nya_root(content, window, cx)
    });
    let target = TabActionTarget::Session("target".into());
    for name in ["172.16.0.100", "服务器标签"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert!(app.session.rename_tab_target(&target, name.into()));
                window.focus(app.terminal.input_focus(), cx);
                cx.notify();
            });
            let _ = window.draw(cx);
        });
        let tab = cx.debug_bounds("session-tab-target").unwrap();
        cx.simulate_mouse_down(tab.center(), MouseButton::Right, Default::default());
        cx.simulate_mouse_up(tab.center(), MouseButton::Right, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let rename = cx.debug_bounds("tab-ctx-rename").unwrap();
        cx.simulate_click(rename.center(), Default::default());
        cx.run_until_parked();
        let input = cx.update(|window, cx| {
            let _ = window.draw(cx);
            let input = app.read(cx).existing_text_input("session.rename").unwrap();
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
            let component = input.read(cx).component_state().unwrap();
            assert_eq!(component.read(cx).selected_range(), 0..name.len());
            input
        });
        cx.simulate_input("新名称");
        cx.run_until_parked();
        cx.simulate_keystrokes("home");
        cx.update(|window, cx| {
            assert_eq!(input.read(cx).value(cx), "新名称");
            assert_eq!(app.read(cx).session.dialogs.rename_draft(), "新名称");
            app.update(cx, |_, cx| cx.notify());
            let _ = window.draw(cx);
            let component = input.read(cx).component_state().unwrap();
            assert_eq!(component.read(cx).selected_range(), 0..0);
        });
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            assert!(!input.read(cx).component_focus_handle(cx).is_focused(window));
        });
        cx.simulate_keystrokes("shift-tab");
        cx.update(|window, cx| {
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
            let _ = window.draw(cx);
        });
        let save = cx.debug_bounds("nya-dialog-action-button").unwrap();
        cx.simulate_click(save.center(), Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(app.read(cx).session.custom_name("target"), Some("新名称"));
            assert!(!window.has_active_nya_dialog(cx));
            app.update(cx, |app, cx| {
                app.open_rename_tab_target(target.clone(), window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            let reopened = app.read(cx).existing_text_input("session.rename").unwrap();
            assert_ne!(input, reopened);
            assert!(
                reopened
                    .read(cx)
                    .component_focus_handle(cx)
                    .is_focused(window)
            );
            let component = reopened.read(cx).component_state().unwrap();
            assert_eq!(component.read(cx).selected_range(), 0.."新名称".len());
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(!window.has_active_nya_dialog(cx));
            assert!(app.read(cx).existing_text_input("session.rename").is_none());
            assert_eq!(app.read(cx).session.custom_name("target"), Some("新名称"));
        });
    }
}

#[test]
fn tab_rename_deferred_focus_skips_closed_inputs_and_dialogs_covered_by_another_modal() {
    use gpui::IntoElement as _;
    use nyaterm_ui::NyaDialogWindowExt as _;

    let root = TestConfigDir::new("nyaterm-tab-rename-deferred-focus");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "target");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(move |cx| {
            cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
            StartTabActionsHost { app: fixture_app }
        });
        nyaterm_ui::nya_root(content, window, cx)
    });
    let closed_input = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_rename_session("target".into(), window, cx);
            let input = app.existing_text_input("session.rename").unwrap();
            app.close_rename_session(cx);
            window.close_nya_dialog(cx);
            app.open_rename_session("target".into(), window, cx);
            input
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(closed_input.read(cx).component_state().is_none());
        let input = app.read(cx).existing_text_input("session.rename").unwrap();
        assert_ne!(closed_input, input);
        assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
        app.update(cx, |app, cx| {
            app.close_rename_session(cx);
            window.close_nya_dialog(cx);
        });
    });
    let covered_input = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_rename_session("target".into(), window, cx);
            let input = app.existing_text_input("session.rename").unwrap();
            app.open_content_dialog(
                "Another dialog".into(),
                320.,
                |_, _, _| gpui::div().into_any_element(),
                |_, _| {},
                window,
                cx,
            );
            input
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(
            !covered_input
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window)
        );
        app.update(cx, |app, cx| app.close_rename_session(cx));
        window.close_all_nya_dialogs(cx);
    });
}

#[test]
fn start_tab_rename_dialog_dismisses_itself_when_its_target_is_closed() {
    use nyaterm_ui::NyaDialogWindowExt as _;
    let root = TestConfigDir::new("nyaterm-start-tab-rename-dismiss");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "other");
    let target = app.update(&mut cx, |app, cx| {
        failed_start(app, "target", 1, None);
        app.sync_component_theme(cx);
        app.session.start_request_target("target").unwrap()
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(move |cx| {
            cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
            StartTabActionsHost { app: fixture_app }
        });
        nyaterm_ui::nya_root(content, window, cx)
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_rename_tab_target(target, window, cx))
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        assert!(window.has_active_nya_dialog(cx));
    });
    app.update(cx, |app, cx| {
        app.close_failed_session_start("target".into(), cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        assert!(app.read(cx).session.dialogs.rename_target().is_none());
        assert!(app.read(cx).session.has_session("other"));
    });
}

#[test]
fn batch_close_actions_enable_around_failed_start_tabs() {
    // #1622 A1: a failed connection attempt occupies a strip slot, so the
    // session tab menu enables Close All Inactive / Close Right by real
    // strip positions instead of staying greyed out.
    let root = TestConfigDir::new("nyaterm-1622-enablement");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    let baseline = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("alpha", "alpha")))
        .expect("local tab policy");
    assert!(!baseline.availability.close_inactive);
    assert!(!baseline.availability.close_right);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "failed", 1, None);
        })
    });
    let policy = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("alpha", "alpha")))
        .expect("local tab policy");
    assert!(policy.availability.close_inactive);
    assert!(policy.availability.close_right);
}

#[test]
fn close_right_stays_disabled_when_the_only_start_tab_is_on_the_left() {
    let root = TestConfigDir::new("nyaterm-1622-enablement-left");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "left", 0, None);
        })
    });
    let policy = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("alpha", "alpha")))
        .expect("local tab policy");
    assert!(policy.availability.close_inactive);
    assert!(!policy.availability.close_right);
}

#[test]
fn close_all_sessions_covers_failed_and_pending_start_tabs() {
    // #1622 A2: Close All must leave no orphan connection-attempt tabs.
    let root = TestConfigDir::new("nyaterm-1622-close-all");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "failed", 1, None);
            let mut request = pending("later");
            request.tab_placement = Some(app.session.start.allocate_tab_placement(2));
            app.session.start.register_pending("later".into(), request);
            assert_eq!(app.session_strip_tabs(&None).len(), 3);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| app.close_all_sessions(cx));
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert_eq!(app.session.start_failed_entries().count(), 0);
            assert_eq!(app.session.start_pending_entries().count(), 0);
        })
    });
}

#[test]
fn close_inactive_sessions_covers_start_tabs_and_keeps_the_anchor() {
    let root = TestConfigDir::new("nyaterm-1622-close-inactive");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "failed", 1, None);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.close_inactive_sessions("alpha".into(), cx)
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert_eq!(app.session.start_failed_entries().count(), 0);
            assert!(app.session.has_session("alpha"));
        })
    });
}

#[test]
fn close_sessions_to_right_covers_right_side_start_tabs_only() {
    let root = TestConfigDir::new("nyaterm-1622-close-right");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "left", 0, None);
            let mut request = pending("later");
            request.tab_placement = Some(app.session.start.allocate_tab_placement(2));
            app.session.start.register_pending("later".into(), request);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.close_sessions_to_right("alpha".into(), cx)
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert_eq!(app.session.start_pending_entries().count(), 0);
            assert!(
                app.session
                    .start_failed_entries()
                    .any(|(id, _)| id == "left")
            );
        })
    });
}

#[test]
fn tab_action_policy_follows_the_group_strip_of_the_anchored_tab() {
    // #1622 R1: enablement must be judged against the terminal group's strip
    // that renders the tab, not the global tab list.
    let root = TestConfigDir::new("nyaterm-1622-group-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("beta", metadata);
            app.shell.restore_terminal_window_tree(Some(
                crate::models::TerminalWindowNode::Split {
                    id: "split".into(),
                    direction: crate::models::WorkspaceSplitDirection::Vertical,
                    ratio_percent: 50,
                    first: Box::new(crate::models::TerminalWindowNode::Leaf {
                        id: "left".into(),
                        tab_ids: vec!["alpha".into()],
                        active_tab_id: Some("alpha".into()),
                    }),
                    second: Box::new(crate::models::TerminalWindowNode::Leaf {
                        id: "right".into(),
                        tab_ids: vec!["beta".into()],
                        active_tab_id: Some("beta".into()),
                    }),
                },
            ));
            app.shell.workspace.focused_group = Some("left".into());
            let placement = failed_start(app, "failed", 1, None);
            app.shell
                .reserve_terminal_start_group(placement.request_sequence, "right".into());
        })
    });
    // "alpha" sits alone in the left group; the failed attempt belongs to the
    // right group, so the left group's actions stay disabled.
    let alpha = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("alpha", "alpha")))
        .expect("alpha policy");
    assert!(!alpha.availability.close_inactive);
    assert!(!alpha.availability.close_right);
    // "beta" sees the failed attempt to its right in the right group.
    let beta = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("beta", "beta")))
        .expect("beta policy");
    assert!(beta.availability.close_inactive);
    assert!(beta.availability.close_right);
}

#[test]
fn close_right_from_a_real_tab_sees_the_attempt_on_its_right() {
    // #1622 A1 acceptance: with a real session tab plus a failed connection
    // attempt tab to its right, Close Right / Close Inactive enable from the
    // REAL tab's menu, not just from the attempt's menu.
    let root = TestConfigDir::new("nyaterm-1622-real-anchor-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "failed", 1, None);
        })
    });
    let policy = cx
        .update(|_, cx| app.update(cx, |app, _| app.tab_action_policy_for("alpha", "alpha")))
        .expect("alpha policy");
    assert!(policy.availability.close_inactive);
    assert!(policy.availability.close_right);
}

#[test]
fn close_sessions_to_right_with_a_stale_anchor_closes_nothing() {
    // #1622 R2: an unresolvable anchor short-circuits before any
    // connection-attempt tab is touched.
    let root = TestConfigDir::new("nyaterm-1622-stale-anchor");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "right", 1, None);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.close_sessions_to_right("ghost".into(), cx)
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert!(
                app.session
                    .start_failed_entries()
                    .any(|(id, _)| id == "right")
            );
            assert!(app.session.has_session("alpha"));
        })
    });
}

#[test]
fn close_all_confirm_clears_an_attempt_only_state_without_a_dialog() {
    // #1622 R3: with only a failed attempt tab left, Close All must clear it
    // instead of reporting "no sessions to close".
    use nyaterm_ui::NyaDialogWindowExt as _;
    let root = TestConfigDir::new("nyaterm-1622-attempt-only");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            failed_start(app, "failed", 1, None);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| app.close_session("alpha".into(), cx));
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert!(!app.session.has_session("alpha"));
            assert_eq!(app.session.start_failed_entries().count(), 1);
        })
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_close_all_sessions_confirm(window, cx)
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            assert_eq!(app.session.start_failed_entries().count(), 0);
            assert_eq!(app.session.start_pending_entries().count(), 0);
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_closes_attempts_and_confirms_for_disconnected_sessions() {
    // #1622 B2: failed attempt tabs close immediately; disconnected real
    // sessions are gated behind a confirmation dialog and untouched until
    // confirmed; pending (still-connecting) attempt tabs are not interrupted
    // and stay open. The dialog window is hosted under nyaterm_ui::nya_root
    // so component overlay state is initialized (same setup as activation
    // tests).
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-close-interrupted");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            failed_start(app, "f1", 1, None);
            app.session
                .start
                .register_pending("p1".into(), pending("pending"));
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        app.update(cx, |app, _| {
            assert!(app.has_interrupted_sessions());
            assert!(!app.session.start_failed_entries().any(|(id, _)| id == "f1"));
            // The pending attempt survives the interrupted close.
            assert!(app.session.start.pending.contains_key("p1"));
            assert!(app.session.has_session("alpha"));
        });
        assert!(window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_excludes_pending_attempts() {
    // #1622 B2 refinement: a pending (still-connecting) attempt tab alone
    // must not enable the unified entry nor be closed by it; a failed attempt
    // tab or a disconnected real session does enable it.
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-pending");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            app.session
                .start
                .register_pending("p1".into(), pending("pending"));
            assert!(!app.has_interrupted_sessions());
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        app.update(cx, |app, _| {
            assert!(app.session.start.pending.contains_key("p1"));
            assert_eq!(&*app.shell.status(), "no interrupted sessions to close");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
    // A failed attempt tab enables the entry.
    cx.update(|cx| {
        app.update(cx, |app, _| {
            failed_start(app, "f1", 2, None);
            assert!(app.has_interrupted_sessions());
        })
    });
    // A disconnected real session enables the entry too.
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            assert!(app.has_interrupted_sessions());
        })
    });
}

#[test]
fn close_all_interrupted_preserves_pending_reconnects_before_and_after_dialog_open() {
    use nyaterm_remote_desktop::RemoteDesktopViewState;
    use nyaterm_ui::NyaDialogWindowExt as _;

    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }

    for remote in [false, true] {
        for reconnect_before_dialog in [false, true] {
            let root = TestConfigDir::new("nyaterm-1622-interrupted-reconnect-pending");
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
            app.update(&mut cx, |app, cx| {
                app.sync_component_theme(cx);
                app.session.metadata_mut("alpha").unwrap().disconnected = true;
                if remote {
                    app.remote_desktop.insert_disconnected("alpha".into());
                }
            });
            let fixture = cx.new(|_| DialogHost);
            let (_, ref mut wcx) = cx.add_window_view(move |window, cx| {
                nyaterm_ui::nya_root(fixture.clone(), window, cx)
            });
            wcx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            let begin_reconnect = |app: &mut crate::features::NyaTermApp| {
                if remote {
                    app.remote_desktop
                        .set_view_state_for_test("alpha", RemoteDesktopViewState::Reconnecting);
                    assert!(app.remote_desktop.start_is_pending("alpha"));
                } else {
                    let mut request = pending("reconnect");
                    request.reconnect_session_id = Some("alpha".into());
                    app.session
                        .start
                        .register_pending("reconnect".into(), request);
                    assert!(app.session.start_reconnect_is_pending("alpha"));
                }
                assert!(app.session.is_disconnected("alpha"));
                assert!(!app.has_interrupted_sessions());
            };
            if reconnect_before_dialog {
                app.update(wcx, |app, _| begin_reconnect(app));
            }
            wcx.update(|window, cx| {
                app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
            });
            wcx.run_until_parked();
            wcx.update(|window, cx| {
                assert_eq!(window.has_active_nya_dialog(cx), !reconnect_before_dialog);
                let _ = window.draw(cx);
            });
            if !reconnect_before_dialog {
                app.update(wcx, |app, _| begin_reconnect(app));
                let action = wcx
                    .debug_bounds("nya-dialog-action-button")
                    .expect("confirm dialog action button");
                wcx.simulate_click(action.center(), Default::default());
                wcx.run_until_parked();
            }
            wcx.update(|window, cx| {
                app.update(cx, |app, _| {
                    assert!(app.session.has_session("alpha"));
                    assert!(!app.shell.session_tab_is_hidden("alpha"));
                    assert_eq!(&*app.shell.status(), "no interrupted sessions to close");
                    if remote {
                        assert!(app.remote_desktop.start_is_pending("alpha"));
                    } else {
                        assert!(app.session.start_reconnect_is_pending("alpha"));
                    }
                });
                assert!(!window.has_active_nya_dialog(cx));
            });
        }
    }
}

#[test]
fn close_all_interrupted_keeps_connected_sibling_pane_of_split_tab() {
    // #1622 P1 regression: confirming the interrupted close for a
    // disconnected pane that shares its tab with a connected sibling pane
    // must close only the disconnected leaf; the sibling pane and its tab
    // stay alive.
    use crate::models::{WorkspacePaneNode, WorkspaceSplitDirection};
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-split-pane-close");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.register_session("beta", metadata);
            app.shell.insert_workspace_pane_root(
                "alpha".into(),
                WorkspacePaneNode::Split {
                    id: "split".into(),
                    direction: WorkspaceSplitDirection::Horizontal,
                    ratio_percent: 50,
                    first: Box::new(WorkspacePaneNode::leaf("alpha")),
                    second: Box::new(WorkspacePaneNode::leaf("beta")),
                },
            );
            // Only the tab root pane is interrupted; the sibling stays up.
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(!app.session.has_session("alpha"));
            assert!(app.session.has_session("beta"));
            assert_eq!(app.tab_root_for_session("beta"), "beta");
            assert!(
                app.ordered_tab_sessions()
                    .iter()
                    .any(|session| session.id == "beta")
            );
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_counts_referenced_split_pane_as_hidden() {
    // A referenced pane leaves the workspace but its session remains alive for
    // the editor. Batch accounting must treat that as a successful hide and
    // keep the connected sibling pane in the split tab.
    use crate::features::test_support::editor_document;
    use crate::models::{WorkspacePaneNode, WorkspaceSplitDirection};
    use nyaterm_core::InternalEditorDisplay;
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-split-hidden");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.register_session("beta", metadata);
            app.shell.insert_workspace_pane_root(
                "alpha".into(),
                WorkspacePaneNode::Split {
                    id: "split".into(),
                    direction: WorkspaceSplitDirection::Horizontal,
                    ratio_percent: 50,
                    first: Box::new(WorkspacePaneNode::leaf("alpha")),
                    second: Box::new(WorkspacePaneNode::leaf("beta")),
                },
            );
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            app.transfer.open_editor_tab(editor_document(
                "alpha",
                "/open.txt",
                InternalEditorDisplay::Window,
            ));
        });
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(app.session.has_session("alpha"));
            assert!(app.shell.session_tab_is_hidden("alpha"));
            assert!(app.session.has_session("beta"));
            assert_eq!(&*app.shell.status(), "closed all interrupted sessions");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_confirm_skips_sessions_recovered_while_dialog_open() {
    // #1622 P1 regression: the confirm callback must revalidate targets. A
    // session that reconnects after the dialog opened stays open, and when
    // nothing is interrupted anymore the confirm closes nothing and reports
    // the empty result instead of closing blind.
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-stale-confirm");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    // The session reconnects while the confirmation is still open.
    wcx.update(|_window, cx| {
        app.update(cx, |app, _| {
            app.session.metadata_mut("alpha").unwrap().disconnected = false;
        })
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(app.session.has_session("alpha"));
            assert_eq!(&*app.shell.status(), "no interrupted sessions to close");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_inactive_sessions_only_touches_the_anchors_terminal_group() {
    // #1622 P2: with a split terminal window, "Close All Inactive Sessions"
    // from a tab in the left group must close only the left group's other
    // tabs (real and attempt alike); the right group keeps its session,
    // failed attempt and pending attempt untouched. Enablement and executed
    // scope must agree on the same group.
    let root = TestConfigDir::new("nyaterm-1622-inactive-group-scope");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    let cx = &mut session_focus_test_window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("beta", metadata);
            app.shell.restore_terminal_window_tree(Some(
                crate::models::TerminalWindowNode::Split {
                    id: "split".into(),
                    direction: crate::models::WorkspaceSplitDirection::Vertical,
                    ratio_percent: 50,
                    first: Box::new(crate::models::TerminalWindowNode::Leaf {
                        id: "left".into(),
                        tab_ids: vec!["alpha".into()],
                        active_tab_id: Some("alpha".into()),
                    }),
                    second: Box::new(crate::models::TerminalWindowNode::Leaf {
                        id: "right".into(),
                        tab_ids: vec!["beta".into()],
                        active_tab_id: Some("beta".into()),
                    }),
                },
            ));
            app.shell.workspace.focused_group = Some("left".into());
            // Left group gains a failed attempt next to alpha; the right group
            // keeps a failed attempt and a still-connecting one.
            let placement = failed_start(app, "failed-x", 1, None);
            app.shell
                .reserve_terminal_start_group(placement.request_sequence, "left".into());
            let placement = failed_start(app, "failed-y", 2, None);
            app.shell
                .reserve_terminal_start_group(placement.request_sequence, "right".into());
            let placement = app.session.start.allocate_tab_placement(3);
            let mut request = pending("pending-z");
            request.tab_placement = Some(placement);
            app.session
                .start
                .register_pending("pending-z".into(), request);
            app.shell
                .reserve_terminal_start_group(placement.request_sequence, "right".into());
            // Enablement agrees with the group scope: alpha sees the left
            // group's other tab, beta sees the right group's.
            let alpha = app
                .tab_action_policy_for("alpha", "alpha")
                .expect("alpha policy");
            assert!(alpha.availability.close_inactive);
        })
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.close_inactive_sessions("alpha".into(), cx);
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            // Left group's other tab is gone...
            assert!(app.session.start.failed("failed-x").is_none());
            assert!(app.session.has_session("alpha"));
            // ...while everything in the right group survived: the other
            // group's real session, failed attempt and pending attempt.
            assert!(app.session.has_session("beta"));
            assert!(app.session.start.failed("failed-y").is_some());
            assert_eq!(app.session.start.pending_count(), 1);
            assert!(app.session.start.attempt("pending-z").check().is_ok());
        })
    });
}

#[test]
fn close_all_interrupted_includes_remote_desktop_interrupted_views() {
    // #1622 P3: a remote-desktop pane in the Failed/Disconnected view state
    // is interrupted even without the metadata `disconnected` flag: it
    // enables the entry, joins the confirmation count and closes on confirm.
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-remote-view");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("rdp", metadata);
            app.remote_desktop.insert_disconnected("rdp".into());
            // No metadata flag was set — the view state alone marks it
            // interrupted.
            assert!(!app.session.is_disconnected("rdp"));
            assert!(app.has_interrupted_sessions());
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        // The remote pane is counted, so the confirmation dialog opens.
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(!app.remote_desktop.is_session("rdp"));
            assert!(!app.session.has_session("rdp"));
            assert_eq!(&*app.shell.status(), "closed all interrupted sessions");
            assert!(app.session.has_session("alpha"));
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_reports_locked_tabs_instead_of_promising_a_full_close() {
    // #1622 P3: locked tabs stay in the enablement/count scope (parity with
    // Close All / Inactive / Right) but must not be reported as closed: the
    // confirm closes the unlocked panes and states how many locked tabs were
    // left open.
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-locked-report");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("beta", metadata);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            app.session.metadata_mut("beta").unwrap().disconnected = true;
            app.session.set_tab_locked("beta", true);
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        // Both interrupted panes are counted, locked one included (parity).
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(!app.session.has_session("alpha"));
            assert!(app.session.has_session("beta"));
            assert_eq!(
                &*app.shell.status(),
                "closed 1 interrupted session(s); 1 locked tab(s) left open"
            );
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

/// One-pane tmux projection for `host`, mirroring the helper in
/// `features/tmux/tests.rs` (which is module-local there).
fn interrupted_tmux_state(host: &str, pane: u32) -> nyaterm_transport::tmux::TmuxStatePayload {
    use nyaterm_transport::tmux::{TmuxStatePayload, TmuxUiNode, TmuxWindowInfo};
    TmuxStatePayload {
        control_session_id: host.into(),
        exited: false,
        windows: vec![TmuxWindowInfo {
            id: "@0".into(),
            name: "window".into(),
            index: 0,
            active: true,
            tree: Some(TmuxUiNode::Pane {
                pane_id: format!("%{pane}"),
                session_id: format!("{host}::pane{pane}"),
                name: "pane".into(),
            }),
        }],
        panes: vec![TmuxUiNode::Pane {
            pane_id: format!("%{pane}"),
            session_id: format!("{host}::pane{pane}"),
            name: "pane".into(),
        }],
        active_window_id: Some("@0".into()),
        active_pane_session_id: Some(format!("{host}::pane{pane}")),
    }
}

#[test]
fn close_all_interrupted_keeps_close_failed_status_when_a_target_remains_open() {
    // #1622 P2: the batch close must not assume success. A projected tmux
    // pane close goes through the pane-close primitive, whose remote submit
    // can fail (or only take effect on a later layout event); the target
    // stays present and the primitive's `close failed: …` status must stay
    // visible instead of being overwritten with an all-clear. Here the
    // pane has no transport-managed session, so the submit errors out.
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-close-failed");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "host");
    let pane_id = "host::pane7";
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.session.mark_restore_complete();
            app.sync_component_theme(cx);
            app.handle_session_tmux_state_event(
                "host".into(),
                interrupted_tmux_state("host", 7),
                cx,
            );
            if app.session.metadata(pane_id).is_none() {
                let metadata = app.session.metadata("host").unwrap().clone();
                app.session.register_session_metadata(pane_id, metadata);
            }
            app.session.metadata_mut(pane_id).unwrap().disconnected = true;
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            // The failed target is still there…
            assert!(app.session.has_session(pane_id));
            // …and the status tells the truth: the primitive's error stays
            // visible, never an all-clear claiming everything closed.
            let status = app.shell.status();
            assert!(
                status.starts_with("close failed:"),
                "expected preserved close-failed status, got: {status}"
            );
            assert!(
                !status.contains("closed all interrupted sessions"),
                "batch status must not promise a full close: {status}"
            );
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_hidden_referenced_session_counts_as_closed() {
    // #1622 P2: an interrupted session still referenced by an open editor is
    // hidden (tab leaves the strip) while the session stays alive. The batch
    // must count that as closed, not failed: the status must not claim a
    // close failure and must not drop the session's editor-owned state.
    use crate::features::test_support::editor_document;
    use nyaterm_core::InternalEditorDisplay;
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-hidden-retained");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            let file = editor_document("alpha", "/open.txt", InternalEditorDisplay::Window);
            app.transfer.open_editor_tab(file);
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            // The tab is gone from the strip and hidden, the session lives.
            assert!(!app.workspace_tab_ids().iter().any(|id| id == "alpha"));
            assert!(app.shell.session_tab_is_hidden("alpha"));
            assert!(app.session.has_session("alpha"));
            // The retained session is a successful user-visible close, not a
            // failure: no failed/pending/locked text in the status.
            assert_eq!(&*app.shell.status(), "closed all interrupted sessions");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_hidden_and_removed_sessions_report_all_closed() {
    // #1622 P2 mixed case: one referenced interrupted session (tab hidden,
    // session retained) plus one ordinary disconnected session (fully
    // removed). Both tabs clear and the status reports both closed with no
    // failed/pending/locked text.
    use crate::features::test_support::editor_document;
    use nyaterm_core::InternalEditorDisplay;
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-hidden-mixed");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("beta", metadata);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            app.session.metadata_mut("beta").unwrap().disconnected = true;
            let file = editor_document("alpha", "/open.txt", InternalEditorDisplay::Window);
            app.transfer.open_editor_tab(file);
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(!app.workspace_tab_ids().iter().any(|id| id == "alpha"));
            assert!(!app.workspace_tab_ids().iter().any(|id| id == "beta"));
            assert!(app.shell.session_tab_is_hidden("alpha"));
            assert!(app.session.has_session("alpha"));
            assert!(!app.session.has_session("beta"));
            let status = app.shell.status();
            assert_eq!(&*status, "closed all interrupted sessions");
            assert!(!status.contains("failed"), "no failure text: {status}");
            assert!(!status.contains("pending"), "no pending text: {status}");
            assert!(!status.contains("locked"), "no locked text: {status}");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_confirm_skips_remote_view_recovered_while_dialog_open() {
    // #1622 P1 symmetry for remote-desktop views: an RDP/VNC pane whose view
    // reconnects while the confirmation is open is not interrupted anymore,
    // so the confirm leaves it untouched (terminal-session recovery is
    // covered by the metadata-flag test).
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-interrupted-rdp-recovered");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("rdp", metadata);
            app.remote_desktop.insert_disconnected("rdp".into());
            assert!(app.has_interrupted_sessions());
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    // The remote-desktop view reconnects while the dialog is still open.
    wcx.update(|_window, cx| {
        app.update(cx, |app, _| {
            app.remote_desktop.set_view_state_for_test(
                "rdp",
                nyaterm_remote_desktop::RemoteDesktopViewState::Connected,
            );
        })
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(app.remote_desktop.is_session("rdp"));
            assert_eq!(&*app.shell.status(), "no interrupted sessions to close");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
}

#[test]
fn close_all_interrupted_hidden_referenced_session_does_not_reenable_the_entry() {
    // #1622 P2 hidden target set: after a batch close hides referenced
    // interrupted session A (the session stays alive for its editor tab) and
    // removes ordinary disconnected session B, A alone must not keep the
    // interrupted entry enabled. A second invocation must open no dialog,
    // change nothing, and leave A's session plus editor reference alive.
    use crate::features::test_support::editor_document;
    use nyaterm_core::InternalEditorDisplay;
    use nyaterm_ui::NyaDialogWindowExt as _;
    struct DialogHost;
    impl gpui::Render for DialogHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::Styled as _;
            gpui::div().size_full()
        }
    }
    let root = TestConfigDir::new("nyaterm-1622-hidden-no-reenable");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    cx.update(|cx| {
        app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("alpha").unwrap().clone();
            app.session.register_session_metadata("beta", metadata);
            app.session.metadata_mut("alpha").unwrap().disconnected = true;
            app.session.metadata_mut("beta").unwrap().disconnected = true;
            let file = editor_document("alpha", "/open.txt", InternalEditorDisplay::Window);
            app.transfer.open_editor_tab(file);
        })
    });
    let fixture = cx.new(|_| DialogHost);
    let (_, ref mut wcx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    // First batch close: A's tab is hidden, B is removed, all closed.
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        let _ = window.draw(cx);
    });
    let action = wcx
        .debug_bounds("nya-dialog-action-button")
        .expect("confirm dialog action button");
    wcx.simulate_click(action.center(), Default::default());
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, _| {
            assert!(app.shell.session_tab_is_hidden("alpha"));
            assert!(app.session.has_session("alpha"));
            assert!(!app.session.has_session("beta"));
            assert_eq!(&*app.shell.status(), "closed all interrupted sessions");
        });
        assert!(!window.has_active_nya_dialog(cx));
    });
    // The hidden referenced session alone must not re-enable the menu entry.
    wcx.update(|_window, cx| {
        app.update(cx, |app, _| {
            assert!(!app.has_interrupted_sessions());
        })
    });
    // Second invocation: no dialog opens, nothing changes, A and its editor
    // reference stay alive.
    wcx.update(|window, cx| {
        app.update(cx, |app, cx| app.close_all_interrupted_sessions(window, cx));
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| {
        let _ = window.draw(cx);
        assert!(!window.has_active_nya_dialog(cx));
        app.update(cx, |app, _| {
            assert_eq!(&*app.shell.status(), "no interrupted sessions to close");
            assert!(app.shell.session_tab_is_hidden("alpha"));
            assert!(app.session.has_session("alpha"));
            assert!(
                app.transfer
                    .editor_documents()
                    .iter()
                    .any(|document| document.session_id.as_deref() == Some("alpha")),
                "editor reference must stay alive"
            );
        });
    });
}

#[test]
fn failure_page_right_click_menu_keeps_baseline_rows_then_close_all_interrupted() {
    // #1622: right-clicking the connection-failure page opens the same tab
    // menu the strip shows for that attempt: the upstream baseline rows in
    // their baseline order, with Close All Interrupted Sessions appended
    // right after Close. The branch-added edit/batch rows must be gone.
    let root = TestConfigDir::new("nyaterm-1622-failure-page-menu");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "alpha");
    app.update(&mut cx, |app, cx| {
        failed_start(app, "failed", 1, None);
        app.sync_component_theme(cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |_, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        StartTabActionsHost { app: fixture_app }
    });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_connection_failure_page_actions(
                crate::features::view_widgets::connection_failure::FailedConnectionTarget::Start(
                    "failed".into(),
                ),
                (8., 8.),
                window,
                cx,
            );
        });
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("start-tab-actions-menu").is_some());
    for id in [
        "tab-ctx-rename",
        "tab-ctx-copy-name",
        "tab-ctx-copy-ip",
        "tab-ctx-duplicate",
        "tab-ctx-multiplex",
        "tab-ctx-reconnect",
        "tab-ctx-disconnect",
        "tab-ctx-close",
        "tab-ctx-close-interrupted",
    ] {
        assert!(
            cx.debug_bounds(id).is_some(),
            "start menu row {id} must render"
        );
    }
    for removed in [
        "tab-ctx-edit-connection",
        "tab-ctx-close-others",
        "tab-ctx-close-right",
        "tab-ctx-close-all",
    ] {
        assert!(
            cx.debug_bounds(removed).is_none(),
            "branch-added row {removed} must not be in the start menu"
        );
    }
    // Close All Interrupted Sessions sits immediately after Close.
    let close = cx.debug_bounds("tab-ctx-close").unwrap();
    let interrupted = cx.debug_bounds("tab-ctx-close-interrupted").unwrap();
    assert!(interrupted.origin.y > close.origin.y);
    // Availability: the failed attempt is an interrupted state, so the row is
    // live for its target and clicking it closes the attempt immediately.
    app.read_with(cx, |app, _| {
        assert!(app.has_interrupted_sessions());
        let target = app.session.start_request_target("failed").unwrap();
        assert!(app.tab_target_action_enabled(&target, "close_all_interrupted"));
        assert!(app.tab_target_action_enabled(&target, "close_tab"));
    });
    cx.simulate_click(interrupted.center(), Default::default());
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.session.start.failed("failed").is_none());
        assert!(!app.has_interrupted_sessions());
    });
}
