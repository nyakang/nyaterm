use gpui::{Div, SharedString, div, prelude::*, px, rgb};
use nyaterm_ui::{NyaButton, ThemePalette};

mod controls;
mod editor;
mod interaction;
mod library;
mod prompts;

fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> NyaButton {
    NyaButton::new(id, label).height(px(32.))
}

fn field_label(palette: ThemePalette, label: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(label.into())
}

fn footer(palette: ThemePalette) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
}
