//! Immutable runbook presentation. Desktop owns targets, authorization and writes.
use gpui::{App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_core::terminal::script::{ScriptEnvironment, ScriptLanguage};
use nyaterm_ui::icons::mono_icon;
use nyaterm_ui::text::{
    NyaCodeBlockActions, NyaCodeBlockDecoration, NyaCodeBlockPresentation, NyaCodeBlockPresenter,
};
use std::ops::Range;

pub type CommandGrouping =
    Arc<dyn Fn(ScriptLanguage, &str) -> Option<Vec<Range<usize>>> + Send + Sync>;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaIconButton, NyaMenuItem, NyaScrollable as _,
    NyaTooltip, ThemePalette,
};
use rust_i18n::t;
use std::sync::Arc;

#[derive(Clone)]
pub struct Target {
    pub key: String,
    pub label: String,
    pub details: String,
    pub environment: Option<ScriptEnvironment>,
    pub available: bool,
    pub insert_available: bool,
    pub multiline_insert_available: bool,
}
#[derive(Clone, Default)]
pub struct RunbookView {
    pub command_groups: Option<CommandGrouping>,
    pub targets: Vec<Target>,
    pub selected_label: Option<String>,
    pub selected_details: Option<String>,
    pub selected_key: Option<String>,
    pub selected_available: bool,
    pub insert_available: bool,
    pub multiline_insert_available: bool,
    pub selected_error: Option<String>,
    pub selected_environment: Option<ScriptEnvironment>,
    pub pending: Option<Review>,
    pub feedback: Option<String>,
    pub feedback_details: Option<String>,
    pub can_visit: bool,
}
#[derive(Clone)]
pub struct Review {
    pub target: String,
    pub target_details: String,
    pub source: String,
    pub environment: Option<ScriptEnvironment>,
    pub interpreter: Option<String>,
    pub reason: String,
}
pub enum RunbookAction {
    Select(String),
    ClearTarget,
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

/// A conservative visibility hint, not execution authorization. Track the outer
/// fence so examples containing another fence do not expose execution controls.
pub fn has_executable_code(markdown: &str) -> bool {
    let mut fence: Option<(u8, usize)> = None;
    for line in markdown.lines() {
        let line = line.trim_start().trim_start_matches('>').trim_start();
        let line = ["- ", "+ ", "* "]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix))
            .unwrap_or(line)
            .trim_start();
        let bytes = line.as_bytes();
        let Some(&marker @ (b'`' | b'~')) = bytes.first() else {
            continue;
        };
        let count = bytes.iter().take_while(|&&ch| ch == marker).count();
        if count < 3 {
            continue;
        }
        let rest = line[count..].trim();
        if let Some((open, length)) = fence {
            if open == marker && count >= length && rest.is_empty() {
                fence = None;
            }
        } else {
            if ScriptLanguage::parse(rest.split_whitespace().next().unwrap_or_default()).is_some() {
                return true;
            }
            fence = Some((marker, count));
        }
    }
    false
}

/// The execution context belongs to the toolbar, never the document flow.
pub fn target_selector(
    view: &RunbookView,
    handler: RunbookHandler,
    palette: ThemePalette,
    compact: bool,
) -> gpui::AnyElement {
    let label = view.selected_label.clone().unwrap_or_else(|| {
        if view.targets.is_empty() {
            t!("notes.runNoSessions").to_string()
        } else {
            t!("notes.runChooseTarget").to_string()
        }
    });
    let tooltip = format!(
        "{}: {}{}",
        t!("notes.runTarget"),
        view.selected_details.as_deref().unwrap_or(&label),
        view.selected_error
            .as_ref()
            .map(|error| format!("\n{error}"))
            .unwrap_or_else(|| if view.targets.is_empty() {
                format!("\n{}", t!("notes.runOpenTerminal"))
            } else {
                String::new()
            })
    );
    let color = if view.selected_label.is_some() && !view.selected_available {
        palette.warning
    } else if view.selected_available {
        palette.text
    } else {
        palette.text_muted
    };
    let content = div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .child(mono_icon("icons/conn/terminal.svg", rgb(color).into(), 14.))
        .when(!compact, |row| {
            row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .text_color(rgb(color))
                    .child(label.clone()),
            )
        })
        .child(mono_icon(
            "icons/chevron-down.svg",
            rgb(palette.text_muted).into(),
            12.,
        ));
    div()
        .debug_selector(|| "note-target-selector".into())
        .w(px(if compact { 44. } else { 160. }))
        .flex_shrink_0()
        .child(
            NyaDropdownMenu::new("note-target")
                .content(content)
                .tooltip(tooltip)
                .max_width(px(480.))
                .max_height(px(320.))
                .scrollable(true)
                .disabled(
                    view.pending.is_some()
                        || (view.targets.is_empty() && view.selected_key.is_none()),
                )
                .items_dynamic({
                    let view = view.clone();
                    move |_, _| target_items(&view, &handler)
                }),
        )
        .into_any_element()
}

