use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, Window, div, px,
};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_recording::recording::{RecordingMode, RecordingStatus, RecordingStatusState};

struct RecordingPanelHost {
    app: Entity<NyaTermApp>,
    width: f32,
}

impl Render for RecordingPanelHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app.update(cx, |app, cx| {
            let (_, panel) = app.recording_panel(cx);
            div()
                .w(px(self.width))
                .h(px(420.))
                .child(panel)
                .into_any_element()
        })
    }
}

#[gpui::test]
fn recording_rows_resize_when_recording_starts_fails_and_stops(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-recording-row-height");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    cx.update_entity(&app, |app, cx| {
        app.recording.seed_library_scan_for_test();
        app.sync_component_theme(cx);
    });
    let host_app = app.clone();
    let (_, ref mut vcx) = cx.add_window_view(move |_, _| RecordingPanelHost {
        app: host_app,
        width: 320.,
    });
    for (state, has_path, expected_height) in [
        (None, false, 56.),
        (Some(RecordingStatusState::Recording), true, 74.),
        (Some(RecordingStatusState::Failed), true, 92.),
        (Some(RecordingStatusState::Failed), false, 74.),
        (None, false, 56.),
    ] {
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if let Some(state) = state {
                    app.recording.apply_status(RecordingStatus {
                        include_input: false,
                        session_id: "fixture".into(),
                        state,
                        mode: RecordingMode::Transcript,
                        file_path: has_path.then(|| root.join("session.log")),
                        input_file_path: None,
                        started_at: None,
                        written_bytes: 1024,
                        queued_bytes: 0,
                        dropped_bytes: 0,
                        last_error: None,
                    });
                } else {
                    app.recording.remove_status("fixture");
                }
                cx.notify();
            });
            window.refresh();
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });
        let row = vcx.debug_bounds("recording-session-row-fixture").unwrap();
        assert_eq!(row.size.height, px(expected_height));
        assert_eq!(
            vcx.debug_bounds("recording-session-path-fixture").is_some(),
            has_path,
        );
        assert_eq!(
            vcx.debug_bounds("recording-session-error-fixture")
                .is_some(),
            state == Some(RecordingStatusState::Failed),
        );
        let summary = vcx
            .debug_bounds("recording-session-summary-fixture")
            .unwrap();
        let toggle = vcx
            .debug_bounds("recording-session-toggle-fixture")
            .unwrap();
        assert!(summary.bottom() < row.bottom());
        assert!(toggle.bottom() < row.bottom());
    }
}

