use nyaterm_ai_gpui::messages::{
    ActivityThoughtPart, activity_thought_parts, show_activity_step, show_message_answer,
};
use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard};

use super::{TextKey, TextOwner};
use crate::features::ai::panel::transcript::AiTranscriptRow;
use crate::features::ai::panel::{AiAgentStepPresentation, AiPanel, AiPanelSnapshot};
use crate::features::ai::presentation::{AiAgentStepKind, AiCommandPhase};

impl AiPanel {
    pub(in crate::features::ai::panel) fn transcript_text_order(
        &self,
        snapshot: &AiPanelSnapshot,
        rows: &[AiTranscriptRow],
    ) -> Vec<(usize, TextKey)> {
        let mut result = Vec::new();
        for (row_index, row) in rows.iter().enumerate() {
            let mut keys = Vec::new();
            match row {
                AiTranscriptRow::Message { index, .. }
                | AiTranscriptRow::ActivityMessage { index, .. }
                | AiTranscriptRow::FinalMessage { index, .. } => {
                    let message = &snapshot.messages[*index];
                    let activity = matches!(row, AiTranscriptRow::ActivityMessage { .. });
                    let final_answer = matches!(row, AiTranscriptRow::FinalMessage { .. });
                    let reasoning_only = matches!(
                        row,
                        AiTranscriptRow::ActivityMessage {
                            reasoning_only: true,
                            ..
                        }
                    );
                    let owner = TextOwner::Message(message.id.clone());
                    if let Some(prepared) = self.prepared_message(&message.id) {
                        if activity {
                            if snapshot.activity_thought_open(&message.id) {
                                for part in activity_thought_parts(
                                    message,
                                    &prepared.display,
                                    prepared.reasoning.as_deref(),
                                    reasoning_only,
                                ) {
                                    if let ActivityThoughtPart::CommandExplanation(id) = &part
                                        && snapshot.card_owner(id) != Some(message.id.as_str())
                                    {
                                        continue;
                                    }
                                    keys.push(match part {
                                        ActivityThoughtPart::Reasoning => {
                                            (owner.clone(), "thought".into())
                                        }
                                        ActivityThoughtPart::Narration => {
                                            (owner.clone(), "answer".into())
                                        }
                                        ActivityThoughtPart::CommandExplanation(id) => {
                                            (TextOwner::Command(id), "explanation".into())
                                        }
                                    });
                                }
                            }
                        } else {
                            if !final_answer
                                && prepared.reasoning.is_some()
                                && snapshot.expanded_message_thoughts.contains(&message.id)
                            {
                                keys.push((owner.clone(), "thought".into()));
                            }
                            if show_message_answer(message, &prepared.display, reasoning_only) {
                                keys.push((owner, "answer".into()));
                            }
                        }
                    }
                    if !reasoning_only {
                        let mut shown = std::collections::HashSet::new();
                        for card in &message.command_cards {
                            if shown.insert(&card.id)
                                && snapshot.card_owner(&card.id) == Some(message.id.as_str())
                            {
                                self.command_text_order(snapshot, card, activity, &mut keys);
                            }
                        }
                        for step in snapshot.message_steps(&message.id) {
                            self.step_text_order(snapshot, step, activity, &mut keys);
                        }
                    }
                }
                AiTranscriptRow::Command { index, .. } => self.command_text_order(
                    snapshot,
                    &snapshot.command_cards[*index],
                    false,
                    &mut keys,
                ),
                AiTranscriptRow::PendingCommand {
                    message_index,
                    card_index,
                    ..
                } => self.command_text_order(
                    snapshot,
                    &snapshot.messages[*message_index].command_cards[*card_index],
                    false,
                    &mut keys,
                ),
                AiTranscriptRow::AgentStep { index, .. } => {
                    self.step_text_order(snapshot, &snapshot.agent_steps[*index], false, &mut keys)
                }
                AiTranscriptRow::AcpApproval { .. } => {}
                AiTranscriptRow::NativeApproval { request_id, .. } => {
                    let owner = TextOwner::Approval(request_id.clone());
                    if let Some(view) = snapshot
                        .native_approvals
                        .iter()
                        .find(|view| view.approval.request_id == *request_id)
                    {
                        keys.push((owner.clone(), "target".into()));
                        keys.push((
                            owner,
                            if view.command.is_some() {
                                "script"
                            } else {
                                "parameters"
                            }
                            .into(),
                        ));
                    }
                }
                AiTranscriptRow::NativeRun { history, .. } => {
                    if let Some(view) = &snapshot.native_run {
                        let owner = TextOwner::Run(view.run_id.clone());
                        if *history {
                            keys.push((owner.clone(), "verification".into()));
                        }
                        if view.status == nyaterm_core::ai::harness::AgentRunStatus::WaitingForUser
                        {
                            for index in 0..view.questions.len() {
                                keys.push((owner.clone(), format!("question-{index}")));
                            }
                        }
                    }
                }
                _ => {}
            }
            result.extend(keys.into_iter().map(|key| (row_index, key)));
        }
        result
    }

