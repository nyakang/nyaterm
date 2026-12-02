use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{RenderImage, SharedString, px};

use super::{NewSessionMenuAnchor, ShellFeatureInit, ShellFeatureState, ShellPanelState};
use crate::models::{
    ActivityBarLayoutState, BottomPanelMode, NavItem, PanelResizeSide, PanelSide,
    WorkspacePaneNode, WorkspaceSplitDirection,
};

fn shell(mode: BottomPanelMode) -> ShellFeatureState {
    ShellFeatureState::new(shell_init(mode))
}

fn shell_init(mode: BottomPanelMode) -> ShellFeatureInit {
    ShellFeatureInit {
        status: "idle".to_string(),
        selected_nav: NavItem::Workspace,
        bottom_panel_mode: mode,
        command_bar_visible: false,
        quick_commands_height: 120.,
        command_send_height: 180.,
        active_left_panel: None,
        active_right_panel: None,
        left_open_panels: Vec::new(),
        right_open_panels: Vec::new(),
        panel_stack_sizes: HashMap::new(),
        panel_open_mode: crate::models::PanelOpenMode::Docked,
        panel_multi_open: false,
        left_sidebar_collapsed: true,
        right_inspector_collapsed: true,
        left_panel_width: 240.,
        right_panel_width: 320.,
        activity_bar_layout: ActivityBarLayoutState::default(),
    }
}

fn start_stack_resize(
    panels: &mut ShellPanelState,
    above: &str,
    below: &str,
    heights: &[(&str, f32)],
) -> bool {
    panels.start_stack_resize(
        PanelSide::Left,
        above.to_string(),
        below.to_string(),
        px(100.),
        &heights
            .iter()
            .map(|(id, height)| ((*id).to_string(), *height))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn closing_the_last_floating_side_leaves_the_other_side_dismissible() {
    for (first, last) in [
        (PanelSide::Left, PanelSide::Right),
        (PanelSide::Right, PanelSide::Left),
    ] {
        let mut shell = shell(BottomPanelMode::Hidden);
        shell
            .panels
            .set_floating_panel(first, Some(NavItem::Connections));
        shell
            .panels
            .set_floating_panel(last, Some(NavItem::AiAssistant));
        shell.panels.set_floating_panel(last, None);
        assert_eq!(shell.panels.last_floating_side, Some(first));
        shell.panels.set_floating_panel(last, None);
        assert_eq!(shell.panels.last_floating_side, Some(first));
        shell.panels.set_floating_panel(first, None);
        assert_eq!(shell.panels.last_floating_side, None);
    }
}

#[test]
fn quick_commands_toggle_hides_instead_of_restoring_the_previous_bottom_panel() {
    for initial in [BottomPanelMode::Hidden, BottomPanelMode::CommandSend] {
        let mut shell = shell(initial);
        shell.bottom_panel.toggle_quick_commands();
        assert_eq!(shell.bottom_panel_mode(), BottomPanelMode::QuickCommands);
        shell.bottom_panel.toggle_quick_commands();
        assert_eq!(shell.bottom_panel_mode(), BottomPanelMode::Hidden);
        assert_eq!(shell.quick_commands_height(), 120.);
        assert_eq!(shell.command_send_height(), 180.);
    }
}

#[test]
fn a_panel_closed_and_reopened_during_a_press_cannot_be_dismissed_by_that_press() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell
        .panels
        .set_floating_panel(PanelSide::Left, Some(NavItem::Connections));
    let id = shell.panels.begin_floating_press(
        gpui::point(px(500.), px(200.)),
        true,
        super::FloatingPressSource::Gpui,
    );
    shell.panels.set_floating_panel(PanelSide::Left, None);
    shell
        .panels
        .set_floating_panel(PanelSide::Left, Some(NavItem::Connections));
    assert!(
        shell
            .panels
            .take_floating_outside_press(id, super::FloatingPressSource::Gpui,)
            .is_none()
    );
}

#[test]
fn bottom_panel_resize_updates_only_the_mode_that_started_the_drag() {
    let mut shell = shell(BottomPanelMode::QuickCommands);

    assert!(shell.bottom_panel.start_resize(px(400.)));
    shell.bottom_panel.mode = BottomPanelMode::CommandSend;
    assert_eq!(shell.bottom_panel.update_resize(px(430.)), Some(90.));
    assert_eq!(shell.bottom_panel.quick_commands_height, 90.);
    assert_eq!(shell.bottom_panel.command_send_height, 180.);
    assert!(shell.bottom_panel.finish_resize());
    assert!(!shell.bottom_panel.finish_resize());
}

#[test]
fn command_send_resize_preserves_other_panels_and_clamps_to_usable_heights() {
    let mut shell = shell(BottomPanelMode::CommandSend);
    assert!(shell.bottom_panel.start_resize(px(400.)));
    assert_eq!(shell.bottom_panel.update_resize(px(1000.)), Some(120.));
    assert_eq!(shell.command_send_height(), 120.);
    assert_eq!(shell.bottom_panel.update_resize(px(-1000.)), Some(520.));
    assert_eq!(shell.command_send_height(), 520.);
    assert_eq!(shell.quick_commands_height(), 120.);
}

#[test]
fn command_send_restores_legacy_heights_inside_the_current_layout_range() {
    for (stored, expected) in [(60., 120.), (120., 120.), (180., 180.), (600., 520.)] {
        let shell = ShellFeatureState::new(ShellFeatureInit {
            command_send_height: stored,
            ..shell_init(BottomPanelMode::CommandSend)
        });
        assert_eq!(shell.command_send_height(), expected);
    }
}

#[test]
fn application_status_changes_only_through_owner_operations() {
    let mut shell = shell(BottomPanelMode::Hidden);

    assert_eq!(shell.status(), "idle");
    shell.set_status("connected");
    assert_eq!(shell.status(), "connected");
    shell.set_status(String::new());
    assert!(shell.status().is_empty());
}

#[test]
fn pane_focus_toggle_preserves_the_workspace_tree() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let tree = WorkspacePaneNode::Split {
        id: "split".to_string(),
        direction: WorkspaceSplitDirection::Horizontal,
        ratio_percent: 50,
        first: Box::new(WorkspacePaneNode::leaf("left".to_string())),
        second: Box::new(WorkspacePaneNode::leaf("right".to_string())),
    };
    shell
        .workspace
        .pane_roots
        .insert("workspace".to_string(), tree.clone());

    shell.set_pane_focus_mode(true);
    assert!(shell.pane_focus_mode());
    shell.set_pane_focus_mode(false);
    assert!(!shell.pane_focus_mode());
    assert_eq!(shell.workspace.pane_roots.get("workspace"), Some(&tree));
}

