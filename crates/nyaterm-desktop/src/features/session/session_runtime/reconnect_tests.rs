use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div, prelude::*,
};
use nyaterm_core::test_support::TestTempDir;

struct ReconnectFixture(Entity<NyaTermApp>);

impl Render for ReconnectFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .0
            .update(cx, |app, cx| app.workspace_view(cx).into_any_element());
        div().size_full().flex().child(content)
    }
}

#[test]
fn terminal_reconnect_preserves_painted_history_through_retries_and_success() {
    use crate::features::runtime_jobs::SessionStartResult;
    use crate::models::SessionLaunchConfig;
    use nyaterm_transport::{SessionEvent, SessionKind, SshSessionConfig, TelnetSessionConfig};
    use std::time::Instant;

    for kind in [SessionKind::Ssh, SessionKind::Telnet, SessionKind::AdbShell] {
        let root = TestTempDir::new("nyaterm-terminal-reconnect-ui");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let app = if kind == SessionKind::AdbShell {
            crate::features::test_support::app_with_visible_android_session(
                &mut cx,
                root.path(),
                "s1",
                "/sdcard/",
            )
        } else {
            app_with_visible_local_session(&mut cx, root.path(), "s1")
        };
        app.update(&mut cx, |app, cx| {
            let metadata = app.session.metadata_mut("s1").unwrap();
            metadata.launch_config = if kind == SessionKind::Ssh {
                let config = SshSessionConfig {
                    host: "127.0.0.1".into(),
                    port: 0,
                    ..Default::default()
                };
                metadata.ssh_config = Some(config.clone());
                SessionLaunchConfig::Ssh(Box::new(config))
            } else if kind == SessionKind::Telnet {
                SessionLaunchConfig::Telnet(TelnetSessionConfig {
                    host: "127.0.0.1".into(),
                    port: 0,
                    ..Default::default()
                })
            } else {
                metadata.source_connection_id = Some("android-device".into());
                metadata.launch_config.clone()
            };
            if kind == SessionKind::AdbShell {
                let connection = serde_json::from_value(serde_json::json!({
                    "id": "android-device", "name": "Android", "type": "adb",
                    "device": {"kind": "usb", "serial": "synthetic"}
                }))
                .unwrap();
                app.connection_state
                    .replace_loaded(vec![connection], vec![]);
            }
            let output = (0..120)
                .map(|line| format!("HISTORY-{line:03}\r\n"))
                .collect::<String>();
            app.submit_terminal_frame_output("s1", output.into_bytes());
            app.flush_terminal_frames_for_test(cx);
            app.session.extend_pending_events([SessionEvent::Exited {
                session_id: "s1".into(),
                reason: "network lost".into(),
            }]);
            app.drain_session_events(cx);
            assert!(app.session.is_disconnected("s1"));
        });
        let host_app = app.clone();
        let (_, ref mut visual) = cx.add_window_view(move |window, cx| {
            let fixture = cx.new(|cx| {
                cx.observe(&host_app, |_, _, cx| cx.notify()).detach();
                ReconnectFixture(host_app)
            });
            nyaterm_ui::nya_root(fixture, window, cx)
        });
        visual.update(|window, cx| {
            let _ = window.draw(cx);
            let focus = app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
        });
        assert_painted_history(&app, visual, "s1");
        // Exercise the actual mounted key handler, including a second
        // retry after failure. Neither phase may replace the terminal.
        for attempt in 0..2 {
            visual.update(|window, cx| {
                assert!(
                    app.read(cx).terminal.input_focus().is_focused(window),
                    "{kind:?} attempt {attempt}: lost terminal focus"
                );
            });
            visual.simulate_keystrokes("enter");
            let request_id = app.update(visual, |app, _| {
                prepare_android_retry_fixture_if_needed(app, kind);
                assert!(app.session.start_reconnect_is_pending("s1"), "{kind:?} attempt {attempt}: active={:?}, disconnected={}, failure={:?}, status={}", app.session.active_id(), app.session.is_disconnected("s1"), app.session.start_reconnect_failure("s1"), app.shell.status());
                assert!(app.session.start_reconnect_failure("s1").is_none());
                app.session
                    .start
                    .pending_entries()
                    .next()
                    .unwrap()
                    .0
                    .clone()
            });
            visual.update(|window, cx| {
                let _ = window.draw(cx);
            });
            assert!(visual.debug_bounds("terminal-canvas-s1").is_some());
            assert_painted_history(&app, visual, "s1");
            assert!(visual.debug_bounds("notice-bar-s1").is_some());
            // Repeated Enter during a pending attempt must not start another job.
            visual.simulate_keystrokes("enter");
            app.update(visual, |app, cx| {
                assert_eq!(app.session.start.pending_count(), 1);
                let now = Instant::now();
                if kind == SessionKind::AdbShell {
                    app.fail_start_preparation(
                        &crate::features::session::SavedConnectionStartOptions {
                            request_id: Some(request_id),
                            reconnect_session_id: Some("s1".into()),
                            ..Default::default()
                        },
                        "connection refused".into(),
                        cx,
                    );
                } else {
                    app.apply_session_start_event(
                        SessionStartResult {
                            request_id,
                            connection_name: "fixture".into(),
                            kind,
                            worker_started_at: now,
                            worker_finished_at: now,
                            result: Err("connection refused".into()),
                        },
                        cx,
                    );
                }
                assert!(!app.session.start_reconnect_is_pending("s1"));
                assert_eq!(
                    app.session.start_reconnect_failure("s1"),
                    Some("connection refused")
                );

                assert!(app.session.is_disconnected("s1"));
                cx.notify();
            });
            visual.update(|window, cx| {
                let _ = window.draw(cx);
                assert!(app.read(cx).terminal.input_focus().is_focused(window));
            });
            assert!(visual.debug_bounds("terminal-canvas-s1").is_some());
            assert!(visual.debug_bounds("notice-bar-s1").is_some());
            assert_painted_history(&app, visual, "s1");
            let toggle = visual.debug_bounds("notice-details-toggle-s1").unwrap();
            visual.simulate_click(toggle.center(), Default::default());
            assert_painted_history(&app, visual, "s1");
            assert!(app.read_with(visual, |app, _| {
                app.session.notices.get("s1").unwrap().expanded
            }));
            let close = visual.debug_bounds("notice-dismiss-s1").unwrap();
            visual.simulate_click(close.center(), Default::default());
            assert_painted_history(&app, visual, "s1");
            assert!(visual.debug_bounds("notice-bar-s1").is_none());
            assert!(app.read_with(visual, |app, _| {
                app.session.start_reconnect_failure("s1").is_some()
            }));
        }
        visual.simulate_keystrokes("enter");
        app.update(visual, |app, cx| {
            prepare_android_retry_fixture_if_needed(app, kind);
            let request_id = app
                .session
                .start
                .pending_entries()
                .next()
                .unwrap()
                .0
                .clone();
            let config = app.session.metadata("s1").unwrap().launch_config.clone();
            let now = Instant::now();
            app.apply_session_start_event(
                SessionStartResult {
                    request_id,
                    connection_name: "fixture".into(),
                    kind,
                    worker_started_at: now,
                    worker_finished_at: now,
                    result: Ok(crate::features::runtime_jobs::SessionStartSuccess {
                        session_info: nyaterm_transport::SessionInfo {
                            id: "s2".into(),
                            name: "fixture".into(),
                            kind,
                            working_dir: None,
                            cols: 80,
                            rows: 24,
                        },
                        launch_config: Some(config),
                        multiplex_handle: None,
                        cleanup: None,
                        ftp_service: None,
                    }),
                },
                cx,
            );
            app.flush_terminal_frames_for_test(cx);
            assert!(!app.session.is_disconnected("s2"));
            assert_eq!(app.session.active_id(), Some("s2"));
        });
        assert_painted_history(&app, visual, "s2");
        assert!(visual.debug_bounds("notice-bar-s2").is_none());
    }
}

