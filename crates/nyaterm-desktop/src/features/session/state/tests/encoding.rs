use super::{session_metadata, session_state, session_state_with_runtime};
use crate::test_support::TestConfigDir;
use gpui::TestAppContext;
use nyaterm_core::character_encoding::CharacterEncoding;

#[test]
fn temporary_encoding_commits_only_at_its_boundary_and_preserves_launch_configuration() {
    let root = TestConfigDir::new("nyaterm-encoding-state");
    let cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut sessions = session_state(&cx, root.path());
    sessions.register_session_metadata("one", session_metadata("one", None));
    sessions.register_session_metadata("two", session_metadata("two", None));
    let baseline = sessions
        .metadata("one")
        .unwrap()
        .effective_encoding()
        .unwrap()
        .to_owned();
    let (token, _request) = sessions
        .begin_encoding_change("one", Some(CharacterEncoding::Gbk), CharacterEncoding::Gbk)
        .unwrap();
    assert_eq!(
        sessions.metadata("one").unwrap().effective_encoding(),
        Some(baseline.as_str())
    );
    assert!(sessions.can_transfer_sessions(&["one".into()]).is_err());
    assert!(!sessions.begin_disconnect_action("one".into()));
    assert!(!sessions.begin_reconnect_action("one".into()));
    sessions.route_session_events_to_ui("one");
    // A macro or script finishing cannot release the encoding handoff.
    sessions.resume_session_direct_output("one");
    assert!(sessions.event_bridge.session_requires_ui_for_test("one"));
    assert_eq!(sessions.complete_encoding_change("one", "stale"), None);
    assert!(sessions.encoding_change_is_pending("one"));
    assert_eq!(
        sessions.complete_encoding_change("one", &token),
        Some(CharacterEncoding::Gbk)
    );
    assert_eq!(
        sessions.metadata("one").unwrap().effective_encoding(),
        Some("GBK")
    );
    assert_eq!(
        sessions.metadata("one").unwrap().launch_config.encoding(),
        Some(baseline.as_str())
    );
    assert_eq!(
        sessions.metadata("two").unwrap().effective_encoding(),
        Some(baseline.as_str())
    );
    assert!(sessions.can_transfer_sessions(&["one".into()]).is_ok());
    sessions.resume_session_direct_output("one");
    assert!(!sessions.event_bridge.session_requires_ui_for_test("one"));
    let original = CharacterEncoding::parse(&baseline).unwrap();
    let (restore, _request) = sessions
        .begin_encoding_change("one", None, original)
        .unwrap();
    assert_eq!(
        sessions.complete_encoding_change("one", &restore),
        Some(original)
    );
    assert!(
        sessions
            .metadata("one")
            .unwrap()
            .temporary_encoding
            .is_none()
    );
}

#[test]
fn encoding_requests_cannot_outlive_disconnect_reconnect_or_close() {
    let root = TestConfigDir::new("nyaterm-encoding-stale");
    let cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut sessions = session_state(&cx, root.path());
    sessions.register_session_metadata("one", session_metadata("one", None));
    let (old, _request) = sessions
        .begin_encoding_change("one", Some(CharacterEncoding::Gbk), CharacterEncoding::Gbk)
        .unwrap();
    sessions.mark_session_disconnected("one").unwrap();
    assert!(!sessions.encoding_change_is_pending("one"));
    sessions.register_session_metadata("one", session_metadata("reconnected", None));
    let (new, _request) = sessions
        .begin_encoding_change(
            "one",
            Some(CharacterEncoding::Big5),
            CharacterEncoding::Big5,
        )
        .unwrap();
    assert!(!sessions.cancel_encoding_change("one", &old));
    assert_eq!(sessions.complete_encoding_change("one", &old), None);
    assert_eq!(
        sessions.complete_encoding_change("one", &new),
        Some(CharacterEncoding::Big5)
    );
    let restarting = sessions.metadata("one").unwrap().clone();
    sessions.prepare_provisional_reconnect("one", restarting);
    assert!(
        sessions
            .metadata("one")
            .unwrap()
            .temporary_encoding
            .is_none()
    );
    let (closing, _request) = sessions
        .begin_encoding_change("one", Some(CharacterEncoding::Gbk), CharacterEncoding::Gbk)
        .unwrap();
    sessions.remove_session_catalog("one");
    assert!(!sessions.encoding_change_is_pending("one"));
    assert_eq!(sessions.complete_encoding_change("one", &closing), None);
}

#[test]
fn moving_a_connected_session_preserves_its_temporary_encoding_and_restart_baseline() {
    let root = TestConfigDir::new("nyaterm-encoding-move-source");
    let target_root = TestConfigDir::new("nyaterm-encoding-move-target");
    let cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut source = session_state(&cx, root.path());
    let mut target = session_state_with_runtime(
        &cx,
        target_root.path(),
        source.manager_handle(),
        source.ssh_connection_pool(),
    );
    let mut metadata = session_metadata("one", None);
    metadata.temporary_encoding = Some(CharacterEncoding::Gbk);
    let baseline = metadata.launch_config.encoding().unwrap().to_owned();
    source.register_session_metadata("one", metadata);
    let ids = ["one".into()];
    let events = source.pause_sessions_for_transfer(&ids);
    let bundle = source.detach_sessions_for_transfer(&ids, events).unwrap();
    target.attach_sessions_from_transfer(bundle, None);
    let moved = target.metadata("one").unwrap();
    assert_eq!(moved.effective_encoding(), Some("GBK"));
    assert_eq!(
        moved.launch_config_for_restart().encoding(),
        Some(baseline.as_str())
    );
}
