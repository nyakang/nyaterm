use gpui::{AnyElement, Context, IntoElement, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_automation_runtime::syntax::{BindingKind, DiagnosticSeverity};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaDocumentEditor, NyaScrollable, NyaSelectOption,
};

use super::ui_state::{ScriptRunPrompt, ScriptSource};
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};

impl NyaTermApp {
    pub(in crate::features) fn script_editor_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.mount_script_editor(window, cx);
        let palette = self.theme_palette();
        let Some(editor) = &self.commands.scripts.ui.editor else {
            return div().into_any_element();
        };
        let name = editor.document.name.clone();
        let description = editor.document.description.clone();
        let category = editor
            .document
            .category_id
            .clone()
            .filter(|id| {
                self.commands
                    .quick_command_categories()
                    .iter()
                    .any(|category| &category.id == id)
            })
            .unwrap_or_else(|| "uncategorized".into());
        let ScriptSource::Mounted { entity: source, .. } = &editor.source else {
            return div().into_any_element();
        };
        let source = source.clone();
        let source_font = self.gpui_configured_terminal_font().font();
        let source_font_size = self.settings.summary().ui_font_size.clamp(12, 24) as f32;
        source.update(cx, |source, cx| {
            source.set_font(source_font, cx);
            source.set_font_size(source_font_size, cx);
        });
        let (line, column) = source.read(cx).cursor_position(cx);
        let dirty = editor.dirty || editor.expected.is_none();
        let diagnostics = editor.diagnostics.clone();
        let saving = self.commands.macros.busy;
        let status = [
            editor.checks.status.as_str(),
            self.commands.scripts.ui.status.as_str(),
        ]
        .into_iter()
        .filter(|status| !status.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let categories = std::iter::once(NyaSelectOption::new(
            "uncategorized",
            t!("quickCommands.uncategorized"),
        ))
        .chain(
            self.commands
                .quick_command_categories()
                .iter()
                .map(|c| NyaSelectOption::new(c.id.clone(), c.name.clone())),
        )
        .collect();
        let name_input = self.text_input_box(
            "script.name",
            &name,
            TextInputSetup::placeholder(t!("macro.name")),
            cx,
        );
        let description_input = self.text_input_box(
            "script.description",
            &description,
            TextInputSetup::placeholder(t!("script.description")),
            cx,
        );
        let category_select =
            self.form_select_control("script.category", categories, Some(category), false, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("macro.name")),
                                    )
                                    .child(name_input),
                            )
                            .child(
                                div()
                                    .w(px(220.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("automation.category")),
                                    )
                                    .child(category_select),
                            ),
                    )
                    .child(description_input),
            )
            .child(
                div()
                    .mx_4()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .rounded_md()
                    .overflow_hidden()
                    .child(
                        div()
                            .h(px(34.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .bg(rgb(palette.surface))
                            .border_b_1()
                            .border_color(rgb(palette.border))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("NyaScript"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("automation.scriptSource")),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{} {line}:{column}", t!("script.line"))),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .child(NyaDocumentEditor::new(&source)),
                    ),
            )
            .when(!diagnostics.is_empty(), |view| {
                view.child(
                    div()
                        .id("script-diagnostics")
                        .mx_4()
                        .mt_2()
                        .max_h(px(100.))
                        .overflow_y_scrollbar()
                        .child(div().flex().flex_col().gap_1().text_xs().children(
                            diagnostics.into_iter().enumerate().map(|(index, d)| {
                                let source = source.clone();
                                let warning = d.severity == DiagnosticSeverity::Warning;
                                NyaButton::new(
                                    format!("script-diagnostic-{index}"),
                                    format!(
                                        "{} · {}:{}  {}",
                                        if warning {
                                            t!("script.warning")
                                        } else {
                                            t!("script.error")
                                        },
                                        d.line,
                                        d.column,
                                        d.message
                                    ),
                                )
                                .variant(NyaButtonVariant::Ghost)
                                .rich_label(
                                    div()
                                        .text_color(rgb(if warning {
                                            palette.warning
                                        } else {
                                            palette.danger
                                        }))
                                        .child(format!("{}:{}  {}", d.line, d.column, d.message)),
                                )
                                .label_left()
                                .full_width()
                                .on_click(move |_, window, cx| {
                                    source.update(cx, |source, cx| {
                                        source.reveal_location(d.line, d.column, window, cx)
                                    })
                                })
                            }),
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .flex_shrink_0()
                    .child(
                        NyaButton::new("script-back", t!("macro.back"))
                            .icon("icons/fe/arrow-left.svg")
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.show_automation_library(cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                                if dirty {
                                    t!("script.unsaved")
                                } else {
                                    t!("automation.saved")
                                },
                            ))
                            .when(!status.is_empty(), |view| {
                                view.child(div().text_xs().truncate().child(status))
                            }),
                    )
                    .child(
                        NyaButton::new("script-check", t!("script.check"))
                            .icon("icons/check.svg")
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.check_script_editor(false, cx)),
                            ),
                    )
                    .child(
                        NyaButton::new("script-run", t!("macro.run"))
                            .icon("icons/play.svg")
                            .disabled(name.trim().is_empty())
                            .on_click(
                                cx.listener(|this, _, _, cx| this.check_script_editor(true, cx)),
                            ),
                    )
                    .child(
                        NyaButton::new("script-save", t!("macro.save"))
                            .icon("icons/session/save.svg")
                            .variant(NyaButtonVariant::Primary)
                            .loading(saving)
                            .disabled(saving || name.trim().is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.save_terminal_script(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::features) fn script_bindings_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(prompt) = &self.commands.scripts.ui.pending else {
            return div().into_any_element();
        };
        let batch = prompt.batch;
        let batch_aliases = prompt
            .rows
            .iter()
            .filter(|row| row.requirement.kind != BindingKind::Secret)
            .map(|row| row.requirement.alias.clone())
            .collect::<Vec<_>>();
        let has_batch_target = !batch_aliases.is_empty();
        let batch_alias = prompt.batch_alias.clone();
        let concurrency = prompt.concurrency.clone();
        let query = prompt.target_query.clone();
        let document_name = prompt.document.name.clone();
        let valid = script_bindings_are_complete(prompt);
        let rows = prompt
            .rows
            .iter()
            .map(|row| {
                (
                    row.requirement.clone(),
                    row.choices
                        .iter()
                        .map(|c| c.label.clone())
                        .collect::<Vec<_>>(),
                    row.selected,
                    row.batch_selected.clone(),
                )
            })
            .collect::<Vec<_>>();
        let mut form = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(document_name),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("script.bindingsHelp")),
                ),
        );
        if rows.is_empty() {
            form = form.child(
                div()
                    .p_4()
                    .rounded_md()
                    .bg(rgb(palette.surface))
                    .child(t!("automation.noBindings")),
            );
        }
        if has_batch_target {
            form = form.child(
                NyaCheckbox::new("script-batch-mode")
                    .label(t!("script.batch"))
                    .checked(batch)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        if let Some(prompt) = &mut this.commands.scripts.ui.pending {
                            prompt.batch = *checked;
                        }
                        cx.notify();
                    })),
            );
            if batch && batch_aliases.len() > 1 {
                form = form.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(t!("script.batchTarget")))
                        .child(
                            div().w(px(220.)).child(
                                self.form_select_control_with_search(
                                    "script.batch_alias",
                                    batch_aliases
                                        .iter()
                                        .map(|alias| {
                                            NyaSelectOption::new(alias.clone(), alias.clone())
                                        })
                                        .collect(),
                                    batch_alias.clone(),
                                    false,
                                    None,
                                    cx,
                                ),
                            ),
                        ),
                );
            }
        }
        for (index, (requirement, labels, selected, selected_many)) in rows.into_iter().enumerate()
        {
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
            if batch
                && batch_alias.as_deref() == Some(requirement.alias.as_str())
                && requirement.kind != BindingKind::Secret
            {
                let search = self.text_input_box(
                    "script.target_query",
                    &query,
                    TextInputSetup::placeholder(t!("automation.searchTargets")),
                    cx,
                );
                field = field.child(search).child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!(
                            "automation.selectedTargets",
                            count = selected_many.len()
                        )),
                );
                let query = query.to_lowercase();
                let mut choices = div().flex().flex_col().gap_1();
                let mut count = 0;
                for (choice, label) in labels
                    .into_iter()
                    .enumerate()
                    .filter(|(_, label)| label.to_lowercase().contains(&query))
                {
                    count += 1;
                    choices = choices.child(
                        div().px_2().py_1().child(
                            NyaCheckbox::new(format!("script-batch-{index}-{choice}"))
                                .label(label)
                                .checked(selected_many.contains(&choice))
                                .on_click(cx.listener(move |this, checked, _, cx| {
                                    if let Some(row) = this
                                        .commands
                                        .scripts
                                        .ui
                                        .pending
                                        .as_mut()
                                        .and_then(|p| p.rows.get_mut(index))
                                    {
                                        if *checked {
                                            row.batch_selected.insert(choice);
                                        } else {
                                            row.batch_selected.remove(&choice);
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                    );
                }
                if count == 0 {
                    choices = choices.child(
                        div()
                            .p_3()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("automation.noTargets")),
                    );
                }
                field = field.child(
                    div()
                        .id(SharedString::from(format!("script-targets-{index}")))
                        .max_h(px(210.))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .rounded_md()
                        .overflow_y_scrollbar()
                        .child(choices),
                );
            } else {
                field = field.child(
                    self.form_select_control_with_search(
                        format!("script.binding.{index}"),
                        labels
                            .into_iter()
                            .enumerate()
                            .map(|(index, label)| NyaSelectOption::new(index.to_string(), label))
                            .collect(),
                        selected.map(|i| i.to_string()),
                        false,
                        Some(t!("quickCommands.search").into()),
                        cx,
                    ),
                );
            }
            form = form.child(field);
        }
        if batch {
            let input = self.text_input_box(
                "script.concurrency",
                &concurrency,
                TextInputSetup::default(),
                cx,
            );
            form = form.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().child(t!("script.concurrency")))
                    .child(div().w(px(100.)).child(input)),
            );
        }
        let status = self.commands.scripts.ui.status.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .id("script-bindings-content")
                    .flex_1()
                    .min_h_0()
                    .p_5()
                    .overflow_y_scrollbar()
                    .child(form),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(status),
                    )
                    .child(
                        NyaButton::new("script-bind-cancel", t!("macro.cancel"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_automation_prompt(cx);
                            })),
                    )
                    .child(
                        NyaButton::new("script-bind-run", t!("macro.run"))
                            .icon("icons/play.svg")
                            .variant(NyaButtonVariant::Primary)
                            .disabled(!valid)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.submit_script_bindings(cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::features) fn script_runs_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let selected = self
            .commands
            .scripts
            .ui
            .selected_run
            .filter(|id| self.commands.scripts.runs.iter().any(|run| run.id == *id))
            .or_else(|| self.commands.scripts.runs.last().map(|run| run.id));
        let has_active = self.commands.scripts.runs.iter().any(|run| !run.finished)
            || self.commands.scripts.ui.batch.is_some();
        let summary = &self.commands.scripts.ui.batch_summary;
        let mut header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .p_4()
            .border_b_1()
            .border_color(rgb(palette.border))
            .child(
                NyaButton::new("script-runs-back", t!("macro.back"))
                    .icon("icons/fe/arrow-left.svg")
                    .variant(NyaButtonVariant::Ghost)
                    .on_click(cx.listener(|this, _, _, cx| this.show_automation_library(cx))),
            )
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t!("script.runs")),
            )
            .child(div().flex_1());
        if summary.total > 0 {
            header = header.child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                format!(
                    "{} {} · {} {} · {} {} · {} {}",
                    t!("script.total"),
                    summary.total,
                    t!("script.succeeded"),
                    summary.succeeded,
                    t!("script.failed"),
                    summary.failed,
                    t!("script.cancelled"),
                    summary.cancelled,
                ),
            ));
        }
        if let Some(batch) = &self.commands.scripts.ui.batch {
            header = header.child(div().text_xs().child(format!(
                "{} {}",
                t!("script.queued"),
                batch.queued.len()
            )));
        }
        header = header.child(
            NyaButton::new("script-stop-all", t!("script.stopAll"))
                .variant(NyaButtonVariant::Danger)
                .disabled(!has_active)
                .on_click(cx.listener(|this, _, _, cx| this.stop_all_terminal_scripts(cx))),
        );
        let mut body = div().flex_1().min_h_0().flex().overflow_hidden();
        if self.commands.scripts.runs.is_empty() {
            body = body.items_center().justify_center().child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_6()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t!("automation.noRuns")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("automation.noRunsHint")),
                    ),
            );
        } else {
            let mut rows = div().flex().flex_col().gap_1().p_2();
            for run in self.commands.scripts.runs.iter().rev() {
                let id = run.id;
                let active = selected == Some(id);
                let color = script_status_color(&run.status, palette);
                let label = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(run.document_name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(color))
                                    .child(script_status_label(&run.status)),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .truncate()
                            .child(run.target_label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_dimmed))
                            .child(format!("{} {}", t!("script.line"), run.step)),
                    );
                rows = rows.child(
                    NyaButton::new(format!("script-run-{id}"), run.document_name.clone())
                        .rich_label(label)
                        .full_width()
                        .height(px(88.))
                        .label_left()
                        .variant(NyaButtonVariant::Ghost)
                        .selected(active)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.commands.scripts.ui.selected_run = Some(id);
                            cx.notify();
                        })),
                );
            }
            body = body.child(
                div()
                    .id("script-runs-list")
                    .w(px(320.))
                    .h_full()
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(rgb(palette.border))
                    .overflow_y_scrollbar()
                    .child(rows),
            );
            if let Some(run) =
                selected.and_then(|id| self.commands.scripts.runs.iter().find(|run| run.id == id))
            {
                let id = run.id;
                let paused = run.paused;
                let mut details_header = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(run.document_name.clone()),
                    );
                if !run.finished {
                    details_header = details_header
                        .child(
                            NyaButton::new(
                                "script-selected-pause",
                                if paused {
                                    t!("macro.resume")
                                } else {
                                    t!("macro.pause")
                                },
                            )
                            .variant(NyaButtonVariant::Ghost)
                            .icon(if paused {
                                "icons/play.svg"
                            } else {
                                "icons/transfer/pause.svg"
                            })
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.pause_terminal_script(id, !paused, cx),
                            )),
                        )
                        .child(
                            NyaButton::new("script-selected-stop", t!("macro.stop"))
                                .variant(NyaButtonVariant::Danger)
                                .icon("icons/stop.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.stop_terminal_script(id, cx)
                                })),
                        );
                }
                details_header = details_header
                    .child(
                        NyaButton::new("script-view-source", t!("script.viewSource"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_script_run_source(id, 1, 1, cx)
                            })),
                    )
                    .child(
                        NyaButton::new("script-export-report", t!("script.exportReport"))
                            .variant(NyaButtonVariant::Ghost)
                            .icon("icons/fe/download.svg")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.export_script_run_report(id, cx)
                            })),
                    )
                    .child(
                        NyaButton::new("script-export-log", t!("script.exportLog"))
                            .variant(NyaButtonVariant::Ghost)
                            .icon("icons/fe/download.svg")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.export_script_run_log(id, cx)
                            })),
                    );
                let selected_task = run.selected_task;
                let mut tasks = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_4()
                    .py_2()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(
                        NyaButton::new("script-task-all", t!("script.allTasks"))
                            .variant(NyaButtonVariant::Ghost)
                            .selected(selected_task.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(run) = this
                                    .commands
                                    .scripts
                                    .runs
                                    .iter_mut()
                                    .find(|run| run.id == id)
                                {
                                    run.selected_task = None;
                                }
                                cx.notify();
                            })),
                    );
                let task_ids: std::collections::BTreeSet<_> = run
                    .tasks
                    .keys()
                    .copied()
                    .chain(run.logs.iter().filter_map(|entry| entry.task))
                    .collect();
                for task_id in task_ids {
                    let task = run.tasks.get(&task_id);
                    let label = task.map_or_else(
                        || format!("{} {task_id}", t!("script.task")),
                        |task| {
                            format!(
                                "{} {task_id} · {} · {} {}:{}",
                                t!("script.task"),
                                script_status_label(&task.status),
                                t!("script.line"),
                                task.line,
                                task.column
                            )
                        },
                    );
                    tasks = tasks.child(
                        NyaButton::new(format!("script-task-filter-{task_id}"), label)
                            .variant(NyaButtonVariant::Ghost)
                            .selected(selected_task == Some(task_id))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(run) = this
                                    .commands
                                    .scripts
                                    .runs
                                    .iter_mut()
                                    .find(|run| run.id == id)
                                {
                                    run.selected_task = Some(task_id);
                                }
                                cx.notify();
                            })),
                    );
                }
                let mut logs = div().flex().flex_col().gap_1().p_4().text_xs();
                if !run
                    .logs
                    .iter()
                    .any(|entry| entry.matches_task(selected_task))
                {
                    logs = logs.child(
                        div()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("automation.noLogs")),
                    );
                } else {
                    logs = logs.children(
                        run.logs
                            .iter()
                            .enumerate()
                            .filter(|(_, entry)| entry.matches_task(selected_task))
                            .map(|(index, entry)| {
                                let location = entry.location;
                                div()
                                    .id(format!("script-log-entry-{index}"))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_color(rgb(palette.text_muted))
                                            .child(entry.label(&t!("script.task"))),
                                    )
                                    .child(entry.message.to_string())
                                    .when_some(location, |row, location| {
                                        row.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.open_script_run_source(
                                                    id,
                                                    location.line,
                                                    location.column,
                                                    cx,
                                                );
                                            },
                                        ))
                                    })
                            }),
                    );
                }
                body = body.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(details_header)
                        .child(
                            div()
                                .px_4()
                                .pb_2()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(format!(
                                    "{} · {} ms",
                                    run.target_label,
                                    run.elapsed().as_millis()
                                )),
                        )
                        .when_some(run.error.clone(), |view, error| {
                            let line = error.line;
                            let column = error.column;
                            let mut label = format!("{:?}", error.kind);
                            if let Some(task) = error.task {
                                label.push_str(&format!(" · {} {task}", t!("script.task")));
                            }
                            if line > 0 {
                                label.push_str(&format!(" · {line}:{column}"));
                            }
                            label.push_str(&format!(" · {}", error.message));
                            view.child(
                                div()
                                    .id("script-run-error")
                                    .px_4()
                                    .pb_2()
                                    .text_xs()
                                    .text_color(rgb(palette.danger))
                                    .child(label)
                                    .when(line > 0, |row| {
                                        row.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.open_script_run_source(id, line, column, cx);
                                            },
                                        ))
                                    }),
                            )
                        })
                        .child(
                            div()
                                .id("script-run-tasks")
                                .max_h(px(110.))
                                .overflow_y_scrollbar()
                                .child(tasks),
                        )
                        .child(
                            div()
                                .px_4()
                                .py_2()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .border_b_1()
                                .border_color(rgb(palette.border))
                                .child(t!("script.logs")),
                        )
                        .child(
                            div()
                                .id("script-run-log")
                                .flex_1()
                                .min_h_0()
                                .bg(rgb(palette.input))
                                .overflow_y_scrollbar()
                                .child(logs),
                        ),
                );
            }
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .when(!self.commands.scripts.ui.status.is_empty(), |view| {
                view.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_xs()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .child(self.commands.scripts.ui.status.clone()),
                )
            })
            .into_any_element()
    }

    fn export_script_run_log(&mut self, id: u64, cx: &mut Context<Self>) {
        self.export_script_run(id, false, cx);
    }

    fn export_script_run_report(&mut self, id: u64, cx: &mut Context<Self>) {
        self.export_script_run(id, true, cx);
    }

    fn export_script_run(&mut self, id: u64, report: bool, cx: &mut Context<Self>) {
        let Some(run) = self.commands.scripts.runs.iter().find(|r| r.id == id) else {
            return;
        };
        let snapshot = run.export_snapshot();
        let picker = cx.prompt_for_new_path(
            self.runtime.config_dir(),
            Some(if report {
                "nyascript-report.txt"
            } else {
                "nyascript-run.txt"
            }),
        );
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            let job = scheduler.submit_task("script-log-export", move |_| {
                let text = if report {
                    snapshot.report()
                } else {
                    snapshot.plain_log()
                };
                std::fs::write(path, text).map_err(|_| ())
            });
            let ok = matches!(await_blocking_job(job).await, Ok(Ok(())));
            let _ = this.update(cx, |this, cx| {
                this.commands.scripts.ui.status = if ok {
                    t!("macro.exported")
                } else {
                    t!("macro.failed")
                }
                .into_owned();
                cx.notify();
            });
        })
        .detach();
    }
}

