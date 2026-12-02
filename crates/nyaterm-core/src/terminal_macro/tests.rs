use super::recorder::MacroRecorder;
use super::runner::{MacroRunner, PauseReason, RunAction, TextMatcher, WaitResult};
use super::{MacroError, MacroStep, TerminalMacro, substitute};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn future_steps_and_fields_survive_storage_but_cannot_execute() {
    let raw = json!({"id":"m", "name":"M", "version":1, "steps":[{"type":"send_text","text":"pwd","enter":true,"future_policy":"stop"}], "future_document":{"x":1}});
    let document: TerminalMacro = serde_json::from_value(raw.clone()).unwrap();
    document.validate_storage().unwrap();
    assert_eq!(document.program(), Err(MacroError::Unsupported));
    let saved = serde_json::to_value(document).unwrap();
    assert_eq!(saved["steps"], raw["steps"]);
    assert_eq!(saved["future_document"], raw["future_document"]);
}

#[test]
fn substitutions_do_not_reinterpret_values_or_recursively_expand() {
    let values = BTreeMap::from([
        ("a".into(), "{{b}} C:\\temp\\p".into()),
        ("b".into(), "wrong".into()),
    ]);
    assert_eq!(
        substitute("echo {{a}}", &values).unwrap(),
        "echo {{b}} C:\\temp\\p"
    );
    assert_eq!(
        substitute("{{missing}}", &values),
        Err(MacroError::MissingVariable)
    );
}

#[test]
fn accepted_recording_preserves_edits_paste_and_replaces_secrets() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "ecoh", false, None);
    recorder.text(1, "\r", false, Some("echo 中文"));
    recorder.command_finished();
    recorder.text(20, "private-value", true, None);
    recorder.text(21, "\r", true, None);
    recorder.text(40, "for x in a b; do\n echo $x\ndone\n", false, None);
    let steps = recorder.finish();
    assert_eq!(
        steps[0],
        MacroStep::SendText {
            text: "echo 中文".into(),
            enter: true
        }
    );
    assert_eq!(steps[1], MacroStep::WaitCommand { timeout_ms: 30_000 });
    assert!(matches!(
        steps[2],
        MacroStep::RequestInput {
            sensitive: true,
            enter: true,
            ..
        }
    ));
    assert_eq!(
        steps[4],
        MacroStep::SendText {
            text: "for x in a b; do\n echo $x\ndone\n".into(),
            enter: false
        }
    );
    assert!(
        !serde_json::to_string(&steps)
            .unwrap()
            .contains("private-value")
    );
}

#[test]
fn runner_arms_before_sending_retains_fast_response_and_never_repeats_accepted_input() {
    let mut document = TerminalMacro::new("m".into(), "M".into());
    document.steps = vec![
        MacroStep::SendText {
            text: "deploy".into(),
            enter: true,
        }
        .value(),
        MacroStep::WaitCommand { timeout_ms: 30 }.value(),
    ];
    let mut runner = MacroRunner::new(&document, &BTreeMap::new()).unwrap();
    assert!(matches!(runner.poll(0), RunAction::Arm { step: 1, .. }));
    runner.armed(1);
    assert_eq!(runner.poll(1), runner.poll(2)); // Unaccepted/backpressured write remains pending.
    runner.observe(1, WaitResult::CommandFinished(Some(0)));
    runner.sent();
    assert_eq!(runner.poll(3), RunAction::Finished);
}

#[test]
fn timeout_pause_and_stop_do_not_resend_previous_steps() {
    let mut document = TerminalMacro::new("m".into(), "M".into());
    document.steps = vec![
        MacroStep::WaitText {
            text: "ready".into(),
            timeout_ms: 10,
        }
        .value(),
    ];
    let mut runner = MacroRunner::new(&document, &BTreeMap::new()).unwrap();
    runner.armed(0);
    assert_eq!(runner.poll(0), RunAction::Idle);
    runner.poll(10);
    assert_eq!(runner.pause_reason, Some(PauseReason::Timeout));
    runner.observe(0, WaitResult::Matched);
    runner.resume(20);
    assert_eq!(runner.poll(20), RunAction::Finished);
    runner.stop();
    assert_eq!(runner.poll(30), RunAction::Finished);
}

#[test]
fn literal_matching_handles_chunk_boundaries_and_overlapping_prefixes() {
    let mut matcher = TextMatcher::new("abab中文");
    assert!(!matcher.push(b"old aba"));
    assert!(!matcher.push("bab中".as_bytes()));
    assert!(matcher.push("文".as_bytes()));
    assert!(!matcher.push(b"unrelated"));
}