fn prepare_android_retry_fixture_if_needed(
    app: &mut NyaTermApp,
    kind: nyaterm_transport::SessionKind,
) {
    if kind != nyaterm_transport::SessionKind::AdbShell
        || app.session.start_reconnect_is_pending("s1")
    {
        return;
    }
    // The fixture deliberately has no executable Android component. Enter can
    // finish preparation immediately; hold the next preparation under test control
    // to also exercise pending UI, injected offline errors and a recovered binding.
    assert!(app.session.start_reconnect_failure("s1").is_some());
    let connection = app.connection_state.connections()[0].clone();
    app.session.start.clear_reconnect_failure("s1");
    app.session.begin_saved_start_preparation(
        &connection,
        &crate::features::session::SavedConnectionStartOptions {
            reconnect_session_id: Some("s1".into()),
            android_view: Some(nyaterm_core::models::android::AndroidViewKind::Shell),
            ..Default::default()
        },
    );
}

fn assert_painted_history(app: &Entity<NyaTermApp>, visual: &mut VisualTestContext, id: &str) {
    // Apply the current layout and any grid resize before scrolling its history.
    visual.run_until_parked_with_frame();
    app.update(visual, |app, cx| {
        app.flush_terminal_frames_for_test(cx);
        app.scroll_terminal_to_top(cx);
        app.flush_terminal_frames_for_test(cx);
        app.sync_terminal_surface_paint(id, cx);
        cx.notify();
    });
    let surface = app.update(visual, |app, cx| app.ensure_terminal_surface(id, cx));
    visual.run_until_parked_with_frame();
    visual.update(|window, cx| {
        let _ = window.draw(cx);
        let app = app.read(cx);
        let surface = surface.read(cx);
        let (geometry, snapshot) = surface.painted_hit_test_state().expect("painted terminal");
        let bounds = geometry.grid_bounds.expect("painted grid bounds");
        assert!(
            bounds.size.height > gpui::px(100.),
            "terminal grid: {bounds:?}"
        );
        assert!(
            bounds.size.width > gpui::px(100.),
            "terminal grid: {bounds:?}"
        );
        assert!(snapshot.rows().iter().any(|row| row.text == "HISTORY-000"));
        assert!(app.active_terminal_visible_text().contains("HISTORY-000"));
    });
}

