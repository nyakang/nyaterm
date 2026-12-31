use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use gpui::TestBackgroundExecutorExt as _;
use gpui::{AppContext as _, Entity, TestAppContext};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_core::{
    ConnectionRecordingSettings, RecordingMode as CoreRecordingMode, SavedConnection,
};
use nyaterm_recording::recording::RecordingMode;
use std::fs;
use std::time::{Duration, Instant};

fn fixture(cx: &mut TestAppContext, root: &TestTempDir) -> Entity<NyaTermApp> {
    cx.executor().allow_parking();
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    cx.update_entity(&app, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.recording_auto_start = false;
        settings.recording_path = root.join("recordings").to_string_lossy().into_owned();
        settings.recording_path_template = "nested/{session_short_id}.log".into();
        settings.recording_default_mode = CoreRecordingMode::Raw;
        app.settings.replace_summary(settings);
        app.start_recording_event_drain(cx);
        app.terminal
            .seed_session_view("fixture".into(), "fixture$ ".into(), "UTF-8");
        let metadata = app.session.metadata("fixture").unwrap().clone();
        app.session.register_session_metadata("other", metadata);
        app.terminal
            .seed_session_view("other".into(), "other$ ".into(), "UTF-8");
    });
    app
}

fn wait_for(
    cx: &mut TestAppContext,
    app: &Entity<NyaTermApp>,
    condition: impl Fn(&NyaTermApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.read(|cx| condition(app.read(cx))) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "recording operation did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn assert_terminal_unchanged(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
    cx.read(|cx| {
        let app = app.read(cx);
        assert_eq!(app.terminal.session_output("fixture"), Some("fixture$ "));
        assert_eq!(app.terminal.session_output("other"), Some("other$ "));
    });
}

#[gpui::test]
fn manual_recording_uses_profile_without_picker_and_never_inserts_terminal_notices(
    cx: &mut TestAppContext,
) {
    let root = TestTempDir::new("nyaterm-manual-recording");
    let app = fixture(cx, &root);
    cx.update_entity(&app, |app, cx| {
        app.toggle_active_session_recording(cx);
        // A second click while the writer starts must not queue another operation.
        app.toggle_active_session_recording(cx);
        app.session.select_active_session("other");
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && app.recording.is_recording("fixture")
    });
    cx.read(|cx| {
        let status = app.read(cx).recording.status("fixture").unwrap();
        assert_eq!(status.mode, RecordingMode::Raw);
        assert_eq!(
            status.file_path.unwrap(),
            root.join("recordings/nested/fixture.raw.log")
        );
    });
    assert_terminal_unchanged(cx, &app);
    cx.update_entity(&app, |app, cx| {
        app.toggle_recording_for_session("fixture", cx)
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && !app.recording.is_recording("fixture")
    });
    assert_terminal_unchanged(cx, &app);
    cx.update_entity(&app, |app, cx| {
        app.save_session_transcript_for_session("fixture", cx)
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none()
    });
    assert_terminal_unchanged(cx, &app);
    assert!(fs::read_dir(root.join("recordings")).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("session-Local_session-")
    }));
}

