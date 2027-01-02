use super::frame_commands::{
    TERMINAL_FRAME_COMMAND_QUEUE_CAP, TERMINAL_FRAME_OUTPUT_CHUNK_SIZE, TerminalFrameCommand,
    compact_stale_terminal_frame_commands, compact_terminal_frame_command_queue,
    terminal_frame_command_channel,
};
use super::frame_events::{
    TERMINAL_FRAME_EVENT_WAKE_ALL, TERMINAL_FRAME_EVENT_WAKE_OUTPUT,
    TERMINAL_FRAME_EVENT_WAKE_SEARCH, TERMINAL_FRAME_EVENT_WAKE_SNAPSHOT, TerminalFrameEvent,
    TerminalFrameEventQueue, TerminalFrameEventQueuePushOutcome, TerminalFrameOutputEvent,
    TerminalFrameSearchEvent, TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose,
};
use super::frame_pipeline::{
    TerminalFrameOutputSubmission, TerminalFramePipeline, terminal_frame_output_commands,
};
use super::frame_search::{
    FindSearchJob, SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS, SelectedOccurrenceSearchJob,
    TerminalFrameSearchKey, TerminalFrameSearchPurpose, TerminalFrameSearchResult,
    process_next_find_search_chunk, process_next_selected_occurrence_search_chunk,
    replace_selected_occurrence_search_job, terminal_frame_search_result_is_current,
};
use super::frame_worker::{
    TERMINAL_FRAME_OUTPUT_BURST_BYTE_LIMIT, TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT,
    TerminalFrameOutputBatch, TerminalFrameSession, coalesce_terminal_frame_output_command,
    next_terminal_frame_command, process_terminal_frame_output_burst,
    try_next_terminal_frame_command,
};
use super::{
    TERMINAL_FRAME_VISIBLE_TEXT_TAIL_CAP, TerminalPresentation, TerminalProtocolState,
    TerminalWorkPolicy, protect_terminal_output_burst,
};
use nyaterm_core::ActionLinksMatcherSettings;
use nyaterm_recording::pipeline::RecordingWritePipeline;
use nyaterm_terminal::colors::TerminalColorPalette;
use nyaterm_terminal::output::terminal_screen_from_output;

use nyaterm_terminal::{
    TerminalEffects, TerminalOutputDecoder, TerminalScreen, TerminalSearchDirection,
    TerminalSearchQuery, TerminalSnapshot,
};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nyaterm_terminal::output::TERMINAL_OUTPUT_VISIBLE_BACKLOG_CAP;
use nyaterm_terminal::snapshot_window::{
    terminal_frame_scroll_window_extra_rows, terminal_frame_snapshot_with_scroll_window,
    terminal_snapshot_matches_grid_geometry,
};

fn frame_color_query_replies(pipeline: &TerminalFramePipeline, session_id: &str) -> String {
    pipeline.submit_output(session_id, b"\x1b]11;?\x07".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let replies: Vec<u8> = pipeline
        .take_events_for_transfer(&[session_id.into()])
        .into_iter()
        .filter_map(|event| match event {
            TerminalFrameEvent::Output(frame) => Some(frame.effects.pty_write.concat()),
            _ => None,
        })
        .flatten()
        .collect();
    String::from_utf8(replies).unwrap()
}

#[test]
fn graphics_synchronized_frame_keeps_worker_snapshots_unchanged_until_end() {
    let pipeline = TerminalFramePipeline::default();
    let snapshot_after = |bytes: &[u8]| {
        pipeline.submit_output("sync", bytes.to_vec(), "UTF-8", 1000);
        pipeline.finish_pending_output().unwrap();
        pipeline
            .take_events_for_transfer(&["sync".into()])
            .into_iter()
            .filter_map(|event| match event {
                TerminalFrameEvent::Output(frame) => frame.snapshot,
                _ => None,
            })
            .next_back()
            .unwrap()
    };
    let old = snapshot_after(b"old");
    let pending =
        snapshot_after(b"\x1b[?2026h\rnew\x1b_Ga=T,f=24,s=1,v=1,c=2,r=2,C=1,q=2;/wAA\x1b\\");
    assert_eq!(pending, old);
    assert_eq!(snapshot_after(b" later"), old);
    let committed = snapshot_after(b"\x1b[?2026l");
    assert_eq!(committed.rows()[0].text, "new later");
    assert_eq!(committed.images.len(), 1);
    assert_eq!((committed.images[0].row, committed.images[0].col), (0, 3));
}

#[test]
fn fallback_submission_publishes_background_without_navigation_and_preserves_output_order() {
    use nyaterm_core::terminal::input_tracker::TerminalInputState;
    use nyaterm_terminal::command_navigation::command_submission_evidence;

    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("s1", b"$ echo hi".to_vec(), "UTF-8", 1000);
    pipeline.finish_pending_output().unwrap();
    let before = pipeline
        .take_events_for_transfer(&["s1".into()])
        .into_iter()
        .filter_map(|event| match event {
            TerminalFrameEvent::Output(frame) => frame.snapshot,
            _ => None,
        })
        .next_back()
        .unwrap();
    let evidence = command_submission_evidence(&before, &TerminalInputState::new(), b"\r").unwrap();
    pipeline.note_command_input("s1".into(), Some(evidence));
    pipeline.finish_pending_output().unwrap();
    let events = pipeline.take_events_for_transfer(&["s1".into()]);
    assert!(events.iter().any(|event| matches!(event,
        TerminalFrameEvent::Snapshot(frame) if frame.snapshot.row(0).unwrap().inferred_input)));
    pipeline.submit_output("s1", b"\r\nhi\r\n$ ".to_vec(), "UTF-8", 1000);
    pipeline.finish_pending_output().unwrap();
    let events = pipeline.take_events_for_transfer(&["s1".into()]);
    assert!(events.iter().any(|event| matches!(event,
        TerminalFrameEvent::Output(frame) if frame.snapshot.as_ref().is_some_and(|snapshot|
            snapshot.command_blocks[0].complete && snapshot.command_blocks[0].output == (1..2)))));
}

#[test]
fn inference_moves_with_the_session_but_reconnect_drops_pending_evidence() {
    use nyaterm_core::terminal::input_tracker::TerminalInputState;
    use nyaterm_terminal::command_navigation::command_submission_evidence;

    for reconnect in [false, true] {
        let source = TerminalFramePipeline::default();
        let mut session = TerminalFrameSession::new("UTF-8", 1000);
        session.screen.advance(b"$ echo hi");
        let evidence = command_submission_evidence(
            &session.screen.snapshot(),
            &TerminalInputState::new(),
            b"\r",
        )
        .unwrap();
        session.screen.note_command_submission(evidence);
        source
            .insert_sessions_from_transfer(vec![("s1".into(), session)])
            .unwrap();
        let session = source.take_session_for_transfer("s1").unwrap().unwrap();
        let destination = TerminalFramePipeline::default();
        destination
            .insert_sessions_from_transfer(vec![("s1".into(), session)])
            .unwrap();
        let id = if reconnect {
            assert!(destination.rekey_session("s1", "new", "UTF-8", 1000));
            "new"
        } else {
            "s1"
        };
        destination.submit_output(id, b"\r\nhi\r\n$ ".to_vec(), "UTF-8", 1000);
        let session = destination.take_session_for_transfer(id).unwrap().unwrap();
        assert_eq!(
            session.screen.snapshot().command_blocks[0].complete,
            !reconnect
        );
    }
}

#[test]
fn reconnect_stream_reset_leaves_alternate_screen_and_keeps_history() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    for line in 0..200 {
        session
            .screen
            .advance(format!("history {line}\r\n").as_bytes());
    }
    let history = session.screen.scrollback_len();
    let primary = session.screen.all_lines();
    // tmux attach when the network dropped: alternate screen with wheel mouse
    // reporting, and the clean-exit `CSI ? 1049 l` never arrived.
    session
        .screen
        .advance(b"\x1b[?1049h\x1b[?1000;1006;1007h\x1b[?2004h");
    assert!(session.screen.alternate_screen());
    assert!(session.screen.mouse_reporting());

    session.reset_reconnect_stream("UTF-8", 1000);

    assert!(!session.screen.alternate_screen());
    assert!(!session.screen.mouse_reporting());
    // The wheel keeps scrolling local history instead of sending cursor keys.
    assert!(session.screen.alternate_scroll_payload(1).is_none());
    assert_eq!(session.screen.scrollback_len(), history);
    assert_eq!(session.screen.all_lines(), primary);

    // tmux re-attaches on the fresh stream and re-enters the alternate screen;
    // a normal detach leaves it again.
    session.screen.advance(b"\x1b[?1049h\x1b[?1000;1006;1007h");
    assert!(session.screen.alternate_screen());
    session.screen.advance(b"\x1b[?1049l");
    assert!(!session.screen.alternate_screen());
    assert_eq!(session.screen.all_lines(), primary);
}

#[test]
fn navigation_reset_does_not_let_program_output_impersonate_local_editing() {
    use nyaterm_core::terminal::input_tracker::TerminalInputState;
    use nyaterm_terminal::command_navigation::command_submission_evidence;
    let pipeline = TerminalFramePipeline::default();
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen.advance(b"$ echo hi");
    let evidence = command_submission_evidence(
        &session.screen.snapshot(),
        &TerminalInputState::new(),
        b"\r",
    )
    .unwrap();
    session.screen.note_command_submission(evidence);
    session.screen.advance(b"\r\nhi\r\n$ ");
    pipeline
        .insert_sessions_from_transfer(vec![("s1".into(), session)])
        .unwrap();
    pipeline.reset_command_navigation("s1".into());
    pipeline.submit_output("s1", b"output rather than input".to_vec(), "UTF-8", 1000);
    let session = pipeline.take_session_for_transfer("s1").unwrap().unwrap();
    assert!(!session.screen.snapshot().command_blocks[0].complete);
}

#[test]
fn frame_color_palette_reaches_existing_background_new_and_seeded_sessions() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.ensure_session("existing", "UTF-8", 100);
    pipeline.set_snapshot_priority(Vec::new());
    pipeline.set_color_palette(TerminalColorPalette {
        background: 0xffffff,
        ..TerminalColorPalette::default()
    });
    pipeline.ensure_session("new", "UTF-8", 100);
    pipeline.seed_session("seeded", "\x1b]11;?\x07", "UTF-8", 100);
    for id in ["existing", "new", "seeded", "from-output"] {
        let reply = frame_color_query_replies(&pipeline, id);
        let expected = "\x1b]11;rgb:ffff/ffff/ffff\x07";
        assert_eq!(
            reply,
            expected.repeat(if id == "seeded" { 2 } else { 1 }),
            "{id}"
        );
    }
}

#[test]
fn frame_color_palette_updates_are_ordered_with_queries() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.set_color_palette(TerminalColorPalette {
        background: 0xffffff,
        ..TerminalColorPalette::default()
    });
    pipeline.submit_output("s1", b"\x1b]11;?\x07".to_vec(), "UTF-8", 100);
    pipeline.set_color_palette(TerminalColorPalette {
        background: 0x102030,
        ..TerminalColorPalette::default()
    });
    assert_eq!(
        frame_color_query_replies(&pipeline, "s1"),
        "\x1b]11;rgb:ffff/ffff/ffff\x07\x1b]11;rgb:1010/2020/3030\x07"
    );
}

#[test]
fn transferred_and_rekeyed_sessions_use_destination_palette_without_losing_overrides() {
    let source = TerminalFramePipeline::default();
    source.seed_session("plain", "hello", "UTF-8", 100);
    source.seed_session("override", "\x1b]11;#abcdef\x07", "UTF-8", 100);
    let plain = source.take_session_for_transfer("plain").unwrap().unwrap();
    let overridden = source
        .take_session_for_transfer("override")
        .unwrap()
        .unwrap();
    let target = TerminalFramePipeline::default();
    target.set_color_palette(TerminalColorPalette {
        background: 0xfafafa,
        ..TerminalColorPalette::default()
    });
    target
        .insert_sessions_from_transfer(vec![
            ("plain".into(), plain),
            ("override".into(), overridden),
        ])
        .unwrap();
    assert_eq!(
        frame_color_query_replies(&target, "plain"),
        "\x1b]11;rgb:fafa/fafa/fafa\x07"
    );
    assert_eq!(
        frame_color_query_replies(&target, "override"),
        "\x1b]11;rgb:abab/cdcd/efef\x07"
    );
    assert!(target.rekey_session("plain", "reconnected", "UTF-8", 100));
    assert_eq!(
        frame_color_query_replies(&target, "reconnected"),
        "\x1b]11;rgb:fafa/fafa/fafa\x07"
    );
}

#[test]
fn frame_worker_wrap_preference_applies_to_created_seeded_and_transferred_sessions() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.seed_session("existing", "abc", "UTF-8", 100);
    pipeline.set_logical_line_snapshots(true);
    pipeline.ensure_session("new", "UTF-8", 100);
    pipeline.seed_session("seeded", "def", "UTF-8", 100);
    pipeline.submit_output("from-output", b"ghi".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    for id in ["existing", "new", "seeded", "from-output"] {
        let session = pipeline.take_session_for_transfer(id).unwrap().unwrap();
        let geometry = (session.screen.cols(), session.screen.rows());
        assert!(session.screen.snapshot().logical_lines.is_some(), "{id}");
        let target = TerminalFramePipeline::default();
        target
            .insert_sessions_from_transfer(vec![(id.into(), session)])
            .unwrap();
        let session = target.take_session_for_transfer(id).unwrap().unwrap();
        assert!(session.screen.snapshot().logical_lines.is_none());
        assert_eq!((session.screen.cols(), session.screen.rows()), geometry);
    }
}

fn selected_occurrence_test_key(
    query: &str,
    limit: usize,
    generation: u64,
) -> TerminalFrameSearchKey {
    TerminalFrameSearchKey {
        scope: None,
        query: query.to_string(),
        case_sensitive: true,
        regex: false,
        whole_word: false,
        limit,
        request_generation: generation,
    }
}

fn selected_occurrence_test_session(cols: u16, lines: usize, text: &str) -> TerminalFrameSession {
    let mut screen = TerminalScreen::new(cols, 24);
    screen.set_scrollback_limit(lines.saturating_mul(2).max(1000));
    let mut output = String::with_capacity(lines.saturating_mul(text.len().saturating_add(2)));
    for _ in 0..lines {
        output.push_str(text);
        output.push_str("\r\n");
    }
    screen.advance(output.as_bytes());
    let mut session = TerminalFrameSession::new("UTF-8", lines.saturating_mul(2).max(1000));
    session.screen = screen;
    session.revision = 1;
    session
}