    fn step_text_order(
        &self,
        snapshot: &AiPanelSnapshot,
        presentation: &AiAgentStepPresentation,
        _activity: bool,
        keys: &mut Vec<TextKey>,
    ) {
        let step = &presentation.step;
        if !show_activity_step(step) {
            return;
        }
        let owner = TextOwner::Step(step.step_index);
        if step.kind == AiAgentStepKind::FinalAnswer {
            keys.push((owner, "detail".into()));
            return;
        }
        if self.step_has_thought(snapshot, step) && presentation.thought_open {
            keys.push((owner.clone(), "thought".into()));
        }
        if step.command.is_some() {
            keys.push((owner.clone(), "script".into()));
        }
        if step.exit_code.is_some_and(|code| code != 0) {
            keys.push((owner.clone(), "exit-code".into()));
        }
        if step
            .observation
            .as_deref()
            .is_some_and(|output| !output.trim().is_empty())
        {
            if presentation.output_open {
                keys.push((owner, "output".into()));
            }
        } else if matches!(
            step.status,
            AiAgentStepStatus::Failed | AiAgentStepStatus::Rejected | AiAgentStepStatus::Cancelled
        ) {
            keys.push((owner, "detail".into()));
        }
    }

    fn command_text_order(
        &self,
        snapshot: &AiPanelSnapshot,
        card: &AiCommandCard,
        activity: bool,
        keys: &mut Vec<TextKey>,
    ) {
        let owner = TextOwner::Command(card.id.clone());
        let phase = snapshot.command_phase(card);
        if let Some(presentation) = snapshot.command_step(&card.id)
            && self.step_has_thought(snapshot, &presentation.step)
            && presentation.thought_open
        {
            keys.push((owner.clone(), "thought".into()));
        }
        keys.push((owner.clone(), "target-label".into()));
        if phase.offers_approval() {
            keys.push((owner.clone(), "risk-reason".into()));
        }
        keys.push((owner.clone(), "script".into()));
        if let Some(presentation) = snapshot.command_step(&card.id) {
            let step = &presentation.step;
            if matches!(
                phase,
                AiCommandPhase::Failed | AiCommandPhase::Rejected | AiCommandPhase::Cancelled
            ) && step
                .observation
                .as_deref()
                .is_none_or(|output| output.trim().is_empty())
            {
                keys.push((owner.clone(), "detail".into()));
            }
            if step.exit_code.is_some_and(|code| code != 0) {
                keys.push((owner.clone(), "exit-code".into()));
            }
            if presentation.output_open
                && step
                    .observation
                    .as_deref()
                    .is_some_and(|output| !output.trim().is_empty())
            {
                keys.push((owner.clone(), "output".into()));
            }
        }
        if snapshot.expanded_command_details.contains(&card.id) {
            if !activity {
                keys.push((owner.clone(), "explanation".into()));
            }
            for purpose in [
                "target-session",
                "host",
                "risk-reason",
                "expected-effect",
                "rollback",
            ] {
                if purpose == "risk-reason" && phase.offers_approval() {
                    continue;
                }
                keys.push((owner.clone(), purpose.into()));
            }
        }
    }
}
