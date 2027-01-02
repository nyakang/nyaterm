//! Non-interactive shell. A caller may append its own accessible action.
use crate::{
    ThemePalette,
    typography::{UI_CAPTION_REMS, UI_COMPACT_REMS, UI_WEIGHT_ACTIVE},
    visual::{radius, space},
};
use gpui::{Div, SharedString, div, prelude::*, px, rgb, svg};

#[derive(Clone, Copy)]
pub enum Size {
    Compact,
    Panel,
    Page,
}

pub fn state(
    palette: ThemePalette,
    size: Size,
    icon: &'static str,
    title: SharedString,
    description: Option<SharedString>,
) -> Div {
    let (badge, glyph, padding) = match size {
        Size::Compact => (24., 14., space::ACTION),
        Size::Panel => (32., 17., space::FIELD),
        Size::Page => (40., 20., space::SECTION),
    };
    let background = palette.row_style().inactive;
    let accent = palette.status_on(crate::visual::StatusTone::Info, background);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(space::GROUP))
        .py(px(padding))
        .gap(px(space::LABEL))
        .text_center()
        .child(
            div()
                .flex_none()
                .size(px(badge))
                .rounded(radius::CARD)
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(background))
                .child(svg().size(px(glyph)).path(icon).text_color(rgb(accent))),
        )
        .child(
            div()
                .max_w_full()
                .text_size(UI_COMPACT_REMS)
                .font_weight(UI_WEIGHT_ACTIVE)
                .text_color(rgb(palette.text))
                .child(title),
        )
        .when_some(description, |e, text| {
            e.child(
                div()
                    .max_w_full()
                    .text_size(UI_CAPTION_REMS)
                    .line_height(crate::typography::UI_CAPTION_LINE)
                    .text_color(rgb(palette.text_muted))
                    .child(text),
            )
        })
}