fn target_items(view: &RunbookView, handler: &RunbookHandler) -> Vec<NyaMenuItem> {
    let mut items: Vec<_> = view
        .targets
        .iter()
        .map(|target| {
            let handler = handler.clone();
            let key = target.key.clone();
            NyaMenuItem::action(target.label.clone())
                .checked(view.selected_key.as_ref() == Some(&key))
                .on_click(move |_, window, cx| {
                    handler(RunbookAction::Select(key.clone()), window, cx)
                })
        })
        .collect();
    if view.selected_key.is_some() {
        if !items.is_empty() {
            items.push(NyaMenuItem::separator());
        }
        let handler = handler.clone();
        items.push(
            NyaMenuItem::action(t!("notes.runClearTarget"))
                .disabled(view.pending.is_some())
                .on_click(move |_, window, cx| handler(RunbookAction::ClearTarget, window, cx)),
        );
    }
    items
}

pub fn controls(
    view: &RunbookView,
    handler: RunbookHandler,
    palette: ThemePalette,
) -> gpui::AnyElement {
    let mut root = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted));
    if let Some(review) = &view.pending {
        let target_details = review.target_details.clone();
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
                .child(
                    div()
                        .id("note-review-target")
                        .min_w_0()
                        .truncate()
                        .child(format!("{}: {}", t!("notes.runTarget"), review.target))
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(target_details.clone()).build(window, cx)
                        }),
                )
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
                                ScriptEnvironment::RouterOs,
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
        let tooltip = view
            .feedback_details
            .clone()
            .unwrap_or_else(|| feedback.clone());
        root = root.child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("note-run-feedback")
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(feedback.clone())
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(tooltip.clone()).build(window, cx)
                        }),
                )
                .when(view.can_visit, |row| {
                    row.child(
                        div().flex_shrink_0().child(
                            NyaButton::new("note-visit-terminal", t!("notes.runVisit"))
                                .small()
                                .on_click(move |_, w, cx| handler(RunbookAction::Visit, w, cx)),
                        ),
                    )
                }),
        );
    }
    root.into_any_element()
}
fn environment_label(environment: ScriptEnvironment) -> String {
    match environment {
        ScriptEnvironment::Posix => "POSIX (sh / bash / zsh)",
        ScriptEnvironment::Fish => "Fish",
        ScriptEnvironment::PowerShell => "PowerShell",
        ScriptEnvironment::RouterOs => "RouterOS",
    }
    .into()
}

fn action_item(
    label: String,
    code: &str,
    language: &str,
    target: Option<String>,
    insert: bool,
    enabled: bool,
    handler: &RunbookHandler,
) -> NyaMenuItem {
    let handler = handler.clone();
    let code = code.to_string();
    let language = language.to_string();
    NyaMenuItem::action(label)
        .disabled(!enabled)
        .on_click(move |_, w, cx| {
            handler(
                RunbookAction::Run {
                    code: code.clone(),
                    language: language.clone(),
                    target: target.clone(),
                    insert,
                },
                w,
                cx,
            )
        })
}

