use super::{
    RetainedSnapshotCache, terminal_retained_row_window_distance,
    terminal_snapshot_row_estimated_bytes,
};
use nyaterm_terminal::TerminalScreen;
use std::sync::Arc;
fn terminal_test_output_lines(count: usize) -> String {
    (0..count)
        .map(|index| format!("line {index:03}\n"))
        .collect()
}
#[test]
fn retained_row_cache_refreshes_only_changed_snapshot_rows() {
    let mut screen = TerminalScreen::default();
    screen.advance_decoded_text(&terminal_test_output_lines(80));
    let snapshot = screen.viewport_snapshot(0);
    let mut cache = RetainedSnapshotCache::default();

    assert_eq!(
        cache.remember_retained_snapshot_rows(&snapshot),
        snapshot.row_count()
    );
    assert_eq!(cache.remember_retained_snapshot_rows(&snapshot), 0);

    let mut metadata_changed = snapshot.clone();
    let rows = Arc::make_mut(&mut metadata_changed.row_data);
    Arc::make_mut(&mut rows[0]).timestamp_ms = Some(42);
    assert_eq!(cache.remember_retained_snapshot_rows(&metadata_changed), 1);
}
#[test]
fn retained_row_cache_respects_estimated_byte_budget() {
    let mut screen = TerminalScreen::default();
    screen.advance_decoded_text(&terminal_test_output_lines(80));
    let snapshot = screen.viewport_snapshot(0);
    let row_bytes = snapshot
        .row(0)
        .map(terminal_snapshot_row_estimated_bytes)
        .expect("snapshot row");
    let max_bytes = row_bytes.saturating_mul(2);
    let mut cache = RetainedSnapshotCache::default();

    cache.remember_retained_snapshot_rows_with_limits(&snapshot, usize::MAX, max_bytes);

    assert!(cache.estimated_bytes <= max_bytes);
    assert!(cache.rows.len() < snapshot.row_count());
}
#[test]
fn retained_row_window_distance_prefers_rows_outside_the_target() {
    assert_eq!(terminal_retained_row_window_distance(50, 60, 100), 10);
    assert_eq!(terminal_retained_row_window_distance(59, 60, 100), 1);
    assert_eq!(terminal_retained_row_window_distance(70, 60, 100), 0);
    assert_eq!(terminal_retained_row_window_distance(99, 60, 100), 0);
    assert_eq!(terminal_retained_row_window_distance(105, 60, 100), 6);
}
#[test]
fn retained_row_cache_follows_upward_scroll_target() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.set_scrollback_limit(400);
    screen.advance_decoded_text(&terminal_test_output_lines(400));

    let viewport_rows = 8;
    let live = screen.viewport_snapshot_with_window(0, 16, 16);
    let scrollback_len = live.scrollback_len;
    let real_total_rows = scrollback_len.saturating_add(viewport_rows);

    let mut cache = RetainedSnapshotCache::default();
    // Keep fewer rows than the total scrollback so eviction is exercised on
    // every upward step, as it is on a terminal with a long scrollback.
    let max_rows = 48;
    cache.remember_retained_snapshot_rows_with_limits(&live, max_rows, usize::MAX);

    let mut covered = 0usize;
    let mut total = 0usize;
    let mut offset = 8usize;
    while offset <= scrollback_len.min(320) {
        let snapshot = screen.viewport_snapshot_with_window(offset, 16, 16);
        cache.remember_retained_snapshot_rows_with_limits(&snapshot, max_rows, usize::MAX);
        let desired_end = real_total_rows.saturating_sub(offset);
        let desired_start = desired_end.saturating_sub(viewport_rows);
        total += 1;
        if cache.retained_rows_cover_absolute_range(desired_start, desired_end) {
            covered += 1;
        }
        offset += 16;
    }

    println!("retained upward scroll coverage: {covered}/{total}");
    assert_eq!(
        covered, total,
        "the retained row cache must keep the upward scroll target covered"
    );
}
