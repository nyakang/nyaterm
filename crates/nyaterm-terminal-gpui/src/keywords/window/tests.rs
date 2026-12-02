use super::{
    terminal_keyword_highlight_prefetch_rows, terminal_keyword_highlight_request_key,
    terminal_keyword_highlight_visible_rows,
};
use crate::geometry::terminal_snapshot_anchor_row_for_display_offset;
use crate::keywords::terminal_keyword_rules_key;
use nyaterm_core::KeywordHighlightScope;
use nyaterm_terminal::TerminalScreen;
use nyaterm_terminal::snapshot_window::terminal_snapshot_absolute_window;
use std::sync::Arc;

fn terminal_test_output_lines(count: usize) -> String {
    (0..count)
        .map(|index| format!("line {index:03}\n"))
        .collect()
}

#[test]
fn keyword_highlight_request_key_tracks_snapshot_and_rules() {
    let mut screen = TerminalScreen::default();
    screen.advance_decoded_text("alpha\nbeta\n");
    let snapshot = screen.viewport_snapshot(0);
    let rules = vec![nyaterm_core::ResolvedKeywordHighlightRule {
        id: "alpha".to_string(),
        name: "Alpha".to_string(),
        patterns: vec!["alpha".to_string()],
        color: "#ff0000".to_string(),
        background: None,
        enabled: true,
        case_sensitive: false,
        whole_word: false,
        use_regex: true,
        scope: KeywordHighlightScope::Global,
    }];
    let rules_key = terminal_keyword_rules_key(&rules);
    let rows = 0..snapshot.row_count();
    let key = terminal_keyword_highlight_request_key(&snapshot, rules_key, rows.clone());

    assert_eq!(
        key,
        terminal_keyword_highlight_request_key(&snapshot, rules_key, rows.clone())
    );
    assert_ne!(
        key,
        terminal_keyword_highlight_request_key(
            &snapshot,
            rules_key.saturating_add(1),
            rows.clone(),
        )
    );
    assert_ne!(
        key,
        terminal_keyword_highlight_request_key(&snapshot, rules_key, 1..snapshot.row_count())
    );

    let mut scrolled_snapshot = snapshot.clone();
    scrolled_snapshot.display_offset = scrolled_snapshot.display_offset.saturating_add(1);
    assert_ne!(
        key,
        terminal_keyword_highlight_request_key(&scrolled_snapshot, rules_key, rows.clone())
    );

    let mut edited_snapshot = snapshot.clone();
    let row_data = Arc::make_mut(&mut edited_snapshot.row_data);
    let row = Arc::make_mut(&mut row_data[0]);
    row.signature = row.signature.wrapping_add(1);
    assert_ne!(
        key,
        terminal_keyword_highlight_request_key(&edited_snapshot, rules_key, rows)
    );

    let visible_rows = 0..1;
    let visible_key =
        terminal_keyword_highlight_request_key(&snapshot, rules_key, visible_rows.clone());
    let mut edited_outside_visible_rows = snapshot.clone();
    let rows = Arc::make_mut(&mut edited_outside_visible_rows.row_data);
    let row = Arc::make_mut(&mut rows[1]);
    row.signature = row.signature.wrapping_add(1);
    assert_eq!(
        visible_key,
        terminal_keyword_highlight_request_key(
            &edited_outside_visible_rows,
            rules_key,
            visible_rows,
        )
    );
}

#[test]
fn keyword_highlight_request_key_tracks_wrapped_row_context() {
    let mut snapshot = TerminalScreen::new(3, 4).snapshot();
    {
        let rows = Arc::make_mut(&mut snapshot.row_data);
        Arc::make_mut(&mut rows[0]).signature = 41;
        Arc::make_mut(&mut rows[1]).signature = 42;
    }
    let rules_key = 7;
    let plain_key = terminal_keyword_highlight_request_key(&snapshot, rules_key, 1..2);

    let mut wrapped = snapshot.clone();
    {
        let rows = Arc::make_mut(&mut wrapped.row_data);
        Arc::make_mut(&mut rows[1]).wrapped = true;
    }
    let wrapped_key = terminal_keyword_highlight_request_key(&wrapped, rules_key, 1..2);
    let expanded_key = terminal_keyword_highlight_request_key(&wrapped, rules_key, 0..2);

    assert_ne!(plain_key, wrapped_key);
    assert_eq!(wrapped_key, expanded_key);
    assert_eq!(wrapped_key.row_start, 0);
    assert_eq!(wrapped_key.row_end, 2);
}