#[gpui::test]
fn manual_recording_honors_connection_overrides_and_explicit_modes(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-manual-recording-overrides");
    let app = fixture(cx, &root);
    cx.update_entity(&app, |app, cx| {
        let mut connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "saved", "name": "synthetic", "type": "ssh", "host": "example.test"
        }))
        .unwrap();
        connection.recording = Some(ConnectionRecordingSettings {
            mode: Some(CoreRecordingMode::Transcript),
            path_template: Some("override/{session_short_id}.log".into()),
            ..Default::default()
        });
        app.connection_state
            .replace_loaded(vec![connection], vec![]);
        app.session
            .metadata_mut("fixture")
            .unwrap()
            .source_connection_id = Some("saved".into());
        app.toggle_recording_for_session("fixture", cx);
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && app.recording.is_recording("fixture")
    });
    cx.read(|cx| {
        let status = app.read(cx).recording.status("fixture").unwrap();
        assert_eq!(status.mode, RecordingMode::Transcript);
        assert_eq!(
            status.file_path.unwrap(),
            root.join("recordings/override/fixture.log")
        );
    });
    cx.update_entity(&app, |app, cx| {
        app.stop_recording_for_session("fixture", cx)
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && !app.recording.is_recording("fixture")
    });
    cx.update_entity(&app, |app, cx| {
        app.start_recording_for_session("fixture", RecordingMode::Raw, cx)
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && app.recording.is_recording("fixture")
    });
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).recording.status("fixture").unwrap().mode,
            RecordingMode::Raw
        )
    });
    cx.update_entity(&app, |app, cx| {
        app.stop_recording_for_session("fixture", cx)
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && !app.recording.is_recording("fixture")
    });
}

#[gpui::test]
fn recording_failures_and_closed_sessions_release_busy_state(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-manual-recording-failure");
    let app = fixture(cx, &root);
    fs::write(root.join("blocked"), b"existing data").unwrap();
    cx.update_entity(&app, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.recording_path = root.join("blocked").to_string_lossy().into_owned();
        app.settings.replace_summary(settings);
        app.toggle_recording_for_session("fixture", cx);
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none()
    });
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .shell
                .status()
                .contains(nyaterm_i18n::t!("recording.startFailed").as_ref())
        )
    });
    assert_eq!(fs::read(root.join("blocked")).unwrap(), b"existing data");
    cx.update_entity(&app, |app, cx| {
        app.save_session_transcript_for_session("fixture", cx);
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none()
    });
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .shell
                .status()
                .contains(nyaterm_i18n::t!("recording.saveFailed").as_ref())
        )
    });
    cx.update_entity(&app, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.recording_path = root.join("recordings").to_string_lossy().into_owned();
        app.settings.replace_summary(settings);
        app.toggle_recording_for_session("fixture", cx);
        app.session.metadata_mut("fixture").unwrap().disconnected = true;
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && !app.recording.is_recording("fixture")
    });
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).shell.status(),
            nyaterm_i18n::t!("recording.startCancelled").as_ref()
        )
    });
    cx.update_entity(&app, |app, cx| {
        app.toggle_recording_for_session("missing", cx)
    });
    cx.read(|cx| assert!(app.read(cx).recording.busy_action("missing").is_none()));
    assert_terminal_unchanged(cx, &app);
}

#[gpui::test]
fn transcript_export_keeps_existing_destination_and_reserves_unique_name(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-manual-export-unique");
    let app = fixture(cx, &root);
    let destination = root.join("session.log");
    fs::write(&destination, b"existing data").unwrap();
    cx.update_entity(&app, |app, cx| {
        app.recording.write_output("fixture", "synthetic output\n");
        app.save_transcript_to_path(
            "fixture",
            destination.to_string_lossy().into_owned(),
            true,
            cx,
        );
        app.session.select_active_session("other");
    });
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none()
    });
    assert_eq!(fs::read(destination).unwrap(), b"existing data");
    assert!(
        fs::read_to_string(root.join("session-1.log"))
            .unwrap()
            .contains("synthetic output")
    );
    assert_terminal_unchanged(cx, &app);
}