#[test]
fn wallpaper_cache_rejects_stale_background_results() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let image = || {
        Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]))
    };

    assert!(shell.request_wallpaper(Some("first.png".to_string())));
    assert!(!shell.request_wallpaper(Some("first.png".to_string())));
    assert!(shell.request_wallpaper(Some("second.png".to_string())));
    assert!(!shell.cache_wallpaper("first.png".to_string(), image(), 10, 20));
    assert!(shell.wallpaper_asset().is_none());

    assert!(shell.cache_wallpaper("second.png".to_string(), image(), 30, 40));
    assert_eq!(
        shell.wallpaper_asset().map(|asset| asset.dimensions()),
        Some((30, 40))
    );
    assert!(shell.request_wallpaper(None));
    assert!(shell.wallpaper_asset().is_none());
}

#[test]
fn resize_handle_hover_ignores_stale_activation_and_reuses_same_dwell() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let first = SharedString::from("first-resize-handle");
    let second = SharedString::from("second-resize-handle");

    let first_generation = shell
        .begin_resize_handle_hover(first.clone())
        .expect("first enter should arm dwell");
    assert!(shell.begin_resize_handle_hover(first.clone()).is_none());
    assert!(!shell.resize_handle_is_highlighted(&first));

    assert!(!shell.leave_resize_handle_hover(&first));
    assert!(!shell.activate_resize_handle_hover(&first, first_generation));

    let reentered_generation = shell
        .begin_resize_handle_hover(first.clone())
        .expect("re-enter should arm a new dwell");
    assert_ne!(reentered_generation, first_generation);
    assert!(shell.activate_resize_handle_hover(&first, reentered_generation));
    assert!(shell.resize_handle_is_highlighted(&first));
    assert!(shell.begin_resize_handle_hover(first.clone()).is_none());

    let second_generation = shell
        .begin_resize_handle_hover(second.clone())
        .expect("another handle should replace the active handle");
    assert!(!shell.resize_handle_is_highlighted(&first));
    assert!(shell.activate_resize_handle_hover(&second, second_generation));
    assert!(shell.leave_resize_handle_hover(&second));
    assert!(!shell.resize_handle_is_highlighted(&second));
}

