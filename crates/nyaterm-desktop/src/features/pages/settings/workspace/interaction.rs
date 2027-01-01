use nyaterm_i18n::t;

use std::borrow::Cow;

use gpui::{Context, IntoElement, SharedString};
use nyaterm_ui::NyaSelectOption;

use crate::features::{pages::settings::panel::SettingsPanel, shell::TAB_MOUSE_ACTIONS};

impl SettingsPanel {
    pub(in crate::features) fn interaction_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        // Built before the form, which reads `self` throughout: creating the
        // box needs it mutably.
        let word_separators_input =
            self.existing_text_input_box("settings.interaction.word-separators", false);
        let double_action = self
            .settings
            .summary()
            .interaction_tab_double_click_action
            .clone();
        let middle_action = self
            .settings
            .summary()
            .interaction_tab_middle_click_action
            .clone();
        let right_action = self
            .settings
            .summary()
            .interaction_tab_right_click_action
            .clone();
        let action_layouts = self.action_layouts_settings_section(cx).into_any_element();
        use nyaterm_settings_gpui::sections::workspace_interaction::{
            InteractionAction, InteractionSlots, render,
        };
        let summary = self.settings.summary.clone();
        let width = self.content_width;
        let slots = InteractionSlots {
            right_click: self
                .settings_choice_control(
                    "settings.interaction.terminal-right-click-action",
                    vec![
                        NyaSelectOption::new("none", t!("settings.terminalRightClickNone")),
                        NyaSelectOption::new("menu", t!("settings.terminalRightClickMenu")),
                        NyaSelectOption::new("paste", t!("settings.terminalRightClickPaste")),
                    ],
                    self.settings
                        .summary()
                        .interaction_terminal_right_click_action
                        .compat_value(),
                    |panel, value, cx| {
                        let action =
                            nyaterm_core::TerminalRightClickAction::from_compat_value(value);
                        panel.with_app(cx, |app, cx| {
                            app.set_terminal_right_click_action(action, cx)
                        });
                    },
                    cx,
                )
                .into_any_element(),
            double_click: self
                .tab_mouse_action_settings_field(
                    TabMouseActionPresentation {
                        label: t!("settings.tabDoubleClickAction"),
                        description: None,
                        id: "settings.interaction.tab-double",
                        current: &double_action,
                    },
                    cx,
                )
                .into_any_element(),
            middle_click: self
                .tab_mouse_action_settings_field(
                    TabMouseActionPresentation {
                        label: t!("settings.tabMiddleClickAction"),
                        description: None,
                        id: "settings.interaction.tab-middle",
                        current: &middle_action,
                    },
                    cx,
                )
                .into_any_element(),
            right_tab_click: self
                .tab_mouse_action_settings_field(
                    TabMouseActionPresentation {
                        label: t!("settings.tabRightClickAction"),
                        description: Some(t!("settings.tabRightClickActionDesc")),
                        id: "settings.interaction.tab-right",
                        current: &right_action,
                    },
                    cx,
                )
                .into_any_element(),
            action_layouts,
            word_separators_input: word_separators_input.into_any_element(),
        };
        let weak = cx.weak_entity();
        let handler = std::rc::Rc::new(move |action, cx: &mut gpui::App| {
            let _ = weak.update(cx, |this, cx| match action {
                InteractionAction::ToggleInteractionCopyOnSelect => {
                    this.toggle_interaction_copy_on_select(cx);
                }
                InteractionAction::ToggleInteractionFreeType => {
                    this.toggle_interaction_free_type(cx);
                }
                InteractionAction::ToggleOsc52ClipboardWrite => {
                    this.toggle_osc52_clipboard_write(cx);
                }
                InteractionAction::ToggleMouseEventsRequireAlt => {
                    this.toggle_mouse_events_require_alt(cx);
                }
                InteractionAction::ToggleDisableAlternateScreen => {
                    this.toggle_disable_alternate_screen(cx);
                }
                InteractionAction::ToggleInteractionAlternateScroll => {
                    this.toggle_interaction_alternate_scroll(cx);
                }
                InteractionAction::ToggleTerminalZoomEnabled => {
                    this.toggle_terminal_zoom_enabled(cx);
                }
                InteractionAction::ToggleCommandSuggestions => {
                    this.toggle_command_suggestions(cx);
                }
                InteractionAction::ToggleCredentialAutofill => {
                    this.toggle_credential_autofill(cx);
                }
                InteractionAction::ToggleAltAsMeta => {
                    this.toggle_alt_as_meta(cx);
                }
            });
        });
        let mut host = crate::features::pages::settings::panel::DesktopSettingsHost::new(self, cx);
        render(palette, width, &summary, slots, &mut host, handler)
    }

    fn tab_mouse_action_settings_field(
        &mut self,
        presentation: TabMouseActionPresentation<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let TabMouseActionPresentation {
            label,
            description,
            id,
            current,
        } = presentation;
        let selected = normalized_tab_mouse_action(current).to_string();
        let options = TAB_MOUSE_ACTIONS
            .iter()
            .map(|action| NyaSelectOption::new(*action, t!(tab_mouse_action_i18n_key(action))))
            .collect();

        self.settings_select_field(
            id,
            label,
            description.map(SharedString::from),
            (options, selected, false),
            cx,
        )
    }
}

struct TabMouseActionPresentation<'a> {
    label: Cow<'static, str>,
    description: Option<Cow<'static, str>>,
    id: &'static str,
    current: &'a str,
}

fn normalized_tab_mouse_action(action: &str) -> &'static str {
    TAB_MOUSE_ACTIONS
        .iter()
        .copied()
        .find(|candidate| *candidate == action)
        .unwrap_or("none")
}

fn tab_mouse_action_i18n_key(action: &str) -> &'static str {
    match action {
        "rename_tab" => "tabCtx.rename",
        "copy_tab_name" => "tabCtx.copyName",
        "copy_server_ip" => "tabCtx.copyIp",
        "duplicate_session" => "tabCtx.duplicate",
        "multiplex_ssh" => "tabCtx.multiplexSsh",
        "reconnect_session" => "tabCtx.reconnect",
        "disconnect_session" => "tabCtx.disconnect",
        "close_tab" => "tabCtx.close",
        _ => "settings.tabMouseActionNone",
    }
}
