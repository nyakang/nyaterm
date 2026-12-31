use std::collections::{HashMap, HashSet};

use super::list_model::{ConnectionListRow, connection_sections, flatten_connection_rows};
use super::{
    ConnectionEditorFeatureState, adopt_serial_device_name, apply_connection_editor_shell_path,
    apply_connection_editor_working_dir, clear_connection_editor_runtime_state,
    clear_connection_list_runtime_state, clear_network_proxy_editor, clear_network_tunnel_editor,
    clear_selected_connection_ids, commit_connection_editor_new_group,
    connection_drop_position_for_target, connection_editor_inline_panel_draft,
    cycle_connection_sort_mode, drop_device_name, insert_connection_editor_description_newline,
    move_connection_editor_ssh_algorithm, remove_connection_list_references,
    remove_group_list_references, remove_network_group_references, remove_network_item_references,
    retain_loaded_connection_references, retain_loaded_group_list_references,
    saved_connections_in_group_tree_for_list_state, select_connection_ids,
    select_saved_connection_after_editor_save, selected_connections_for_list_state,
    set_connection_drop_target_if_changed, set_connection_editor_error,
    set_connection_editor_field_text, set_connection_editor_icon, set_connection_editor_kind,
    set_connection_editor_password_source, set_connection_editor_select_value,
    set_connection_editor_serial_prompt_baud_rate, set_connection_editor_ssh_algorithm_enabled,
    set_connection_editor_ssh_algorithm_tab, set_connection_group_editor_error,
    set_connection_group_hover, set_network_group_editor_error, set_network_group_editor_name,
    set_network_proxy_editor_error, set_network_proxy_editor_field, set_network_proxy_protocol,
    set_network_tunnel_connection, set_network_tunnel_editor_error,
    set_network_tunnel_editor_field, set_network_tunnel_group, set_network_tunnel_type,
    sync_connection_search_expansion, toggle_connection_editor_flag,
    toggle_network_tunnel_auto_open,
};
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::{
    connections::ConnectionDragKind, connections::ConnectionDropPosition,
    connections::ConnectionDropTarget, connections::ConnectionEditorToggle,
};
use crate::models::{
    ConnectionEditorCredentialOverlay, ConnectionEditorField, ConnectionEditorForwardingTab,
    ConnectionEditorPasswordSource, ConnectionEditorSelect, ConnectionEditorSshAlgorithmTab,
    ConnectionEditorState, ConnectionGroupEditorMode, ConnectionGroupEditorState,
    ConnectionKindTab, ConnectionSortMode, NetworkGroupEditorState, NetworkProxyEditorField,
    NetworkProxyEditorState, NetworkTab, NetworkTunnelEditorField, NetworkTunnelEditorState,
};
use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::{
    AiExecutionProfile, AppRuntime, ConnectionRecordingSettings, ConnectionType, Group,
    RecordingMode, RecordingRotationPolicy, RuntimeMode, SavedConnection, SshAgentEndpoint,
    SshAgentForwardingPolicy, SshProfile, SshTerminalType, uuid,
};
use nyaterm_ui::ChildWindowSlot;
use std::path::PathBuf;

#[test]
fn search_expansion_opens_matches_and_restores_the_prior_tree() {
    let mut expanded = HashSet::from(["kept".to_string()]);
    let mut base = None;
    let mut applied = None;

    assert!(sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "web",
        ["hit".to_string()],
    ));
    assert_eq!(
        expanded,
        HashSet::from(["kept".to_string(), "hit".to_string()])
    );

    // Clearing the filter must not leave the auto-opened folder behind.
    assert!(sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "",
        Vec::new(),
    ));
    assert_eq!(expanded, HashSet::from(["kept".to_string()]));
    assert!(base.is_none());
}

#[test]
fn search_expansion_lets_a_folder_stay_collapsed_within_one_keyword() {
    let mut expanded = HashSet::new();
    let mut base = None;
    let mut applied = None;

    sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "web",
        ["hit".to_string()],
    );
    expanded.remove("hit");

    // Same keyword re-rendering must not re-open what the user just closed.
    assert!(!sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "web",
        ["hit".to_string()],
    ));
    assert!(expanded.is_empty());

    // A new keyword is a fresh search, so it expands again.
    assert!(sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "webs",
        ["hit".to_string()],
    ));
    assert!(expanded.contains("hit"));
}

#[test]
fn search_expansion_reopens_when_the_catalog_moves_under_a_fixed_query() {
    let mut expanded = HashSet::new();
    let mut base = None;
    let mut applied = None;

    assert!(sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "prod",
        ["one".to_string()],
    ));

    // Nothing typed, but the catalog moved: a store reload or a drag into a
    // folder made "two" match as well. Guarding on the query alone left this
    // folder collapsed forever and its match unreachable.
    assert!(sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "prod",
        ["one".to_string(), "two".to_string()],
    ));
    assert_eq!(
        expanded,
        HashSet::from(["one".to_string(), "two".to_string()])
    );

    // A catalog change that does not move the matching set is still a no-op, so
    // the fix does not cost the collapsed-folder behaviour above.
    assert!(!sync_connection_search_expansion(
        &mut expanded,
        &mut base,
        &mut applied,
        "prod",
        ["two".to_string(), "one".to_string()],
    ));
}

#[test]
fn clear_selected_connection_ids_clears_selection_and_anchor() {
    let mut selected_ids = HashSet::from(["one".to_string(), "two".to_string()]);
    let mut last_selected_id = Some("two".to_string());

    clear_selected_connection_ids(&mut selected_ids, &mut last_selected_id);

    assert!(selected_ids.is_empty());
    assert_eq!(last_selected_id, None);
}

#[test]
fn cycle_connection_sort_mode_updates_and_returns_next_mode() {
    let mut sort_mode = ConnectionSortMode::Default;

    let next = cycle_connection_sort_mode(&mut sort_mode);

    assert_eq!(sort_mode, next);
    assert_eq!(sort_mode, ConnectionSortMode::NameAsc);
}

#[test]
fn set_connection_group_hover_is_idempotent() {
    let mut hovered_group_id = None;

    assert!(set_connection_group_hover(
        &mut hovered_group_id,
        "group-a".to_string(),
        true,
    ));
    assert_eq!(hovered_group_id.as_deref(), Some("group-a"));
    assert!(!set_connection_group_hover(
        &mut hovered_group_id,
        "group-a".to_string(),
        true,
    ));
    assert!(!set_connection_group_hover(
        &mut hovered_group_id,
        "group-b".to_string(),
        false,
    ));
    assert!(set_connection_group_hover(
        &mut hovered_group_id,
        "group-a".to_string(),
        false,
    ));
    assert_eq!(hovered_group_id, None);
}

#[test]
fn set_connection_drop_target_if_changed_ignores_repeated_target() {
    let target = ConnectionDropTarget {
        id: Some("one".to_string()),
        kind: ConnectionDragKind::Connection,
        position: ConnectionDropPosition::After,
    };
    let mut drop_target = None;

    assert!(set_connection_drop_target_if_changed(
        &mut drop_target,
        target.clone()
    ));
    assert_eq!(drop_target, Some(target.clone()));
    assert!(!set_connection_drop_target_if_changed(
        &mut drop_target,
        target
    ));
}

#[test]
fn connection_drop_position_for_target_uses_matching_target_or_fallback() {
    let drop_target = Some(ConnectionDropTarget {
        id: Some("group-a".to_string()),
        kind: ConnectionDragKind::Group,
        position: ConnectionDropPosition::Inside,
    });

    assert_eq!(
        connection_drop_position_for_target(
            &drop_target,
            "group-a",
            ConnectionDropPosition::Before
        ),
        ConnectionDropPosition::Inside
    );
    assert_eq!(
        connection_drop_position_for_target(
            &drop_target,
            "group-b",
            ConnectionDropPosition::Before
        ),
        ConnectionDropPosition::Before
    );
}

#[test]
fn clear_connection_list_runtime_state_removes_transient_ui_references() {
    let mut selected_ids = HashSet::from(["one".to_string()]);
    let mut last_selected_id = Some("one".to_string());
    let mut expanded_group_ids = HashSet::from(["group-a".to_string()]);
    let mut drop_target = Some(ConnectionDropTarget {
        id: Some("group-a".to_string()),
        kind: ConnectionDragKind::Group,
        position: ConnectionDropPosition::Inside,
    });
    let mut hovered_group_id = Some("group-a".to_string());

    clear_connection_list_runtime_state(
        &mut selected_ids,
        &mut last_selected_id,
        &mut expanded_group_ids,
        &mut drop_target,
        &mut hovered_group_id,
    );

    assert!(selected_ids.is_empty());
    assert_eq!(last_selected_id, None);
    assert!(expanded_group_ids.is_empty());
    assert_eq!(drop_target, None);
    assert_eq!(hovered_group_id, None);
}

#[test]
fn select_connection_ids_replaces_toggles_and_tracks_anchor() {
    let visible_ids = vec!["one".to_string(), "two".to_string(), "three".to_string()];
    let mut selected_ids = HashSet::from(["old".to_string()]);
    let mut last_selected_id = Some("old".to_string());

    let count = select_connection_ids(
        &mut selected_ids,
        &mut last_selected_id,
        "two".to_string(),
        &visible_ids,
        false,
        false,
    );

    assert_eq!(count, 1);
    assert_eq!(selected_ids, HashSet::from(["two".to_string()]));
    assert_eq!(last_selected_id.as_deref(), Some("two"));

    let count = select_connection_ids(
        &mut selected_ids,
        &mut last_selected_id,
        "three".to_string(),
        &visible_ids,
        true,
        false,
    );

    assert_eq!(count, 2);
    assert_eq!(
        selected_ids,
        HashSet::from(["two".to_string(), "three".to_string()])
    );
    assert_eq!(last_selected_id.as_deref(), Some("three"));

    let count = select_connection_ids(
        &mut selected_ids,
        &mut last_selected_id,
        "three".to_string(),
        &visible_ids,
        true,
        false,
    );

    assert_eq!(count, 1);
    assert_eq!(selected_ids, HashSet::from(["two".to_string()]));
    assert_eq!(last_selected_id.as_deref(), Some("three"));
}

#[test]
fn select_connection_ids_ranges_from_anchor() {
    let visible_ids = vec![
        "one".to_string(),
        "two".to_string(),
        "three".to_string(),
        "four".to_string(),
    ];
    let mut selected_ids = HashSet::from(["one".to_string()]);
    let mut last_selected_id = Some("two".to_string());

    let count = select_connection_ids(
        &mut selected_ids,
        &mut last_selected_id,
        "four".to_string(),
        &visible_ids,
        false,
        true,
    );

    assert_eq!(count, 3);
    assert_eq!(
        selected_ids,
        HashSet::from(["two".to_string(), "three".to_string(), "four".to_string()])
    );
    assert_eq!(last_selected_id.as_deref(), Some("four"));
}

#[test]
fn selected_connections_for_list_state_follows_loaded_connection_order() {
    let connections = vec![
        saved_connection("first", "First", None, 0),
        saved_connection("second", "Second", None, 1),
        saved_connection("third", "Third", None, 2),
    ];
    let selected_ids = HashSet::from([
        "third".to_string(),
        "missing".to_string(),
        "first".to_string(),
    ]);

    let selected = selected_connections_for_list_state(&connections, &selected_ids);

    assert_eq!(
        selected
            .iter()
            .map(|connection| connection.id.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "third"]
    );
}

#[test]
fn saved_connections_in_group_tree_for_list_state_includes_descendants_in_loaded_order() {
    let connections = vec![
        saved_connection("root", "Root", None, 0),
        saved_connection("direct", "Direct", Some("parent-group"), 1),
        saved_connection("nested", "Nested", Some("child-group"), 0),
        saved_connection("other", "Other", Some("other-group"), 0),
    ];
    let groups = vec![
        group("parent-group", "Parent Group", None, 0),
        group("child-group", "Child Group", Some("parent-group"), 0),
        group("other-group", "Other Group", None, 1),
    ];

    let grouped =
        saved_connections_in_group_tree_for_list_state(&connections, &groups, "parent-group");

    assert_eq!(
        grouped
            .iter()
            .map(|connection| connection.id.as_str())
            .collect::<Vec<_>>(),
        vec!["direct", "nested"]
    );
}

#[test]
fn visible_connection_ids_for_list_state_tracks_expanded_tree_order() {
    let connections = vec![
        saved_connection("root", "Root", None, 0),
        saved_connection("parent", "Parent", Some("parent-group"), 1),
        saved_connection("child", "Child", Some("child-group"), 0),
        saved_connection("closed", "Closed", Some("closed-group"), 0),
    ];
    let groups = vec![
        group("parent-group", "Parent Group", None, 0),
        group("child-group", "Child Group", Some("parent-group"), 0),
        group("closed-group", "Closed Group", None, 1),
    ];
    let expanded = HashSet::from(["parent-group".to_string(), "child-group".to_string()]);

    let visible = visible_connection_ids_for_list_state(
        &connections,
        &groups,
        "",
        ConnectionSortMode::Default,
        &expanded,
    );

    assert_eq!(visible, vec!["child", "parent", "root"]);
}