#[test]
fn resize_handle_mouse_down_activates_immediately_and_invalidates_pending_dwell() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let id = SharedString::from("resize-handle");
    let generation = shell
        .begin_resize_handle_hover(id.clone())
        .expect("enter should arm dwell");

    shell.activate_resize_handle_immediately(id.clone());

    assert!(shell.resize_handle_is_highlighted(&id));
    assert!(!shell.activate_resize_handle_hover(&id, generation));
    assert!(shell.leave_resize_handle_hover(&id));
}

#[test]
fn hidden_bottom_panel_does_not_start_resize() {
    let mut shell = shell(BottomPanelMode::Hidden);

    assert!(!shell.bottom_panel.start_resize(px(400.)));
    assert!(shell.bottom_panel.resize.is_none());
}

#[test]
fn panel_resize_clamps_each_side_and_finishes_once() {
    let mut shell = shell(BottomPanelMode::Hidden);

    shell.panels.start_resize(PanelResizeSide::Left, px(100.));
    assert_eq!(
        shell.panels.update_resize(px(-100.)),
        Some((PanelResizeSide::Left, 160.))
    );
    assert!(shell.panels.finish_resize());
    assert!(!shell.panels.finish_resize());

    shell.panels.start_resize(PanelResizeSide::Right, px(100.));
    assert_eq!(
        shell.panels.update_resize(px(-500.)),
        Some((PanelResizeSide::Right, 720.))
    );
}

#[test]
fn panel_stack_resize_preserves_pair_weight() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.panels.stack_sizes.insert("above".to_string(), 2.);
    shell.panels.stack_sizes.insert("below".to_string(), 1.);
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 200.), ("below", 100.)],
    ));

    assert!(shell.panels.update_stack_resize(px(150.)));
    assert!((shell.panels.stack_sizes["above"] - 2.5).abs() < f32::EPSILON);
    let total = shell.panels.stack_sizes["above"] + shell.panels.stack_sizes["below"];
    assert!((total - 3.).abs() < f32::EPSILON);
    assert!(shell.panels.finish_stack_resize());
    assert!(!shell.panels.finish_stack_resize());
}

#[test]
fn panel_stack_resize_accepts_small_restored_weights_and_uses_measured_height() {
    // These are the decoded values of legacy ui_panel_stack_sizes entries
    // 20 and 30; neither the persistence units nor their meaning changes.
    let mut shell = ShellFeatureState::new(ShellFeatureInit {
        panel_stack_sizes: HashMap::from([
            ("above".to_string(), 20_f32 / 1000.),
            ("below".to_string(), 30_f32 / 1000.),
        ]),
        ..shell_init(BottomPanelMode::Hidden)
    });
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 360.), ("below", 540.)],
    ));

    assert!(shell.panels.update_stack_resize(px(190.)));
    assert!((shell.panels.stack_sizes["above"] - 0.025).abs() < 1e-8);
    assert!((shell.panels.stack_sizes["below"] - 0.025).abs() < 1e-8);
}

#[test]
fn panel_stack_resize_extreme_drags_keep_both_panels_at_least_48_pixels() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.panels.stack_sizes =
        HashMap::from([("above".to_string(), 0.02), ("below".to_string(), 0.03)]);
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 120.), ("below", 180.)],
    ));

    for (pointer, above_height) in [(-f32::MAX, 48.), (f32::MAX, 252.)] {
        assert!(shell.panels.update_stack_resize(px(pointer)));
        let above = shell.panels.stack_sizes["above"];
        let below = shell.panels.stack_sizes["below"];
        assert!((above + below - 0.05).abs() < 1e-8);
        assert!((above / (above + below) * 300. - above_height).abs() < 1e-4);
        assert!(above > 0. && below > 0.);
    }
}

