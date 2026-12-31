use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable};

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};

impl NyaTermApp {
    pub(in crate::features) fn script_runs_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let selected = self
            .commands
            .scripts
            .ui
            .selected_run
            .filter(|id| self.commands.scripts.runs.iter().any(|run| run.id == *id))
            .or_else(|| self.commands.scripts.runs.last().map(|run| run.id));
        let has_active =
            !self.commands.scripts.active.is_empty() || self.commands.scripts.ui.batch.is_some();
        let summary = self.commands.scripts.ui.batch_summary();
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
                batch.schedule.queued().len()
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
            body = body.child(scripts::run_list(
                palette,
                self.commands
                    .scripts
                    .runs
                    .iter()
                    .rev()
                    .map(|run| scripts::RunRow {
                        id: run.id,
                        document_name: run.document_name.clone(),
                        target_label: run.target_label.clone(),
                        status: run.status.clone(),
                        step: run.step,
                    }),
                selected,
                script_handler(cx),
            ));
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

use nyaterm_commands_gpui::scripts::{self, ScriptAction, script_status_label};
fn script_handler(cx: &Context<NyaTermApp>) -> scripts::Handler {
    let weak = cx.weak_entity();
    std::rc::Rc::new(move |action, cx| {
        if let ScriptAction::Select(id) = action {
            let _ = weak.update(cx, |app, cx| {
                if app.commands.scripts.runs.iter().any(|run| run.id == id) {
                    app.commands.scripts.ui.selected_run = Some(id);
                    cx.notify();
                }
            });
        }
    })
}
