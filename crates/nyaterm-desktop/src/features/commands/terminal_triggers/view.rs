use std::collections::HashSet;

use gpui::{AnyElement, Context, Div, IntoElement, SharedString, div, prelude::*, px, rgb};
use nyaterm_core::ConnectionType;
use nyaterm_core::terminal_macro::MAX_WAIT_MS;
use nyaterm_core::terminal_macro::trigger::{
    TriggerAction, TriggerKey, TriggerMatchMode, TriggerScope, TriggerValidationError,
};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaNumberInputOptions, NyaScrollable as _,
    NyaSelectOption, NyaSwitch, ThemePalette,
};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::commands::automation::AutomationPage;
use crate::features::text_inputs::TextInputSetup;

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

pub(in crate::features) fn trigger_key_label(key: TriggerKey) -> SharedString {
    match key {
        TriggerKey::Space => t!("trigger.keySpace").into_owned().into(),
        TriggerKey::Enter => "Enter".into(),
        TriggerKey::Tab => "Tab".into(),
        TriggerKey::Escape => "Esc".into(),
        TriggerKey::Backspace => "Backspace".into(),
        TriggerKey::Delete => "Delete".into(),
        TriggerKey::Up => "Up".into(),
        TriggerKey::Down => "Down".into(),
        TriggerKey::Left => "Left".into(),
        TriggerKey::Right => "Right".into(),
        TriggerKey::Home => "Home".into(),
        TriggerKey::End => "End".into(),
        TriggerKey::ControlC => "Ctrl+C".into(),
        TriggerKey::ControlD => "Ctrl+D".into(),
    }
}

pub(in crate::features) fn trigger_action_summary(action: &TriggerAction) -> String {
    match action {
        TriggerAction::SendText {
            text, append_enter, ..
        } => {
            let preview = nyaterm_core::truncate_preview(text, 24);
            if *append_enter {
                format!("{} \"{preview}\" + Enter", t!("macro.sendText"))
            } else {
                format!("{} \"{preview}\"", t!("macro.sendText"))
            }
        }
        TriggerAction::SendKey { key } => {
            format!("{} {}", t!("macro.sendKey"), trigger_key_label(*key))
        }
    }
}

fn validation_message(error: &TriggerValidationError) -> String {
    match error {
        TriggerValidationError::EmptyPattern => t!("trigger.errorEmptyPattern").into_owned(),
        TriggerValidationError::PatternTooLong => t!("trigger.errorPatternTooLong").into_owned(),
        TriggerValidationError::InvalidRegex {
            needs_enhanced: true,
            ..
        } => t!("trigger.errorRegexLinearOnly").into_owned(),
        TriggerValidationError::InvalidRegex { message, .. } => {
            format!("{}: {message}", t!("trigger.errorInvalidRegex"))
        }
        TriggerValidationError::EmptyMatchRegex => t!("trigger.errorEmptyMatchRegex").into_owned(),
        TriggerValidationError::EmptySendText => t!("trigger.errorEmptySendText").into_owned(),
        TriggerValidationError::SendTextTooLong => t!("trigger.errorSendTextTooLong").into_owned(),
        TriggerValidationError::CooldownOutOfRange => {
            t!("trigger.cooldownInvalid").into_owned()
        }
        TriggerValidationError::EmptyConnectionScope => {
            t!("trigger.errorEmptyConnections").into_owned()
        }
        TriggerValidationError::TooManyConnections => {
            t!("trigger.errorTooManyConnections").into_owned()
        }
    }
}

impl NyaTermApp {
    pub(in crate::features) fn trigger_editor_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(editor) = self.commands.triggers.editor.as_ref() else {
            return div().into_any_element();
        };
        let name_val = editor.document.name.clone();
        let desc_val = editor.document.description.clone();
        let category_id = editor.document.category_id.clone();
        let draft = editor.draft.clone();
        let cooldown_input = editor.cooldown_input.clone();
        let connection_query = editor.connection_query.clone();
        let validation_error = editor.validation_error.clone();
        let dirty = editor.is_dirty();
        let saving = self.commands.macros.busy;
        let status = self.commands.triggers.status.clone();

        let name = self
            .text_input_box(
                "trigger.name",
                &name_val,
                TextInputSetup::placeholder(t!("trigger.name")),
                cx,
            )
            .height(px(32.));
        let description = self
            .text_input_box(
                "trigger.description",
                &desc_val,
                TextInputSetup::placeholder(t!("automation.descriptionPlaceholder")),
                cx,
            )
            .height(px(32.));
        let category = self.form_select_control(
            "trigger.category",
            std::iter::once(NyaSelectOption::new(
                "uncategorized",
                t!("quickCommands.uncategorized"),
            ))
            .chain(
                self.commands
                    .quick_command_categories()
                    .iter()
                    .map(|category| {
                        NyaSelectOption::new(category.id.clone(), category.name.clone())
                    }),
            )
            .collect(),
            Some(
                category_id
                    .as_ref()
                    .filter(|id| {
                        self.commands
                            .quick_command_categories()
                            .iter()
                            .any(|category| &category.id == *id)
                    })
                    .cloned()
                    .unwrap_or_else(|| "uncategorized".to_string()),
            ),
            false,
            cx,
        );