#[test]
fn panel_stack_resize_uses_adjacent_pair_height_after_repeated_three_panel_drags() {
    let mut shell = shell(BottomPanelMode::Hidden);
    for (above, below, heights, pointer, expected) in [
        (
            "a",
            "b",
            [("a", 300.), ("b", 300.), ("c", 300.)],
            190.,
            [1.3, 0.7, 1.],
        ),
        (
            "b",
            "c",
            [("a", 390.), ("b", 210.), ("c", 300.)],
            -20.,
            [1.3, 0.3, 1.4],
        ),
        (
            "a",
            "b",
            [("a", 390.), ("b", 90.), ("c", 420.)],
            220.,
            [1.44, 0.16, 1.4],
        ),
    ] {
        assert!(start_stack_resize(
            &mut shell.panels,
            above,
            below,
            &heights
        ));
        assert!(shell.panels.update_stack_resize(px(pointer)));
        for (id, weight) in ["a", "b", "c"].into_iter().zip(expected) {
            assert!((shell.panels.stack_sizes[id] - weight).abs() < 1e-6);
        }
        assert!(shell.panels.finish_stack_resize());
    }
}

#[test]
fn panel_stack_resize_rebases_minimum_clamped_layout_without_moving_other_panels() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.panels.stack_sizes = HashMap::from([
        ("a".to_string(), 0.001),
        ("b".to_string(), 1.),
        ("c".to_string(), 1.),
    ]);
    let heights = [("a", 48.), ("b", 276.), ("c", 276.)];
    assert!(start_stack_resize(&mut shell.panels, "a", "b", &heights));
    let total: f32 = shell.panels.stack_sizes.values().sum();
    for (id, height) in heights {
        assert!((shell.panels.stack_sizes[id] / total * 600. - height).abs() < 1e-4);
    }
    let other_weight = shell.panels.stack_sizes["c"];
    assert!(shell.panels.update_stack_resize(px(160.)));
    assert_eq!(shell.panels.stack_sizes["c"], other_weight);
    assert!((shell.panels.stack_sizes["a"] / total * 600. - 108.).abs() < 1e-4);
}

#[test]
fn panel_stack_resize_cannot_shrink_panels_when_container_has_no_spare_height() {
    let mut shell = shell(BottomPanelMode::Hidden);
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 48.), ("below", 48.)],
    ));
    for pointer in [-f32::MAX, f32::MAX] {
        assert!(shell.panels.update_stack_resize(px(pointer)));
        assert_eq!(shell.panels.stack_sizes["above"], 1.);
        assert_eq!(shell.panels.stack_sizes["below"], 1.);
    }
}

#[test]
fn panel_stack_resize_rejects_invalid_geometry_without_changing_weights() {
    let mut shell = shell(BottomPanelMode::Hidden);
    for height in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!start_stack_resize(
            &mut shell.panels,
            "above",
            "below",
            &[("above", height), ("below", 100.)],
        ));
        assert!(shell.panels.stack_resize.is_none());
        assert!(shell.panels.stack_sizes.is_empty());
    }
    assert!(!start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[]
    ));
    assert!(!start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 100.)],
    ));
}

#[test]
fn panel_stack_resize_ignores_non_finite_pointer_coordinates() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let heights = [("above", 100.), ("below", 100.)];
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &heights
    ));
    let before = shell.panels.stack_sizes.clone();
    for pointer in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!shell.panels.update_stack_resize(px(pointer)));
        assert_eq!(shell.panels.stack_sizes, before);
    }
    assert!(!shell.panels.start_stack_resize(
        PanelSide::Right,
        "above".to_string(),
        "below".to_string(),
        px(f32::NAN),
        &[("above".to_string(), 100.), ("below".to_string(), 100.)],
    ));
}

#[test]
fn panel_stack_resize_handles_weights_whose_sum_exceeds_f32_range() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.panels.stack_sizes = HashMap::from([
        ("above".to_string(), f32::MAX),
        ("below".to_string(), f32::MAX),
    ]);
    assert!(start_stack_resize(
        &mut shell.panels,
        "above",
        "below",
        &[("above", 100.), ("below", 100.)],
    ));
    assert!(shell.panels.update_stack_resize(px(100.)));
    let before = shell.panels.stack_sizes.clone();
    assert!(!shell.panels.update_stack_resize(px(f32::MAX)));
    assert_eq!(shell.panels.stack_sizes, before);
}

