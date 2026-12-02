use super::fixtures::test_credential_target;
use crate::features::terminal::credential_autofill::interaction::credential_suggestion_step_selection;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::CredentialSuggestionState;
use crate::test_support::TestConfigDir;
use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::CredentialPromptKind;

#[test]
fn credential_suggestion_selection_steps_out_at_the_ends() {
    assert_eq!(credential_suggestion_step_selection(None, 3, 1), Some(0));
    assert_eq!(credential_suggestion_step_selection(Some(0), 3, 1), Some(1));
    assert_eq!(credential_suggestion_step_selection(Some(1), 3, 1), Some(2));
    assert_eq!(credential_suggestion_step_selection(Some(2), 3, 1), None);
    assert_eq!(credential_suggestion_step_selection(None, 3, -1), Some(2));
    assert_eq!(
        credential_suggestion_step_selection(Some(2), 3, -1),
        Some(1)
    );
    assert_eq!(credential_suggestion_step_selection(Some(0), 3, -1), None);
    assert_eq!(credential_suggestion_step_selection(None, 0, 1), None);
    assert_eq!(credential_suggestion_step_selection(None, 0, -1), None);
    assert_eq!(credential_suggestion_step_selection(Some(0), 1, 1), None);
    assert_eq!(credential_suggestion_step_selection(Some(0), 1, -1), None);
}
#[test]
fn only_a_unique_match_is_preselected() {
    let root = TestConfigDir::new("nyaterm-credential-selection");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), SESSION_ID);
    cx.update_entity(&app, |app, cx| {
        for (count, expected) in [(1, Some(0)), (2, None)] {
            let targets = (0..count)
                .map(|index| test_credential_target(&format!("c{index}")))
                .collect();
            app.show_credential_panel(
                CredentialPromptKind::Password,
                targets,
                "Password:".into(),
                cx,
            );
            assert_eq!(
                app.terminal
                    .assist
                    .credential_suggestions
                    .as_ref()
                    .unwrap()
                    .selected_index,
                expected
            );
            if expected.is_none() {
                assert!(!app.apply_selected_credential_suggestion(cx));
            }
            app.dismiss_credential_suggestions(cx);
        }
    });
}
#[test]
fn open_credential_popup_anchor_tracks_folded_frames_without_resetting_selection() {
    let dir = TestConfigDir::new("nyaterm-credential-fold-anchor");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.screen.resize(80, 24);
        view.screen.advance(b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07Password: ");
        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.snapshot()));
        let id = view.screen.snapshot().command_blocks[0].id;
        app.terminal.assist.credential_suggestions = Some(crate::models::CredentialSuggestionState {
            session_id: "s1".into(), kind: CredentialPromptKind::Password,
            matches: vec![test_credential_target("fold")], prompt_text: "Password: ".into(), selected_index: Some(0),
        });
        let original = app.terminal.assist.credential_suggestions.clone();
        let before = app.suggestion_cursor_cell_for_session("s1", cx).unwrap();
        for collapsed in [true, false] {
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.set_collapsed_commands(if collapsed { [id].into() } else { Default::default() });
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.snapshot()));
            let after = app.suggestion_cursor_cell_for_session("s1", cx).unwrap();
            assert_eq!(after, (before.0 - usize::from(collapsed), before.1));
            assert_eq!(app.terminal.assist.credential_suggestions, original);
        }
        assert!(app.suggestion_cursor_cell_for_session("other", cx).is_none());
    });
}