#[gpui::test]
fn cast_opens_a_read_only_tab_and_renders_at_recorded_size(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-playback");
    let app = fixture(cx, &root);
    let path = root.join("example.cast");
    fs::write(
        &path,
        concat!(
            "{\"version\":3,\"term\":{\"cols\":90,\"rows\":26}}\n",
            "[0,\"o\",\"\\u001b[3\"]\n",
            "[0,\"o\",\"1mhello\\u001b[0m\"]\n",
            "[0,\"i\",\"ignored-input\"]\n",
            "[0,\"r\",\"100x31\"]\n",
            "[0,\"o\",\" world\"]\n"
        ),
    )
    .unwrap();
    cx.update_entity(&app, |app, cx| {
        app.open_recording_playback(path.clone(), cx)
    });
    wait_for(cx, &app, |app| {
        app.session
            .active_id()
            .is_some_and(|id| app.recording.playback_finished(id))
    });
    let id = cx.update_entity(&app, |app, cx| {
        let id = app.session.active_id_owned().unwrap();
        assert!(crate::models::is_playback_session_id(&id));
        assert!(app.ordered_tab_sessions().iter().any(|s| s.id == id));
        assert!(
            app.session
                .manager()
                .list_sessions()
                .unwrap()
                .iter()
                .all(|s| s.id != id)
        );
        assert!(app.active_terminal_input_blocked());
        assert!(app.recording_profile_for_session(&id, None).is_none());
        app.flush_terminal_frames_for_test(cx);
        assert_eq!(app.terminal.session_grid_size(&id), Some((100, 31)));
        let text = futures::executor::block_on(app.terminal.request_frame_text_for_test(&id))
            .unwrap()
            .unwrap();
        assert!(text.contains("hello world"));
        assert!(!text.contains("ignored-input"));
        app.restart_recording_playback(&id, cx);
        id
    });
    wait_for(cx, &app, |app| {
        app.recording.playback_finished(&id)
            && app
                .shell
                .status()
                .contains(&nyaterm_i18n::t!("recording.restarted").to_string())
    });
    cx.update_entity(&app, |app, cx| {
        app.flush_terminal_frames_for_test(cx);
        assert_eq!(app.terminal.session_grid_size(&id), Some((100, 31)));
        app.close_session(id.clone(), cx);
        assert!(!app.session.has_session(&id));
        assert!(!app.recording.is_playback_path(&path));
    });
}

#[gpui::test]
fn stop_and_play_finalizes_compression_and_reuses_the_open_tab(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-stop-play");
    let app = fixture(cx, &root);
    cx.update_entity(&app, |app, cx| app.start_compressed_cast("fixture", cx));
    wait_for(cx, &app, |app| {
        app.recording.busy_action("fixture").is_none() && app.recording.is_recording("fixture")
    });
    let path = cx.update_entity(&app, |app, cx| {
        let path = app.recording.status("fixture").unwrap().file_path.unwrap();
        assert!(path.to_string_lossy().ends_with(".cast.zst"));
        app.open_recording_playback(path.clone(), cx);
        assert!(
            app.shell
                .status()
                .contains(nyaterm_i18n::t!("recording.stopFirst").as_ref())
        );
        app.finish_recording("fixture", true, cx);
        path
    });
    wait_for(cx, &app, |app| {
        app.session
            .active_id()
            .is_some_and(|id| app.recording.playback_finished(id))
    });
    cx.update_entity(&app, |app, cx| {
        let id = app.session.active_id_owned().unwrap();
        assert!(!app.recording.playback_failed(&id));
        app.select_session("fixture".into(), cx);
        app.open_recording_playback(path, cx);
        assert_eq!(app.session.active_id(), Some(id.as_str()));
        app.close_session(id, cx);
    });
}

