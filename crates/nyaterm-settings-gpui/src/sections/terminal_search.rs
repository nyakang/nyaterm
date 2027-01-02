use nyaterm_ui::visual::radius;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, Window, div, prelude::*,
    px, rgb,
};
use nyaterm_core::{SearchEngineConfig, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::icons::{SEARCH_ENGINE_ICON_IDS, mono_icon, search_engine_icon};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaMenuAnchor, NyaMenuItem, NyaTooltip,
    ThemePalette,
};

use crate::forms::settings_switch;
use crate::models::SettingsControlHost;

pub enum TerminalSearchAction {
    AddEngine,
    ToggleIconPicker(usize),
    ToggleShowInMenu(usize),
    ExpandEngine(usize),
    TestEngine(usize),
    RemoveEngine(usize),
    SetEngineIcon(usize, Option<String>),
}

pub type TerminalSearchHandler = Rc<dyn Fn(TerminalSearchAction, &mut Window, &mut App)>;

pub fn render_online_search_engines_section(
    palette: ThemePalette,
    engines: &[SearchEngineConfig],
    expanded_index: Option<usize>,
    icon_picker_index: Option<usize>,
    host: &mut dyn SettingsControlHost,
    on_action: TerminalSearchHandler,
) -> AnyElement {
    let mut editor_inputs = expanded_index.and_then(|index| {
        engines.get(index)?;
        let name = host.text_input_box(&format!("settings.search-engine.{index}.name"), false);
        let url = host.text_input_box(&format!("settings.search-engine.{index}.url"), false);
        Some((name, url))
    });
    let on_add = on_action.clone();
    let add_action = search_engine_text_button(
        palette,
        "settings-search-engine-add",
        "icons/conn/add.svg",
        t!("common.add"),
        false,
        true,
        move |_, window, cx| on_add(TerminalSearchAction::AddEngine, window, cx),
    )
    .into_any_element();

    let rows: Vec<AnyElement> = engines
        .iter()
        .enumerate()
        .map(|(index, engine)| {
            let is_open = expanded_index == Some(index);
            let inputs = if is_open { editor_inputs.take() } else { None };
            render_search_engine_row(
                palette,
                index,
                engine,
                is_open,
                icon_picker_index == Some(index),
                inputs,
                &on_action,
            )
        })
        .collect();

    host.wrap_search_item(
        "settings.customEngines",
        search_engine_settings_section(
            palette,
            t!("settings.customEngines"),
            t!("settings.engineUrlHint"),
            add_action,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .when(engines.is_empty(), |this| {
                    this.child(
                        div()
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .px_4()
                            .py_6()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("settings.noCustomEngines")),
                    )
                })
                .when(!engines.is_empty(), |this| {
                    this.child(
                        div()
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .overflow_hidden()
                            .children(rows),
                    )
                }),
        )
        .into_any_element(),
    )
}

