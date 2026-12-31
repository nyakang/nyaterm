use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{AnyElement, Context, IntoElement, Subscription, div, prelude::*, px, rgb};
use nyaterm_core::AiMessageRole;
use nyaterm_i18n::t;
use nyaterm_ui::notification::{NyaNotificationKind, NyaNotificationWindowExt as _};
use nyaterm_ui::text::{
    NyaSelectableCode, NyaTextFormat, NyaTextScope, NyaTextState, NyaTextStyle,
};
use nyaterm_ui::{NyaContextMenu, NyaIconButton, NyaMarkdown, NyaMenuItem, NyaSelectableText};

use super::components::ai_command_target_label;
use super::messages::{command_heading, localized_risk, text_preview};

mod order;
use super::transcript::AiTranscriptRow;
use super::{AiPanel, AiPanelSnapshot};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum TextOwner {
    Message(String),
    Step(u64),
    Command(String),
    Approval(String),
    Run(String),
}

type TextKey = (TextOwner, String);

pub(super) struct TextEntry {
    source: String,
    pub(super) state: NyaTextState,
    format: NyaTextFormat,
    visible: bool,
    _layout_subscription: Subscription,
}

#[derive(Default)]
pub(super) struct TranscriptTextCache {
    context: Option<(String, Option<String>, Option<String>)>,
    pub scope: NyaTextScope,
    pub(super) entries: HashMap<TextKey, TextEntry>,
    pub reset_selection: bool,
    rows: HashMap<TextOwner, Vec<usize>>,
}

#[derive(Clone)]
pub(super) struct CodeTarget {
    chat: String,
    message: String,
    terminal: Option<String>,
    instance: Option<u64>,
}

impl CodeTarget {
    pub(super) fn new(snapshot: &AiPanelSnapshot, message: String) -> Self {
        Self {
            chat: snapshot.current_ai_session_id.clone(),
            message,
            terminal: snapshot.owner_terminal_id.clone(),
            instance: snapshot.owner_instance,
        }
    }

    pub(super) fn apply(
        &self,
        app: &mut crate::features::NyaTermApp,
        code: &str,
        handoff: bool,
        window: &mut gpui::Window,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let failed = |window: &mut gpui::Window, cx: &mut gpui::App| {
            window.notify_operation(
                "ai-code",
                NyaNotificationKind::Error,
                t!("ai.notSent").to_string(),
                cx,
            );
        };
        let (Some(id), Some(instance)) = (&self.terminal, self.instance) else {
            return failed(window, cx);
        };
        let messages = app.ai.chat_messages();
        let Some(index) = messages
            .iter()
            .position(|m| m.id == self.message && m.role == AiMessageRole::Assistant)
        else {
            return failed(window, cx);
        };
        if app.security.screen_locked()
            || app.ai.chat_session_id() != self.chat
            || app.ai.chat_or_agent_is_running()
            || app.session.active_id() != Some(id.as_str())
            || app.session.input_instance(id) != Some(instance)
            || app.ai_effective_target_session_ids().as_slice() != std::slice::from_ref(id)
        {
            return failed(window, cx);
        }
        if handoff {
            let question = messages[..index]
                .iter()
                .rev()
                .find(|m| m.role == AiMessageRole::User)
                .map(|m| m.content.as_str())
                .unwrap_or_default();
            let draft = format!(
                "{}\n\n{}\n{}\n\n{}",
                app.ai.chat_prompt_draft(),
                t!("ai.handoffTask"),
                question,
                code
            )
            .trim()
            .to_owned();
            app.ai.prepare_handoff((id.clone(), instance));
            app.set_ai_prompt_draft(draft, cx);
            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
        } else if !app.fill_ai_code(id, code, window, cx) {
            failed(window, cx);
        }
    }
}

