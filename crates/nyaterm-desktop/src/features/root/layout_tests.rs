use gpui::{
    Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window, div,
    prelude::*, px, size,
};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;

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
    let (_, cx) = cx.add_window_view(|_, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        LayoutFixture(app.clone())
    });
    cx.simulate_resize(size(px(1200.), px(800.)));
    draw(cx);
    let tab = cx
        .debug_bounds("session-tab-local")
        .expect("integrated tab");
    assert_eq!(tab.size.height, px(28.));
    assert!(tab.origin.y >= px(0.) && tab.bottom() <= px(40.));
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
