//! Window-local script parameters. Only submit and cancel leave this entity.
use gpui::{
    App, Context, EventEmitter, IntoElement, Render, SharedString, UniformListScrollHandle, Window,
    div, prelude::*, px, rgb,
};
use nyaterm_automation_runtime::syntax::BindingKind;
use nyaterm_commands_gpui::scripts::{self, ScriptAction, targets::TargetList};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaCheckbox, NyaInputShell, NyaSelect, NyaSelectOption};

use super::super::ui_state::ScriptRunPrompt;
use crate::features::{
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};

pub(super) enum Request {
    Submit,
    Cancel,
}

pub(in crate::features) struct ScriptBindingsPanel {
    pub(in crate::features::commands::terminal_scripts) prompt: ScriptRunPrompt,
    pub(super) appearance: FormAppearance,
    pub(super) status: String,
    pub(super) controls: LocalForm,
    pub(super) scroll: UniformListScrollHandle,
}

impl EventEmitter<Request> for ScriptBindingsPanel {}

impl ScriptBindingsPanel {
    pub(in crate::features) fn sync(
        &mut self,
        appearance: FormAppearance,
        status: &str,
        cx: &mut Context<Self>,
    ) {
        if self.appearance != appearance || self.status != status {
            self.appearance = appearance;
            status.clone_into(&mut self.status);
            cx.notify();
        }
    }

    pub(super) fn change_alias(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.prompt.batch_alias.as_deref() != Some(value)
            && self.prompt.rows.iter().any(|row| {
                row.requirement.alias == value && row.requirement.kind != BindingKind::Secret
            })
        {
            self.prompt.batch_alias = Some(value.to_string());
            for row in &mut self.prompt.rows {
                row.batch_selected.clear();
            }
            self.scroll = UniformListScrollHandle::new();
            cx.notify();
        }
    }
}

impl Render for ScriptBindingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.appearance.palette;
        let metrics = self.appearance.metrics;
        let prompt = &self.prompt;
        let aliases: Vec<_> = prompt
            .rows
            .iter()
            .filter(|row| row.requirement.kind != BindingKind::Secret)
            .map(|row| row.requirement.alias.as_str())
            .collect();
        let mut form = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(prompt.document.name.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("script.bindingsHelp")),
                ),
        );
        if prompt.rows.is_empty() {
            form = form.child(
                div()
                    .p_4()
                    .rounded(radius::CONTROL)
                    .bg(rgb(palette.surface))
                    .child(t!("automation.noBindings")),
            );
        }
        if !aliases.is_empty() {
            form = form.child(
                NyaCheckbox::new("script-batch-mode")
                    .label(t!("script.batch"))
                    .checked(prompt.batch)
                    .on_click(cx.listener(|panel, checked, _, cx| {
                        panel.prompt.batch = *checked;
                        cx.notify();
                    })),
            );
            if prompt.batch && aliases.len() > 1 {
                let select = self.controls.select(
                    "script.batch_alias".into(),
                    aliases
                        .iter()
                        .map(|&alias| NyaSelectOption::new(alias, alias.to_owned()))
                        .collect(),
                    prompt.batch_alias.clone(),
                    false,
                    Self::change_alias,
                    cx,
                );
                form = form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(t!("script.batchTarget")))
                        .child(
                            div()
                                .id("script.batch_alias")
                                .w(px(220.))
                                .h(px(metrics.form_control_height()))
                                .child(NyaSelect::new(&select)),
                        ),
                );
            }
        }
        for (index, row) in prompt.rows.iter().enumerate() {
            let requirement = &row.requirement;
            let caption = format!(
                "{} · {}",
                requirement.alias,
                match requirement.kind {
                    BindingKind::Connection => t!("script.connection"),
                    BindingKind::Session => t!("script.session"),
                    BindingKind::Secret => t!("script.credential"),
                }
            );
            let mut field = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(caption));
            if prompt.is_batch_row(row) {
                let input = self.controls.input(
                    "script.target_query".into(),
                    &prompt.target_query,
                    TextInputSetup::placeholder(t!("automation.searchTargets")),
                    |panel: &mut Self, value, cx| {
                        if panel.prompt.target_query != value {
                            value.clone_into(&mut panel.prompt.target_query);
                            panel.scroll = UniformListScrollHandle::new();
                            cx.notify();
                        }
                    },
                    cx,
                );
                let list = TargetList {
                    row: index,
                    options: row.choices.options.clone(),
                    selected: row.batch_selected.clone(),
                    scroll: self.scroll.clone(),
                };
                let weak = cx.weak_entity();
                field = field
                    .child(NyaInputShell::new("script.target_query", &input).metrics(metrics))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!(
                                "automation.selectedTargets",
                                count = row.batch_selected.len()
                            )),
                    )
                    .child(list.render(
                        palette,
                        &prompt.target_query,
                        move |choice, checked, cx| {
                            let _ = weak.update(cx, |panel, cx| {
                                if !panel.prompt.is_batch_row(&panel.prompt.rows[index]) {
                                    return;
                                }
                                let selected = &mut panel.prompt.rows[index].batch_selected;
                                let changed = if checked {
                                    selected.insert(choice)
                                } else {
                                    selected.remove(&choice)
                                };
                                if changed {
                                    cx.notify();
                                }
                            });
                        },
                    ));
            } else {
                let id = SharedString::from(format!("script.binding.{index}"));
                let select = self.controls.select_shared(
                    id.clone(),
                    row.choices.options.clone(),
                    row.selected.map(|i| i.to_string()),
                    move |panel: &mut Self, value, cx| {
                        let row = &mut panel.prompt.rows[index];
                        row.selected = value.parse().ok().filter(|&i| i < row.choices.values.len());
                        cx.notify();
                    },
                    cx,
                );
                select.update(cx, |select, cx| {
                    select.set_searchable(true, cx);
                    select.set_search_placeholder(Some(t!("quickCommands.search")), cx);
                });
                field = field.child(
                    div()
                        .id(id)
                        .w_full()
                        .h(px(metrics.form_control_height()))
                        .child(NyaSelect::new(&select)),
                );
            }
            form = form.child(field);
        }
        if prompt.batch {
            let input = self.controls.input(
                "script.concurrency".into(),
                &prompt.concurrency,
                TextInputSetup::default(),
                |panel: &mut Self, value, cx| {
                    if panel.prompt.concurrency != value {
                        value.clone_into(&mut panel.prompt.concurrency);
                        cx.notify();
                    }
                },
                cx,
            );
            form =
                form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(t!("script.concurrency")))
                        .child(div().w(px(100.)).child(
                            NyaInputShell::new("script.concurrency", &input).metrics(metrics),
                        )),
                );
        }
        let weak = cx.weak_entity();
        scripts::bindings(
            palette,
            form.into_any_element(),
            self.status.clone(),
            prompt.is_complete(),
            std::rc::Rc::new(move |action, cx: &mut App| {
                let _ = weak.update(cx, |_, cx| match action {
                    ScriptAction::Cancel => cx.emit(Request::Cancel),
                    ScriptAction::Submit => cx.emit(Request::Submit),
                    _ => {}
                });
            }),
        )
    }
}
