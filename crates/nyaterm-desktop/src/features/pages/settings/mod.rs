use std::borrow::Cow;

use gpui::{App, ClickEvent, IntoElement, Role, SharedString, Window, div, prelude::*, px, rgb};

use crate::theme::ThemePalette;
use nyaterm_ui::icons::mono_icon;
use nyaterm_ui::{NyaButton, NyaSwitch};

use super::super::NyaTermApp;

mod ai;
mod flush;
mod global_search;
mod inputs;
pub(in crate::features) mod panel;
mod security;
mod sync_backup;
mod tab_strip;
mod terminal;
mod transfer;
mod translation;
mod workspace;

// Row controls share one width regardless of their component type. Stacked
// fields and toolbar controls take their width from their own containers.
const SETTINGS_ROW_CONTROL_WIDTH_PX: f32 =
    nyaterm_ui::presentation::forms::SETTINGS_CONTROL_WIDTH_PX;

impl NyaTermApp {
    pub(in crate::features) fn settings_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.request_settings_panel_refresh(cx);
        self.settings_panel
            .clone()
            .cached(crate::features::layout::cached_panel_style())
    }
}

pub(super) fn settings_form_section(
    palette: ThemePalette,
    title: Option<Cow<'static, str>>,
    desc: Option<Cow<'static, str>>,
    content: impl IntoElement,
) -> impl IntoElement {
    settings_form_section_with_action(palette, title, desc, None, content)
}

pub(super) fn settings_form_section_with_action(
    palette: ThemePalette,
    title: Option<Cow<'static, str>>,
    desc: Option<Cow<'static, str>>,
    header_action: Option<gpui::AnyElement>,
    content: impl IntoElement,
) -> impl IntoElement {
    nyaterm_ui::presentation::forms::settings_form_section_with_action_body(
        palette,
        title,
        desc,
        header_action,
        content.into_any_element(),
    )
}

pub(super) use nyaterm_ui::presentation::forms::settings_preference_rows;

pub(super) fn settings_preference_section(
    palette: ThemePalette,
    title: Option<Cow<'static, str>>,
    desc: Option<Cow<'static, str>>,
    content: impl IntoElement,
) -> impl IntoElement {
    settings_preference_section_with_action(palette, title, desc, None, content)
}

pub(super) fn settings_preference_section_with_action(
    palette: ThemePalette,
    title: Option<Cow<'static, str>>,
    desc: Option<Cow<'static, str>>,
    action: Option<gpui::AnyElement>,
    content: impl IntoElement,
) -> impl IntoElement {
    nyaterm_ui::presentation::forms::settings_section_body(
        palette,
        title.map(|title| div().child(title).into_any_element()),
        desc.map(SharedString::from),
        action,
        content.into_any_element(),
        nyaterm_ui::presentation::forms::SettingsSectionStyle::Grouped,
    )
}

pub(super) fn settings_preference_row(
    palette: ThemePalette,
    content_width: f32,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::settings_preference_row_body(
        palette,
        (content_width - 2. * nyaterm_ui::presentation::forms::SETTINGS_PREFERENCE_GROUP_INSET_PX)
            .max(0.),
        label.into(),
        desc,
        control.into_any_element(),
        SETTINGS_ROW_CONTROL_WIDTH_PX,
    )
}

/// Switches use their intrinsic width so explanations can occupy the whole row.
pub(super) fn settings_preference_toggle_row(
    palette: ThemePalette,
    content_width: f32,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::settings_preference_row_body(
        palette,
        (content_width - 2. * nyaterm_ui::presentation::forms::SETTINGS_PREFERENCE_GROUP_INSET_PX)
            .max(0.),
        label.into(),
        desc,
        control.into_any_element(),
        0.,
    )
}

fn settings_preference_disclosure_row(
    palette: ThemePalette,
    content_width: f32,
    id: impl Into<SharedString>,
    title: SharedString,
    description: SharedString,
    expanded: bool,
) -> gpui::Stateful<gpui::Div> {
    let id = id.into();
    let chevron = if expanded {
        "icons/chevron-down.svg"
    } else {
        "icons/fe/forward.svg"
    };
    settings_preference_toggle_row(
        palette,
        content_width,
        title.clone(),
        Some(description.clone()),
        mono_icon(chevron, rgb(palette.text_muted).into(), 16.),
    )
    .id(id.clone())
    .debug_selector(move || id.to_string())
    .role(Role::Button)
    .aria_label(title)
    .aria_description(description)
    .aria_expanded(expanded)
    .focusable()
    .tab_stop(true)
    .cursor_pointer()
    .hover(move |row| row.bg(rgb(palette.hover)))
    .focus_visible(move |row| row.bg(rgb(palette.hover)))
}

/// Labels and controls stay centered, including rows without a description.
pub(super) fn settings_form_row(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::settings_form_row_body(
        palette,
        label.into(),
        desc,
        control.into_any_element(),
        SETTINGS_ROW_CONTROL_WIDTH_PX,
    )
}

/// Settings actions use the same height as neighboring inputs and selects.
fn settings_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> NyaButton {
    NyaButton::new(id.into(), label)
        .form_control()
        .on_click(on_click)
}

/// Gives an input a definite width inside a content-sized settings row control slot.
pub(super) fn settings_input_control(input: impl IntoElement) -> gpui::Div {
    div()
        .w(px(SETTINGS_ROW_CONTROL_WIDTH_PX))
        .max_w_full()
        .min_w_0()
        .flex()
        .child(div().min_w_0().flex_1().child(input))
}

/// Keeps an input and its trailing action on one line in a settings row.
pub(super) fn settings_input_action_control(
    width: f32,
    input: impl IntoElement,
    action: impl IntoElement,
) -> impl IntoElement {
    div()
        .w(px(width))
        .max_w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(div().min_w_0().flex_1().child(input))
        .child(div().flex_none().child(action))
}

/// Compact on/off switch control (Tauri SettingSwitch look).
pub(in crate::features::pages) fn settings_switch(
    palette: ThemePalette,
    id: impl Into<String>,
    checked: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    settings_switch_with_enabled(palette, id, checked, true, on_click)
}

pub(super) fn settings_switch_with_enabled(
    _palette: ThemePalette,
    id: impl Into<String>,
    checked: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    NyaSwitch::new(id.into())
        .checked(checked)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            if enabled {
                on_click(&ClickEvent::default(), window, cx);
            }
        })
}