/// A submission is handed over whole. Slicing it here would only be undone
/// by the enqueue-side merge and the worker's burst coalescing.
#[test]
fn terminal_frame_output_submission_is_a_single_command() {
    let data = vec![b'x'; TERMINAL_FRAME_OUTPUT_CHUNK_SIZE * 2 + 5];
    let command = terminal_frame_output_commands(TerminalFrameOutputSubmission {
        raw_already_captured: true,
        session_id: "s1".to_string(),
        data: data.clone(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    });

    match command {
        Some(TerminalFrameCommand::Output {
            data: submitted, ..
        }) => assert_eq!(submitted, data),
        other => panic!("submission should produce one output command, got {other:?}"),
    }
}

#[test]
fn terminal_frame_empty_output_submission_produces_no_command() {
    let command = terminal_frame_output_commands(TerminalFrameOutputSubmission {
        raw_already_captured: true,
        session_id: "s1".to_string(),
        data: Vec::new(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    });
    assert!(command.is_none());
}

#[test]
fn terminal_presentation_work_policy_is_total_and_distinguishes_visible_inactive() {
    let cases = [
        (
            TerminalPresentation::VisibleActive,
            TerminalWorkPolicy {
                parse_output: true,
                live_snapshot: true,
                surface_notify: true,
                active_decorations: true,
            },
        ),
        (
            TerminalPresentation::VisibleInactive,
            TerminalWorkPolicy {
                parse_output: true,
                live_snapshot: true,
                surface_notify: true,
                active_decorations: false,
            },
        ),
        (
            TerminalPresentation::Background,
            TerminalWorkPolicy {
                parse_output: true,
                live_snapshot: false,
                surface_notify: false,
                active_decorations: false,
            },
        ),
    ];

    for (presentation, expected) in cases {
        assert_eq!(TerminalWorkPolicy::for_presentation(presentation), expected);
    }
    assert_eq!(
        TerminalPresentation::resolve(false, true),
        TerminalPresentation::VisibleInactive
    );
    assert_eq!(
        TerminalPresentation::resolve(true, false),
        TerminalPresentation::Background
    );
}

fn output_frame_with_sizes(
    accepted_bytes: usize,
    skipped_output_bytes: usize,
) -> TerminalFrameOutputEvent {
    TerminalFrameOutputEvent {
        layout_generation: Default::default(),
        session_id: "s1".to_string(),
        visible_text: "x".to_string(),
        recording_text_bytes: 1,
        snapshot: Some(Arc::new(TerminalScreen::default().viewport_snapshot(0))),
        action_links: None,
        protocol_state: TerminalProtocolState::default(),
        effects: TerminalEffects::default(),
        command_running: false,
        accepted_bytes,
        skipped_output_bytes,
        revision: 1,
        snapshot_duration: Duration::ZERO,
        snapshot_stats: Default::default(),
        process_duration: Duration::ZERO,
    }
}

fn terminal_output_lines(count: usize) -> String {
    (0..count)
        .map(|index| format!("line {index:03}\n"))
        .collect::<String>()
}

fn screen_from_line_count(count: usize) -> TerminalScreen {
    terminal_screen_from_output(&terminal_output_lines(count))
}

fn snapshot_covers_offset(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
) -> bool {
    let viewport_rows = viewport_rows.max(1);
    let real_total_rows = snapshot.scrollback_len.saturating_add(viewport_rows);
    let snapshot_end = snapshot.total_rows.saturating_sub(snapshot.display_offset);
    let snapshot_start = snapshot_end.saturating_sub(snapshot.row_count());
    let desired_end = real_total_rows.saturating_sub(display_offset);
    let desired_start = desired_end.saturating_sub(viewport_rows);
    snapshot_start <= desired_start && desired_end <= snapshot_end
}

fn snapshot_anchor_row_for_offset(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
) -> usize {
    let viewport_rows = viewport_rows.max(1);
    let real_total_rows = snapshot.scrollback_len.saturating_add(viewport_rows);
    let snapshot_end = snapshot.total_rows.saturating_sub(snapshot.display_offset);
    let snapshot_start = snapshot_end.saturating_sub(snapshot.row_count());
    let desired_end = real_total_rows.saturating_sub(display_offset);
    let desired_start = desired_end.saturating_sub(viewport_rows);
    desired_start.saturating_sub(snapshot_start)
}

#[test]
fn terminal_frame_snapshot_event_returns_scroll_window() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen = screen_from_line_count(120);
    let offset = 20;
    let viewport_rows = session.screen.viewport_snapshot(offset).row_count();

    let event = session.snapshot_event(
        "s1".to_string(),
        offset,
        false,
        ActionLinksMatcherSettings::default(),
        false,
        TerminalFrameSnapshotPurpose::Paint,
    );

    assert_eq!(event.offset, offset);
    assert!(event.snapshot.row_count() > viewport_rows);
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset,
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset - 1,
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset + 1,
        viewport_rows
    ));
}

#[test]
fn terminal_frame_resize_snapshot_preserves_worker_content_and_geometry() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen = screen_from_line_count(120);

    session.resize(100, 30);
    let event = session.resized_live_snapshot_event("s1".to_string(), Instant::now());

    assert_eq!(event.offset, 0);
    assert_eq!(event.snapshot.cols, 100);
    assert_eq!(event.snapshot.viewport_rows, 30);
    assert!(
        event
            .snapshot
            .rows()
            .iter()
            .any(|row| row.text.contains("line 119"))
    );
    assert!(terminal_snapshot_matches_grid_geometry(
        event.snapshot.as_ref(),
        100,
        30,
    ));
}

#[test]
fn terminal_frame_snapshot_event_covers_multi_viewport_fast_scroll_runs() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen = screen_from_line_count(240);
    let offset = 80;
    let viewport_rows = session.screen.viewport_snapshot(offset).row_count();
    let fast_delta = viewport_rows.saturating_mul(2);

    let event = session.snapshot_event(
        "s1".to_string(),
        offset,
        false,
        ActionLinksMatcherSettings::default(),
        false,
        TerminalFrameSnapshotPurpose::Paint,
    );

    assert_eq!(event.offset, offset);
    assert!(
        event
            .snapshot
            .rows()
            .iter()
            .all(|row| row.cells.len() == event.snapshot.cols)
    );
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset.saturating_sub(fast_delta),
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset,
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset + fast_delta,
        viewport_rows
    ));
}

#[test]
fn terminal_priority_snapshot_event_covers_predictive_user_scroll_runs() {
    let mut session = TerminalFrameSession::new("UTF-8", 2000);
    session.screen = screen_from_line_count(900);
    let offset = 300;
    let viewport_rows = session.screen.viewport_snapshot(offset).row_count();
    let fast_delta = viewport_rows.saturating_mul(3);
    let event = session.snapshot_event(
        "s1".to_string(),
        offset,
        false,
        ActionLinksMatcherSettings::default(),
        true,
        TerminalFrameSnapshotPurpose::Paint,
    );

    assert_eq!(event.offset, offset);
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset.saturating_sub(fast_delta),
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset + fast_delta,
        viewport_rows
    ));
}

#[test]
fn terminal_live_frame_snapshot_covers_first_scrollback_step() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen = screen_from_line_count(80);
    let offset = 0;
    let viewport_rows = session.screen.viewport_snapshot(offset).row_count();
    assert!(session.screen.scrollback_len() > 0);

    let event = session.snapshot_event(
        "s1".to_string(),
        offset,
        false,
        ActionLinksMatcherSettings::default(),
        false,
        TerminalFrameSnapshotPurpose::Paint,
    );

    assert_eq!(event.offset, offset);
    assert!(event.snapshot.row_count() > viewport_rows);
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        offset,
        viewport_rows
    ));
    assert!(snapshot_covers_offset(
        event.snapshot.as_ref(),
        1,
        viewport_rows
    ));
}

#[test]
fn terminal_scroll_window_offsets_live_cursor_by_prepended_rows() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen = screen_from_line_count(80);
    let base = session.screen.viewport_snapshot(0);
    assert!(session.screen.scrollback_len() > 0);

    let event = session.snapshot_event(
        "s1".to_string(),
        0,
        false,
        ActionLinksMatcherSettings::default(),
        false,
        TerminalFrameSnapshotPurpose::Paint,
    );

    let prepended_rows = event.snapshot.row_count().saturating_sub(base.row_count());
    assert!(prepended_rows > 0);
    assert_eq!(
        event.snapshot.cursor.row,
        base.cursor.row.saturating_add(prepended_rows)
    );
    assert_eq!(
        event.snapshot.cursor.row,
        base.cursor.row.saturating_add(prepended_rows)
    );
}

#[test]
fn terminal_output_burst_helper_resets_screen_and_decoder() {
    let mut screen = TerminalScreen::default();
    let mut decoder = TerminalOutputDecoder::default();
    screen.set_encoding("GBK").unwrap();
    decoder.set_encoding("GBK").unwrap();

    // First byte of "测" in GBK, intentionally left incomplete in both
    // streaming consumers.
    screen.advance(&[0xb2]);
    assert!(decoder.decode_output_text(&[0xb2]).is_empty());

    let mut burst = vec![b'a'; TERMINAL_OUTPUT_VISIBLE_BACKLOG_CAP + 2];
    // The first retained byte is the second half of "测". It must not pair
    // with the skipped/pending first byte after protection resets state.
    burst[2] = 0xe2;

    let (feed, skipped) = protect_terminal_output_burst(&mut screen, &mut decoder, &burst);
    screen.advance(feed);
    let output = decoder.decode_output_text(feed);

    assert_eq!(skipped, 2);
    assert!(!output.contains('测'), "output={output:?}");
    let grid = screen.lines().join("");
    assert!(!grid.contains('测'), "grid={grid:?}");
}

#[test]
fn terminal_frame_output_skips_snapshot_when_low_priority() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = false;
    session.screen.advance_decoded_text("hidden-output");
    let batch = TerminalFrameOutputBatch {
        visible_text: "hidden-output".to_string(),
        accepted_bytes: 13,
        ..TerminalFrameOutputBatch::default()
    };
    let event = session.output_event_from_batch("hidden".to_string(), batch, Instant::now());
    assert!(event.snapshot.is_none());
    assert_eq!(event.visible_text, "hidden-output");
    assert!(event.revision >= 1 || event.accepted_bytes == 13);
}

#[test]
fn terminal_frame_output_includes_snapshot_when_high_priority() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = true;
    session.screen.advance_decoded_text("visible-output");
    session.revision = 3;
    let batch = TerminalFrameOutputBatch {
        visible_text: "visible-output".to_string(),
        accepted_bytes: 14,
        ..TerminalFrameOutputBatch::default()
    };
    let event = session.output_event_from_batch("visible".to_string(), batch, Instant::now());
    assert!(event.snapshot.is_some());
    let snap = event.snapshot.unwrap();
    assert!(
        snap.rows()
            .iter()
            .any(|row| row.text.contains("visible-output") || !row.text.is_empty())
    );
}

#[test]
fn terminal_frame_pipeline_background_chunks_are_deterministic_after_priority_snapshot() {
    const SESSION_ID: &str = "background-stress";
    const CHUNK_COUNT: usize = 96;
    const CHUNK_PAYLOAD_BYTES: usize = 1024;

    let pipeline = TerminalFramePipeline::default();
    pipeline.set_snapshot_priority(Vec::new());
    pipeline.flush_for_test();

    let chunks = (0..CHUNK_COUNT)
        .map(|index| {
            format!("chunk-{index:03}:{}\r\n", "x".repeat(CHUNK_PAYLOAD_BYTES)).into_bytes()
        })
        .collect::<Vec<_>>();
    assert!(chunks.iter().all(|chunk| chunk.len() < 1024 * 1024));
    let submitted_bytes = chunks.iter().map(Vec::len).sum::<usize>();
    let mut reference = TerminalScreen::default();
    reference.set_scrollback_limit(1000);
    for chunk in &chunks {
        reference.advance(chunk);
        pipeline.submit_output(SESSION_ID, chunk.clone(), "UTF-8", 1000);
    }

    pipeline.flush_for_test();
    let mut background_events = VecDeque::new();
    pipeline.drain_events_into(&mut background_events, usize::MAX);
    let mut accepted_bytes = 0usize;
    let mut background_revision = 0u64;
    let mut output_events = 0usize;
    while let Some(event) = background_events.pop_front() {
        let TerminalFrameEvent::Output(frame) = event else {
            panic!("background output phase should only emit output events");
        };
        output_events += 1;
        accepted_bytes = accepted_bytes.saturating_add(frame.accepted_bytes);
        background_revision = background_revision.max(frame.revision);
        assert_eq!(frame.session_id, SESSION_ID);
        assert!(frame.snapshot.is_none());
        assert_eq!(frame.snapshot_stats.reused_rows, 0);
        assert_eq!(frame.snapshot_stats.rebuilt_rows, 0);
        assert_eq!(frame.snapshot_stats.inspected_rows, 0);
        assert_eq!(frame.skipped_output_bytes, 0);
    }
    assert!(output_events > 0);
    assert_eq!(accepted_bytes, submitted_bytes);

    pipeline.set_snapshot_priority(vec![SESSION_ID.to_string()]);
    pipeline.request_priority_snapshot(SESSION_ID, 0, false, ActionLinksMatcherSettings::default());
    pipeline.flush_for_test();

    let mut visible_events = VecDeque::new();
    pipeline.drain_events_into(&mut visible_events, usize::MAX);
    let snapshot_event = visible_events
        .into_iter()
        .find_map(|event| match event {
            TerminalFrameEvent::Snapshot(event) => Some(event),
            TerminalFrameEvent::Output(_)
            | TerminalFrameEvent::ClearExceptInput(_)
            | TerminalFrameEvent::Search(_)
            | TerminalFrameEvent::Rekeyed { .. }
            | TerminalFrameEvent::CommandNavigation { .. }
            | TerminalFrameEvent::TriggerMatched { .. } => None,
        })
        .expect("visible priority request should emit a snapshot");
    let expected = terminal_frame_snapshot_with_scroll_window(&reference, 0, true);
    assert_eq!(snapshot_event.revision, background_revision);
    assert_eq!(snapshot_event.snapshot.cols, expected.cols);
    assert_eq!(
        snapshot_event.snapshot.viewport_rows,
        expected.viewport_rows
    );
    assert_eq!(snapshot_event.snapshot.cursor.row, expected.cursor.row);
    assert_eq!(snapshot_event.snapshot.cursor.col, expected.cursor.col);
    assert_eq!(
        snapshot_event
            .snapshot
            .rows()
            .iter()
            .map(|row| row.signature)
            .collect::<Vec<_>>(),
        expected
            .rows()
            .iter()
            .map(|row| row.signature)
            .collect::<Vec<_>>()
    );
}

