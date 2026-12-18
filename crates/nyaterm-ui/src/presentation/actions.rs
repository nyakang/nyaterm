//! Shared visual construction; callers retain action routing.
use crate::icons::{color_icon, mono_icon};
use crate::{NyaTooltip, ThemePalette};
use gpui::{Div, IntoElement, SharedString, Stateful, div, prelude::*, px, rgb, rgba, svg};

#[inline(never)]
pub fn quick_command_toolbar_button(
    palette: ThemePalette,
    id: &'static str,
    icon_path: &'static str,
    active: bool,
    tooltip: String,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .debug_selector(move || id.to_string())
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(if active {
            rgb(palette.link)
        } else {
            rgb(palette.text_muted)
        })
        .cursor_default()
        .hover(|this| this.bg(rgb(palette.hover)).text_color(rgb(palette.text)))
        .child(
            svg()
                .size(px(15.))
                .flex_none()
                .path(icon_path)
                .text_color(if active {
                    rgb(palette.link)
                } else {
                    rgb(palette.text_muted)
                }),
        )
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
}

#[inline(never)]
pub fn import_source_card(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    label: SharedString,
    hint: SharedString,
) -> Stateful<Div> {
    let hover = rgba((palette.primary << 8) | 0x14);
    div()
        .id(id)
        .min_h(px(128.))
        .min_w_0()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .p_3()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .text_center()
        .cursor_pointer()
        .hover(move |this| this.border_color(rgb(palette.primary)).bg(hover))
        .child(if icon.starts_with("color/") {
            // Vendor logos are full-color rasters; they cannot go through svg().
            color_icon(icon, 40.).into_any_element()
        } else {
            // Tauri tints every non-logo tile icon with `--df-primary` in both import
            // dialogs, so the shared card does the same.
            mono_icon(icon, rgb(palette.primary).into(), 40.).into_any_element()
        })
        .child(
            div()
                .max_w_full()
                .text_xs()
                .font_weight(crate::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(label),
        )
        .child(
            div()
                .max_w_full()
                .text_size(crate::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(hint),
        )
}

enum TransferToolbarAppearance {
    Plain,
    Enabled(bool),
    Active(bool),
}

pub fn transfer_toolbar_button(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: String,
) -> Stateful<Div> {
    transfer_toolbar_button_body(
        palette,
        id,
        icon_path,
        tooltip,
        TransferToolbarAppearance::Plain,
    )
}
pub fn transfer_toolbar_button_enabled(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: String,
    enabled: bool,
) -> Stateful<Div> {
    transfer_toolbar_button_body(
        palette,
        id,
        icon_path,
        tooltip,
        TransferToolbarAppearance::Enabled(enabled),
    )
}
pub fn transfer_toolbar_button_active(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: String,
    active: bool,
) -> Stateful<Div> {
    transfer_toolbar_button_body(
        palette,
        id,
        icon_path,
        tooltip,
        TransferToolbarAppearance::Active(active),
    )
}

// Preserve one visual implementation across callback types and toolbar variants.
#[inline(never)]
fn transfer_toolbar_button_body(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: String,
    appearance: TransferToolbarAppearance,
) -> Stateful<Div> {
    let enabled = !matches!(appearance, TransferToolbarAppearance::Enabled(false));
    let active = matches!(appearance, TransferToolbarAppearance::Active(true));
    let color = rgb(if !enabled {
        palette.text_dimmed
    } else if active {
        palette.link
    } else {
        palette.text_muted
    });
    div()
        .id(SharedString::from(id))
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(color)
        .when(
            matches!(appearance, TransferToolbarAppearance::Active(_)),
            |this| {
                this.bg(rgb(if active {
                    palette.hover
                } else {
                    palette.surface
                }))
            },
        )
        .when(
            matches!(appearance, TransferToolbarAppearance::Enabled(_)),
            |this| this.opacity(if enabled { 1.0 } else { 0.45 }),
        )
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path(icon_path)
                .text_color(color),
        )
        .when(enabled, |this| {
            this.cursor_pointer().hover(move |this| {
                this.bg(rgb(palette.surface_elevated))
                    .text_color(rgb(if active { 0x79b8ff } else { palette.text }))
            })
        })
}

#[cfg(test)]
mod tests;