impl AiPanel {
    pub(super) fn refresh_texts(&mut self, snapshot: &AiPanelSnapshot, cx: &mut Context<Self>) {
        let context = (
            snapshot.current_ai_session_id.clone(),
            snapshot.owner_terminal_id.clone(),
            snapshot.owner_connection_id.clone(),
        );
        if self.texts.context.as_ref() != Some(&context) {
            for entry in self.texts.entries.values() {
                entry.state.clear_selection(cx);
            }
            self.texts.entries.clear();
            self.texts.scope = NyaTextScope::default();
            self.texts.context = Some(context);
            self.texts.reset_selection = true;
        }
        let mut sources = HashMap::new();
        let mut put = |owner: TextOwner, purpose: &str, format: NyaTextFormat, text: &str| {
            if !text.is_empty() {
                sources.insert((owner, purpose.to_string()), (format, text.to_string()));
            }
        };
        for message in snapshot.messages.iter() {
            let owner = TextOwner::Message(message.id.clone());
            if let Some(prepared) = self.prepared_message(&message.id) {
                put(
                    owner.clone(),
                    "answer",
                    if message.role == AiMessageRole::User {
                        NyaTextFormat::Plain
                    } else {
                        NyaTextFormat::Markdown
                    },
                    &prepared.display,
                );
                if let Some(thought) = &prepared.reasoning {
                    put(owner, "thought", NyaTextFormat::Markdown, thought);
                }
            }
        }
        for presentation in snapshot.agent_steps.iter() {
            let step = &presentation.step;
            let owner = TextOwner::Step(step.step_index);
            put(
                owner.clone(),
                "detail",
                NyaTextFormat::Markdown,
                &step.detail,
            );
            if let Some(thought) = &step.thought {
                put(owner.clone(), "thought", NyaTextFormat::Markdown, thought);
            }
            if let Some(command) = &step.command {
                put(owner.clone(), "script", NyaTextFormat::Code, command);
            }
            if let Some(code) = step.exit_code {
                put(
                    owner.clone(),
                    "exit-code",
                    NyaTextFormat::Plain,
                    t!("ai.commandExitCode", code = code).as_ref(),
                );
            }
            if let Some(output) = &step.observation {
                put(owner, "output", NyaTextFormat::Plain, output);
            }
        }
        for card in snapshot
            .messages
            .iter()
            .flat_map(|message| &message.command_cards)
            .chain(snapshot.command_cards.iter())
        {
            let owner = TextOwner::Command(card.id.clone());
            let heading = command_heading(card);
            let explanation = if card.explanation.trim().is_empty() {
                &heading
            } else {
                &card.explanation
            };
            put(
                owner.clone(),
                "explanation",
                NyaTextFormat::Markdown,
                explanation,
            );
            put(owner.clone(), "heading", NyaTextFormat::Plain, &heading);
            let remainder = card
                .explanation
                .trim()
                .strip_prefix(&heading)
                .map(|rest| rest.trim_start_matches(['，', '。', ',', ';', '；', ' ']))
                .unwrap_or(card.explanation.trim());
            put(owner.clone(), "remainder", NyaTextFormat::Plain, remainder);
            put(owner.clone(), "script", NyaTextFormat::Code, &card.command);
            put(
                owner.clone(),
                "target-label",
                NyaTextFormat::Plain,
                &ai_command_target_label(card),
            );
            put(
                owner.clone(),
                "risk",
                NyaTextFormat::Plain,
                &format!(
                    "{}: {}",
                    t!("ai.commandRisk"),
                    localized_risk(card.risk_level.as_ref())
                ),
            );
            if !card.expected_effect.is_empty() {
                put(
                    owner.clone(),
                    "expected-effect",
                    NyaTextFormat::Plain,
                    &format!("{}: {}", t!("ai.expectedEffect"), card.expected_effect),
                );
            }
            if let Some(rollback) = &card.rollback {
                put(
                    owner.clone(),
                    "rollback",
                    NyaTextFormat::Plain,
                    &format!("{}: {rollback}", t!("ai.rollback")),
                );
            }
            if let Some(host) = card.target.as_ref().and_then(|target| target.host.as_ref()) {
                put(owner.clone(), "host", NyaTextFormat::Plain, host);
            }
            if let Some(session_id) = card.target_terminal_session_id.as_deref().or_else(|| {
                card.target
                    .as_ref()
                    .map(|target| target.terminal_session_id.as_str())
            }) {
                put(
                    owner.clone(),
                    "target-session",
                    NyaTextFormat::Plain,
                    &format!("{}: {session_id}", t!("ai.targetSession")),
                );
            }
            if let Some(reason) = &card.risk_reason {
                put(owner.clone(), "risk-reason", NyaTextFormat::Plain, reason);
            }
            if let Some(presentation) = snapshot.command_step(&card.id) {
                let step = &presentation.step;
                put(owner.clone(), "detail", NyaTextFormat::Plain, &step.detail);
                if let Some(thought) = &step.thought {
                    put(owner.clone(), "thought", NyaTextFormat::Markdown, thought);
                }
                if let Some(code) = step.exit_code {
                    put(
                        owner.clone(),
                        "exit-code",
                        NyaTextFormat::Plain,
                        t!("ai.commandExitCode", code = code).as_ref(),
                    );
                }
                if let Some(output) = &step.observation {
                    put(owner.clone(), "output", NyaTextFormat::Plain, output);
                    let preview = if output.trim().is_empty() {
                        t!("ai.commandOutputEmpty").to_string()
                    } else {
                        text_preview(output.trim(), 2, 180)
                    };
                    put(owner, "output-preview", NyaTextFormat::Plain, &preview);
                }
            }
        }
        for view in snapshot.native_approvals.iter() {
            let owner = TextOwner::Approval(view.approval.request_id.clone());
            if let Some(command) = &view.command {
                put(owner.clone(), "script", NyaTextFormat::Code, command);
            }
            put(
                owner.clone(),
                "parameters",
                NyaTextFormat::Plain,
                &format!(
                    "{}: {}",
                    t!("ai.mcp.parameters"),
                    view.approval.parameter_summary
                ),
            );
            if let Some(target) = &view.approval.target {
                put(
                    owner,
                    "target",
                    NyaTextFormat::Plain,
                    &format!("{}: {target}", t!("ai.mcp.target")),
                );
            }
        }
        if let Some(view) = &snapshot.native_run {
            let owner = TextOwner::Run(view.run_id.clone());
            for (index, task) in view.plan.tasks.iter().enumerate() {
                put(
                    owner.clone(),
                    &format!("task-{index}"),
                    NyaTextFormat::Plain,
                    &task.description,
                );
                if let Some(verification) = &task.verification {
                    put(
                        owner.clone(),
                        &format!("task-verification-{index}"),
                        NyaTextFormat::Plain,
                        verification,
                    );
                }
            }
            if let Some(verification) = &view.verification {
                put(
                    owner.clone(),
                    "verification",
                    NyaTextFormat::Plain,
                    &verification.summary,
                );
            }
        }
        let keys: HashSet<_> = sources.keys().cloned().collect();
        self.texts.entries.retain(|key, entry| {
            if keys.contains(key) {
                true
            } else {
                entry.state.clear_selection(cx);
                false
            }
        });
        for (key, (format, source)) in sources {
            if let Some(entry) = self.texts.entries.get_mut(&key) {
                if entry.format != format {
                    entry.state.clear_selection(cx);
                }
                if entry.format != format {
                    self.texts.entries.remove(&key);
                } else {
                    if entry.source != source {
                        entry.state.set_text(&source, cx);
                        entry.source = source;
                    }
                    continue;
                }
            }
            let state = NyaTextState::new(format, &source, cx);
            let owner = key.0.clone();
            let subscription = state.observe_layout(cx, move |panel, cx| {
                let rows = panel.texts.rows.get(&owner).cloned().unwrap_or_default();
                panel.transcript_scroll.update(cx, |scroll, cx| {
                    for index in rows {
                        scroll.remeasure_items(index..index + 1, cx);
                    }
                });
                cx.notify();
            });
            self.texts.entries.insert(
                key,
                TextEntry {
                    source,
                    state,
                    format,
                    visible: false,
                    _layout_subscription: subscription,
                },
            );
        }
        let rows = AiTranscriptRow::project(&snapshot.transcript_view());
        let sequence = self.transcript_text_order(snapshot, &rows);
        self.texts.rows.clear();
        let visible: HashSet<_> = sequence.iter().map(|(_, key)| key.clone()).collect();
        for (key, entry) in &mut self.texts.entries {
            if entry.visible && !visible.contains(key) {
                entry.state.clear_selection(cx);
            }
            entry.visible = visible.contains(key);
        }
        let mut included = HashSet::new();
        let mut members = Vec::new();
        for (index, key) in sequence {
            let owned_rows = self.texts.rows.entry(key.0.clone()).or_default();
            if !owned_rows.contains(&index) {
                owned_rows.push(index);
            }
            if included.insert(key.clone())
                && let Some(entry) = self.texts.entries.get(&key)
            {
                members.push(entry.state.clone());
            }
        }
        self.texts.scope.replace_members(members);
    }

