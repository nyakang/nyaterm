use gpui::{
    Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window, div,
    prelude::*, px, size,
};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;

use crate::features::layout::title_bar::definition::TitleMenuCommand;
use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::models::BottomPanelMode;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct LayoutFixture(Entity<NyaTermApp>);

impl Render for LayoutFixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |app, cx| {
            nyaterm_ui::sizing::publish_window_metrics(window, app.effective_ui_metrics(), cx);
            let palette = app.theme_palette();
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(app.title_bar(window, cx))
                .child(app.workspace_surface(palette, window, cx))
        })
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

#[test]
fn compact_tabs_fit_the_title_bar_and_focus_bottom_tools_preserve_terminal_geometry() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-render");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.session.mark_restore_complete();
        app.shell.set_workspace_pane_layout_restored(true);
        app.shell.complete_terminal_windows_restore();
        app.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
    });
    let (_, ref mut cx) = cx.add_window_view(|_, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        LayoutFixture(app.clone())
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    draw(cx);
    let tab = cx
        .debug_bounds("session-tab-local")
        .expect("integrated tab");
    let title_height = app.read_with(cx, |app, _| px(app.workspace_title_bar_height()));
    assert_eq!(tab.size.height, title_height - px(1.));
    assert!(tab.origin.y >= px(0.) && tab.bottom() <= title_height);
    assert!(tab.size.width >= px(96.));

    app.update(cx, |app, cx| app.toggle_workspace_focus(cx));
    draw(cx);
    let before = app.read_with(cx, |app, _| app.shell.terminal_workspace_size().unwrap());
    app.update(cx, |app, cx| {
        app.set_bottom_panel_mode(BottomPanelMode::CommandSend);
        cx.notify();
    });
    draw(cx);
    let overlay = cx
        .debug_bounds("focus-bottom-panel")
        .expect("temporary bottom tools");
    assert!(overlay.size.height > px(0.));
    assert_eq!(overlay.bottom(), px(800.));
    assert_eq!(
        app.read_with(cx, |app, _| app.shell.terminal_workspace_size().unwrap()),
        before,
        "opening a temporary Focus tool must not resize the terminal"
    );
    app.update(cx, |app, cx| app.toggle_workspace_focus(cx));
    draw(cx);
    assert!(cx.debug_bounds("focus-bottom-panel").is_none());
    assert_eq!(
        app.read_with(cx, |app, _| app.shell.bottom_panel_mode()),
        BottomPanelMode::Hidden
    );
}

#[test]
fn layout_menu_stays_on_the_right_and_tools_only_appear_in_compact_or_focus() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-controls");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.session.mark_restore_complete();
        app.shell.set_workspace_pane_layout_restored(true);
        app.shell.complete_terminal_windows_restore();
    });
    let (_, ref mut cx) = cx.add_window_view(|_, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        LayoutFixture(app.clone())
    });
    for width in [1200., 700., 430.] {
        app.update(cx, |app, _| {
            app.shell.set_viewport_size_for_test((width, 800.))
        });
        cx.simulate_resize(size(px(width), px(800.)));
        for (command, tools_visible, selected_index) in [
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Standard),
                false,
                0,
            ),
            (TitleMenuCommand::EnterWorkspaceFocus, true, 3),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Standard),
                false,
                0,
            ),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Compact),
                true,
                1,
            ),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Modern),
                false,
                2,
            ),
            (TitleMenuCommand::EnterWorkspaceFocus, true, 3),
            (TitleMenuCommand::EnterWorkspaceFocus, true, 3),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Modern),
                false,
                2,
            ),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Compact),
                true,
                1,
            ),
            (
                TitleMenuCommand::SetWorkspaceLayoutMode(BaseLayoutMode::Standard),
                false,
                0,
            ),
        ] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.execute_title_menu_command(&command, window, cx);
                    let items = app.workspace_layout_menu_definitions(cx);
                    assert_eq!(items.iter().filter(|item| item.checked).count(), 1);
                    assert!(items[selected_index].checked);
                });
            });
            draw(cx);
            let platform_shows_logo = cx.update(|window, _| {
                !cfg!(target_os = "macos")
                    && !(cfg!(target_os = "linux")
                        && matches!(window.window_decorations(), gpui::Decorations::Server))
            });
            assert_eq!(
                cx.debug_bounds("workspace-title-logo").is_some(),
                platform_shows_logo && matches!(selected_index, 0 | 2)
            );
            let layout = cx
                .debug_bounds("workspace-layout-control")
                .expect("layout trigger");
            assert!(layout.origin.x > px(width / 2.));
            assert!(layout.right() <= px(width));
            assert_eq!(
                cx.debug_bounds("workspace-tools-control").is_some(),
                tools_visible
            );
            if let Some(tools) = cx.debug_bounds("workspace-tools-control") {
                assert!(tools.right() < layout.origin.x);
            }
        }
    }
}

#[test]
fn modern_layout_renders_separate_connected_tabs_and_restores_after_focus() {
    let root = TestConfigDir::new("nyaterm-workspace-layout-modern-render");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.session.mark_restore_complete();
        app.shell.set_workspace_pane_layout_restored(true);
        app.shell.complete_terminal_windows_restore();
        app.set_workspace_layout_mode(BaseLayoutMode::Modern, cx);
    });
    let (_, ref mut cx) = cx.add_window_view(|_, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        LayoutFixture(app.clone())
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    draw(cx);
    let tab = cx
        .debug_bounds("session-tab-local")
        .expect("modern connected tab");
    let title_height = app.read_with(cx, |app, _| px(app.workspace_title_bar_height()));
    let expected_tab_height = app.read_with(cx, |app, _| px(app.workspace_tab_height()));
    assert_eq!(
        tab.origin.y,
        title_height + px(1.),
        "modern connected tab must sit flush inside the 1px card border without a grey gap"
    );
    assert_eq!(tab.size.height, expected_tab_height);
    assert!(app.read_with(cx, |app, _| app.workspace_modern_chrome()));

    app.update(cx, |app, cx| app.toggle_workspace_focus(cx));
    draw(cx);
    assert!(!app.read_with(cx, |app, _| app.workspace_modern_chrome()));
    app.update(cx, |app, cx| app.toggle_workspace_focus(cx));
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.workspace_modern_chrome()));
    assert_eq!(
        app.read_with(cx, |app, _| app.workspace_layout_mode()),
        BaseLayoutMode::Modern
    );
}
