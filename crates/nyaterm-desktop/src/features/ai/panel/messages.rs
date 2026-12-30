use std::collections::HashSet;

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, rgb};
use nyaterm_ai_gpui::messages::{ActivityThoughtPart, activity_thought_parts, show_activity_step};
use nyaterm_ai_gpui::tool_call::{
    ToolCallHeader, command_surface, output_disclosure, tool_call_header,
};
use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard, AiMessage, AiMessageRole, RiskLevel};
use nyaterm_i18n::t;

use crate::features::ai::panel::texts::TextOwner;
use crate::features::ai::panel::tool_call::AiToolCallView;
use crate::features::ai::panel::transcript::AiTranscriptRow;
use crate::features::ai::panel::{AiAgentStepPresentation, AiPanel, AiPanelSnapshot};
use crate::features::ai::presentation::{AiAgentStepKind, AiCommandPhase, AiResponsePhase};
use crate::features::formatting::format_ai_message_time;
use crate::features::runtime_jobs::AiAgentStepView;
use crate::features::shell::gpui_code_font_family;

pub(super) fn localized_risk(risk: Option<&RiskLevel>) -> String {
    t!(match risk {
        Some(RiskLevel::Low) => "ai.riskLow",
        Some(RiskLevel::Medium) => "ai.riskMedium",
        Some(RiskLevel::High) => "ai.riskHigh",
        Some(RiskLevel::Critical) => "ai.riskCritical",
        None => "ai.riskUnrated",
    })
    .to_string()
}

impl AiPanelSnapshot {
    pub(super) fn step_command_key(&self, step: &AiAgentStepView) -> String {
        self.transcript_view().step_command_key(step)
    }
    pub(super) fn command_step(&self, card_id: &str) -> Option<&AiAgentStepPresentation> {
        self.transcript_view().command_step(card_id)
    }
    pub(super) fn command_phase(&self, card: &AiCommandCard) -> AiCommandPhase {
        self.transcript_view().command_phase(card)
    }
    pub(super) fn card_owner(&self, card_id: &str) -> Option<&str> {
        self.transcript_view().card_owner(card_id)
    }
    pub(super) fn message_steps<'a>(
        &'a self,
        message_id: &str,
    ) -> impl Iterator<Item = &'a AiAgentStepPresentation> + 'a {
        self.transcript_view().message_steps(message_id)
    }
    pub(super) fn activity_thought_open(&self, message_id: &str) -> bool {
        self.transcript_view().activity_thought_open(message_id)
    }
}

use nyaterm_ai_gpui::messages::step_heading;
pub(super) use nyaterm_ai_gpui::messages::{command_heading, disclosure, text_preview};

mod commands;

impl AiPanel {
    pub(super) fn ai_message_bubble(
        &self,
        snapshot: &AiPanelSnapshot,
        message: &AiMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ai_message_bubble_inner(snapshot, message, false, false, false, cx)
    }

    pub(super) fn ai_activity_message(
        &self,
        snapshot: &AiPanelSnapshot,
        message: &AiMessage,
        reasoning_only: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .child(self.ai_message_bubble_inner(snapshot, message, true, reasoning_only, false, cx))
            .into_any_element()
    }

    pub(super) fn ai_agent_turn_header(
        &self,
        snapshot: &AiPanelSnapshot,
        live: bool,
    ) -> AnyElement {
        nyaterm_ai_gpui::messages::agent_turn_header(
            snapshot.chrome.palette,
            &snapshot.agent_label,
            snapshot.agent_mode,
            live,
        )
    }

    pub(super) fn ai_final_message(
        &self,
        snapshot: &AiPanelSnapshot,
        message: &AiMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ai_message_bubble_inner(snapshot, message, false, false, true, cx)
    }

