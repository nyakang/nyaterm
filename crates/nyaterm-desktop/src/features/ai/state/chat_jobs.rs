use super::AiFeatureState;
use super::chat::{AiChatFinishEffect, AiChatLaunch};
use crate::features::ai::presentation::{AiAgentStepKind, AiResponsePhase};
use crate::features::runtime_jobs::{AiAgentStepStatus, AiChatJobOutput, AiChatWorkerEvent};
use futures::channel::mpsc::UnboundedReceiver;
use nyaterm_core::{AiMessage, AiMessageRole, AiMode, truncate_preview, uuid};
use nyaterm_i18n::t;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

impl AiFeatureState {
    pub(in crate::features) fn begin_chat_job(&mut self) -> AiChatLaunch {
        self.clear_acp_requests();
        self.visible_scope_epoch.fetch_add(1, Ordering::AcqRel);
        self.chat.job_id = self.chat.job_id.wrapping_add(1).max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.chat.cancel = Some(cancel.clone());
        self.chat.response_phase = AiResponsePhase::Waiting;
        AiChatLaunch {
            job_id: self.chat.job_id,
            cancel,
            tx: self.chat.tx.clone(),
            session_id: self.chat.session_id.clone(),
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn begin_chat_request(
        &mut self,
        request_prompt: String,
        mode: AiMode,
        source_label: Option<&str>,
    ) -> AiChatLaunch {
        self.begin_chat_request_with_language(request_prompt, mode, source_label, "en".into())
    }

    pub(in crate::features) fn begin_chat_request_with_language(
        &mut self,
        request_prompt: String,
        mode: AiMode,
        source_label: Option<&str>,
        language: String,
    ) -> AiChatLaunch {
        self.agent.task_language = Some(language);
        if let Some(previous) = self.agent.native.take() {
            previous.cancellation.cancel();
        }
        self.chat.provider_session = None;
        let launch = self.begin_chat_job();
        if mode == AiMode::Agent {
            self.agent.task_prompt = Some(request_prompt.clone());
            self.agent.conversation = vec![AiMessage {
                attachments: Vec::new(),
                id: format!("agent-user-{}", uuid()),
                session_id: self.chat.session_id.clone(),
                role: AiMessageRole::User,
                content: request_prompt.clone(),
                created_at: nyaterm_core::now_rfc3339(),
                reasoning_content: None,
                command_cards: Vec::new(),
            }];
            self.agent.json_protocol = false;
            self.agent.step_index = 0;
            self.agent.steps.clear();
            self.agent.thought_expanded.clear();
            self.agent.output_expanded.clear();
            self.upsert_agent_step(
                0,
                AiAgentStepStatus::Planning,
                AiAgentStepKind::Planning,
                "Planning",
                truncate_preview(&request_prompt, 120),
            );
        } else {
            self.agent.task_prompt = None;
            self.agent.conversation.clear();
            self.agent.json_protocol = false;
            self.agent.step_index = 0;
            self.agent.loop_state = None;
            self.agent.steps.clear();
            self.agent.thought_expanded.clear();
            self.agent.output_expanded.clear();
        }
        self.chat.pending = true;
        self.chat.response_preview = if mode == AiMode::Agent {
            t!("ai.status.runningAgentStep").to_string()
        } else {
            t!("ai.status.runningRequest").to_string()
        };
        self.chat.response_preview_placeholder = mode != AiMode::Agent;
        self.chat.command_cards.clear();
        let now = nyaterm_core::now_rfc3339();
        let user_id = self
            .chat
            .attachments
            .submitted
            .as_ref()
            .map(|s| s.id.clone())
            .unwrap_or_else(|| format!("user-{}", uuid()));
        let assistant_id = if self.chat.attachments.submitted.is_some() {
            format!("assistant-{user_id}")
        } else {
            format!("assistant-{}", uuid())
        };
        self.chat
            .messages
            .retain(|message| message.id != user_id && message.id != assistant_id);
        self.chat.messages.push(Arc::new(AiMessage {
            attachments: self.chat.attachments.ready(),
            id: user_id,
            session_id: self.chat.session_id.clone(),
            role: AiMessageRole::User,
            content: request_prompt,
            created_at: now.clone(),
            reasoning_content: None,
            command_cards: Vec::new(),
        }));
        self.chat.messages.push(Arc::new(AiMessage {
            attachments: Vec::new(),
            id: assistant_id.clone(),
            session_id: self.chat.session_id.clone(),
            role: AiMessageRole::Assistant,
            content: String::new(),
            created_at: now,
            reasoning_content: None,
            command_cards: Vec::new(),
        }));
        self.chat.references.selected.clear();
        self.chat.prompt_draft.clear();
        self.chat.quoted_text = None;
        self.chat.close_mention();
        self.chat.streaming_assistant_id = Some(assistant_id);
        self.panel.status = if mode == AiMode::Agent {
            t!("ai.status.agentStepStarted").to_string()
        } else if let Some(source_label) = source_label {
            t!("ai.status.fileActionStarted", source = source_label).to_string()
        } else {
            t!("ai.status.askRequestStarted").to_string()
        };
        self.chat.prepared_request = None;
        launch
    }

    pub(in crate::features) fn cancel_external_profile_runs(&mut self, id: &str) {
        let visible = self.active_scope_key.clone();
        let scopes = self.inactive_scopes.keys().cloned().collect::<Vec<_>>();
        if nyaterm_core::ai::external_agents::profile_id(&self.chat.agent_kind) == Some(id)
            && self.chat_or_agent_is_running()
        {
            self.cancel_chat_and_agent();
        }
        for scope in scopes {
            self.switch_scope(&scope);
            if nyaterm_core::ai::external_agents::profile_id(&self.chat.agent_kind) == Some(id)
                && self.chat_or_agent_is_running()
            {
                self.cancel_chat_and_agent();
            }
        }
        self.switch_scope(&visible);
    }

    pub(in crate::features) fn cancel_all_chats_and_agents(&mut self) {
        // Switching/closing a terminal keeps its running conversation in an
        // inactive scope. Every worker must see cancellation before pool join.
        // Archived conversations cannot contain running jobs.
        let visible = self.active_scope_key.clone();
        let scopes = self.inactive_scopes.keys().cloned().collect::<Vec<_>>();
        self.cancel_chat_and_agent();
        for scope in scopes {
            self.switch_scope(&scope);
            self.cancel_chat_and_agent();
        }
        self.switch_scope(&visible);
    }

    pub(in crate::features) fn cancel_chat_and_agent(&mut self) {
        self.chat.native_task = None;
        if let Some(native) = &mut self.agent.native {
            native.cancellation.cancel();
            native.questionnaire = None;
            native.run.cancel();
        }
        if let Some(cancel) = self.chat.cancel.as_ref() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.chat.job_id = self.chat.job_id.wrapping_add(1).max(1);
        self.clear_acp_requests();
        self.chat.pending = false;
        self.chat.response_phase = AiResponsePhase::Ended;
        self.chat.cancel = None;
        let cancelled_step = self
            .agent
            .loop_state
            .as_ref()
            .map(|state| state.step_index)
            .or_else(|| self.agent.steps.last().map(|step| step.step_index));
        self.agent.loop_state = None;
        self.agent.task_prompt = None;
        self.agent.conversation.clear();
        self.agent.json_protocol = false;
        self.chat.command_cards.clear();
        let cancelled = t!("ai.status.requestCancelled").to_string();
        self.chat.response_preview = cancelled.clone();
        self.chat.response_preview_placeholder = false;
        if let Some(assistant_id) = self.chat.streaming_assistant_id.take()
            && let Some(message) = self
                .chat
                .messages
                .iter_mut()
                .rev()
                .find(|message| message.id == assistant_id)
            && message.content.trim().is_empty()
        {
            let message = Arc::make_mut(message);
            message.content = cancelled.clone();
        }
        self.panel.status = cancelled;
        if let Some(step_index) = cancelled_step {
            self.upsert_agent_step(
                step_index,
                AiAgentStepStatus::Cancelled,
                AiAgentStepKind::Diagnostic,
                "Cancelled",
                "AI Agent request was cancelled",
            );
        }
    }

    pub(in crate::features) fn take_chat_event_receiver(
        &mut self,
    ) -> Option<UnboundedReceiver<AiChatWorkerEvent>> {
        self.chat.rx.take()
    }

    /// Whether a chat request is outstanding, so a worker event is still wanted.
    ///
    /// A cancelled or already-settled request leaves nothing to apply; the
    /// per-event `job_id` checks would reject it anyway, but dropping it here
    /// keeps that intent explicit.
    pub(in crate::features) fn chat_event_is_wanted(&self) -> bool {
        self.chat.pending || self.agent.loop_state.is_some()
    }

    pub(in crate::features) fn apply_chat_delta(
        &mut self,
        job_id: u64,
        text_delta: &str,
        reasoning_delta: Option<&str>,
    ) -> bool {
        if job_id != self.chat.job_id || !self.chat.pending {
            return false;
        }
        if self.chat.response_preview_placeholder {
            self.chat.response_preview.clear();
            self.chat.response_preview_placeholder = false;
        }
        self.chat.response_preview.push_str(text_delta);
        self.chat.response_preview = truncate_preview(&self.chat.response_preview, 320);
        if let Some(assistant_id) = self.chat.streaming_assistant_id.as_deref()
            && let Some(message) = self
                .chat
                .messages
                .iter_mut()
                .rev()
                .find(|message| message.id == assistant_id)
        {
            let message = Arc::make_mut(message);
            message.content.push_str(text_delta);
            if let Some(delta) = reasoning_delta.filter(|delta| !delta.trim().is_empty()) {
                message
                    .reasoning_content
                    .get_or_insert_with(String::new)
                    .push_str(delta);
            }
        }
        self.refresh_response_phase();
        self.panel.status = if reasoning_delta.is_some_and(|delta| !delta.trim().is_empty()) {
            "AI stream receiving; reasoning captured".to_string()
        } else {
            "AI stream receiving".to_string()
        };
        true
    }

    pub(in crate::features) fn apply_agent_tool_delta(
        &mut self,
        job_id: u64,
        tool_name: Option<&str>,
        arguments_delta_len: usize,
    ) -> bool {
        if job_id != self.chat.job_id || !self.chat.pending {
            return false;
        }
        self.chat.response_phase = AiResponsePhase::ToolArguments;
        let step_index = self.last_agent_step_index();
        let tool_label = tool_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| {
                // Argument and ACP status deltas can omit the previously supplied name.
                self.agent
                    .steps
                    .iter()
                    .find(|step| {
                        step.step_index == step_index
                            && step.kind == AiAgentStepKind::ToolProgress
                            && matches!(
                                step.status,
                                AiAgentStepStatus::Tool | AiAgentStepStatus::Running
                            )
                    })
                    .and_then(|step| step.title.strip_prefix("Tool "))
                    .filter(|name| !name.trim().is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "tool".into());
        self.panel.status = if arguments_delta_len == 0 {
            format!("AI Agent selected {tool_label}")
        } else {
            format!("AI Agent streaming {tool_label} arguments (+{arguments_delta_len} chars)")
        };
        self.upsert_agent_step(
            step_index,
            AiAgentStepStatus::Tool,
            AiAgentStepKind::ToolProgress,
            format!("Tool {tool_label}"),
            if arguments_delta_len == 0 {
                "Provider selected an Agent tool".to_string()
            } else {
                format!("Streaming arguments (+{arguments_delta_len} chars)")
            },
        );
        true
    }

    pub(in crate::features) fn apply_agent_protocol_fallback(&mut self, job_id: u64) -> bool {
        if !self.reset_agent_response_for_retry(job_id) {
            return false;
        }
        self.panel.status = "AI Agent retrying with JSON protocol".to_string();
        self.agent.json_protocol = true;
        true
    }

    pub(in crate::features) fn apply_agent_protocol_repair(&mut self, job_id: u64) -> bool {
        if !self.reset_agent_response_for_retry(job_id) {
            return false;
        }
        self.panel.status = "AI Agent correcting an invalid response (retry 1/1)".to_string();
        true
    }

    pub(super) fn reset_agent_response_for_retry(&mut self, job_id: u64) -> bool {
        if job_id != self.chat.job_id || !self.chat.pending {
            return false;
        }
        if let Some(assistant_id) = self.chat.streaming_assistant_id.as_deref()
            && let Some(message) = self
                .chat
                .messages
                .iter_mut()
                .rev()
                .find(|message| message.id == assistant_id)
        {
            let message = Arc::make_mut(message);
            message.content.clear();
            message.reasoning_content = None;
        }
        self.chat.response_phase = AiResponsePhase::Waiting;
        self.chat.response_preview.clear();
        true
    }

    pub(in crate::features) fn finish_chat_job(
        &mut self,
        job_id: u64,
        session_id: String,
        result: Result<AiChatJobOutput, String>,
    ) -> Option<AiChatFinishEffect> {
        if job_id != self.chat.job_id || session_id != self.chat.session_id || !self.chat.pending {
            return None;
        }
        self.clear_acp_requests();
        self.chat.pending = false;
        self.chat.response_phase = AiResponsePhase::Ended;
        self.chat.cancel = None;
        match result {
            Ok(output) => {
                if output.native_decision.is_none() {
                    self.chat.attachments.complete();
                }
                if let Some(metadata) = &output.metadata {
                    let id = self
                        .chat
                        .streaming_assistant_id
                        .clone()
                        .unwrap_or_else(|| job_id.to_string());
                    self.chat.response_metadata.insert(id, metadata.clone());
                }
                let has_native_call = output.native_decision.is_some();
                if output.mode == AiMode::Agent && !has_native_call {
                    self.agent.conversation.push(AiMessage {
                        attachments: Vec::new(),
                        id: format!("agent-assistant-{}", uuid()),
                        session_id: self.chat.session_id.clone(),
                        role: AiMessageRole::Assistant,
                        content: output.text.clone(),
                        created_at: nyaterm_core::now_rfc3339(),
                        reasoning_content: output.reasoning.clone(),
                        command_cards: output.command_cards.clone(),
                    });
                }
                let command_count = output.command_cards.len();
                self.chat.response_preview = if output.text.trim().is_empty() {
                    "AI returned an empty response".to_string()
                } else {
                    truncate_preview(&output.text, 320)
                };
                let mode_label = if output.mode == AiMode::Agent {
                    "AI Agent"
                } else {
                    "AI Ask"
                };
                let mut status =
                    format!("{mode_label} completed; {command_count} command card(s) parsed");
                if output.reasoning.is_some() {
                    status.push_str("; reasoning captured");
                }
                if let Some(note) = output.approval_note.as_deref() {
                    status.push_str("; ");
                    status.push_str(note);
                }
                if output.mode == AiMode::Agent
                    && !has_native_call
                    && command_count > 0
                    && !output.auto_execute_first
                {
                    status.push_str("; awaiting command approval");
                }
                self.panel.status = status;
                if output.mode == AiMode::Agent && !has_native_call {
                    let (step_status, step_title) = if command_count == 0 && !has_native_call {
                        (AiAgentStepStatus::Completed, "Final Answer")
                    } else if output.auto_execute_first {
                        (AiAgentStepStatus::Running, "Auto Execute")
                    } else {
                        (AiAgentStepStatus::NeedsApproval, "Needs Approval")
                    };
                    self.upsert_agent_step(
                        self.last_agent_step_index(),
                        step_status,
                        if command_count == 0 && !has_native_call {
                            AiAgentStepKind::FinalAnswer
                        } else {
                            AiAgentStepKind::ToolProgress
                        },
                        step_title,
                        if command_count == 0 && !has_native_call {
                            output.text.clone()
                        } else {
                            truncate_preview(&output.text, 140)
                        },
                    );
                }
                if output.mode == AiMode::Agent && !has_native_call {
                    let source_message_id = self.chat.streaming_assistant_id.clone();
                    let step_index = self.last_agent_step_index();
                    if let Some(step) = self
                        .agent
                        .steps
                        .iter_mut()
                        .find(|step| step.step_index == step_index)
                    {
                        step.source_message_id = source_message_id;
                        step.command_card_id =
                            output.command_cards.first().map(|card| card.id.clone());
                        if let Some(card) = output.command_cards.first() {
                            step.command = Some(card.command.clone());
                            step.thought = output.reasoning.clone();
                            step.detail = output.approval_note.clone().unwrap_or_default();
                        }
                    }
                }
                self.chat.command_cards = output.command_cards.clone();
                if let Some(assistant_id) = self.chat.streaming_assistant_id.take()
                    && let Some(message) = self
                        .chat
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|message| message.id == assistant_id)
                {
                    let message = Arc::make_mut(message);
                    if !output.text.trim().is_empty() {
                        message.content = output.text.clone();
                    } else if !output.command_cards.is_empty() {
                        message.content.clear();
                    } else if message.content.trim().is_empty() {
                        message.content = "AI returned an empty response".to_string();
                    }
                    message.reasoning_content = output.reasoning;
                    message.command_cards = output.command_cards;
                }
                if output.mode == AiMode::Agent && command_count == 0 && !has_native_call {
                    self.agent.loop_state = None;
                    self.agent.task_prompt = None;
                }
                Some(AiChatFinishEffect {
                    session_id,
                    succeeded: true,
                    // The submitted prompt was cleared when the request
                    // started. Text entered during the run is the next draft.
                    clear_prompt_input: false,
                    refresh_usage_counts: true,
                    auto_execute_first: output.auto_execute_first
                        && !self.chat.command_cards.is_empty(),
                })
            }
            Err(error) => {
                if self.chat.prompt_draft.is_empty()
                    && let Some(submission) = &self.chat.attachments.submitted
                {
                    self.chat.prompt_draft = submission.draft.clone();
                    self.chat.handoff_target =
                        self.agent.native.as_ref().and_then(|n| n.handoff.clone());
                }
                if let Some(native) = &mut self.agent.native {
                    native.run.status = nyaterm_core::ai::harness::AgentRunStatus::Failed;
                    native.cancellation.cancel();
                }
                self.chat.response_preview = format!("AI request failed: {error}");
                self.chat.command_cards.clear();
                self.panel.status = self.chat.response_preview.clone();
                if let Some(assistant_id) = self.chat.streaming_assistant_id.take()
                    && let Some(message) = self
                        .chat
                        .messages
                        .iter_mut()
                        .rev()
                        .find(|message| message.id == assistant_id)
                {
                    let message = Arc::make_mut(message);
                    message.content = format!("AI request failed: {error}");
                }
                if self.agent.task_prompt.is_some() {
                    self.upsert_agent_step(
                        self.last_agent_step_index(),
                        AiAgentStepStatus::Failed,
                        AiAgentStepKind::Diagnostic,
                        "Failed",
                        truncate_preview(&error, 140),
                    );
                    self.agent.task_prompt = None;
                    self.agent.conversation.clear();
                    self.agent.loop_state = None;
                }
                Some(AiChatFinishEffect {
                    session_id,
                    succeeded: false,
                    clear_prompt_input: false,
                    refresh_usage_counts: false,
                    auto_execute_first: false,
                })
            }
        }
    }
}