#[test]
fn group_search_navigation_and_range_selection_follow_rendered_connection_order() {
    let connections = vec![
        saved_connection("direct", "Server 10", Some("parent"), 0),
        saved_connection("nested-b", "Server 20", Some("child"), 0),
        saved_connection("nested-a", "Server 2", Some("child"), 1),
        saved_connection("outside", "Production gateway", None, 0),
        saved_connection("excluded", "Other", Some("unrelated"), 0),
    ];
    let groups = vec![
        group("parent", "Production", None, 0),
        group("child", "Services", Some("parent"), 0),
        group("unrelated", "Staging", None, 1),
    ];
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    for mode in [
        ConnectionSortMode::Default,
        ConnectionSortMode::NameAsc,
        ConnectionSortMode::NameDesc,
    ] {
        for expanded in [
            HashSet::from(["parent".to_owned(), "child".to_owned()]),
            HashSet::from(["parent".to_owned()]),
            HashSet::new(),
        ] {
            let (rendered, visible) = cx.update_entity(&app, |app, _| {
                app.connection_state
                    .replace_loaded(connections.clone(), groups.clone());
                app.connection_state.list.sort_mode = mode;
                app.connection_state.set_list_search_text("prod".into());
                app.connection_state.connection_list_model();
                app.connection_state.set_all_catalog_groups_expanded(false);
                for id in &expanded {
                    app.connection_state.expand_list_group(id.clone());
                }
                let rendered = app
                    .connection_state
                    .connection_list_model()
                    .rows
                    .iter()
                    .filter_map(|row| match row {
                        ConnectionListRow::Connection { connection_id, .. } => {
                            Some(connection_id.clone())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                (rendered, app.connection_state.visible_connection_ids())
            });
            assert_eq!(visible, rendered);
            assert!(!visible.contains(&"excluded".to_owned()));
            let mut selected = HashSet::new();
            let mut anchor = visible.first().cloned();
            select_connection_ids(
                &mut selected,
                &mut anchor,
                visible.last().unwrap().clone(),
                &visible,
                false,
                true,
            );
            assert_eq!(selected, rendered.into_iter().collect());
        }
    }
}

#[test]
fn group_name_search_expands_the_subtree_respects_collapse_and_restores_expansion() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);
    cx.update_entity(&app, |app, _| {
        app.connection_state.set_all_catalog_groups_expanded(false);
        app.connection_state
            .expand_list_group("child-group".to_owned());
        let original = app.connection_state.list_expanded_group_ids().clone();
        app.connection_state
            .set_list_search_text(" Parent Group ".to_owned());
        let snapshot = app.connection_state.connection_list_model();
        assert_eq!(
            app.connection_state.visible_connection_ids(),
            vec!["child", "parent"]
        );
        assert_eq!(
            snapshot
                .rows
                .iter()
                .filter(|row| matches!(row, ConnectionListRow::Connection { .. }))
                .count(),
            2
        );
        assert!(
            app.connection_state
                .list_expanded_group_ids()
                .contains("parent-group")
        );

        app.connection_state
            .toggle_list_group_expanded("parent-group".to_owned());
        app.connection_state.connection_list_model();
        assert!(app.connection_state.visible_connection_ids().is_empty());
        assert!(
            !app.connection_state
                .list_expanded_group_ids()
                .contains("parent-group")
        );
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        app.connection_state.set_list_search_text(String::new());
        app.connection_state.connection_list_model();
        assert_eq!(app.connection_state.list_expanded_group_ids(), &original);
        assert_eq!(app.connection_state.visible_connection_ids(), vec!["root"]);
    });
}

#[test]
fn fixed_group_query_refreshes_after_rename_move_and_catalog_reload() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, _| {
        let mut groups = vec![
            group("region", "Region", None, 0),
            group("target", "Staging", Some("region"), 0),
            group("empty", "Empty", Some("target"), 0),
        ];
        let mut connections = vec![saved_connection("host", "Database", None, 0)];
        app.connection_state
            .replace_loaded(connections.clone(), groups.clone());
        app.connection_state
            .set_list_search_text("production".to_owned());
        assert!(app.connection_state.connection_list_model().rows.is_empty());
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        groups[1].name = "Production".to_owned();
        app.connection_state
            .replace_loaded(connections.clone(), groups.clone());
        let renamed = app.connection_state.connection_list_model();
        assert!(!renamed.stats.cache_hit);
        assert_eq!(
            renamed
                .rows
                .iter()
                .filter(|row| matches!(row, ConnectionListRow::GroupHeader(_)))
                .count(),
            3
        );
        for id in ["region", "target", "empty"] {
            assert!(app.connection_state.list_expanded_group_ids().contains(id));
        }
        assert!(app.connection_state.visible_connection_ids().is_empty());

        connections[0].group_id = Some("target".to_owned());
        assert!(
            app.connection_state
                .update_connection(connections[0].clone())
        );
        assert!(!app.connection_state.connection_list_model().stats.cache_hit);
        assert_eq!(app.connection_state.visible_connection_ids(), vec!["host"]);

        groups.push(group("new", "New child", Some("empty"), 0));
        connections.push(saved_connection("new-host", "Worker", Some("new"), 0));
        app.connection_state.replace_loaded(connections, groups);
        assert!(!app.connection_state.connection_list_model().stats.cache_hit);
        assert!(
            app.connection_state
                .list_expanded_group_ids()
                .contains("new")
        );
        assert_eq!(
            app.connection_state.visible_connection_ids(),
            vec!["new-host", "host"]
        );
    });
}

#[test]
fn connection_list_model_cache_hits_for_unchanged_revisions() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);

    let first = cx.update_entity(&app, |app, _| app.connection_state.connection_list_model());
    let second = cx.update_entity(&app, |app, _| app.connection_state.connection_list_model());

    assert!(!first.stats.cache_hit);
    assert!(second.stats.cache_hit);
    assert_eq!(first.rows.len(), second.rows.len());
    assert_eq!(second.stats.sections_ms, 0.0);
    assert_eq!(second.stats.flatten_ms, 0.0);
    assert_eq!(second.stats.widest_ms, 0.0);
}

#[test]
fn connection_list_model_cache_misses_when_search_changes() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);
    cx.update_entity(&app, |app, _| {
        let _ = app.connection_state.connection_list_model();
    });

    let filtered = cx.update_entity(&app, |app, _| {
        app.connection_state
            .set_list_search_text("child".to_string());
        app.connection_state.connection_list_model()
    });

    assert!(!filtered.stats.cache_hit);
    assert!(filtered.stats.flat_row_count > 0);
}

#[test]
fn connection_search_overlay_only_collapses_after_the_query_is_cleared() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);

    cx.update_entity(&app, |app, _| {
        assert!(!app.connection_state.list_search_is_expanded());
        assert!(app.connection_state.expand_list_search());
        assert!(app.connection_state.list_search_is_expanded());

        app.connection_state
            .set_list_search_text("prod".to_string());
        assert!(!app.connection_state.collapse_list_search());
        assert!(app.connection_state.list_search_is_expanded());

        app.connection_state.set_list_search_text(String::new());
        assert!(app.connection_state.collapse_list_search());
        assert!(!app.connection_state.list_search_is_expanded());
    });
}

#[test]
fn connection_list_model_cache_misses_when_expansion_changes() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);
    cx.update_entity(&app, |app, _| {
        let _ = app.connection_state.connection_list_model();
    });

    let collapsed = cx.update_entity(&app, |app, _| {
        app.connection_state
            .toggle_list_group_expanded("parent-group".to_string());
        app.connection_state.connection_list_model()
    });

    assert!(!collapsed.stats.cache_hit);
}

#[test]
fn connection_list_model_cache_ignores_unrelated_shell_state() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);
    cx.update_entity(&app, |app, _| {
        let _ = app.connection_state.connection_list_model();
    });

    let after_shell_status_change = cx.update_entity(&app, |app, _| {
        app.shell.set_status("unrelated render state");
        app.connection_state.connection_list_model()
    });

    assert!(after_shell_status_change.stats.cache_hit);
}

#[test]
fn all_folder_expansion_updates_nested_rows_and_only_invalidates_on_change() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);

    cx.update_entity(&app, |app, _| {
        app.connection_state
            .expand_list_group("missing-group".to_string());
        let _ = app.connection_state.connection_list_model();
        app.connection_state.set_all_catalog_groups_expanded(false);
        assert!(app.connection_state.list_expanded_group_ids().is_empty());
        assert!(!app.connection_state.connection_list_model().stats.cache_hit);
        assert_eq!(app.connection_state.visible_connection_ids(), vec!["root"]);
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        app.connection_state.set_all_catalog_groups_expanded(false);
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        app.connection_state.set_all_catalog_groups_expanded(true);
        assert_eq!(
            app.connection_state.list_expanded_group_ids(),
            &HashSet::from(["parent-group".to_string(), "child-group".to_string()])
        );
        assert!(!app.connection_state.connection_list_model().stats.cache_hit);
        assert_eq!(
            app.connection_state.visible_connection_ids(),
            vec!["child", "parent", "root"]
        );
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        app.connection_state.set_all_catalog_groups_expanded(true);
        assert!(app.connection_state.connection_list_model().stats.cache_hit);
    });
}

#[test]
fn remove_connection_references_clears_invalid_list_state() {
    let mut selected_ids = HashSet::from(["one".to_string(), "two".to_string()]);
    let mut last_selected_id = Some("one".to_string());
    let mut drop_target = Some(ConnectionDropTarget {
        id: Some("one".to_string()),
        kind: ConnectionDragKind::Connection,
        position: ConnectionDropPosition::After,
    });

    remove_connection_list_references(
        &mut selected_ids,
        &mut last_selected_id,
        &mut drop_target,
        "one",
    );

    assert_eq!(selected_ids, HashSet::from(["two".to_string()]));
    assert_eq!(last_selected_id, None);
    assert_eq!(drop_target, None);
}

#[test]
fn remove_group_references_clears_invalid_list_state() {
    let mut expanded_group_ids = HashSet::from(["root".to_string(), "child".to_string()]);
    let mut hovered_group_id = Some("child".to_string());
    let mut drop_target = Some(ConnectionDropTarget {
        id: Some("child".to_string()),
        kind: ConnectionDragKind::Group,
        position: ConnectionDropPosition::Inside,
    });

    remove_group_list_references(
        &mut expanded_group_ids,
        &mut hovered_group_id,
        &mut drop_target,
        "child",
    );

    assert_eq!(expanded_group_ids, HashSet::from(["root".to_string()]));
    assert_eq!(hovered_group_id, None);
    assert_eq!(drop_target, None);
}

#[test]
fn retain_loaded_connection_list_references_prunes_stale_refresh_state() {
    let mut selected_ids = HashSet::from(["kept".to_string(), "stale".to_string()]);
    let mut last_selected_id = Some("stale".to_string());
    let mut expanded_group_ids =
        HashSet::from(["kept-group".to_string(), "stale-group".to_string()]);
    let mut hovered_group_id = Some("stale-group".to_string());
    let mut drop_target = Some(ConnectionDropTarget {
        id: Some("stale-group".to_string()),
        kind: ConnectionDragKind::Group,
        position: ConnectionDropPosition::Inside,
    });
    let connection_ids = HashSet::from(["kept".to_string()]);
    let group_ids = HashSet::from(["kept-group".to_string()]);

    retain_loaded_connection_references(
        &mut selected_ids,
        &mut last_selected_id,
        &mut drop_target,
        &connection_ids,
    );
    retain_loaded_group_list_references(
        &mut expanded_group_ids,
        &mut hovered_group_id,
        &mut drop_target,
        &group_ids,
    );

    assert_eq!(selected_ids, HashSet::from(["kept".to_string()]));
    assert_eq!(last_selected_id, None);
    assert_eq!(
        expanded_group_ids,
        HashSet::from(["kept-group".to_string()])
    );
    assert_eq!(hovered_group_id, None);
    assert_eq!(drop_target, None);
}

#[test]
fn clear_connection_editor_runtime_state_clears_secret_draft_and_icon_picker() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    let mut icon_picker_open = true;
    let mut group_select_open = true;
    let mut window = ChildWindowSlot::default();
    assert!(window.begin_open());

    clear_connection_editor_runtime_state(
        &mut draft,
        &mut icon_picker_open,
        &mut group_select_open,
        &mut window,
    );

    assert_eq!(draft, None);
    assert!(!icon_picker_open);
    assert!(!group_select_open);
    assert!(!window.is_open_or_pending());
}

#[test]
fn finish_connection_editor_save_state_clears_editor_and_selects_saved_connection() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    let mut icon_picker_open = true;
    let mut group_select_open = true;
    let mut window = ChildWindowSlot::default();
    assert!(window.begin_open());
    let mut selected_ids = HashSet::from(["old".to_string()]);
    let mut last_selected_id = Some("old".to_string());
    let mut expanded_group_ids = HashSet::from(["existing-group".to_string()]);

    clear_connection_editor_runtime_state(
        &mut draft,
        &mut icon_picker_open,
        &mut group_select_open,
        &mut window,
    );
    select_saved_connection_after_editor_save(
        &mut selected_ids,
        &mut last_selected_id,
        &mut expanded_group_ids,
        "conn-b".to_string(),
        Some("group-b".to_string()),
    );

    assert_eq!(draft, None);
    assert!(!icon_picker_open);
    assert!(!group_select_open);
    assert!(!window.is_open_or_pending());
    assert_eq!(selected_ids, HashSet::from(["conn-b".to_string()]));
    assert_eq!(last_selected_id.as_deref(), Some("conn-b"));
    assert!(expanded_group_ids.contains("existing-group"));
    assert!(expanded_group_ids.contains("group-b"));
}

#[test]
fn connection_editor_inline_panel_draft_requires_draft_without_window() {
    let draft = Some(connection_editor_state_with_secret_draft());

    assert_eq!(
        connection_editor_inline_panel_draft(&draft, false, false)
            .as_ref()
            .map(|editor| editor.id.as_deref()),
        Some(Some("conn"))
    );
    assert!(connection_editor_inline_panel_draft(&draft, true, false).is_none());
    assert!(connection_editor_inline_panel_draft(&draft, false, true).is_none());
    assert!(connection_editor_inline_panel_draft(&None, false, false).is_none());
}

fn connection_editor_owner(cx: &TestAppContext) -> ConnectionEditorFeatureState {
    let focus = cx.update(|cx| cx.focus_handle());
    let mut owner = ConnectionEditorFeatureState {
        kind_drafts: Default::default(),
        kind_baselines: Default::default(),
        draft: None,
        password: Default::default(),
        fields: HashMap::new(),
        post_login_fields: HashMap::new(),
        number_fields: HashMap::new(),
        field_subscriptions: Vec::new(),
        post_login_field_subscriptions: Vec::new(),
        number_field_subscriptions: Vec::new(),
        forwarding_endpoint_fields: HashMap::new(),
        forwarding_endpoint_field_subscriptions: Vec::new(),
        window: ChildWindowSlot::default(),
        navigation_focus: focus.clone(),
        section_focus: focus.clone(),
        scroll: gpui::ScrollHandle::new(),
        anchors: HashMap::new(),
        focus,
        icon_picker_open: false,
        group_select_open: false,
        agent_identity_picker_open: false,
        credential_overlay: None,
        baud_popover_open: false,
        agent_preview_generation: 0,
        group_select_trigger_bounds: None,
        save_generation: 0,
        save_in_flight: None,
        test_generation: 0,
        test_in_flight: None,
        test_attempt: None,
    };
    owner.begin_edit(connection_editor_state_with_secret_draft());
    owner
}