fn run_menu(
    view: &RunbookView,
    code: &str,
    language: &str,
    handler: &RunbookHandler,
) -> Vec<NyaMenuItem> {
    let multiline = code.contains(['\r', '\n', '\t']);
    let idle = view.pending.is_none();
    let mut items = vec![
        NyaMenuItem::label(format!(
            "{} · {}",
            t!("notes.runTarget"),
            view.selected_label
                .as_deref()
                .unwrap_or(&t!("notes.runChooseTarget"))
        )),
        action_item(
            t!("notes.run").to_string(),
            code,
            language,
            view.selected_key.clone(),
            false,
            idle && view.selected_available,
            handler,
        ),
        action_item(
            t!("notes.runInsert").to_string(),
            code,
            language,
            view.selected_key.clone(),
            true,
            idle && view.insert_available && (!multiline || view.multiline_insert_available),
            handler,
        ),
    ];
    let others: Vec<_> = view
        .targets
        .iter()
        .filter(|target| Some(&target.key) != view.selected_key.as_ref())
        .collect();
    if !others.is_empty() {
        items.push(NyaMenuItem::separator());
        for (label, insert) in [
            ("notes.runOtherTarget", false),
            ("notes.insertOtherTarget", true),
        ] {
            let targets = others
                .iter()
                .map(|target| {
                    action_item(
                        target.label.clone(),
                        code,
                        language,
                        Some(target.key.clone()),
                        insert,
                        idle && if insert {
                            target.insert_available
                                && (!multiline || target.multiline_insert_available)
                        } else {
                            target.available
                        },
                        handler,
                    )
                })
                .collect();
            items.push(
                NyaMenuItem::submenu(t!(label), targets)
                    .submenu_max_height(px(320.))
                    .submenu_scrollable(true),
            );
        }
    }
    items
}

fn run_tooltip(view: &RunbookView, language: &str) -> String {
    if let Some(error) = &view.selected_error {
        return error.clone();
    }
    let Some(target) = view
        .selected_details
        .as_ref()
        .or(view.selected_label.as_ref())
    else {
        return t!("notes.runChooseTarget").to_string();
    };
    let interpreter = ScriptLanguage::parse(language)
        .map(|language| match view.selected_environment {
            Some(environment) => language.interpreter(environment).to_string(),
            None if language == ScriptLanguage::Python => t!("notes.runPythonUnknown").to_string(),
            None => language.interpreter(ScriptEnvironment::Posix).to_string(),
        })
        .unwrap_or_else(|| language.to_string());
    format!(
        "{}: {target}\n{}: {interpreter}\n{}\n{}",
        t!("notes.runTarget"),
        t!("notes.runInterpreter"),
        t!("notes.runChildShell"),
        t!("notes.runSendHint"),
    )
}

fn code_actions(
    view: RunbookView,
    handler: RunbookHandler,
    palette: ThemePalette,
) -> NyaCodeBlockActions {
    Arc::new(move |block, window, _| {
        let code = block.code().to_string();
        let language = block
            .lang()
            .map(|lang| lang.to_string())
            .unwrap_or_default();
        let executable = ScriptLanguage::parse(&language).is_some();
        let span = block.span.map(|span| span.start).unwrap_or_default();
        let run_target = view.selected_key.clone();
        let run = handler.clone();
        let run_code = code.clone();
        let run_language = language.clone();
        let mut row = div()
            .debug_selector(move || format!("note-code-actions-{span}"))
            .flex()
            .items_center()
            .gap_1()
            .w_full()
            .pb_2()
            .mb_3()
            .border_b_1()
            .border_color(rgb(palette.border).opacity(0.5))
            .min_h(px(28.))
            .font_family(window.text_style().font_family.clone())
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(palette.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .mr_1()
                    .child(language.clone()),
            );
        if executable {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .debug_selector(move || format!("note-run-all-{span}"))
                            .child(
                                NyaButton::new(format!("note-run-{span}"), t!("notes.runAll"))
                                    .icon("icons/play.svg")
                                    .variant(NyaButtonVariant::Ghost)
                                    .compact()
                                    .height(px(22.))
                                    .radius(px(3.))
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .disabled(!view.selected_available || view.pending.is_some())
                                    .tooltip(run_tooltip(&view, &language))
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
                            ),
                    )
                    .child(
                        div().w(px(24.)).child(
                            NyaDropdownMenu::new(format!("note-run-target-{span}"))
                                .icon("icons/chevron-down.svg")
                                .icon_size(px(12.))
                                .tooltip(t!("notes.runTo"))
                                .max_width(px(480.))
                                .disabled(view.targets.is_empty() || view.pending.is_some())
                                .items_dynamic({
                                    let view = view.clone();
                                    let code = code.clone();
                                    let language = language.clone();
                                    let handler = handler.clone();
                                    move |_, _| run_menu(&view, &code, &language, &handler)
                                }),
                        ),
                    ),
            );
        }
        row.child(
            NyaIconButton::new(format!("note-copy-{span}"), "icons/copy.svg")
                .size(px(24.))
                .icon_size(px(14.))
                .color(rgb(palette.text_muted))
                .tooltip(t!("menu.copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.clone()))
                }),
        )
        .into_any_element()
    })
}