fn script_bindings_are_complete(prompt: &ScriptRunPrompt) -> bool {
    let has_batch_target = prompt.batch_alias.as_ref().is_some_and(|alias| {
        prompt.rows.iter().any(|row| {
            row.requirement.alias == *alias && row.requirement.kind != BindingKind::Secret
        })
    });
    (!prompt.batch
        || (has_batch_target
            && prompt
                .concurrency
                .parse::<usize>()
                .is_ok_and(|n| (1..=16).contains(&n))))
        && prompt.rows.iter().all(|row| {
            if prompt.batch
                && prompt.batch_alias.as_deref() == Some(row.requirement.alias.as_str())
                && row.requirement.kind != BindingKind::Secret
            {
                !row.batch_selected.is_empty()
                    && row.batch_selected.len() <= 256
                    && row
                        .batch_selected
                        .iter()
                        .all(|index| *index < row.choices.len())
            } else {
                row.selected.is_some_and(|index| index < row.choices.len())
            }
        })
}

fn script_status_color(status: &str, palette: nyaterm_ui::ThemePalette) -> u32 {
    match status {
        "succeeded" => palette.success,
        "failed" | "compile_failed" => palette.danger,
        "paused" | "waiting" => palette.warning,
        "running" | "compiling" => palette.primary,
        _ => palette.text_muted,
    }
}

