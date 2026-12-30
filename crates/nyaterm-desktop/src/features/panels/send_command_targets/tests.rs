use gpui::TestAppContext;
use nyaterm_core::workspace_layout::pane::{WorkspacePaneNode, WorkspaceSplitDirection};
use nyaterm_core::workspace_layout::tabs::TerminalWindowNode;
use nyaterm_transport::SessionKind;

use crate::features::test_support::app_with_visible_local_session;
use crate::models::BottomPanelMode;
use crate::send_command::{SendCommandSelection, SendCommandTarget};
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn same_names_follow_both_layout_levels_and_actual_tab_order_without_retargeting() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-send-target-layout");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "a");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata("a").unwrap().clone();
        for id in ["b", "c", "d"] {
            app.session.register_session_metadata(id, metadata.clone());
        }
        app.shell.insert_workspace_pane_root(
            "c".into(),
            WorkspacePaneNode::Split {
                id: "panes".into(),
                direction: WorkspaceSplitDirection::Horizontal,
                ratio_percent: 50,
                first: Box::new(WorkspacePaneNode::leaf("c")),
                second: Box::new(WorkspacePaneNode::leaf("d")),
            },
        );
        app.shell
            .restore_terminal_window_tree(Some(TerminalWindowNode::Split {
                id: "groups".into(),
                direction: WorkspaceSplitDirection::Vertical,
                ratio_percent: 50,
                first: Box::new(TerminalWindowNode::leaf(
                    vec!["b".into(), "a".into()],
                    Some("a".into()),
                )),
                second: Box::new(TerminalWindowNode::leaf(vec!["c".into()], Some("c".into()))),
            }));
        let mut selection = SendCommandSelection::default();
        selection.toggle("d".into(), SessionKind::LocalPty);
        app.set_send_command_target(SendCommandTarget::Sessions(selection), cx);
        let resolution = app.resolve_send_command_targets();
        assert_eq!(
            resolution
                .rows
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "a", "c", "d"]
        );
        assert!(
            resolution
                .rows
                .windows(2)
                .all(|rows| rows[0].name == rows[1].name)
        );
        assert!(!resolution.rows[0].visible);
        assert!(resolution.rows[1..].iter().all(|row| row.visible));
        assert_eq!(resolution.rows.iter().filter(|row| row.active).count(), 1);
        let labels = resolution
            .rows
            .iter()
            .map(|row| row.label())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(labels.len(), 4);
        assert!(
            resolution.rows[0]
                .location
                .contains(&nyaterm_i18n::t!("serialSend.targets.tab", number = 1).to_string())
        );
        let old_location = resolution.rows[3].location.clone();
        assert_eq!(resolution.ids(), ["d"]);
        // Reordering and changing the split direction change only the description.
        app.shell.insert_workspace_pane_root(
            "c".into(),
            WorkspacePaneNode::Split {
                id: "panes".into(),
                direction: WorkspaceSplitDirection::Vertical,
                ratio_percent: 50,
                first: Box::new(WorkspacePaneNode::leaf("d")),
                second: Box::new(WorkspacePaneNode::leaf("c")),
            },
        );
        let resolution = app.resolve_send_command_targets();
        assert_eq!(resolution.ids(), ["d"]);
        assert_ne!(
            resolution
                .rows
                .iter()
                .find(|row| row.id == "d")
                .unwrap()
                .location,
            old_location
        );
        app.remove_session_state("d", cx);
        let resolution = app.resolve_send_command_targets();
        assert!(resolution.ids().is_empty());
        assert_eq!(resolution.unavailable(), 1);
        let closed = resolution.rows.iter().find(|row| row.id == "d").unwrap();
        assert!(closed.closed && closed.selected);
        assert_ne!(
            closed.name,
            nyaterm_i18n::t!("serialSend.targetUnavailable")
        );
        app.send_command
            .toggle_target_session("d".into(), SessionKind::LocalPty);
        assert_eq!(app.resolve_send_command_targets().unavailable(), 0);
    });
}