#[test]
fn clear_except_input_is_ordered_between_output_frames() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output(
        "clear-session",
        b"old\r\nprompt> \x1b]133;B\x07draft".to_vec(),
        "UTF-8",
        1000,
    );
    pipeline.clear_session_except_input("clear-session");
    pipeline.submit_output("clear-session", b"!".to_vec(), "UTF-8", 1000);
    pipeline.flush_for_test();

    let mut events = VecDeque::new();
    pipeline.drain_events_into(&mut events, usize::MAX);
    let clear_index = events
        .iter()
        .position(|event| matches!(event, TerminalFrameEvent::ClearExceptInput(_)))
        .expect("clear must emit an authoritative snapshot");
    let TerminalFrameEvent::ClearExceptInput(clear) = &events[clear_index] else {
        unreachable!();
    };
    assert_eq!(clear.snapshot.scrollback_len, 0);
    let cleared_text = clear
        .snapshot
        .rows()
        .iter()
        .map(|row| row.text.as_str())
        .collect::<String>();
    assert!(cleared_text.contains("prompt> draft"));
    assert!(!cleared_text.contains("old"));
    let later = events
        .iter()
        .skip(clear_index + 1)
        .find_map(|event| match event {
            TerminalFrameEvent::Output(frame) => Some(frame),
            _ => None,
        })
        .expect("post-clear output must remain after the clear event");
    assert!(!later.visible_text.contains("old"));
    let later_text = later
        .snapshot
        .as_ref()
        .expect("live output snapshot")
        .rows()
        .iter()
        .map(|row| row.text.as_str())
        .collect::<String>();
    assert!(later_text.contains("draft!"));
    assert!(!later_text.contains("old"));
}

#[test]
fn clear_all_frames_keep_real_history_and_rebase_gutter_line_numbers() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output(
        "clear-session",
        b"old\r\n\x1b[24;1Hprompt> draft".to_vec(),
        "UTF-8",
        1000,
    );
    pipeline.clear_session_except_input("clear-session");
    pipeline.submit_output("clear-session", b"!\r\nnext".to_vec(), "UTF-8", 1000);
    pipeline.flush_for_test();
    let mut events = VecDeque::new();
    pipeline.drain_events_into(&mut events, usize::MAX);
    let clear_index = events
        .iter()
        .position(|event| matches!(event, TerminalFrameEvent::ClearExceptInput(_)))
        .unwrap();
    let TerminalFrameEvent::ClearExceptInput(clear) = &events[clear_index] else {
        unreachable!()
    };
    assert_eq!(clear.snapshot.scrollback_len, 0);
    assert_eq!(clear.snapshot.rows()[23].display_line_number, Some(1));
    let later = events
        .iter()
        .skip(clear_index + 1)
        .find_map(|event| match event {
            TerminalFrameEvent::Output(frame) => frame.snapshot.as_ref(),
            _ => None,
        })
        .unwrap();
    assert_eq!(later.scrollback_len, 0);
    assert_eq!(later.total_rows, 24);
    assert_eq!(later.rows()[22].text, "prompt> draft!");
    assert_eq!(later.rows()[22].display_line_number, Some(1));
    assert_eq!(later.rows()[23].text, "next");
    assert_eq!(later.rows()[23].display_line_number, Some(2));
}

#[test]
fn terminal_frame_output_reports_single_line_snapshot_reuse() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = true;
    session.screen.advance(b"prompt> ");
    let first = session.output_event_from_batch(
        "visible".to_string(),
        TerminalFrameOutputBatch::default(),
        Instant::now(),
    );
    let viewport_rows = first.snapshot.as_ref().unwrap().row_count();

    session.screen.advance(b"x");
    let second = session.output_event_from_batch(
        "visible".to_string(),
        TerminalFrameOutputBatch::default(),
        Instant::now(),
    );

    assert_eq!(
        second.snapshot_stats.reused_rows + second.snapshot_stats.rebuilt_rows,
        viewport_rows
    );
    assert!(second.snapshot_stats.reused_rows >= viewport_rows.saturating_sub(1));
    assert!(second.snapshot_stats.rebuilt_rows <= 1);
    drop(first);
}

#[test]
fn terminal_frame_output_live_snapshot_stays_viewport_only() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = true;
    session.screen = screen_from_line_count(80);
    let viewport_rows = session.screen.viewport_snapshot(0).row_count();
    let event = session.output_event_from_batch(
        "visible".to_string(),
        TerminalFrameOutputBatch::default(),
        Instant::now(),
    );
    let snapshot = event
        .snapshot
        .expect("visible output should include a live snapshot");

    assert_eq!(snapshot.row_count(), viewport_rows);
    assert!(snapshot_covers_offset(snapshot.as_ref(), 0, viewport_rows));
    assert!(!snapshot_covers_offset(snapshot.as_ref(), 1, viewport_rows));
}

#[test]
fn terminal_frame_output_live_snapshot_bounds_scroll_prefetch() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = true;
    session.screen = screen_from_line_count(160);
    let viewport_rows = session.screen.viewport_snapshot(0).row_count();
    let event = session.output_event_from_batch(
        "visible".to_string(),
        TerminalFrameOutputBatch::default(),
        Instant::now(),
    );
    let snapshot = event
        .snapshot
        .expect("visible output should include a live snapshot");

    assert_eq!(snapshot.row_count(), viewport_rows);
    assert!(snapshot_covers_offset(snapshot.as_ref(), 0, viewport_rows));
    assert!(!snapshot_covers_offset(snapshot.as_ref(), 1, viewport_rows));
}

#[test]
fn terminal_frame_scroll_request_keeps_normal_scroll_window() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.include_live_snapshot = true;
    session.screen = screen_from_line_count(320);
    let viewport_rows = session.screen.viewport_snapshot(0).row_count();
    let normal_offset = viewport_rows.saturating_mul(2);
    let live_snapshot = session
        .output_event_from_batch(
            "visible".to_string(),
            TerminalFrameOutputBatch::default(),
            Instant::now(),
        )
        .snapshot
        .expect("visible output should include a live snapshot");
    let snapshot = session
        .snapshot_event(
            "visible".to_string(),
            0,
            false,
            ActionLinksMatcherSettings::default(),
            false,
            TerminalFrameSnapshotPurpose::Paint,
        )
        .snapshot;

    assert!(
        snapshot.row_count()
            >= viewport_rows.saturating_add(terminal_frame_scroll_window_extra_rows(
                viewport_rows,
                false,
            ))
    );
    assert!(
        snapshot.row_count()
            < viewport_rows
                .saturating_add(terminal_frame_scroll_window_extra_rows(viewport_rows, true,))
    );
    assert!(snapshot.row_count() > live_snapshot.row_count());
    assert!(snapshot_covers_offset(
        snapshot.as_ref(),
        normal_offset,
        viewport_rows
    ));
    let anchor = snapshot_anchor_row_for_offset(snapshot.as_ref(), normal_offset, viewport_rows);
    assert_eq!(
        snapshot.line(anchor),
        session.screen.viewport_snapshot(normal_offset).line(0)
    );
}

#[test]
fn terminal_frame_set_snapshot_priority_compacts_to_latest() {
    let mut commands = VecDeque::new();
    commands.push_back(TerminalFrameCommand::SetSnapshotPriority {
        session_ids: vec!["a".to_string()],
    });
    commands.push_back(TerminalFrameCommand::Output {
        session_id: "a".to_string(),
        data: b"x".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    });
    commands.push_back(TerminalFrameCommand::SetSnapshotPriority {
        session_ids: vec!["b".to_string(), "c".to_string()],
    });
    compact_stale_terminal_frame_commands(&mut commands);
    let priorities: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            TerminalFrameCommand::SetSnapshotPriority { session_ids } => Some(session_ids.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(priorities.len(), 1);
    assert_eq!(priorities[0], vec!["b".to_string(), "c".to_string()]);
}

#[test]
fn terminal_frame_visible_text_event_keeps_only_tail_for_ui() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let input = format!(
        "{}tail",
        "x".repeat(TERMINAL_FRAME_VISIBLE_TEXT_TAIL_CAP + 1024)
    );

    let event = session.process_output(
        "s1".to_string(),
        input.into_bytes(),
        "UTF-8".to_string(),
        1000,
        &recording_pipeline.writer(),
    );

    assert!(event.visible_text.len() <= TERMINAL_FRAME_VISIBLE_TEXT_TAIL_CAP);
    assert!(event.visible_text.ends_with("tail"));
    assert_eq!(
        event.recording_text_bytes,
        TERMINAL_FRAME_VISIBLE_TEXT_TAIL_CAP + 1028
    );
    let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-frame-tail");
    let path = dir.path().join("capture.log");
    recording_pipeline
        .writer()
        .save_transcript(
            "s1".into(),
            path.to_string_lossy().into_owned(),
            false,
            false,
            1024 * 1024,
        )
        .unwrap();
    assert!(
        std::fs::read_to_string(path)
            .unwrap()
            .trim_end()
            .ends_with("tail")
    );
}

#[test]
fn terminal_frame_search_result_current_requires_matching_revision() {
    let key = TerminalFrameSearchKey {
        scope: None,
        query: "alpha".to_string(),
        case_sensitive: false,
        regex: false,
        whole_word: false,
        limit: 100,
        request_generation: 0,
    };
    let result = TerminalFrameSearchResult::new(key.clone(), 7, Ok(Vec::new()));
    let other_key = TerminalFrameSearchKey {
        query: "beta".to_string(),
        ..key.clone()
    };
    let newer_generation = TerminalFrameSearchKey {
        request_generation: 1,
        ..key.clone()
    };

    assert!(terminal_frame_search_result_is_current(&result, &key, 7));
    assert!(!terminal_frame_search_result_is_current(&result, &key, 8));
    assert!(!terminal_frame_search_result_is_current(
        &result, &other_key, 7
    ));
    assert!(!terminal_frame_search_result_is_current(
        &result,
        &newer_generation,
        7,
    ));
}

#[test]
fn terminal_frame_search_event_carries_current_session_revision() {
    let mut session = TerminalFrameSession::new("UTF-8", 1000);
    session.screen.advance_decoded_text("alpha\nbeta");
    session.revision = 3;
    let key = TerminalFrameSearchKey {
        scope: None,
        query: "alpha".to_string(),
        case_sensitive: false,
        regex: false,
        whole_word: false,
        limit: 100,
        request_generation: 0,
    };

    let event = session.search_event(
        "s1".to_string(),
        TerminalFrameSearchPurpose::Find,
        key.clone(),
    );

    assert_eq!(event.session_id, "s1");
    assert_eq!(event.result.key, key);
    assert_eq!(event.result.revision, 3);
    assert_eq!(event.result.matches.unwrap().len(), 1);
}

#[test]
fn terminal_frame_event_queue_coalesces_pure_output_to_latest() {
    let queue = TerminalFrameEventQueue::new(8);
    let mut first = output_frame_with_sizes(1, 0);
    first.revision = 1;
    first.visible_text = "a".to_string();
    let mut second = output_frame_with_sizes(2, 0);
    second.revision = 2;
    second.visible_text = "bc".to_string();

    queue.push(TerminalFrameEvent::Output(first));
    queue.push(TerminalFrameEvent::Output(second));

    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame))
            if frame.revision == 2
                && frame.visible_text == "abc"
                && frame.accepted_bytes == 3
    ));
    assert!(queue.try_recv().is_none());
}

#[test]
fn terminal_frame_event_queue_moves_only_selected_sessions() {
    let queue = TerminalFrameEventQueue::new(8);
    let mut first = output_frame_with_sizes(1, 0);
    first.session_id = "moved".into();
    let mut second = output_frame_with_sizes(1, 0);
    second.session_id = "kept".into();
    queue.push(TerminalFrameEvent::Output(first));
    queue.push(TerminalFrameEvent::Output(second));

    let moved = queue.take_sessions(&["moved".into()]);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved.front().unwrap().session_id(), "moved");
    assert_eq!(queue.try_recv().unwrap().session_id(), "kept");
    assert!(queue.try_recv().is_none());
}

#[test]
fn terminal_frame_transfer_preserves_multiple_sessions_and_returns_rejected_batch() {
    let source = TerminalFramePipeline::default();
    let target = TerminalFramePipeline::default();
    source.seed_session("first", "hello", "UTF-8", 1000);
    source.seed_session("second", "world", "UTF-8", 1000);
    let first = source.take_session_for_transfer("first").unwrap().unwrap();
    let second = source.take_session_for_transfer("second").unwrap().unwrap();

    target
        .insert_sessions_from_transfer(vec![("first".into(), first), ("second".into(), second)])
        .unwrap();
    let first = target.take_session_for_transfer("first").unwrap().unwrap();
    let second = target.take_session_for_transfer("second").unwrap().unwrap();
    assert!(
        first
            .screen
            .snapshot()
            .rows()
            .iter()
            .any(|row| row.text.contains("hello"))
    );
    assert!(
        second
            .screen
            .snapshot()
            .rows()
            .iter()
            .any(|row| row.text.contains("world"))
    );

    target.command_tx.close();
    let rejected = target
        .insert_sessions_from_transfer(vec![("first".into(), first), ("second".into(), second)])
        .unwrap_err();
    assert_eq!(rejected.len(), 2);
    assert_eq!(rejected[0].0, "first");
    assert_eq!(rejected[1].0, "second");
}

