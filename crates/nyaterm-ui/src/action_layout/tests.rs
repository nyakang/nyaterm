use super::{LayoutEditorLabels, LayoutRow, layout_editor};
use crate::theme::theme_palette;
use gpui::{
    Context, IntoElement, Modifiers, MouseButton, Render, TestAppContext, Window, div, point,
    prelude::*, px,
};
use nyaterm_core::models::settings::action_layout::{ActionLayouts, ActionSurface};

struct EditorFixture {
    layouts: ActionLayouts,
}
impl Render for EditorFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = ActionSurface::ConnectionsToolbar;
        let layout = self.layouts.get(surface);
        let rows = layout
            .ordered(surface.catalog())
            .into_iter()
            .map(|id| LayoutRow {
                id,
                label: id.into(),
                visible: layout.is_visible(id),
            })
            .collect();
        let owner = cx.weak_entity();
        div().w(px(500.)).child(layout_editor(
            surface.id(),
            theme_palette("github-dark"),
            rows,
            layout.is_default_for(surface.catalog()),
            LayoutEditorLabels {
                hint: "Drag to reorder · Pin".into(),
                reset: "Reset".into(),
                up: "Up".into(),
                down: "Down".into(),
                visibility: "Pin".into(),
            },
            move |edit, _, cx| {
                let _ = owner.update(cx, |host, cx| {
                    host.layouts.edit(surface, edit);
                    cx.notify();
                });
            },
        ))
    }
}

#[gpui::test]
fn action_layout_editor_switch_move_drag_and_reset_update_the_host(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init_components(cx);
        crate::apply_component_theme(
            theme_palette("github-dark"),
            gpui::font("Segoe UI"),
            px(16.),
            cx,
        );
    });
    let (host, ref mut cx) = cx.add_window_view(|_, _| EditorFixture {
        layouts: ActionLayouts::default(),
    });
    cx.run_until_parked_with_frame();
    let toggle = cx.debug_bounds("connections_toolbar-visible-sort").unwrap();
    cx.simulate_click(toggle.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    host.read_with(cx, |host, _| {
        assert!(!host.layouts.connections_toolbar.is_visible("sort"))
    });
    let down = cx.debug_bounds("connections_toolbar-down-sort").unwrap();
    cx.simulate_click(down.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    host.read_with(cx, |host, _| {
        assert_eq!(
            host.layouts
                .connections_toolbar
                .ordered(ActionSurface::ConnectionsToolbar.catalog())[1],
            "sort"
        )
    });

    let start = cx
        .debug_bounds("connections_toolbar-drag-new_connection")
        .unwrap()
        .center();
    let end = cx
        .debug_bounds("connections_toolbar-row-temporary_ssh")
        .unwrap()
        .center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked_with_frame();
    host.read_with(cx, |host, _| {
        assert_eq!(
            host.layouts
                .connections_toolbar
                .ordered(ActionSurface::ConnectionsToolbar.catalog())[0],
            "new_connection"
        )
    });
    let up = cx.debug_bounds("connections_toolbar-up-sort").unwrap();
    cx.simulate_click(up.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    host.read_with(cx, |host, _| {
        assert_eq!(
            host.layouts
                .connections_toolbar
                .ordered(ActionSurface::ConnectionsToolbar.catalog())[1],
            "sort"
        )
    });

    let reset = cx.debug_bounds("connections_toolbar-reset").unwrap();
    let first_row = cx
        .debug_bounds("connections_toolbar-row-new_connection")
        .unwrap();
    assert!(reset.bottom() <= first_row.top());
    assert!(reset.left() > first_row.center().x);
    cx.simulate_click(reset.center(), Modifiers::default());
    cx.run_until_parked_with_frame();
    host.read_with(cx, |host, _| {
        assert!(
            host.layouts
                .connections_toolbar
                .is_default_for(ActionSurface::ConnectionsToolbar.catalog())
        )
    });
}
