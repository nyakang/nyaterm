use super::{SettingsBodyHost, app, draw};
use crate::models::{NavItem, SettingsTab};
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    ParentElement as _, Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase, Window, div, point,
    px, size,
};
use nyaterm_ui::NyaScrollable as _;

struct ScrollHost {
    body: Entity<SettingsBodyHost>,
    scroll: ScrollHandle,
    width: f32,
}

impl Render for ScrollHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(self.width))
            .h(px(600.))
            .child(
                div()
                    .id("font-drag-scroll-viewport")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(self.body.clone()),
            )
            .vertical_scrollbar(&self.scroll)
    }
}

#[test]
fn quick_font_drags_preserve_off_center_grips_in_scrolled_and_narrow_panes() {
    for width in [760., 360.] {
        let dir = TestConfigDir::new("nyaterm-quick-font-drag");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app(&mut cx, dir.path());
        cx.update(nyaterm_ui::init_components);
        app.update(&mut cx, |app, cx| {
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.focus_settings_tab(SettingsTab::Appearance, cx);
            app.update_ui_font_family("Inter, Arial, Verdana", cx);
            app.update_terminal_font_family("JetBrains Mono, Consolas, Cascadia Mono", cx);
            app.flush_settings_panel_snapshots(cx);
        });
        let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
        let body = cx.new(|_| SettingsBodyHost { panel, width });
        let scroll = ScrollHandle::new();
        let (_, ref mut vcx) = cx.add_window_view(|_, _| ScrollHost {
            body,
            scroll: scroll.clone(),
            width,
        });
        vcx.simulate_resize(size(px(width + 40.), px(640.)));
        for _ in 0..4 {
            draw(&app, vcx);
        }

        for (kind, source, source_row, target_row) in [
            (
                "ui",
                "appearance-ui-font-drag-2",
                "appearance-ui-font-row-2",
                "appearance-ui-font-row-0",
            ),
            (
                "terminal",
                "appearance-terminal-font-drag-2",
                "appearance-terminal-font-row-2",
                "appearance-terminal-font-row-0",
            ),
        ] {
            let source_y = vcx.debug_bounds(source).unwrap().center().y;
            scroll.set_offset(scroll.offset() + point(px(0.), px(400.) - source_y));
            draw(&app, vcx);
            let handle = vcx.debug_bounds(source).unwrap().center();
            let from = vcx.debug_bounds(source_row).unwrap();
            let to = vcx.debug_bounds(target_row).unwrap();
            let start = handle + point(px(0.), px(5.));
            let end = start + point(px(0.), to.center().y - from.center().y);
            assert!(end.y > px(0.) && start.y < px(600.));
            let modifiers = Modifiers::default();
            vcx.simulate_mouse_move(start, None, modifiers);
            vcx.simulate_mouse_down(start, MouseButton::Left, modifiers);
            draw(&app, vcx);
            // One move must initialize both the lifted row and its destination.
            vcx.simulate_mouse_move(end, MouseButton::Left, modifiers);
            draw(&app, vcx);
            let lifted = vcx.debug_bounds(source).unwrap().center();
            assert!((lifted.y + px(5.) - end.y).abs() < px(1.));
            vcx.simulate_mouse_up(end, MouseButton::Left, modifiers);
            draw(&app, vcx);
            app.read_with(vcx, |app, _| {
                let summary = app.settings.summary();
                if kind == "ui" {
                    assert_eq!(summary.ui_font_family, "Verdana, Inter, Arial");
                    assert_eq!(
                        summary.terminal_font_family,
                        "JetBrains Mono, Consolas, Cascadia Mono"
                    );
                } else {
                    assert_eq!(
                        summary.terminal_font_family,
                        "Cascadia Mono, JetBrains Mono, Consolas"
                    );
                }
            });
        }
    }
}

#[test]
fn scrolling_during_a_font_drag_keeps_the_grip_and_updates_the_drop_without_a_move() {
    let dir = TestConfigDir::new("nyaterm-scroll-font-drag");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update(nyaterm_ui::init_components);
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Appearance, cx);
        app.update_ui_font_family("Inter, Arial, Verdana", cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let body = cx.new(|_| SettingsBodyHost { panel, width: 760. });
    let scroll = ScrollHandle::new();
    let (_, ref mut vcx) = cx.add_window_view(|_, _| ScrollHost {
        body,
        scroll: scroll.clone(),
        width: 760.,
    });
    vcx.simulate_resize(size(px(800.), px(640.)));
    for _ in 0..4 {
        draw(&app, vcx);
    }
    let source = "appearance-ui-font-drag-0";
    let initial_y = vcx.debug_bounds(source).unwrap().center().y;
    scroll.set_offset(point(px(0.), px(200.) - initial_y));
    draw(&app, vcx);
    let start = vcx.debug_bounds(source).unwrap().center();
    let first = vcx.debug_bounds("appearance-ui-font-row-0").unwrap();
    let second = vcx.debug_bounds("appearance-ui-font-row-1").unwrap();
    let pitch = second.center().y - first.center().y;
    let end = start + point(px(0.), px(8.));
    let modifiers = Modifiers::default();
    vcx.simulate_mouse_move(start, None, modifiers);
    vcx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    vcx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    draw(&app, vcx);
    let before_scroll = scroll.offset();
    vcx.simulate_event(ScrollEvent {
        position: end,
        delta: ScrollDelta::Pixels(point(px(0.), -pitch)),
        modifiers,
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    for _ in 0..3 {
        draw(&app, vcx);
    }
    assert!((scroll.offset().y - before_scroll.y + pitch).abs() < px(1.));
    let lifted = vcx.debug_bounds(source).unwrap().center();
    assert!((lifted.y - end.y).abs() < px(1.));
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.settings.summary().ui_font_family,
            "Inter, Arial, Verdana"
        );
    });
    vcx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.settings.summary().ui_font_family,
            "Arial, Inter, Verdana"
        );
    });
}