#[gpui::test]
fn paused_seek_reconstructs_prior_segments_then_reports_corruption(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-seek");
    let app = fixture(cx, &root);
    let first = root.join("first.cast");
    let second = root.join("second.cast");
    let header = "{\"version\":3,\"term\":{\"cols\":80,\"rows\":24}}\n";
    fs::write(&first, format!("{header}[0,\"o\",\"first\"]\n")).unwrap();
    fs::write(
        &second,
        format!("{header}[30,\"o\",\"second\"]\n[60,\"o\",\"last\"]\nbad\n"),
    )
    .unwrap();
    cx.update_entity(&app, |app, cx| {
        app.open_recording_parts(vec![first, second], cx)
    });
    wait_for(cx, &app, |app| {
        app.session
            .active_id()
            .is_some_and(crate::models::is_playback_session_id)
    });
    let id = cx.update_entity(&app, |app, cx| {
        let id = app.session.active_id_owned().unwrap();
        assert_eq!(app.recording.toggle_playback_pause(&id), Some(true));
        assert!(!app.recording.set_playback_speed(&id, f64::NAN));
        assert_eq!(app.recording.playback_speed(&id), 1.);
        assert!(app.recording.set_playback_speed(&id, 2.));
        app.seek_playback(&id, Duration::from_secs(35), false, cx);
        id
    });
    wait_for(cx, &app, |app| {
        let text = futures::executor::block_on(app.terminal.request_frame_text_for_test(&id))
            .unwrap()
            .unwrap_or_default();
        text.contains("firstsecond") && !text.contains("last")
    });
    cx.update_entity(&app, |app, _| {
        assert!(app.recording.playback_paused(&id));
        assert_eq!(app.recording.playback_speed(&id), 2.);
        app.recording.skip_idle(&id);
    });
    wait_for(cx, &app, |app| app.recording.playback_finished(&id));
    cx.update_entity(&app, |app, cx| {
        assert!(app.recording.playback_failed(&id));
        app.close_session(id, cx);
    });
}

struct PlaybackCanvas {
    app: Entity<NyaTermApp>,
    id: String,
    width: f32,
}

impl gpui::Render for PlaybackCanvas {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{IntoElement as _, ParentElement as _, Styled as _, div, px};
        let canvas = self.app.update(cx, |app, cx| {
            app.terminal_canvas_for(self.id.clone(), cx)
                .into_any_element()
        });
        div()
            .size_full()
            .child(div().flex().w(px(self.width)).h(px(360.)).child(canvas))
    }
}

#[gpui::test]
fn playback_controls_stay_inside_the_pane_when_zooming_large_grids(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-playback-canvas");
    cx.update(nyaterm_ui::init_components);
    let app = fixture(cx, &root);
    let path = root.join("wide.cast");
    fs::write(&path,"{\"version\":3,\"term\":{\"cols\":150,\"rows\":45}}\n[0,\"o\",\"wide\"]\n[1,\"m\",\"part\"]\n[2,\"o\",\"end\"]\n").unwrap();
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_recording_playback(path, cx);
    });
    wait_for(cx, &app, |app| {
        app.session
            .active_id()
            .is_some_and(crate::models::is_playback_session_id)
    });
    let id = cx.update_entity(&app, |app, cx| {
        let id = app.session.active_id_owned().unwrap();
        app.recording.toggle_playback_pause(&id);
        app.flush_terminal_frames_for_test(cx);
        id
    });
    let (host, ref mut vcx) = cx.add_window_view(|_, _| PlaybackCanvas {
        app: app.clone(),
        id: id.clone(),
        width: 280.,
    });
    for (width, key) in [(280., "0"), (350., "fit"), (600., "+"), (840., "0")] {
        vcx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.width = width;
                cx.notify();
            });
            app.update(cx, |app, cx| {
                app.playback_key(&id, key, false, window, cx);
                assert_eq!(app.terminal.session_grid_size(&id), Some((150, 45)));
                assert_eq!(app.playback_scroll_size(&id).is_none(), key == "0");
            });
            window.refresh();
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let bounds = vcx.debug_bounds("recording-playback-controls").unwrap();
        assert!(
            bounds.right() <= gpui::px(width),
            "width={width} key={key} bounds={bounds:?}"
        );
        assert!(
            bounds.bottom() <= gpui::px(360.),
            "width={width} key={key} bounds={bounds:?}"
        );
        assert!(bounds.size.height > gpui::px(25.));
    }
    vcx.update(|_, cx| app.update(cx, |app, cx| app.close_session(id, cx)));
}
