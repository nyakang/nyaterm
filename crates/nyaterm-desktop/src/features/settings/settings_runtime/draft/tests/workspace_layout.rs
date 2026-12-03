use gpui::TestAppContext;
use nyaterm_core::models::workspace_layout::{BaseLayoutMode, LayoutActivityBars, LayoutTitleBar};

use super::{app, finish_settings_apply};

#[test]
fn layout_preferences_are_staged_without_preview_and_cancel_preserves_live_layout() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.stage_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        app.stage_workspace_layout_option("workspace-layout-titlebar", "separate", cx);
        assert!(app.settings_draft_dirty());
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
        assert_ne!(
            app.workspace_layout_profile(BaseLayoutMode::Compact)
                .overrides
                .title_bar,
            LayoutTitleBar::Separate
        );
        app.cancel_settings(cx);
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
        assert_ne!(
            app.workspace_layout_profile(BaseLayoutMode::Compact)
                .overrides
                .title_bar,
            LayoutTitleBar::Separate
        );
    });
}

#[test]
fn applying_layout_draft_keeps_both_modes_edits_and_only_then_switches_current_window() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.stage_workspace_layout_option("workspace-layout-activity", "left", cx);
        app.stage_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        app.stage_workspace_layout_option("workspace-layout-titlebar", "separate", cx);
        app.stage_workspace_layout_mode(BaseLayoutMode::Standard, cx);
        assert_eq!(
            app.settings
                .workspace_layout_draft()
                .unwrap()
                .selected()
                .overrides
                .activity_bars,
            LayoutActivityBars::Left
        );
        app.stage_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, _| {
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Compact);
        assert_eq!(
            app.workspace_layout_profile(BaseLayoutMode::Standard)
                .overrides
                .activity_bars,
            LayoutActivityBars::Left
        );
        assert_eq!(
            app.workspace_layout_profile(BaseLayoutMode::Compact)
                .overrides
                .title_bar,
            LayoutTitleBar::Separate
        );
        assert!(!app.settings_draft_dirty());
    });
}

#[test]
fn focus_is_immediate_without_dirtying_a_layout_draft_or_canceling_other_edits() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_workspace_focus(cx);
        assert!(app.workspace_focus_active());
        assert!(!app.settings_draft_dirty());
        app.stage_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        app.toggle_workspace_focus(cx);
        assert!(!app.workspace_focus_active());
        assert!(app.settings_draft_dirty());
        assert_eq!(
            app.settings.workspace_layout_draft().unwrap().selected_mode,
            BaseLayoutMode::Compact
        );
        app.cancel_settings(cx);
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Standard);
    });
}

#[test]
fn applying_unrelated_settings_does_not_restore_a_stale_layout_selection() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
        assert!(!app.settings_draft_dirty());
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, _| {
        assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Compact);
        assert!(!app.settings_draft_dirty());
    });
}

#[test]
fn conflicting_live_layout_preference_blocks_apply_and_keeps_the_draft() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.stage_workspace_layout_option("workspace-layout-activity", "left", cx);
        let mut profile = app.workspace_layout_profile(BaseLayoutMode::Standard);
        profile.overrides.activity_bars = LayoutActivityBars::Right;
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Standard,
            profile.overrides,
            profile.panels.panel_open_mode,
            cx,
        );
        app.apply_settings_draft(false, cx);
        assert!(app.settings_draft_dirty());
        assert_eq!(
            app.settings
                .workspace_layout_draft()
                .unwrap()
                .standard
                .overrides
                .activity_bars,
            LayoutActivityBars::Left
        );
        assert_eq!(
            app.workspace_layout_profile(BaseLayoutMode::Standard)
                .overrides
                .activity_bars,
            LayoutActivityBars::Right
        );
        app.cancel_settings(cx);
        assert_eq!(
            app.workspace_layout_profile(BaseLayoutMode::Standard)
                .overrides
                .activity_bars,
            LayoutActivityBars::Right
        );
    });
}

#[test]
fn layout_apply_merges_unedited_live_fields_and_accepts_matching_concurrent_edits() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.stage_workspace_layout_option("workspace-layout-titlebar", "separate", cx);
        app.stage_workspace_layout_option("workspace-layout-panels", "floating", cx);
        let mut profile = app.workspace_layout_profile(BaseLayoutMode::Standard);
        profile.overrides.title_bar = LayoutTitleBar::Separate;
        profile.overrides.activity_bars = LayoutActivityBars::Right;
        profile
            .overrides
            .extra
            .insert("future_override".into(), serde_json::json!({"value": 42}));
        app.update_workspace_layout_profile_preferences(
            BaseLayoutMode::Standard,
            profile.overrides,
            profile.panels.panel_open_mode,
            cx,
        );
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, _| {
        let profile = app.workspace_layout_profile(BaseLayoutMode::Standard);
        assert_eq!(profile.overrides.title_bar, LayoutTitleBar::Separate);
        assert_eq!(profile.overrides.activity_bars, LayoutActivityBars::Right);
        assert_eq!(profile.panels.panel_open_mode, "floating");
        assert_eq!(
            profile.overrides.extra.get("future_override"),
            Some(&serde_json::json!({"value": 42}))
        );
        assert!(!app.settings_draft_dirty());
    });
}