#[test]
fn connection_editor_group_select_is_mutually_exclusive_with_icon_picker() {
    let cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut owner = connection_editor_owner(&cx);

    assert!(owner.set_icon_picker_open(true));
    assert!(owner.icon_picker_is_open());
    assert!(!owner.group_select_is_open());

    owner.toggle_group_select();
    assert!(!owner.icon_picker_is_open());
    assert!(owner.group_select_is_open());
}

#[test]
fn connection_editor_group_selection_closes_select_and_clears_pending_group() {
    let cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut owner = connection_editor_owner(&cx);
    owner.toggle_group_select();
    owner.draft.as_mut().expect("draft").pending_group_name = Some("pending".to_string());
    owner.draft.as_mut().expect("draft").pending_group_parent_id = Some("parent".to_string());

    assert!(owner.set_select_value(ConnectionEditorSelect::Group, Some("group-a".to_string())));

    let editor = owner.draft.as_ref().expect("draft remains open");
    assert!(!owner.group_select_is_open());
    assert_eq!(editor.group_id.as_deref(), Some("group-a"));
    assert_eq!(editor.pending_group_name, None);
    assert_eq!(editor.pending_group_parent_id, None);
}

#[test]
fn connection_editor_new_group_commit_closes_select_and_keeps_pending_parent() {
    let cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut owner = connection_editor_owner(&cx);
    owner.toggle_group_select();
    owner.draft.as_mut().expect("draft").group_id = Some("parent".to_string());
    owner.draft.as_mut().expect("draft").new_group_name = "  staging  ".to_string();

    assert!(owner.commit_new_group("Group name is required".to_string()));

    let editor = owner.draft.as_ref().expect("draft remains open");
    assert!(!owner.group_select_is_open());
    assert_eq!(editor.pending_group_name.as_deref(), Some("staging"));
    assert_eq!(editor.pending_group_parent_id.as_deref(), Some("parent"));
}

#[test]
fn editing_a_field_clears_a_stale_validation_error() {
    let mut draft = ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        error: Some("SSH host is required".to_string()),
        ..connection_editor_state_with_secret_draft()
    };

    set_connection_editor_field_text(
        &mut draft,
        ConnectionEditorField::Host,
        "10.0.0.5".to_string(),
    );

    assert_eq!(draft.host, "10.0.0.5");
    assert_eq!(draft.error, None);
}

#[test]
fn set_connection_editor_icon_trims_empty_values_and_clears_error() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_icon(&mut draft, Some("  server  ")));
    assert_eq!(
        draft.as_ref().and_then(|editor| editor.icon.as_deref()),
        Some("server")
    );
    assert_eq!(
        draft.as_ref().and_then(|editor| editor.error.as_deref()),
        None
    );

    assert!(set_connection_editor_icon(&mut draft, Some("  ")));
    assert_eq!(
        draft.as_ref().and_then(|editor| editor.icon.as_deref()),
        None
    );
}

#[test]
fn switching_to_no_authentication_preserves_password_and_key_drafts() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        password_id: Some("saved-password".to_string()),
        key_id: Some("key-a".to_string()),
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::Authentication,
        Some("none".to_string()),
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.auth_mode, "none");
    assert_eq!(
        editor.password_source,
        ConnectionEditorPasswordSource::Direct
    );
    assert_eq!(editor.password_id.as_deref(), Some("saved-password"));
    assert_eq!(editor.password.expose_secret(), "draft-secret");
    assert_eq!(editor.existing_password.as_deref(), Some("existing-secret"));
    assert_eq!(editor.key_id.as_deref(), Some("key-a"));
    assert_eq!(editor.error, None);
}

#[test]
fn set_connection_editor_agent_endpoint_updates_the_authentication_endpoint() {
    let mut draft = Some(connection_editor_state_with_secret_draft());

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshAgentEndpoint,
        Some("environment".to_string()),
    ));

    assert_eq!(
        draft.expect("editor remains open").agent_endpoint,
        SshAgentEndpoint::Environment {
            variable: "SSH_AUTH_SOCK".to_string(),
        }
    );
}

#[test]
fn enabling_allow_all_agent_forwarding_requires_fresh_confirmation() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        agent_allow_all_confirmed: true,
        agent_forwarding_config: nyaterm_core::SshAgentForwardingConfig {
            enabled: false,
            policy: SshAgentForwardingPolicy::All,
            ..Default::default()
        },
        ..connection_editor_state_with_secret_draft()
    });

    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::AgentForwarding,
    ));

    let editor = draft.expect("editor remains open");
    assert!(editor.agent_forwarding_config.enabled);
    assert!(!editor.agent_allow_all_confirmed);
}

#[test]
fn set_connection_editor_group_select_value_clears_group_draft() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        new_group_name: "scratch".to_string(),
        pending_group_name: Some("pending".to_string()),
        pending_group_parent_id: Some("parent".to_string()),
        focused_field: ConnectionEditorField::NewGroupName,
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::Group,
        Some("group-a".to_string()),
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.group_id.as_deref(), Some("group-a"));
    assert!(editor.new_group_name.is_empty());
    assert_eq!(editor.pending_group_name, None);
    assert_eq!(editor.pending_group_parent_id, None);
    assert_eq!(editor.focused_field, ConnectionEditorField::Name);
    assert_eq!(editor.error, None);
}

#[test]
fn ssh_profile_selection_preserves_explicit_terminal_type() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        terminal_type: Some(SshTerminalType::Ansi),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshProfile,
        Some("network_device".to_string()),
    ));

    let editor = draft.as_ref().expect("editor remains open");
    assert_eq!(editor.ssh_profile, SshProfile::NetworkDevice);
    assert_eq!(editor.terminal_type, Some(SshTerminalType::Ansi));

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshTerminalType,
        None,
    ));
    let editor = draft.expect("editor remains open");
    assert_eq!(editor.terminal_type, None);
    assert_eq!(
        nyaterm_core::resolve_ssh_terminal_type(editor.ssh_profile, editor.terminal_type),
        SshTerminalType::Vt100
    );
}

#[test]
fn ssh_algorithm_mode_fills_only_empty_custom_lists_and_clears_presets() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        ssh_algorithm_kex: vec!["future-kex".to_string()],
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshAlgorithmMode,
        Some("custom".to_string()),
    ));
    let editor = draft.as_ref().expect("editor remains open");
    let defaults = &nyaterm_transport::supported_ssh_algorithms().compatible;
    assert_eq!(editor.ssh_algorithm_kex, ["future-kex"]);
    assert_eq!(editor.ssh_algorithm_ciphers, defaults.ciphers);
    assert_eq!(editor.ssh_algorithm_macs, defaults.macs);
    assert_eq!(editor.ssh_algorithm_host_keys, defaults.host_keys);

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshAlgorithmMode,
        Some("secure".to_string()),
    ));
    let editor = draft.expect("editor remains open");
    assert_eq!(editor.ssh_algorithm_mode, "secure");
    assert!(editor.ssh_algorithm_kex.is_empty());
    assert!(editor.ssh_algorithm_ciphers.is_empty());
    assert!(editor.ssh_algorithm_macs.is_empty());
    assert!(editor.ssh_algorithm_host_keys.is_empty());
}

#[test]
fn ssh_algorithm_custom_edits_preserve_unknown_values_and_order() {
    let defaults = &nyaterm_transport::supported_ssh_algorithms().compatible;
    let first = defaults.kex[0].clone();
    let second = defaults.kex[1].clone();
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        ssh_algorithm_mode: "custom".to_string(),
        ssh_algorithm_kex: vec!["future-kex".to_string(), first.clone(), second.clone()],
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_ssh_algorithm_tab(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::Ciphers,
    ));
    assert!(move_connection_editor_ssh_algorithm(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        &first,
        1,
    ));
    assert_eq!(
        draft.as_ref().expect("editor").ssh_algorithm_kex,
        ["future-kex", second.as_str(), first.as_str()]
    );
    assert!(set_connection_editor_ssh_algorithm_enabled(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        "future-kex",
        false,
    ));
    assert_eq!(
        draft.as_ref().expect("editor").ssh_algorithm_kex,
        [second.as_str(), first.as_str()]
    );
    assert!(!move_connection_editor_ssh_algorithm(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        &second,
        -1,
    ));

    assert!(set_connection_editor_ssh_algorithm_enabled(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        &first,
        false,
    ));
    assert!(!set_connection_editor_ssh_algorithm_enabled(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        &second,
        false,
    ));
    assert!(!set_connection_editor_ssh_algorithm_enabled(
        &mut draft,
        ConnectionEditorSshAlgorithmTab::KeyExchange,
        "future-kex",
        true,
    ));
}

#[test]
fn recording_edits_preserve_advanced_compatibility_fields() {
    let expected_path = "logs/{session}.log".to_string();
    let expected_rotation = RecordingRotationPolicy::Size { max_bytes: 8192 };
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        recording: Some(ConnectionRecordingSettings {
            auto_start: Some(true),
            mode: Some(RecordingMode::Raw),
            path_template: Some(expected_path.clone()),
            include_timestamps: Some(false),
            rotation: Some(expected_rotation.clone()),
        }),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::RecordingAutoStart,
        Some("off".into()),
    ));
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::RecordingMode,
        Some("transcript".to_string()),
    ));

    let recording = draft
        .as_ref()
        .and_then(|editor| editor.recording.as_ref())
        .expect("connection override remains enabled");
    assert_eq!(recording.auto_start, Some(false));
    assert_eq!(recording.mode, Some(RecordingMode::Transcript));
    assert_eq!(
        recording.path_template.as_deref(),
        Some(expected_path.as_str())
    );
    assert_eq!(recording.include_timestamps, Some(false));
    assert_eq!(recording.rotation, Some(expected_rotation));
    for field in [
        ConnectionEditorSelect::RecordingMode,
        ConnectionEditorSelect::RecordingAutoStart,
    ] {
        assert!(set_connection_editor_select_value(
            &mut draft,
            field,
            Some("inherit".into())
        ));
    }
    let overrides = draft.as_ref().unwrap().recording.as_ref().unwrap();
    assert_eq!(overrides.auto_start, None);
    assert_eq!(overrides.mode, None);
    assert_eq!(
        overrides.path_template.as_deref(),
        Some(expected_path.as_str())
    );

    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RecordingUseGlobal,
    ));
    assert_eq!(draft.expect("editor remains open").recording, None);
}

#[test]
fn editor_tags_trim_deduplicate_remove_and_keep_draft_fields_independent() {
    let mut editor = connection_editor_state_with_secret_draft();
    editor.new_tag = " production ".into();
    assert!(editor.add_tag());
    assert_eq!(editor.tags, ["production"]);
    assert!(editor.new_tag.is_empty());
    editor.new_tag = "production".into();
    assert!(!editor.add_tag());
    editor.new_tag = "  ".into();
    assert!(!editor.add_tag());
    editor.new_tag = "gpu".into();
    assert!(editor.add_tag());
    assert!(!editor.remove_tag("missing"));
    assert!(editor.remove_tag("production"));
    assert_eq!(editor.tags, ["gpu"]);
    assert_eq!(editor.password.expose_secret(), "draft-secret");
}

#[test]
fn switching_password_sources_preserves_the_direct_password_and_saved_reference() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        password_id: Some("saved-password".to_string()),
        ..connection_editor_state_with_secret_draft()
    });
    for source in [
        ConnectionEditorPasswordSource::Saved,
        ConnectionEditorPasswordSource::Ask,
        ConnectionEditorPasswordSource::Direct,
    ] {
        assert!(set_connection_editor_password_source(
            &mut draft, source, true
        ));
        let editor = draft.as_ref().unwrap();
        assert_eq!(editor.password_source, source);
        assert_eq!(editor.password.expose_secret(), "draft-secret");
        assert_eq!(editor.existing_password.as_deref(), Some("existing-secret"));
        assert_eq!(editor.password_id.as_deref(), Some("saved-password"));
    }
}

#[test]
fn set_connection_editor_kind_updates_default_ports_and_clears_error() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        port: "22".to_string(),
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(set_connection_editor_kind(
        &mut draft,
        ConnectionKindTab::Telnet
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.kind, ConnectionKindTab::Telnet);
    assert_eq!(editor.port, "23");
    assert_eq!(editor.focused_field, ConnectionEditorField::Name);
    assert_eq!(editor.error, None);

    let mut draft = Some(editor);
    assert!(set_connection_editor_kind(
        &mut draft,
        ConnectionKindTab::Ftp
    ));
    assert_eq!(draft.as_ref().unwrap().port, "21");
}

#[test]
fn commit_connection_editor_new_group_requires_non_empty_name() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        new_group_name: "  ".to_string(),
        error: None,
        ..connection_editor_state_with_secret_draft()
    });

    assert!(commit_connection_editor_new_group(
        &mut draft,
        "Group name is required".to_string()
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.error.as_deref(), Some("Group name is required"));
    assert_eq!(editor.pending_group_name, None);
}

#[test]
fn commit_connection_editor_new_group_captures_parent_and_clears_draft() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        group_id: Some("parent".to_string()),
        new_group_name: "  staging  ".to_string(),
        focused_field: ConnectionEditorField::NewGroupName,
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(commit_connection_editor_new_group(
        &mut draft,
        "Group name is required".to_string()
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.pending_group_name.as_deref(), Some("staging"));
    assert_eq!(editor.pending_group_parent_id.as_deref(), Some("parent"));
    assert_eq!(editor.group_id, None);
    assert!(editor.new_group_name.is_empty());
    assert_eq!(editor.focused_field, ConnectionEditorField::Name);
    assert_eq!(editor.error, None);
}

