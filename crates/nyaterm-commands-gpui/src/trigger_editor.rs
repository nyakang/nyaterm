//! Trigger layout. Connection choices carry only terminal IDs and names.
use crate::macro_controls::{button, field_label, footer};
use gpui::{
    AnyElement, App, ClickEvent, IntoElement, SharedString, UniformListScrollHandle, Window, div,
    prelude::*, px, rgb, uniform_list,
};
use nyaterm_core::terminal_macro::trigger::{
    TriggerAction, TriggerKey, TriggerScope, TriggerValidationError,
    editor::{RuleEdit, TriggerEditor},
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaScrollable as _, NyaSwitch, ThemePalette,
};
use std::{collections::HashSet, rc::Rc};

pub enum Action {
    Library,
    Save,
    Edit(RuleEdit),
}
pub type Handler = Rc<dyn Fn(Action, &mut App)>;

pub struct Controls {
    pub name: AnyElement,
    pub description: AnyElement,
    pub category: AnyElement,
    pub pattern: AnyElement,
    pub match_mode: AnyElement,
    pub action_kind: AnyElement,
    pub action_field: AnyElement,
    pub scope_select: AnyElement,
    pub scope_picker: Option<AnyElement>,
    pub cooldown: AnyElement,
}

fn toggle(
    handler: &Handler,
    make: fn(bool) -> RuleEdit,
) -> impl Fn(&bool, &mut Window, &mut App) + use<> {
    let handler = handler.clone();
    move |checked, _, cx| handler(Action::Edit(make(*checked)), cx)
}

fn click<F: Fn() -> Action + 'static>(
    handler: &Handler,
    make: F,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<F> {
    let handler = handler.clone();
    move |_, _, cx| handler(make(), cx)
}

pub fn trigger_key_label(key: TriggerKey) -> SharedString {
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

pub fn trigger_action_summary(action: &TriggerAction) -> String {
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
        TriggerValidationError::CooldownOutOfRange => t!("trigger.cooldownInvalid").into_owned(),
        TriggerValidationError::EmptyConnectionScope => {
            t!("trigger.errorEmptyConnections").into_owned()
        }
        TriggerValidationError::TooManyConnections => {
            t!("trigger.errorTooManyConnections").into_owned()
        }
    }
}

pub fn editor(
    palette: ThemePalette,
    editor: &TriggerEditor,
    controls: Controls,
    saving: bool,
    status: SharedString,
    handler: Handler,
) -> AnyElement {
    let Controls {
        name,
        description,
        category,
        pattern,
        match_mode,
        action_kind,
        action_field,
        scope_select,
        scope_picker,
        cooldown,
    } = controls;
    let draft = editor.rule();
    let validation_error = editor.validation_error();
    let dirty = editor.dirty();
    let cooldown_box = div().w(px(180.)).child(cooldown);
    let action_body = match &draft.action {
        TriggerAction::SendText {
            append_enter,
            interpret_escapes,
            ..
        } => div()
            .flex()
            .flex_col()
            .gap_2()
            .child(action_field)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        NyaCheckbox::new("trigger-append-enter")
                            .checked(*append_enter)
                            .label(t!("trigger.appendEnter"))
                            .on_click(toggle(&handler, RuleEdit::Enter)),
                    )
                    .child(
                        NyaCheckbox::new("trigger-interpret-escapes")
                            .checked(*interpret_escapes)
                            .label(t!("trigger.interpretEscapes"))
                            .on_click(toggle(&handler, RuleEdit::Escapes)),
                    ),
            )
            .into_any_element(),

        TriggerAction::SendKey { .. } => div().child(action_field).into_any_element(),
    };
    let can_save = !saving && !editor.name.trim().is_empty() && validation_error.is_none() && dirty;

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
                                .on_click(click(&handler, || Action::Library)),
                        )
                        .child(div().text_sm().child(t!("trigger.editorTitle"))),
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
                                .on_click(toggle(&handler, RuleEdit::Enabled)),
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
                                .rounded(radius::CONTROL)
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
                                        .on_click(toggle(&handler, RuleEdit::CaseSensitive)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_3()
                                .rounded(radius::CONTROL)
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
                                .rounded(radius::CONTROL)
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
                                .rounded(radius::CONTROL)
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
                                                .on_click(toggle(&handler, RuleEdit::OneShot)),
                                        )
                                        .child(
                                            NyaCheckbox::new("trigger-ignore-alt-screen")
                                                .checked(draft.ignore_alternate_screen)
                                                .label(t!("trigger.ignoreAlternateScreen"))
                                                .on_click(toggle(
                                                    &handler,
                                                    RuleEdit::IgnoreAlternateScreen,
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
                    div().flex().items_center().gap_2().child(
                        button("trigger-editor-save", t!("common.save"))
                            .variant(NyaButtonVariant::Primary)
                            .disabled(!can_save)
                            .on_click(click(&handler, || Action::Save)),
                    ),
                ),
        )
        .into_any_element()
}

