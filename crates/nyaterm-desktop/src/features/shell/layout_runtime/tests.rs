use gpui::TestAppContext;
use nyaterm_core::models::workspace_layout::{
    BaseLayoutMode, LayoutBottomPanel, LayoutTitleBar, WorkspaceLayoutOverrides,
    WorkspaceLayoutProfiles,
};

use crate::features::test_support::app_with_visible_local_session;
use crate::models::{
    BottomPanelMode, NavItem, PanelOpenMode, PanelSide, TerminalWindowNode, WorkspaceSplitDirection,
};
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn capturing_layout_keeps_unsupported_panel_choices_until_explicitly_replaced() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-future-panels");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut profiles = WorkspaceLayoutProfiles::default();
        let saved = &mut profiles.standard.panels;
        saved.active_left_panel = Some("future_left_panel".into());
        saved.active_right_panel = Some("future_right_panel".into());
        saved.bottom_panel_mode = "future_bottom".into();
        saved.panel_open_mode = "future_open".into();
        app.restore_workspace_layout_profiles(Some(profiles));
        app.shell.panels.active_left = None;
        app.shell.panels.active_right = None;
        app.shell.panels.open_mode = PanelOpenMode::Docked;
        app.shell
            .set_bottom_panel_mode_silent(BottomPanelMode::Hidden);
        let captured = app.capture_workspace_layout_profiles().unwrap();
        assert_eq!(
            captured.standard.panels.active_left_panel.as_deref(),
            Some("future_left_panel")
        );
        assert_eq!(
            captured.standard.panels.active_right_panel.as_deref(),
            Some("future_right_panel")
        );
        assert_eq!(captured.standard.panels.bottom_panel_mode, "future_bottom");
        assert_eq!(captured.standard.panels.panel_open_mode, "future_open");
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Standard,
            WorkspaceLayoutOverrides {
                bottom_panel: LayoutBottomPanel::Hidden,
                ..Default::default()
            },
            "docked".into(),
            cx,
        );
        app.ensure_panel_open(NavItem::Transfers, cx);
        let chosen = app.capture_workspace_layout_profiles().unwrap();
        assert_eq!(
            chosen.standard.panels.active_left_panel.as_deref(),
            Some("fileExplorer")
        );
        assert_eq!(chosen.standard.panels.panel_open_mode, "docked");
        assert_eq!(chosen.standard.panels.bottom_panel_mode, "hidden");
    });
}

#[test]
fn base_profiles_remember_independent_panels_and_focus_never_persists_temporary_changes() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-profiles");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.shell.panels.left_width = 310.;
        app.shell.panels.active_left = Some(NavItem::Transfers);
        app.shell.panels.left_collapsed = false;
        app.shell
            .set_bottom_panel_mode_silent(BottomPanelMode::QuickCommands);
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        assert_eq!(app.shell.bottom_panel_mode(), BottomPanelMode::Hidden);
        app.shell.panels.left_width = 220.;
        app.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
        assert_eq!(app.shell.left_panel_width(), 310.);
        assert_eq!(
            app.shell.bottom_panel_mode(),
            BottomPanelMode::QuickCommands
        );
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        assert_eq!(app.shell.left_panel_width(), 220.);
        let before = app.capture_workspace_ui_state();
        app.toggle_workspace_focus(cx);
        assert!(app.workspace_focus_active());
        app.shell.panels.left_width = 430.;
        app.open_or_toggle_panel(NavItem::AiAssistant, cx);
        assert_eq!(app.capture_workspace_ui_state(), before);
        app.toggle_workspace_focus(cx);
        assert!(!app.workspace_focus_active());
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Compact);
        assert_eq!(app.shell.left_panel_width(), 220.);
        assert_eq!(app.session.active_id(), Some("local"));
    });
}

#[test]
fn editing_inactive_profile_preferences_preserves_active_geometry() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-preferences");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.shell.panels.left_width = 330.;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Compact,
            WorkspaceLayoutOverrides {
                title_bar: LayoutTitleBar::Separate,
                ..Default::default()
            },
            "floating".into(),
            cx,
        );
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
        assert_eq!(app.shell.left_panel_width(), 330.);
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        assert!(!app.workspace_title_tabs_integrated());
        assert!(app.shell.panel_is_floating());
    });
}