#[test]
fn toggle_connection_editor_raw_tcp_preserves_enter_mode() {
    for enter_mode in ["cr", "lf", "crlf"] {
        let mut draft = Some(ConnectionEditorState {
            android_usb: false,
            android_mtp: false,
            android_unsupported: false,
            android_screen: Default::default(),
            raw_tcp_cli: false,
            telnet_enter_mode: enter_mode.to_string(),
            error: Some("stale validation".to_string()),
            ..connection_editor_state_with_secret_draft()
        });

        for expected_raw in [true, false] {
            assert!(toggle_connection_editor_flag(
                &mut draft,
                ConnectionEditorToggle::RawTcp
            ));
            let editor = draft.as_ref().expect("editor remains open");
            assert_eq!(editor.raw_tcp_cli, expected_raw);
            assert_eq!(editor.telnet_enter_mode, enter_mode);
            assert_eq!(editor.error, None);
        }
    }
}

#[test]
fn toggle_connection_editor_rdp_key_exchange_leaves_the_other_rdp_settings_alone() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    let baseline_security = draft.as_ref().expect("draft").rdp_security.clone();
    let baseline_display = draft.as_ref().expect("draft").rdp_display.clone();

    for expected in [true, false] {
        assert!(toggle_connection_editor_flag(
            &mut draft,
            ConnectionEditorToggle::RdpSwapControlCommand
        ));
        let editor = draft.as_ref().expect("editor remains open");
        assert_eq!(editor.rdp_swap_control_command, expected);
        assert_eq!(editor.rdp_security, baseline_security);
        assert_eq!(editor.rdp_display, baseline_display);
    }
}

#[test]
fn toggle_connection_editor_administrative_session_leaves_nla_alone() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    let baseline_nla = draft.as_ref().expect("draft").rdp_security.use_nla;
    let baseline_policy = draft
        .as_ref()
        .expect("draft")
        .rdp_security
        .certificate_policy
        .clone();

    for expected in [true, false] {
        assert!(toggle_connection_editor_flag(
            &mut draft,
            ConnectionEditorToggle::RdpAdministrativeSession
        ));
        let editor = draft.as_ref().expect("editor remains open");
        assert_eq!(editor.rdp_security.administrative_session, expected);
        assert_eq!(
            editor.rdp_security.use_nla, baseline_nla,
            "the console-session switch must not move NLA"
        );
        assert_eq!(editor.rdp_security.certificate_policy, baseline_policy);
    }
}

#[test]
fn connection_editor_credential_overlay_closes_competing_popups() {
    let cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let mut owner = connection_editor_owner(&cx);
    assert!(owner.set_icon_picker_open(true));

    assert!(owner.set_credential_overlay(Some(ConnectionEditorCredentialOverlay::Passwords)));
    assert_eq!(
        owner.credential_overlay(),
        Some(ConnectionEditorCredentialOverlay::Passwords)
    );
    assert!(!owner.icon_picker_is_open());
    assert!(!owner.group_select_is_open());

    assert!(owner.set_credential_overlay(None));
    assert_eq!(owner.credential_overlay(), None);
}

#[test]
fn insert_connection_editor_description_newline_only_when_description_focused() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        focused_field: ConnectionEditorField::Description,
        description: "first".to_string(),
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(insert_connection_editor_description_newline(&mut draft));

    let editor = draft.as_ref().expect("editor remains open");
    assert_eq!(editor.description, "first\n");
    assert_eq!(editor.error, None);

    draft.as_mut().expect("editor remains open").focused_field = ConnectionEditorField::Name;
    assert!(!insert_connection_editor_description_newline(&mut draft));
}

#[test]
fn set_connection_editor_error_updates_active_draft() {
    let mut draft = Some(connection_editor_state_with_secret_draft());

    assert!(set_connection_editor_error(
        &mut draft,
        "SSH host is required".to_string()
    ));

    assert_eq!(
        draft.and_then(|editor| editor.error),
        Some("SSH host is required".to_string())
    );
}

#[test]
fn apply_connection_editor_paths_update_field_and_clear_error() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        error: Some("stale validation".to_string()),
        ..connection_editor_state_with_secret_draft()
    });

    assert!(apply_connection_editor_shell_path(
        &mut draft,
        "/bin/zsh".to_string()
    ));
    assert!(apply_connection_editor_working_dir(
        &mut draft,
        "/home/kang".to_string()
    ));

    let editor = draft.expect("editor remains open");
    assert_eq!(editor.shell_path, "/bin/zsh");
    assert_eq!(editor.working_dir, "/home/kang");
    assert_eq!(editor.error, None);
}

#[test]
fn connection_editor_password_can_be_revealed_and_is_masked_again_when_reopened() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let draft = connection_editor_state_with_secret_draft();
        app.connection_state.begin_editor(draft.clone());
        app.connection_state.build_editor_fields(cx);
        let field = app.connection_state.editor_fields()[&ConnectionEditorField::Password].clone();
        assert!(field.read(cx).is_masked());
        assert_eq!(field.read(cx).value(cx), draft.password.expose_secret());

        field.update(cx, |state, cx| state.set_masked(!state.is_masked(), cx));
        assert!(!field.read(cx).is_masked());
        assert_eq!(field.read(cx).value(cx), draft.password.expose_secret());
        field.update(cx, |state, cx| state.set_masked(!state.is_masked(), cx));
        assert!(field.read(cx).is_masked());
        field.update(cx, |state, cx| state.set_masked(!state.is_masked(), cx));

        app.connection_state.hide_editor_secrets(cx);
        assert!(field.read(cx).is_masked());
        assert_eq!(field.read(cx).value(cx), draft.password.expose_secret());
        for mode in ["key", "agent", "none", "password"] {
            field.update(cx, |state, cx| state.set_masked(false, cx));
            app.set_connection_editor_select_value(
                ConnectionEditorSelect::Authentication,
                Some(mode),
                cx,
            );
            assert!(field.read(cx).is_masked());
            assert_eq!(field.read(cx).value(cx), draft.password.expose_secret());
            assert_eq!(
                app.connection_state
                    .active_editor_draft()
                    .unwrap()
                    .password_edit,
                draft.password_edit
            );
        }
        field.update(cx, |state, cx| state.set_masked(false, cx));
        app.set_connection_editor_select_value(ConnectionEditorSelect::SshKey, None, cx);
        assert!(field.read(cx).is_masked());
        field.update(cx, |state, cx| state.set_masked(false, cx));
        app.set_connection_editor_section(crate::models::ConnectionEditorSection::Network, cx);
        assert!(field.read(cx).is_masked());
        assert_eq!(field.read(cx).value(cx), draft.password.expose_secret());

        app.close_connection_editor(cx);
        app.connection_state.begin_editor(draft.clone());
        app.connection_state.build_editor_fields(cx);
        let reopened = &app.connection_state.editor_fields()[&ConnectionEditorField::Password];
        assert!(reopened.read(cx).is_masked());
        assert_eq!(reopened.read(cx).value(cx), draft.password.expose_secret());
    });
}

#[test]
fn connection_password_input_replaces_or_removes_the_existing_secret_without_trimming() {
    use crate::models::ConnectionPasswordEdit;

    for kind in [
        ConnectionKindTab::Ssh,
        ConnectionKindTab::Telnet,
        ConnectionKindTab::Rdp,
        ConnectionKindTab::Vnc,
    ] {
        let mut draft = ConnectionEditorState {
            android_usb: false,
            android_mtp: false,
            android_unsupported: false,
            android_screen: Default::default(),
            kind,
            password_edit: ConnectionPasswordEdit::Keep,
            password: Default::default(),
            ..connection_editor_state_with_secret_draft()
        };
        for text in [" new ", "", "  ", ""] {
            set_connection_editor_field_text(
                &mut draft,
                ConnectionEditorField::Password,
                text.to_string(),
            );
            assert_eq!(draft.password.expose_secret(), text);
            assert_eq!(
                draft.password_edit,
                if text.is_empty() {
                    ConnectionPasswordEdit::Remove
                } else {
                    ConnectionPasswordEdit::Replace
                }
            );
            assert_eq!(draft.existing_password.as_deref(), Some("existing-secret"));
        }
    }
}

#[test]
fn working_directory_placeholder_tracks_connection_kind_and_mtp_mode() {
    use super::editor_logic::ConnectionEditorPlaceholder::{I18n, Literal};
    use super::editor_logic::editor_field_seeds;

    let mut draft = connection_editor_state_with_secret_draft();
    for (kind, mtp, expected) in [
        (
            ConnectionKindTab::Adb,
            false,
            I18n("android.directoryPlaceholder"),
        ),
        (ConnectionKindTab::Adb, true, Literal("/")),
        (
            ConnectionKindTab::Local,
            true,
            I18n("dialog.workingDirPlaceholder"),
        ),
    ] {
        draft.kind = kind;
        draft.android_mtp = mtp;
        let (_, _, _, placeholder) = editor_field_seeds(&draft)
            .into_iter()
            .find(|(field, ..)| *field == ConnectionEditorField::WorkingDir)
            .unwrap();
        assert_eq!(placeholder, expected);
    }
}

#[test]
fn stored_password_placeholder_is_fixed_and_disappears_when_deleted_or_replaced() {
    use super::editor_logic::{ConnectionEditorPlaceholder, editor_field_seeds};
    use crate::models::ConnectionPasswordEdit;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        for kind in [
            ConnectionKindTab::Ssh,
            ConnectionKindTab::Telnet,
            ConnectionKindTab::Rdp,
            ConnectionKindTab::Vnc,
        ] {
            for stored in ["short", "a much longer stored ciphertext"] {
                let draft = ConnectionEditorState {
                    android_usb: false,
                    android_mtp: false,
                    android_unsupported: false,
                    android_screen: Default::default(),
                    kind,
                    password_source: ConnectionEditorPasswordSource::Direct,
                    password_edit: ConnectionPasswordEdit::Keep,
                    password: Default::default(),
                    existing_password: Some(stored.into()),
                    existing_password_locked: true,
                    ..connection_editor_state_with_secret_draft()
                };
                let (_, value, _, placeholder) = editor_field_seeds(&draft)
                    .into_iter()
                    .find(|(field, _, _, _)| *field == ConnectionEditorField::Password)
                    .unwrap();
                assert!(value.is_empty());
                assert!(matches!(
                    placeholder,
                    ConnectionEditorPlaceholder::Literal("••••••••")
                ));
                app.connection_state.begin_editor(draft);
                app.connection_state.build_editor_fields(cx);
                assert_eq!(
                    app.connection_state.editor_password_placeholder(),
                    "••••••••"
                );
                assert!(!app.connection_state.editor_password_is_draft());
                let input =
                    app.connection_state.editor_fields()[&ConnectionEditorField::Password].clone();
                assert!(input.read(cx).value(cx).is_empty());
                assert!(app.connection_state.delete_editor_stored_password(cx));
                assert_eq!(
                    app.connection_state.editor_password_placeholder(),
                    nyaterm_i18n::t!("authForm.connectionPasswordEnter")
                );
                assert!(app.connection_state.editor_password_is_draft());
                assert!(input.read(cx).value(cx).is_empty());
                assert!(!app.connection_state.delete_editor_stored_password(cx));
                let draft = app.connection_state.active_editor_draft().unwrap();
                assert_eq!(draft.password_edit, ConnectionPasswordEdit::Remove);
                assert_eq!(draft.existing_password.as_deref(), Some(stored));

                app.connection_state
                    .set_editor_field_text(ConnectionEditorField::Password, " replacement ".into());
                app.connection_state.sync_editor_password_input(cx);
                assert!(app.connection_state.editor_password_is_draft());
                assert_eq!(input.read(cx).value(cx), " replacement ");
                let draft = app.connection_state.active_editor_draft().unwrap();
                assert_eq!(draft.password_edit, ConnectionPasswordEdit::Replace);
                assert_eq!(draft.existing_password.as_deref(), Some(stored));
            }
        }
    });
}

#[test]
fn connection_password_removal_survives_submission_and_can_be_replaced() {
    use crate::models::ConnectionPasswordEdit;
    use nyaterm_ui::NyaInputEvent;

    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.connection_state
            .begin_editor(connection_editor_state_with_secret_draft());
        app.connection_state.build_editor_fields(cx);
        app.connection_state
            .set_editor_password_edit(ConnectionPasswordEdit::Remove, cx);
        let input = &app.connection_state.editor_fields()[&ConnectionEditorField::Password];
        assert!(input.read(cx).value(cx).is_empty());
        assert!(input.read(cx).is_masked());
        input.update(cx, |_, cx| cx.emit(NyaInputEvent::Submitted(String::new())));
    });
    cx.update_entity(&app, |app, cx| {
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Remove);
        assert!(draft.password.is_empty());
        assert_eq!(draft.existing_password.as_deref(), Some("existing-secret"));
        app.connection_state
            .set_editor_password_edit(ConnectionPasswordEdit::Keep, cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Keep);
        assert!(draft.password.is_empty());
        assert_eq!(draft.existing_password.as_deref(), Some("existing-secret"));

        app.connection_state
            .set_editor_password_edit(ConnectionPasswordEdit::Remove, cx);
        let input = &app.connection_state.editor_fields()[&ConnectionEditorField::Password];
        input.update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Changed(" new ".to_string()))
        });
    });
    cx.update_entity(&app, |app, cx| {
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Replace);
        assert_eq!(draft.password.expose_secret(), " new ");
        let input = &app.connection_state.editor_fields()[&ConnectionEditorField::Password];
        input.update(cx, |_, cx| cx.emit(NyaInputEvent::Changed(String::new())));
    });
    cx.update_entity(&app, |app, _| {
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Remove);
        assert!(draft.password.is_empty());
    });
}

