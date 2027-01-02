use crate::models::{
    TerminalFrameEvent, TerminalFrameOutputEvent, TerminalFrameSearchEvent, TerminalFrameSearchKey,
    TerminalFrameSearchPurpose, TerminalFrameSearchResult, TerminalFrameSnapshotEvent,
    TerminalFrameSnapshotPurpose, TerminalProtocolState, TerminalViewState,
};
use nyaterm_terminal::TerminalEffects;
use std::time::Duration;

pub(super) fn output_frame(session_id: &str, revision: u64) -> TerminalFrameEvent {
    TerminalFrameEvent::Output(TerminalFrameOutputEvent {
        layout_generation: Default::default(),
        session_id: session_id.to_string(),
        visible_text: format!("rev-{revision}"),
        recording_text_bytes: 0,
        snapshot: Some(std::sync::Arc::new(
            nyaterm_terminal::TerminalScreen::default().viewport_snapshot(0),
        )),
        action_links: None,
        protocol_state: TerminalProtocolState::default(),
        effects: TerminalEffects::default(),
        command_running: false,
        accepted_bytes: revision as usize,
        skipped_output_bytes: 0,
        revision,
        snapshot_duration: Duration::from_millis(revision),
        snapshot_stats: nyaterm_terminal::TerminalSnapshotBuildStats {
            reused_rows: revision as usize,
            rebuilt_rows: revision.saturating_add(1) as usize,
            inspected_rows: revision.saturating_add(1) as usize,
        },
        process_duration: Duration::ZERO,
    })
}
pub(super) fn search_frame(session_id: &str) -> TerminalFrameEvent {
    TerminalFrameEvent::Search(TerminalFrameSearchEvent {
        session_id: session_id.to_string(),
        purpose: TerminalFrameSearchPurpose::Find,
        result: TerminalFrameSearchResult::new(
            TerminalFrameSearchKey {
                scope: None,
                query: "query".to_string(),
                case_sensitive: false,
                regex: false,
                whole_word: false,
                limit: 100,
                request_generation: 0,
            },
            1,
            Ok(Vec::new()),
        ),
        process_duration: Duration::ZERO,
    })
}
pub(super) fn snapshot_frame(session_id: &str, offset: usize) -> TerminalFrameEvent {
    TerminalFrameEvent::Snapshot(TerminalFrameSnapshotEvent {
        layout_generation: Default::default(),
        session_id: session_id.to_string(),
        offset,
        snapshot: std::sync::Arc::new(
            nyaterm_terminal::TerminalScreen::default().viewport_snapshot(offset),
        ),
        action_links: None,
        protocol_state: None,
        revision: 1,
        purpose: TerminalFrameSnapshotPurpose::Paint,
        snapshot_duration: Duration::ZERO,
        snapshot_stats: Default::default(),
        action_link_stats: Default::default(),
        process_duration: Duration::ZERO,
    })
}
pub(super) fn terminal_view_with_scrollback(scroll_offset: usize) -> TerminalViewState {
    let output = (0..80)
        .map(|index| format!("line-{index:02}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let mut view = TerminalViewState::from_output(output);
    view.scroll_offset = scroll_offset;
    assert!(view.scrollback_len_for_ui() >= scroll_offset);
    view
}
pub(super) fn search_key(query: &str) -> TerminalFrameSearchKey {
    TerminalFrameSearchKey {
        scope: None,
        query: query.to_string(),
        case_sensitive: false,
        regex: false,
        whole_word: false,
        limit: 1000,
        request_generation: 0,
    }
}