#[test]
fn keyword_highlight_request_key_tracks_osc133_without_text_changes() {
    let mut screen = TerminalScreen::new(40, 2);
    screen.advance(b"ERROR");
    let output = screen.snapshot();
    let before = terminal_keyword_highlight_request_key(&output, 7, 0..1);
    screen.advance(b"\r\x1b]133;B\x07");
    let input = screen.snapshot();
    assert_eq!(
        output.row(0).unwrap().signature,
        input.row(0).unwrap().signature
    );
    assert_eq!(
        output.row(0).unwrap().revision,
        input.row(0).unwrap().revision
    );
    assert_ne!(
        before,
        terminal_keyword_highlight_request_key(&input, 7, 0..1)
    );
    let mut shifted = input.clone();
    let rows = Arc::make_mut(&mut shifted.row_data);
    Arc::make_mut(&mut rows[0]).shell_input_columns = Some((2, 40));
    assert_ne!(
        terminal_keyword_highlight_request_key(&input, 7, 0..1),
        terminal_keyword_highlight_request_key(&shifted, 7, 0..1)
    );
}

#[test]
fn keyword_highlight_visible_rows_bound_retained_scroll_work() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance_decoded_text(&terminal_test_output_lines(240));
    let snapshot = screen.viewport_snapshot_with_window(80, 64, 64);
    let viewport_rows = snapshot.viewport_rows;
    let rows = terminal_keyword_highlight_visible_rows(
        &snapshot,
        80,
        viewport_rows,
        snapshot.scrollback_len,
    );
    let anchor = terminal_snapshot_anchor_row_for_display_offset(
        &snapshot,
        80,
        viewport_rows,
        snapshot.scrollback_len,
    );

    assert!(rows.contains(&anchor));
    assert!(rows.len() <= viewport_rows.saturating_add(2));
    assert!(snapshot.row_count() > rows.len());
    assert_ne!(
        rows,
        terminal_keyword_highlight_visible_rows(
            &snapshot,
            81,
            viewport_rows,
            snapshot.scrollback_len,
        )
    );
}

#[test]
fn keyword_highlight_window_covers_rows_revealed_by_collapsed_command_blocks() {
    // Painting walks the fold projection, so the scheduled highlight window
    // must cover exactly the source rows that remain visible after a block is
    // collapsed. Computing it from the unfolded index misses the rows pulled
    // into the viewport when a block folds inside it (#1259).
    let mut screen = TerminalScreen::new(80, 4);
    screen.set_logical_line_snapshots(true);
    for _ in 0..8 {
        screen.advance(
            b"\x1b]133;A\x07$ \x1b]133;B\x07run\r\n\x1b]133;C\x07o1\r\no2\r\no3\r\no4\r\n\x1b]133;D;0\x07",
        );
    }
    screen.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07");
    let last_block = screen.snapshot().command_blocks[7].id;
    screen.set_collapsed_commands([last_block].into());
    let snapshot = screen.viewport_snapshot_with_window(0, 24, 8);
    let projection = snapshot
        .display_rows
        .clone()
        .expect("collapsed command blocks produce a fold projection");
    let viewport_rows = snapshot.viewport_rows;
    let window = terminal_keyword_highlight_visible_rows(
        &snapshot,
        0,
        viewport_rows,
        snapshot.scrollback_len,
    );
    let (absolute_start, _) = terminal_snapshot_absolute_window(&snapshot).unwrap();
    let visible = projection.source_window(0, viewport_rows);
    let visible = visible
        .start
        .saturating_sub(absolute_start)
        .min(snapshot.row_count())
        ..visible
            .end
            .saturating_sub(absolute_start)
            .min(snapshot.row_count());
    assert!(
        window.start <= visible.start && window.end >= visible.end,
        "highlight window {window:?} must cover the folded viewport source rows {visible:?}"
    );
}

#[test]
fn keyword_highlight_prefetch_covers_two_viewports_of_local_scroll() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance_decoded_text(&terminal_test_output_lines(240));
    let snapshot = screen.viewport_snapshot_with_window(80, 64, 64);
    let viewport_rows = snapshot.viewport_rows;
    let rows = terminal_keyword_highlight_prefetch_rows(
        &snapshot,
        80,
        viewport_rows,
        snapshot.scrollback_len,
        2,
    );

    for display_offset in 80..=80usize.saturating_add(viewport_rows.saturating_mul(2)) {
        let visible_rows = terminal_keyword_highlight_visible_rows(
            &snapshot,
            display_offset,
            viewport_rows,
            snapshot.scrollback_len,
        );
        assert!(rows.start <= visible_rows.start);
        assert!(rows.end >= visible_rows.end);
    }
    assert!(rows.len() <= viewport_rows.saturating_mul(5).saturating_add(2));
    assert!(snapshot.row_count() > rows.len());
}

#[test]
fn keyword_highlight_prefetch_uses_visible_window_under_output_pressure() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance_decoded_text(&terminal_test_output_lines(240));
    let snapshot = screen.viewport_snapshot_with_window(80, 64, 64);
    let viewport_rows = snapshot.viewport_rows;

    let rows = terminal_keyword_highlight_prefetch_rows(
        &snapshot,
        80,
        viewport_rows,
        snapshot.scrollback_len,
        0,
    );
    let visible_rows = terminal_keyword_highlight_visible_rows(
        &snapshot,
        80,
        viewport_rows,
        snapshot.scrollback_len,
    );

    assert_eq!(rows, visible_rows);
    assert!(rows.len() <= viewport_rows.saturating_add(2));
}