#[test]
fn password_reveal_keeps_edit_intent_and_rejects_replies_after_changes_or_lock() {
    use crate::models::ConnectionPasswordEdit;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        for change in ["typing", "account", "close", "lock", "kind"] {
            let mut draft = connection_editor_state_with_secret_draft();
            draft.password_edit = ConnectionPasswordEdit::Keep;
            draft.password = Default::default();
            draft.existing_password_locked = true;
            app.connection_state.begin_editor(draft);
            app.connection_state.build_editor_fields(cx);
            let token = app.connection_state.begin_editor_password_reveal().unwrap();
            match change {
                "typing" => app
                    .connection_state
                    .set_editor_field_text(ConnectionEditorField::Password, "new".into()),
                "account" => {
                    app.connection_state.set_editor_select_value(
                        ConnectionEditorSelect::Account,
                        Some("other".into()),
                    );
                }
                "close" => app.close_connection_editor(cx),
                "lock" => app.connection_state.clear_editor_secrets(cx),
                _ => {
                    app.connection_state.set_editor_kind(ConnectionKindTab::Rdp);
                }
            }
            assert!(!app.connection_state.editor_password_request_matches(token));
            app.connection_state.complete_editor_password_reveal(
                token,
                Ok(Some("stale".into())),
                cx,
            );
            if let Some(draft) = app.connection_state.active_editor_draft() {
                assert_ne!(draft.password.expose_secret(), "stale");
            }
        }
        let mut draft = connection_editor_state_with_secret_draft();
        draft.password_edit = ConnectionPasswordEdit::Keep;
        draft.password = Default::default();
        draft.existing_password_locked = true;
        app.connection_state.begin_editor(draft);
        app.connection_state.build_editor_fields(cx);
        let token = app.connection_state.begin_editor_password_reveal().unwrap();
        app.connection_state
            .complete_editor_password_reveal(token, Err("unreadable".into()), cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Keep);
        assert_eq!(draft.existing_password.as_deref(), Some("existing-secret"));
        assert!(draft.error.is_some());
        let token = app.connection_state.begin_editor_password_reveal().unwrap();
        app.connection_state.complete_editor_password_reveal(
            token,
            Ok(Some("original".into())),
            cx,
        );
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_edit, ConnectionPasswordEdit::Keep);
        assert_eq!(draft.password.expose_secret(), "original");
        assert!(
            !app.connection_state.editor_fields()[&ConnectionEditorField::Password]
                .read(cx)
                .is_masked()
        );
        app.connection_state.clear_editor_secrets(cx);
        assert!(app.connection_state.editor_password_can_delete_stored());
        assert!(app.connection_state.delete_editor_stored_password(cx));
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .password_edit,
            ConnectionPasswordEdit::Remove
        );
    });
}

#[test]
fn account_password_reveal_is_readonly_and_does_not_become_a_connection_password() {
    use crate::models::ConnectionPasswordEdit;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let mut draft = connection_editor_state_with_secret_draft();
        draft.account_id = Some("account".into());
        draft.password_source = ConnectionEditorPasswordSource::Saved;
        draft.password_edit = ConnectionPasswordEdit::Keep;
        app.connection_state.begin_editor(draft);
        app.connection_state.build_editor_fields(cx);
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Password, "forbidden".into());
        assert!(!app.connection_state.editor_password_can_delete_stored());
        let token = app.connection_state.begin_editor_password_reveal().unwrap();
        app.connection_state.complete_editor_password_reveal(
            token,
            Ok(Some("account secret".into())),
            cx,
        );
        assert_eq!(
            app.connection_state.editor_fields()[&ConnectionEditorField::Password]
                .read(cx)
                .value(cx),
            "account secret"
        );
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .password
                .expose_secret(),
            "draft-secret"
        );
        app.connection_state
            .set_editor_select_value(ConnectionEditorSelect::Account, None);
        app.connection_state
            .set_editor_password_source(ConnectionEditorPasswordSource::Direct);
        app.connection_state.sync_editor_password_input(cx);
        assert_eq!(
            app.connection_state.editor_fields()[&ConnectionEditorField::Password]
                .read(cx)
                .value(cx),
            "draft-secret"
        );
    });
}

#[test]
fn connection_path_pickers_update_existing_inputs_and_preserve_them_on_cancel() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.connection_state
            .begin_editor(connection_editor_state_with_secret_draft());
        app.connection_state.build_editor_fields(cx);
    });

    type PathPicker = fn(&mut NyaTermApp, &mut gpui::Context<NyaTermApp>);
    for (field, directories, prompt) in [
        (
            ConnectionEditorField::ShellPath,
            false,
            NyaTermApp::prompt_connection_editor_shell_path as PathPicker,
        ),
        (
            ConnectionEditorField::WorkingDir,
            true,
            NyaTermApp::prompt_connection_editor_working_dir as PathPicker,
        ),
        (
            ConnectionEditorField::RdpCustomDrivePath,
            true,
            NyaTermApp::prompt_connection_editor_custom_drive_path as PathPicker,
        ),
    ] {
        let input = cx.update_entity(&app, |app, _| {
            app.connection_state.editor_fields()[&field].clone()
        });
        let selected = PathBuf::from("C:\\selected path");
        for response in [Some(vec![selected.clone()]), None] {
            cx.update_entity(&app, prompt);
            cx.platform().simulate_path_prompt_response(|options| {
                assert_eq!(options.directories, directories);
                assert_eq!(options.files, !directories);
                assert!(!options.multiple);
                response
            });
            cx.run_until_parked();

            cx.update_entity(&app, |app, cx| {
                let draft = app.connection_state.active_editor_draft().unwrap();
                let value = match field {
                    ConnectionEditorField::ShellPath => draft.shell_path,
                    ConnectionEditorField::WorkingDir => draft.working_dir,
                    ConnectionEditorField::RdpCustomDrivePath => {
                        draft.rdp_redirection.custom_drive_path.clone()
                    }
                    _ => unreachable!(),
                };
                assert_eq!(value, selected.display().to_string());
                assert_eq!(app.connection_state.editor_fields()[&field], input);
                assert_eq!(input.read(cx).value(cx), value);
            });
        }
    }
}

#[test]
fn set_connection_group_editor_error_updates_active_draft() {
    let mut draft = Some(ConnectionGroupEditorState {
        mode: ConnectionGroupEditorMode::Create,
        id: None,
        name: String::new(),
        parent_id: None,
        error: None,
    });

    assert!(set_connection_group_editor_error(
        &mut draft,
        "Folder name is required".to_string()
    ));

    assert_eq!(
        draft.and_then(|editor| editor.error),
        Some("Folder name is required".to_string())
    );
}

#[test]
fn network_group_editor_name_updates_name_and_clears_error() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Tunnels,
        id: Some("group-a".to_string()),
        name: "prod".to_string(),
        error: Some("stale validation".to_string()),
    });

    assert!(set_network_group_editor_name(
        &mut group_editor,
        "staging".to_string()
    ));

    let editor = group_editor.expect("network group editor remains open");
    assert_eq!(editor.name, "staging");
    assert_eq!(editor.error, None);
}

#[test]
fn set_network_group_editor_error_updates_active_draft() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Proxies,
        id: None,
        name: String::new(),
        error: None,
    });

    assert!(set_network_group_editor_error(
        &mut group_editor,
        "Group name is required".to_string()
    ));

    assert_eq!(
        group_editor.and_then(|editor| editor.error),
        Some("Group name is required".to_string())
    );
}

#[test]
fn network_tunnel_editor_field_filters_ports_and_clears_error() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        focused_field: NetworkTunnelEditorField::Name,
        listen_port: String::new(),
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    assert!(set_network_tunnel_editor_field(
        &mut tunnel_editor,
        NetworkTunnelEditorField::ListenPort,
        "8x0".to_string(),
    ));

    let editor = tunnel_editor.expect("tunnel editor remains open");
    assert_eq!(editor.listen_port, "80");
    assert_eq!(editor.error, None);
}

#[test]
fn network_tunnel_type_selection_resets_hidden_dynamic_focus() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        tunnel_type: "remote".to_string(),
        focused_field: NetworkTunnelEditorField::TargetPort,
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    assert_eq!(
        set_network_tunnel_type(&mut tunnel_editor, "dynamic").as_deref(),
        Some("dynamic")
    );

    let editor = tunnel_editor.expect("tunnel editor remains open");
    assert_eq!(editor.tunnel_type, "dynamic");
    assert_eq!(editor.focused_field, NetworkTunnelEditorField::ListenPort);
    assert_eq!(editor.error, None);
}

#[test]
fn network_tunnel_selects_connection_group_and_flags() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        connection_id: Some("conn-a".to_string()),
        group_id: None,
        auto_open: false,
        bind_address: "0.0.0.0".to_string(),
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    assert!(set_network_tunnel_connection(
        &mut tunnel_editor,
        Some("conn-b".to_string()),
    ));
    assert!(set_network_tunnel_group(
        &mut tunnel_editor,
        Some("group-a".to_string()),
    ));
    assert!(set_network_tunnel_editor_field(
        &mut tunnel_editor,
        NetworkTunnelEditorField::BindAddress,
        "192.168.1.20".to_string(),
    ));
    assert_eq!(
        toggle_network_tunnel_auto_open(&mut tunnel_editor),
        Some(true)
    );

    let editor = tunnel_editor.expect("tunnel editor remains open");
    assert_eq!(editor.connection_id.as_deref(), Some("conn-b"));
    assert_eq!(editor.group_id.as_deref(), Some("group-a"));
    assert_eq!(editor.bind_address, "192.168.1.20");
    assert!(editor.auto_open);
    assert_eq!(editor.error, None);
}

#[test]
fn network_proxy_editor_field_filters_port_and_preserves_password_draft() {
    let mut proxy_editor = Some(NetworkProxyEditorState {
        focused_field: NetworkProxyEditorField::Port,
        port: String::new(),
        password: "draft-password".to_string().into(),
        existing_password: Some("existing-password".to_string().into()),
        error: Some("stale validation".to_string()),
        ..network_proxy_editor("proxy-a")
    });

    assert!(set_network_proxy_editor_field(
        &mut proxy_editor,
        NetworkProxyEditorField::Port,
        "1x2".to_string(),
    ));

    let editor = proxy_editor.expect("proxy editor remains open");
    assert_eq!(editor.port, "12");
    assert_eq!(editor.password.expose_secret(), "draft-password");
    assert_eq!(
        editor.existing_password.as_deref(),
        Some("existing-password")
    );
    assert_eq!(editor.error, None);
}

#[test]
fn network_proxy_protocol_selection_resets_hidden_focus() {
    let mut proxy_editor = Some(NetworkProxyEditorState {
        protocol: "http".to_string(),
        focused_field: NetworkProxyEditorField::Password,
        error: Some("stale validation".to_string()),
        ..network_proxy_editor("proxy-a")
    });

    assert_eq!(
        set_network_proxy_protocol(&mut proxy_editor, "proxycommand").as_deref(),
        Some("proxycommand")
    );

    let editor = proxy_editor.expect("proxy editor remains open");
    assert_eq!(editor.protocol, "proxycommand");
    assert_eq!(editor.focused_field, NetworkProxyEditorField::Command);
    assert_eq!(editor.error, None);
}

#[test]
fn remove_network_item_references_clears_only_matching_tab_and_id() {
    let mut tunnel_editor = Some(network_tunnel_editor("one"));
    let mut proxy_editor = Some(network_proxy_editor("one"));

    remove_network_item_references(
        &mut tunnel_editor,
        &mut proxy_editor,
        NetworkTab::Tunnels,
        "one",
    );

    assert_eq!(tunnel_editor, None);
    assert_eq!(proxy_editor, Some(network_proxy_editor("one")));
}

#[test]
fn remove_network_group_references_clears_matching_group_state() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Tunnels,
        id: Some("group-a".to_string()),
        name: "Group A".to_string(),
        error: Some("stale".to_string()),
    });
    let mut expanded_sections = HashSet::from([
        "tunnel:group-a".to_string(),
        "proxy:group-a".to_string(),
        "tunnel:group-b".to_string(),
    ]);

    remove_network_group_references(
        &mut group_editor,
        &mut expanded_sections,
        NetworkTab::Tunnels,
        "group-a",
    );

    assert_eq!(group_editor, None);
    assert_eq!(
        expanded_sections,
        HashSet::from(["proxy:group-a".to_string(), "tunnel:group-b".to_string()])
    );
}

#[test]
fn remove_network_group_and_item_references_clears_deleted_child_state() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Proxies,
        id: Some("group-a".to_string()),
        name: "Group A".to_string(),
        error: None,
    });
    let mut expanded_sections = HashSet::from(["proxy:group-a".to_string()]);
    let mut tunnel_editor = Some(network_tunnel_editor("proxy-a"));
    let mut proxy_editor = Some(network_proxy_editor("proxy-a"));

    remove_network_group_references(
        &mut group_editor,
        &mut expanded_sections,
        NetworkTab::Proxies,
        "group-a",
    );
    remove_network_item_references(
        &mut tunnel_editor,
        &mut proxy_editor,
        NetworkTab::Proxies,
        "proxy-a",
    );

    assert_eq!(group_editor, None);
    assert!(expanded_sections.is_empty());
    assert_eq!(proxy_editor, None);
    assert_eq!(tunnel_editor, Some(network_tunnel_editor("proxy-a")));
}

#[test]
fn clear_network_tunnel_editor_closes_active_draft() {
    let mut tunnel_editor = Some(network_tunnel_editor("tunnel-a"));

    clear_network_tunnel_editor(&mut tunnel_editor);

    assert_eq!(tunnel_editor, None);
}

#[test]
fn set_network_tunnel_editor_error_updates_active_editor() {
    let mut tunnel_editor = Some(network_tunnel_editor("tunnel-a"));

    assert!(set_network_tunnel_editor_error(
        &mut tunnel_editor,
        "Tunnel name is required".to_string()
    ));

    assert_eq!(
        tunnel_editor.and_then(|editor| editor.error),
        Some("Tunnel name is required".to_string())
    );
}

#[test]
fn clear_network_proxy_editor_clears_secret_draft() {
    let mut proxy_editor = Some(network_proxy_editor("proxy-a"));

    clear_network_proxy_editor(&mut proxy_editor);

    assert_eq!(proxy_editor, None);
}

#[test]
fn set_network_proxy_editor_error_updates_active_editor() {
    let mut proxy_editor = Some(network_proxy_editor("proxy-a"));

    assert!(set_network_proxy_editor_error(
        &mut proxy_editor,
        "Proxy host is required".to_string()
    ));

    assert_eq!(
        proxy_editor.and_then(|editor| editor.error),
        Some("Proxy host is required".to_string())
    );
}