#[test]
fn terminal_frame_rekey_preserves_full_scrollback_and_search_after_new_output() {
    let pipeline = TerminalFramePipeline::default();
    let mut old = TerminalFrameSession::new("UTF-8", 4_000);
    old.screen.advance(b"FIRST-ROW\r\n");
    for _ in 0..2_200 {
        old.screen
            .advance(format!("{}\r\n", "x".repeat(72)).as_bytes());
    }
    assert!(old.screen.scrollback_len() > 2_000);
    pipeline
        .insert_sessions_from_transfer(vec![("old".into(), old)])
        .unwrap();
    pipeline.ensure_session("new", "UTF-8", 4_000);
    assert!(pipeline.rekey_session("old", "new", "UTF-8", 4_000));
    pipeline.submit_output("new", b"AFTER-RECONNECT\r\n".to_vec(), "UTF-8", 4_000);
    pipeline.submit_output("old", b"LATE-OLD-OUTPUT".to_vec(), "UTF-8", 4_000);

    let moved = pipeline.take_session_for_transfer("new").unwrap().unwrap();
    assert!(pipeline.take_session_for_transfer("old").unwrap().is_none());
    let query = TerminalSearchQuery {
        pattern: "FIRST-ROW".to_string(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        direction: TerminalSearchDirection::Forward,
        limit: 10,
    };
    assert!(!moved.screen.search_grid(&query).unwrap().is_empty());
    assert!(
        moved
            .screen
            .lines()
            .iter()
            .any(|line| line.contains("AFTER-RECONNECT"))
    );
    assert!(matches!(
        pipeline.event_queue.try_recv(),
        Some(TerminalFrameEvent::Rekeyed {
            old_id,
            new_id,
            success: true,
        }) if old_id == "old" && new_id == "new"
    ));
    assert!(matches!(
        pipeline.event_queue.try_recv(),
        Some(TerminalFrameEvent::Snapshot(frame)) if frame.session_id == "new"
    ));
    assert!(matches!(
        pipeline.event_queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame)) if frame.session_id == "new"
    ));
}

#[test]
fn terminal_frame_rekey_resets_input_protocols_and_partial_ansi_restoring_primary_screen() {
    let pipeline = TerminalFramePipeline::default();
    let mut old = TerminalFrameSession::new("UTF-8", 1_000);
    old.screen
        .advance(b"\x1b[>31u\x1b[?1049h\x1b[>31uALT\r\n\x1b[?1;1003;1004;1006;2004h\x1b=\x1b[");
    pipeline
        .insert_sessions_from_transfer(vec![("old".into(), old)])
        .unwrap();
    assert!(pipeline.rekey_session("old", "new", "UTF-8", 1_000));
    pipeline.submit_output("new", b"31mNEW\r\n".to_vec(), "UTF-8", 1_000);

    let moved = pipeline.take_session_for_transfer("new").unwrap().unwrap();
    // The drop lost the program's `CSI ? 1049 l`; the reconnect reset leaves
    // the alternate screen so the wheel scrolls local history again, and a
    // re-attached remote re-enters it with a fresh `CSI ? 1049 h`.
    assert!(!moved.screen.alternate_screen());
    assert_eq!(
        TerminalProtocolState::from_screen(&moved.screen),
        TerminalProtocolState {
            alternate_scroll: true,
            ..TerminalProtocolState::default()
        }
    );
    assert!(
        moved
            .screen
            .all_lines()
            .iter()
            .any(|line| line.contains("31mNEW"))
    );
}

#[test]
fn terminal_frame_rekey_discards_incomplete_utf8_from_old_connection() {
    let pipeline = TerminalFramePipeline::default();
    let mut old = TerminalFrameSession::new("UTF-8", 1_000);
    old.screen.advance(&[0xe4, 0xbd]);
    pipeline
        .insert_sessions_from_transfer(vec![("old".into(), old)])
        .unwrap();
    assert!(pipeline.rekey_session("old", "new", "UTF-8", 1_000));
    pipeline.submit_output("new", vec![0xa0, b'X'], "UTF-8", 1_000);

    let moved = pipeline.take_session_for_transfer("new").unwrap().unwrap();
    let lines = moved.screen.lines().join("\n");
    assert!(lines.contains('X'));
    assert!(!lines.contains('你'));
}

#[test]
fn terminal_frame_rekey_keeps_local_disconnect_and_reconnect_notices() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.ensure_session("old", "UTF-8", 1_000);
    pipeline.append_local_text("old", "\r\n[Session disconnected]\r\n");
    pipeline.append_local_text("old", "[Reconnecting]\r\n");
    assert!(pipeline.rekey_session("old", "new", "UTF-8", 1_000));

    let moved = pipeline.take_session_for_transfer("new").unwrap().unwrap();
    let live = moved.screen.lines().join("\n");
    assert!(live.contains("[Session disconnected]"));
    assert!(live.contains("[Reconnecting]"));
}

#[test]
fn terminal_frame_local_notices_stay_on_primary_when_reconnecting_from_alternate_screen() {
    let pipeline = TerminalFramePipeline::default();
    let mut old = TerminalFrameSession::new("UTF-8", 1_000);
    for line in 0..200 {
        old.screen.advance(format!("history {line}\r\n").as_bytes());
    }
    // `all_text_rows` is the exact row-by-row buffer view; unlike
    // `all_lines` its contents do not shift with the scrollback window.
    let primary: Vec<String> = old
        .screen
        .all_text_rows()
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    // The network dropped while tmux still held the alternate screen with
    // wheel mouse reporting; the clean-exit `CSI ? 1049 l` never arrived.
    old.screen
        .advance(b"\x1b[?1049h\x1b[?1000;1006;1007h\x1b[2Jtmux status line\r\ntui alt content\r\n");
    assert!(old.screen.alternate_screen());
    pipeline
        .insert_sessions_from_transfer(vec![("old".into(), old)])
        .unwrap();

    // The reconnect flow appends its local notices before rekeying the stream.
    pipeline.append_reconnect_local_text("old", "\r\n[Session disconnected]\r\n");
    pipeline.append_reconnect_local_text("old", "[Reconnecting]\r\n");
    pipeline.flush_for_test();
    let mut notice_events = VecDeque::new();
    pipeline.drain_events_into(&mut notice_events, usize::MAX);
    let last_notice_snapshot = notice_events
        .into_iter()
        .filter_map(|event| match event {
            TerminalFrameEvent::Snapshot(frame) if frame.session_id == "old" => Some(frame),
            _ => None,
        })
        .next_back()
        .expect("reconnect notice emits a live snapshot");
    assert_eq!(
        last_notice_snapshot.protocol_state,
        Some(TerminalProtocolState {
            alternate_screen: false,
            alternate_scroll: true,
            ..TerminalProtocolState::default()
        })
    );
    assert!(pipeline.rekey_session("old", "new", "UTF-8", 1_000));

    let moved = pipeline.take_session_for_transfer("new").unwrap().unwrap();
    // Notices must be visible on the primary screen, not lost with the alt grid.
    assert!(!moved.screen.alternate_screen());
    let live = moved.screen.lines().join("\n");
    assert!(live.contains("[Session disconnected]"));
    assert!(live.contains("[Reconnecting]"));
    // The whole primary history is preserved, unmodified, in front of them.
    let all: Vec<String> = moved
        .screen
        .all_text_rows()
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert_eq!(&all[..primary.len()], &primary[..]);
    // Only the notice lines were added; no TUI alt-screen contents were
    // copied into primary history.
    assert!(all[primary.len()..].iter().all(|line| line.is_empty()
        || line.contains("[Session disconnected]")
        || line.contains("[Reconnecting]")));
    assert!(
        all.iter()
            .all(|line| !line.contains("tui alt content") && !line.contains("tmux status line"))
    );
}

#[test]
fn terminal_frame_plain_append_local_text_preserves_alternate_screen() {
    let pipeline = TerminalFramePipeline::default();
    let mut session = TerminalFrameSession::new("UTF-8", 1_000);
    session.screen.advance(b"\x1b[?1049h\x1b[?1000;1006hALT");
    assert!(session.screen.alternate_screen());
    pipeline
        .insert_sessions_from_transfer(vec![("live".into(), session)])
        .unwrap();

    pipeline.append_local_text("live", "\r\nlocal note\r\n");
    pipeline.flush_for_test();

    let moved = pipeline.take_session_for_transfer("live").unwrap().unwrap();
    assert!(moved.screen.alternate_screen());
    assert!(moved.screen.mouse_reporting());
}

#[test]
fn terminal_frame_rekey_reports_missing_source_without_replacing_target() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.ensure_session("new", "UTF-8", 1_000);
    assert!(pipeline.rekey_session("missing", "new", "UTF-8", 1_000));
    let target = pipeline.take_session_for_transfer("new").unwrap();
    assert!(target.is_some());
    assert!(matches!(
        pipeline.event_queue.try_recv(),
        Some(TerminalFrameEvent::Rekeyed { success: false, .. })
    ));
}

#[test]
fn terminal_frame_event_queue_wakes_once_after_interest_is_armed() {
    let (queue, mut wake_rx) = TerminalFrameEventQueue::new_with_wake(8);

    queue.push(TerminalFrameEvent::Output(output_frame_with_sizes(1, 0)));
    assert!(wake_rx.try_recv().is_err());

    queue.arm_wake(TERMINAL_FRAME_EVENT_WAKE_OUTPUT);
    queue
        .clone()
        .push(TerminalFrameEvent::Output(output_frame_with_sizes(1, 0)));
    assert!(matches!(wake_rx.try_recv(), Ok(())));
    assert_eq!(queue.wake_count(), 1);

    queue.push(TerminalFrameEvent::Output(output_frame_with_sizes(1, 0)));
    assert!(wake_rx.try_recv().is_err());
    assert_eq!(queue.wake_count(), 1);
}

/// The mask `arm_event_wakes` installs must leave every reply kind deliverable.
///
/// Armed with the production mask, an output wake must not disarm the snapshot
/// interest -- narrowing `TERMINAL_FRAME_EVENT_WAKE_ALL` strands snapshot replies,
/// which on a live terminal is a paint that never happens.
#[test]
fn the_drain_tasks_frame_interest_mask_covers_every_reply_kind() {
    let (queue, mut wake_rx) = TerminalFrameEventQueue::new_with_wake(8);
    queue.arm_wake(TERMINAL_FRAME_EVENT_WAKE_ALL);

    queue.push(TerminalFrameEvent::Output(output_frame_with_sizes(1, 0)));
    assert!(matches!(wake_rx.try_recv(), Ok(())));
    assert!(
        wake_rx.try_recv().is_err(),
        "output should consume only its own interest"
    );

    let screen = TerminalScreen::default();
    queue.push(TerminalFrameEvent::Snapshot(TerminalFrameSnapshotEvent {
        layout_generation: Default::default(),
        session_id: "s1".to_string(),
        offset: 1,
        snapshot: Arc::new(screen.snapshot()),
        action_links: None,
        protocol_state: None,
        revision: 1,
        purpose: TerminalFrameSnapshotPurpose::Paint,
        snapshot_duration: Duration::ZERO,
        snapshot_stats: Default::default(),
        action_link_stats: Default::default(),
        process_duration: Duration::ZERO,
    }));
    assert!(
        matches!(wake_rx.try_recv(), Ok(())),
        "the snapshot interest must survive the output wake"
    );
    assert_eq!(queue.wake_count(), 2);
}

#[test]
fn terminal_frame_event_queue_keeps_snapshot_wake_armed_across_output() {
    let (queue, mut wake_rx) = TerminalFrameEventQueue::new_with_wake(8);
    queue.arm_wake(TERMINAL_FRAME_EVENT_WAKE_SNAPSHOT);

    queue.push(TerminalFrameEvent::Output(output_frame_with_sizes(1, 0)));
    assert!(wake_rx.try_recv().is_err());

    let screen = TerminalScreen::default();
    queue.push(TerminalFrameEvent::Snapshot(TerminalFrameSnapshotEvent {
        layout_generation: Default::default(),
        session_id: "s1".to_string(),
        offset: 1,
        snapshot: Arc::new(screen.snapshot()),
        action_links: None,
        protocol_state: None,
        revision: 1,
        purpose: TerminalFrameSnapshotPurpose::Paint,
        snapshot_duration: Duration::ZERO,
        snapshot_stats: Default::default(),
        action_link_stats: Default::default(),
        process_duration: Duration::ZERO,
    }));
    assert!(matches!(wake_rx.try_recv(), Ok(())));
}

#[test]
fn terminal_frame_event_queue_wakes_search_results_when_terminal_is_quiet() {
    let (queue, mut wake_rx) = TerminalFrameEventQueue::new_with_wake(8);
    queue.arm_wake(TERMINAL_FRAME_EVENT_WAKE_SEARCH);

    queue.push(TerminalFrameEvent::Search(TerminalFrameSearchEvent {
        session_id: "s1".to_string(),
        purpose: TerminalFrameSearchPurpose::SelectedOccurrence,
        result: TerminalFrameSearchResult::new(
            TerminalFrameSearchKey {
                scope: None,
                query: "term".to_string(),
                case_sensitive: true,
                regex: false,
                whole_word: false,
                limit: 8,
                request_generation: 1,
            },
            1,
            Ok(Vec::new()),
        ),
        process_duration: Duration::ZERO,
    }));

    assert!(matches!(wake_rx.try_recv(), Ok(())));
    assert_eq!(queue.wake_count(), 1);
    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Search(_))
    ));
}

#[test]
fn terminal_frame_event_queue_preserves_output_effects() {
    let queue = TerminalFrameEventQueue::new(8);
    let mut effect_frame = output_frame_with_sizes(1, 0);
    effect_frame.revision = 1;
    effect_frame.effects.bell = true;
    let mut latest = output_frame_with_sizes(2, 0);
    latest.revision = 2;

    queue.push(TerminalFrameEvent::Output(effect_frame));
    queue.push(TerminalFrameEvent::Output(latest));

    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 1 && frame.effects.bell
    ));
    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 2
    ));
    assert!(queue.try_recv().is_none());
}