#[test]
fn chrome_menu_transitions_are_mutually_exclusive() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.chrome.new_session_menu_anchor = Some(NewSessionMenuAnchor::MainTabStrip);
    shell.chrome.new_session_all_sessions_open = true;
    shell
        .chrome
        .new_session_group_menu_path
        .push("group".to_string());

    shell.chrome.toggle_open_tabs_menu();
    assert!(shell.chrome.open_tabs_menu_open);
    assert!(shell.chrome.new_session_menu_anchor.is_none());
    assert!(!shell.chrome.new_session_all_sessions_open);
    assert!(shell.chrome.new_session_group_menu_path.is_empty());

    assert!(
        shell
            .chrome
            .open_new_session_menu(NewSessionMenuAnchor::MainTabStrip)
    );
    assert!(!shell.chrome.open_tabs_menu_open);
    assert_eq!(
        shell.chrome.new_session_menu_anchor,
        Some(NewSessionMenuAnchor::MainTabStrip)
    );

    assert!(
        shell
            .chrome
            .open_new_session_menu(NewSessionMenuAnchor::TerminalLeaf("right".to_string()))
    );
    assert_eq!(
        shell.chrome.new_session_menu_anchor,
        Some(NewSessionMenuAnchor::TerminalLeaf("right".to_string()))
    );
    assert!(
        !shell
            .chrome
            .open_new_session_menu(NewSessionMenuAnchor::TerminalLeaf("right".to_string()))
    );
}

#[test]
fn root_menu_close_clears_every_owned_menu_branch() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.chrome.open_tabs_menu_open = true;
    shell.chrome.new_session_menu_anchor =
        Some(NewSessionMenuAnchor::TerminalLeaf("leaf".to_string()));
    shell.chrome.new_session_all_sessions_open = true;
    shell
        .chrome
        .new_session_group_menu_path
        .push("group".to_string());

    assert!(shell.close_root_menus());
    assert!(!shell.open_tabs_menu_is_open());
    assert!(!shell.new_session_menu_is_open());
    assert!(!shell.new_session_all_sessions_is_open());
    assert!(shell.new_session_group_menu_path().is_empty());
    assert!(!shell.close_root_menus());
}

#[test]
fn tab_strip_layout_tracks_overflow_and_reveals_active_tab_after_resize() {
    let mut shell = shell(BottomPanelMode::Hidden);

    assert!(shell.update_session_tab_strip_layout(false, px(640.)));
    assert!(shell.session_tab_scroll_into_view_pending());
    assert!(shell.consume_session_tab_scroll_into_view());
    assert!(!shell.session_tab_scroll_into_view_pending());
    assert!(shell.session_tab_strip_layout_is_current(false, px(640.)));

    assert!(shell.update_session_tab_strip_layout(true, px(640.)));
    assert!(shell.session_tab_strip_has_overflow());
    assert!(!shell.session_tab_scroll_into_view_pending());

    assert!(shell.update_session_tab_strip_layout(true, px(480.)));
    assert!(shell.session_tab_scroll_into_view_pending());
    assert!(!shell.session_tab_strip_layout_is_current(true, px(640.)));
}

#[test]
fn connection_failure_cleanup_always_clears_name_and_error() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.set_last_connect_failure("host".to_string(), "denied".to_string());

    assert!(shell.clear_last_connect_failure());
    assert_eq!(shell.last_connect_failure_name(), None);
    assert_eq!(shell.last_connect_failure_error(), None);
    assert!(!shell.clear_last_connect_failure());
}

#[test]
fn viewport_tracks_only_real_geometry_changes_and_title_drag_deadline() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let now = Instant::now();
    assert!(!shell.viewport.update_size((1280., 800.), now));
    assert!(shell.viewport.update_size((1024., 768.), now));
    assert_eq!(shell.viewport.last_change_at, Some(now));

    shell
        .viewport
        .mark_title_drag(now, Duration::from_millis(10));
    assert!(shell.viewport.title_drag_active(now));
    assert!(
        !shell
            .viewport
            .title_drag_active(now + Duration::from_millis(10))
    );
}