#[gpui::test]
fn recording_panel_keeps_long_names_paths_errors_and_actions_inside_narrow_rows(
    cx: &mut TestAppContext,
) {
    let root = TestTempDir::new("nyaterm-recording-panel-layout");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    cx.update_entity(&app, |app, cx| {
        app.recording.seed_library_scan_for_test();
        app.sync_component_theme(cx);
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        if let SessionLaunchConfig::Local(config) = &mut metadata.launch_config {
            config.name = "生产环境主机名称很长\n第二行不应撑开卡片".into();
        }
        for index in 0..30 {
            let id = format!("session-{index:02}");
            app.session.register_session_metadata(&id, metadata.clone());
            app.recording.apply_status(RecordingStatus {
                include_input: false,
                session_id: id,
                state: if index == 0 {
                    RecordingStatusState::Failed
                } else if index == 1 {
                    RecordingStatusState::Degraded
                } else {
                    RecordingStatusState::Recording
                },
                mode: RecordingMode::Transcript,
                file_path: Some(
                    root.join("很长的录制目录/生产环境服务器/2026-10-22/非常长的日志文件名称.log"),
                ),
                input_file_path: None,
                started_at: None,
                written_bytes: 34567,
                queued_bytes: 0,
                dropped_bytes: 0,
                last_error: Some("无法写入日志文件\n模拟多行错误详情".into()),
            });
        }
    });
    let host_app = app.clone();
    let (host, ref mut vcx) = cx.add_window_view(move |_, _| RecordingPanelHost {
        app: host_app,
        width: 280.,
    });
    for width in [280., 350., 520.] {
        vcx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.width = width;
                cx.notify();
            });
            window.refresh();
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });
        let row = vcx
            .debug_bounds("recording-session-row-session-00")
            .unwrap();
        assert_eq!(row.size.height, px(92.));
        assert!(row.right() <= px(width));
        let name = vcx
            .debug_bounds("recording-session-name-session-00")
            .unwrap();
        let summary = vcx
            .debug_bounds("recording-session-summary-session-00")
            .unwrap();
        let path = vcx
            .debug_bounds("recording-session-path-session-00")
            .unwrap();
        let error = vcx
            .debug_bounds("recording-session-error-session-00")
            .unwrap();
        let toggle = vcx
            .debug_bounds("recording-session-toggle-session-00")
            .unwrap();
        for line in [name, summary, path, error] {
            assert!(line.left() >= row.left());
            assert!(line.right() <= toggle.left());
            assert!(line.bottom() <= row.bottom());
        }
        assert!(name.bottom() <= summary.top());
        assert!(summary.bottom() <= path.top());
        assert!(path.bottom() <= error.top());
        assert_eq!(toggle.size.width, px(28.));
        assert!(toggle.right() < row.right());
        let next_row = vcx
            .debug_bounds("recording-session-row-session-01")
            .unwrap();
        assert!(next_row.top() >= row.bottom());
        let recording_row = vcx
            .debug_bounds("recording-session-row-session-02")
            .unwrap();
        assert_eq!(recording_row.size.height, px(74.));
        // The remaining rows must stay virtualized, rather than overflowing the viewport.
        assert!(
            vcx.debug_bounds("recording-session-row-session-29")
                .is_none()
        );
    }
}

#[gpui::test]
fn recording_clock_and_search_update_only_the_panel_and_its_count(cx: &mut TestAppContext) {
    use super::SEARCH;
    use nyaterm_ui::NyaInputEvent;

    let root = TestTempDir::new("nyaterm-recording-local-search");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    let panel = app.update(cx, |app, cx| {
        app.recording.seed_library_scan_for_test();
        app.sync_component_theme(cx);
        app.recording.apply_status(RecordingStatus {
            include_input: false,
            session_id: "fixture".into(),
            state: RecordingStatusState::Recording,
            mode: RecordingMode::Transcript,
            file_path: Some(root.join("session.log")),
            input_file_path: None,
            started_at: Some(time::OffsetDateTime::now_utc()),
            written_bytes: 1024,
            queued_bytes: 0,
            dropped_bytes: 0,
            last_error: None,
        });
        let _ = app.recording_panel(cx);
        assert!(app.existing_text_input(SEARCH).is_none());
        app.recording.panel.as_ref().unwrap().0.clone()
    });
    let body = panel.clone();
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(body, window, cx));
    cx.run_until_parked_with_frame();
    let (field, rows) = panel.read_with(cx, |panel, cx| {
        assert_eq!(panel.count.read(cx).0.as_ref(), "1");
        assert!(panel.timer_pending);
        (
            panel.controls.field(SEARCH).unwrap(),
            panel.model.rows.clone(),
        )
    });
    let _observe =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("recording panel notified workspace")));
    cx.advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked_with_frame();
    panel.read_with(cx, |panel, _| {
        assert!(std::sync::Arc::ptr_eq(&rows, &panel.model.rows));
    });
    for (query, label) in [
        ("no matching recording", "0/1"),
        (" FIXTURE ", "1/1"),
        ("", "1"),
    ] {
        field.update(cx, |field, cx| {
            field.set_content_silent(query, cx);
            cx.emit(NyaInputEvent::Changed(query.into()));
        });
        cx.run_until_parked_with_frame();
        panel.read_with(cx, |panel, cx| {
            assert_eq!(panel.count.read(cx).0.as_ref(), label);
            assert_eq!(panel.model.rows.is_empty(), label == "0/1");
            assert_eq!(panel.controls.field(SEARCH).unwrap(), field);
        });
    }
}