#[test]
fn terminal_frame_event_queue_waits_for_room_without_reordering_critical_events() {
    let queue = TerminalFrameEventQueue::new(2);
    for (revision, reply) in [(1, b"reply-1".as_slice()), (2, b"reply-2".as_slice())] {
        let mut frame = output_frame_with_sizes(reply.len(), 0);
        frame.revision = revision;
        frame.effects.pty_write.push(reply.to_vec());
        assert_eq!(
            queue.push(TerminalFrameEvent::Output(frame)),
            TerminalFrameEventQueuePushOutcome::Enqueued
        );
    }

    let blocked_rx = queue.notify_when_next_push_blocks();
    let producer_queue = queue.clone();
    let (result_tx, result_rx) = std::sync::mpsc::channel();
    let producer = std::thread::spawn(move || {
        let mut frame = output_frame_with_sizes(7, 0);
        frame.revision = 3;
        frame.effects.pty_write.push(b"reply-3".to_vec());
        let outcome = producer_queue.push(TerminalFrameEvent::Output(frame));
        let _ = result_tx.send(outcome);
    });
    blocked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("critical producer did not block on the full queue");

    let mut drained = VecDeque::new();
    assert_eq!(queue.drain_into(&mut drained, 1), 1);
    assert!(matches!(
        drained.pop_front(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 1
    ));
    assert_eq!(
        result_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("critical producer did not wake after drain"),
        TerminalFrameEventQueuePushOutcome::Enqueued
    );
    producer.join().expect("critical producer panicked");

    for (revision, reply) in [(2, b"reply-2".as_slice()), (3, b"reply-3".as_slice())] {
        let Some(TerminalFrameEvent::Output(frame)) = queue.try_recv() else {
            panic!("critical output should remain queued");
        };
        assert_eq!(frame.revision, revision);
        assert_eq!(frame.effects.pty_write, vec![reply.to_vec()]);
    }
    assert!(queue.try_recv().is_none());
}

#[test]
fn terminal_frame_event_queue_close_releases_waiting_push_without_enqueuing() {
    let queue = TerminalFrameEventQueue::new(1);
    let mut queued = output_frame_with_sizes(1, 0);
    queued.revision = 1;
    queued.effects.bell = true;
    assert_eq!(
        queue.push(TerminalFrameEvent::Output(queued)),
        TerminalFrameEventQueuePushOutcome::Enqueued
    );

    let blocked_rx = queue.notify_when_next_push_blocks();
    let producer_queue = queue.clone();
    let (result_tx, result_rx) = std::sync::mpsc::channel();
    let producer = std::thread::spawn(move || {
        let mut rejected = output_frame_with_sizes(1, 0);
        rejected.revision = 2;
        rejected.effects.bell = true;
        let outcome = producer_queue.push(TerminalFrameEvent::Output(rejected));
        let _ = result_tx.send(outcome);
    });
    blocked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("critical producer did not block on the full queue");

    queue.close();
    assert_eq!(
        result_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("close did not wake the critical producer"),
        TerminalFrameEventQueuePushOutcome::Closed
    );
    producer.join().expect("critical producer panicked");
    assert_eq!(queue.len(), 1);
    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 1
    ));
    assert!(queue.try_recv().is_none());
}

#[test]
fn terminal_frame_pipeline_last_handle_closes_queue_despite_worker_clone() {
    let pipeline = TerminalFramePipeline::default();
    let event_queue = pipeline.event_queue.clone();
    let other_handle = pipeline.clone();

    drop(pipeline);
    assert!(!event_queue.is_closed());
    drop(other_handle);
    assert!(event_queue.is_closed());
}

#[test]
fn terminal_frame_event_queue_drains_batch_with_limit() {
    let queue = TerminalFrameEventQueue::new(8);
    let mut first = output_frame_with_sizes(1, 0);
    first.revision = 1;
    first.effects.bell = true;
    let mut second = output_frame_with_sizes(2, 0);
    second.revision = 2;
    second.effects.bell = true;
    let mut third = output_frame_with_sizes(3, 0);
    third.revision = 3;
    third.effects.bell = true;

    queue.push(TerminalFrameEvent::Output(first));
    queue.push(TerminalFrameEvent::Output(second));
    queue.push(TerminalFrameEvent::Output(third));

    let mut drained = VecDeque::new();
    assert_eq!(queue.drain_into(&mut drained, 2), 2);
    assert_eq!(drained.len(), 2);
    assert!(matches!(
        drained.pop_front(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 1
    ));
    assert!(matches!(
        drained.pop_front(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 2
    ));
    assert!(matches!(
        queue.try_recv(),
        Some(TerminalFrameEvent::Output(frame)) if frame.revision == 3
    ));
    assert_eq!(queue.len(), 0);
}

#[test]
fn terminal_frame_worker_coalesces_adjacent_matching_output() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);

    let mut pending = VecDeque::new();
    let (_, data, _, _) = coalesce_terminal_frame_output_command(
        &rx,
        &mut pending,
        "s1".to_string(),
        b"a".to_vec(),
        "UTF-8".to_string(),
        1000,
        TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT,
    );

    assert_eq!(data, b"abc");
    assert!(pending.is_empty());
}

#[test]
fn terminal_frame_worker_caps_coalesced_output_batch() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: vec![b'b'; 2],
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);

    let mut pending = VecDeque::new();
    let (_, data, _, _) = coalesce_terminal_frame_output_command(
        &rx,
        &mut pending,
        "s1".to_string(),
        vec![b'a'; TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT - 1],
        "UTF-8".to_string(),
        1000,
        TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT,
    );

    assert_eq!(data.len(), TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT - 1);
    assert!(matches!(
        next_terminal_frame_command(&rx, &mut pending),
        Some(TerminalFrameCommand::Output { data, .. }) if data == vec![b'b'; 2]
    ));
}

#[test]
fn terminal_frame_worker_does_not_coalesce_across_resize() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 100,
        rows: 30,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);

    let mut pending = VecDeque::new();
    let (_, data, _, _) = coalesce_terminal_frame_output_command(
        &rx,
        &mut pending,
        "s1".to_string(),
        b"a".to_vec(),
        "UTF-8".to_string(),
        1000,
        TERMINAL_FRAME_OUTPUT_COALESCE_BYTE_LIMIT,
    );

    assert_eq!(data, b"a");
    assert!(matches!(
        next_terminal_frame_command(&rx, &mut pending),
        Some(TerminalFrameCommand::ResizeSession { .. })
    ));
    assert!(matches!(
        next_terminal_frame_command(&rx, &mut pending),
        Some(TerminalFrameCommand::Output { .. })
    ));
}

#[test]
fn terminal_frame_worker_batches_output_burst_into_single_frame() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);

    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let mut pending = VecDeque::new();
    let mut sessions = HashMap::new();
    let event_queue = TerminalFrameEventQueue::new(8);
    process_terminal_frame_output_burst(
        &rx,
        &mut pending,
        &mut sessions,
        &recording_pipeline.writer(),
        "s1".to_string(),
        b"a".to_vec(),
        "UTF-8".to_string(),
        1000,
        |event| {
            assert_eq!(
                event_queue.push(TerminalFrameEvent::Output(event)),
                TerminalFrameEventQueuePushOutcome::Enqueued
            );
        },
    );
    let Some(TerminalFrameEvent::Output(event)) = event_queue.try_recv() else {
        panic!("worker should emit one coalesced output frame");
    };

    assert_eq!(event.visible_text, "abc");
    assert_eq!(event.recording_text_bytes, 3);
    assert_eq!(event.accepted_bytes, 3);
    assert_eq!(event.revision, 2);
    assert!(
        event
            .snapshot
            .as_ref()
            .unwrap()
            .rows()
            .iter()
            .map(|row| row.text.as_str())
            .collect::<String>()
            .contains("abc")
    );
    assert!(pending.is_empty());
    assert!(event_queue.try_recv().is_none());
}

#[test]
fn terminal_frame_worker_collects_trailing_output_before_emitting() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);
    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let mut pending = VecDeque::new();
    let mut sessions = HashMap::new();
    let mut events = Vec::new();

    process_terminal_frame_output_burst(
        &rx,
        &mut pending,
        &mut sessions,
        &recording_pipeline.writer(),
        "s1".to_string(),
        b"a".to_vec(),
        "UTF-8".to_string(),
        1000,
        |event| events.push(event),
    );

    assert_eq!(events.len(), 1);
    assert_eq!(events[0].visible_text, "abc");
    assert_eq!(events[0].revision, 2);
}

#[test]
fn terminal_frame_worker_amortizes_snapshot_across_sixteen_pty_chunks() {
    let (tx, rx) = terminal_frame_command_channel();
    for _ in 0..16 {
        assert!(tx.send(TerminalFrameCommand::Output {
            session_id: "s1".to_string(),
            data: vec![b'x'; TERMINAL_FRAME_OUTPUT_CHUNK_SIZE],
            encoding: "UTF-8".to_string(),
            scrollback_limit: 1000,
        }));
    }
    drop(tx);

    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let mut pending = VecDeque::new();
    let mut sessions = HashMap::new();
    let mut events = Vec::new();
    process_terminal_frame_output_burst(
        &rx,
        &mut pending,
        &mut sessions,
        &recording_pipeline.writer(),
        "s1".to_string(),
        vec![b'x'; TERMINAL_FRAME_OUTPUT_CHUNK_SIZE],
        "UTF-8".to_string(),
        1000,
        |event| events.push(event),
    );

    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].accepted_bytes,
        TERMINAL_FRAME_OUTPUT_BURST_BYTE_LIMIT
    );
    assert!(pending.is_empty());
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. })
            if data.len() == TERMINAL_FRAME_OUTPUT_CHUNK_SIZE
    ));
}

#[test]
fn terminal_frame_worker_batch_stops_at_resize_boundary() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 100,
        rows: 30,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    drop(tx);

    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let mut pending = VecDeque::new();
    let mut sessions = HashMap::new();
    let mut events = Vec::new();
    process_terminal_frame_output_burst(
        &rx,
        &mut pending,
        &mut sessions,
        &recording_pipeline.writer(),
        "s1".to_string(),
        b"a".to_vec(),
        "UTF-8".to_string(),
        1000,
        |event| events.push(event),
    );

    assert_eq!(events.len(), 1);
    assert_eq!(events[0].visible_text, "a");
    assert!(matches!(
        next_terminal_frame_command(&rx, &mut pending),
        Some(TerminalFrameCommand::ResizeSession { .. })
    ));
    assert!(matches!(
        next_terminal_frame_command(&rx, &mut pending),
        Some(TerminalFrameCommand::Output { .. })
    ));
}

/// The burst coalesces what has already arrived and stops there. It must
/// not block hoping for more: the sender below is still very much alive,
/// and holding finished bytes back for it would sit on the echo path.
#[test]
fn terminal_frame_output_burst_does_not_wait_for_a_live_sender() {
    let (tx, rx) = terminal_frame_command_channel();

    let recording_pipeline =
        RecordingWritePipeline::spawn(nyaterm_recording::recording::DEFAULT_MEMORY_LIMIT_BYTES);
    let mut pending = VecDeque::new();
    let mut sessions = HashMap::new();
    let mut events = Vec::new();
    process_terminal_frame_output_burst(
        &rx,
        &mut pending,
        &mut sessions,
        &recording_pipeline.writer(),
        "s1".to_string(),
        b"echo".to_vec(),
        "UTF-8".to_string(),
        1000,
        |event| events.push(event),
    );

    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].accepted_bytes, 4,
        "only the bytes already in hand should have been folded in"
    );

    // Whatever the sender produces next is the *next* burst's work.
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"later".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"later"
    ));
}

#[test]
fn terminal_frame_command_queue_merges_small_pty_reads_for_worker() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"a".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"abc"
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_caps_merged_output_at_worker_chunk_size() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: vec![b'a'; TERMINAL_FRAME_OUTPUT_CHUNK_SIZE - 1],
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. })
            if data.len() == TERMINAL_FRAME_OUTPUT_CHUNK_SIZE - 1
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"bc"
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_does_not_coalesce_across_resize() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"a".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 100,
        rows: 30,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"bc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"a"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession { .. })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"bc"
    ));
}

#[test]
fn terminal_frame_command_queue_keeps_latest_search_per_session() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::RequestSearch {
        session_id: "s1".to_string(),
        purpose: TerminalFrameSearchPurpose::Find,
        key: TerminalFrameSearchKey {
            scope: None,
            query: "old".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            limit: 100,
            request_generation: 0,
        },
    }));
    assert!(tx.send(TerminalFrameCommand::RequestSearch {
        session_id: "s1".to_string(),
        purpose: TerminalFrameSearchPurpose::SelectedOccurrence,
        key: TerminalFrameSearchKey {
            scope: None,
            query: "selected".to_string(),
            case_sensitive: true,
            regex: false,
            whole_word: false,
            limit: 2000,
            request_generation: 1,
        },
    }));
    assert!(tx.send(TerminalFrameCommand::RequestSearch {
        session_id: "s1".to_string(),
        purpose: TerminalFrameSearchPurpose::Find,
        key: TerminalFrameSearchKey {
            scope: None,
            query: "new".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            limit: 100,
            request_generation: 0,
        },
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSearch { key, purpose, .. })
            if key.query == "selected" && purpose == TerminalFrameSearchPurpose::SelectedOccurrence
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSearch { key, purpose, .. })
            if key.query == "new" && purpose == TerminalFrameSearchPurpose::Find
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_keeps_only_latest_visible_find_range() {
    let (tx, rx) = terminal_frame_command_channel();
    for (start, end) in [(0, 24), (24, 48)] {
        assert!(tx.send(TerminalFrameCommand::RequestSearch {
            session_id: "s1".to_string(),
            purpose: TerminalFrameSearchPurpose::FindVisible {
                absolute_start: start,
                absolute_end: end,
            },
            key: selected_occurrence_test_key("needle", 1000, 0),
        }));
    }
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSearch {
            purpose: TerminalFrameSearchPurpose::FindVisible {
                absolute_start: 24,
                absolute_end: 48
            },
            ..
        })
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_pressure_can_drop_a_find_request() {
    let mut commands = VecDeque::from([
        TerminalFrameCommand::RequestSearch {
            session_id: "s1".to_string(),
            purpose: TerminalFrameSearchPurpose::Find,
            key: selected_occurrence_test_key("needle", 1000, 0),
        },
        TerminalFrameCommand::Output {
            session_id: "s1".to_string(),
            data: b"one".to_vec(),
            encoding: "UTF-8".to_string(),
            scrollback_limit: 1000,
        },
        TerminalFrameCommand::Output {
            session_id: "s2".to_string(),
            data: b"two".to_vec(),
            encoding: "UTF-8".to_string(),
            scrollback_limit: 1000,
        },
    ]);
    compact_terminal_frame_command_queue(&mut commands, 2);
    assert_eq!(commands.len(), 2);
    assert!(
        commands
            .iter()
            .all(|command| matches!(command, TerminalFrameCommand::Output { .. }))
    );
}

#[test]
fn find_search_finishes_while_output_rotates_and_rechecks_the_live_tail() {
    let mut session = selected_occurrence_test_session(80, 600, "plain");
    session.screen.advance(b"needle\r\n");
    session.screen.advance("plain\r\n".repeat(700).as_bytes());
    session.screen.advance(b"needle");
    let job = FindSearchJob::new(
        "s1".into(),
        selected_occurrence_test_key("needle", 1000, 1),
        &session,
    );
    let mut jobs = VecDeque::from([job]);
    let mut sessions = HashMap::from([("s1".into(), session)]);
    for _ in 0..10 {
        let session = sessions.get_mut("s1").unwrap();
        session.screen.advance(b"\r\x1b[2Knew\r\n");
        session.revision += 1;
        if let Some(event) = process_next_find_search_chunk(&mut jobs, &sessions) {
            assert_eq!(event.result.occurrences.len(), 1);
            assert!(event.result.partial);
            return;
        }
    }
    panic!("continuous output starved find");
}

#[test]
fn dense_find_keeps_the_viewport_match_after_full_scan() {
    let session = selected_occurrence_test_session(80, 2200, "needle");
    let anchor = session.screen.total_rows() - 5;
    let job = FindSearchJob::from_anchor(
        "s1".into(),
        selected_occurrence_test_key("needle", 1000, 1),
        &session,
        anchor,
    );
    let mut jobs = VecDeque::from([job]);
    let sessions = HashMap::from([("s1".into(), session)]);
    loop {
        if let Some(event) = process_next_find_search_chunk(&mut jobs, &sessions) {
            assert!(event.result.truncated);
            let hits = event.result.matches.unwrap();
            assert!(hits.iter().any(|m| m.line_index == anchor));
            assert!(
                hits.windows(2)
                    .all(|pair| pair[0].line_index <= pair[1].line_index)
            );
            break;
        }
    }
}

#[test]
fn terminal_output_command_is_taken_between_find_search_chunks() {
    let session = selected_occurrence_test_session(80, 600, "plain");
    let mut job = FindSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("missing", 1000, 0),
        &session,
    );
    assert!(!job.process_chunk(&session).unwrap());
    let next_row = job.next_absolute_row;
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"new output".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    let command = try_next_terminal_frame_command(&rx, &mut VecDeque::new());
    assert!(matches!(command, Some(TerminalFrameCommand::Output { .. })));
    assert_eq!(job.next_absolute_row, next_row);
}

