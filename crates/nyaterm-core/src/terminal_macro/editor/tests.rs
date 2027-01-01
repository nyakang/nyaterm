use crate::terminal_macro::{MacroStep, MacroTextMode, TerminalMacro};

use super::{MacroEditor, StepAction, StepEdit};
use std::sync::Arc;

fn saved_editor(step: MacroStep) -> MacroEditor {
    let mut document = TerminalMacro::new("macro-step-test".into(), "Steps".into());
    document.steps.push(step.value());
    MacroEditor::new(document.clone(), Some(document))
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
    Arc::make_mut(&mut editor.document).steps.push(
        MacroStep::SendText {
            text_mode: crate::terminal_macro::MacroTextMode::Template,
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
fn literal_mode_can_repair_a_legacy_template_without_changing_its_text() {
    let mut editor = saved_editor(MacroStep::SendText {
        text: "echo '{{'".into(),
        enter: true,
        text_mode: MacroTextMode::Template,
    });
    assert!(editor.document.program().is_ok());
    editor.begin_step_edit();
    assert!(editor.step_draft_is_invalid());
    editor.set_text_mode(MacroTextMode::Literal);
    assert!(!editor.step_draft_is_invalid());
    assert!(editor.dirty());
    editor.apply_step().unwrap();
    assert!(editor.document.variables().unwrap().is_empty());
    assert_eq!(editor.document.steps[0]["text"], "echo '{{'");
}

#[test]
fn extracting_a_variable_from_literal_recording_enables_template_substitution() {
    let mut editor = saved_editor(MacroStep::PasteText {
        text: "literal {{text}}".into(),
        text_mode: MacroTextMode::Literal,
    });
    editor.extract_variable();
    editor.apply_step().unwrap();
    assert_eq!(editor.document.variables().unwrap(), vec!["value1"]);
    assert!(editor.document.steps[0].get("text_mode").is_none());
    assert!(editor.dirty());
}

#[test]
fn new_documents_require_a_save_even_before_editing() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1000 });
    editor.expected = None;
    assert!(editor.dirty());
}

#[test]
fn invalid_draft_prevents_navigation_and_other_deletion_but_can_be_discarded() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1 });
    let future = serde_json::json!({"type":"delay","milliseconds":100,"future":true});
    Arc::make_mut(&mut editor.document)
        .steps
        .push(future.clone());
    editor.edit_step(StepEdit::Number("invalid".into()));
    for action in [
        StepAction::Select(1),
        StepAction::MoveDown(0),
        StepAction::Delete(1),
    ] {
        assert!(editor.transition(action).is_err());
        assert_eq!(editor.selected(), 0);
        assert_eq!(editor.document.steps.len(), 2);
        assert_eq!(editor.number, "invalid");
    }
    editor.transition(StepAction::Delete(0)).unwrap();
    assert_eq!(editor.document.steps, [future]);
    assert!(editor.step_draft().is_none());
    assert!(editor.displayed_step().is_none());
    assert!(editor.document.program().is_err());
}

#[test]
fn save_acknowledges_only_the_submitted_revision_and_order() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1 });
    assert!(Arc::ptr_eq(editor.document(), editor.expected().unwrap()));
    editor
        .transition(StepAction::Add(MacroStep::Delay { milliseconds: 2 }))
        .unwrap();
    editor.edit_step(StepEdit::Number("3".into()));
    editor.transition(StepAction::MoveUp(1)).unwrap();
    assert_eq!(editor.selected(), 0);
    let submitted = editor.document().clone();
    editor.transition(StepAction::MoveDown(0)).unwrap();
    editor.saved(submitted.clone());
    assert!(editor.dirty());
    assert!(Arc::ptr_eq(&submitted, editor.expected().unwrap()));
    assert_eq!(submitted.steps[0]["milliseconds"], 3);
    assert_eq!(editor.document.steps[0]["milliseconds"], 1);
    editor.transition(StepAction::MoveUp(1)).unwrap();
    assert!(!editor.dirty());
}

#[test]
fn step_limit_rejects_an_add_without_replacing_the_last_row() {
    let mut editor = saved_editor(MacroStep::Delay { milliseconds: 1 });
    Arc::make_mut(&mut editor.document).steps.resize(
        crate::terminal_macro::MAX_STEPS,
        MacroStep::Delay { milliseconds: 1 }.value(),
    );
    let before = editor.document().clone();
    assert_eq!(
        editor.transition(StepAction::Add(MacroStep::Delay { milliseconds: 2 })),
        Err(crate::terminal_macro::MacroError::Limit)
    );
    assert!(Arc::ptr_eq(&before, editor.document()));
}
