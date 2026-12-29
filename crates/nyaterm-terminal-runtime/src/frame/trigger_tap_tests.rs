use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::frame::{TerminalFrameEvent, TerminalFramePipeline};
use nyaterm_core::automation::trigger_matcher::TriggerMatcherSpec;
use nyaterm_core::terminal_macro::trigger::TriggerMatchMode;
use nyaterm_recording::pipeline::RecordingWritePipeline;

fn test_pipeline() -> (TerminalFramePipeline, RecordingWritePipeline) {
    let recording = RecordingWritePipeline::spawn(4096);
    let writer = recording.writer();
    (TerminalFramePipeline::spawn(writer), recording)
}

fn wait_events(
    pipeline: &TerminalFramePipeline,
    min_events: usize,
) -> VecDeque<TerminalFrameEvent> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut collected = VecDeque::new();
    while Instant::now() < deadline {
        pipeline.drain_events_into(&mut collected, 64);
        if collected.len() >= min_events {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    collected
}

#[test]
fn trigger_tap_strips_ansi_suppresses_alternate_screen_and_resets_on_rekey() {
    let (pipeline, _recording) = test_pipeline();
    pipeline.ensure_session("s1", "UTF-8", 1000);
    pipeline.set_session_triggers(
        "s1".into(),
        7,
        vec![TriggerMatcherSpec {
            rule_id: "pager".into(),
            match_mode: TriggerMatchMode::Text,
            pattern: "--More--".into(),
            case_sensitive: false,
            ignore_alternate_screen: true,
        }],
    );

    // ANSI SGR colored output still matches after ObservedText normalization.
    pipeline.submit_output("s1", b"\x1b[7m--More--\x1b[0m".to_vec(), "UTF-8", 1000);
    let events = wait_events(&pipeline, 2);
    assert!(events.iter().any(|event| matches!(
        event,
        TerminalFrameEvent::TriggerMatched {
            session_id,
            generation: 7,
            rule_id,
        } if session_id == "s1" && rule_id == "pager"
    )));

    // Entering alternate screen suppresses protected rules.
    pipeline.submit_output(
        "s1",
        b"\x1b[?1049h--More--\x1b[?1049l".to_vec(),
        "UTF-8",
        1000,
    );
    let mut trailing = wait_events(&pipeline, 1);
    std::thread::sleep(Duration::from_millis(25));
    pipeline.drain_events_into(&mut trailing, 64);
    assert!(
        !trailing
            .iter()
            .any(|event| matches!(event, TerminalFrameEvent::TriggerMatched { .. }))
    );

    // Partial match before reconnect does not combine across RekeySession.
    pipeline.submit_output("s1", b"--Mo".to_vec(), "UTF-8", 1000);
    let _ = wait_events(&pipeline, 1);
    pipeline.rekey_session("s1", "s2", "UTF-8", 1000);
    let _ = wait_events(&pipeline, 1);
    pipeline.submit_output("s2", b"re--".to_vec(), "UTF-8", 1000);
    let mut after_rekey = wait_events(&pipeline, 1);
    std::thread::sleep(Duration::from_millis(25));
    pipeline.drain_events_into(&mut after_rekey, 64);
    assert!(
        !after_rekey
            .iter()
            .any(|event| matches!(event, TerminalFrameEvent::TriggerMatched { .. }))
    );

    // Full occurrence on rekeyed session still matches.
    pipeline.submit_output("s2", b"--More--".to_vec(), "UTF-8", 1000);
    let events = wait_events(&pipeline, 2);
    assert!(events.iter().any(|event| matches!(
        event,
        TerminalFrameEvent::TriggerMatched {
            session_id,
            generation: 7,
            rule_id,
        } if session_id == "s2" && rule_id == "pager"
    )));
}

#[test]
fn trigger_tap_survives_session_transfer_between_pipelines() {
    let (source, _rec_a) = test_pipeline();
    let (target, _rec_b) = test_pipeline();
    source.ensure_session("move-me", "UTF-8", 1000);
    source.set_session_triggers(
        "move-me".into(),
        3,
        vec![TriggerMatcherSpec {
            rule_id: "confirm".into(),
            match_mode: TriggerMatchMode::Regex,
            pattern: r"Continue\? \[y/n\]".into(),
            case_sensitive: false,
            ignore_alternate_screen: true,
        }],
    );

    let session = source
        .take_session_for_transfer("move-me")
        .expect("transfer call succeeded")
        .expect("session present");
    target
        .insert_sessions_from_transfer(vec![("move-me".into(), session)])
        .expect("insert succeeded");
    target.submit_output("move-me", b"Continue? [Y/N]".to_vec(), "UTF-8", 1000);
    let events = wait_events(&target, 2);
    assert!(events.iter().any(|event| matches!(
        event,
        TerminalFrameEvent::TriggerMatched {
            session_id,
            generation: 3,
            rule_id,
        } if session_id == "move-me" && rule_id == "confirm"
    )));
}