#[derive(Clone)]
pub struct ConnectionChoice {
    pub id: SharedString,
    pub name: SharedString,
}

enum Row {
    Choice(usize, bool),
    Missing(String),
}

fn scope_rows(choices: &[ConnectionChoice], ids: &[String], query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let mut unknown = ids.iter().map(String::as_str).collect::<HashSet<_>>();
    let mut rows = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let selected = unknown.remove(choice.id.as_ref());
        if query.is_empty() || choice.name.to_lowercase().contains(&query) {
            rows.push(Row::Choice(index, selected));
        }
    }
    rows.extend(
        ids.iter()
            .filter(|id| unknown.contains(id.as_str()))
            .cloned()
            .map(Row::Missing),
    );
    rows
}

pub fn scope_picker(
    palette: ThemePalette,
    choices: Rc<[ConnectionChoice]>,
    scope: &TriggerScope,
    query: &str,
    search: AnyElement,
    scroll: UniformListScrollHandle,
    handler: Handler,
) -> Option<AnyElement> {
    let TriggerScope::Connections { connection_ids } = scope else {
        return None;
    };
    let rows = scope_rows(&choices, connection_ids, query);
    let list = if rows.is_empty() {
        div()
            .p_2()
            .text_xs()
            .text_color(rgb(palette.text_muted))
            .child(t!("trigger.noTerminalConnections"))
            .into_any_element()
    } else {
        let list = uniform_list("trigger-connection-list", rows.len(), move |range, _, _| {
            range
                .map(|index| {
                    let row = div()
                        .w_full()
                        .h(px(32.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded(radius::SMALL);
                    match &rows[index] {
                        Row::Choice(i, checked) => {
                            let choice = &choices[*i];
                            let id = choice.id.clone();
                            let handler = handler.clone();
                            row.hover(|row| row.bg(rgb(palette.hover))).child(
                                NyaCheckbox::new(SharedString::from(format!("trigger-conn-{id}")))
                                    .checked(*checked)
                                    .label(choice.name.clone())
                                    .on_click(move |_, _, cx| {
                                        handler(
                                            Action::Edit(RuleEdit::ToggleConnection(
                                                id.to_string(),
                                            )),
                                            cx,
                                        )
                                    }),
                            )
                        }
                        Row::Missing(id) => {
                            let remove = id.clone();
                            row.justify_between()
                                .gap_2()
                                .text_xs()
                                .text_color(rgb(palette.warning))
                                .child(format!("{} ({id})", t!("trigger.missingConnection")))
                                .child(
                                    NyaButton::new(
                                        SharedString::from(format!("trigger-conn-rm-{id}")),
                                        t!("common.remove"),
                                    )
                                    .variant(NyaButtonVariant::Ghost)
                                    .height(px(24.))
                                    .on_click(click(
                                        &handler,
                                        move || {
                                            Action::Edit(RuleEdit::ToggleConnection(remove.clone()))
                                        },
                                    )),
                                )
                        }
                    }
                })
                .collect::<Vec<_>>()
        })
        .size_full()
        .track_scroll(&scroll);
        div()
            .relative()
            .size_full()
            .child(list)
            .vertical_scrollbar(&scroll)
            .into_any_element()
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(search)
            .child(
                div()
                    .h(px(150.))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .rounded(radius::CONTROL)
                    .bg(rgb(palette.surface))
                    .p_1()
                    .child(list),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{ConnectionChoice, Row, scope_rows};
    #[test]
    fn filtering_known_connections_never_marks_hidden_choices_as_missing() {
        let choices = [
            ConnectionChoice {
                id: "a".into(),
                name: "Alpha".into(),
            },
            ConnectionChoice {
                id: "b".into(),
                name: "Beta".into(),
            },
        ];
        let ids = ["a".into(), "gone".into()];
        let filtered = scope_rows(&choices, &ids, " bET ");
        assert!(matches!(&filtered[..],[Row::Choice(1,false), Row::Missing(id)] if id=="gone"));
        let all = scope_rows(&choices, &ids, "");
        assert!(
            matches!(&all[..],[Row::Choice(0,true),Row::Choice(1,false),Row::Missing(id)] if id=="gone")
        );
    }
}
