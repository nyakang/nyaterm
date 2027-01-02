use super::super::apply::{
    TERMINAL_FRAME_EVENT_DRAIN_BATCH, TERMINAL_FRAME_EVENT_DRAIN_WALL_BUDGET,
    TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_BATCH, TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_WALL_BUDGET,
    TerminalFrameSearchKeys, TerminalSurfaceFrameNotify, push_unique_terminal_surface_notify,
    push_unique_terminal_surface_session, terminal_apply_search_result_to_view,
    terminal_output_frame_needs_chrome_notify, terminal_output_frame_surface_notify,
    terminal_search_frame_apply_result, terminal_selected_occurrence_frame_is_current,
    terminal_window_node_visible_tab_ids,
};
use super::super::requests::{
    terminal_live_action_link_enrichment_should_enqueue,
    terminal_snapshot_frame_covers_scroll_target, terminal_snapshot_frame_matches_scroll_target,
    terminal_snapshot_priority_session_ids,
    terminal_view_has_cached_scrollback_snapshot_covering_offset,
};
use super::fixtures::{search_key, terminal_view_with_scrollback};
use crate::models::{
    TerminalFrameSearchKey, TerminalFrameSearchPurpose, TerminalFrameSearchResult,
    TerminalPresentation, TerminalViewState, TerminalWindowNode, TerminalWorkPolicy,
    WorkspaceSplitDirection, terminal_action_link_matcher_key,
};
use nyaterm_core::ActionLinksMatcherSettings;
use nyaterm_terminal::action_links::prepare_terminal_frame_action_links;
use std::sync::Arc;

#[test]
fn frame_drain_preserves_unapplied_output_in_order_when_budget_expires() {
    use super::fixtures::{output_frame, snapshot_frame};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TerminalFrameEvent;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, TestAppContext};
    use std::time::Duration;

    let dir = TestConfigDir::new("nyaterm-frame-drain-budget");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "active");
    cx.update_entity(&app, |app, cx| {
        let metadata = app.session.metadata("active").unwrap().clone();
        for id in ["first", "second"] {
            app.session.register_session_metadata(id, metadata.clone());
        }
        app.terminal.view.pending_frame_events.extend([
            output_frame("active", 1),
            output_frame("first", 2),
            output_frame("second", 3),
            snapshot_frame("active", 0),
        ]);

        app.drain_terminal_frame_events_with_budget(cx, 4, Duration::ZERO);
        let pending = &app.terminal.view.pending_frame_events;
        assert_eq!(pending.len(), 3);
        assert!(matches!(&pending[0], TerminalFrameEvent::Output(f) if f.session_id == "first"));
        assert!(matches!(&pending[1], TerminalFrameEvent::Output(f) if f.session_id == "second"));
        assert!(matches!(&pending[2], TerminalFrameEvent::Snapshot(_)));

        app.flush_terminal_frames_for_test(cx);
        assert_eq!(app.terminal.session_output("first"), Some("rev-2"));
        assert_eq!(app.terminal.session_output("second"), Some("rev-3"));
    });
}

