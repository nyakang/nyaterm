use gpui::{
    App, ClickEvent, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::*, px, rgb, svg,
};

use crate::features::pages::transfers::panel::TransferPanel;
use crate::theme::ThemePalette;
use nyaterm_ui::NyaTooltip;

pub(super) fn compact_transfer_footer_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    // Tauri footer icons: h-6 w-6 (24px)
    let mut button = div()
        .id(SharedString::from(id.into()))
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(rgb(palette.text_muted))
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(palette.text))
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path(icon_path)
                .text_color(rgb(palette.text_muted)),
        );
    if enabled {
        button = button.cursor_pointer().on_click(on_click);
    } else {
        button = button.opacity(0.4);
    }
    button
}

pub(super) fn compact_transfer_footer_button_active(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    active: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    let color = if active {
        rgb(palette.link)
    } else {
        rgb(palette.text_muted)
    };
    let mut button = div()
        .id(SharedString::from(id.into()))
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .bg(if active {
            rgb(palette.hover)
        } else {
            rgb(palette.surface)
        })
        .text_color(color)
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(if active {
                    rgb(0x79b8ff)
                } else {
                    rgb(palette.text)
                })
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path(icon_path)
                .text_color(color),
        );
    if enabled {
        button = button.cursor_pointer().on_click(on_click);
    } else {
        button = button.opacity(0.4);
    }
    button
}

pub(super) fn compact_transfer_upload_menu_button(
    palette: ThemePalette,
    tooltip: impl Into<String>,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    // Tauri: single Upload icon opens DropdownMenu (Upload Files / Upload Folder).
    div()
        .id(SharedString::from("transfer-browser-upload"))
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(rgb(palette.text_muted))
        .cursor_pointer()
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(palette.text))
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path("icons/fe/upload.svg")
                .text_color(rgb(palette.text_muted)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|panel, event: &MouseDownEvent, _, cx| {
                panel.with_app(cx, |this, cx| {
                    this.open_transfer_browser_upload_menu(event, cx);
                })
            }),
        )
}

pub(super) fn compact_transfer_toolbar_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
    )
    .on_click(on_click)
}

pub(super) fn compact_transfer_toolbar_button_enabled(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button_enabled(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
        enabled,
    )
    .when(enabled, |this| this.on_click(on_click))
}

pub(super) fn compact_transfer_toolbar_button_active(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button_active(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
        active,
    )
    .on_click(on_click)
}

pub(super) fn transfer_toolbar_divider(palette: ThemePalette) -> impl IntoElement {
    div()
        .h(px(16.))
        .w(px(1.))
        .flex_none()
        .mx_1()
        .rounded_sm()
        .bg(rgb(palette.border))
}

#[cfg(test)]
mod tests {
    use super::{
        compact_transfer_toolbar_button, compact_transfer_toolbar_button_active,
        compact_transfer_toolbar_button_enabled,
    };
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use std::cell::Cell;
    use std::rc::Rc;

    struct ToolbarFixture(Rc<Cell<usize>>);
    impl Render for ToolbarFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = nyaterm_ui::theme_palette("github-dark");
            let mut row = div().w(px(200.)).h(px(26.)).flex();
            for (id, variant) in [
                ("plain", 0),
                ("enabled", 1),
                ("disabled", 2),
                ("active", 3),
                ("inactive", 4),
            ] {
                let clicks = self.0.clone();
                let handler = move |_: &gpui::ClickEvent, _: &mut Window, _: &mut gpui::App| {
                    clicks.set(clicks.get() + 1)
                };
                let button = match variant {
                    0 => compact_transfer_toolbar_button(
                        palette,
                        id,
                        "icons/copy.svg",
                        "Copy",
                        handler,
                    )
                    .into_any_element(),
                    1 | 2 => compact_transfer_toolbar_button_enabled(
                        palette,
                        id,
                        "icons/copy.svg",
                        "Copy",
                        variant == 1,
                        handler,
                    )
                    .into_any_element(),
                    _ => compact_transfer_toolbar_button_active(
                        palette,
                        id,
                        "icons/copy.svg",
                        "Copy",
                        variant == 3,
                        handler,
                    )
                    .into_any_element(),
                };
                row = row.child(div().debug_selector(move || id.into()).child(button));
            }
            row
        }
    }

    #[gpui::test]
    fn toolbar_variants_preserve_size_and_disabled_action_routing(cx: &mut TestAppContext) {
        cx.update(|cx| {
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("Segoe UI"),
                px(16.),
                cx,
            )
        });
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| ToolbarFixture(clicks.clone()));
        cx.run_until_parked();
        for (id, expected) in [
            ("plain", 1),
            ("enabled", 2),
            ("disabled", 2),
            ("active", 3),
            ("inactive", 4),
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.width, px(26.));
            assert_eq!(bounds.size.height, px(26.));
            cx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected);
        }
    }
}
