use crate::features::ai::panel::messages::disclosure;
use crate::features::ai::panel::{AiPanel, AiPanelSnapshot};
use gpui::{Context, IntoElement};
pub(super) use nyaterm_ai_gpui::transcript::{AiTranscriptRow, AiTranscriptUpdate};
use nyaterm_ai_gpui::transcript::{ExternalRowKey, TranscriptInvalidation};
use nyaterm_i18n::t;

impl AiPanel {
    pub(super) fn ai_transcript_row(
        &self,
        snapshot: &AiPanelSnapshot,
        row: &AiTranscriptRow,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match row {
            AiTranscriptRow::Empty => self.ai_empty_transcript(snapshot, cx),
            AiTranscriptRow::Message { index, .. } => self
                .ai_message_bubble(snapshot, &snapshot.messages[*index], cx)
                .into_any_element(),
            AiTranscriptRow::ActivityMessage {
                index,
                reasoning_only,
                ..
            } => {
                self.ai_activity_message(snapshot, &snapshot.messages[*index], *reasoning_only, cx)
            }
            AiTranscriptRow::FinalMessage { index, .. } => {
                self.ai_final_message(snapshot, &snapshot.messages[*index], cx)
            }
            AiTranscriptRow::Execution { group } => self.ai_execution_header(snapshot, group, cx),
            AiTranscriptRow::AcpApproval { index, .. } => self
                .acp_approval_card(snapshot, &snapshot.acp_approvals[*index], cx)
                .into_any_element(),
            AiTranscriptRow::NativeApproval { index, .. } => self
                .native_approval_card(snapshot, &snapshot.native_approvals[*index], cx)
                .into_any_element(),
            AiTranscriptRow::NativeRun { history, .. } => self
                .native_run_card(
                    snapshot,
                    snapshot.native_run.clone().expect("projected native run"),
                    *history,
                    cx,
                )
                .into_any_element(),
            AiTranscriptRow::PendingCommand {
                message_index,
                card_index,
                ..
            } => self.ai_command_card_view(
                snapshot,
                snapshot.messages[*message_index].command_cards[*card_index].clone(),
                cx,
            ),
            AiTranscriptRow::AgentHeader => disclosure(
                "ai-agent-history".into(),
                t!("ai.agentActivityHistory"),
                snapshot.agent_history_expanded,
                cx.listener(|panel, _, _, cx| {
                    panel.with_app(cx, |app, cx| {
                        app.ai.toggle_agent_history();
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                }),
            ),
            AiTranscriptRow::AgentStep { index, .. } => {
                self.ai_agent_step_card(snapshot, snapshot.agent_steps[*index].clone(), cx)
            }
            AiTranscriptRow::Command { index, .. } => {
                self.ai_command_card_view(snapshot, snapshot.command_cards[*index].clone(), cx)
            }
        }
    }
}

impl AiPanelSnapshot {
    pub(super) fn transcript_view(&self) -> nyaterm_ai_gpui::transcript::TranscriptView<'_> {
        use nyaterm_ai_gpui::transcript::{NativeRunSummary, TranscriptView};
        TranscriptView {
            index: &self.index,
            current_ai_session_id: &self.current_ai_session_id,
            owner_terminal_id: &self.owner_terminal_id,
            owner_connection_id: &self.owner_connection_id,
            messages: &self.messages,
            agent_steps: &self.agent_steps,
            command_cards: &self.command_cards,
            running: self.running,
            streaming_assistant_id: &self.streaming_assistant_id,
            response_phase: self.response_phase,
            expanded_message_thoughts: &self.expanded_message_thoughts,
            expanded_command_details: &self.expanded_command_details,
            expanded_command_scripts: &self.expanded_command_scripts,
            expanded_execution_groups: &self.expanded_execution_groups,
            expanded_execution_plans: &self.expanded_execution_plans,
            agent_history_expanded: self.agent_history_expanded,
            native_run: self.native_run.as_ref().map(|view| NativeRunSummary {
                run_id: &view.run_id,
                status: view.status,
                plan: &view.plan,
                has_questions: !view.questions.is_empty(),
                has_verification: view.verification.is_some(),
            }),
            native_approvals: self
                .native_approvals
                .iter()
                .map(|view| view.approval.request_id.as_str())
                .collect(),
            acp_approvals: self
                .acp_approvals
                .iter()
                .map(|view| view.id.as_str())
                .collect(),
        }
    }
}

pub(super) fn transcript_update(
    previous: Option<&AiPanelSnapshot>,
    next: &AiPanelSnapshot,
    old_rows: &[AiTranscriptRow],
    rows: &[AiTranscriptRow],
) -> AiTranscriptUpdate {
    let mut invalidation = TranscriptInvalidation::default();
    if let Some(previous) = previous {
        invalidation.layout_changed = previous.chrome.palette != next.chrome.palette
            || previous.chrome.metrics != next.chrome.metrics
            || previous.ui_font_family != next.ui_font_family
            || previous.chrome.viewport_width != next.chrome.viewport_width
            || previous.chrome.viewport_height != next.chrome.viewport_height;
        invalidation.introduction_changed = previous.enabled != next.enabled
            || previous.external_agent != next.external_agent
            || previous.selected_model_id != next.selected_model_id
            || previous.enabled_models.is_empty() != next.enabled_models.is_empty();
        for approval in next.native_approvals.iter() {
            if previous
                .native_approvals
                .iter()
                .find(|old| old.approval.request_id == approval.approval.request_id)
                != Some(approval)
            {
                invalidation
                    .external_changed
                    .push(ExternalRowKey::NativeApproval(
                        approval.approval.request_id.clone(),
                    ));
            }
        }
        for approval in next.acp_approvals.iter() {
            if previous
                .acp_approvals
                .iter()
                .find(|old| old.id == approval.id)
                != Some(approval)
            {
                invalidation
                    .external_changed
                    .push(ExternalRowKey::AcpApproval(approval.id.clone()));
            }
        }
        if let Some(next_run) = &next.native_run {
            let changed = previous.native_run.as_ref().is_none_or(|old| {
                old.run_id != next_run.run_id
                    || old.call_id != next_run.call_id
                    || old.status != next_run.status
                    || old.plan != next_run.plan
                    || old.questions != next_run.questions
                    || old.verification != next_run.verification
            });
            if changed {
                invalidation
                    .external_changed
                    .push(ExternalRowKey::NativeRun(next_run.run_id.clone()));
            }
        }
    }
    let previous = previous.map(AiPanelSnapshot::transcript_view);
    let next = next.transcript_view();
    AiTranscriptUpdate::between(previous.as_ref(), &next, old_rows, rows, &invalidation)
}
