use crate::forms::settings_preference_row;
use gpui::{App, ClickEvent, IntoElement, SharedString, Window, div, prelude::*, rgb};
use nyaterm_ui::ThemePalette;
pub fn appearance_form_section_with_action(
    palette: ThemePalette,
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    action: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    nyaterm_ui::presentation::forms::settings_section_body(
        palette,
        Some(div().child(title.into()).into_any_element()),
        desc,
        Some(action.into_any_element()),
        content.into_any_element(),
        nyaterm_ui::presentation::forms::SettingsSectionStyle::Grouped,
    )
}

pub fn appearance_settings_field(
    palette: ThemePalette,
    content_width: f32,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    settings_preference_row(
        palette,
        content_width,
        label.into(),
        desc,
        control.into_any_element(),
    )
}

pub fn appearance_icon_text_button(
    palette: ThemePalette,
    id: &'static str,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::NyaButton::new(id, label)
        .form_control()
        .icon(icon_path)
        .text_color(rgb(if icon_path == "icons/fe/delete.svg" {
            palette.danger
        } else {
            palette.text
        }))
        .on_click(on_click)
}

pub fn appearance_icon_button(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::NyaButton::new(id, "")
        .form_control()
        .icon(icon_path)
        .text_color(rgb(palette.danger))
        .tooltip(tooltip)
        .on_click(on_click)
}
