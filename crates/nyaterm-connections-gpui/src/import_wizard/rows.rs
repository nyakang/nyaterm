//! Shared row primitives for the import wizard tables.

use gpui::{
    AnyElement, Div, IntoElement, SharedString, div,
    prelude::{ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaButtonVariant};

use nyaterm_ui::ThemePalette;

/// Row shell shared by all wizard tables so borders and spacing stay identical.
pub fn table_row(palette: ThemePalette) -> Div {
    div()
        .w_full()
        .px_3()
        .py_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .flex()
        .items_center()
        .gap_3()
}

/// Small toolbar button used for presets and filters.
pub fn toolbar_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
) -> NyaButton {
    NyaButton::new(id, label)
        .variant(if selected {
            NyaButtonVariant::Primary
        } else {
            NyaButtonVariant::Secondary
        })
        .small()
        .compact()
}

/// Progress bar for step 4.
pub fn progress_bar(palette: ThemePalette, ratio: f32) -> AnyElement {
    let ratio = ratio.clamp(0., 1.);
    div()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(rgb(palette.surface_elevated))
        .child(
            div()
                .h(px(6.))
                .w(gpui::relative(ratio))
                .rounded_full()
                .bg(rgb(palette.primary)),
        )
        .into_any_element()
}

/// Alternating wash for the native tables. A translucent layer instead of a
/// solid fill keeps the stripe readable on every palette without swallowing the
/// hover and selection fills the table paints over it.
pub fn stripe_fill(row_ix: usize, palette: ThemePalette) -> Option<gpui::Hsla> {
    (row_ix % 2 == 1).then(|| {
        if palette.is_dark() {
            gpui::hsla(0., 0., 1., 0.07)
        } else {
            gpui::hsla(0., 0., 0., 0.06)
        }
    })
}

/// Outline pill naming a protocol or a credential kind: the outline carries the
/// type colour, so a row's kind reads at a glance instead of as more grey text.
pub fn type_badge(label: impl Into<SharedString>, color: u32) -> AnyElement {
    div()
        .flex_none()
        .px(px(5.))
        .py(px(1.))
        .rounded(radius::SMALL)
        .border_1()
        .border_color(rgb(color))
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color))
        .child(label.into())
        .into_any_element()
}

/// Mask standing in for a secret the table must not print.
pub fn secret_mask(palette: ThemePalette) -> AnyElement {
    div()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_muted))
        .child(SharedString::from("••••••"))
        .into_any_element()
}

/// Minimal checkbox glyph; the whole row is the hit target, so this is visual
/// state only.
pub fn check_box(palette: ThemePalette, checked: bool) -> AnyElement {
    div()
        .flex_none()
        .size(px(14.))
        .rounded(radius::XS)
        .border_1()
        .border_color(rgb(if checked {
            palette.primary
        } else {
            palette.border
        }))
        .bg(rgb(if checked {
            palette.primary
        } else {
            palette.surface
        }))
        .flex()
        .items_center()
        .justify_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.surface))
        .child(SharedString::from(if checked { "✓" } else { "" }))
        .into_any_element()
}
