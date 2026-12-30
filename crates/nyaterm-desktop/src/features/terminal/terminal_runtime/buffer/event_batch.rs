use super::effects::terminal_effects_need_ui_apply;
use crate::models::{TerminalFrameEvent, TerminalFrameOutputEvent};
use std::collections::{HashMap, VecDeque};

pub(super) fn pop_terminal_frame_events_for_apply(
    events: &mut VecDeque<TerminalFrameEvent>,
    visible_session_ids: &[String],
    allow_deferred_events: bool,
) -> (Vec<TerminalFrameEvent>, usize) {
    if !allow_deferred_events {
        return pop_terminal_frame_critical_events_for_apply(events, visible_session_ids);
    }
    let Some(first) = events.pop_front() else {
        return (Vec::new(), 0);
    };
    if !matches!(first, TerminalFrameEvent::Output(_)) {
        return (vec![first], 0);
    }

    let mut output_run = vec![first];
    while matches!(events.front(), Some(TerminalFrameEvent::Output(_))) {
        let Some(event) = events.pop_front() else {
            break;
        };
        output_run.push(event);
    }
    coalesce_terminal_output_run_for_apply(output_run, visible_session_ids)
}
pub(super) fn pop_terminal_frame_critical_events_for_apply(
    events: &mut VecDeque<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    let Some(first_critical_index) = events.iter().position(|event| {
        matches!(
            event,
            TerminalFrameEvent::Output(_)
                | TerminalFrameEvent::Snapshot(_)
                | TerminalFrameEvent::ClearExceptInput(_)
                | TerminalFrameEvent::Rekeyed { .. }
                | TerminalFrameEvent::TriggerMatched { .. }
        )
    }) else {
        return (Vec::new(), 0);
    };

    if matches!(
        events.get(first_critical_index),
        Some(
            TerminalFrameEvent::Snapshot(_)
                | TerminalFrameEvent::ClearExceptInput(_)
                | TerminalFrameEvent::Rekeyed { .. }
                | TerminalFrameEvent::TriggerMatched { .. }
        )
    ) {
        let Some(event) = events.remove(first_critical_index) else {
            return (Vec::new(), 0);
        };
        return (vec![event], 0);
    }

    let mut output_run = Vec::new();
    let index = first_critical_index;
    while matches!(events.get(index), Some(TerminalFrameEvent::Output(_))) {
        let Some(event) = events.remove(index) else {
            break;
        };
        output_run.push(event);
    }
    coalesce_terminal_output_run_for_apply(output_run, visible_session_ids)
}
pub(super) fn coalesce_terminal_output_run_for_apply(
    output_run: Vec<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    let mut frames = Vec::new();
    let mut segment = Vec::new();
    let mut coalesced = 0usize;

    for event in output_run {
        let TerminalFrameEvent::Output(frame) = event else {
            continue;
        };
        if terminal_output_frame_is_apply_barrier(&frame) {
            let (mut coalesced_segment, segment_coalesced) =
                coalesce_terminal_pure_output_segment_for_apply(segment, visible_session_ids);
            frames.append(&mut coalesced_segment);
            coalesced = coalesced.saturating_add(segment_coalesced);
            segment = Vec::new();
            frames.push(TerminalFrameEvent::Output(frame));
        } else {
            segment.push(TerminalFrameEvent::Output(frame));
        }
    }

    let (mut coalesced_segment, segment_coalesced) =
        coalesce_terminal_pure_output_segment_for_apply(segment, visible_session_ids);
    frames.append(&mut coalesced_segment);
    coalesced = coalesced.saturating_add(segment_coalesced);

    (frames, coalesced)
}
pub(super) fn coalesce_terminal_pure_output_segment_for_apply(
    output_run: Vec<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    if output_run.is_empty() {
        return (Vec::new(), 0);
    }
    let original_count = output_run.len();
    let mut latest_by_session: HashMap<String, (usize, TerminalFrameOutputEvent)> = HashMap::new();
    for (index, event) in output_run.into_iter().enumerate() {
        let TerminalFrameEvent::Output(frame) = event else {
            continue;
        };
        if let Some((stored_index, stored)) = latest_by_session.get_mut(&frame.session_id) {
            *stored_index = index;
            merge_terminal_output_frame_for_apply(stored, frame);
        } else {
            latest_by_session.insert(frame.session_id.clone(), (index, frame));
        }
    }
    let mut latest = latest_by_session.into_values().collect::<Vec<_>>();
    latest.sort_by_key(|(index, frame)| {
        (
            terminal_output_frame_apply_priority(frame, visible_session_ids),
            *index,
        )
    });
    let events = latest
        .into_iter()
        .map(|(_, frame)| TerminalFrameEvent::Output(frame))
        .collect::<Vec<_>>();
    let coalesced = original_count.saturating_sub(events.len());
    (events, coalesced)
}
pub(super) fn terminal_output_frame_is_apply_barrier(frame: &TerminalFrameOutputEvent) -> bool {
    terminal_effects_need_ui_apply(&frame.effects)
}
pub(super) fn terminal_output_frame_apply_priority(
    frame: &TerminalFrameOutputEvent,
    visible_session_ids: &[String],
) -> u8 {
    if visible_session_ids
        .iter()
        .any(|session_id| session_id == &frame.session_id)
    {
        0
    } else {
        1
    }
}
pub(super) fn merge_terminal_output_frame_for_apply(
    older: &mut TerminalFrameOutputEvent,
    mut newer: TerminalFrameOutputEvent,
) {
    newer.prepend_output_accounting(older);
    older.recording_text_bytes = newer.recording_text_bytes;
    older.accepted_bytes = newer.accepted_bytes;
    older.skipped_output_bytes = newer.skipped_output_bytes;
    older.visible_text = newer.visible_text;
    older.process_duration = newer.process_duration;
    // Preserve the consumption layer's metadata choices, including the older
    // layout generation. Queue coalescing independently keeps newer metadata.
    older.snapshot = newer.snapshot;
    older.action_links = newer.action_links;
    older.protocol_state = newer.protocol_state;
    older.command_running = newer.command_running;
    older.revision = newer.revision;
    older.snapshot_duration = newer.snapshot_duration;
    older.snapshot_stats = newer.snapshot_stats;
}
pub(super) fn terminal_frame_deferred_events_can_apply(
    session_event_backlog_active: bool,
    session_event_queued_output_bytes: usize,
    bridge_queued_output_bytes: usize,
    pending_terminal_frame_output_events: usize,
    queued_terminal_frame_output_bytes: usize,
) -> bool {
    !session_event_backlog_active
        && session_event_queued_output_bytes == 0
        && bridge_queued_output_bytes == 0
        && pending_terminal_frame_output_events == 0
        && queued_terminal_frame_output_bytes == 0
}
pub(super) fn pending_terminal_frame_output_events(events: &VecDeque<TerminalFrameEvent>) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, TerminalFrameEvent::Output(_)))
        .count()
}