#[test]
fn diagnostic_throttle_is_keyed_and_advances_after_interval() {
    let mut shell = shell(BottomPanelMode::Hidden);
    let now = Instant::now();
    let throttle = Duration::from_secs(2);

    assert!(shell.diagnostics.should_log("session", now, throttle));
    assert!(
        !shell
            .diagnostics
            .should_log("session", now + Duration::from_secs(1), throttle)
    );
    assert!(shell.diagnostics.should_log("frame", now, throttle));
    assert!(
        shell
            .diagnostics
            .should_log("session", now + Duration::from_secs(2), throttle)
    );
    assert!(
        shell
            .diagnostics
            .should_log("clock", now + Duration::from_secs(2), throttle)
    );
    assert!(shell.diagnostics.should_log("clock", now, throttle));
}

#[test]
fn workspace_rebuilds_and_renames_tab_ownership() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.workspace.pane_roots.insert(
        "root".to_string(),
        WorkspacePaneNode::Split {
            id: "split".to_string(),
            direction: WorkspaceSplitDirection::Vertical,
            ratio_percent: 50,
            first: Box::new(WorkspacePaneNode::leaf("root".to_string())),
            second: Box::new(WorkspacePaneNode::leaf("leaf".to_string())),
        },
    );
    shell.workspace.rebuild_tab_owners();
    assert_eq!(shell.workspace.tab_owner["leaf"], "root");

    shell.workspace.replace_session_id("root", "renamed");
    assert!(shell.workspace.pane_roots.contains_key("renamed"));
    assert_eq!(shell.workspace.tab_owner["leaf"], "renamed");
    assert_eq!(shell.workspace.tab_owner["renamed"], "renamed");
}

#[test]
fn workspace_rekeys_split_root_before_closing_the_root_pane() {
    let mut shell = shell(BottomPanelMode::Hidden);
    shell.workspace.pane_roots.insert(
        "root".to_string(),
        WorkspacePaneNode::Split {
            id: "split".to_string(),
            direction: WorkspaceSplitDirection::Horizontal,
            ratio_percent: 50,
            first: Box::new(WorkspacePaneNode::leaf("root".to_string())),
            second: Box::new(WorkspacePaneNode::leaf("survivor".to_string())),
        },
    );
    shell.workspace.rebuild_tab_owners();

    assert!(
        shell
            .workspace
            .rekey_pane_root("root", "survivor".to_string())
    );
    shell.workspace.remove_session("root");

    assert!(!shell.workspace.pane_roots.contains_key("root"));
    assert!(shell.workspace.pane_roots.contains_key("survivor"));
    assert_eq!(shell.workspace.tab_owner["survivor"], "survivor");
}