struct SmallPaneFixture(Entity<NyaTermApp>);

impl Render for SmallPaneFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self
            .0
            .update(cx, |app, cx| app.workspace_view(cx).into_any_element());
        div()
            .w(gpui::px(640.))
            .h(gpui::px(320.))
            .flex()
            .child(content)
    }
}

#[test]
fn reconnect_details_leave_painted_history_in_small_split_panes() {
    use crate::features::session::notices::SessionNoticeKind;
    use crate::models::{WorkspacePaneNode, WorkspaceSplitDirection};

    for direction in [
        WorkspaceSplitDirection::Horizontal,
        WorkspaceSplitDirection::Vertical,
    ] {
        let root = TestTempDir::new("nyaterm-reconnect-split");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
        app.update(&mut cx, |app, cx| {
            // Reserve the small window for the terminal panes, not the default
            // 180px quick-command panel.
            app.shell
                .set_bottom_panel_mode_silent(crate::models::BottomPanelMode::Hidden);
            app.shell.set_command_bar_visible(false);
            let metadata = app.session.metadata("s1").unwrap().clone();
            app.session.register_session_metadata("sibling", metadata);
            app.terminal
                .seed_session_view("sibling".into(), String::new(), "UTF-8");
            app.shell.insert_workspace_pane_root(
                "s1".into(),
                WorkspacePaneNode::Split {
                    id: "split".into(),
                    direction,
                    ratio_percent: 50,
                    first: Box::new(WorkspacePaneNode::leaf("s1")),
                    second: Box::new(WorkspacePaneNode::leaf("sibling")),
                },
            );
            app.submit_terminal_frame_output("s1", b"retained split history\r\n".to_vec());
            app.flush_terminal_frames_for_test(cx);
            app.session.mark_session_disconnected("s1");
            app.publish_session_notice("s1", SessionNoticeKind::Disconnected("offline".into()));
            app.session
                .start
                .set_reconnect_failure("s1".into(), "long error\n".repeat(100), None);
            app.session.notices.toggle_expanded("s1");
        });
        let host_app = app.clone();
        let (_, ref mut visual) = cx.add_window_view(move |window, cx| {
            let fixture = cx.new(|cx| {
                cx.observe(&host_app, |_, _, cx| cx.notify()).detach();
                SmallPaneFixture(host_app)
            });
            nyaterm_ui::nya_root(fixture, window, cx)
        });
        let surface = app.update(visual, |app, cx| app.ensure_terminal_surface("s1", cx));
        visual.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let pane = visual.debug_bounds("workspace-leaf-s1").unwrap();
        let bar = visual.debug_bounds("notice-bar-s1").unwrap();
        visual.update(|window, cx| {
            let _ = window.draw(cx);
            let surface = surface.read(cx);
            let (geometry, snapshot) = surface.painted_hit_test_state().expect("painted split");
            let bounds = geometry.grid_bounds.unwrap();
            assert!(
                bounds.size.height >= gpui::px(60.),
                "split grid: {bounds:?}; pane: {pane:?}; notice: {bar:?}"
            );
            assert!(
                snapshot
                    .rows()
                    .iter()
                    .any(|row| row.text == "retained split history")
            );
        });
        let bar = visual.debug_bounds("notice-bar-s1").unwrap();
        let canvas = visual.debug_bounds("terminal-canvas-s1").unwrap();
        assert!(bar.bottom() <= canvas.top());
        assert!(canvas.bottom() <= gpui::px(320.));
        assert!(bar.size.height <= gpui::px(128.));
        assert!(visual.debug_bounds("notice-reconnect-s1").is_some());
        assert!(visual.debug_bounds("notice-bar-sibling").is_none());
        app.update(visual, |app, cx| {
            app.select_all_terminal(cx);
            app.copy_terminal_selection_or_visible(cx);
            app.flush_terminal_frames_for_test(cx);
        });
        visual.run_until_parked();
        visual.update(|_, cx| {
            assert!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .unwrap()
                    .contains("retained split history")
            );
        });
    }
}