fn script_status_label(status: &str) -> String {
    match status {
        "compiling" => t!("script.checking").into_owned(),
        "running" => t!("script.running").into_owned(),
        "waiting" => t!("script.waiting").into_owned(),
        "paused" => t!("macro.paused").into_owned(),
        "succeeded" => t!("script.succeeded").into_owned(),
        "failed" | "compile_failed" => t!("script.failed").into_owned(),
        "cancelled" => t!("script.cancelled").into_owned(),
        _ => status.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use nyaterm_automation_runtime::syntax::{BindingKind, BindingRequirement};
    use nyaterm_core::terminal_macro::TerminalMacro;

    use super::script_bindings_are_complete;
    use crate::features::commands::terminal_scripts::{
        ScriptTarget,
        ui_state::{BindingChoice, BindingValue, ScriptBindingRow, ScriptRunPrompt},
    };

    #[test]
    fn run_form_requires_a_valid_target_and_batch_concurrency() {
        let mut prompt = ScriptRunPrompt {
            document: TerminalMacro::new_script("script".into(), "Test".into(), "sleep(1);".into()),
            rows: Vec::new(),
            batch: false,
            batch_alias: None,
            program: None,
            concurrency: "4".into(),
            target_query: String::new(),
        };
        assert!(script_bindings_are_complete(&prompt));
        prompt.rows.push(ScriptBindingRow {
            requirement: BindingRequirement {
                alias: "target".into(),
                kind: BindingKind::Session,
            },
            choices: (0..2)
                .map(|id| BindingChoice {
                    label: format!("session-{id}"),
                    value: BindingValue::Target(ScriptTarget::Existing {
                        session_id: id.to_string(),
                        instance: 1,
                    }),
                })
                .collect(),
            selected: None,
            batch_selected: BTreeSet::new(),
        });
        assert!(!script_bindings_are_complete(&prompt));
        prompt.rows[0].selected = Some(0);
        assert!(script_bindings_are_complete(&prompt));
        prompt.rows[0].selected = Some(2);
        assert!(!script_bindings_are_complete(&prompt));
        prompt.batch = true;
        prompt.batch_alias = Some("target".into());
        assert!(!script_bindings_are_complete(&prompt));
        prompt.rows[0].batch_selected.insert(1);
        assert!(script_bindings_are_complete(&prompt));
        // Filtering hides rows without removing the user's chosen target.
        prompt.target_query = "no matching sessions".into();
        assert!(script_bindings_are_complete(&prompt));
        for value in ["", "0", "17", "four"] {
            prompt.concurrency = value.into();
            assert!(!script_bindings_are_complete(&prompt));
        }
        prompt.concurrency = "16".into();
        assert!(script_bindings_are_complete(&prompt));
        prompt.rows[0].batch_selected.insert(2);
        assert!(!script_bindings_are_complete(&prompt));
    }
}
