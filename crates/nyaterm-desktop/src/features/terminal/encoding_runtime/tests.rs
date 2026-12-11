use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::TestConfigDir;
use gpui::TestAppContext;
use nyaterm_core::character_encoding::CharacterEncoding;
use nyaterm_transport::SessionEvent;

#[test]
fn encoding_boundary_keeps_old_output_and_switches_input_paste_and_recording_together() {
    let root = TestConfigDir::new("nyaterm-encoding-boundary");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "encoded");
    app.update(&mut cx, |app, cx| {
        let (token, _request) = app
            .session
            .begin_encoding_change(
                "encoded",
                Some(CharacterEncoding::Gbk),
                CharacterEncoding::Gbk,
            )
            .unwrap();
        assert!(app.ensure_terminal_input_allowed("encoded").is_err());
        assert!(app.active_terminal_input_blocked());
        for event in [
            SessionEvent::Output {
                session_id: "encoded".into(),
                data: "旧内容\r\n".as_bytes().to_vec(),
            },
            SessionEvent::OutputBoundary {
                session_id: "encoded".into(),
                token,
            },
            SessionEvent::Output {
                session_id: "encoded".into(),
                data: vec![0xb2],
            },
            SessionEvent::Output {
                session_id: "encoded".into(),
                data: vec![0xe2, 0xca, 0xd4],
            },
        ] {
            app.session.push_event_bridge_ui_event_for_test(event);
        }
        app.drain_session_events(cx);
        app.terminal
            .view
            .frame_pipeline
            .finish_pending_output()
            .unwrap();
        let text = futures::executor::block_on(
            app.terminal
                .view
                .frame_pipeline
                .request_all_text("encoded".into()),
        )
        .unwrap()
        .unwrap();
        assert!(text.contains("旧内容"), "{text:?}");
        assert!(text.contains("测试"), "{text:?}");
        assert!(!text.contains('\u{fffd}'), "{text:?}");
        assert_eq!(app.effective_session_encoding("encoded"), "GBK");
        assert_eq!(
            app.terminal.view.views["encoded"].screen.encoding_label(),
            "GBK"
        );
        assert!(app.ensure_terminal_input_allowed("encoded").is_ok());
        assert_eq!(
            app.encode_session_outgoing("encoded", "测试".as_bytes())
                .unwrap(),
            [0xb2, 0xe2, 0xca, 0xd4]
        );
        assert_eq!(
            app.wrap_terminal_paste_bytes_for_session("encoded", "测试")
                .unwrap(),
            [0xb2, 0xe2, 0xca, 0xd4]
        );
        let mut summary = app.settings.summary().clone();
        summary.interaction_default_encoding = "Big5".into();
        app.settings.replace_summary(summary);
        app.sync_terminal_encodings_from_settings();
        assert_eq!(app.effective_session_encoding("encoded"), "GBK");
        assert_eq!(
            app.terminal.view.views["encoded"].screen.encoding_label(),
            "GBK"
        );
        let path = root.path().join("transcript.txt");
        app.recording
            .writer()
            .save_transcript(
                "encoded".into(),
                path.to_string_lossy().into_owned(),
                false,
                false,
                1024 * 1024,
            )
            .unwrap();
        let recorded = std::fs::read_to_string(path).unwrap();
        assert!(recorded.contains("旧内容"), "{recorded:?}");
        assert!(recorded.contains("测试"), "{recorded:?}");
    });
}

#[test]
fn restoring_an_equivalent_alias_preserves_pending_multibyte_characters() {
    let root = TestConfigDir::new("nyaterm-encoding-alias");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "encoded");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata_mut("encoded").unwrap();
        let SessionLaunchConfig::Local(config) = &mut metadata.launch_config else {
            panic!("local session")
        };
        config.encoding = "CP936".into();
        metadata.temporary_encoding = Some(CharacterEncoding::Gbk);
        let view = app.terminal.view.views.get_mut("encoded").unwrap();
        view.set_encoding("GBK");
        view.append_bytes_unprotected(&[0xb2]);
        assert!(
            view.recording_decoder
                .decode_output_text(&[0xb2])
                .is_empty()
        );
        let instance = app.session.input_instance("encoded");
        app.request_terminal_encoding_change("encoded", instance, None, cx);
        assert!(!app.session.encoding_change_is_pending("encoded"));
        assert!(
            app.session
                .metadata("encoded")
                .unwrap()
                .temporary_encoding
                .is_none()
        );
        let view = app.terminal.view.views.get_mut("encoded").unwrap();
        view.append_bytes_unprotected(&[0xe2]);
        assert!(view.output.contains('测'));
        assert_eq!(view.recording_decoder.decode_output_text(&[0xe2]), "测");
    });
}

#[test]
fn stale_menu_actions_cannot_change_a_replaced_session() {
    let root = TestConfigDir::new("nyaterm-encoding-stale-menu");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "encoded");
    app.update(&mut cx, |app, cx| {
        let old_instance = app.session.input_instance("encoded");
        let metadata = app.session.metadata("encoded").unwrap().clone();
        app.session.register_session_metadata("encoded", metadata);
        app.request_terminal_encoding_change(
            "encoded",
            old_instance,
            Some(CharacterEncoding::Gbk),
            cx,
        );
        assert!(!app.session.encoding_change_is_pending("encoded"));
        assert!(
            app.session
                .metadata("encoded")
                .unwrap()
                .temporary_encoding
                .is_none()
        );
    });
}