/// The preview retains one selectable text block; decorations carry no text.
pub fn code_presentation(
    view: RunbookView,
    handler: RunbookHandler,
    palette: ThemePalette,
) -> NyaCodeBlockPresenter {
    let header = code_actions(view.clone(), handler.clone(), palette);
    Arc::new(move |block, window, cx| {
        let code = block.code();
        let language = block.lang().unwrap_or_default();
        let groups = ScriptLanguage::parse(&language)
            .and_then(|language| match &view.command_groups {
                Some(group) => group(language, &code),
                None => nyaterm_core::terminal::script::commands::command_ranges(language, &code),
            })
            .unwrap_or_default();
        let span = block.span.map(|span| span.start).unwrap_or_default();
        let enabled = view.selected_available && view.pending.is_none();
        let decorations = groups
            .iter()
            .map(|range| {
                let start = range.start;
                let focus = window
                    .use_keyed_state(format!("note-command-focus-{span}-{start}"), cx, |_, cx| {
                        cx.focus_handle()
                    })
                    .read(cx)
                    .clone();
                let focused = focus.contains_focused(window, cx);
                let command = code[range.clone()].to_string();
                let run = handler.clone();
                let language = language.to_string();
                let target = view.selected_key.clone();
                let tooltip = run_tooltip(&view, &language);
                NyaCodeBlockDecoration::new(
                    range.clone(),
                    div()
                        .id(format!("note-command-{span}-{start}"))
                        .debug_selector(move || format!("note-command-{span}-{start}"))
                        .track_focus(&focus)
                        .group("note-command")
                        .size_full()
                        .rounded(px(5.))
                        .flex()
                        .when(enabled && focused, |row| row.bg(rgb(palette.hover)))
                        .when(enabled, |row| {
                            row.hover(move |style| style.bg(rgb(palette.hover)))
                        })
                        .child(
                            div()
                                .w(px(28.))
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(
                                    NyaIconButton::new(
                                        format!("note-command-run-{span}-{start}"),
                                        "icons/play.svg",
                                    )
                                    .size(px(20.))
                                    .icon_size(px(12.))
                                    .content(
                                        gpui::svg()
                                            .path("icons/play.svg")
                                            .size(px(12.))
                                            .text_color(rgb(if enabled && focused {
                                                palette.accent
                                            } else {
                                                palette.text_muted
                                            }))
                                            .when(enabled, |icon| {
                                                icon.group_hover("note-command", move |style| {
                                                    style.text_color(rgb(palette.accent))
                                                })
                                            }),
                                    )
                                    .disabled(!enabled)
                                    .tooltip(tooltip)
                                    .on_click(
                                        move |_, w, cx| {
                                            run(
                                                RunbookAction::Run {
                                                    code: command.clone(),
                                                    language: language.clone(),
                                                    target: target.clone(),
                                                    insert: false,
                                                },
                                                w,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                                .when(code[range.clone()].contains(['\r', '\n']), |gutter| {
                                    gutter.child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .w(px(1.))
                                            .mb_1()
                                            .bg(rgb(if enabled && focused {
                                                palette.accent
                                            } else {
                                                palette.border
                                            }))
                                            .when(enabled, |line| {
                                                line.group_hover("note-command", move |style| {
                                                    style.bg(rgb(palette.accent))
                                                })
                                            }),
                                    )
                                }),
                        ),
                )
            })
            .collect();
        Some(
            NyaCodeBlockPresentation::new()
                .with_header(header(block, window, cx))
                .with_gutter_width(px(if groups.is_empty() { 0. } else { 28. }))
                .with_decorations(decorations),
        )
    })
}

#[cfg(test)]
mod tests;