#[test]
fn late_folded_snapshot_cannot_hide_output_after_disabling_command_rail() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose};
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext, TestAppContext};
    use nyaterm_terminal::TerminalScreen;
    use std::sync::Arc;
    use std::time::Duration;
    let dir = TestConfigDir::new("nyaterm-late-command-fold");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(
            b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
        let id = screen.snapshot().command_blocks[0].id;
        screen.set_collapsed_commands([id].into());
        let snapshot = Arc::new(screen.viewport_snapshot(0));
        assert!(snapshot.display_rows.as_ref().unwrap().has_folds());
        app.terminal
            .view
            .views
            .get_mut("s1")
            .unwrap()
            .screen
            .resize(20, 8);
        app.settings.set_terminal_command_blocks(false);
        for enabled in [false, true] {
            app.settings.set_terminal_command_blocks(enabled);
            app.apply_terminal_snapshot_frame(
                TerminalFrameSnapshotEvent {
                    layout_generation: Default::default(),
                    session_id: "s1".into(),
                    offset: 0,
                    snapshot: snapshot.clone(),
                    action_links: None,
                    protocol_state: None,
                    revision: 100,
                    purpose: TerminalFrameSnapshotPurpose::Paint,
                    snapshot_duration: Duration::ZERO,
                    snapshot_stats: Default::default(),
                    action_link_stats: Default::default(),
                    process_duration: Duration::ZERO,
                },
                cx,
            );
            let applied = app.terminal.view.views["s1"]
                .frame_snapshot
                .as_ref()
                .unwrap();
            assert!(applied.display_rows.is_none());
            assert_eq!(applied.rows(), snapshot.rows());
        }
    });
}
#[test]
fn manual_wheel_at_live_bottom_and_input_end_same_screen_navigation() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_terminal::command_navigation::CommandNavigationAction;
    let dir = TestConfigDir::new("nyaterm-navigation-reset-input-wheel");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let text =
            "\x1b]133;A\x07$ \x1b]133;B\x07echo\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07".repeat(5);
        app.terminal
            .seed_session_view("s1".into(), text.clone(), "UTF-8");
        app.terminal
            .ensure_frame_session("s1".into(), "UTF-8".into(), 10000);
        app.terminal
            .view
            .frame_pipeline
            .append_local_text("s1", text);
        for wheel in [true, false] {
            app.navigate_terminal_command(CommandNavigationAction::Previous, cx);
            app.terminal.view.frame_pipeline.flush_for_test();
            app.drain_terminal_frame_events(cx);
            let view = app.terminal.view.views.get("s1").unwrap();
            assert_eq!(view.scroll_offset, 0);
            assert!(
                view.frame_snapshot
                    .as_ref()
                    .unwrap()
                    .command_navigation_target
                    .is_some()
            );
            if wheel {
                assert!(
                    app.terminal_scroll_wheel_state_for_session(
                        "s1",
                        -20.0,
                        gpui::Point::default(),
                        gpui::Modifiers::default(),
                        cx,
                    )
                    .handled
                );
            } else {
                app.note_shell_editing_input(b"x", cx);
            }
            app.terminal.view.frame_pipeline.flush_for_test();
            app.drain_terminal_frame_events(cx);
            assert_eq!(
                app.terminal
                    .view
                    .views
                    .get("s1")
                    .unwrap()
                    .frame_snapshot
                    .as_ref()
                    .unwrap()
                    .command_navigation_target,
                None
            );
        }
    });
}
#[test]
fn late_navigation_reply_cannot_override_a_newer_manual_scroll_reset() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{
        TerminalFrameEvent, TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose,
    };
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_terminal::TerminalCore;
    use nyaterm_terminal::command_navigation::CommandNavigationAction;
    use std::sync::Arc;
    use std::time::Duration;
    let dir = TestConfigDir::new("nyaterm-late-navigation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let mut screen = TerminalCore::new(20, 3);
        for _ in 0..5 {
            screen.advance(
                b"\x1b]133;A\x07$ \x1b]133;B\x07echo\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07",
            );
        }
        let result = screen
            .navigate_command(CommandNavigationAction::Previous)
            .unwrap();
        let snapshot = Arc::new(screen.viewport_snapshot(result.display_offset));
        screen.reset_command_navigation();
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.screen.resize(20, 3);
        view.frame_snapshot = Some(Arc::new(screen.snapshot()));
        view.screen_revision = 2;
        view.scroll_offset = 4;
        let frame = TerminalFrameSnapshotEvent {
            layout_generation: Default::default(),
            session_id: "s1".into(),
            offset: result.display_offset,
            snapshot,
            action_links: None,
            protocol_state: None,
            revision: 1,
            purpose: TerminalFrameSnapshotPurpose::Paint,
            snapshot_duration: Duration::ZERO,
            snapshot_stats: Default::default(),
            action_link_stats: Default::default(),
            process_duration: Duration::ZERO,
        };
        app.apply_terminal_frame_event(
            TerminalFrameEvent::CommandNavigation {
                session_id: "s1".into(),
                result,
                frame,
            },
            cx,
        );
        let view = app.terminal.view.views.get("s1").unwrap();
        assert_eq!(view.scroll_offset, 4);
        assert_eq!(
            view.frame_snapshot
                .as_ref()
                .unwrap()
                .command_navigation_target,
            None
        );
    });
}
#[test]
fn stale_revision_history_frame_reuses_surviving_rows_but_live_frame_is_rejected() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_terminal::TerminalScreen;
    use std::sync::Arc;
    use std::time::Duration;
    let dir = TestConfigDir::new("nyaterm-stale-history-frame");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let mut screen = TerminalScreen::new(16, 3);
        screen.set_scrollback_limit(128);
        for i in 0..134 {
            screen.advance_decoded_text(&format!("line {i}\r\n"));
        }
        let old = Arc::new(screen.viewport_snapshot(40));
        let old_live = Arc::new(screen.viewport_snapshot(0));
        screen.advance(b"new\r\nnew\r\n");
        let current = Arc::new(screen.viewport_snapshot(0));
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.screen.resize(16, 3);
        view.frame_snapshot = Some(current.clone());
        view.screen_revision = 2;
        view.scroll_offset = 42;
        let event = |snapshot: Arc<nyaterm_terminal::TerminalSnapshot>, offset| {
            crate::models::TerminalFrameSnapshotEvent {
                layout_generation: Default::default(),
                session_id: "s1".into(),
                offset,
                snapshot,
                action_links: None,
                protocol_state: None,
                revision: 1,
                purpose: crate::models::TerminalFrameSnapshotPurpose::Paint,
                snapshot_duration: Duration::ZERO,
                snapshot_stats: Default::default(),
                action_link_stats: Default::default(),
                process_duration: Duration::ZERO,
            }
        };
        app.apply_terminal_snapshot_frame(event(old.clone(), 40), cx);
        let view = app.terminal.view.views.get("s1").unwrap();
        let retained = &view.scrollback_snapshots[&42];
        assert_eq!(retained.history, current.history);
        assert!(Arc::ptr_eq(&retained.row_data, &old.row_data));
        app.apply_terminal_snapshot_frame(event(old_live, 0), cx);
        assert!(Arc::ptr_eq(
            app.terminal.view.views["s1"]
                .frame_snapshot
                .as_ref()
                .unwrap(),
            &current
        ));
    });
}
#[test]
fn terminal_snapshot_frame_matches_fractional_visual_scroll_target() {
    assert!(terminal_snapshot_frame_matches_scroll_target(0, 0, 0.0, 10));
    assert!(!terminal_snapshot_frame_matches_scroll_target(
        0, 1, 0.0, 10
    ));
    assert!(terminal_snapshot_frame_matches_scroll_target(
        5, 4, 0.25, 10
    ));
    assert!(!terminal_snapshot_frame_matches_scroll_target(
        4, 4, 0.25, 10
    ));
}
#[test]
fn terminal_snapshot_frame_covers_nearby_scroll_target() {
    let view = terminal_view_with_scrollback(6);
    let mut snapshot = view.screen.viewport_snapshot(6);
    let viewport_rows = snapshot.row_count().max(1);
    snapshot.row_data = snapshot
        .rows()
        .iter()
        .cloned()
        .cycle()
        .take(snapshot.row_count().saturating_add(viewport_rows))
        .collect::<Vec<_>>()
        .into();

    assert!(terminal_snapshot_frame_covers_scroll_target(
        6,
        &snapshot,
        7,
        0.0,
        view.scrollback_len_for_ui(),
        viewport_rows,
    ));
    assert!(!terminal_snapshot_frame_matches_scroll_target(
        6,
        7,
        0.0,
        view.scrollback_len_for_ui(),
    ));
}
#[test]
fn terminal_cached_snapshot_coverage_prevents_duplicate_scroll_request() {
    let mut view = terminal_view_with_scrollback(0);
    let cached_key = 4;
    let covered_offset = 6;
    view.scrollback_snapshots.insert(
        cached_key,
        std::sync::Arc::new(view.screen.viewport_snapshot(covered_offset)),
    );

    assert!(!view.scrollback_snapshots.contains_key(&covered_offset));
    assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, covered_offset));
}
#[test]
fn terminal_live_action_link_enrichment_deduplicates_and_skips_current_links() {
    let mut view = terminal_view_with_scrollback(0);
    let snapshot = view.screen.viewport_snapshot(0);
    let matchers = ActionLinksMatcherSettings::default();
    let matcher_key = terminal_action_link_matcher_key(true, &matchers);

    assert!(terminal_live_action_link_enrichment_should_enqueue(
        &mut view,
        &snapshot,
        matcher_key,
    ));
    assert!(!terminal_live_action_link_enrichment_should_enqueue(
        &mut view,
        &snapshot,
        matcher_key,
    ));

    view.pending_snapshot_offsets.clear();
    view.frame_action_links = prepare_terminal_frame_action_links(&snapshot, true, &matchers);
    assert!(!terminal_live_action_link_enrichment_should_enqueue(
        &mut view,
        &snapshot,
        matcher_key,
    ));
    assert!(!view.pending_snapshot_offsets.contains(&0));
}
#[test]
fn terminal_surface_notify_sessions_are_unique_per_drain() {
    let mut sessions = Vec::new();

    push_unique_terminal_surface_session(&mut sessions, "a".to_string());
    push_unique_terminal_surface_session(&mut sessions, "a".to_string());
    push_unique_terminal_surface_session(&mut sessions, "b".to_string());

    assert_eq!(sessions, vec!["a".to_string(), "b".to_string()]);
}
#[test]
fn terminal_surface_notify_prefers_full_paint_over_scroll_only() {
    let mut full_sessions = Vec::new();
    let mut scroll_sessions = Vec::new();

    push_unique_terminal_surface_notify(
        &mut full_sessions,
        &mut scroll_sessions,
        TerminalSurfaceFrameNotify::ScrollPositionOnly("a".to_string()),
    );
    push_unique_terminal_surface_notify(
        &mut full_sessions,
        &mut scroll_sessions,
        TerminalSurfaceFrameNotify::Full("a".to_string()),
    );
    push_unique_terminal_surface_notify(
        &mut full_sessions,
        &mut scroll_sessions,
        TerminalSurfaceFrameNotify::ScrollPositionOnly("a".to_string()),
    );
    push_unique_terminal_surface_notify(
        &mut full_sessions,
        &mut scroll_sessions,
        TerminalSurfaceFrameNotify::ScrollPositionOnly("b".to_string()),
    );

    assert_eq!(full_sessions, vec!["a".to_string()]);
    assert_eq!(scroll_sessions, vec!["b".to_string()]);
}
#[test]
fn terminal_frame_input_wake_budget_prioritizes_ui_latency() {
    const {
        assert!(TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_BATCH < TERMINAL_FRAME_EVENT_DRAIN_BATCH);
    }
    assert!(
        TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_WALL_BUDGET < TERMINAL_FRAME_EVENT_DRAIN_WALL_BUDGET
    );
}
#[test]
fn terminal_output_frame_notify_tracks_visible_unread_or_effects() {
    assert!(!terminal_output_frame_needs_chrome_notify(false, false));
    assert!(!terminal_output_frame_needs_chrome_notify(false, false));
    assert!(terminal_output_frame_needs_chrome_notify(true, false));
    assert!(terminal_output_frame_needs_chrome_notify(false, true));
    assert_eq!(
        terminal_output_frame_surface_notify(TerminalPresentation::VisibleActive, 0, 8),
        Some(TerminalSurfaceFrameNotify::Full(String::new()))
    );
    assert_eq!(
        terminal_output_frame_surface_notify(TerminalPresentation::VisibleInactive, 5, 8),
        Some(TerminalSurfaceFrameNotify::ScrollPositionOnly(String::new()))
    );
    assert_eq!(
        terminal_output_frame_surface_notify(TerminalPresentation::Background, 0, 8),
        None
    );
    assert_eq!(
        terminal_output_frame_surface_notify(TerminalPresentation::VisibleActive, 0, 0),
        None
    );
}
#[test]
fn terminal_search_frame_notify_targets_active_visible_buffer_query() {
    let key = search_key("needle");

    let result = terminal_search_frame_apply_result(
        "active".to_string(),
        true,
        true,
        Some("active"),
        true,
        TerminalFrameSearchKeys {
            current: Some(&key),
            result: &key,
        },
    );

    assert!(result.chrome_dirty);
    assert_eq!(
        result.surface_notify,
        Some(TerminalSurfaceFrameNotify::Full("active".to_string()))
    );
}
#[test]
fn terminal_search_frame_notify_ignores_non_visible_or_stale_queries() {
    let key = search_key("needle");
    let other = search_key("other");

    for result in [
        terminal_search_frame_apply_result(
            "active".to_string(),
            false,
            true,
            Some("active"),
            true,
            TerminalFrameSearchKeys {
                current: Some(&key),
                result: &key,
            },
        ),
        terminal_search_frame_apply_result(
            "active".to_string(),
            true,
            false,
            Some("active"),
            true,
            TerminalFrameSearchKeys {
                current: Some(&key),
                result: &key,
            },
        ),
        terminal_search_frame_apply_result(
            "background".to_string(),
            true,
            true,
            Some("active"),
            true,
            TerminalFrameSearchKeys {
                current: Some(&key),
                result: &key,
            },
        ),
        terminal_search_frame_apply_result(
            "active".to_string(),
            true,
            true,
            Some("active"),
            true,
            TerminalFrameSearchKeys {
                current: Some(&other),
                result: &key,
            },
        ),
    ] {
        assert!(!result.chrome_dirty);
        assert_eq!(result.surface_notify, None);
    }
}
#[test]
fn selected_occurrence_frames_are_rejected_after_selection_clear() {
    let key = search_key("needle");
    let next_generation = TerminalFrameSearchKey {
        request_generation: 1,
        ..key.clone()
    };

    assert!(terminal_selected_occurrence_frame_is_current(
        Some("session"),
        Some("needle"),
        Some(&key),
        None,
        "session",
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &key,
    ));
    assert!(!terminal_selected_occurrence_frame_is_current(
        None,
        None,
        None,
        None,
        "session",
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &key,
    ));
    assert!(!terminal_selected_occurrence_frame_is_current(
        Some("session"),
        Some("needle"),
        None,
        None,
        "session",
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &key,
    ));
    assert!(!terminal_selected_occurrence_frame_is_current(
        Some("other"),
        Some("needle"),
        Some(&key),
        None,
        "session",
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &key,
    ));
    assert!(!terminal_selected_occurrence_frame_is_current(
        Some("session"),
        Some("needle"),
        Some(&next_generation),
        None,
        "session",
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &key,
    ));
}
#[test]
fn terminal_search_results_keep_find_and_selected_occurrence_slots_independent() {
    let mut view = TerminalViewState::new();
    view.screen_revision = 7;
    let find = TerminalFrameSearchResult::new(search_key("find"), 7, Ok(Vec::new()));
    let selected = TerminalFrameSearchResult::new(
        TerminalFrameSearchKey {
            request_generation: 3,
            ..search_key("selected")
        },
        7,
        Ok(Vec::new()),
    );

    assert!(terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::Find,
        &find,
        false,
    ));
    assert!(terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &selected,
        true,
    ));
    assert_eq!(
        view.search_result.as_ref().map(|result| &result.key),
        Some(&find.key)
    );
    assert_eq!(
        view.selected_occurrence_result
            .as_ref()
            .map(|result| &result.key),
        Some(&selected.key)
    );

    let visible = TerminalFrameSearchResult::new(selected.key.clone(), 7, Ok(Vec::new()));
    assert!(terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::SelectedOccurrenceVisible {
            absolute_start: 0,
            absolute_end: 24,
        },
        &visible,
        true,
    ));
    assert_eq!(
        view.selected_occurrence_visible_result
            .as_ref()
            .map(|result| &result.key),
        Some(&selected.key)
    );

    let mut replacement_find = find.clone();
    replacement_find.key = search_key("replacement");
    assert!(terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::Find,
        &replacement_find,
        false,
    ));
    assert_eq!(
        view.selected_occurrence_result
            .as_ref()
            .map(|result| &result.key),
        Some(&selected.key)
    );
}
#[test]
fn terminal_search_results_reject_stale_revision_and_occurrence_generation() {
    let mut view = TerminalViewState::new();
    view.screen_revision = 9;
    let stale_revision = TerminalFrameSearchResult::new(search_key("find"), 8, Ok(Vec::new()));
    let stale_generation = TerminalFrameSearchResult::new(
        TerminalFrameSearchKey {
            request_generation: 1,
            ..search_key("selected")
        },
        9,
        Ok(Vec::new()),
    );

    assert!(!terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::Find,
        &stale_revision,
        false,
    ));
    assert!(!terminal_apply_search_result_to_view(
        &mut view,
        TerminalFrameSearchPurpose::SelectedOccurrence,
        &stale_generation,
        false,
    ));
    assert!(view.search_result.is_none());
    assert!(view.selected_occurrence_result.is_none());
}
#[test]
fn terminal_window_visible_tab_ids_returns_leaf_active_tabs() {
    let root = TerminalWindowNode::Split {
        id: "split".to_string(),
        direction: WorkspaceSplitDirection::Vertical,
        ratio_percent: 50,
        first: Box::new(TerminalWindowNode::Leaf {
            id: "left".to_string(),
            tab_ids: vec!["a".to_string(), "b".to_string()],
            active_tab_id: Some("b".to_string()),
        }),
        second: Box::new(TerminalWindowNode::Leaf {
            id: "right".to_string(),
            tab_ids: vec!["c".to_string()],
            active_tab_id: Some("c".to_string()),
        }),
    };

    assert_eq!(terminal_window_node_visible_tab_ids(&root), vec!["b", "c"]);
}
#[test]
fn split_visible_inactive_is_not_background_hidden_tab() {
    let visible = ["b", "c"];
    let priority = terminal_snapshot_priority_session_ids(Some("b"), &visible);

    let active = TerminalPresentation::resolve(true, priority.iter().any(|id| id == "b"));
    let split_inactive = TerminalPresentation::resolve(false, priority.iter().any(|id| id == "c"));
    let hidden_tab = TerminalPresentation::resolve(false, priority.iter().any(|id| id == "a"));

    assert_eq!(active, TerminalPresentation::VisibleActive);
    assert_eq!(split_inactive, TerminalPresentation::VisibleInactive);
    assert_eq!(hidden_tab, TerminalPresentation::Background);
    assert!(TerminalWorkPolicy::for_presentation(split_inactive).live_snapshot);
    assert!(!TerminalWorkPolicy::for_presentation(split_inactive).active_decorations);
    assert!(!TerminalWorkPolicy::for_presentation(hidden_tab).live_snapshot);
}
#[test]
fn session_exit_preserves_history_with_settled_or_pending_output_frames() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TerminalFrameEvent;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::ActionLinksMatcherSettings;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_transport::SessionEvent;

    for pending_output in [false, true] {
        let root = TestTempDir::new("nyaterm-disconnect-history");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "old");
        cx.update_entity(&app, |app, cx| {
            let history = format!("HISTORY-FIRST\r\n{}HISTORY-END\r\n", "line\r\n".repeat(70));
            app.submit_terminal_frame_output("old", history.into_bytes());
            app.terminal.view.frame_pipeline.flush_for_test();
            while app.terminal.view.frame_pipeline.queued_event_count() > 0
                || !app.terminal.view.pending_frame_events.is_empty()
            {
                app.drain_terminal_frame_events(cx);
            }
            app.submit_terminal_frame_output("old", b"# exit\r\nlogout\r\n".to_vec());
            app.terminal.view.frame_pipeline.flush_for_test();
            if !pending_output {
                app.drain_terminal_frame_events(cx);
            }
            let view = app.terminal.view.views.get("old").unwrap();
            let previous_snapshot = view.frame_snapshot.clone().unwrap();
            let previous_revision = view.screen_revision;

            app.session.extend_pending_events([SessionEvent::Exited {
                session_id: "old".into(),
                reason: "SSH channel EOF".into(),
            }]);
            app.drain_session_events(cx);
            assert!(app.session.is_disconnected("old"));
            let view = app.terminal.view.views.get("old").unwrap();
            assert_eq!(view.screen_revision, previous_revision);
            assert!(Arc::ptr_eq(
                view.frame_snapshot.as_ref().unwrap(),
                &previous_snapshot
            ));

            app.terminal.view.frame_pipeline.flush_for_test();
            while app.terminal.view.frame_pipeline.queued_event_count() > 0
                || !app.terminal.view.pending_frame_events.is_empty()
            {
                app.drain_terminal_frame_events(cx);
            }
            let visible = app.active_terminal_visible_text();
            for expected in [
                "HISTORY-END",
                "# exit",
                "logout",
                "[Session disconnected]",
                "[Press Enter to reconnect]",
            ] {
                assert!(
                    visible.contains(expected),
                    "missing {expected}; pending output: {pending_output}"
                );
            }

            assert!(!visible.contains("SSH channel EOF"));
            assert!(app.session.notices.get("old").unwrap().visible().any(|entry| matches!(&entry.kind, crate::features::session::notices::SessionNoticeKind::Disconnected(reason) if reason == "SSH channel EOF")));
            app.terminal
                .append_existing_reconnect_notice("old", "\r\n[Reconnecting]\r\n");
            assert!(
                app.terminal
                    .request_session_rekey("old", "new", "UTF-8", 1_000)
            );
            app.terminal.view.frame_pipeline.request_snapshot(
                "new",
                1_000,
                false,
                ActionLinksMatcherSettings::default(),
            );
            app.terminal.view.frame_pipeline.flush_for_test();
            let mut events = std::collections::VecDeque::new();
            app.terminal
                .view
                .frame_pipeline
                .drain_events_into(&mut events, usize::MAX);
            let snapshots = events
                .into_iter()
                .filter_map(|event| match event {
                    TerminalFrameEvent::Snapshot(frame) if frame.session_id == "new" => Some(frame),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let oldest = snapshots.iter().find(|frame| frame.offset > 0).unwrap();
            assert!(
                oldest
                    .snapshot
                    .rows()
                    .iter()
                    .any(|row| row.text == "HISTORY-FIRST")
            );
            let live = snapshots.iter().find(|frame| frame.offset == 0).unwrap();
            let history = live
                .snapshot
                .rows()
                .iter()
                .map(|row| row.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            for expected in [
                "HISTORY-END",
                "logout",
                "[Session disconnected]",
                "[Reconnecting]",
            ] {
                assert_eq!(
                    history.matches(expected).count(),
                    1,
                    "missing or duplicated {expected}"
                );
            }
        });
    }
}

#[test]
fn disconnect_from_alternate_screen_syncs_protocol_state_and_local_wheel_before_reconnect() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, TestAppContext};

    let dir = TestConfigDir::new("nyaterm-disconnect-alt-protocol-sync");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");

    cx.update_entity(&app, |app, cx| {
        app.terminal
            .ensure_frame_session("s1".into(), "UTF-8".into(), 1_000);
        let history = (0..60)
            .map(|i| format!("history-{i}\r\n"))
            .collect::<String>();
        app.terminal
            .view
            .frame_pipeline
            .submit_output("s1", history.into_bytes(), "UTF-8", 1_000);
        // Simulate tmux on the alternate screen with mouse reporting, DECSET 1007,
        // narrowed scroll margins, and a hidden cursor.
        app.terminal.view.frame_pipeline.submit_output(
            "s1",
            b"\x1b[?1049h\x1b[?1000;1006;1007h\x1b[2;10r\x1b[?25l\x1b[2Jtmux pane".to_vec(),
            "UTF-8",
            1_000,
        );
        app.flush_terminal_frames_for_test(cx);

        assert!(
            app.terminal.view.views["s1"]
                .protocol_state
                .alternate_screen
        );
        assert!(app.terminal.view.views["s1"].protocol_state.mouse_reporting);
        assert!(!app.terminal_local_scroll_enabled_for_session("s1"));

        // Network drops: before any reconnect happens, the notice leaves alt screen
        // and the snapshot must synchronize UI protocol state immediately.
        app.mark_session_disconnected("s1", cx);
        app.flush_terminal_frames_for_test(cx);

        let view = &app.terminal.view.views["s1"];
        assert!(!view.protocol_state.alternate_screen);
        assert!(!view.protocol_state.mouse_reporting);
        assert!(view.protocol_state.alternate_scroll);
        assert!(app.terminal_local_scroll_enabled_for_session("s1"));
        let snapshot = view.frame_snapshot.as_ref().expect("live snapshot exists");
        assert!(!snapshot.history.alternate_screen);
        assert!(snapshot.cursor.visible);
        assert!(snapshot.scrollback_len > 0);
        let visible = app.active_terminal_visible_text();
        assert!(visible.contains("[Session disconnected]"));
        assert!(!visible.contains("tmux pane"));
    });
}
#[test]
fn terminal_color_queries_follow_theme_preview_and_draft_cancellation_without_visible_panes() {
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::test_support::TestConfigDir;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::themes::appearance::{SystemAppearance, ThemeMode};
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use nyaterm_terminal_runtime::frame::TerminalFrameEvent;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let dir = TestConfigDir::new("nyaterm-terminal-color-query");
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        dir.path().into(),
        dir.path().join("config"),
        dir.path().join("logs"),
        dir.path().join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    let pipeline = app.update(&mut cx, |app, _| {
        assert!(app.terminal.view.surfaces.is_empty());
        app.terminal.view.frame_pipeline.clone()
    });
    let ask = || {
        pipeline.submit_output("color-query", b"\x1b]11;?\x07".to_vec(), "UTF-8", 100);
        pipeline.flush_for_test();
        let replies: Vec<u8> = pipeline
            .take_events_for_transfer(&["color-query".into()])
            .into_iter()
            .filter_map(|event| match event {
                TerminalFrameEvent::Output(frame) => Some(frame.effects.pty_write.concat()),
                _ => None,
            })
            .flatten()
            .collect();
        String::from_utf8(replies).unwrap()
    };
    let background = app.update(&mut cx, |app, _| app.terminal_theme_palette().terminal_bg);
    let initial = format!(
        "\x1b]11;rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x07",
        (background >> 16) & 0xff,
        (background >> 8) & 0xff,
        background & 0xff
    );
    assert_eq!(ask(), initial);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.update_theme_mode(ThemeMode::System, cx);
        app.system_appearance_changed(SystemAppearance::Dark, cx);
    });
    assert_eq!(ask(), "\x1b]11;rgb:0d0d/1111/1717\x07");
    app.update(&mut cx, |app, cx| {
        app.system_appearance_changed(SystemAppearance::Light, cx);
    });
    assert_eq!(ask(), "\x1b]11;rgb:ffff/ffff/ffff\x07");
    app.update(&mut cx, |app, cx| {
        app.set_terminal_theme(Some("dracula"), cx);
        app.system_appearance_changed(SystemAppearance::Dark, cx);
    });
    assert_eq!(ask(), "\x1b]11;rgb:2828/2a2a/3636\x07");
    app.update(&mut cx, |app, cx| app.cancel_settings(cx));
    assert_eq!(ask(), initial);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_terminal_theme(None, cx);
        app.update_appearance_theme("github-light", cx);
    });
    assert_eq!(ask(), "\x1b]11;rgb:ffff/ffff/ffff\x07");
    app.update(&mut cx, |app, cx| {
        app.set_terminal_theme(Some("dracula"), cx);
        app.update_appearance_theme("nya-high-contrast-white", cx);
    });
    assert_eq!(ask(), "\x1b]11;rgb:2828/2a2a/3636\x07");
    app.update(&mut cx, |app, cx| app.cancel_settings(cx));
    assert_eq!(ask(), initial);
}
#[test]
fn wrap_changes_reject_late_frames_without_completing_new_requests_or_losing_output() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TerminalFrameEvent;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    use nyaterm_core::models::settings::TerminalWrapMode;

    let dir = TestConfigDir::new("nyaterm-wrap-late-frame");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.terminal.view.frame_pipeline.submit_output(
            "s1",
            b"queued text".to_vec(),
            "UTF-8",
            1000,
        );
        app.terminal
            .view
            .frame_pipeline
            .request_snapshot("s1", 0, false, Default::default());
        app.terminal
            .view
            .frame_pipeline
            .finish_pending_output()
            .unwrap();
        let events = app
            .terminal
            .view
            .frame_pipeline
            .take_events_for_transfer(&["s1".into()]);
        let old_snapshot = events
            .iter()
            .find_map(|event| match event {
                TerminalFrameEvent::Snapshot(frame) => Some(frame.clone()),
                _ => None,
            })
            .unwrap();
        let old_output = events
            .into_iter()
            .find_map(|event| match event {
                TerminalFrameEvent::Output(frame) => Some(frame),
                _ => None,
            })
            .unwrap();
        for mode in [
            TerminalWrapMode::None,
            TerminalWrapMode::Character,
            TerminalWrapMode::None,
        ] {
            app.set_terminal_wrap_mode(mode, cx);
        }
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.pending_snapshot_offsets.insert(0);
        view.priority_pending_snapshot_offsets.insert(0);
        let before_output = view.output.clone();
        app.apply_terminal_snapshot_frame(old_snapshot, cx);
        assert!(app.terminal.view.views["s1"].frame_snapshot.is_none());
        app.apply_terminal_output_frame(old_output, cx);
        let view = &app.terminal.view.views["s1"];
        assert!(view.pending_snapshot_offsets.contains(&0));
        assert!(view.priority_pending_snapshot_offsets.contains(&0));
        assert!(view.frame_snapshot.is_none());
        assert_eq!(view.output, format!("{before_output}queued text"));
    });
}