#[test]
fn preview_and_selection_do_not_activate_targets_and_preview_hides_with_the_bar() {
    let root = TestConfigDir::new("nyaterm-send-target-preview");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "a");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata("a").unwrap().clone();
        app.session.register_session_metadata("b", metadata);
        app.set_bottom_panel_mode(BottomPanelMode::CommandSend);
        app.send_command.set_target_picker_open(true);
        app.preview_send_command_target("a", true, false, cx);
        app.preview_send_command_target("b", true, true, cx);
        assert!(app.send_command_target_preview("b"));
        assert_eq!(app.send_command_target_session_ids(), ["a"]);
        app.send_command
            .toggle_target_session("b".into(), SessionKind::LocalPty);
        assert_eq!(app.session.active_id(), Some("a"));
        assert_eq!(app.send_command_target_session_ids(), ["b"]);
        assert!(app.send_command_target_preview("b"));
        app.send_command.set_target_picker_open(false);
        assert!(!app.send_command_target_preview("b"));
        app.send_command.set_target_picker_open(true);
        app.preview_send_command_target("b", true, false, cx);
        assert!(app.send_command_target_preview("b"));
        app.set_bottom_panel_mode(BottomPanelMode::Hidden);
        assert!(!app.send_command_target_preview("b"));
    });
}

#[test]
fn running_current_summary_stays_with_original_instance_and_retains_unavailable_targets() {
    let root = TestConfigDir::new("nyaterm-send-target-frozen");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "a");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata("a").unwrap().clone();
        app.session.register_session_metadata("b", metadata);
        app.set_send_command_target(SendCommandTarget::Current, cx);
        let instance = app.session.input_instance("a").unwrap();
        app.send_command.begin_send(1);
        let run = app.commands.staged.begin_shared(&["a".into()]);
        app.send_command.set_run_id(run);
        app.send_command
            .freeze_targets(vec![("a".into(), Some(instance)), ("closed".into(), None)]);
        app.session.select_active_session("b");
        let resolution = app.resolve_send_command_targets();
        assert_eq!(resolution.ids(), ["a"]);
        assert_eq!(resolution.unavailable(), 1);
        app.session.metadata_mut("a").unwrap().disconnected = true;
        app.session.clear_session_disconnected("a");
        assert_ne!(app.session.input_instance("a"), Some(instance));
        assert!(app.resolve_send_command_targets().ids().is_empty());
        assert_eq!(app.resolve_send_command_targets().unavailable(), 2);
        app.commands.staged.end_run(run);
        app.send_command
            .finish_send(app.send_command.active_id(), run);
        assert_eq!(app.send_command_target_session_ids(), ["b"]);
    });
}

#[test]
fn all_and_group_counts_follow_background_membership_and_receive_exclusions() {
    let root = TestConfigDir::new("nyaterm-send-target-dynamic");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "a");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata("a").unwrap().clone();
        app.session.register_session_metadata("b", metadata.clone());
        app.set_send_command_target(SendCommandTarget::AllSessions, cx);
        let resolution = app.resolve_send_command_targets();
        assert_eq!(resolution.ids(), ["a", "b"]);
        assert!(
            !resolution
                .rows
                .iter()
                .find(|row| row.id == "b")
                .unwrap()
                .visible
        );
        app.sync_input.set_session_receives_input("b", false);
        let resolution = app.resolve_send_command_targets();
        assert_eq!(resolution.ids(), ["a"]);
        assert_eq!(resolution.unavailable(), 1);
        app.sync_input.create_group();
        assert!(app.sync_input.set_session_receives_input("b", true));
        app.sync_input.replace_selected_sessions(vec!["b".into()]);
        let group_id = app.sync_input.selected_group().unwrap().id.clone();
        app.set_send_command_target(SendCommandTarget::Group(group_id), cx);
        assert_eq!(app.resolve_send_command_targets().ids(), ["b"]);
        app.session.register_session_metadata("c", metadata);
        app.sync_input.add_selected_sessions(vec!["c".into()]);
        assert_eq!(app.resolve_send_command_targets().ids(), ["b", "c"]);
        app.sync_input.toggle_selected_enabled();
        assert!(app.resolve_send_command_targets().ids().is_empty());
        assert_eq!(app.resolve_send_command_targets().unavailable(), 2);
    });
}
