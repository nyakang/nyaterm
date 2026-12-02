use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb, rgba};
use nyaterm_automation_runtime::syntax::BindingKind;
use nyaterm_ui::{NyaCheckbox, NyaInputShell, NyaScrollable, NyaSelectOption};
use rust_i18n::t;

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};
use crate::widgets::small_button;

impl NyaTermApp {
    pub(in crate::features) fn terminal_script_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let mut content = div().flex().flex_col().gap_3();
        if self.commands.scripts.ui.pending.is_some() {
            content = content.child(self.script_bindings_view(cx));
        } else {
            if self.commands.scripts.ui.editor.is_some() {
                content = content.child(self.script_editor_view(cx));
            }
            content = content.child(self.script_runs_view(cx));
        }
        let status = self.commands.scripts.ui.status.clone();
        div()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("script-dialog")
                    .occlude()
                    .w(px((self.shell.viewport_size().0 - 32.).clamp(280., 1040.)))
                    .max_h(px((self.shell.viewport_size().1 - 64.).max(180.)))
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.bg))
                    .text_color(rgb(palette.text))
                    .text_sm()
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .child("NyaScript")
                            .child(div().flex_1())
                            .child(small_button(
                                palette,
                                "script-library",
                                t!("macro.title"),
                                cx.listener(|this, _, window, cx| {
                                    this.close_script_panel(window, cx);
                                    this.open_terminal_macros(cx);
                                }),
                            ))
                            .child(small_button(
                                palette,
                                "script-close",
                                t!("macro.close"),
                                cx.listener(|this, _, window, cx| {
                                    this.close_script_panel(window, cx)
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("script-dialog-content")
                            .min_h_0()
                            .flex_1()
                            .p_4()
                            .overflow_y_scrollbar()
                            .child(content),
                    )
                    .child(div().px_4().py_2().text_xs().child(status)),
            )
            .into_any_element()
    }

    fn script_editor_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let editor = self
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .expect("script editor");
        let name = editor.document.name.clone();
        let description = editor.document.description.clone();
        let category = editor
            .document
            .category_id
            .clone()
            .unwrap_or_else(|| "uncategorized".into());
        let source = editor.source.clone();
        let dirty = editor.dirty;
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
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(name_input))
                    .child(div().w(px(220.)).child(category_select)),
            )
            .child(description_input)
            .child(
                div().w_full().child(
                    NyaInputShell::new("script-source", &source)
                        .multi_line()
                        .height(px(300.)),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(small_button(
                        palette,
                        "script-save",
                        t!("macro.save"),
                        cx.listener(|this, _, _, cx| this.save_terminal_script(cx)),
                    ))
                    .child(small_button(
                        palette,
                        "script-check",
                        t!("script.check"),
                        cx.listener(|this, _, _, cx| this.check_script_editor(false, cx)),
                    ))
                    .child(small_button(
                        palette,
                        "script-run",
                        t!("macro.run"),
                        cx.listener(|this, _, _, cx| this.check_script_editor(true, cx)),
                    ))
                    .when(dirty, |row| row.child(t!("script.unsaved"))),
            )
            .into_any_element()
    }

    fn script_bindings_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let prompt = self
            .commands
            .scripts
            .ui
            .pending
            .as_ref()
            .expect("script bindings");
        let batch = prompt.batch;
        let has_batch_target = prompt.rows.iter().any(|row| {
            row.requirement.alias == "target" && row.requirement.kind != BindingKind::Secret
        });
        let concurrency = prompt.concurrency.clone();
        let document_name = prompt.document.name.clone();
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
        let mut form = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(document_name)
            .child(t!("script.bindingsHelp"));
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
        }
        for (index, (requirement, labels, selected, selected_many)) in rows.into_iter().enumerate()
        {
            let caption = format!(
                "{} · {}",
                requirement.alias,
                match requirement.kind {
                    BindingKind::Connection => t!("script.connection").into_owned(),
                    BindingKind::Session => t!("script.session").into_owned(),
                    BindingKind::Secret => t!("script.credential").into_owned(),
                }
            );
            form = form.child(caption);
            if batch && requirement.alias == "target" && requirement.kind != BindingKind::Secret {
                let mut choices = div().flex().flex_col().gap_1();
                for (choice, label) in labels.into_iter().enumerate() {
                    choices = choices.child(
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
                    );
                }
                form = form.child(choices);
            } else {
                form = form.child(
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
        }
        if batch {
            form = form
                .child(t!("script.concurrency"))
                .child(self.text_input_box(
                    "script.concurrency",
                    &concurrency,
                    TextInputSetup::default(),
                    cx,
                ));
        }
        form.child(
            div()
                .flex()
                .gap_2()
                .child(small_button(
                    palette,
                    "script-bind-run",
                    t!("macro.run"),
                    cx.listener(|this, _, _, cx| this.submit_script_bindings(cx)),
                ))
                .child(small_button(
                    palette,
                    "script-bind-cancel",
                    t!("macro.cancel"),
                    cx.listener(|this, _, _, cx| {
                        this.commands.scripts.ui.pending = None;
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
    }

    fn script_runs_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let selected = self
            .commands
            .scripts
            .ui
            .selected_run
            .or_else(|| self.commands.scripts.runs.last().map(|r| r.id));
        let rows = self
            .commands
            .scripts
            .runs
            .iter()
            .map(|r| {
                (
                    r.id,
                    r.document_name.clone(),
                    r.target_label.clone(),
                    r.status.clone(),
                    r.paused,
                    r.step,
                    r.finished,
                )
            })
            .collect::<Vec<_>>();
        let mut list = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(t!("script.runs"))
                .child(div().flex_1())
                .child(small_button(
                    palette,
                    "script-stop-all",
                    t!("script.stopAll"),
                    cx.listener(|this, _, _, cx| this.stop_all_terminal_scripts(cx)),
                )),
        );
        if let Some(batch) = &self.commands.scripts.ui.batch {
            list = list.child(format!("{}: {}", t!("script.queued"), batch.queued.len()));
        }
        let summary = &self.commands.scripts.ui.batch_summary;
        if summary.total > 0 {
            list = list.child(format!(
                "{}: {} · {}: {} · {}: {} · {}: {}",
                t!("script.total"),
                summary.total,
                t!("script.succeeded"),
                summary.succeeded,
                t!("script.failed"),
                summary.failed,
                t!("script.cancelled"),
                summary.cancelled
            ));
        }
        for (id, name, target, status, paused, step, finished) in rows {
            let status = script_status_label(&status);
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(format!(
                        "{name} · {target} · {status} · {} {step}",
                        t!("script.line")
                    )))
                    .child(small_button(
                        palette,
                        format!("script-log-{id}"),
                        t!("script.logs"),
                        cx.listener(move |this, _, _, cx| {
                            this.commands.scripts.ui.selected_run = Some(id);
                            cx.notify();
                        }),
                    ))
                    .when(!finished, |row| {
                        row.child(small_button(
                            palette,
                            format!("script-pause-{id}"),
                            if paused {
                                t!("macro.resume")
                            } else {
                                t!("macro.pause")
                            },
                            cx.listener(move |this, _, _, cx| {
                                this.pause_terminal_script(id, !paused, cx)
                            }),
                        ))
                        .child(small_button(
                            palette,
                            format!("script-stop-{id}"),
                            t!("macro.stop"),
                            cx.listener(move |this, _, _, cx| this.stop_terminal_script(id, cx)),
                        ))
                    }),
            );
        }
        if let Some(id) = selected
            && let Some(run) = self.commands.scripts.runs.iter().find(|r| r.id == id)
        {
            for (task_id, task) in &run.tasks {
                list = list.child(div().text_xs().child(format!(
                    "{} {task_id} · {} · {} {}:{}",
                    t!("script.task"),
                    script_status_label(&task.status),
                    t!("script.line"),
                    task.line,
                    task.column
                )));
            }
            let logs = run.logs.iter().cloned().collect::<Vec<_>>();
            list = list
                .child(
                    div()
                        .id("script-run-log")
                        .h(px(180.))
                        .w_full()
                        .overflow_y_scrollbar()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_xs()
                                .children(logs.into_iter().map(|text| div().child(text))),
                        ),
                )
                .child(small_button(
                    palette,
                    "script-export-log",
                    t!("script.exportLog"),
                    cx.listener(move |this, _, _, cx| this.export_script_run_log(id, cx)),
                ));
        }
        list.into_any_element()
    }

    fn export_script_run_log(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(run) = self.commands.scripts.runs.iter().find(|r| r.id == id) else {
            return;
        };
        let text = run.logs.iter().cloned().collect::<Vec<_>>().join("\n");
        let picker = cx.prompt_for_new_path(self.runtime.config_dir(), Some("nyascript-run.txt"));
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            let job = scheduler.submit_task("script-log-export", move |_| {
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