    fn ai_message_bubble_inner(
        &self,
        snapshot: &AiPanelSnapshot,
        message: &AiMessage,
        activity: bool,
        reasoning_only: bool,
        final_answer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = snapshot.chrome.palette;
        let is_user = message.role == AiMessageRole::User;
        let streaming = snapshot.streaming_assistant_id.as_deref() == Some(message.id.as_str());
        let thinking = streaming
            && snapshot
                .message_steps(&message.id)
                .all(|presentation| !show_activity_step(&presentation.step))
            && (snapshot.response_phase.shows_thinking()
                || snapshot.response_phase == AiResponsePhase::ToolArguments);
        let activity_label = if snapshot.response_phase == AiResponsePhase::ToolArguments {
            t!("ai.commandPreparing")
        } else {
            t!("ai.thinking")
        };
        let prepared = self.prepared_message(&message.id);
        let display = prepared
            .map(|content| content.display.as_str())
            .unwrap_or_default();
        let reasoning = prepared.and_then(|content| content.reasoning.as_deref());
        let thought_parts: Vec<_> =
            activity_thought_parts(message, display, reasoning, reasoning_only)
                .into_iter()
                .filter(|part| match part {
                    ActivityThoughtPart::CommandExplanation(id) => {
                        snapshot.card_owner(id) == Some(message.id.as_str())
                    }
                    _ => true,
                })
                .collect();
        let show_thought = if activity {
            !thought_parts.is_empty() || thinking
        } else {
            reasoning.is_some() && !final_answer
        };
        let thought_open = if activity {
            snapshot.activity_thought_open(&message.id)
        } else {
            snapshot.expanded_message_thoughts.contains(&message.id)
        };
        let show_answer =
            nyaterm_ai_gpui::messages::show_message_answer(message, display, reasoning_only);
        let thought = (show_thought && thought_open).then(|| {
            if activity {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(thought_parts.into_iter().map(|part| {
                        let (owner, purpose) = match part {
                            ActivityThoughtPart::Reasoning => {
                                (TextOwner::Message(message.id.clone()), "thought")
                            }
                            ActivityThoughtPart::Narration => {
                                (TextOwner::Message(message.id.clone()), "answer")
                            }
                            ActivityThoughtPart::CommandExplanation(id) => {
                                (TextOwner::Command(id), "explanation")
                            }
                        };
                        self.selectable_text(owner, purpose, false, cx)
                    }))
                    .into_any_element()
            } else {
                self.selectable_text(TextOwner::Message(message.id.clone()), "thought", false, cx)
            }
        });
        let answer = (show_answer && !activity).then(|| {
            self.selectable_text(
                TextOwner::Message(message.id.clone()),
                "answer",
                !is_user,
                cx,
            )
        });
        let mut details = Vec::new();
        if !reasoning_only {
            for attachment in &message.attachments {
                details.push(self.history_attachment(snapshot, attachment, cx));
            }
        }
        if !reasoning_only {
            // The final row owns cards and steps; the adjacent reasoning row must not repeat them.
            let mut shown = HashSet::new();
            for card in &message.command_cards {
                if shown.insert(&card.id)
                    && snapshot.card_owner(&card.id) == Some(message.id.as_str())
                {
                    details.push(if activity {
                        self.ai_execution_command_view(snapshot, card.clone(), cx)
                    } else {
                        self.ai_command_card_view(snapshot, card.clone(), cx)
                    });
                }
            }
            for step in snapshot.message_steps(&message.id) {
                if !activity || show_activity_step(&step.step) {
                    details.push(self.ai_agent_step_card_inner(
                        snapshot,
                        step.clone(),
                        activity,
                        cx,
                    ));
                }
            }
        }
        let id = message.id.clone();
        nyaterm_ai_gpui::messages::message_bubble(
            nyaterm_ai_gpui::messages::MessageBubble {
                id: message.id.clone(),
                palette,
                is_user,
                activity,
                show_thought,
                thought_open,
                thinking: thinking.then(|| activity_label.into()),
                header: (!is_user && !activity && !final_answer)
                    .then(|| self.ai_agent_turn_header(snapshot, streaming && snapshot.running)),
                thought,
                answer,
                details,
                footer_action: (!is_user
                    && !activity
                    && !streaming
                    && !snapshot.running
                    && snapshot.agent_kind == nyaterm_core::AiAgentKind::Nyaterm)
                    .then(|| {
                        let answer = message.id.clone();
                        nyaterm_ui::NyaDropdownMenu::new(format!("extract-{answer}"))
                            .icon("icons/menu/book.svg")
                            .tooltip(t!("skills.library"))
                            .items(
                                [false, true]
                                    .into_iter()
                                    .map(|note| {
                                        let answer = answer.clone();
                                        nyaterm_ui::NyaMenuItem::action(t!(if note {
                                            "skills.summarize"
                                        } else {
                                            "skills.generate"
                                        }))
                                        .on_click(
                                            cx.listener(move |panel, _, window, cx| {
                                                panel.with_app(cx, |app, cx| {
                                                    app.open_extraction(
                                                        Some(&answer),
                                                        note,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                    })
                                    .collect::<Vec<_>>(),
                            )
                            .into_any_element()
                    }),
                copy_text: (show_answer && !activity).then(|| display.to_string()),
                timestamp: format_ai_message_time(&message.created_at),
            },
            cx.listener(move |panel, _, _, cx| {
                let id = id.clone();
                panel.with_app(cx, move |app, cx| {
                    app.ai.toggle_message_thought(id);
                    app.defer_ai_panel_snapshot_flush(cx);
                });
            }),
        )
    }

    pub(super) fn ai_agent_step_card(
        &self,
        snapshot: &AiPanelSnapshot,
        presentation: AiAgentStepPresentation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ai_agent_step_card_inner(snapshot, presentation, false, cx)
    }

    pub(super) fn step_has_thought(
        &self,
        snapshot: &AiPanelSnapshot,
        step: &AiAgentStepView,
    ) -> bool {
        step.kind != AiAgentStepKind::Planning
            && step.thought.as_ref().is_some_and(|thought| {
                !thought.trim().is_empty()
                    && !step.source_message_id.as_ref().is_some_and(|id| {
                        snapshot
                            .index
                            .message(&snapshot.transcript_view(), id)
                            .is_some_and(|message| {
                                self.prepared_message(id).is_some_and(|prepared| {
                                    prepared.display.trim() == thought.trim()
                                        || prepared.reasoning.as_deref().is_some_and(|reasoning| {
                                            reasoning.trim() == thought.trim()
                                        })
                                }) || message
                                    .command_cards
                                    .iter()
                                    .any(|card| card.explanation.trim() == thought.trim())
                            })
                    })
            })
    }

    fn ai_agent_step_card_inner(
        &self,
        snapshot: &AiPanelSnapshot,
        presentation: AiAgentStepPresentation,
        _activity: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = snapshot.chrome.palette;
        let step = &presentation.step;
        let index = step.step_index;
        if !show_activity_step(step) {
            return div().into_any_element();
        }
        if step.kind == AiAgentStepKind::FinalAnswer {
            return self.selectable_text(TextOwner::Step(index), "detail", true, cx);
        }
        let owner = TextOwner::Step(index);
        let phase = AiCommandPhase::from_step(step);
        let group = format!("ai-step-hover-{index}");
        let tool = AiToolCallView::from_phase(phase);
        let mut card = tool
            .frame(palette)
            .id(format!("ai-agent-step-{index}"))
            .debug_selector(move || format!("ai-agent-step-{index}"))
            .group(group.clone())
            .flex()
            .flex_col()
            .gap_2()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .line_height(gpui::rems(1.125))
            .child(tool_call_header(ToolCallHeader {
                id: format!("ai-step-header-{index}"),
                title: if step.command.is_some() {
                    t!("ai.terminalCommand").into()
                } else {
                    step_heading(step).into()
                },
                icon: if step.command.is_some() {
                    "icons/conn/terminal.svg"
                } else {
                    "icons/commands.svg"
                },
                phase,
                risk: None,
                show_risk: step.command.is_some(),
                palette,
            }));
        if step.command.is_some() {
            let key = snapshot.step_command_key(step);
            let open = phase.offers_approval() || snapshot.expanded_command_scripts.contains(&key);
            let long_command = open || self.command_preview_overflows(&owner, cx);
            if long_command && !phase.offers_approval() {
                let source = step.source_message_id.clone();
                let id = key.clone();
                card = card.child(disclosure(
                    key,
                    if open {
                        t!("ai.collapseCommand")
                    } else {
                        t!("ai.expandCommand")
                    },
                    open,
                    cx.listener(move |panel, _, _, cx| {
                        if !open {
                            let anchor = panel.transcript_rows.iter().position(|row| match row {
                                AiTranscriptRow::AgentStep { step_index, .. } => {
                                    *step_index == index
                                }
                                AiTranscriptRow::ActivityMessage { id, .. }
                                | AiTranscriptRow::FinalMessage { id, .. } => {
                                    source.as_ref() == Some(id)
                                }
                                _ => false,
                            });
                            if let Some(index) = anchor {
                                panel
                                    .transcript_scroll
                                    .update(cx, |scroll, cx| scroll.scroll_to_item(index, cx));
                            }
                        }
                        let id = id.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.ai.toggle_command_script(id);
                            app.defer_ai_panel_snapshot_flush(cx);
                        });
                    }),
                ));
            }
            card = card.child(
                command_surface(palette, open)
                    .debug_selector(move || format!("ai-step-command-body-{index}"))
                    .font_family(gpui_code_font_family())
                    .child(self.selectable_command_text(owner.clone(), open, cx)),
            );
        }
        if step.exit_code.is_some_and(|code| code != 0) {
            card = card.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(self.selectable_text(owner.clone(), "exit-code", false, cx)),
            );
        }
        let output = step
            .observation
            .as_deref()
            .filter(|output| !output.trim().is_empty());
        if output.is_none()
            && !step.detail.trim().is_empty()
            && matches!(
                step.status,
                AiAgentStepStatus::Failed
                    | AiAgentStepStatus::Rejected
                    | AiAgentStepStatus::Cancelled
            )
        {
            card = card.child(
                div()
                    .text_color(rgb(tool.status_color(palette)))
                    .child(self.selectable_text(owner.clone(), "detail", false, cx)),
            );
        }
        if output.is_some() || step.command.is_some() {
            let mut footer = div().min_w_0().w_full().flex().items_center().gap_1();
            if let Some(output) = output {
                footer = footer.child(div().min_w_0().flex_1().child(output_disclosure(
                    format!("ai-agent-output-{index}"),
                    output,
                    presentation.output_open,
                    palette,
                    cx.listener(move |panel, _, _, cx| {
                        panel.with_app(cx, move |app, cx| {
                            app.toggle_ai_agent_output_expanded(index, cx)
                        });
                    }),
                )));
            } else {
                footer = footer.child(div().flex_1());
            }
            if let Some(command) = &step.command {
                footer = footer.child(div().flex_none().child(
                    nyaterm_ai_gpui::tool_call::ToolCallActions {
                        id: format!("step-{index}"),
                        group: group.into(),
                        palette,
                        copy_text: command.clone(),
                        menu_items: Vec::new(),
                    },
                ));
            }
            card = card.child(footer);
        }
        if output.is_some() && presentation.output_open {
            card = card.child(
                command_surface(palette, true)
                    .debug_selector(move || format!("ai-agent-output-body-{index}"))
                    .font_family(gpui_code_font_family())
                    .child(self.selectable_text(owner.clone(), "output", false, cx)),
            );
        }
        let mut row = div().min_w_0().w_full().flex().flex_col().gap_2();
        if self.step_has_thought(snapshot, step) {
            row = row.child(disclosure(
                format!("ai-agent-thought-{index}"),
                t!("ai.thoughtProcess"),
                presentation.thought_open,
                cx.listener(move |panel, _, _, cx| {
                    panel.with_app(cx, move |app, cx| {
                        app.toggle_ai_agent_thought_expanded(index, cx)
                    });
                }),
            ));
            if presentation.thought_open {
                row = row.child(
                    div()
                        .pl_2()
                        .border_l_1()
                        .border_color(rgb(palette.border))
                        .child(self.selectable_text(owner, "thought", false, cx)),
                );
            }
        }
        row.child(card).into_any_element()
    }
}
