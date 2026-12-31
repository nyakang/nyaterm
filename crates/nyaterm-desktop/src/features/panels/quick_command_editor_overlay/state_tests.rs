use super::state::{QuickCommandCategoryChoice, QuickEditorState};
use crate::models::QuickCommandEditorState;
use gpui::TestAppContext;
use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_core::{QuickCommand, QuickCommandCategory};

fn command(id: &str) -> QuickCommand {
    serde_json::from_value(serde_json::json!({"id":id, "label":id, "command":"pwd"})).unwrap()
}

fn category(id: &str, parent: Option<&str>, order: i32) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.to_string(),
        name: id.to_string(),
        parent_id: parent.map(ToString::to_string),
        sort_order: order,
    }
}

fn editor_state(
    draft: QuickCommandEditorState,
    categories: Vec<QuickCommandCategory>,
) -> QuickEditorState {
    let cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    cx.update(|cx| QuickEditorState::new(draft, categories, cx))
}

#[test]
fn quick_editor_restores_text_mode_without_changing_the_script() {
    let blank = QuickCommandEditorState::blank();
    assert_eq!(blank.text_mode, QuickCommandTextMode::Script);
    let mut saved = command("multiline");
    saved.command = "  {{变量}}\\p  \nnext".into();
    for (mode, raw_send, normalize_newlines) in [
        (QuickCommandTextMode::Script, None, None),
        (QuickCommandTextMode::Literal, Some(true), None),
        (QuickCommandTextMode::Plain, Some(true), Some(true)),
    ] {
        saved.raw_send = raw_send;
        saved.normalize_newlines = normalize_newlines;
        let draft = QuickCommandEditorState::from_command(saved.clone());
        assert_eq!(draft.text_mode, mode);
        let prepared = draft.prepare_quick_command().unwrap();
        assert_eq!(prepared.command, saved.command);
        assert_eq!(prepared.raw_send, raw_send);
        assert_eq!(prepared.normalize_newlines, normalize_newlines);
    }
}

#[test]
fn quick_editor_restores_millisecond_intervals_without_rounding() {
    for interval_ms in [1, 15, 999, 1001, 60000, 300001, 3600000, u64::MAX] {
        let mut saved = command("milliseconds");
        saved.segmented_send = Some(nyaterm_core::QuickCommandSegmentedSend {
            interval_ms,
            ..Default::default()
        });
        let editor = QuickCommandEditorState::from_command(saved);
        assert_eq!(
            nyaterm_core::send_command::parse_interval_ms(&editor.segmented_send_interval_input),
            Some(interval_ms)
        );
    }
}

#[test]
fn quick_editor_segmented_options_restore_and_follow_unit_defaults() {
    let mut saved = command("segmented");
    saved.execution_mode = Some("append".to_string());
    saved.segmented_send = Some(nyaterm_core::QuickCommandSegmentedSend {
        mode: nyaterm_core::QuickCommandSegmentedSendMode::Character,
        interval_ms: 20,
        ..Default::default()
    });
    let editor = QuickCommandEditorState::from_command(saved);
    assert_eq!(editor.execution_mode, "segmented");
    assert_eq!(
        editor.segmented_send_mode,
        nyaterm_core::QuickCommandSegmentedSendMode::Character
    );
    assert_eq!(editor.segmented_send_interval_input, "0.02");

    let mut state = editor_state(editor, vec![]);
    assert_eq!(
        state.set_quick_editor_segmented_mode(nyaterm_core::QuickCommandSegmentedSendMode::Line),
        "1.00"
    );
    assert_eq!(
        state.set_quick_editor_segmented_mode(
            nyaterm_core::QuickCommandSegmentedSendMode::Character
        ),
        "0.02"
    );
    assert!(state.apply_quick_editor_input(
        crate::models::QuickCommandEditorField::SegmentedInterval,
        "2.50".to_string()
    ));
    assert_eq!(state.draft.segmented_send_interval_input, "2.50");
    state.set_quick_editor_execution_mode("append");
    state.set_quick_editor_execution_mode("segmented");
    assert_eq!(state.draft.segmented_send_interval_input, "2.50");
}

#[test]
fn quick_editor_picker_state_is_exclusive_and_resets_on_close() {
    let mut state = editor_state(QuickCommandEditorState::blank(), vec![]);

    assert!(state.set_quick_editor_category_picker_open(true));
    assert!(state.quick_editor_category_picker_is_open());
    assert!(!state.quick_editor_icon_picker_is_open());

    assert!(state.set_quick_editor_icon_picker_open(true));
    assert!(!state.quick_editor_category_picker_is_open());
    assert!(state.quick_editor_icon_picker_is_open());

    state.set_quick_editor_icon(Some("docker".to_string()));
    assert!(!state.quick_editor_icon_picker_is_open());

    assert!(state.set_quick_editor_icon_picker_open(true));
    state.set_quick_editor_color(Some("blue".to_string()));
    assert!(!state.quick_editor_icon_picker_is_open());

    assert!(state.set_quick_editor_category_picker_open(true));
    state.set_quick_editor_category(Some("category-1".to_string()), String::new());
    assert!(!state.quick_editor_category_picker_is_open());

    state.set_quick_editor_icon_picker_open(true);
    let state = editor_state(QuickCommandEditorState::blank(), vec![]);
    assert!(!state.quick_editor_category_picker_is_open());
    assert!(!state.quick_editor_icon_picker_is_open());
}

#[test]
fn quick_editor_preserves_terminal_selection_exactly() {
    let selected = "  printf 'a\\nb'  \n".to_string();
    let editor = QuickCommandEditorState::from_terminal_selection(selected.clone());
    assert_eq!(editor.command, selected);
    assert_eq!(
        editor.focused_field,
        crate::models::QuickCommandEditorField::Command
    );
}