#[test]
fn selected_occurrence_search_advances_in_256_row_chunks() {
    let session = selected_occurrence_test_session(80, 600, "needle");
    let mut job = SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 1),
        &session,
    );

    assert!(!job.process_chunk(&session).unwrap());
    assert_eq!(job.next_absolute_row, SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS);
    assert!(!job.process_chunk(&session).unwrap());
    assert_eq!(
        job.next_absolute_row,
        SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS * 2
    );
    assert!(job.process_chunk(&session).unwrap());
    assert_eq!(job.next_absolute_row, job.total_rows);
}

#[test]
fn find_search_counts_logical_matches_and_reports_truncation_only_above_limit() {
    for (lines, expected_truncated) in [(1000, false), (1001, true)] {
        let session = selected_occurrence_test_session(20, lines, "needle");
        let mut jobs = VecDeque::from([FindSearchJob::new(
            "s1".to_string(),
            selected_occurrence_test_key("needle", 1000, 0),
            &session,
        )]);
        let sessions = HashMap::from([("s1".to_string(), session)]);
        let result = loop {
            if let Some(event) = process_next_find_search_chunk(&mut jobs, &sessions) {
                break event.result;
            }
        };
        assert_eq!(result.occurrences.len(), 1000);
        assert_eq!(result.truncated, expected_truncated);
    }
}

#[test]
fn find_search_consumes_a_long_wrapped_history_line_in_one_chunk() {
    let mut session = selected_occurrence_test_session(5, 3, "plain");
    session.screen = TerminalScreen::new(5, 3);
    session.screen.set_scrollback_limit(1500);
    let output = format!(
        "{}abcde12345\r\n{}",
        "x".repeat(5 * 600),
        "tail\r\n".repeat(300)
    );
    session.screen.advance(output.as_bytes());
    let mut job = FindSearchJob::new(
        "s1".into(),
        selected_occurrence_test_key("de12", 1000, 0),
        &session,
    );
    assert!(!job.process_chunk(&session).unwrap());
    assert_eq!(job.next_absolute_row, 602);
    assert_eq!(job.occurrences.len(), 1);
    assert_eq!(job.occurrences[0].segments.len(), 2);
    while !job.process_chunk(&session).unwrap() {}
    assert_eq!(job.occurrences.len(), 1);
}

#[test]
fn find_search_keeps_soft_wrapped_match_together_across_chunks() {
    let mut session = selected_occurrence_test_session(5, 260, "plain");
    session.screen = TerminalScreen::new(5, 3);
    session.screen.set_scrollback_limit(1000);
    let mut output = "plain\r\n".repeat(255);
    output.push_str("abcde12345");
    session.screen.advance(output.as_bytes());
    let mut jobs = VecDeque::from([FindSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("de12", 1000, 0),
        &session,
    )]);
    let sessions = HashMap::from([("s1".to_string(), session)]);
    let result = loop {
        if let Some(event) = process_next_find_search_chunk(&mut jobs, &sessions) {
            break event.result;
        }
    };
    assert_eq!(result.occurrences.len(), 1);
    assert_eq!(result.occurrences[0].len(), 2);
}

#[test]
fn selected_occurrence_search_deduplicates_soft_wrap_matches_across_chunks() {
    let mut session = selected_occurrence_test_session(4, 255, "x");
    session.screen.advance(b"xxaddress");
    session.revision = session.revision.saturating_add(1);
    let key = selected_occurrence_test_key("address", 2000, 2);
    let expected = session
        .screen
        .search_grid(&nyaterm_terminal::TerminalSearchQuery {
            pattern: key.query.clone(),
            regex: false,
            case_sensitive: true,
            whole_word: false,
            direction: nyaterm_terminal::TerminalSearchDirection::Forward,
            limit: key.limit,
        })
        .unwrap();
    let mut jobs = VecDeque::from([SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        key,
        &session,
    )]);
    let sessions = HashMap::from([("s1".to_string(), session)]);

    let event = loop {
        if let Some(event) = process_next_selected_occurrence_search_chunk(&mut jobs, &sessions) {
            break event;
        }
    };
    let matches = event.result.matches.unwrap();
    let actual = matches
        .iter()
        .map(|m| (m.line_index, m.start_col, m.end_col))
        .collect::<Vec<_>>();
    let expected = expected
        .iter()
        .map(|m| (m.line_index, m.start_col, m.end_col))
        .collect::<Vec<_>>();

    assert_eq!(actual, expected);
}

#[test]
fn selected_occurrence_merges_repeated_hits_and_wraps_at_multiple_chunk_edges() {
    let mut session = selected_occurrence_test_session(8, 254, "abab");
    session.screen.advance(b"abab\r\nabxxxxabbaba\r\n");
    session.screen.advance(&b"abab\r\n".repeat(520));
    for pattern in ["abba", "ab"] {
        let mut job = SelectedOccurrenceSearchJob::new(
            "s1".to_string(),
            selected_occurrence_test_key(pattern, 2000, 1),
            &session,
        );
        let expected = session.screen.search_grid(&job.query).unwrap();
        assert!(!expected.is_empty());
        while !job.process_chunk(&session).unwrap() {}
        assert!(
            job.matches
                .iter()
                .map(|m| (m.line_index, m.start_col, m.end_col))
                .eq(expected
                    .iter()
                    .map(|m| (m.line_index, m.start_col, m.end_col)))
        );
    }
}

#[test]
fn selected_occurrence_search_stops_at_match_limit() {
    let session = selected_occurrence_test_session(80, 2500, "needle");
    let mut jobs = VecDeque::from([SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 1),
        &session,
    )]);
    let sessions = HashMap::from([("s1".to_string(), session)]);

    let event = loop {
        if let Some(event) = process_next_selected_occurrence_search_chunk(&mut jobs, &sessions) {
            break event;
        }
    };

    assert_eq!(event.result.matches.unwrap().len(), 2000);
}

#[test]
fn selected_occurrence_search_cancels_for_revision_and_session_removal() {
    let mut session = selected_occurrence_test_session(80, 600, "needle");
    let revision_job = SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 1),
        &session,
    );
    session.revision = session.revision.saturating_add(1);
    let mut revision_jobs = VecDeque::from([revision_job]);
    let sessions = HashMap::from([("s1".to_string(), session)]);

    let revision_event =
        process_next_selected_occurrence_search_chunk(&mut revision_jobs, &sessions).unwrap();
    assert!(revision_event.result.matches.is_err());

    let session = selected_occurrence_test_session(80, 600, "needle");
    let mut removed_jobs = VecDeque::from([SelectedOccurrenceSearchJob::new(
        "removed".to_string(),
        selected_occurrence_test_key("needle", 2000, 2),
        &session,
    )]);
    let removed_event =
        process_next_selected_occurrence_search_chunk(&mut removed_jobs, &HashMap::new()).unwrap();
    assert!(removed_event.result.matches.is_err());
}

#[test]
fn selected_occurrence_new_generation_replaces_pending_job() {
    let session = selected_occurrence_test_session(80, 600, "needle");
    let mut jobs = VecDeque::from([SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 1),
        &session,
    )]);
    let replacement = SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 2),
        &session,
    );

    let stale = replace_selected_occurrence_search_job(&mut jobs, replacement).unwrap();

    assert_eq!(stale.result.key.request_generation, 1);
    assert!(stale.result.matches.is_err());
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].key.request_generation, 2);
}

#[test]
fn terminal_output_command_is_taken_before_next_search_chunk() {
    let session = selected_occurrence_test_session(80, 600, "needle");
    let mut job = SelectedOccurrenceSearchJob::new(
        "s1".to_string(),
        selected_occurrence_test_key("needle", 2000, 1),
        &session,
    );
    assert!(!job.process_chunk(&session).unwrap());
    let next_row = job.next_absolute_row;
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"new output".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    let command = try_next_terminal_frame_command(&rx, &mut VecDeque::new());

    assert!(matches!(command, Some(TerminalFrameCommand::Output { .. })));
    assert_eq!(job.next_absolute_row, next_row);
}

#[test]
#[ignore = "performance benchmark; run manually with --ignored --nocapture"]
fn selected_occurrence_search_large_scrollback_benchmark() {
    for lines in [5000, 100_000] {
        let session = selected_occurrence_test_session(80, lines, "unique-line");
        let mut job = SelectedOccurrenceSearchJob::new(
            "bench".to_string(),
            selected_occurrence_test_key("missing-needle", 2000, 1),
            &session,
        );
        let started = Instant::now();
        let mut max_chunk = Duration::ZERO;
        let mut chunks = 0usize;
        loop {
            let chunk_started = Instant::now();
            let done = job.process_chunk(&session).unwrap();
            max_chunk = max_chunk.max(chunk_started.elapsed());
            chunks += 1;
            if done {
                break;
            }
        }
        eprintln!(
            "selected occurrence benchmark: lines={lines} chunks={chunks} total={:?} max_chunk={max_chunk:?}",
            started.elapsed()
        );
    }
}

#[test]
#[ignore = "performance benchmark; run manually with --ignored --nocapture"]
fn find_search_large_scrollback_benchmark() {
    for lines in [5000, 100_000] {
        for (label, text, query) in [
            ("no-hit", "unique-line", "missing-needle"),
            ("dense", "needle", "needle"),
        ] {
            let session = selected_occurrence_test_session(80, lines, text);
            let mut job = FindSearchJob::new(
                "bench".to_string(),
                selected_occurrence_test_key(query, 1000, 0),
                &session,
            );
            let started = Instant::now();
            let mut max_chunk = Duration::ZERO;
            let mut max_output_wait = Duration::ZERO;
            let mut chunks = 0usize;
            let (tx, rx) = terminal_frame_command_channel();
            loop {
                assert!(tx.send(TerminalFrameCommand::Output {
                    session_id: "other".to_string(),
                    data: b"x".to_vec(),
                    encoding: "UTF-8".to_string(),
                    scrollback_limit: 1000,
                }));
                let chunk_started = Instant::now();
                let done = job.process_chunk(&session).unwrap();
                max_chunk = max_chunk.max(chunk_started.elapsed());
                assert!(matches!(
                    rx.try_recv(),
                    Some(TerminalFrameCommand::Output { .. })
                ));
                max_output_wait = max_output_wait.max(chunk_started.elapsed());
                chunks += 1;
                if done {
                    break;
                }
            }
            eprintln!(
                "find benchmark: lines={lines} case={label} chunks={chunks} total={:?} max_chunk={max_chunk:?} max_queued_output_wait={max_output_wait:?}",
                started.elapsed()
            );
        }
    }
}

#[test]
fn terminal_frame_command_queue_keeps_latest_resize_per_session() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 80,
        rows: 24,
    }));
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 120,
        rows: 40,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession {
            cols: 120,
            rows: 40,
            ..
        })
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_keeps_resize_when_output_intervenes() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 80,
        rows: 24,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"a".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 120,
        rows: 40,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession {
            cols: 80,
            rows: 24,
            ..
        })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"a"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession {
            cols: 120,
            rows: 40,
            ..
        })
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_runs_output_before_idle_snapshot() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
        source_history: None,
        session_id: "s1".to_string(),
        offset: 0,
        action_links_enabled: false,
        action_link_matchers: ActionLinksMatcherSettings::default(),
        priority: false,
        purpose: TerminalFrameSnapshotPurpose::ActionLinkEnrichment,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"echo".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"echo"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSnapshot {
            offset: 0,
            priority: false,
            ..
        })
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_caps_rebuildable_render_requests() {
    let (tx, rx) = terminal_frame_command_channel();
    for offset in 0..TERMINAL_FRAME_COMMAND_QUEUE_CAP + 32 {
        assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
            source_history: None,
            session_id: format!("s{offset}"),
            offset,
            action_links_enabled: false,
            action_link_matchers: ActionLinksMatcherSettings::default(),
            priority: false,
            purpose: TerminalFrameSnapshotPurpose::Paint,
        }));
    }

    assert_eq!(tx.len(), TERMINAL_FRAME_COMMAND_QUEUE_CAP);
    let mut drained = 0usize;
    while let Some(command) = rx.try_recv() {
        assert!(matches!(
            command,
            TerminalFrameCommand::RequestSnapshot { .. }
        ));
        drained += 1;
    }
    assert_eq!(drained, TERMINAL_FRAME_COMMAND_QUEUE_CAP);
}