#[test]
fn terminal_attention_follows_window_visibility_and_survives_transfer() {
    use super::fixtures::output_frame;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TerminalFrameEvent;
    use crate::models::terminal::attention::TabIndicator;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext, TestAppContext};

    let dir = TestConfigDir::new("nyaterm-terminal-attention");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    let frame = |revision, bell| {
        let TerminalFrameEvent::Output(mut frame) = output_frame("s1", revision) else {
            unreachable!()
        };
        frame.effects.bell = bell;
        frame
    };
    cx.update_entity(&app, |app, cx| {
        app.settings.toggle_terminal_bell();
        app.settings.toggle_terminal_tab_activity();
        app.sync_terminal_attention(true, cx);
        app.apply_terminal_output_frame(frame(1, true), cx);
        assert_eq!(app.terminal.tab_indicator("s1"), TabIndicator::None);
        app.sync_terminal_attention(false, cx);
        assert!(
            app.apply_terminal_output_frame(frame(2, false), cx)
                .chrome_dirty
        );
        assert_eq!(app.terminal.tab_indicator("s1"), TabIndicator::Activity);
        assert!(
            app.apply_terminal_output_frame(frame(3, true), cx)
                .chrome_dirty
        );
        assert!(
            !app.apply_terminal_output_frame(frame(4, true), cx)
                .chrome_dirty
        );
        assert!(app.sync_terminal_attention(false, cx));
        let frames = app
            .terminal
            .prepare_sessions_for_transfer(&["s1".into()])
            .unwrap();
        let bundle = app.terminal.detach_sessions_for_transfer(frames);
        assert!(!app.sync_terminal_attention(false, cx));
        assert!(app.terminal.attach_sessions_from_transfer(bundle).is_ok());
        assert_eq!(app.terminal.tab_indicator("s1"), TabIndicator::Bell);
        assert!(!app.sync_terminal_attention(true, cx));
        assert_eq!(app.terminal.tab_indicator("s1"), TabIndicator::None);
    });
}