fn cache_test_app(cx: &mut TestAppContext) -> gpui::Entity<NyaTermApp> {
    let root = unique_test_dir("connection-list-cache");
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.clone(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
}

#[test]
fn asset_snapshots_reuse_records_and_invalidate_for_catalog_and_view_changes() {
    use nyaterm_core::assets::{AssetDisplayLabels, AssetFilterKey, AssetRecord, AssetSortKey};
    use std::sync::Arc;

    fn records(
        app: &mut NyaTermApp,
        labels: &AssetDisplayLabels,
        root: &str,
    ) -> Arc<[AssetRecord]> {
        app.start_workspace.records(
            app.connection_state.catalog_revisions(),
            app.connection_state.connections(),
            app.connection_state.groups(),
            labels,
            root,
        )
    }

    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    seed_cached_connections(&mut cx, &app);
    cx.update_entity(&app, |app, cx| {
        let labels = AssetDisplayLabels::default();
        let first = records(app, &labels, "Assets");
        assert_eq!(first.len(), 3);
        assert!(Arc::ptr_eq(&first, &records(app, &labels, "Assets")));
        app.start_workspace.cycle_sort(AssetSortKey::Name);
        let sorted = records(app, &labels, "Assets");
        assert!(!Arc::ptr_eq(&first, &sorted));
        assert_eq!(sorted[0].connection.name, "Child");
        app.start_workspace.search_field().update(cx, |_, cx| {
            cx.emit(nyaterm_ui::NyaInputEvent::Changed("Child".to_string()));
        });
    });
    cx.update_entity(&app, |app, _| {
        let labels = AssetDisplayLabels::default();
        let searched = records(app, &labels, "Assets");
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].connection.id, "child");
        app.start_workspace
            .toggle_filter(AssetFilterKey::Tag("missing".to_string()));
        assert!(records(app, &labels, "Assets").is_empty());
        app.start_workspace.clear_filters();
        let before = records(app, &labels, "Assets");
        let mut connections = app.connection_state.connections().to_vec();
        connections
            .iter_mut()
            .find(|connection| connection.id == "child")
            .unwrap()
            .name = "Child updated".to_string();
        let mut groups = app.connection_state.groups().to_vec();
        groups[0].name = "Renamed".to_string();
        app.connection_state.replace_loaded(connections, groups);
        let after = records(app, &labels, "Assets");
        assert!(!Arc::ptr_eq(&before, &after));
        assert_eq!(after[0].connection.name, "Child updated");
        assert!(after[0].group_path.contains("Renamed"));
        let localized = records(app, &labels, "Localized root");
        assert!(localized[0].group_path.starts_with("Localized root"));
        let mut translated = labels.clone();
        translated.none = "Nothing".to_string();
        assert!(!Arc::ptr_eq(
            &localized,
            &records(app, &translated, "Localized root")
        ));
    });
}

fn seed_cached_connections(cx: &mut TestAppContext, app: &gpui::Entity<NyaTermApp>) {
    let connections = vec![
        saved_connection("root", "Root", None, 0),
        saved_connection("parent", "Parent", Some("parent-group"), 1),
        saved_connection("child", "Child", Some("child-group"), 0),
    ];
    let groups = vec![
        group("parent-group", "Parent Group", None, 0),
        group("child-group", "Child Group", Some("parent-group"), 0),
    ];
    cx.update_entity(app, |app, _| {
        app.connection_state.replace_loaded(connections, groups);
        app.connection_state
            .expand_list_group("parent-group".to_string());
        app.connection_state
            .expand_list_group("child-group".to_string());
    });
}

fn unique_test_dir(label: &str) -> PathBuf {
    // A uuid rather than a clock reading: these tests run in parallel and
    // Windows' ~15ms clock granularity lets a nanosecond timestamp repeat, which
    // would share one config dir and so one settings database.
    std::env::temp_dir().join(format!("nyaterm-{label}-{}-{}", std::process::id(), uuid()))
}

fn saved_connection(
    id: &str,
    name: &str,
    group_id: Option<&str>,
    sort_order: i32,
) -> SavedConnection {
    SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: id.to_string(),
        name: name.to_string(),
        config: ConnectionType::LocalTerminal {
            shell_path: String::new(),
            shell_args: String::new(),
            working_dir: None,
            ai_execution_profile: AiExecutionProfile::Auto,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: group_id.map(ToOwned::to_owned),
        description: None,
        tree_order: None,
        sort_order,
        icon: None,
        icon_auto_detect: None,
        auth: None,
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    }
}

fn group(id: &str, name: &str, parent_id: Option<&str>, sort_order: i32) -> Group {
    Group {
        id: id.to_string(),
        name: name.to_string(),
        parent_id: parent_id.map(ToOwned::to_owned),
        tree_order: None,
        sort_order,
        created_at_ms: None,
        updated_at_ms: None,
    }
}

fn connection_editor_state_with_secret_draft() -> ConnectionEditorState {
    ConnectionEditorState {
        et: Default::default(),
        mosh: Default::default(),
        defaults_mode: false,
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        id: Some("conn".to_string()),
        kind: ConnectionKindTab::Ssh,
        name: "prod".to_string(),
        description: String::new(),
        tags: Vec::new(),
        new_tag: String::new(),
        icon: None,
        icon_auto_detect: true,
        group_id: None,
        new_group_name: String::new(),
        pending_group_name: None,
        pending_group_parent_id: None,
        host: "example.test".to_string(),
        port: "22".to_string(),
        browser_url: String::new(),
        browser_open_mode: "auto".to_string(),
        browser_allow_invalid_certificates: false,
        username: "root".to_string(),
        domain: String::new(),
        auth_mode: "password".to_string(),
        ftp_initial_directory: String::new(),
        ftp_local_initial_directory: String::new(),
        ftp_passive_mode: "auto".to_string(),
        ftp_filename_encoding_mode: "auto".to_string(),
        ftp_filename_encoding: "UTF-8".to_string(),
        ftp_ascii_mode: false,
        ftp_security_mode: "none".to_string(),
        ftp_tls_version: "auto".to_string(),
        ftp_connect_timeout_ms: "15000".to_string(),
        sftp_initial_directory: String::new(),
        sftp_local_initial_directory: String::new(),
        rdp_backend: "builtin".to_string(),
        rdp_security: Default::default(),
        rdp_display: Default::default(),
        rdp_clipboard: Default::default(),
        rdp_redirection: Default::default(),
        rdp_reconnect: Default::default(),
        rdp_swap_control_command: false,

        vnc_security: Default::default(),
        vnc_display: Default::default(),
        vnc_clipboard: Default::default(),
        vnc_reconnect: Default::default(),
        vnc_shared: true,
        vnc_view_only: false,
        spice: Default::default(),
        password_source: ConnectionEditorPasswordSource::Direct,
        password_id: None,
        account_id: None,
        username_source: nyaterm_core::ConnectionUsernameSource::Connection,
        password_source_touched: false,
        password_source_demoted: false,
        password_edit: crate::models::ConnectionPasswordEdit::Replace,
        field_errors: Default::default(),
        password: "draft-secret".to_string().into(),
        existing_password: Some("existing-secret".to_string().into()),
        existing_password_locked: false,
        key_id: None,
        otp_id: None,
        auto_fill_otp: false,
        proxy_id: None,
        proxy_jump_id: None,
        route: Default::default(),
        host_key_alias: None,
        x11_forwarding: false,
        dynamic_tab_title: false,
        agent_endpoint: Default::default(),
        agent_forwarding_config: Default::default(),
        agent_allow_all_confirmed: false,
        agent_forwarding_endpoint_index: 0,
        agent_auth_policy: Default::default(),
        agent_picker_purpose: Default::default(),
        agent_preview: None,
        agent_preview_loading: false,
        backspace_mode: "del".to_string(),
        encoding: "global".to_string(),
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp_enabled: true,
        sftp_compatibility_mode: false,
        sftp_cwd_follow_mode: "shell_integration".to_string(),
        sftp_shell_detection_timeout_ms: "3000".to_string(),
        sftp_pipeline_depth: None,
        sftp_extra: Default::default(),
        sftp_filename_encoding: "terminal".to_string(),
        ssh_algorithm_mode: "compatible".to_string(),
        ssh_algorithm_kex: Vec::new(),
        ssh_algorithm_ciphers: Vec::new(),
        ssh_algorithm_macs: Vec::new(),
        ssh_algorithm_host_keys: Vec::new(),
        ssh_algorithm_tab: ConnectionEditorSshAlgorithmTab::KeyExchange,
        local_ai_execution_profile: Default::default(),
        shell_path: String::new(),
        shell_args: String::new(),
        working_dir: String::new(),
        serial_port: String::new(),
        baud_rate: "115200".to_string(),
        serial_prompt_port: false,
        serial_prompt_baud_rate: false,
        data_bits: "8".to_string(),
        parity: "none".to_string(),
        flow_control: Default::default(),
        stop_bits: "1".to_string(),
        disable_raw_colors: false,
        raw_tcp_cli: false,
        telnet_enter_mode: "cr".to_string(),
        local_echo: false,
        local_line_edit: false,
        force_character_at_a_time: false,
        send_naws: true,
        send_sga: true,
        telnet_auto_login_enabled: true,
        telnet_auto_login_send_wake_enter: true,
        telnet_keep_alive_interval_secs:
            nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS.to_string(),
        telnet_auto_login_timeout_ms: "60000".to_string(),
        telnet_auto_login_username_prompt_regex: String::new(),
        telnet_auto_login_password_prompt_regex: String::new(),
        telnet_auto_login_success_prompt_regex: String::new(),
        telnet_auto_login_failure_prompt_regex: String::new(),
        telnet_auto_login_max_retries: "0".to_string(),
        post_login_enabled: false,
        post_login_interactive_enabled: false,
        post_login_interpret_escapes: false,
        post_login_command: String::new(),
        post_login_delay_ms: "1000".to_string(),
        post_login_steps: Vec::new(),
        recording: None,

        forwarding_tab: ConnectionEditorForwardingTab::Agent,

        connect_after_save: false,
        section: crate::models::ConnectionEditorSection::Basic,
        focused_field: ConnectionEditorField::Name,
        error: None,
    }
}

fn network_tunnel_editor(id: &str) -> NetworkTunnelEditorState {
    NetworkTunnelEditorState {
        is_copy: false,
        id: Some(id.to_string()),
        is_open: false,
        name: "Tunnel".to_string(),
        tunnel_type: "local".to_string(),
        connection_id: Some("conn".to_string()),
        listen_port: "8080".to_string(),
        target_host: "127.0.0.1".to_string(),
        target_port: "80".to_string(),
        auto_open: false,
        bind_address: "127.0.0.1".to_string(),
        group_id: None,
        focused_field: NetworkTunnelEditorField::Name,
        error: None,
    }
}

fn network_proxy_editor(id: &str) -> NetworkProxyEditorState {
    NetworkProxyEditorState {
        id: Some(id.to_string()),
        name: "Proxy".to_string(),
        protocol: "socks5".to_string(),
        host: "127.0.0.1".to_string(),
        port: "1080".to_string(),
        command: String::new(),
        username: String::new(),
        password: "draft-password".to_string().into(),
        existing_password: Some("existing-password".to_string().into()),
        password_id: None,
        group_id: None,
        focused_field: NetworkProxyEditorField::Name,
        error: None,
    }
}

#[test]
fn raw_tcp_toggle_retains_telnet_keepalive_configuration() {
    let mut draft = Some(ConnectionEditorState {
        android_usb: false,
        android_mtp: false,
        android_unsupported: false,
        android_screen: Default::default(),
        raw_tcp_cli: false,
        telnet_keep_alive_interval_secs: "45".into(),
        ..connection_editor_state_with_secret_draft()
    });
    for expected_raw in [true, false] {
        assert!(toggle_connection_editor_flag(
            &mut draft,
            ConnectionEditorToggle::RawTcp
        ));
        let editor = draft.as_ref().unwrap();
        assert_eq!(editor.raw_tcp_cli, expected_raw);
        assert_eq!(editor.telnet_keep_alive_interval_secs, "45");
    }
}

#[test]
fn selecting_an_account_uses_its_password_and_unlink_restores_the_local_draft() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let accounts = vec![
            nyaterm_core::SavedPassword {
                id: "with-password".into(),
                name: "Ops".into(),
                username: "deploy".into(),
                password: None,
                has_password: true,
                sort_order: 0,
            },
            nyaterm_core::SavedPassword {
                id: "username-only".into(),
                name: "Identity".into(),
                username: "admin".into(),
                password: None,
                has_password: false,
                sort_order: 1,
            },
        ];
        app.security
            .replace_catalog(Vec::new(), Vec::new(), accounts, Vec::new());
        let mut draft = connection_editor_state_with_secret_draft();
        draft.password_source = ConnectionEditorPasswordSource::Ask;
        draft.password_source_touched = false;
        app.connection_state.begin_editor(draft);
        app.set_connection_editor_select_value(
            ConnectionEditorSelect::Account,
            Some("with-password"),
            cx,
        );
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.username, "root");
        assert_eq!(
            draft.username_source,
            nyaterm_core::ConnectionUsernameSource::Account
        );
        assert_eq!(draft.password_source, ConnectionEditorPasswordSource::Saved);
        assert!(draft.password_source_touched);
        assert_eq!(draft.password.expose_secret(), "draft-secret");
        app.set_connection_editor_select_value(ConnectionEditorSelect::Account, None, cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert!(draft.account_id.is_none());
        assert_eq!(draft.username, "deploy");
        assert_eq!(
            draft.username_source,
            nyaterm_core::ConnectionUsernameSource::Connection
        );
        app.set_connection_editor_select_value(
            ConnectionEditorSelect::Account,
            Some("with-password"),
            cx,
        );
        app.set_connection_editor_select_value(
            ConnectionEditorSelect::Account,
            Some("username-only"),
            cx,
        );
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_source, ConnectionEditorPasswordSource::Ask);
        assert!(!draft.password_source_demoted);
        assert_eq!(
            draft.username_source,
            nyaterm_core::ConnectionUsernameSource::Account
        );
        app.connection_state
            .set_editor_password_source(ConnectionEditorPasswordSource::Direct);
        app.set_connection_editor_select_value(
            ConnectionEditorSelect::Account,
            Some("with-password"),
            cx,
        );
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.password_source, ConnectionEditorPasswordSource::Saved);
        assert!(draft.password_source_touched);
        app.use_connection_editor_username(cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.username, "deploy");
        assert_eq!(
            draft.username_source,
            nyaterm_core::ConnectionUsernameSource::Connection
        );
        app.set_connection_editor_select_value(ConnectionEditorSelect::Account, None, cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert!(draft.account_id.is_none());
        assert_eq!(draft.username, "deploy");
        assert_eq!(
            draft.username_source,
            nyaterm_core::ConnectionUsernameSource::Connection
        );
        assert_eq!(draft.password.expose_secret(), "draft-secret");
    });
}