#[test]
fn terminal_frame_command_queue_prioritizes_user_scroll_snapshot() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"abc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::RequestSearch {
        session_id: "s1".to_string(),
        purpose: TerminalFrameSearchPurpose::Find,
        key: TerminalFrameSearchKey {
            scope: None,
            query: "needle".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            limit: 100,
            request_generation: 0,
        },
    }));
    assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
        source_history: None,
        session_id: "s1".to_string(),
        offset: 12,
        action_links_enabled: false,
        action_link_matchers: ActionLinksMatcherSettings::default(),
        priority: true,
        purpose: TerminalFrameSnapshotPurpose::Paint,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSnapshot {
            offset: 12,
            priority: true,
            ..
        })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { .. })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSearch { .. })
    ));
}

#[test]
fn terminal_frame_command_priority_work_does_not_cross_fence() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"before".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    let (complete_tx, _complete_rx) = std::sync::mpsc::sync_channel(0);
    assert!(tx.send(TerminalFrameCommand::Fence { complete_tx }));
    assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
        source_history: None,
        session_id: "s1".to_string(),
        offset: 7,
        action_links_enabled: false,
        action_link_matchers: ActionLinksMatcherSettings::default(),
        priority: true,
        purpose: TerminalFrameSnapshotPurpose::Paint,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"before"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Fence { .. })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSnapshot {
            offset: 7,
            priority: true,
            ..
        })
    ));
}

#[test]
fn terminal_frame_rekey_keeps_old_and_new_output_on_opposite_sides() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "old".to_string(),
        data: b"before".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1_000,
    }));
    assert!(tx.send(TerminalFrameCommand::RekeySession {
        old_id: "old".to_string(),
        new_id: "new".to_string(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1_000,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "new".to_string(),
        data: b"after".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1_000,
    }));

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { session_id, .. }) if session_id == "old"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RekeySession { old_id, new_id, .. })
            if old_id == "old" && new_id == "new"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { session_id, .. }) if session_id == "new"
    ));
}

#[test]
fn terminal_frame_command_queue_keeps_latest_user_scroll_target_per_session() {
    let (tx, rx) = terminal_frame_command_channel();
    for offset in [12, 24, 48] {
        assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
            source_history: None,
            session_id: "s1".to_string(),
            offset,
            action_links_enabled: false,
            action_link_matchers: ActionLinksMatcherSettings::default(),
            priority: true,
            purpose: TerminalFrameSnapshotPurpose::Paint,
        }));
    }

    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::RequestSnapshot {
            session_id,
            offset: 48,
            priority: true,
            ..
        }) if session_id == "s1"
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_coalesces_history_recovery_to_latest_anchor() {
    let (tx, rx) = terminal_frame_command_channel();
    let mut source = TerminalScreen::new(16, 3).history_state();
    source.scrollback_len = 5000;
    for scrolled in 0..100 {
        source.scroll_count = scrolled;
        assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
            source_history: Some(source),
            session_id: "s1".into(),
            offset: 256 + scrolled as usize,
            action_links_enabled: false,
            action_link_matchers: ActionLinksMatcherSettings::default(),
            priority: false,
            purpose: TerminalFrameSnapshotPurpose::Paint,
        }));
    }
    assert_eq!(tx.len(), 1);
    assert!(
        matches!(rx.try_recv(), Some(TerminalFrameCommand::RequestSnapshot {
        source_history: Some(history), offset: 355, ..
    }) if history.scroll_count == 99)
    );
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_keeps_priority_snapshot_under_cap() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
        source_history: None,
        session_id: "active".to_string(),
        offset: 9,
        action_links_enabled: false,
        action_link_matchers: ActionLinksMatcherSettings::default(),
        priority: true,
        purpose: TerminalFrameSnapshotPurpose::Paint,
    }));
    for offset in 0..TERMINAL_FRAME_COMMAND_QUEUE_CAP + 32 {
        assert!(tx.send(TerminalFrameCommand::RequestSnapshot {
            source_history: None,
            session_id: format!("s{offset}"),
            offset,
            action_links_enabled: false,
            action_link_matchers: ActionLinksMatcherSettings::default(),
            priority: false,
            purpose: TerminalFrameSnapshotPurpose::Paint,
        }));
    }

    let mut saw_priority = false;
    while let Some(command) = rx.try_recv() {
        if matches!(
            command,
            TerminalFrameCommand::RequestSnapshot {
                session_id,
                offset: 9,
                priority: true,
                ..
            } if session_id == "active"
        ) {
            saw_priority = true;
        }
    }
    assert!(saw_priority);
}

#[test]
fn terminal_frame_command_queue_reports_queued_output_bytes() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"abc".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));
    assert!(tx.send(TerminalFrameCommand::ResizeSession {
        session_id: "s1".to_string(),
        cols: 100,
        rows: 30,
    }));
    assert!(tx.send(TerminalFrameCommand::Output {
        session_id: "s1".to_string(),
        data: b"de".to_vec(),
        encoding: "UTF-8".to_string(),
        scrollback_limit: 1000,
    }));

    assert_eq!(tx.queued_output_bytes(), 5);
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"abc"
    ));
    assert_eq!(tx.queued_output_bytes(), 2);
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession { .. })
    ));
    assert_eq!(tx.queued_output_bytes(), 2);
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"de"
    ));
    assert_eq!(tx.queued_output_bytes(), 0);
}

#[test]
fn terminal_frame_command_queue_sends_many_in_order() {
    let (tx, rx) = terminal_frame_command_channel();
    assert!(!tx.send_many(Vec::<TerminalFrameCommand>::new()));
    assert!(tx.send_many(vec![
        TerminalFrameCommand::Output {
            session_id: "s1".to_string(),
            data: b"abc".to_vec(),
            encoding: "UTF-8".to_string(),
            scrollback_limit: 1000,
        },
        TerminalFrameCommand::ResizeSession {
            session_id: "s1".to_string(),
            cols: 100,
            rows: 30,
        },
        TerminalFrameCommand::Output {
            session_id: "s1".to_string(),
            data: b"de".to_vec(),
            encoding: "UTF-8".to_string(),
            scrollback_limit: 1000,
        },
    ]));

    assert_eq!(tx.queued_output_bytes(), 5);
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"abc"
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::ResizeSession {
            cols: 100,
            rows: 30,
            ..
        })
    ));
    assert!(matches!(
        rx.try_recv(),
        Some(TerminalFrameCommand::Output { data, .. }) if data == b"de"
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn terminal_frame_command_queue_stops_after_sender_drop() {
    let (tx, rx) = terminal_frame_command_channel();
    drop(tx);

    assert!(rx.recv().is_none());
}

#[test]
fn decoded_output_is_an_ordering_barrier_and_uses_utf8_in_a_gbk_session() {
    let (tx, rx) = terminal_frame_command_channel();
    tx.send(TerminalFrameCommand::Output {
        session_id: "s1".into(),
        data: vec![0xb2],
        encoding: "GBK".into(),
        scrollback_limit: 1000,
    });
    tx.send(TerminalFrameCommand::DecodedOutput {
        session_id: "s1".into(),
        text: "😀".into(),
    });
    tx.send(TerminalFrameCommand::Output {
        session_id: "s1".into(),
        data: vec![0xe2],
        encoding: "GBK".into(),
        scrollback_limit: 1000,
    });
    assert_eq!(tx.queued_output_bytes(), 6);
    assert!(
        matches!(rx.try_recv(), Some(TerminalFrameCommand::Output { data, .. }) if data == [0xb2])
    );
    assert!(
        matches!(rx.try_recv(), Some(TerminalFrameCommand::DecodedOutput { text, .. }) if text == "😀")
    );
    assert!(
        matches!(rx.try_recv(), Some(TerminalFrameCommand::Output { data, .. }) if data == [0xe2])
    );
    assert_eq!(tx.queued_output_bytes(), 0);
    let recording = RecordingWritePipeline::spawn(1024 * 1024);
    let mut session = TerminalFrameSession::new("GBK", 1000);
    session.process_output(
        "s1".into(),
        vec![0xb2],
        "GBK".into(),
        1000,
        &recording.writer(),
    );
    let decoded = super::frame_worker::terminal_advance_decoded_result(
        &mut session.screen,
        "s1",
        "\x1b[31m😀\x1b[0m",
        &recording.writer(),
    );
    assert_eq!(decoded.visible_text, "\x1b[31m😀\x1b[0m");
    let result = session.process_output(
        "s1".into(),
        vec![0xe2],
        "GBK".into(),
        1000,
        &recording.writer(),
    );
    let text = result
        .snapshot
        .unwrap()
        .rows()
        .iter()
        .map(|row| row.text.as_str())
        .collect::<String>();
    assert!(text.contains("😀测"), "{text}");
    assert_eq!(session.screen.encoding_label(), "GBK");
}

#[test]
fn interleaved_frame_sessions_keep_their_own_output_and_recording_charsets() {
    let recording = RecordingWritePipeline::spawn(1024 * 1024);
    let mut gbk = TerminalFrameSession::new("GBK", 1000);
    let mut utf8 = TerminalFrameSession::new("UTF-8", 1000);
    gbk.process_output(
        "gbk".into(),
        vec![0xb2],
        "GBK".into(),
        1000,
        &recording.writer(),
    );
    let utf8_frame = utf8.process_output(
        "utf8".into(),
        "中文😀".as_bytes().to_vec(),
        "UTF-8".into(),
        1000,
        &recording.writer(),
    );
    let gbk_frame = gbk.process_output(
        "gbk".into(),
        vec![0xe2],
        "GBK".into(),
        1000,
        &recording.writer(),
    );
    assert_eq!(gbk_frame.visible_text, "测");
    assert_eq!(gbk_frame.recording_text_bytes, "测".len());
    assert_eq!(utf8_frame.visible_text, "中文😀");
    assert_eq!(utf8_frame.recording_text_bytes, "中文😀".len());
}

#[test]
fn synthetic_command_blocks_preserve_order_without_recording_or_output_observers() {
    use nyaterm_recording::recording::{
        ExistingFileBehavior, RecordingContext, RecordingMode, RecordingProfile,
        RecordingRotationPolicy,
    };
    use nyaterm_terminal::local_progress::{LocalProgressCommand, LocalProgressFrame};
    let directory =
        nyaterm_core::test_support::TestTempDir::new("nyaterm-synthetic-frame-recording");
    let path = directory.path().join("session.log");
    let mut recording = RecordingWritePipeline::spawn(1024 * 1024);
    let writer = recording.writer();
    writer
        .start(
            "s1".into(),
            RecordingContext {
                session_id: "s1".into(),
                session_name: "fixture".into(),
                connection_id: None,
                connection_name: None,
                group_path: None,
                protocol: "local".into(),
                host: None,
                port: None,
                username: None,
                cols: 80,
                rows: 24,
                term_type: Some("xterm-256color".into()),
                encoding: "UTF-8".into(),
                started_at: time::OffsetDateTime::now_utc(),
            },
            RecordingProfile {
                mode: RecordingMode::Transcript,
                base_path: directory.path().into(),
                path_template: "session.log".into(),
                include_timestamps: false,
                include_io_labels: false,
                include_session_metadata: false,
                rotation: RecordingRotationPolicy::Session,
                existing_file_behavior: ExistingFileBehavior::Overwrite,
                include_binary_transfer_payloads: false,
                include_input: false,
            },
            Some(path.clone()),
            1024 * 1024,
        )
        .unwrap();
    let mut pipeline = TerminalFramePipeline::spawn(writer.clone());
    pipeline.submit_output("s1", b"before\r\n".to_vec(), "UTF-8", 1000);
    let frame = LocalProgressFrame {
        title: "Local progress fixture".into(),
        amount: "1 MB".into(),
        ratio: Some(0.5),
        elapsed_secs: 1,
        speed: "1 MB/s".into(),
        status: String::new(),
    };
    pipeline.submit_local_progress(
        "s1".into(),
        LocalProgressCommand::Begin {
            id: 1,
            frame: frame.clone(),
        },
    );
    pipeline.submit_local_progress("s1".into(), LocalProgressCommand::Finish { id: 1, frame });
    pipeline.submit_synthetic_output(
        "s1".into(),
        "\x1b[35mAI synthetic fixture\x1b[0m\r\n".into(),
    );
    pipeline.submit_output("s1", b"after\r\n".to_vec(), "UTF-8", 1000);
    let text = futures::executor::block_on(pipeline.request_all_text("s1".into()))
        .unwrap()
        .unwrap();
    assert!(text.find("before").unwrap() < text.find("AI synthetic fixture").unwrap());
    assert!(text.find("before").unwrap() < text.find("Local progress fixture").unwrap());
    assert!(text.find("Local progress fixture").unwrap() < text.find("after").unwrap());
    assert!(text.find("AI synthetic fixture").unwrap() < text.find("after").unwrap());
    let mut events = VecDeque::new();
    pipeline.drain_events_into(&mut events, usize::MAX);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TerminalFrameEvent::Snapshot(_)))
    );
    for event in events {
        if let TerminalFrameEvent::Output(frame) = event {
            assert!(!frame.visible_text.contains("AI synthetic fixture"));
            assert!(!frame.visible_text.contains("Local progress fixture"));
            assert!(frame.effects.pty_write.is_empty());
        }
    }
    writer.stop("s1".into()).unwrap();
    let transcript = std::fs::read_to_string(path).unwrap();
    assert!(transcript.contains("before") && transcript.contains("after"));
    assert!(!transcript.contains("AI synthetic fixture"));
    assert!(!transcript.contains("Local progress fixture"));
    pipeline.shutdown();
    recording.shutdown();
}

#[test]
fn terminal_frame_event_queue_delivers_snapshot_reply_after_critical_pressure() {
    let queue = TerminalFrameEventQueue::new(1);
    let mut critical = output_frame_with_sizes(1, 0);
    critical.effects.bell = true;
    assert_eq!(
        queue.push(TerminalFrameEvent::Output(critical)),
        TerminalFrameEventQueuePushOutcome::Enqueued
    );

    let blocked_rx = queue.notify_when_next_push_blocks();
    let producer_queue = queue.clone();
    let (result_tx, result_rx) = std::sync::mpsc::channel();
    let producer = std::thread::spawn(move || {
        let screen = TerminalScreen::default();
        let outcome =
            producer_queue.push(TerminalFrameEvent::Snapshot(TerminalFrameSnapshotEvent {
                layout_generation: Default::default(),
                session_id: "s1".to_string(),
                offset: 0,
                snapshot: Arc::new(screen.snapshot()),
                action_links: None,
                protocol_state: None,
                revision: 1,
                purpose: TerminalFrameSnapshotPurpose::Paint,
                snapshot_duration: Duration::ZERO,
                snapshot_stats: Default::default(),
                action_link_stats: Default::default(),
                process_duration: Duration::ZERO,
            }));
        let _ = result_tx.send(outcome);
    });
    blocked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("snapshot producer did not block on the full queue");

    let mut drained = VecDeque::new();
    assert_eq!(queue.drain_into(&mut drained, 1), 1);
    assert_eq!(
        result_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("snapshot producer did not wake after drain"),
        TerminalFrameEventQueuePushOutcome::Enqueued
    );
    producer.join().expect("snapshot producer panicked");

    let Some(TerminalFrameEvent::Snapshot(reply)) = queue.try_recv() else {
        panic!("snapshot reply should arrive after pressure drains");
    };
    assert_eq!(reply.offset, 0);
}

