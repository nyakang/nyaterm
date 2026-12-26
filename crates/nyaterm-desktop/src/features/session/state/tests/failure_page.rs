use gpui::{
    Context, Entity, FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, Render,
    TestAppContext, VisualTestContext, Window, div, prelude::*,
};
use nyaterm_remote_desktop::{RdpErrorKind, RemoteDesktopViewState};
use nyaterm_transport::{LocalSessionConfig, SessionKind};
use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

use super::{failed_start, pending};
use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct FailureKeyboardHost {
    app: Entity<NyaTermApp>,
    other_focus: FocusHandle,
}

#[test]
fn closing_remote_desktop_preserves_another_connections_failure_and_retry() {
    for state in [
        RemoteDesktopViewState::Failed,
        RemoteDesktopViewState::Disconnected,
    ] {
        for kind in [
            SessionKind::Rdp,
            SessionKind::Vnc,
            SessionKind::Spice,
            SessionKind::Ssh,
        ] {
            let root = TestConfigDir::new("nyaterm-close-unrelated-failure");
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "remote");
            app.update(&mut cx, |app, cx| {
                if state == RemoteDesktopViewState::Failed {
                    app.remote_desktop.insert_failed_session(
                        "remote".into(),
                        RdpErrorKind::Authentication,
                        "remote failure".into(),
                    );
                } else {
                    app.remote_desktop.insert_disconnected("remote".into());
                }
                let mut request = pending("other connection");
                request.kind = kind;
                app.session.start.register_pending("other".into(), request);
                app.session.simulate_start_failure("other");
                app.shell
                    .set_last_connect_failure("other connection".into(), "other failure".into());
                app.select_failed_session_start("other".into(), cx);

                app.close_session("remote".into(), cx);

                assert!(!app.remote_desktop.is_session("remote"));
                assert!(!app.session.has_session("remote"));
                assert!(app.session.start.failed("other").is_some());
                assert_eq!(app.session.active_failed_request_id(), Some("other"));
                assert_eq!(
                    app.shell.last_connect_failure_name(),
                    Some("other connection")
                );
                assert_eq!(
                    app.shell.last_connect_failure_error(),
                    Some("other failure")
                );
                // The retained request still carries the launch kind needed by retry.
                let retry = app.session.start.take_failed_for_retry("other").unwrap();
                assert_eq!(retry.pending.kind, kind);
            });
        }
    }
}

impl Render for FailureKeyboardHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .app
            .update(cx, |app, cx| app.workspace_view(cx).into_any_element());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().track_focus(&self.other_focus))
            .child(content)
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn press_enter(cx: &mut VisualTestContext) {
    // Button activation completes on key-up; simulate_keystrokes only sends key-down.
    let keystroke = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
}

fn failed_id(app: &Entity<NyaTermApp>, cx: &VisualTestContext) -> String {
    app.read_with(cx, |app, _| {
        app.session.active_failed_request_id().unwrap().to_string()
    })
}