fn render_search_engine_row(
    palette: ThemePalette,
    index: usize,
    engine: &SearchEngineConfig,
    is_open: bool,
    icon_picker_open: bool,
    editor_inputs: Option<(AnyElement, AnyElement)>,
    on_action: &TerminalSearchHandler,
) -> AnyElement {
    let (name_input, url_input) = match editor_inputs {
        Some((name, url)) => (Some(name), Some(url)),
        None => (None, None),
    };
    let has_placeholder = engine.url_template.contains("%s");
    let icon_def = engine
        .icon
        .as_deref()
        .map(|icon| search_engine_icon(Some(icon), palette));
    let select_icon_label = t!("settings.selectIcon");
    let show_menu_label = t!("settings.showInSearchMenu");
    let actions_label = t!("settings.searchEngineActions");
    let on_icon = on_action.clone();
    let on_toggle_menu = on_action.clone();
    let on_dropdown = on_action.clone();

    div()
        .id(SharedString::from(format!(
            "settings-search-engine-{index}"
        )))
        .when(index > 0, |this| {
            this.border_t_1().border_color(rgb(palette.border))
        })
        .flex()
        .flex_col()
        .child(
            div()
                .px_3()
                .py_3()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "settings-search-engine-icon-{index}"
                        )))
                        .mt(px(2.))
                        .size(px(36.))
                        .rounded(radius::CONTROL)
                        .bg(rgb(palette.bg))
                        .border_1()
                        .border_color(if icon_picker_open {
                            rgb(palette.link)
                        } else {
                            rgb(palette.border)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(select_icon_label.clone()).build(window, cx)
                        })
                        .child(match icon_def {
                            Some(def) => mono_icon(
                                def.path,
                                rgb(def.tint(palette).unwrap_or(palette.text)).into(),
                                18.,
                            )
                            .into_any_element(),
                            None => {
                                mono_icon("icons/conn/add.svg", rgb(palette.text_muted).into(), 18.)
                                    .into_any_element()
                            }
                        })
                        .on_click(move |_, window, cx| {
                            on_icon(TerminalSearchAction::ToggleIconPicker(index), window, cx)
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .py(px(2.))
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .overflow_hidden()
                                .child(if engine.name.trim().is_empty() {
                                    t!("settings.engineName").to_string()
                                } else {
                                    engine.name.clone()
                                }),
                        )
                        .child(
                            div()
                                .mt_1()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(if has_placeholder {
                                    palette.text_muted
                                } else {
                                    palette.danger
                                }))
                                .overflow_hidden()
                                .child(if engine.url_template.trim().is_empty() {
                                    t!("settings.engineUrl").to_string()
                                } else {
                                    truncate_preview(&engine.url_template, 56)
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "settings-search-engine-menu-tip-{index}"
                                )))
                                .tooltip(move |window, cx| {
                                    NyaTooltip::new(show_menu_label.clone()).build(window, cx)
                                })
                                .child(settings_switch(
                                    palette,
                                    format!("settings-search-engine-menu-{index}"),
                                    engine.show_in_menu,
                                    move |_, window, cx| {
                                        on_toggle_menu(
                                            TerminalSearchAction::ToggleShowInMenu(index),
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                        )
                        .child(
                            NyaDropdownMenu::new(format!("settings-search-engine-actions-{index}"))
                                .icon("icons/session/more.svg")
                                .icon_size(px(15.))
                                .tooltip(actions_label)
                                .anchor(NyaMenuAnchor::TopRight)
                                .min_width(px(144.))
                                .max_width(px(144.))
                                .items_dynamic(move |_, _| {
                                    let on_edit = on_dropdown.clone();
                                    let on_test = on_dropdown.clone();
                                    let on_delete = on_dropdown.clone();
                                    vec![
                                        NyaMenuItem::action(t!("common.edit"))
                                            .icon("icons/net/edit.svg")
                                            .on_click(move |_, window, cx| {
                                                on_edit(
                                                    TerminalSearchAction::ExpandEngine(index),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        NyaMenuItem::action(t!("settings.testSearchEngine"))
                                            .icon("icons/fe/forward.svg")
                                            .disabled(!has_placeholder)
                                            .on_click(move |_, window, cx| {
                                                on_test(
                                                    TerminalSearchAction::TestEngine(index),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                        NyaMenuItem::separator(),
                                        NyaMenuItem::action(t!("common.delete"))
                                            .icon("icons/fe/delete.svg")
                                            .danger()
                                            .on_click(move |_, window, cx| {
                                                on_delete(
                                                    TerminalSearchAction::RemoveEngine(index),
                                                    window,
                                                    cx,
                                                )
                                            }),
                                    ]
                                }),
                        ),
                ),
        )
        .when(icon_picker_open, |this| {
            this.child(search_engine_icon_picker(
                palette,
                index,
                engine.icon.as_deref(),
                t!("common.remove"),
                on_action,
            ))
        })
        .when(is_open, |this| {
            this.child(
                div()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .px_3()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .font_weight(FontWeight(500.))
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("settings.engineName")),
                            )
                            .children(name_input),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .font_weight(FontWeight(500.))
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("settings.engineUrl")),
                            )
                            .children(url_input)
                            .when(!has_placeholder, |this| {
                                this.child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.danger))
                                        .child(t!("settings.engineUrlInvalid")),
                                )
                            }),
                    ),
            )
        })
        .into_any_element()
}

fn search_engine_icon_picker(
    palette: ThemePalette,
    index: usize,
    selected_icon: Option<&str>,
    clear_label: impl Into<SharedString>,
    on_action: &TerminalSearchHandler,
) -> impl IntoElement {
    let clear_label: SharedString = clear_label.into();
    let on_clear = on_action.clone();
    div()
        .border_t_1()
        .border_color(rgb(palette.border))
        .px_3()
        .py_2()
        .grid()
        .grid_cols(6)
        .gap_1()
        .child(search_engine_icon_choice(
            palette,
            format!("settings-search-engine-icon-clear-{index}"),
            "icons/close.svg",
            palette.text_muted,
            clear_label.to_string(),
            selected_icon.is_none(),
            move |_, window, cx| {
                on_clear(TerminalSearchAction::SetEngineIcon(index, None), window, cx)
            },
        ))
        .children(SEARCH_ENGINE_ICON_IDS.iter().map(|icon| {
            let icon_id = (*icon).to_string();
            let def = search_engine_icon(Some(icon), palette);
            let on_pick = on_action.clone();
            search_engine_icon_choice(
                palette,
                format!("settings-search-engine-icon-{index}-{icon}"),
                def.path,
                def.tint(palette).unwrap_or(palette.text),
                (*icon).to_string(),
                selected_icon == Some(*icon),
                move |_, window, cx| {
                    on_pick(
                        TerminalSearchAction::SetEngineIcon(index, Some(icon_id.clone())),
                        window,
                        cx,
                    )
                },
            )
        }))
}

fn search_engine_icon_choice(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    color: u32,
    tooltip: String,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .rounded(radius::SMALL)
        .border_1()
        .border_color(if selected {
            rgb(palette.primary)
        } else {
            rgb(palette.border)
        })
        .bg(if selected {
            rgb(palette.hover)
        } else {
            rgb(palette.input)
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|this| this.bg(rgb(palette.hover)))
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(mono_icon(icon_path, rgb(color).into(), 15.))
        .on_click(on_click)
}

fn search_engine_settings_section(
    palette: ThemePalette,
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    action: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let desc: SharedString = desc.into();
    nyaterm_ui::presentation::forms::settings_section_body(
        palette,
        Some(div().child(title).into_any_element()),
        Some(desc),
        Some(action.into_any_element()),
        content.into_any_element(),
        nyaterm_ui::presentation::forms::SettingsSectionStyle::Plain,
    )
}

fn search_engine_text_button(
    _palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    destructive: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    NyaButton::new(id.into(), label)
        .form_control()
        .icon(icon_path)
        .variant(if destructive {
            NyaButtonVariant::Danger
        } else {
            NyaButtonVariant::Secondary
        })
        .disabled(!enabled)
        .on_click(on_click)
}
