//! Immutable runbook presentation. Desktop owns targets, authorization and writes.
use gpui::{App, IntoElement, Window, div, prelude::*, px};
use nyaterm_core::terminal::script::{ScriptEnvironment, ScriptLanguage};
use nyaterm_ui::text::NyaCodeBlockActions;
use nyaterm_ui::{NyaButton, NyaDropdownMenu, NyaMenuItem, NyaScrollable as _};
use rust_i18n::t;
use std::sync::Arc;

#[derive(Clone)]
pub struct Target {
    pub key: String,
    pub label: String,
}
#[derive(Clone, Default)]
pub struct RunbookView {
    pub targets: Vec<Target>,
    pub selected_label: Option<String>,
    pub selected_key: Option<String>,
    pub selected_available: bool,
    pub insert_available: bool,
    pub multiline_insert_available: bool,
    pub selected_error: Option<String>,
    pub pending: Option<Review>,
    pub feedback: Option<String>,
    pub can_visit: bool,
}
#[derive(Clone)]
pub struct Review {
    pub target: String,
    pub source: String,
    pub environment: Option<ScriptEnvironment>,
    pub interpreter: Option<String>,
    pub reason: String,
}
pub enum RunbookAction {
    Select(String),
    Run {
        code: String,
        language: String,
        target: Option<String>,
        insert: bool,
    },
    Environment(ScriptEnvironment),
    Confirm,
    Cancel,
    Visit,
}
pub type RunbookHandler = Arc<dyn Fn(RunbookAction, &mut Window, &mut App) + Send + Sync>;

pub fn controls(view: &RunbookView, handler: RunbookHandler) -> gpui::AnyElement {
    let label = view.selected_label.clone().unwrap_or_else(|| {
        if view.targets.is_empty() {
            t!("notes.runNoSessions").to_string()
        } else {
            t!("notes.runChooseTarget").to_string()
        }
    });
    let select = handler.clone();
    let mut root = div().flex().flex_col().gap_2().px_3().py_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(t!("notes.runTarget").to_string())
            .child(
                NyaDropdownMenu::new("note-target")
                    .label(label)
                    .disabled(view.targets.is_empty())
                    .items(view.targets.iter().map(|target| {
                        let handler = select.clone();
                        let key = target.key.clone();
                        NyaMenuItem::action(target.label.clone()).on_click(move |_, window, cx| {
                            handler(RunbookAction::Select(key.clone()), window, cx)
                        })
                    })),
            )
            .when(
                view.selected_label.is_some() && !view.selected_available,
                |row| {
                    row.child(
                        view.selected_error
                            .clone()
                            .unwrap_or_else(|| t!("notes.runTargetUnavailable").to_string()),
                    )
                },
            ),
    );
    if view.targets.is_empty() {
        root = root.child(t!("notes.runOpenTerminal").to_string());
    }
    if let Some(review) = &view.pending {
        let environment = handler.clone();
        let confirm = handler.clone();
        let cancel = handler.clone();
        let label = review
            .environment
            .map(environment_label)
            .unwrap_or_else(|| t!("notes.runChooseShell").to_string());
        root = root.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .border_1()
                .rounded_md()
                .child(format!("{}: {}", t!("notes.runTarget"), review.target))
                .child(review.reason.clone())
                .child(t!("notes.runChildShell").to_string())
                .child(
                    NyaDropdownMenu::new("note-run-environment")
                        .label(label)
                        .items(
                            [
                                ScriptEnvironment::Posix,
                                ScriptEnvironment::Fish,
                                ScriptEnvironment::PowerShell,
                            ]
                            .into_iter()
                            .map(|env| {
                                let handler = environment.clone();
                                NyaMenuItem::action(environment_label(env)).on_click(
                                    move |_, window, cx| {
                                        handler(RunbookAction::Environment(env), window, cx)
                                    },
                                )
                            }),
                        ),
                )
                .when(
                    review.environment.is_some() && review.interpreter.is_none(),
                    |row| row.child(t!("notes.runUnsupportedShell").to_string()),
                )
                .when_some(review.interpreter.clone(), |row, interpreter| {
                    row.child(format!("{}: {interpreter}", t!("notes.runInterpreter")))
                })
                .child(
                    div()
                        .max_h(px(160.))
                        .overflow_y_scrollbar()
                        .child(review.source.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            NyaButton::new("note-run-cancel", t!("common.cancel"))
                                .small()
                                .on_click(move |_, w, cx| cancel(RunbookAction::Cancel, w, cx)),
                        )
                        .child(
                            NyaButton::new("note-run-confirm", t!("notes.runConfirm"))
                                .small()
                                .disabled(review.interpreter.is_none())
                                .on_click(move |_, w, cx| confirm(RunbookAction::Confirm, w, cx)),
                        ),
                ),
        );
    }
    if let Some(feedback) = &view.feedback {
        root = root.child(div().flex().gap_2().child(feedback.clone()).when(
            view.can_visit,
            |row| {
                row.child(
                    NyaButton::new("note-visit-terminal", t!("notes.runVisit"))
                        .small()
                        .on_click(move |_, w, cx| handler(RunbookAction::Visit, w, cx)),
                )
            },
        ));
    }
    root.into_any_element()
}
fn environment_label(environment: ScriptEnvironment) -> String {
    match environment {
        ScriptEnvironment::Posix => "POSIX (sh / bash / zsh)",
        ScriptEnvironment::Fish => "Fish",
        ScriptEnvironment::PowerShell => "PowerShell",
    }
    .into()
}