#[test]
fn failure_page_enter_retries_once_and_respects_other_focus_and_pending_state() {
    let root = TestConfigDir::new("nyaterm-failure-keyboard");
    let mut cx = TestAppContext::single();
    cx.update(nyaterm_ui::init_components);
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        failed_start(
            app,
            "failure",
            1,
            Some(SessionLaunchConfig::Local(LocalSessionConfig {
                encoding: "invalid-test-encoding".into(),
                ..LocalSessionConfig::default()
            })),
        );
    });
    let fixture_app = app.clone();
    let (host, ref mut cx) = cx.add_window_view(move |_, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        FailureKeyboardHost {
            app: fixture_app,
            other_focus: cx.focus_handle(),
        }
    });
    draw(cx);
    let bounds = cx.debug_bounds("failed-session-reconnect-target").unwrap();
    assert_eq!(bounds.size.height, gpui::px(28.));
    press_enter(cx);
    draw(cx);
    let retried = failed_id(&app, cx);
    assert_ne!(retried, "failure");
    assert_eq!(
        app.read_with(cx, |app, _| app.session.start.failed_entries().count()),
        1
    );

    let key = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: key.clone(),
        is_held: true,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke: key });
    draw(cx);
    assert_eq!(
        failed_id(&app, cx),
        retried,
        "holding Enter must not retry a fast failure again"
    );

    cx.update(|window, cx| {
        let other_focus = host.read(cx).other_focus.clone();
        window.focus(&other_focus, cx);
        app.update(cx, |_, cx| cx.notify());
        let _ = window.draw(cx);
        assert!(host.read(cx).other_focus.is_focused(window));
    });
    press_enter(cx);
    assert_eq!(failed_id(&app, cx), retried);

    // Selecting a failed tab deliberately hands focus back from an input.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_session("source".into(), cx);
        });
        let other_focus = host.read(cx).other_focus.clone();
        window.focus(&other_focus, cx);
    });
    draw(cx);
    let selector = Box::leak(format!("failed-session-tab-{retried}").into_boxed_str());
    let tab = cx.debug_bounds(selector).unwrap();
    cx.simulate_click(tab.center(), Default::default());
    draw(cx);
    press_enter(cx);
    draw(cx);
    assert_ne!(failed_id(&app, cx), retried);

    app.update(cx, |app, cx| {
        let id = app.session.active_failed_request_id().unwrap().to_string();
        let failed = app.session.start.take_failed_for_retry(&id).unwrap();
        app.session
            .start
            .begin_preparation("pending".into(), failed.pending);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("failed-session-reconnect-target").is_none());
    press_enter(cx);
    press_enter(cx);
    assert!(app.read_with(cx, |app, _| app.session.start_has_active_pending()));
}

#[test]
fn terminal_reconnect_failure_keeps_the_surface_and_enter_retries() {
    let root = TestConfigDir::new("nyaterm-reconnect-failure-keyboard");
    let mut cx = TestAppContext::single();
    cx.update(nyaterm_ui::init_components);
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.session.metadata_mut("source").unwrap().launch_config =
            SessionLaunchConfig::Local(LocalSessionConfig {
                encoding: "invalid-test-encoding".into(),
                ..LocalSessionConfig::default()
            });
        app.session.mark_session_disconnected("source").unwrap();
        app.session
            .start
            .set_reconnect_failure("source".into(), "synthetic failure".into(), None);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |_, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        FailureKeyboardHost {
            app: fixture_app,
            other_focus: cx.focus_handle(),
        }
    });
    draw(cx);
    assert!(cx.debug_bounds("notice-bar-source").is_some());
    assert!(cx.debug_bounds("terminal-canvas-source").is_some());
    assert!(cx.debug_bounds("failed-session-reconnect-target").is_none());
    // A reconnect failure preserves the terminal surface and its input focus.
    cx.update(|window, cx| {
        let focus = app.read(cx).terminal.input_focus().clone();
        window.focus(&focus, cx);
    });
    press_enter(cx);
    draw(cx);
    app.read_with(cx, |app, _| {
        assert_ne!(
            app.session.start_reconnect_failure("source"),
            Some("synthetic failure")
        );
        assert!(app.session.has_session("source"));
    });
}

#[test]
fn failure_page_does_not_take_enter_from_a_modal_dialog() {
    let root = TestConfigDir::new("nyaterm-failure-modal-focus");
    let mut cx = TestAppContext::single();
    cx.update(nyaterm_ui::init_components);
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        failed_start(
            app,
            "failure",
            1,
            Some(SessionLaunchConfig::Local(LocalSessionConfig {
                encoding: "invalid-test-encoding".into(),
                ..LocalSessionConfig::default()
            })),
        );
    });
    let fixture_app = app.clone();
    let fixture = cx.new(|cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        FailureKeyboardHost {
            app: fixture_app,
            other_focus: cx.focus_handle(),
        }
    });
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nya_root(fixture.clone(), window, cx));
    cx.update(|window, cx| {
        window.open_nya_dialog(cx, |dialog, _, _| {
            dialog.title("Test modal").content("Keep dialog focus")
        });
    });
    draw(cx);
    press_enter(cx);
    assert_eq!(failed_id(&app, cx), "failure");
    cx.update(|window, cx| {
        window.close_all_nya_dialogs(cx);
        app.update(cx, |app, cx| {
            window.focus(app.terminal.input_focus(), cx);
            cx.notify();
        });
    });
    draw(cx);
    press_enter(cx);
    assert_ne!(failed_id(&app, cx), "failure");
}