#[test]
fn account_dropdown_selection_reaches_the_connection_editor() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.security.replace_catalog(
            Vec::new(),
            Vec::new(),
            vec![nyaterm_core::SavedPassword {
                id: "with-password".into(),
                name: "Ops".into(),
                username: "deploy".into(),
                password: None,
                has_password: true,
                sort_order: 0,
            }],
            Vec::new(),
        );
        app.connection_state
            .begin_editor(connection_editor_state_with_secret_draft());
        app.on_select_changed("connection-editor-account", Some("with-password"), cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.account_id.as_deref(), Some("with-password"));
        app.on_select_changed(
            "connection-editor-account",
            Some(crate::features::selects::NO_SELECTION_VALUE),
            cx,
        );
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert!(draft.account_id.is_none());
    });
}

#[test]
fn mstsc_backend_selection_and_switching_preserve_other_rdp_settings() {
    let mut draft = connection_editor_state_with_secret_draft();
    draft.kind = ConnectionKindTab::Rdp;
    draft.rdp_security.windows_authentication = Some("future-auth".into());
    let security = draft.rdp_security.clone();
    let display = draft.rdp_display.clone();
    let reconnect = draft.rdp_reconnect.clone();
    let password = draft.password.clone();
    let mut editor = Some(draft);
    set_connection_editor_select_value(
        &mut editor,
        ConnectionEditorSelect::RdpBackend,
        Some("mstsc".into()),
    );
    assert_eq!(
        editor.as_ref().unwrap().rdp_backend,
        if cfg!(windows) { "mstsc" } else { "builtin" }
    );
    // Foreign-platform saved choices must remain editable without being reset.
    editor.as_mut().unwrap().rdp_backend = "mstsc".into();
    editor.as_mut().unwrap().normalize_rdp_backend_settings();
    assert!(editor.as_ref().unwrap().uses_mstsc_rdp());
    set_connection_editor_select_value(
        &mut editor,
        ConnectionEditorSelect::RdpBackend,
        Some("builtin".into()),
    );
    let draft = editor.unwrap();
    assert_eq!(draft.rdp_security, security);
    assert_eq!(draft.rdp_display, display);
    assert_eq!(draft.rdp_reconnect, reconnect);
    assert!(draft.password == password);
}

#[test]
fn rdp_graphics_switch_preserves_display_settings_and_saved_request() {
    let mut editor = connection_editor_state_with_secret_draft();
    editor.kind = ConnectionKindTab::Rdp;
    assert!(!editor.rdp_display.graphics_pipeline);
    let original = editor.rdp_display.clone();
    let mut draft = Some(editor);
    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RdpGraphicsPipeline
    ));
    let enabled = draft.as_ref().unwrap().rdp_display.clone();
    assert!(enabled.graphics_pipeline);
    let saved = serde_json::to_value(&enabled).unwrap();
    let loaded: nyaterm_core::RdpDisplaySettings = serde_json::from_value(saved).unwrap();
    assert_eq!(loaded, enabled);
    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RdpGraphicsPipeline
    ));
    assert_eq!(draft.unwrap().rdp_display, original);
}

#[test]
fn rdp_local_resource_switches_update_draft_and_clipboard_mode() {
    let mut editor = connection_editor_state_with_secret_draft();
    editor.kind = ConnectionKindTab::Rdp;
    let mut draft = Some(editor);

    for flag in [
        ConnectionEditorToggle::RdpRedirectDrives,
        ConnectionEditorToggle::RdpRedirectPrinters,
        ConnectionEditorToggle::RdpRedirectPorts,
        ConnectionEditorToggle::RdpRedirectSmartcards,
        ConnectionEditorToggle::RdpRedirectMicrophone,
    ] {
        assert!(toggle_connection_editor_flag(&mut draft, flag));
    }
    let editor = draft.as_ref().expect("draft remains open");
    assert!(editor.rdp_redirection.drives);
    assert!(editor.rdp_redirection.printers);
    assert!(editor.rdp_redirection.ports);
    assert!(editor.rdp_redirection.smartcards);
    assert!(editor.rdp_redirection.microphone);
    assert!(
        editor.rdp_redirection.clipboard,
        "clipboard stays on by default"
    );

    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RdpRedirectClipboard
    ));
    let editor = draft.as_ref().expect("draft remains open");
    assert!(!editor.rdp_redirection.clipboard);
    assert_eq!(editor.rdp_clipboard.mode, "disabled");

    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RdpRedirectClipboard
    ));
    let editor = draft.as_ref().expect("draft remains open");
    assert!(editor.rdp_redirection.clipboard);
    assert_eq!(editor.rdp_clipboard.mode, "text-and-files");

    // The custom-directory checkbox clears a configured path on toggle-off.
    draft
        .as_mut()
        .expect("draft remains open")
        .rdp_redirection
        .custom_drive_path = "a custom directory".into();
    assert!(toggle_connection_editor_flag(
        &mut draft,
        ConnectionEditorToggle::RdpCustomDriveToggled
    ));
    assert!(
        draft
            .as_ref()
            .expect("draft remains open")
            .rdp_redirection
            .custom_drive_path
            .is_empty()
    );
}

#[test]
fn rdp_backend_dropdown_selection_reaches_the_connection_editor() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let mut draft = connection_editor_state_with_secret_draft();
        draft.kind = ConnectionKindTab::Rdp;
        app.connection_state.begin_editor(draft);
        app.on_select_changed("connection-editor-rdp-backend", Some("windows"), cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        // The Windows backend is disabled outside Windows; selecting it must not
        // store a backend the platform cannot launch.
        assert_eq!(
            draft.rdp_backend,
            if cfg!(windows) { "windows" } else { "builtin" }
        );
        app.on_select_changed("connection-editor-rdp-backend", Some("builtin"), cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(draft.rdp_backend, "builtin");
    });
}

#[test]
fn existing_windows_backend_is_retained_until_user_explicitly_changes_it() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let mut draft = connection_editor_state_with_secret_draft();
        draft.kind = ConnectionKindTab::Rdp;
        draft.rdp_backend = "windows".into();
        app.connection_state.begin_editor(draft);
        app.connection_state.build_editor_fields(cx);
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .rdp_backend,
            "windows"
        );
        app.on_select_changed("connection-editor-rdp-backend", Some("windows"), cx);
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .rdp_backend,
            "windows"
        );
        app.on_select_changed("connection-editor-rdp-backend", Some("builtin"), cx);
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .rdp_backend,
            "builtin"
        );
    });
}

#[test]
fn editing_the_username_while_an_account_is_selected_keeps_it_on_the_connection() {
    let mut draft = connection_editor_state_with_secret_draft();
    draft.account_id = Some("ops".into());
    draft.username_source = nyaterm_core::ConnectionUsernameSource::Account;
    set_connection_editor_field_text(&mut draft, ConnectionEditorField::Username, "root".into());
    assert_eq!(
        draft.username_source,
        nyaterm_core::ConnectionUsernameSource::Account
    );
    set_connection_editor_field_text(
        &mut draft,
        ConnectionEditorField::Username,
        "service".into(),
    );
    assert_eq!(draft.username, "service");
    assert_eq!(
        draft.username_source,
        nyaterm_core::ConnectionUsernameSource::Connection
    );
}

#[test]
fn locking_connection_editor_clears_plaintext_but_keeps_the_existing_ciphertext_reference() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let mut draft = connection_editor_state_with_secret_draft();
        draft.existing_password = Some("encrypted-fixture".into());
        draft.existing_password_locked = true;
        app.connection_state.begin_editor(draft);
        let old_token = app.connection_state.editor_token();
        app.connection_state.build_editor_fields(cx);
        app.connection_state.clear_editor_secrets(cx);
        let draft = app.connection_state.active_editor_draft().unwrap();
        assert!(draft.password.is_empty());
        assert_eq!(
            draft.existing_password.as_deref(),
            Some("encrypted-fixture")
        );
        assert!(
            app.connection_state.editor_fields()[&ConnectionEditorField::Password]
                .read(cx)
                .value(cx)
                .is_empty()
        );
        app.close_connection_editor(cx);
        app.connection_state
            .begin_editor(connection_editor_state_with_secret_draft());
        assert_ne!(app.connection_state.editor_token(), old_token);
    });
}

#[test]
fn connection_editor_navigation_preserves_every_draft_field_and_rejects_unavailable_sections() {
    use crate::models::{ConnectionEditorForwardingTab, ConnectionEditorSection};
    let mut editor = connection_editor_state_with_secret_draft();
    editor.error = Some("retained validation".into());
    editor
        .field_errors
        .insert(ConnectionEditorField::Host, "host error".into());
    editor.forwarding_tab = ConnectionEditorForwardingTab::X11;
    for section in ConnectionEditorSection::for_kind(editor.kind, editor.defaults_mode) {
        let mut expected = editor.clone();
        expected.section = *section;
        assert!(editor.select_section(*section));
        assert_eq!(editor, expected);
    }
    let before = editor.clone();
    assert!(!editor.select_section(ConnectionEditorSection::Display));
    assert_eq!(editor, before);
}

#[test]
fn connection_editor_protocol_switch_resets_navigation_without_losing_other_drafts() {
    use crate::models::ConnectionEditorSection;
    let mut editor = Some(connection_editor_state_with_secret_draft());
    for kind in [
        ConnectionKindTab::Ssh,
        ConnectionKindTab::Telnet,
        ConnectionKindTab::Rdp,
        ConnectionKindTab::Vnc,
        ConnectionKindTab::Serial,
        ConnectionKindTab::Local,
    ] {
        editor.as_mut().unwrap().section = ConnectionEditorSection::Terminal;
        assert!(set_connection_editor_kind(&mut editor, kind));
        let draft = editor.as_ref().unwrap();
        assert_eq!(draft.section, ConnectionEditorSection::Basic);
        assert_eq!(draft.host, "example.test");
        assert!(!draft.password.expose_secret().is_empty());
    }
}

#[test]
fn reopening_connection_editor_starts_on_basic_information() {
    use crate::models::ConnectionEditorSection;
    let cx = TestAppContext::single();
    let mut owner = connection_editor_owner(&cx);
    owner.draft.as_mut().unwrap().section = ConnectionEditorSection::Algorithms;
    let draft = owner.active_draft().unwrap();
    owner.begin_edit(draft);
    assert_eq!(
        owner.active_draft().unwrap().section,
        ConnectionEditorSection::Basic
    );
}

#[test]
fn windows_rdp_editor_preserves_legacy_clipboard_values_when_changing_backend() {
    for mode in ["text-only", "text-and-files", "disabled", "future-mode"] {
        for authentication in [None, Some("system"), Some("future-auth")] {
            let mut draft = connection_editor_state_with_secret_draft();
            draft.kind = ConnectionKindTab::Rdp;
            draft.rdp_backend = "active-x".into();
            draft.rdp_clipboard.mode = mode.into();
            draft.rdp_security.windows_authentication = authentication.map(str::to_owned);
            draft.normalize_rdp_backend_settings();
            assert_eq!(draft.rdp_clipboard.mode, mode);
            assert_eq!(
                draft.rdp_security.windows_authentication.as_deref(),
                Some(authentication.unwrap_or("system"))
            );
            let mut draft = Some(draft);
            assert!(set_connection_editor_select_value(
                &mut draft,
                ConnectionEditorSelect::RdpBackend,
                Some("builtin".into())
            ));
            assert_eq!(draft.as_ref().unwrap().rdp_clipboard.mode, mode);
        }
    }
}

#[cfg(windows)]
#[test]
fn selecting_windows_rdp_preserves_clipboard_data_and_selects_system_authentication() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    draft.as_mut().unwrap().rdp_clipboard.mode = "text-and-files".into();
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::RdpBackend,
        Some("windows".into())
    ));
    let draft = draft.unwrap();
    assert_eq!(draft.rdp_clipboard.mode, "text-and-files");
    assert_eq!(
        draft.rdp_security.windows_authentication.as_deref(),
        Some("system")
    );
}

#[test]
fn ssh_compatibility_toggle_preserves_profile_terminal_and_sftp_settings() {
    let editor = connection_editor_state_with_secret_draft();
    assert!(!editor.ssh_compatibility_mode);
    let mut draft = Some(editor.clone());
    for enabled in [true, false] {
        assert!(toggle_connection_editor_flag(
            &mut draft,
            ConnectionEditorToggle::SshCompatibilityMode
        ));
        let updated = draft.as_ref().unwrap();
        assert_eq!(updated.ssh_compatibility_mode, enabled);
        assert_eq!(updated.ssh_profile, editor.ssh_profile);
        assert_eq!(updated.terminal_type, editor.terminal_type);
        assert_eq!(updated.sftp_enabled, editor.sftp_enabled);
        assert_eq!(
            updated.sftp_compatibility_mode,
            editor.sftp_compatibility_mode
        );
    }
}

fn visible_connection_ids_for_list_state(
    connections: &[SavedConnection],
    groups: &[Group],
    query: &str,
    sort_mode: ConnectionSortMode,
    expanded: &HashSet<String>,
) -> Vec<String> {
    flatten_connection_rows(
        &connection_sections(connections, groups, query, sort_mode),
        expanded,
        None,
    )
    .into_iter()
    .filter_map(|row| match row {
        ConnectionListRow::Connection { connection_id, .. } => Some(connection_id),
        _ => None,
    })
    .collect()
}