pub fn code_actions(view: RunbookView, handler: RunbookHandler) -> NyaCodeBlockActions {
    Arc::new(move |block, _, _| {
        let code = block.code().to_string();
        let language = block
            .lang()
            .map(|lang| lang.to_string())
            .unwrap_or_default();
        let executable = ScriptLanguage::parse(&language).is_some();
        let insertion_allowed = view.insert_available
            && (!code.contains(['\r', '\n', '\t']) || view.multiline_insert_available);
        let span = block.span.map(|span| span.start).unwrap_or_default();
        let run_target = view.selected_key.clone();
        let insert_target = view.selected_key.clone();
        let run = handler.clone();
        let run_code = code.clone();
        let run_language = language.clone();
        let insert = handler.clone();
        let insert_code = code.clone();
        let insert_language = language.clone();
        let mut row = div().flex().items_center().gap_1().child(language.clone());
        if executable {
            row = row
                .child(
                    NyaButton::new(format!("note-run-{span}"), t!("notes.run"))
                        .small()
                        .disabled(!view.selected_available || view.pending.is_some())
                        .tooltip(
                            view.selected_label
                                .clone()
                                .unwrap_or_else(|| t!("notes.runChooseTarget").to_string()),
                        )
                        .on_click(move |_, w, cx| {
                            run(
                                RunbookAction::Run {
                                    code: run_code.clone(),
                                    language: run_language.clone(),
                                    target: run_target.clone(),
                                    insert: false,
                                },
                                w,
                                cx,
                            )
                        }),
                )
                .child(
                    NyaDropdownMenu::new(format!("note-run-target-{span}"))
                        .label("▾")
                        .disabled(view.targets.is_empty() || view.pending.is_some())
                        .items(view.targets.iter().map(|target| {
                            let handler = handler.clone();
                            let code = code.clone();
                            let language = language.clone();
                            let key = target.key.clone();
                            NyaMenuItem::action(format!("{} {}", t!("notes.runTo"), target.label))
                                .on_click(move |_, w, cx| {
                                    handler(
                                        RunbookAction::Run {
                                            code: code.clone(),
                                            language: language.clone(),
                                            target: Some(key.clone()),
                                            insert: false,
                                        },
                                        w,
                                        cx,
                                    )
                                })
                        })),
                )
                .child(
                    NyaButton::new(format!("note-insert-{span}"), t!("notes.runInsert"))
                        .small()
                        .disabled(!insertion_allowed || view.pending.is_some())
                        .on_click(move |_, w, cx| {
                            insert(
                                RunbookAction::Run {
                                    code: insert_code.clone(),
                                    language: insert_language.clone(),
                                    target: insert_target.clone(),
                                    insert: true,
                                },
                                w,
                                cx,
                            )
                        }),
                );
        }
        row.child(
            NyaButton::new(format!("note-copy-{span}"), t!("menu.copy"))
                .small()
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.clone()))
                }),
        )
        .into_any_element()
    })
}