#[gpui::test]
fn recording_confirmations_are_single_use_and_bound_to_the_original_library(
    cx: &mut TestAppContext,
) {
    use super::LibraryTarget;

    let root = TestTempDir::new("nyaterm-recording-edit-origin");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    app.update(cx, |app, _| {
        let origin = root.join("first");
        let path = origin.join("source.cast");
        let generation = app.recording.begin_library_scan(origin.clone()).unwrap();
        app.recording
            .finish_library_scan(generation, Ok((origin.clone(), vec![])))
            .unwrap();
        let first = LibraryTarget::new(app, path.clone()).unwrap();
        let stale = LibraryTarget::new(app, path.clone()).unwrap();
        assert_eq!(first.take(app), Some((origin, path)));
        assert!(first.take(app).is_none());
        let next = root.join("next");
        let generation = app.recording.begin_library_scan(next.clone()).unwrap();
        app.recording
            .finish_library_scan(generation, Ok((next, vec![])))
            .unwrap();
        assert!(stale.take(app).is_none());
    });
}

#[gpui::test]
fn recording_rename_typing_and_cancellation_stay_local(cx: &mut TestAppContext) {
    use nyaterm_ui::{NyaDialogWindowExt as _, init_components, nya_root};

    cx.update(init_components);
    let root = TestTempDir::new("nyaterm-recording-rename");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    let body = app.update(cx, |app, cx| {
        app.recording.seed_library_scan_for_test();
        app.sync_component_theme(cx);
        let _ = app.recording_panel(cx);
        app.recording.panel.as_ref().unwrap().0.clone()
    });
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(body, window, cx));
    cx.run_until_parked_with_frame();
    let _observe =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("rename input notified workspace")));
    for name in ["first.cast", "second.cast.zst"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_recording_rename_dialog(root.join(name), window, cx)
            });
        });
        cx.run_until_parked_with_frame();
        cx.simulate_input("草稿");
        cx.run_until_parked_with_frame();
        cx.update(|window, cx| {
            assert!(window.has_active_nya_dialog(cx));
            assert!(
                app.read(cx)
                    .existing_text_input("recording.rename")
                    .is_none()
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked_with_frame();
        cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
    }
}

#[gpui::test]
fn recording_rows_render_without_an_app_callback_and_emit_scoped_actions(cx: &mut TestAppContext) {
    use super::{RecordingPanel, RecordingRequest};
    use nyaterm_ui::{init_components, nya_root};

    cx.update(init_components);
    let root = TestTempDir::new("nyaterm-recording-local-actions");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    let model = app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.recording_sessions_panel_model("")
    });
    let panel = cx.new(|cx| {
        RecordingPanel::new(
            model,
            Box::new(|_, _, _| panic!("building the row must not open a menu")),
            Box::new(|_, _| panic!("building the row must not resolve start settings")),
            cx,
        )
    });
    let events = cx.new(|cx: &mut Context<Vec<String>>| {
        cx.subscribe(
            &panel,
            |events, _, request: &RecordingRequest, _| match request {
                RecordingRequest::Select(id) => events.push(format!("select-{id}")),
                RecordingRequest::Toggle(id) => events.push(format!("toggle-{id}")),
                _ => panic!("unexpected row request"),
            },
        )
        .detach();
        Vec::new()
    });
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(panel, window, cx));
    cx.run_until_parked_with_frame();
    for selector in [
        "recording-session-name-fixture",
        "recording-session-toggle-fixture",
    ] {
        let bounds = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked_with_frame();
    }
    events.read_with(cx, |events, _| {
        assert_eq!(events, &["select-fixture", "toggle-fixture"]);
    });
}