#[test]
fn docked_floating_mode_does_not_derive_multi_open() {
    use crate::models::PanelOpenMode;
    let mut shell = shell(BottomPanelMode::Hidden);

    assert_eq!(shell.panel_open_mode(), PanelOpenMode::Docked);
    assert!(!shell.panel_multi_open());
    assert!(!shell.panel_is_floating());

    shell.panels.multi_open = true;
    shell.panels.set_open_mode(PanelOpenMode::Floating);
    assert_eq!(shell.panel_open_mode(), PanelOpenMode::Floating);
    assert!(shell.panel_multi_open());
    assert!(shell.panel_is_floating());

    shell.panels.set_open_mode(PanelOpenMode::Docked);
    assert!(shell.panel_multi_open());
    assert!(!shell.panel_is_floating());
}
use super::super::window_state::{TerminalWindowDockResult, TerminalWindowReconcileResult};
use crate::models::{SmartSplitMode, TabDockEdge, TabDockZone};
#[test]
fn terminal_window_owner_reconciles_tabs_and_reconnect_ids_atomically() {
    let mut state = shell(crate::models::BottomPanelMode::Hidden);
    let initial = vec!["alpha".to_string(), "beta".to_string()];
    let focused = state
        .apply_smart_split(&initial, SmartSplitMode::Vertical, Some("beta"))
        .expect("layout");

    let live = vec!["beta".to_string(), "gamma".to_string()];
    let result = state.reconcile_terminal_windows(&live, focused.as_deref(), Some("gamma"));
    assert!(matches!(
        result,
        TerminalWindowReconcileResult::Reconciled { .. }
    ));
    assert!(state.replace_terminal_window_tab_id("beta", "beta-reconnected"));

    let root = state.workspace.windows.tree.as_ref().expect("window tree");
    assert_eq!(
        root.collect_tab_ids()
            .into_iter()
            .collect::<std::collections::HashSet<_>>(),
        ["beta-reconnected".to_string(), "gamma".to_string()]
            .into_iter()
            .collect()
    );
}
#[test]
fn terminal_window_owner_docks_and_clears_transient_targets() {
    let mut state = shell(crate::models::BottomPanelMode::Hidden);
    let leaf_id = state
        .ensure_terminal_windows_root(
            vec!["alpha".to_string(), "beta".to_string()],
            Some("alpha".to_string()),
        )
        .expect("leaf");
    assert!(
        state.set_terminal_window_drop(leaf_id.clone(), TabDockZone::Edge(TabDockEdge::Right),)
    );
    assert_eq!(
        state.terminal_window_drop_for_leaf(&leaf_id),
        Some(TabDockZone::Edge(TabDockEdge::Right))
    );

    let result = state.dock_tab_on_terminal_window_leaf(
        "alpha",
        &leaf_id,
        TabDockZone::Edge(TabDockEdge::Right),
    );
    assert!(matches!(result, TerminalWindowDockResult::Docked { .. }));
    assert!(state.terminal_windows_is_multi_leaf());
    assert!(state.terminal_window_drop_for_leaf(&leaf_id).is_none());

    assert!(state.set_terminal_file_drop_hover(Some("alpha".to_string())));
    assert!(state.terminal_file_drop_hover_matches("alpha"));
    assert!(!state.clear_terminal_file_drop_hover_for_session("beta"));
    assert!(state.terminal_file_drop_hover_matches("alpha"));
    assert!(state.clear_terminal_file_drop_hover_for_session("alpha"));
    assert!(!state.terminal_file_drop_hover_is_pending());

    assert!(state.set_terminal_file_drop_hover(Some("alpha".to_string())));
    assert!(state.clear_terminal_file_drop_hover());
    assert!(!state.terminal_file_drop_hover_is_pending());
}
#[test]
fn terminal_window_owner_round_trips_restorable_multi_leaf_layout() {
    let mut state = shell(crate::models::BottomPanelMode::Hidden);
    let ordered = vec!["alpha".to_string(), "beta".to_string()];
    state
        .apply_smart_split(&ordered, SmartSplitMode::Horizontal, Some("beta"))
        .expect("layout");
    let layout = state
        .serialize_terminal_window_layout(&ordered)
        .expect("serialized layout");

    let mut restored = shell(crate::models::BottomPanelMode::Hidden);
    restored.complete_terminal_windows_restore();
    assert!(restored.terminal_windows_restore_is_complete());
    restored.mark_terminal_windows_restore_pending();
    assert!(!restored.terminal_windows_restore_is_complete());
    restored
        .restore_terminal_window_layout(&layout, &ordered, Some("beta"))
        .expect("restored layout");

    assert!(restored.terminal_windows_is_multi_leaf());
    assert_eq!(
        restored
            .workspace
            .windows
            .tree
            .as_ref()
            .expect("window tree")
            .collect_tab_ids()
            .into_iter()
            .collect::<std::collections::HashSet<_>>(),
        ordered.into_iter().collect()
    );
}
#[test]
fn single_group_restore_keeps_the_saved_tab_selection_and_order() {
    let mut state = shell(crate::models::BottomPanelMode::Hidden);
    let ordered = vec!["alpha".to_string(), "beta".to_string()];
    state.ensure_terminal_windows_root(ordered.clone(), Some("beta".to_string()));
    let saved = state
        .serialize_terminal_window_layout(&ordered)
        .expect("single group layout");
    let mut restored = shell(crate::models::BottomPanelMode::Hidden);
    let group = restored
        .restore_terminal_window_layout(&saved, &ordered, Some("alpha"))
        .unwrap()
        .unwrap();
    assert_eq!(
        restored.terminal_group_tabs(&group),
        Some((ordered, Some("beta".to_string())))
    );
}
