use super::super::requests::{
    terminal_action_links_current_for_offset, terminal_find_request_still_pending,
    terminal_frame_snapshot_request_candidates, terminal_live_scrollback_prefetch_offset,
    terminal_live_scrollback_prefetch_request_offset, terminal_scroll_enrichment_should_request,
    terminal_scroll_snapshot_ready_margin_rows,
    terminal_scroll_snapshot_request_action_links_enabled,
    terminal_scroll_snapshot_request_should_enqueue,
    terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll,
    terminal_view_has_cached_scrollback_snapshot_covering_offset,
};
use super::fixtures::{search_key, terminal_view_with_scrollback};
use crate::features::terminal::terminal_surface::terminal_snapshot_absolute_range;
use crate::models::{
    TerminalFrameActionLinks, TerminalViewState, terminal_action_link_matcher_key,
};
use nyaterm_core::ActionLinksMatcherSettings;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn terminal_frame_snapshot_requests_only_include_visible_scrolled_sessions() {
    let mut views = HashMap::new();
    let visible_scrolled = terminal_view_with_scrollback(5);
    views.insert("visible-scrolled".to_string(), visible_scrolled);

    let hidden_scrolled = terminal_view_with_scrollback(7);
    views.insert("hidden-scrolled".to_string(), hidden_scrolled);

    let visible_at_bottom = terminal_view_with_scrollback(0);
    views.insert("visible-at-bottom".to_string(), visible_at_bottom);

    assert_eq!(
        terminal_frame_snapshot_request_candidates(
            &views,
            &HashMap::new(),
            &["visible-scrolled", "visible-at-bottom"]
        ),
        vec![("visible-scrolled".to_string(), 5)]
    );
}
#[test]
fn terminal_frame_snapshot_requests_visual_display_offset_with_fractional_scroll() {
    let mut views = HashMap::new();
    views.insert("visible".to_string(), terminal_view_with_scrollback(4));
    let residuals = HashMap::from([("visible".to_string(), 0.25)]);

    assert_eq!(
        terminal_frame_snapshot_request_candidates(&views, &residuals, &["visible"]),
        vec![("visible".to_string(), 5)]
    );
}
#[test]
fn terminal_live_scrollback_prefetch_only_runs_for_viewport_only_snapshot() {
    let mut view = terminal_view_with_scrollback(0);
    view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
    let viewport_rows = view.viewport_rows_for_ui();
    assert_eq!(
        terminal_live_scrollback_prefetch_offset(&view),
        Some(viewport_rows.saturating_mul(2))
    );

    view.frame_snapshot = Some(std::sync::Arc::new(
        view.screen.viewport_snapshot_with_window(0, 32, 32),
    ));
    assert_eq!(terminal_live_scrollback_prefetch_offset(&view), None);

    view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
    view.scroll_offset = 1;
    assert_eq!(terminal_live_scrollback_prefetch_offset(&view), None);
}
#[test]
fn terminal_live_scrollback_prefetch_skips_cached_target_window() {
    let mut view = terminal_view_with_scrollback(0);
    view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
    let offset = terminal_live_scrollback_prefetch_offset(&view).expect("prefetch offset");
    view.scrollback_snapshots.insert(
        offset,
        std::sync::Arc::new(view.screen.viewport_snapshot(offset)),
    );

    assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
    assert_eq!(
        terminal_live_scrollback_prefetch_request_offset(&view),
        None
    );
}
#[test]
fn terminal_user_scroll_snapshot_cache_requires_edge_margin() {
    let mut view = terminal_view_with_scrollback(20);
    let offset = 20;
    view.scrollback_snapshots.insert(
        offset,
        std::sync::Arc::new(view.screen.viewport_snapshot(offset)),
    );

    assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
    assert!(!terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
}
#[test]
fn terminal_user_scroll_snapshot_cache_accepts_margin_window() {
    let mut view = terminal_view_with_scrollback(20);
    let offset = 20;
    let mut snapshot = view.screen.viewport_snapshot(offset);
    let viewport_rows = snapshot.row_count().max(1);
    let margin_rows = terminal_scroll_snapshot_ready_margin_rows(viewport_rows);
    snapshot.row_data = snapshot
        .rows()
        .iter()
        .cloned()
        .cycle()
        .take(viewport_rows.saturating_add(margin_rows.saturating_mul(2)))
        .collect::<Vec<_>>()
        .into();
    snapshot.total_rows = snapshot.total_rows.saturating_add(margin_rows);
    view.scrollback_snapshots
        .insert(offset, std::sync::Arc::new(snapshot));

    assert!(terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
}
#[test]
fn terminal_user_scroll_snapshot_ready_margin_matches_priority_window_scale() {
    assert_eq!(terminal_scroll_snapshot_ready_margin_rows(12), 64);
    assert_eq!(terminal_scroll_snapshot_ready_margin_rows(40), 120);
    assert_eq!(terminal_scroll_snapshot_ready_margin_rows(160), 256);
}
#[test]
fn terminal_user_scroll_snapshot_upgrades_existing_normal_pending_request() {
    let mut view = terminal_view_with_scrollback(20);
    let offset = 20;

    assert!(terminal_scroll_snapshot_request_should_enqueue(
        &mut view, offset, false
    ));
    assert!(view.pending_snapshot_offsets.contains(&offset));
    assert!(!view.priority_pending_snapshot_offsets.contains(&offset));

    assert!(terminal_scroll_snapshot_request_should_enqueue(
        &mut view, offset, true
    ));
    assert!(view.pending_snapshot_offsets.contains(&offset));
    assert!(view.priority_pending_snapshot_offsets.contains(&offset));
    assert!(!terminal_scroll_snapshot_request_should_enqueue(
        &mut view, offset, true
    ));

    let newer_offset = offset + 3;
    assert!(terminal_scroll_snapshot_request_should_enqueue(
        &mut view,
        newer_offset,
        true
    ));
    assert!(!view.pending_snapshot_offsets.contains(&offset));
    assert!(!view.priority_pending_snapshot_offsets.contains(&offset));
    assert!(view.pending_snapshot_offsets.contains(&newer_offset));
    assert!(
        view.priority_pending_snapshot_offsets
            .contains(&newer_offset)
    );
}
#[test]
fn terminal_action_links_cache_requires_current_matcher_key() {
    let matchers = ActionLinksMatcherSettings::default();
    let current_key = terminal_action_link_matcher_key(true, &matchers);
    let lightweight_key = terminal_action_link_matcher_key(false, &matchers);
    let mut links = HashMap::from([(
        3,
        TerminalFrameActionLinks {
            matcher_key: lightweight_key,
            absolute_start_row: 0,
            absolute_end_row: 0,
            row_signatures: Vec::new(),
            matches_by_line: Vec::new(),
            cell_ranges_by_line: Vec::new(),
        },
    )]);

    assert!(!terminal_action_links_current_for_offset(
        &links,
        3,
        current_key
    ));

    links.insert(
        3,
        TerminalFrameActionLinks {
            matcher_key: current_key,
            absolute_start_row: 0,
            absolute_end_row: 0,
            row_signatures: Vec::new(),
            matches_by_line: Vec::new(),
            cell_ranges_by_line: Vec::new(),
        },
    );
    assert!(terminal_action_links_current_for_offset(
        &links,
        3,
        current_key
    ));
}
#[test]
fn terminal_scroll_snapshot_action_links_only_for_priority_user_requests() {
    assert!(terminal_scroll_snapshot_request_action_links_enabled(
        true, true
    ));
    assert!(!terminal_scroll_snapshot_request_action_links_enabled(
        false, true
    ));
    assert!(!terminal_scroll_snapshot_request_action_links_enabled(
        true, false
    ));
}
#[test]
fn terminal_scroll_enrichment_requests_visible_missing_action_links_immediately() {
    let matchers = ActionLinksMatcherSettings::default();
    let matcher_key = terminal_action_link_matcher_key(true, &matchers);
    let mut view = terminal_view_with_scrollback(20);
    let snapshot = view.screen.viewport_snapshot(4);

    assert!(terminal_scroll_enrichment_should_request(
        true,
        4,
        Some(matcher_key),
        Some(&view),
        Some(&snapshot),
    ));
    let (absolute_start_row, absolute_end_row) =
        crate::features::terminal::terminal_surface::terminal_snapshot_absolute_range(&snapshot);

    view.scrollback_action_links.insert(
        98,
        TerminalFrameActionLinks {
            matcher_key,
            absolute_start_row,
            absolute_end_row: absolute_start_row + 1,
            row_signatures: snapshot
                .rows()
                .iter()
                .take(1)
                .map(|row| row.signature)
                .collect(),
            matches_by_line: vec![Vec::new()],
            cell_ranges_by_line: vec![Vec::new()],
        },
    );
    assert!(terminal_scroll_enrichment_should_request(
        true,
        4,
        Some(matcher_key),
        Some(&view),
        Some(&snapshot),
    ));

    view.scrollback_action_links.insert(
        99,
        TerminalFrameActionLinks {
            matcher_key,
            absolute_start_row,
            absolute_end_row,
            row_signatures: snapshot.rows().iter().map(|row| row.signature).collect(),
            matches_by_line: vec![Vec::new(); snapshot.row_count()],
            cell_ranges_by_line: vec![Vec::new(); snapshot.row_count()],
        },
    );
    assert!(!terminal_scroll_enrichment_should_request(
        true,
        4,
        Some(matcher_key),
        Some(&view),
        Some(&snapshot),
    ));
    assert!(!terminal_scroll_enrichment_should_request(
        false,
        4,
        Some(matcher_key),
        Some(&view),
        Some(&snapshot),
    ));
    assert!(!terminal_scroll_enrichment_should_request(
        true,
        0,
        Some(matcher_key),
        Some(&view),
        Some(&snapshot),
    ));
    assert!(!terminal_scroll_enrichment_should_request(
        true,
        4,
        None,
        Some(&view),
        Some(&snapshot),
    ));
}
#[test]
fn dropped_find_request_becomes_retryable_and_output_joins_the_pending_scan() {
    let key = search_key("needle");
    let now = Instant::now();
    assert!(terminal_find_request_still_pending(
        Some(&key),
        7,
        Some(now),
        &key,
        7,
        now
    ));
    assert!(!terminal_find_request_still_pending(
        Some(&key),
        7,
        Some(now),
        &key,
        7,
        now + Duration::from_millis(500),
    ));
    assert!(terminal_find_request_still_pending(
        Some(&key),
        7,
        Some(now),
        &key,
        8,
        now
    ));
}
#[test]
fn rotated_history_cache_cannot_suppress_a_priority_scroll_snapshot() {
    let mut view = TerminalViewState::new();
    view.screen = nyaterm_terminal::TerminalScreen::new(16, 3);
    view.screen.set_scrollback_limit(8);
    view.append_text("0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n");
    let old = Arc::new(view.screen.viewport_snapshot_with_window(3, 5, 3));
    view.append_text("11\r\n");
    // Exercise the validity check itself, even if a stale entry survived invalidation.
    view.scrollback_snapshots.insert(3, old);
    assert!(!terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, 3));
    assert!(!terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, 3));
    assert!(terminal_scroll_snapshot_request_should_enqueue(
        &mut view, 3, true
    ));
}
#[test]
fn in_place_output_cannot_suppress_scroll_requests_or_live_prefetch() {
    for exact_cache_key in [true, false] {
        let mut view = TerminalViewState::new();
        view.screen = nyaterm_terminal::TerminalScreen::new(20, 6);
        view.screen.advance(b"old\r\nold\r\n\x1b[2J\x1b[Hroot# ");
        view.frame_snapshot = Some(Arc::new(view.screen.viewport_snapshot(0)));
        let offset = terminal_live_scrollback_prefetch_request_offset(&view).unwrap();
        let cached_offset = if exact_cache_key { offset } else { 1 };
        assert!(exact_cache_key || offset != cached_offset);
        let cached = Arc::new(
            view.screen
                .viewport_snapshot_with_window(cached_offset, 64, 64),
        );
        view.scrollback_snapshots
            .insert(cached_offset, cached.clone());
        assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
        assert!(terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
        assert_eq!(
            terminal_live_scrollback_prefetch_request_offset(&view),
            None
        );

        view.screen.advance(b"ls 2\r\n");
        view.frame_snapshot = Some(Arc::new(view.screen.viewport_snapshot(0)));
        assert_eq!(cached.history, view.history_state());
        assert!(!terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
        assert!(!terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
        assert_eq!(
            terminal_live_scrollback_prefetch_request_offset(&view),
            Some(offset)
        );
        for priority in [false, true] {
            assert!(terminal_scroll_snapshot_request_should_enqueue(
                &mut view, offset, priority
            ));
            assert!(!terminal_scroll_snapshot_request_should_enqueue(
                &mut view, offset, priority
            ));
            view.pending_snapshot_offsets.clear();
            view.priority_pending_snapshot_offsets.clear();
        }

        view.scrollback_snapshots.insert(
            cached_offset,
            Arc::new(
                view.screen
                    .viewport_snapshot_with_window(cached_offset, 64, 64),
            ),
        );
        assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
        assert_eq!(
            terminal_live_scrollback_prefetch_request_offset(&view),
            None
        );
        for priority in [false, true] {
            assert!(!terminal_scroll_snapshot_request_should_enqueue(
                &mut view, offset, priority
            ));
        }
    }
}