#[test]
fn confirmed_submission_replaces_tab_and_cursor_edits_instead_of_sending_twice() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "ec", false, None);
    recorder.key(2, super::MacroKey::Tab, false);
    recorder.text(3, " hi", false, None);
    recorder.text(4, "\r", false, Some("echo hi"));
    assert_eq!(
        recorder.finish(),
        vec![MacroStep::SendText {
            text: "echo hi".into(),
            enter: true
        }]
    );
}

#[test]
fn nonzero_exit_requires_confirmation_then_continues_without_waiting_twice() {
    let mut document = TerminalMacro::new("m".into(), "M".into());
    document.steps = vec![
        MacroStep::WaitCommand { timeout_ms: 30 }.value(),
        MacroStep::SendText {
            text: "next".into(),
            enter: true,
        }
        .value(),
    ];
    let mut runner = MacroRunner::new(&document, &BTreeMap::new()).unwrap();
    runner.armed(0);
    runner.observe(0, WaitResult::CommandFinished(Some(2)));
    assert_eq!(runner.poll(0), RunAction::Idle);
    assert_eq!(runner.pause_reason, Some(PauseReason::ExitStatus(2)));
    runner.resume(100);
    assert!(matches!(runner.poll(100), RunAction::Send(_)));
    assert_eq!(runner.cursor(), 1);
}

#[test]
fn recorder_keeps_unconfirmed_edit_keys_and_scrubs_provisional_sensitive_input() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "prefix", false, None);
    recorder.key(1, super::MacroKey::Tab, false);
    recorder.key(2, super::MacroKey::Backspace, false);
    let steps = recorder.finish();
    assert!(matches!(
        steps.last().unwrap(),
        MacroStep::SendKey {
            key: super::MacroKey::Backspace
        }
    ));

    let mut recorder = MacroRecorder::default();
    recorder.text(0, "secret-prefix", false, None);
    recorder.key(1, super::MacroKey::Tab, false);
    recorder.key(2, super::MacroKey::Left, true);
    recorder.text(3, "\r", true, None);
    assert!(matches!(
        recorder.finish().as_slice(),
        [MacroStep::RequestInput {
            sensitive: true,
            ..
        }]
    ));
}

#[test]
fn multiline_paste_remains_one_paste_until_explicit_enter() {
    let mut recorder = MacroRecorder::default();
    recorder.paste(0, "echo a\necho b", false);
    assert!(matches!(
        recorder.steps.as_slice(),
        [MacroStep::PasteText { .. }]
    ));
    recorder.text(10, "\r", false, Some("echo a\necho b"));
    assert_eq!(
        recorder.finish(),
        vec![
            MacroStep::PasteText {
                text: "echo a\necho b".into()
            },
            MacroStep::SendText {
                text: String::new(),
                enter: true
            }
        ]
    );
}

#[test]
fn recording_limit_is_bounded_and_unknown_document_semantics_are_not_executed() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, &"x".repeat(super::MAX_PROGRAM_BYTES), false, None);
    assert!(recorder.limited);
    assert!(recorder.finish().is_empty());
    let mut document = TerminalMacro::new("m".into(), "M".into());
    document
        .extra
        .insert("future_execution_mode".into(), serde_json::json!(true));
    assert!(document.validate_storage().is_ok());
    assert_eq!(document.program(), Err(super::MacroError::Unsupported));
}

#[test]
fn recording_without_shell_signals_keeps_submission_and_raw_key_timing() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "first", false, None);
    recorder.text(10, "\r", false, None);
    recorder.text(100, "second", false, None);
    recorder.text(210, "\r", false, None);
    let steps = recorder.finish();
    assert_eq!(steps[1], MacroStep::Delay { milliseconds: 200 });
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "prefix", false, None);
    recorder.key(5, super::MacroKey::Tab, false);
    recorder.text(250, "suffix", false, None);
    assert!(
        recorder
            .finish()
            .contains(&MacroStep::Delay { milliseconds: 245 })
    );
}

#[test]
fn resumed_recording_does_not_reconstruct_input_intentionally_skipped_while_paused() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "echo ", false, None);
    recorder.set_paused(true);
    recorder.text(5, "private-skipped ", false, None);
    recorder.set_paused(false);
    recorder.text(10, "visible", false, None);
    recorder.text(11, "\r", false, Some("echo private-skipped visible"));
    let encoded = serde_json::to_string(&recorder.finish()).unwrap();
    assert!(!encoded.contains("private-skipped"));
}

#[test]
fn delayed_previous_completion_does_not_become_a_wait_for_an_unfinished_next_command() {
    let mut recorder = MacroRecorder::default();
    recorder.text(0, "first", false, None);
    recorder.text(1, "\r", false, None);
    recorder.text(10, "next", false, None);
    recorder.command_finished();
    recorder.text(20, "\r", false, None);
    assert!(
        !recorder
            .finish()
            .iter()
            .any(|step| matches!(step, MacroStep::WaitCommand { .. }))
    );
}