#[test]
fn ranked_search_navigation_selection_and_cache_share_the_same_rows() {
    use std::sync::Arc;

    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let groups = vec![group("group", "Servers", None, 0)];
        let mut connections = vec![
            saved_connection("prefix", "production", Some("group"), 0),
            saved_connection("exact", "prod", Some("group"), 1),
            saved_connection("substring", "my-prod", Some("group"), 2),
        ];
        app.connection_state
            .replace_loaded(connections.clone(), groups.clone());
        app.connection_state.set_all_catalog_groups_expanded(false);
        app.connection_state.connection_list_model();
        let initial_builds = app.connection_state.list_model.section_rebuilds;
        app.connection_state.set_list_search_text("prod".into());
        app.sync_connection_keyboard_active(cx);
        assert_eq!(
            app.connection_state.visible_connection_ids(),
            ["exact", "prefix", "substring"]
        );
        assert_eq!(
            app.connection_state.list_keyboard_active_connection_id(),
            Some("exact")
        );
        assert_eq!(
            app.connection_state.list_model.section_rebuilds,
            initial_builds + 1
        );
        let snapshot = app.connection_state.connection_list_model();
        assert!(snapshot.stats.cache_hit);

        app.connection_state
            .set_list_keyboard_active_connection_id(Some("prefix".into()));
        app.select_connection("exact".into(), false, false, cx);
        app.select_connection("prefix".into(), false, true, cx);
        assert_eq!(
            app.connection_state.list_selection().as_ref(),
            &HashSet::from(["exact".into(), "prefix".into()])
        );
        app.connection_state
            .set_list_group_hover("group".into(), true);
        let unchanged = app.connection_state.connection_list_model();
        assert!(Arc::ptr_eq(&snapshot.rows, &unchanged.rows));
        assert_eq!(
            app.connection_state.list_model.section_rebuilds,
            initial_builds + 1
        );

        // A catalog refresh can reorder matches without stealing an existing activity.
        connections[2].name = "prod".into();
        app.connection_state.replace_loaded(connections, groups);
        app.connection_state.connection_list_model();
        assert_eq!(
            app.connection_state.list_keyboard_active_connection_id(),
            Some("prefix")
        );
        assert_eq!(
            app.connection_state.list_model.section_rebuilds,
            initial_builds + 2
        );
        app.connection_state
            .toggle_list_group_expanded("group".into());
        assert!(app.connection_state.visible_connection_ids().is_empty());
        assert_eq!(
            app.connection_state.list_model.section_rebuilds,
            initial_builds + 2
        );
        assert!(app.connection_state.connection_list_model().stats.cache_hit);

        app.connection_state
            .set_list_search_text("production".into());
        assert_eq!(app.connection_state.visible_connection_ids(), ["prefix"]);
        assert_eq!(
            app.connection_state.list_keyboard_active_connection_id(),
            Some("prefix")
        );
        app.connection_state.set_list_search_text(String::new());
        assert!(app.connection_state.visible_connection_ids().is_empty());
        assert!(app.connection_state.list_expanded_group_ids().is_empty());
        assert!(
            app.connection_state
                .list_keyboard_active_connection_id()
                .is_none()
        );
        app.connection_state.expand_list_group("group".into());
        assert_eq!(
            app.connection_state.visible_connection_ids(),
            ["prefix", "exact", "substring"]
        );
    });
}

#[test]
fn large_ranked_catalog_reuses_scoring_across_navigation_and_fold_changes() {
    use std::time::Instant;

    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, _| {
        let groups: Vec<_> = (0..100)
            .map(|n| group(&format!("g{n}"), &format!("Group {n}"), None, n))
            .collect();
        let connections = (0..4000)
            .map(|n| {
                saved_connection(
                    &format!("c{n}"),
                    &format!("fixture-host-{n}"),
                    Some(&format!("g{}", n % 100)),
                    n,
                )
            })
            .collect();
        app.connection_state.replace_loaded(connections, groups);
        app.connection_state.set_list_search_text("host".into());
        let started = Instant::now();
        let snapshot = app.connection_state.connection_list_model();
        let first = started.elapsed();
        let builds = app.connection_state.list_model.section_rebuilds;
        let started = Instant::now();
        assert!(app.connection_state.connection_list_model().stats.cache_hit);
        let cached = started.elapsed();
        assert_eq!(app.connection_state.visible_connection_ids().len(), 4000);
        app.connection_state.toggle_list_group_expanded("g0".into());
        assert_eq!(app.connection_state.visible_connection_ids().len(), 3960);
        assert_eq!(app.connection_state.list_model.section_rebuilds, builds);
        eprintln!(
            "ranked fixture: {} rows, first {first:?}, cached {cached:?}",
            snapshot.rows.len()
        );
    });
}

#[test]
fn android_selects_update_draft_without_resetting_other_screen_settings() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = cache_test_app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let mut draft = connection_editor_state_with_secret_draft();
        draft.kind = ConnectionKindTab::Adb;
        draft.android_screen.power_on = true;
        app.connection_state.begin_editor(draft);
        app.on_select_changed("connection-editor-android.orientation", Some("@90"), cx);
        app.on_select_changed(
            "connection-editor-android.quality",
            Some("android.qualitySharp"),
            cx,
        );
        let screen = app
            .connection_state
            .active_editor_draft()
            .unwrap()
            .android_screen;
        assert!(screen.power_on);
        assert_eq!(
            screen.capture_orientation,
            nyaterm_core::models::android::CaptureOrientation::Degrees90
        );
        assert_eq!(screen.max_size, 1920);
        assert_eq!(screen.bit_rate, 12_000_000);
        app.on_select_changed("connection-editor-android.quality", Some("custom"), cx);
        assert_eq!(
            app.connection_state
                .active_editor_draft()
                .unwrap()
                .android_screen,
            screen
        );
    });
}

/// Deferring the device is a dropdown choice, not a separate switch, and the
/// last device stays behind as the connect-time default.
#[test]
fn the_serial_port_dropdown_defers_the_device_and_keeps_it_as_the_default() {
    let mut draft = Some(ConnectionEditorState {
        serial_port: "COM7".to_string(),
        ..connection_editor_state_with_secret_draft()
    });
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some(crate::models::SERIAL_PORT_ASK_AT_CONNECT.to_string()),
    ));
    let editor = draft.as_ref().unwrap();
    assert!(editor.serial_prompt_port);
    assert_eq!(editor.serial_port, "COM7");

    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some("COM9".to_string()),
    ));
    let editor = draft.as_ref().unwrap();
    assert!(!editor.serial_prompt_port);
    assert_eq!(editor.serial_port, "COM9");
}

/// The baud rate is deferred on its own: the saved rate stays as the default the
/// connect dialog offers.
#[test]
fn deferring_the_baud_rate_is_independent_of_the_saved_rate() {
    let mut draft = Some(ConnectionEditorState {
        baud_rate: "76800".to_string(),
        ..connection_editor_state_with_secret_draft()
    });
    assert!(set_connection_editor_serial_prompt_baud_rate(
        &mut draft, true
    ));
    assert!(draft.as_ref().unwrap().serial_prompt_baud_rate);
    assert_eq!(draft.as_ref().unwrap().baud_rate, "76800");
    // Nothing to report when it already asks, so callers can skip a redraw.
    assert!(!set_connection_editor_serial_prompt_baud_rate(
        &mut draft, true
    ));
    assert!(set_connection_editor_serial_prompt_baud_rate(
        &mut draft, false
    ));
    assert!(!draft.as_ref().unwrap().serial_prompt_baud_rate);
}

/// A draft of a serial connection that has never been saved.
fn new_serial_draft(port: &str) -> ConnectionEditorState {
    ConnectionEditorState {
        id: None,
        kind: ConnectionKindTab::Serial,
        name: String::new(),
        serial_port: port.to_string(),
        ..connection_editor_state_with_secret_draft()
    }
}

/// Selecting a device leaves an empty connection name untouched.
#[test]
fn choosing_a_device_preserves_an_empty_serial_connection_name() {
    let mut draft = Some(new_serial_draft("COM7"));
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some("COM9".to_string()),
    ));
    assert_eq!(draft.as_ref().unwrap().name, "");

    // Device paths also leave the name untouched.
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some("/dev/serial/by-id/usb-FTDI-if00-port0".to_string()),
    ));
    assert_eq!(draft.as_ref().unwrap().name, "");
}

/// A hand-typed device preserves the existing name.
#[test]
fn a_hand_typed_device_preserves_the_draft_name() {
    let mut draft = new_serial_draft("COM7");
    set_connection_editor_field_text(
        &mut draft,
        ConnectionEditorField::SerialPort,
        r"\\.\COM10".into(),
    );
    assert_eq!(draft.serial_port, r"\\.\COM10");
    assert_eq!(draft.name, "");
}

/// Custom names survive device changes.
#[test]
fn a_name_of_the_users_own_survives_the_next_device() {
    let mut draft = Some(new_serial_draft("COM7"));
    draft.as_mut().unwrap().name = "Stepper bench".into();
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some("COM9".to_string()),
    ));
    assert_eq!(draft.as_ref().unwrap().name, "Stepper bench");

    let mut saved = Some(ConnectionEditorState {
        id: Some("serial".to_string()),
        name: "Board".to_string(),
        ..new_serial_draft("COM7")
    });
    assert!(set_connection_editor_select_value(
        &mut saved,
        ConnectionEditorSelect::SerialPort,
        Some("COM3".to_string()),
    ));
    assert_eq!(saved.as_ref().unwrap().name, "Board");
}

/// Saved names remain unchanged even when they match the previous device.
#[test]
fn a_saved_serial_connection_preserves_its_device_name() {
    let mut saved = Some(ConnectionEditorState {
        id: Some("serial".to_string()),
        name: "COM7 @ 115200".to_string(),
        ..new_serial_draft("COM7")
    });
    assert!(set_connection_editor_select_value(
        &mut saved,
        ConnectionEditorSelect::SerialPort,
        Some("COM9".to_string()),
    ));
    assert_eq!(saved.as_ref().unwrap().name, "COM7 @ 115200");

    // Old titles named the device alone, without the rate.
    let mut older = Some(ConnectionEditorState {
        id: Some("serial".to_string()),
        name: "ttyUSB0".to_string(),
        ..new_serial_draft("/dev/ttyUSB0")
    });
    assert!(set_connection_editor_select_value(
        &mut older,
        ConnectionEditorSelect::BaudRate,
        Some("57600".to_string()),
    ));
    assert_eq!(older.as_ref().unwrap().name, "ttyUSB0");
}

/// Asking for the device keeps the saved one as the connect-time default, so
/// the title it gave the draft stays as well.
#[test]
fn deferring_the_device_keeps_the_title_it_gave() {
    let mut draft = Some(new_serial_draft("COM7"));
    draft.as_mut().unwrap().name = "COM7 @ 115200".into();
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SerialPort,
        Some(crate::models::SERIAL_PORT_ASK_AT_CONNECT.to_string()),
    ));
    assert_eq!(draft.as_ref().unwrap().name, "COM7 @ 115200");
}

/// The device's title belongs to the serial draft, so switching kind must not
/// carry it along as if the user had chosen it there.
#[test]
fn the_device_title_does_not_follow_the_draft_to_another_kind() {
    let mut draft = new_serial_draft("COM9");
    draft.name = "COM9 @ 115200".to_string();
    drop_device_name(&mut draft, "COM9", "115200");
    assert!(draft.name.is_empty());

    // Anything else in the name box was typed, so it stays.
    draft.name = "Stepper".to_string();
    drop_device_name(&mut draft, "COM9", "115200");
    assert_eq!(draft.name, "Stepper");
}

/// Opening the serial tab titles the draft from the device it already shows,
/// which is the first free one in the list.
#[test]
fn opening_the_serial_tab_titles_the_draft_from_its_device() {
    let mut draft = new_serial_draft("COM3");
    adopt_serial_device_name(&mut draft);
    assert_eq!(draft.name, "COM3 @ 115200");

    // A name the user typed on another tab wins over the device.
    draft.name = "Stepper".to_string();
    adopt_serial_device_name(&mut draft);
    assert_eq!(draft.name, "Stepper");
}

/// Editing a baud rate preserves both generated and custom names.
#[test]
fn a_new_rate_preserves_a_new_serial_connection_name() {
    let mut draft = Some(new_serial_draft("COM7"));
    draft.as_mut().unwrap().name = "COM7 @ 115200".into();
    assert_eq!(draft.as_ref().unwrap().name, "COM7 @ 115200");

    let editor = draft.as_mut().unwrap();
    set_connection_editor_field_text(editor, ConnectionEditorField::BaudRate, "921600".into());
    assert_eq!(editor.name, "COM7 @ 115200");

    // A title the user typed is not up for revision.
    editor.name = "Stepper bench".to_string();
    set_connection_editor_field_text(editor, ConnectionEditorField::BaudRate, "57600".into());
    assert_eq!(editor.name, "Stepper bench");
}

#[test]
fn gm_preset_replaces_lists_and_uses_existing_custom_mode() {
    let mut draft = Some(connection_editor_state_with_secret_draft());
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshAlgorithmMode,
        Some("gm".into()),
    ));
    let editor = draft.as_ref().unwrap();
    assert_eq!(editor.ssh_algorithm_mode, "custom");
    assert_eq!(editor.ssh_algorithm_kex, ["sm2-sm3"]);
    assert_eq!(editor.ssh_algorithm_ciphers, ["sm4-ctr"]);
    assert_eq!(editor.ssh_algorithm_macs, ["hmac-sm3"]);
    assert_eq!(editor.ssh_algorithm_host_keys, ["sm2"]);
    assert!(set_connection_editor_select_value(
        &mut draft,
        ConnectionEditorSelect::SshAlgorithmMode,
        Some("custom".into()),
    ));
    assert_eq!(draft.unwrap().ssh_algorithm_kex, ["sm2-sm3"]);
}
