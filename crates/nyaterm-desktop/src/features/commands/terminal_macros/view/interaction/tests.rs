use nyaterm_core::terminal_macro::{MacroStep, TerminalMacro};

use crate::features::commands::terminal_macros::MacroEditor;

fn saved_editor(step: MacroStep) -> MacroEditor {
    let mut document = TerminalMacro::new("macro-step-test".into(), "Steps".into());
    document.steps.push(step.value());
    MacroEditor {
        baseline: document.clone(),
        expected: Some(document.clone()),
        document,
        selected: 0,
        step_draft: None,
        number: String::new(),
    }
}

#[test]
fn invalid_time_retains_the_step_draft_and_original_document() {
    let mut editor = saved_editor(MacroStep::WaitCommand { timeout_ms: 30000 });
    let before = editor.document.clone();
    editor.begin_step_edit();
    editor.number = String::new();
    assert!(editor.apply_step().is_err());
    assert!(editor.step_draft.is_some());
    assert_eq!(editor.document, before);
    assert!(editor.dirty());
}

#[test]
fn applying_an_edited_step_updates_the_document_without_losing_other_steps() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1000 });
    editor.document.steps.push(
        MacroStep::SendText {
            text: "uptime".into(),
            enter: true,
        }
        .value(),
    );
    editor.baseline = editor.document.clone();
    editor.expected = Some(editor.document.clone());
    editor.begin_step_edit();
    editor.number = "2500".into();
    assert!(editor.apply_step().is_ok());
    assert_eq!(
        editor.document.steps[0],
        MacroStep::Delay { milliseconds: 2500 }.value()
    );
    assert_eq!(editor.document.steps[1], editor.baseline.steps[1]);
    assert!(editor.step_draft.is_none());
    assert!(editor.dirty());
}

#[test]
fn visiting_a_saved_step_does_not_make_the_editor_dirty() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1000 });
    assert!(!editor.dirty());
    editor.begin_step_edit();
    assert!(!editor.dirty());
    assert!(editor.apply_step().is_ok());
    assert!(!editor.dirty());
}

#[test]
fn new_documents_require_a_save_even_before_editing() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1000 });
    editor.expected = None;
    assert!(editor.dirty());
}
