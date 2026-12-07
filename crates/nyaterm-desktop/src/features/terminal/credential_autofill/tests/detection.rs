use super::fixtures::{backlog, test_saved_credential};
use crate::features::terminal::credential_autofill::detection::{
    CREDENTIAL_AUTOFILL_INPUT_TAIL_LIMIT, credential_autofill_detection_should_run_this_tick,
    credential_autofill_dwell_elapsed, credential_autofill_label_row_from_snapshot,
    credential_autofill_pending_detection_can_run, credential_autofill_prompt_line_from_viewport,
    credential_autofill_prompt_text_from_visible, credential_autofill_snapshot_detection_can_run,
    credential_autofill_visible_tail,
};
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::TestConfigDir;
use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::CredentialPromptKind;
use nyaterm_core::credential_autofill::matching::detect_live_prompt_kind as credential_autofill_detect_prompt_kind;

#[test]
fn credential_autofill_snapshot_detection_requires_active_session_and_no_pending_match() {
    assert!(credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        None,
        backlog(0, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 0, 0, 0, 0),
        true
    ));
}
#[test]
fn credential_autofill_snapshot_detection_waits_for_all_backlogs() {
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(1, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 1, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 0, 1, 0, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 0, 0, 1, 0),
        false
    ));
    assert!(!credential_autofill_snapshot_detection_can_run(
        Some("active"),
        backlog(0, 0, 0, 0, 1),
        false
    ));
}
#[test]
fn credential_autofill_pending_detection_runs_only_when_idle() {
    assert!(credential_autofill_pending_detection_can_run(
        Some("active"),
        true,
        backlog(0, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        None,
        true,
        backlog(0, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        Some("active"),
        false,
        backlog(0, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        Some("active"),
        true,
        backlog(1, 0, 0, 0, 0),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        Some("active"),
        true,
        backlog(0, 0, 0, 1, 0),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        Some("active"),
        true,
        backlog(0, 0, 0, 0, 1),
        false
    ));
    assert!(!credential_autofill_pending_detection_can_run(
        Some("active"),
        true,
        backlog(0, 0, 0, 0, 0),
        true
    ));
}
#[test]
fn credential_autofill_detection_waits_for_next_tick_after_snapshot_sync() {
    assert!(!credential_autofill_detection_should_run_this_tick(
        false, true
    ));
    assert!(credential_autofill_detection_should_run_this_tick(
        true, true
    ));
    assert!(!credential_autofill_detection_should_run_this_tick(
        true, false
    ));
}
#[test]
fn credential_autofill_prompt_line_uses_cursor_row() {
    let lines = vec![
        "Last login".to_string(),
        "Password:".to_string(),
        "ignored:".to_string(),
    ];

    assert_eq!(
        credential_autofill_prompt_line_from_viewport(&lines, 1),
        Some("Password:")
    );
}
#[test]
fn credential_autofill_prompt_line_falls_back_to_last_nonempty_line() {
    let lines = vec![
        "Last login".to_string(),
        "Password:".to_string(),
        "".to_string(),
    ];

    assert_eq!(
        credential_autofill_prompt_line_from_viewport(&lines, usize::MAX),
        Some("Password:")
    );
}
#[test]
fn credential_autofill_visible_tail_caps_input_on_boundary() {
    let text = format!("{}密码：", "测".repeat(3000));
    let tail = credential_autofill_visible_tail(&text);

    assert!(tail.len() <= CREDENTIAL_AUTOFILL_INPUT_TAIL_LIMIT);
    assert!(tail.is_char_boundary(0));
    assert!(tail.ends_with("密码："));
}
#[test]
fn credential_autofill_prompt_text_reads_visible_last_line() {
    assert_eq!(
        credential_autofill_prompt_text_from_visible("hello\nPassword: "),
        "Password:"
    );
    assert_eq!(
        credential_autofill_prompt_text_from_visible("Password:\n"),
        ""
    );

    let long = format!("{}Password: ", "x".repeat(700));
    let prompt = credential_autofill_prompt_text_from_visible(&long);
    assert_eq!(prompt.chars().count(), 500);
    assert!(prompt.ends_with("Password:"));
}
#[test]
fn credential_autofill_detect_prompt_kind_without_regex() {
    assert_eq!(
        credential_autofill_detect_prompt_kind("Password:"),
        Some(CredentialPromptKind::Password)
    );
    assert_eq!(
        credential_autofill_detect_prompt_kind("login as:"),
        Some(CredentialPromptKind::Username)
    );
    assert_eq!(
        credential_autofill_detect_prompt_kind("密码："),
        Some(CredentialPromptKind::Password)
    );
    assert_eq!(
        credential_autofill_detect_prompt_kind("Password accepted"),
        None
    );
}
#[test]
fn tui_label_search_is_bounded_and_never_skips_unrelated_text() {
    let root = TestConfigDir::new("nyaterm-gateshell-bounds");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
    cx.update_entity(&app, |app, _| {
        for (screen, expected) in [
            ("<< USERNAME >>\r\n", true),
            ("<< USERNAME >>\r\n\r\n", true),
            ("<< USERNAME >>\r\n\r\n\r\n", false),
            ("<< USERNAME >>\r\nother output\r\n", false),
            ("<< USERNAME >>\r\n$ ", false),
            ("\r\n<< USERNAME >>\x1b[1;1H", false),
        ] {
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.resize(80, 24);
            view.screen
                .advance(format!("\x1b[2J\x1b[H{screen}").as_bytes());
            let mut snapshot = view.screen.viewport_snapshot(0);
            assert_eq!(
                credential_autofill_label_row_from_snapshot(&snapshot, |text| text
                    == "<< USERNAME >>")
                .is_some(),
                expected
            );
            snapshot.cursor.row = usize::MAX;
            assert!(credential_autofill_label_row_from_snapshot(&snapshot, |_| true).is_none());
        }
    });
}
#[test]
fn credential_autofill_dwell_requires_a_stable_prompt() {
    assert!(!credential_autofill_dwell_elapsed(1_000, 1_199));
    assert!(credential_autofill_dwell_elapsed(1_000, 1_200));
    assert!(credential_autofill_dwell_elapsed(0, 0));
}
#[test]
fn login_banner_above_empty_input_is_not_a_username_prompt() {
    let root = TestConfigDir::new("nyaterm-login-banner-label");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let mut credential = test_saved_credential("h3c");
        credential.username = "admin".into();
        credential.username_prompt_regex = Some("username:|login:".into());
        credential.password_prompt_regex = Some("password:|password for \\S+:".into());
        app.security
            .replace_catalog(vec![], vec![], vec![], vec![credential]);

        app.terminal.seed_session_view(
            "s1".into(),
            "Last login: Mon Dec 7 10:08:11 2026 from 172.19.1.140\r\n".into(),
            "UTF-8",
        );
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        app.sync_credential_autofill_from_active_snapshot(cx);
        assert!(app.terminal.assist.credential_autofill_buffer.is_empty());
        assert!(!app.terminal.assist.credential_autofill_detection_pending);
        assert!(app.terminal.assist.credential_suggestions.is_none());

        // A real prompt on its own line still arms detection.
        app.terminal
            .seed_session_view("s1".into(), "Username: ".into(), "UTF-8");
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        app.sync_credential_autofill_from_active_snapshot(cx);
        assert_eq!(app.terminal.assist.credential_autofill_buffer, "Username:");
        assert!(app.terminal.assist.credential_autofill_detection_pending);
    });
}