        let match_mode = self.form_select_control(
            "trigger.match_mode",
            vec![
                NyaSelectOption::new("text", t!("trigger.matchModeText")),
                NyaSelectOption::new("regex", t!("trigger.matchModeRegex")),
            ],
            Some(
                match draft.match_mode {
                    TriggerMatchMode::Text => "text",
                    TriggerMatchMode::Regex => "regex",
                }
                .into(),
            ),
            false,
            cx,
        );
        let pattern = self
            .text_input_box(
                "trigger.pattern",
                &draft.pattern,
                TextInputSetup::placeholder(t!("trigger.patternPlaceholder")),
                cx,
            )
            .height(px(32.));

        let action_kind = self.form_select_control(
            "trigger.action_kind",
            vec![
                NyaSelectOption::new("send_text", t!("macro.sendText")),
                NyaSelectOption::new("send_key", t!("macro.sendKey")),
            ],
            Some(
                match draft.action {
                    TriggerAction::SendText { .. } => "send_text",
                    TriggerAction::SendKey { .. } => "send_key",
                }
                .into(),
            ),
            false,
            cx,
        );

        let action_body = match &draft.action {
            TriggerAction::SendText {
                text,
                append_enter,
                interpret_escapes,
            } => {
                let text_input = self
                    .text_input_box(
                        "trigger.action.text",
                        text,
                        TextInputSetup::placeholder(t!("trigger.sendTextPlaceholder")),
                        cx,
                    )
                    .height(px(32.));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(text_input)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                NyaCheckbox::new("trigger-append-enter")
                                    .checked(*append_enter)
                                    .label(t!("trigger.appendEnter"))
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.set_trigger_bool_field("append_enter", *checked, cx);
                                    })),
                            )
                            .child(
                                NyaCheckbox::new("trigger-interpret-escapes")
                                    .checked(*interpret_escapes)
                                    .label(t!("trigger.interpretEscapes"))
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.set_trigger_bool_field(
                                            "interpret_escapes",
                                            *checked,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            TriggerAction::SendKey { key } => {
                let key_select = self.form_select_control(
                    "trigger.action.key",
                    TriggerKey::ALL
                        .iter()
                        .map(|entry| NyaSelectOption::new(entry.id(), trigger_key_label(*entry)))
                        .collect(),
                    Some(key.id().into()),
                    false,
                    cx,
                );
                div().child(key_select).into_any_element()
            }
        };

        let scope_select = self.form_select_control(
            "trigger.scope",
            vec![
                NyaSelectOption::new("global", t!("trigger.scopeGlobal")),
                NyaSelectOption::new("connections", t!("trigger.scopeConnections")),
            ],
            Some(
                match draft.scope {
                    TriggerScope::Global => "global",
                    TriggerScope::Connections { .. } => "connections",
                }
                .into(),
            ),
            false,
            cx,
        );

        let scope_picker = if let TriggerScope::Connections { connection_ids } = &draft.scope {
            let selected: HashSet<&str> = connection_ids.iter().map(String::as_str).collect();
            let query = connection_query.trim().to_lowercase();
            let search = self
                .text_input_box(
                    "trigger.connection_query",
                    &connection_query,
                    TextInputSetup::placeholder(t!("trigger.searchConnections")),
                    cx,
                )
                .height(px(30.));
            let mut list = div().flex().flex_col().gap_1();
            let mut known_ids = HashSet::new();
            let mut rows = 0usize;
            for conn in self.connection_state.connections() {
                if !matches!(
                    conn.config,
                    ConnectionType::Ssh { .. }
                        | ConnectionType::Et { .. }
                        | ConnectionType::Mosh { .. }
                        | ConnectionType::Telnet { .. }
                        | ConnectionType::Serial { .. }
                        | ConnectionType::LocalTerminal { .. }
                        | ConnectionType::Adb { .. }
                ) {
                    continue;
                }
                known_ids.insert(conn.id.as_str());
                if !query.is_empty() && !conn.name.to_lowercase().contains(&query) {
                    continue;
                }
                rows += 1;
                let checked = selected.contains(conn.id.as_str());
                let conn_id = conn.id.clone();
                let label = conn.name.clone();
                list = list.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .hover(|row| row.bg(rgb(palette.hover)))
                        .child(
                            NyaCheckbox::new(SharedString::from(format!(
                                "trigger-conn-{}",
                                conn.id
                            )))
                            .checked(checked)
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_trigger_scope_connection(conn_id.clone(), cx);
                            })),
                        ),
                );
            }
            for stale_id in connection_ids
                .iter()
                .filter(|id| !known_ids.contains(id.as_str()))
            {
                rows += 1;
                let remove_id = stale_id.clone();
                list = list.child(
                    div()
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(palette.warning))
                        .child(format!(
                            "{} ({stale_id})",
                            t!("trigger.missingConnection")
                        ))
                        .child(
                            NyaButton::new(
                                SharedString::from(format!("trigger-conn-rm-{stale_id}")),
                                t!("common.remove"),
                            )
                            .variant(NyaButtonVariant::Ghost)
                            .height(px(24.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_trigger_scope_connection(remove_id.clone(), cx);
                            })),
                        ),
                );
            }
            if rows == 0 {
                list = list.child(
                    div()
                        .p_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("trigger.noTerminalConnections")),
                );
            }
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(search)
                    .child(
                        div()
                            .id("trigger-connection-list")
                            .h(px(150.))
                            .border_1()
                            .border_color(rgb(palette.border))
                            .rounded_md()
                            .bg(rgb(palette.surface))
                            .p_1()
                            .overflow_y_scrollbar()
                            .child(list),
                    ),
            )
        } else {
            None
        };

        let cooldown_box = div().w(px(180.)).child(self.number_input_box(
            "trigger.cooldown",
            &cooldown_input,
            NyaNumberInputOptions::default()
                .range(0., MAX_WAIT_MS as f64)
                .decimal_places(0)
                .step(100.),
            cx,
        ));

        let can_save =
            !saving && !name_val.trim().is_empty() && validation_error.is_none() && dirty;

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                button("trigger-editor-back", t!("trigger.back"))
                                    .variant(NyaButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_automation_page(AutomationPage::Library, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .child(t!("trigger.editorTitle")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("trigger.enabled")),
                            )
                            .child(
                                NyaSwitch::new("trigger-enabled-switch")
                                    .checked(draft.enabled)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.set_trigger_bool_field("enabled", *checked, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("trigger-editor-body")
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .max_w(px(720.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(field_label(palette, t!("trigger.name")))
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .w(px(220.))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(field_label(palette, t!("automation.category")))
                                            .child(category),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(field_label(palette, t!("trigger.description")))
                                    .child(description),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.surface_elevated))
                                    .child(field_label(palette, t!("trigger.matchSection")))
                                    .child(
                                        div()
                                            .flex()
                                            .gap_3()
                                            .child(div().w(px(180.)).child(match_mode))
                                            .child(div().flex_1().child(pattern)),
                                    )
                                    .child(
                                        NyaCheckbox::new("trigger-case-sensitive")
                                            .checked(draft.case_sensitive)
                                            .label(t!("trigger.caseSensitive"))
                                            .on_click(cx.listener(
                                                |this, checked: &bool, _, cx| {
                                                    this.set_trigger_bool_field(
                                                        "case_sensitive",
                                                        *checked,
                                                        cx,
                                                    );
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.surface_elevated))
                                    .child(field_label(palette, t!("trigger.actionSection")))
                                    .child(div().w(px(200.)).child(action_kind))
                                    .child(action_body),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.surface_elevated))
                                    .child(field_label(palette, t!("trigger.scopeSection")))
                                    .child(div().w(px(240.)).child(scope_select))
                                    .children(scope_picker),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.surface_elevated))
                                    .child(field_label(palette, t!("trigger.guardsSection")))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(field_label(palette, t!("trigger.cooldownMs")))
                                            .child(cooldown_box),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_4()
                                            .child(
                                                NyaCheckbox::new("trigger-one-shot")
                                                    .checked(draft.one_shot)
                                                    .label(t!("trigger.oneShot"))
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.set_trigger_bool_field(
                                                                "one_shot",
                                                                *checked,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                NyaCheckbox::new("trigger-ignore-alt-screen")
                                                    .checked(draft.ignore_alternate_screen)
                                                    .label(t!("trigger.ignoreAlternateScreen"))
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.set_trigger_bool_field(
                                                                "ignore_alternate_screen",
                                                                *checked,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .when_some(validation_error, |this, error| {
                                this.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.danger))
                                        .child(validation_message(&error)),
                                )
                            }),
                    ),
            )
            .child(
                footer(palette)
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(status),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                button("trigger-editor-save", t!("common.save"))
                                    .variant(NyaButtonVariant::Primary)
                                    .disabled(!can_save)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_terminal_trigger(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
