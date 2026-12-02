//! Borrowed presentation inputs; executable approvals and GPUI entities stay with desktop.
use super::index::TranscriptIndex;
use crate::presentation::{AiAgentStepKind, AiAgentStepView, AiCommandPhase, AiResponsePhase};
use nyaterm_core::ai::harness::{AgentPlan, AgentRunStatus};
use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard, AiMessage, agent::is_agent_command_card};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub struct AiAgentStepPresentation {
    pub step: AiAgentStepView,
    pub thought_open: bool,
    pub output_open: bool,
}

pub struct NativeRunSummary<'a> {
    pub run_id: &'a str,
    pub status: AgentRunStatus,
    pub plan: &'a AgentPlan,
    pub has_questions: bool,
    pub has_verification: bool,
}

pub struct TranscriptView<'a> {
    pub index: &'a TranscriptIndex,
    pub current_ai_session_id: &'a String,
    pub owner_terminal_id: &'a Option<String>,
    pub owner_connection_id: &'a Option<String>,
    pub messages: &'a Arc<[Arc<AiMessage>]>,
    pub agent_steps: &'a Arc<[AiAgentStepPresentation]>,
    pub command_cards: &'a Arc<[AiCommandCard]>,
    pub running: bool,
    pub streaming_assistant_id: &'a Option<String>,
    pub response_phase: AiResponsePhase,
    pub expanded_message_thoughts: &'a [String],
    pub expanded_command_details: &'a [String],
    pub expanded_command_scripts: &'a [String],
    pub expanded_execution_groups: &'a [String],
    pub agent_history_expanded: bool,
    pub native_run: Option<NativeRunSummary<'a>>,
    /// Ordered display identities only: no request, parameter or approval capability.
    pub native_approvals: Vec<&'a str>,
    pub acp_approvals: Vec<&'a str>,
}

impl<'a> TranscriptView<'a> {
    pub fn step_command_key(&self, step: &AiAgentStepView) -> String {
        format!(
            "step-command-{}-{}",
            step.source_message_id
                .as_deref()
                .unwrap_or(&self.current_ai_session_id),
            step.step_index,
        )
    }

    pub fn step_is_active(&self, step_index: u16) -> bool {
        self.running
            && self.agent_steps.last().is_some_and(|last| {
                last.step.step_index == step_index
                    && matches!(
                        last.step.status,
                        AiAgentStepStatus::Planning
                            | AiAgentStepStatus::Tool
                            | AiAgentStepStatus::Running
                            | AiAgentStepStatus::NeedsApproval
                    )
            })
    }

    pub fn command_step(&self, card_id: &str) -> Option<&'a AiAgentStepPresentation> {
        if self.index.matches(self) {
            return self
                .index
                .card_step(card_id)
                .map(|index| &self.agent_steps[index]);
        }
        self.agent_steps.iter().find(|presentation| {
            presentation.step.command_card_id.as_deref() == Some(card_id)
                && presentation
                    .step
                    .source_message_id
                    .as_ref()
                    .is_some_and(|id| {
                        self.messages.iter().any(|message| {
                            &message.id == id
                                && message.command_cards.iter().any(|card| card.id == card_id)
                        })
                    })
        })
    }

    pub fn command_phase(&self, card: &AiCommandCard) -> AiCommandPhase {
        self.command_step(&card.id)
            .map(|presentation| AiCommandPhase::from_step(&presentation.step))
            .unwrap_or_else(|| {
                if is_agent_command_card(card) {
                    AiCommandPhase::HistoryUnknown
                } else {
                    AiCommandPhase::Suggested
                }
            })
    }

    pub fn card_owner(&self, card_id: &str) -> Option<&'a str> {
        if self.index.matches(self) {
            return self
                .index
                .card_owner(card_id)
                .map(|index| self.messages[index].id.as_str());
        }
        self.messages
            .iter()
            .find(|message| message.command_cards.iter().any(|card| card.id == card_id))
            .map(|message| message.id.as_str())
    }

    pub fn message_steps(
        &self,
        message_id: &str,
    ) -> impl Iterator<Item = &'a AiAgentStepPresentation> + 'a + use<'a> {
        let indices: std::borrow::Cow<'a, [usize]> = if self.index.matches(self) {
            std::borrow::Cow::Borrowed(self.index.steps(message_id))
        } else {
            std::borrow::Cow::Owned(
                self.agent_steps
                    .iter()
                    .enumerate()
                    .filter(|(_, presentation)| {
                        let step = &presentation.step;
                        if step.kind == AiAgentStepKind::FinalAnswer {
                            return false;
                        }
                        let owns_source = step.source_message_id.as_deref() == Some(message_id);
                        let fallback = self.step_is_active(step.step_index)
                            && self.streaming_assistant_id.as_deref() == Some(message_id)
                            && !step.source_message_id.as_deref().is_some_and(|id| {
                                self.messages.iter().any(|message| message.id == id)
                            });
                        if !owns_source && !fallback {
                            return false;
                        }
                        let has_card = step
                            .command_card_id
                            .as_deref()
                            .is_some_and(|id| self.command_step(id).is_some());
                        !has_card
                    })
                    .map(|(index, _)| index)
                    .collect(),
            )
        };
        let steps = self.agent_steps;
        (0..indices.len()).map(move |position| &steps[indices[position]])
    }

    pub fn step_in_message(&self, step_index: u16) -> bool {
        let step = if self.index.matches(self) {
            self.index
                .step_position(step_index)
                .map(|position| &self.agent_steps[position])
        } else {
            self.agent_steps
                .iter()
                .find(|step| step.step.step_index == step_index)
        };
        let Some(step) = step else {
            return false;
        };
        if step.step.kind == AiAgentStepKind::FinalAnswer {
            return false;
        }
        let source = step
            .step
            .source_message_id
            .as_deref()
            .filter(|id| self.index.message(self, id).is_some())
            .or_else(|| {
                if self.step_is_active(step_index) {
                    self.streaming_assistant_id.as_deref()
                } else {
                    None
                }
            });
        source.is_some_and(|id| self.index.message(self, id).is_some())
    }

    /// Reasoning inside Activity stays open while it streams, then folds unless
    /// the user opened it. Rendering and text order must agree on this.
    pub fn activity_thought_open(&self, message_id: &str) -> bool {
        self.expanded_message_thoughts
            .iter()
            .any(|id| id == message_id)
            || (self.running
                && self.streaming_assistant_id.as_deref() == Some(message_id)
                && self.response_phase.shows_thinking())
    }
}
