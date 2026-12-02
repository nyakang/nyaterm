use super::super::event_batch::{
    pop_terminal_frame_events_for_apply, terminal_frame_deferred_events_can_apply,
};
use super::fixtures::{output_frame, search_frame, snapshot_frame};
use crate::models::TerminalFrameEvent;
use std::collections::VecDeque;
use std::time::Duration;

#[test]
fn terminal_frame_apply_coalesces_consecutive_output_to_latest_per_session() {
    let mut events = VecDeque::from([
        output_frame("a", 1),
        output_frame("a", 2),
        output_frame("b", 3),
    ]);

    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

    assert_eq!(coalesced, 1);
    assert!(events.is_empty());
    assert_eq!(frames.len(), 2);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame) if frame.session_id == "a" && frame.revision == 2
    ));
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame)
            if frame.accepted_bytes == 3 && frame.visible_text == "rev-1rev-2"
    ));
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame)
            if frame.snapshot_duration == Duration::from_millis(2)
                && frame.snapshot_stats.reused_rows == 2
                && frame.snapshot_stats.rebuilt_rows == 3
    ));
    assert!(matches!(
        &frames[1],
        TerminalFrameEvent::Output(frame) if frame.session_id == "b" && frame.revision == 3
    ));
}
#[test]
fn terminal_frame_apply_prioritizes_visible_output() {
    let mut events = VecDeque::from([
        output_frame("hidden", 1),
        output_frame("visible", 2),
        output_frame("hidden", 3),
    ]);

    let (frames, coalesced) =
        pop_terminal_frame_events_for_apply(&mut events, &["visible".to_string()], true);

    assert_eq!(coalesced, 1);
    assert!(events.is_empty());
    assert_eq!(frames.len(), 2);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame)
            if frame.session_id == "visible" && frame.revision == 2
    ));
    assert!(matches!(
        &frames[1],
        TerminalFrameEvent::Output(frame)
            if frame.session_id == "hidden" && frame.revision == 3
    ));
}
#[test]
fn terminal_frame_apply_preserves_output_effect_barriers() {
    let mut effect = output_frame("a", 3);
    if let TerminalFrameEvent::Output(frame) = &mut effect {
        frame.effects.bell = true;
    }
    let mut events = VecDeque::from([
        output_frame("a", 1),
        output_frame("a", 2),
        effect,
        output_frame("a", 4),
    ]);

    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

    assert_eq!(coalesced, 1);
    assert!(events.is_empty());
    assert_eq!(frames.len(), 3);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame) if frame.revision == 2
    ));
    assert!(matches!(
        &frames[1],
        TerminalFrameEvent::Output(frame) if frame.revision == 3 && frame.effects.bell
    ));
    assert!(matches!(
        &frames[2],
        TerminalFrameEvent::Output(frame) if frame.revision == 4
    ));
}
#[test]
fn terminal_frame_apply_does_not_coalesce_across_non_output_events() {
    let mut events = VecDeque::from([
        output_frame("a", 1),
        search_frame("a"),
        output_frame("a", 2),
    ]);

    let (first, first_coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
    let (second, second_coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
    let (third, third_coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

    assert_eq!(first_coalesced, 0);
    assert!(matches!(
        &first[0],
        TerminalFrameEvent::Output(frame) if frame.revision == 1
    ));
    assert_eq!(second_coalesced, 0);
    assert!(matches!(second[0], TerminalFrameEvent::Search(_)));
    assert_eq!(third_coalesced, 0);
    assert!(matches!(
        &third[0],
        TerminalFrameEvent::Output(frame) if frame.revision == 2
    ));
    assert!(events.is_empty());
}
#[test]
fn terminal_frame_apply_skips_deferred_events_under_output_pressure() {
    let mut events = VecDeque::from([
        search_frame("a"),
        output_frame("a", 1),
        output_frame("a", 2),
    ]);

    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

    assert_eq!(coalesced, 1);
    assert_eq!(frames.len(), 1);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame) if frame.revision == 2
    ));
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events.front(),
        Some(TerminalFrameEvent::Search(_))
    ));

    let (pressure_frames, _) = pop_terminal_frame_events_for_apply(&mut events, &[], false);
    assert!(pressure_frames.is_empty());
    assert_eq!(events.len(), 1);

    let (idle_frames, _) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
    assert!(matches!(
        idle_frames.first(),
        Some(TerminalFrameEvent::Search(_))
    ));
    assert!(events.is_empty());
}
#[test]
fn terminal_frame_apply_keeps_snapshots_critical_under_output_pressure() {
    let mut events = VecDeque::from([
        search_frame("a"),
        snapshot_frame("a", 4),
        output_frame("a", 1),
    ]);

    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

    assert_eq!(coalesced, 0);
    assert_eq!(frames.len(), 1);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Snapshot(frame) if frame.offset == 4
    ));
    assert_eq!(events.len(), 2);
    assert!(matches!(
        events.front(),
        Some(TerminalFrameEvent::Search(_))
    ));

    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

    assert_eq!(coalesced, 0);
    assert_eq!(frames.len(), 1);
    assert!(matches!(
        &frames[0],
        TerminalFrameEvent::Output(frame) if frame.revision == 1
    ));
    assert!(matches!(
        events.front(),
        Some(TerminalFrameEvent::Search(_))
    ));
}
#[test]
fn terminal_frame_deferred_events_wait_for_output_backlog() {
    assert!(terminal_frame_deferred_events_can_apply(false, 0, 0, 0, 0));
    assert!(!terminal_frame_deferred_events_can_apply(true, 0, 0, 0, 0));
    assert!(!terminal_frame_deferred_events_can_apply(false, 1, 0, 0, 0));
    assert!(!terminal_frame_deferred_events_can_apply(false, 0, 1, 0, 0));
    assert!(!terminal_frame_deferred_events_can_apply(false, 0, 0, 1, 0));
    assert!(!terminal_frame_deferred_events_can_apply(false, 0, 0, 0, 1));
}

#[test]
fn output_accounting_reuse_preserves_desktop_layout_generation_selection() {
    let pipeline = nyaterm_terminal_runtime::frame::TerminalFramePipeline::default();
    let TerminalFrameEvent::Output(older) = output_frame("s", 1) else {
        unreachable!()
    };
    let TerminalFrameEvent::Output(mut newer) = output_frame("s", 2) else {
        unreachable!()
    };
    let previous_generation = older.layout_generation;
    newer.layout_generation = pipeline.set_logical_line_snapshots(true);
    assert_ne!(previous_generation, newer.layout_generation);
    newer.snapshot = None;
    let mut events = VecDeque::from([
        TerminalFrameEvent::Output(older),
        TerminalFrameEvent::Output(newer),
    ]);
    let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
    assert_eq!(coalesced, 1);
    let TerminalFrameEvent::Output(frame) = &frames[0] else {
        unreachable!()
    };
    assert_eq!(frame.layout_generation, previous_generation);
    assert_eq!(frame.revision, 2);
    assert!(frame.snapshot.is_none());
    assert_eq!(frame.accepted_bytes, 3);
    assert_eq!(frame.visible_text, "rev-1rev-2");
}