#[test]
fn focus_keeps_the_current_session_and_temporary_pinning_out_of_saved_layout() {
    let root = TestConfigDir::new("nyaterm-workspace-focus-current-session");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "first");
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata("first").unwrap().clone();
        app.session.register_session_metadata("second", metadata);
        let base = app.capture_workspace_layout_profiles();
        app.toggle_workspace_focus(cx);
        app.activate_session_id("second", cx);
        app.open_or_toggle_panel(NavItem::AiAssistant, cx);
        let side = app.panel_side_for_item(NavItem::AiAssistant).unwrap();
        app.toggle_workspace_focus_panel_pin(side, cx);
        assert!(app.workspace_focus_panel_pinned(side));
        assert_eq!(app.capture_workspace_layout_profiles(), base);
        app.toggle_workspace_focus(cx);
        assert_eq!(app.session.active_id(), Some("second"));
        assert!(!app.workspace_focus_panel_pinned(side));
        assert!(!app.workspace_focus_active());
    });
}

#[test]
fn title_integration_follows_tab_group_count_and_keeps_group_identity() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-tab-groups");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        let leaf = TerminalWindowNode::Leaf {
            id: "group-a".into(),
            active_tab_id: Some("local".into()),
            tab_ids: vec!["local".into()],
        };
        app.shell.restore_terminal_window_tree(Some(leaf.clone()));
        assert!(app.workspace_title_tabs_integrated());
        app.shell
            .restore_terminal_window_tree(Some(TerminalWindowNode::Split {
                id: "split".into(),
                direction: WorkspaceSplitDirection::Vertical,
                ratio_percent: 50,
                first: Box::new(leaf.clone()),
                second: Box::new(TerminalWindowNode::Leaf {
                    id: "group-b".into(),
                    active_tab_id: None,
                    tab_ids: vec![],
                }),
            }));
        assert!(!app.workspace_title_tabs_integrated());
        app.shell.restore_terminal_window_tree(Some(leaf));
        assert!(app.workspace_title_tabs_integrated());
    });
}

#[test]
fn focus_hides_rails_without_disabling_panel_visibility_or_changing_another_window() {
    let first_root = TestConfigDir::new("nyaterm-workspace-layout-window-a");
    let second_root = TestConfigDir::new("nyaterm-workspace-layout-window-b");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let first = app_with_visible_local_session(&mut cx, first_root.path(), "a");
    let second = app_with_visible_local_session(&mut cx, second_root.path(), "b");
    first.update(&mut cx, |app, cx| {
        app.toggle_workspace_focus(cx);
        assert_eq!(
            app.workspace_activity_bar_width(crate::features::runtime_jobs::ActivitySide::Left),
            0.
        );
        assert_eq!(
            app.workspace_activity_bar_width(crate::features::runtime_jobs::ActivitySide::Right),
            0.
        );
        app.ensure_panel_open(NavItem::AiAssistant, cx);
        assert!(app.panel_is_rendered(NavItem::AiAssistant));
        assert!(!app.workspace_focus_panel_pinned(PanelSide::Left));
    });
    second.update(&mut cx, |app, _| {
        assert!(!app.workspace_focus_active());
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
        assert_eq!(
            app.effective_ui_metrics().density,
            nyaterm_ui::sizing::UiDensity::Standard
        );
    });
}

#[test]
fn exiting_focus_restores_the_preexisting_transient_floating_panels() {
    let root = TestConfigDir::new("nyaterm-workspace-focus-floating");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.set_panel_open_mode(crate::models::PanelOpenMode::Floating, cx);
        app.ensure_panel_open(NavItem::AiAssistant, cx);
        let side = app.panel_side_for_item(NavItem::AiAssistant).unwrap();
        app.toggle_workspace_focus(cx);
        assert!(!app.panel_is_rendered(NavItem::AiAssistant));
        app.toggle_workspace_focus(cx);
        assert_eq!(app.shell.floating_panel(side), Some(NavItem::AiAssistant));
        assert!(app.panel_is_rendered(NavItem::AiAssistant));
    });
}