    pub(super) fn selectable_text(
        &self,
        owner: TextOwner,
        purpose: &str,
        answer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.selectable_text_with_limit(owner, purpose, answer, None, cx)
    }

    pub(super) fn command_preview_overflows(&self, owner: &TextOwner, cx: &Context<Self>) -> bool {
        self.texts
            .entries
            .get(&(owner.clone(), "script".into()))
            .is_some_and(|entry| entry.state.is_clamped(cx))
    }

    pub(super) fn selectable_command_text(
        &self,
        owner: TextOwner,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.selectable_text_with_limit(
            owner,
            "script",
            false,
            (!expanded).then_some(nyaterm_ai_gpui::tool_call::COMMAND_PREVIEW_LINES),
            cx,
        )
    }

    fn selectable_text_with_limit(
        &self,
        owner: TextOwner,
        purpose: &str,
        answer: bool,
        max_lines: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self
            .texts
            .entries
            .get(&(owner.clone(), purpose.to_string()))
        else {
            return div().into_any_element();
        };
        let palette = self.palette();
        let style = NyaTextStyle::transcript(palette, answer);
        let code_target = self.snapshot.as_ref().and_then(|snapshot| match &owner {
            TextOwner::Message(id)
                if purpose == "answer"
                    && !snapshot.agent_mode
                    && !snapshot.running
                    && snapshot.owner_instance.is_some() =>
            {
                Some(CodeTarget::new(snapshot, id.clone()))
            }
            _ => None,
        });
        let app = self.app.clone();
        let content = match entry.format {
            NyaTextFormat::Code => NyaSelectableCode::from_state(
                &entry.state,
                style,
                self.command_syntax
                    .highlights
                    .get(&entry.source)
                    .cloned()
                    .unwrap_or_else(|| Arc::from([])),
            )
            .when_some(max_lines, |view, lines| view.max_lines(lines))
            .into_any_element(),
            NyaTextFormat::Markdown => NyaMarkdown::from_state(&entry.state)
                .style(style)
                .code_block_actions(move |block, _, _| {
                    let code = block.code().to_string();
                    let lang = block
                        .lang()
                        .map(|lang| lang.trim().to_string())
                        .filter(|lang| !lang.is_empty());
                    div()
                        .debug_selector(|| "ai-code-block-actions".to_string())
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl_1()
                        .when_some(lang.clone(), |element, lang| {
                            element.child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .line_height(nyaterm_ui::typography::UI_COMPACT_LINE)
                                    .text_color(rgb(palette.text_muted))
                                    .child(lang),
                            )
                        })
                        .child(
                            div()
                                .debug_selector({
                                    let start =
                                        block.span.map(|span| span.start).unwrap_or_default();
                                    move || format!("ai-code-copy-{start}")
                                })
                                .child(
                                    NyaIconButton::new("copy", "icons/copy.svg")
                                        .icon_size(px(12.))
                                        .size(px(20.))
                                        .color(rgb(palette.text).opacity(0.8))
                                        .tooltip(t!("ai.copyCode"))
                                        .on_click({
                                            let code = code.clone();
                                            move |_, window, cx| {
                                                cx.write_clipboard(
                                                    gpui::ClipboardKind::Standard,
                                                    gpui::ClipboardItem::new_string(code.clone()),
                                                );
                                                window.notify_operation(
                                                    "copy-ai-code-block",
                                                    NyaNotificationKind::Success,
                                                    t!("common.copied").to_string(),
                                                    cx,
                                                );
                                            }
                                        }),
                                ),
                        )
                        .when_some(
                            code_target.as_ref().filter(|_| {
                                lang.as_ref().is_some_and(|lang| {
                                    matches!(
                                        lang.to_ascii_lowercase().as_str(),
                                        "sh" | "bash"
                                            | "zsh"
                                            | "shell"
                                            | "fish"
                                            | "powershell"
                                            | "pwsh"
                                            | "cmd"
                                            | "bat"
                                    )
                                })
                            }),
                            |mut row, target| {
                                for (id, label, handoff) in [
                                    ("fill", t!("ai.insertCommand"), false),
                                    ("handoff", t!("ai.handoff"), true),
                                ] {
                                    let target = target.clone();
                                    let app = app.clone();
                                    let code = code.clone();
                                    row = row.child(
                                        NyaIconButton::new(
                                            id,
                                            if handoff {
                                                "icons/ai/send.svg"
                                            } else {
                                                "icons/conn/terminal.svg"
                                            },
                                        )
                                        .icon_size(px(12.))
                                        .size(px(20.))
                                        .color(rgb(palette.text).opacity(0.8))
                                        .tooltip(label)
                                        .on_click(
                                            move |_, window, cx| {
                                                let _ = app.update(cx, |app, cx| {
                                                    target.apply(app, &code, handoff, window, cx)
                                                });
                                            },
                                        ),
                                    );
                                }
                                row
                            },
                        )
                })
                .into_any_element(),
            NyaTextFormat::Plain => NyaSelectableText::from_state(&entry.state)
                .style(style)
                .into_any_element(),
        };
        let menu_scope = self.texts.scope.clone();
        let element = div()
            .id(format!(
                "ai-text-{:?}-{owner:?}-{purpose}",
                self.texts.context
            ))
            .debug_selector({
                let label = format!("ai-text-{owner:?}-{purpose}");
                move || label.clone()
            })
            .min_w_0()
            .w_full()
            .when(answer, |element| {
                element
                    .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                    .line_height(nyaterm_ui::typography::UI_READING_LINE)
            })
            .child(content);
        let panel = cx.weak_entity();
        let context = self.texts.context.clone();
        let menu = NyaContextMenu::new_dynamic(element, move |window, cx| {
            let selected = menu_scope.selected_text(window, cx);
            let quote = selected.clone();
            let copy = selected;
            let quote_panel = panel.clone();
            let quote_context = context.clone();
            vec![
                NyaMenuItem::action(t!("ai.quote"))
                    .icon("icons/quote.svg")
                    .disabled(quote.trim().is_empty())
                    .on_click(move |_, window, cx| {
                        let text = quote.clone();
                        let _ = quote_panel.update(cx, |panel, cx| {
                            if panel.texts.context != quote_context {
                                return;
                            }
                            panel.with_app(cx, move |app, cx| {
                                app.quote_ai_message_text(text, cx);
                                app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                            })
                        });
                    }),
                NyaMenuItem::action(t!("ai.copy"))
                    .icon("icons/copy.svg")
                    .disabled(copy.is_empty())
                    .on_click(move |_, _, cx| {
                        cx.write_clipboard(
                            gpui::ClipboardKind::Standard,
                            gpui::ClipboardItem::new_string(copy.clone()),
                        );
                    }),
            ]
        })
        // Quote / Copy are short labels. The default 220px menu leaves a wide
        // empty track beside the icon; keep this one at the compact menu width.
        .min_width(px(144.));
        let state = entry.state.clone();
        div()
            .min_w_0()
            .w_full()
            .capture_any_mouse_down(move |event, window, cx| {
                if matches!(
                    event.button,
                    gpui::MouseButton::Left | gpui::MouseButton::Right
                ) {
                    state.focus(window, cx);
                }
            })
            .child(self.texts.scope.wrap(menu))
            .into_any_element()
    }

    #[cfg(test)]
    pub(super) fn text_state(&self, owner: TextOwner, purpose: &str) -> Option<NyaTextState> {
        self.texts
            .entries
            .get(&(owner, purpose.to_string()))
            .map(|entry| entry.state.clone())
    }
}
