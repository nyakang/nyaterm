use gpui::{
    App, ClickEvent, Div, Font, Pixels, Rems, SharedString, Stateful, Window, prelude::*, px, rems,
    rgb, svg,
};

use super::menu_item_body;
use crate::typography::{UI_COMPACT_REMS, resolve_rems};
use crate::{NyaTooltip, ThemePalette};

pub(super) const ITEM_TEXT: Rems = UI_COMPACT_REMS;
pub(super) const ITEM_ICON: Pixels = px(16.);
pub(super) const ICON_SLOT: Pixels = px(24.);
pub(super) const ITEM_GAP: Rems = rems(0.5);

/// Measures the visible rows as they are built. Widths include the shell's
/// padding and border; the caller owns placement and viewport insets.
pub struct FittedMenuRows<'a> {
    window: &'a Window,
    font: Font,
    palette: ThemePalette,
    max_width: Pixels,
    width: Pixels,
    content_height: Pixels,
}

impl<'a> FittedMenuRows<'a> {
    pub const ROW_HEIGHT: Rems = rems(1.875);
    pub const PADDING: Rems = rems(0.25);
    pub const BORDER: Pixels = px(1.);

    pub fn new(
        window: &'a Window,
        font: Font,
        palette: ThemePalette,
        min_width: Pixels,
        max_width: Pixels,
    ) -> Self {
        let max_width = max_width.max(px(1.));
        Self {
            window,
            font,
            palette,
            max_width,
            width: min_width.min(max_width),
            content_height: px(0.),
        }
    }

    pub fn frame_height(window: &Window) -> Pixels {
        (Self::PADDING.to_pixels(window.rem_size()) + Self::BORDER) * 2.
    }

    /// Count only rows built for the current session, including transient actions.
    pub fn height(&self) -> Pixels {
        self.content_height + Self::frame_height(self.window)
    }

    pub fn separator(&mut self) -> impl IntoElement + use<> {
        self.content_height += px(1.) + Self::PADDING.to_pixels(self.window.rem_size()) * 2.;
        super::menu_separator(self.palette)
    }

    pub fn width(&self) -> Pixels {
        self.width
    }

    pub fn item(
        &mut self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        icon: Option<&'static str>,
        enabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        self.row(id.into(), label.into(), icon, enabled, false)
            .when(enabled, |row| row.on_click(on_click))
    }

    pub fn submenu_trigger(
        &mut self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        icon: &'static str,
        enabled: bool,
        active: bool,
    ) -> Stateful<Div> {
        self.row(id.into(), label.into(), Some(icon), enabled, true)
            .when(active, |row| row.bg(rgb(self.palette.hover)))
    }

    fn row(
        &mut self,
        id: String,
        label: SharedString,
        icon: Option<&'static str>,
        enabled: bool,
        arrow: bool,
    ) -> Stateful<Div> {
        let mut run = self.window.text_style().to_run(label.len());
        run.font = self.font.clone();
        let text_size = resolve_rems(ITEM_TEXT, self.window);
        let text = self
            .window
            .text_system()
            .shape_line(label.clone(), text_size, &[run], None);
        let rem = self.window.rem_size();
        self.content_height += Self::ROW_HEIGHT.to_pixels(rem);
        let gap = ITEM_GAP.to_pixels(rem);
        let mut required = text.width + (gap + Self::PADDING.to_pixels(rem) + Self::BORDER) * 2.;
        if icon.is_some() {
            required += ICON_SLOT + gap;
        }
        if arrow {
            required += ITEM_ICON + gap;
        }
        self.width = self.width.max(required.ceil()).min(self.max_width);

        // A later row can only widen the menu. Only the cap can clip this label.
        menu_item_body(self.palette, id, label.clone(), None, icon, enabled, true)
            .when(arrow, |row| {
                row.child(
                    svg()
                        .size(ITEM_ICON)
                        .flex_none()
                        .path("icons/fe/forward.svg")
                        .text_color(rgb(self.palette.text_muted)),
                )
            })
            .when(required > self.max_width, |row| {
                row.tooltip(move |window, cx| NyaTooltip::new(label.clone()).build(window, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc, time::Duration};

    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use gpui_kit::component::tooltip::Tooltip;

    use super::FittedMenuRows;

    struct Menu;

    impl Render for Menu {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut rows = FittedMenuRows::new(
                window,
                window.text_style().font(),
                crate::theme_palette("github-dark"),
                px(100.),
                px(160.),
            );
            let short = rows.item("short", "Copy", None, true, |_, _, _| {});
            assert_eq!(rows.width(), px(100.));
            let long = rows.item(
                "long",
                "Close all inactive terminal sessions",
                Some("icons/window/close.svg"),
                true,
                |_, _, _| {},
            );
            assert_eq!(rows.width(), px(160.));
            let submenu = rows.submenu_trigger(
                "submenu",
                "Move session to another window",
                "icons/net/move.svg",
                true,
                false,
            );
            let separator = rows.separator();
            assert_eq!(rows.height(), px(3. * 30. + 9. + 10.));
            div()
                .w(rows.width())
                .p(FittedMenuRows::PADDING)
                .border(FittedMenuRows::BORDER)
                .flex()
                .flex_col()
                .child(short)
                .child(separator)
                .child(long)
                .child(submenu)
        }
    }

    #[gpui::test]
    fn only_clipped_actions_and_submenu_triggers_show_tooltips(cx: &mut TestAppContext) {
        let shown = Rc::new(Cell::new(0));
        let count = shown.clone();
        let _observer = cx.update(|cx| {
            crate::apply_component_theme(
                crate::theme_palette("github-dark"),
                gpui::font("Noto Sans"),
                px(16.),
                cx,
            );
            cx.observe_new::<Tooltip>(move |_, _, _| count.set(count.get() + 1))
        });
        let (_, cx) = cx.add_window_view(|_, _| Menu);
        cx.run_until_parked();
        for (id, expected) in [("short", 0), ("long", 1), ("submenu", 2)] {
            let row = cx.debug_bounds(id).unwrap();
            cx.simulate_mouse_move(row.center(), None, Default::default());
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
            assert_eq!(shown.get(), expected, "{id}");
        }
    }
}