#[test]
fn focus_restores_open_drawers_and_the_recording_panel_fallback() {
    let root = TestConfigDir::new("nyaterm-workspace-focus-drawers");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.shell.panels.mobile_left_open = true;
        app.shell.panels.mobile_right_open = true;
        app.shell.panels.active_right = None;
        app.shell.panels.right_focus = crate::models::RightFocus::Recording;
        app.shell.panels.right_collapsed = false;
        app.toggle_workspace_focus(cx);
        assert!(!app.shell.mobile_left_panel_open());
        assert!(!app.shell.mobile_right_panel_open());
        app.toggle_workspace_focus(cx);
        assert!(app.shell.mobile_left_panel_open());
        assert!(app.shell.mobile_right_panel_open());
        assert_eq!(app.current_right_panel(), Some(NavItem::Recording));
    });
}

#[test]
fn selecting_the_current_base_restores_focus_and_keeps_existing_floating_panels() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-same-mode");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.set_panel_open_mode(crate::models::PanelOpenMode::Floating, cx);
        app.ensure_panel_open(NavItem::AiAssistant, cx);
        let side = app.panel_side_for_item(NavItem::AiAssistant).unwrap();
        app.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
        assert_eq!(app.shell.floating_panel(side), Some(NavItem::AiAssistant));
        app.toggle_workspace_focus(cx);
        app.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
        assert!(!app.workspace_focus_active());
        assert_eq!(app.shell.floating_panel(side), Some(NavItem::AiAssistant));
    });
}

#[test]
fn dismissing_focus_tools_closes_an_unpinned_panel_even_when_the_last_panel_is_pinned() {
    let root = TestConfigDir::new("nyaterm-workspace-focus-dismiss-tools");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.toggle_workspace_focus(cx);
        app.shell
            .panels
            .set_floating_panel(PanelSide::Left, Some(NavItem::Connections));
        app.shell
            .panels
            .set_floating_panel(PanelSide::Right, Some(NavItem::AiAssistant));
        app.toggle_workspace_focus_panel_pin(PanelSide::Right, cx);
        assert!(app.close_last_floating_panel(cx));
        assert_eq!(app.shell.floating_panel(PanelSide::Left), None);
        assert_eq!(
            app.shell.floating_panel(PanelSide::Right),
            Some(NavItem::AiAssistant)
        );
        assert!(!app.close_last_floating_panel(cx));
        assert!(app.workspace_focus_active());
    });
}

#[test]
fn returning_bottom_panel_to_auto_restores_compact_default_without_resetting_unrelated_edits() {
    use nyaterm_core::models::workspace_layout::LayoutBottomPanel;

    let root = TestConfigDir::new("nyaterm-workspace-bottom-auto");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        let mut overrides = app
            .workspace_layout_profile(BaseLayoutMode::Compact)
            .overrides;
        overrides.bottom_panel = LayoutBottomPanel::Visible;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Compact,
            overrides.clone(),
            "docked".into(),
            cx,
        );
        assert_eq!(
            app.shell.bottom_panel_mode(),
            BottomPanelMode::QuickCommands
        );
        overrides.bottom_panel = LayoutBottomPanel::Auto;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Compact,
            overrides.clone(),
            "docked".into(),
            cx,
        );
        assert_eq!(app.shell.bottom_panel_mode(), BottomPanelMode::Hidden);

        app.shell
            .set_bottom_panel_mode_silent(BottomPanelMode::QuickCommands);
        overrides.title_bar = LayoutTitleBar::Separate;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Compact,
            overrides,
            "docked".into(),
            cx,
        );
        assert_eq!(
            app.shell.bottom_panel_mode(),
            BottomPanelMode::QuickCommands
        );

        app.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
        let mut overrides = app
            .workspace_layout_profile(BaseLayoutMode::Standard)
            .overrides;
        overrides.bottom_panel = LayoutBottomPanel::Visible;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Standard,
            overrides.clone(),
            "docked".into(),
            cx,
        );
        overrides.bottom_panel = LayoutBottomPanel::Auto;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Standard,
            overrides,
            "docked".into(),
            cx,
        );
        assert_eq!(
            app.shell.bottom_panel_mode(),
            BottomPanelMode::QuickCommands
        );
    });
}