#[test]
fn quick_editor_category_choices_offer_creation_for_partial_but_not_exact_matches() {
    let mut state = editor_state(
        QuickCommandEditorState::blank(),
        vec![category("TEST123", None, 0), category("中文分类", None, 1)],
    );
    for text in ["", "   "] {
        state.apply_quick_editor_category_search(text.into());
        assert_eq!(state.quick_editor_category_choices().len(), 3);
        assert_eq!(
            state.quick_editor_category_choices()[0],
            QuickCommandCategoryChoice::Uncategorized
        );
    }
    for text in ["TEST123", "  test123  ", "中文分类"] {
        state.apply_quick_editor_category_search(text.into());
        assert_eq!(state.quick_editor_category_choices().len(), 1);
        assert!(matches!(
            state.quick_editor_category_choices()[0],
            QuickCommandCategoryChoice::Existing { .. }
        ));
    }
    state.apply_quick_editor_category_search("  TEST1  ".into());
    assert_eq!(
        state.quick_editor_category_choices(),
        vec![
            QuickCommandCategoryChoice::Existing {
                id: "TEST123".into(),
                name: "TEST123".into()
            },
            QuickCommandCategoryChoice::Create("TEST1".into()),
        ]
    );
    state.apply_quick_editor_category_search("新的分类".into());
    assert_eq!(
        state.quick_editor_category_choices(),
        vec![QuickCommandCategoryChoice::Create("新的分类".into())]
    );
}

#[test]
fn quick_editor_category_navigation_prefers_existing_and_resets_on_search_and_reopen() {
    let mut state = editor_state(
        QuickCommandEditorState::blank(),
        vec![category("TEST123", None, 0)],
    );
    state.set_quick_editor_category(Some("TEST123".into()), String::new());
    state.set_quick_editor_category_picker_open(true);
    assert_eq!(state.quick_editor_category_highlight(), 1);
    state.apply_quick_editor_category_search("TEST1".into());
    assert_eq!(state.quick_editor_category_highlight(), 0);
    assert!(!state.move_quick_editor_category_highlight(false));
    assert!(state.move_quick_editor_category_highlight(true));
    assert_eq!(state.quick_editor_category_highlight(), 1);
    assert!(!state.move_quick_editor_category_highlight(true));
    state.apply_quick_editor_category_search("TEST123".into());
    assert_eq!(state.quick_editor_category_highlight(), 0);
    state.set_quick_editor_category_picker_open(false);
    assert_eq!(state.quick_editor_category_search_draft(), "");
    state.set_quick_editor_category_picker_open(true);
    assert_eq!(state.quick_editor_category_highlight(), 1);
    state.apply_quick_editor_category_search("TEST1".into());
    state.highlight_quick_editor_category(1);
    state.replace_categories(Vec::new());
    assert_eq!(state.draft.category_id, None);
    assert_eq!(state.quick_editor_category_highlight(), 0);
    assert!(!state.highlight_quick_editor_category(99));
}

#[test]
fn quick_editor_category_submission_only_stages_creation_and_cannot_submit_twice() {
    let mut state = editor_state(
        QuickCommandEditorState::blank(),
        vec![category("TEST123", None, 0)],
    );
    state.set_quick_editor_category_picker_open(true);
    state.apply_quick_editor_category_search("TEST1".into());
    assert!(state.commit_quick_editor_category_choice(1));
    assert!(!state.commit_quick_editor_category_choice(1));
    assert_eq!(state.draft.category_draft, "TEST1");
    assert_eq!(state.draft.category_id, None);
    assert_eq!(state.quick_editor_category_search_draft(), "");
    assert!(!state.quick_editor_category_picker_is_open());
    assert_eq!(state.categories.len(), 1);
    state.set_quick_editor_category_picker_open(true);
    state.apply_quick_editor_category_search("test123".into());
    assert!(state.commit_quick_editor_category_choice(0));
    assert_eq!(state.draft.category_id.as_deref(), Some("TEST123"));
    assert_eq!(state.draft.category_draft, "");
    state.set_quick_editor_category_picker_open(true);
    assert!(state.commit_quick_editor_category_choice(0));
    assert_eq!(state.draft.category_id, None);
}

#[test]
fn quick_editor_stale_reply_does_not_release_another_save() {
    let mut state = editor_state(QuickCommandEditorState::blank(), vec![]);
    let first = state.begin_quick_editor_save().unwrap();
    assert!(state.begin_quick_editor_save().is_none());
    assert!(state.finish_quick_editor_save(first));
    let second = state.begin_quick_editor_save().unwrap();
    assert!(!state.finish_quick_editor_save(first));
    assert!(state.quick_editor_save_in_flight());
    assert!(state.finish_quick_editor_save(second));
}

#[test]
fn quick_editor_save_preserves_extension_fields_and_rejects_unsupported_profiles() {
    let mut saved = command("extended");
    saved
        .extra
        .insert("future".into(), serde_json::json!({"field":123}));
    let mut profile = nyaterm_core::QuickCommandSegmentedSend::default();
    profile
        .extra
        .insert("feature".into(), serde_json::json!(true));
    saved.segmented_send = Some(profile);
    let draft = QuickCommandEditorState::from_command(saved.clone());
    let prepared = draft.prepare_quick_command().unwrap();
    assert_eq!(prepared.extra, saved.extra);
    assert_eq!(prepared.segmented_send, saved.segmented_send);
    saved.segmented_send.as_mut().unwrap().version = 2;
    assert!(
        QuickCommandEditorState::from_command(saved)
            .prepare_quick_command()
            .is_err()
    );
}
