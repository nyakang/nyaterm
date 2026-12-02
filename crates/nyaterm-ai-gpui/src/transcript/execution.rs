use super::view::TranscriptView;
use crate::presentation::{AiAgentStepKind, AiResponsePhase};
use nyaterm_core::ai::{
    AiMessageRole, agent::is_agent_command_card, reasoning_text::think_content_presence,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiExecutionGroup {
    pub id: String,
    pub messages: Range<usize>,
    pub final_message: Option<usize>,
    pub steps: Vec<usize>,
}

impl AiExecutionGroup {
    pub fn project(snapshot: &TranscriptView<'_>) -> Vec<Self> {
        let indices: HashMap<&str, usize> = snapshot
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.id.as_str(), index))
            .collect();
        let mut groups = Vec::new();
        let mut steps_by_message: HashMap<usize, Vec<usize>> = HashMap::new();
        for (position, presentation) in snapshot.agent_steps.iter().enumerate() {
            let step = &presentation.step;
            let source = step
                .source_message_id
                .as_deref()
                .filter(|id| indices.contains_key(id))
                .or_else(|| {
                    snapshot
                        .step_is_active(step.step_index)
                        .then_some(snapshot.streaming_assistant_id.as_deref())
                        .flatten()
                });
            if let Some(index) = source.and_then(|id| indices.get(id)) {
                steps_by_message.entry(*index).or_default().push(position);
            }
        }
        let mut start = 0;
        let mut owner = None;
        for end in 0..=snapshot.messages.len() {
            if end != snapshot.messages.len() && snapshot.messages[end].role != AiMessageRole::User
            {
                continue;
            }
            let range = start..end;
            let mut steps: Vec<usize> = range
                .clone()
                .flat_map(|index| steps_by_message.get(&index).into_iter().flatten().copied())
                .collect();
            steps.sort_unstable();
            let has_execution = snapshot.messages[range.clone()].iter().any(|message| {
                message.role == AiMessageRole::Assistant
                    && message.command_cards.iter().any(|card| {
                        is_agent_command_card(card) || snapshot.command_step(&card.id).is_some()
                    })
            }) || steps.iter().any(|index| {
                snapshot.agent_steps[*index].step.kind != AiAgentStepKind::FinalAnswer
            }) || (end == snapshot.messages.len()
                && (!snapshot.native_approvals.is_empty()
                    || !snapshot.acp_approvals.is_empty()
                    || snapshot.native_run.as_ref().is_some_and(|view| {
                        !view.plan.tasks.is_empty() || view.has_questions || view.has_verification
                    })));
            if has_execution && !range.is_empty() {
                let final_message = range
                    .clone()
                    .rev()
                    .find(|index| {
                        let message = &snapshot.messages[*index];
                        message.role == AiMessageRole::Assistant
                            && think_content_presence(&message.content).0
                    })
                    .filter(|index| {
                        let message = &snapshot.messages[*index];
                        if !message.command_cards.is_empty() {
                            return false;
                        }
                        let source_steps: Vec<_> = steps
                            .iter()
                            .map(|index| &snapshot.agent_steps[*index].step)
                            .filter(|step| {
                                step.source_message_id.as_deref() == Some(message.id.as_str())
                            })
                            .collect();
                        let final_step = source_steps
                            .iter()
                            .any(|step| step.kind == AiAgentStepKind::FinalAnswer);
                        let tool_step = source_steps
                            .iter()
                            .any(|step| step.kind != AiAgentStepKind::FinalAnswer);
                        let still_preparing = snapshot.running
                            && snapshot.streaming_assistant_id.as_deref()
                                == Some(message.id.as_str())
                            && snapshot.response_phase != AiResponsePhase::Responding;
                        final_step || (!tool_step && !still_preparing)
                    });
                groups.push(Self {
                    id: owner
                        .clone()
                        .unwrap_or_else(|| snapshot.messages[start].id.clone()),
                    messages: range,
                    final_message,
                    steps,
                });
            }
            if end < snapshot.messages.len() {
                owner = Some(snapshot.messages[end].id.clone());
                start = end + 1;
            }
        }
        groups
    }

    pub fn is_live(&self, snapshot: &TranscriptView<'_>) -> bool {
        snapshot.running
            && (self
                .steps
                .iter()
                .any(|index| snapshot.step_is_active(snapshot.agent_steps[*index].step.step_index))
                || self.messages.clone().any(|index| {
                    snapshot.streaming_assistant_id.as_deref()
                        == Some(snapshot.messages[index].id.as_str())
                }))
    }

    pub fn step_count(&self, snapshot: &TranscriptView<'_>) -> usize {
        let commands = snapshot.messages[self.messages.clone()]
            .iter()
            .flat_map(|message| &message.command_cards)
            .map(|card| card.id.as_str())
            .collect::<HashSet<_>>()
            .len();
        commands
            + self
                .steps
                .iter()
                .filter(|index| {
                    let step = &snapshot.agent_steps[**index].step;
                    step.command_card_id.is_none()
                        && matches!(
                            step.kind,
                            AiAgentStepKind::ToolProgress
                                | AiAgentStepKind::Diagnostic
                                | AiAgentStepKind::Command
                                | AiAgentStepKind::Observation
                        )
                })
                .count()
    }
}