#[test]
fn seed_applies_alternate_screen_policy_before_replaying_output() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.set_ignore_alternate_screen(true);
    pipeline.seed_session("review", "\x1b[?1049hrestored output", "UTF-8", 1000);
    pipeline.submit_output("review", b"more output".to_vec(), "UTF-8", 1000);
    pipeline.finish_pending_output().unwrap();
    let protocol = pipeline
        .take_events_for_transfer(&["review".into()])
        .into_iter()
        .find_map(|event| match event {
            TerminalFrameEvent::Output(frame) => Some(frame.protocol_state),
            _ => None,
        })
        .unwrap();
    assert!(
        !protocol.alternate_screen,
        "seed replay must honor the policy before entering alternate screen"
    );
}

#[test]
fn alternate_screen_policy_reaches_background_new_and_reconnected_sessions() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.ensure_session("existing", "UTF-8", 100);
    pipeline.set_snapshot_priority(Vec::new());
    pipeline.set_ignore_alternate_screen(true);
    pipeline.ensure_session("new", "UTF-8", 100);
    pipeline.seed_session("seeded", "\x1b[?1049hseed", "UTF-8", 100);
    pipeline.submit_output("from-output", b"\x1b[?1049hnew".to_vec(), "UTF-8", 100);
    assert!(pipeline.rekey_session("new", "reconnected", "UTF-8", 100));
    for id in ["existing", "reconnected", "seeded", "from-output"] {
        pipeline.submit_output(id, b"\x1b[?1049houtput".to_vec(), "UTF-8", 100);
        let session = pipeline.take_session_for_transfer(id).unwrap().unwrap();
        assert!(session.screen.ignores_alternate_screen(), "{id}");
        assert!(!session.screen.alternate_screen(), "{id}");
        // Destination policy must replace the source policy in both directions.
        let target = TerminalFramePipeline::default();
        target
            .insert_sessions_from_transfer(vec![(id.into(), session)])
            .unwrap();
        target.submit_output(id, b"\x1b[?1049h".to_vec(), "UTF-8", 100);
        let session = target.take_session_for_transfer(id).unwrap().unwrap();
        assert!(!session.screen.ignores_alternate_screen());
        assert!(session.screen.alternate_screen());
        pipeline
            .insert_sessions_from_transfer(vec![(id.into(), session)])
            .unwrap();
        pipeline.submit_output(id, b"\x1b[?1049l\x1b[?1049h".to_vec(), "UTF-8", 100);
        let session = pipeline.take_session_for_transfer(id).unwrap().unwrap();
        assert!(session.screen.ignores_alternate_screen());
        assert!(!session.screen.alternate_screen());
    }
}

#[test]
fn alternate_screen_policy_changes_are_ordered_with_output() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("s1", b"\x1b[?1049h\x1b[?1049$p".to_vec(), "UTF-8", 100);
    pipeline.set_ignore_alternate_screen(true);
    pipeline.submit_output(
        "s1",
        b"\x1b[?1049l\x1b[?1049h\x1b[?1049$p".to_vec(),
        "UTF-8",
        100,
    );
    pipeline.set_ignore_alternate_screen(false);
    pipeline.submit_output("s1", b"\x1b[?1049h\x1b[?1049$p".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let replies: Vec<u8> = pipeline
        .take_events_for_transfer(&["s1".into()])
        .into_iter()
        .filter_map(|event| match event {
            TerminalFrameEvent::Output(frame) => Some(frame.effects.pty_write.concat()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(replies, b"\x1b[?1049;1$y\x1b[?1049;2$y\x1b[?1049;1$y");
}

#[test]
fn mosh_frame_publishes_confirmed_text_with_separate_prediction_and_rejects_old_sequence() {
    use nyaterm_terminal::prediction::{PredictedCell, TerminalPrediction, painted_snapshot};
    use nyaterm_terminal::{CellStyle, CellText, RenderCell};
    use nyaterm_transport::mosh::MoshFrame;
    let pipeline = TerminalFramePipeline::default();
    let prediction = Arc::new(TerminalPrediction {
        cols: 20,
        rows: 3,
        cells: vec![PredictedCell {
            row: 0,
            col: 0,
            cell: RenderCell {
                text: CellText::from("X"),
                style: CellStyle::default(),
                width: 1,
                hyperlink: None,
            },
        }],
        cursor: Some((0, 1)),
    });
    pipeline.submit_mosh_frame(
        "mosh".into(),
        MoshFrame {
            sequence: 2,
            cols: 20,
            rows: 3,
            data: b"\x1b[?1049hconfirmed".to_vec(),
            prediction: prediction.clone(),
        },
        100,
    );
    pipeline.submit_mosh_frame(
        "mosh".into(),
        MoshFrame {
            sequence: 1,
            cols: 20,
            rows: 3,
            data: b"stale".to_vec(),
            prediction,
        },
        100,
    );
    pipeline.finish_pending_output().unwrap();
    let events = pipeline.take_events_for_transfer(&["mosh".into()]);
    let frames = events
        .into_iter()
        .filter_map(|event| match event {
            TerminalFrameEvent::Output(frame) => frame.snapshot,
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(frames.len(), 1);
    let snapshot = &frames[0];
    assert_eq!(snapshot.cols, 20);
    assert_eq!(snapshot.viewport_rows, 3);
    assert!(snapshot.row_data[0].text.starts_with("confirmed"));
    assert!(snapshot.prediction.is_some());
    assert!(
        painted_snapshot(snapshot.clone()).row_data[0]
            .text
            .starts_with("Xonfirmed")
    );
    let all_text = futures::executor::block_on(pipeline.request_all_text("mosh".into()))
        .unwrap()
        .unwrap();
    assert!(all_text.contains("confirmed"));
    assert!(!all_text.contains('X'));
    assert!(!all_text.contains("stale"));
}

#[test]
fn macro_observer_matches_before_visible_tail_truncation_without_a_visible_session() {
    use super::observation::{OutputCondition, OutputObservation};
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("macro", b"old ready".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut subscription =
        pipeline.observe_output("macro".into(), OutputCondition::Text("中文ready".into()));
    pipeline.finish_pending_output().unwrap();
    assert_eq!(subscription.ready.try_recv().unwrap(), Some(true));
    assert_eq!(subscription.result.try_recv().unwrap(), None);
    pipeline.submit_output("macro", "\x1b[32m中".as_bytes().to_vec(), "UTF-8", 100);
    pipeline.submit_output(
        "macro",
        format!(
            "文\x1b[0mready{}",
            "x".repeat(TERMINAL_FRAME_VISIBLE_TEXT_TAIL_CAP + 100)
        )
        .into_bytes(),
        "UTF-8",
        100,
    );
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        subscription.result.try_recv().unwrap(),
        Some(OutputObservation::Matched)
    );
}

#[test]
fn macro_observer_preserves_parser_state_when_armed_inside_an_osc_sequence() {
    use super::observation::{OutputCondition, OutputObservation};
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("macro", b"\x1b]0;".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut subscription =
        pipeline.observe_output("macro".into(), OutputCondition::Text("ready".into()));
    pipeline.submit_output("macro", b"ready\x07".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(subscription.result.try_recv().unwrap(), None);
    pipeline.submit_output("macro", b"ready".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        subscription.result.try_recv().unwrap(),
        Some(OutputObservation::Matched)
    );
}

#[test]
fn macro_command_observer_requires_ordered_genuine_start_and_finish() {
    use super::observation::{OutputCondition, OutputObservation};
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("macro", b"$ ".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut subscription = pipeline.observe_output("macro".into(), OutputCondition::Command);
    pipeline.submit_output("macro", b"\x1b]133;D;0\x07$ ".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(subscription.result.try_recv().unwrap(), None);
    pipeline.submit_output(
        "macro",
        b"\x1b]133;C\x07output\x1b]133;D;7\x07\x1b]133;C\x07".to_vec(),
        "UTF-8",
        100,
    );
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        subscription.result.try_recv().unwrap(),
        Some(OutputObservation::CommandFinished(Some(7)))
    );
}

#[test]
fn macro_observers_end_on_transfer_or_alternate_screen() {
    use super::observation::{OutputCondition, OutputObservation};
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("macro", b"initial".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut subscription =
        pipeline.observe_output("macro".into(), OutputCondition::Text("ready".into()));
    pipeline.submit_output("macro", b"\x1b[?1049hready".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        subscription.result.try_recv().unwrap(),
        Some(OutputObservation::Lost)
    );
    let mut subscription = pipeline.observe_output("macro".into(), OutputCondition::Command);
    let frame = pipeline.take_session_for_transfer("macro").unwrap();
    assert!(frame.is_some());
    assert!(subscription.result.try_recv().is_err());
}

#[test]
fn macro_interactive_reply_can_wait_for_the_already_running_command() {
    use super::observation::{OutputCondition, OutputObservation};
    let pipeline = TerminalFramePipeline::default();
    pipeline.submit_output("macro", b"\x1b]133;C\x07Password: ".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut subscription = pipeline.observe_output("macro".into(), OutputCondition::RunningCommand);
    pipeline.submit_output("macro", b"\x1b]133;D;0\x07".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        subscription.result.try_recv().unwrap(),
        Some(OutputObservation::CommandFinished(Some(0)))
    );
}

#[test]
fn output_accounting_preserves_newer_metadata_and_bounds_unicode_tail() {
    let pipeline = TerminalFramePipeline::default();
    let mut older = output_frame_with_sizes(usize::MAX, 4);
    older.recording_text_bytes = usize::MAX;
    older.visible_text = "界".repeat(6000);
    older.process_duration = Duration::from_millis(2);
    let mut newer = output_frame_with_sizes(8, 6);
    newer.layout_generation = pipeline.set_logical_line_snapshots(true);
    let generation = newer.layout_generation;
    assert_ne!(generation, older.layout_generation);
    newer.revision = 42;
    newer.snapshot = None;
    newer.effects.bell = true;
    newer.command_running = true;
    newer.visible_text = "尾".into();
    newer.process_duration = Duration::from_millis(3);
    newer.snapshot_duration = Duration::from_millis(7);
    newer.prepend_output_accounting(&older);
    assert_eq!(newer.accepted_bytes, usize::MAX);
    assert_eq!(newer.recording_text_bytes, usize::MAX);
    assert_eq!(newer.skipped_output_bytes, 10);
    assert_eq!(newer.process_duration, Duration::from_millis(5));
    assert!(newer.visible_text.len() <= 16 * 1024);
    assert!(newer.visible_text.ends_with("界尾"));
    assert_eq!(newer.layout_generation, generation);
    assert_eq!(newer.revision, 42);
    assert!(newer.snapshot.is_none());
    assert!(newer.effects.bell);
    assert!(newer.command_running);
    assert_eq!(newer.snapshot_duration, Duration::from_millis(7));
}

#[test]
fn selection_search_filters_before_visible_and_chunked_limits() {
    use nyaterm_terminal::search::TerminalSearchSelection;
    use nyaterm_terminal::selection::{TerminalBufferCellPos as Pos, TerminalSelection};
    let mut session = selected_occurrence_test_session(20, 1010, "needle");
    let mut key = selected_occurrence_test_key("needle", 1000, 0);
    key.scope = TerminalSearchSelection::capture(
        TerminalSelection::from_range(Pos::new(1003, 0), Pos::new(1006, 4)),
        session.screen.history_state(),
    );
    let visible = session
        .search_event(
            "s1".into(),
            TerminalFrameSearchPurpose::FindVisible {
                absolute_start: 1000,
                absolute_end: 1010,
            },
            key.clone(),
        )
        .result;
    let mut jobs = VecDeque::from([FindSearchJob::new("s1".into(), key, &session)]);
    let sessions = HashMap::from([("s1".to_string(), session)]);
    let full = loop {
        if let Some(event) = process_next_find_search_chunk(&mut jobs, &sessions) {
            break event.result;
        }
    };
    for result in [visible, full] {
        assert!(!result.truncated);
        assert_eq!(result.occurrences.len(), 3);
        assert_eq!(
            result
                .matches
                .unwrap()
                .iter()
                .map(|hit| hit.line_index)
                .collect::<Vec<_>>(),
            vec![1003, 1004, 1005]
        );
    }
}

#[test]
fn playback_batches_preserve_vt_state_and_only_snapshot_on_request() {
    let pipeline = TerminalFramePipeline::default();
    pipeline.ensure_session("cast", "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut events = VecDeque::new();
    pipeline.drain_events_into(&mut events, usize::MAX);
    events.clear();
    let submit = |text: &str, resize, paint| {
        futures::executor::block_on(pipeline.submit_playback_batch(
            "cast".into(),
            text.into(),
            resize,
            paint,
        ))
        .unwrap()
    };
    submit("hello\x1b[3", None, false);
    submit("1m world\x1b[0m\x1b[6n", Some((90, 26)), false);
    pipeline.drain_events_into(&mut events, usize::MAX);
    assert!(events.is_empty());
    futures::executor::block_on(pipeline.submit_playback_batch(
        "cast".into(),
        String::new(),
        None,
        true,
    ))
    .unwrap();
    pipeline.drain_events_into(&mut events, usize::MAX);
    assert_eq!(events.len(), 1);
    let TerminalFrameEvent::Snapshot(snapshot) = &events[0] else {
        panic!("expected a single paint")
    };
    assert_eq!(snapshot.snapshot.cols, 90);
    let text = futures::executor::block_on(pipeline.request_all_text("cast".into()))
        .unwrap()
        .unwrap();
    assert!(text.contains("hello world"));
    assert!(
        futures::executor::block_on(pipeline.submit_playback_batch(
            "missing".into(),
            String::new(),
            None,
            true
        ))
        .is_err()
    );
}
