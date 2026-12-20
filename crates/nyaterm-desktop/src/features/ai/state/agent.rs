use super::chat::AiChatLaunch;
use super::{AiFeatureState, harness};
use crate::features::ai::agent_management::{AgentCommand, AgentJobEvent, AgentManagementView};
use crate::features::ai::presentation::AiAgentStepKind;
use crate::features::runtime_jobs::{AiAgentLoopState, AiAgentStepStatus, AiAgentStepView};
use futures::channel::mpsc::UnboundedReceiver;
use nyaterm_core::{AgentCommandExecutionMode, AiAgentKind, AiMessage, AiMessageRole, uuid};
use rust_i18n::t;
use std::collections::HashSet;
use std::sync::Arc;

#[derive(PartialEq, Eq)]
pub(in crate::features::ai) struct AgentAutoConfirmation {
    kind: AiAgentKind,
    revision: Option<u64>,
    previous: AgentCommandExecutionMode,
}

/// Agent loop: the running task, its steps and their disclosure state.
pub(super) struct AiAgentState {
    pub(super) native: Option<harness::NativeRunState>,
    pub(super) task_prompt: Option<String>,
    /// Legacy runs only; native runs own their language in NativeRunState::request.
    pub(super) task_language: Option<String>,
    pub(super) conversation: Vec<AiMessage>,
    pub(super) json_protocol: bool,
    pub(super) step_index: u16,
    pub(super) loop_state: Option<AiAgentLoopState>,
    pub(super) steps: Vec<AiAgentStepView>,
    pub(super) thought_expanded: HashSet<u16>,
    pub(super) output_expanded: HashSet<u16>,
}

impl AiAgentState {
    pub(super) fn fresh() -> Self {
        Self {
            native: None,
            task_prompt: None,
            task_language: None,
            conversation: Vec::new(),
            json_protocol: false,
            step_index: 0,
            loop_state: None,
            steps: Vec::new(),
            thought_expanded: HashSet::new(),
            output_expanded: HashSet::new(),
        }
    }
}
impl AiFeatureState {
    pub(in crate::features) fn agent_steps(&self) -> &[AiAgentStepView] {
        &self.agent.steps
    }

    pub(in crate::features) fn toggle_agent_thought_expanded(&mut self, step_index: u16) {
        if !self.agent.thought_expanded.remove(&step_index) {
            self.agent.thought_expanded.insert(step_index);
        }
    }

    pub(in crate::features) fn toggle_agent_output_expanded(&mut self, step_index: u16) {
        if !self.agent.output_expanded.remove(&step_index) {
            self.agent.output_expanded.insert(step_index);
        }
    }

    pub(in crate::features) fn agent_task_prompt_or_preview(&self) -> String {
        self.agent
            .task_prompt
            .clone()
            .unwrap_or_else(|| self.chat.response_preview.clone())
    }

    pub(in crate::features) fn begin_agent_step(
        &mut self,
        max_steps: u16,
    ) -> Result<(String, u16), String> {
        if let Some(native) = &self.agent.native {
            return Ok((
                native.run.objective.clone(),
                native.run.used_steps.saturating_sub(1),
            ));
        }
        let step_index = self.agent.step_index;
        if step_index.saturating_add(1) >= max_steps {
            self.agent.loop_state = None;
            self.agent.task_prompt = None;
            self.agent.conversation.clear();
            self.chat.command_cards.clear();
            return Err(t!("ai.status.agentMaxStepLimit", max = max_steps).to_string());
        }
        self.agent.step_index = self.agent.step_index.saturating_add(1);
        Ok((self.agent_task_prompt_or_preview(), step_index))
    }

    pub(in crate::features) fn set_agent_loop(&mut self, state: AiAgentLoopState) {
        if let Some(card_id) = state.command_card_id.as_deref() {
            self.associate_agent_command(state.step_index, card_id);
        }
        self.agent.loop_state = Some(state);
    }

    pub(in crate::features) fn take_agent_loop_for_session(
        &mut self,
        session_id: &str,
    ) -> Option<AiAgentLoopState> {
        if !self
            .agent
            .loop_state
            .as_ref()
            .is_some_and(|state| state.terminal_session_id == session_id)
        {
            return None;
        }
        let state = self.agent.loop_state.take()?;
        Some(state)
    }

    pub(in crate::features) fn begin_agent_continuation(
        &mut self,
        state: &AiAgentLoopState,
        observation_message: &str,
    ) -> Option<AiChatLaunch> {
        // A completion from another conversation must never create a response
        // or reclaim the active conversation's streaming message.
        if state.ai_session_id != self.chat.session_id {
            return None;
        }
        if self.chat.pending {
            self.agent.loop_state = Some(state.clone());
            return None;
        }
        let mut launch = self.begin_chat_job();
        self.agent.conversation.push(AiMessage {
            attachments: Vec::new(),
            id: format!("agent-observation-{}", uuid()),
            session_id: state.ai_session_id.clone(),
            role: AiMessageRole::User,
            content: observation_message.to_string(),
            created_at: nyaterm_core::now_rfc3339(),
            reasoning_content: None,
            command_cards: Vec::new(),
        });
        launch.session_id = state.ai_session_id.clone();
        let assistant_id = format!("assistant-{}", uuid());
        self.chat.messages.push(Arc::new(AiMessage {
            attachments: Vec::new(),
            id: assistant_id.clone(),
            session_id: state.ai_session_id.clone(),
            role: AiMessageRole::Assistant,
            content: String::new(),
            created_at: nyaterm_core::now_rfc3339(),
            reasoning_content: None,
            command_cards: Vec::new(),
        }));
        self.chat.streaming_assistant_id = Some(assistant_id);
        self.chat.pending = true;
        self.chat.response_preview = t!(
            "ai.status.agentContinuationStep",
            step = state.step_index + 2,
            total = state.max_steps
        )
        .to_string();
        self.chat.response_preview_placeholder = false;
        self.chat.command_cards.clear();
        self.panel.status = self.chat.response_preview.clone();
        self.upsert_agent_step(
            state.step_index.saturating_add(1),
            AiAgentStepStatus::Planning,
            AiAgentStepKind::Planning,
            t!("ai.status.planning").to_string(),
            t!("ai.status.continuingFromObservation").to_string(),
        );
        Some(launch)
    }

    pub(in crate::features) fn agent_task_language(&self) -> &str {
        self.agent
            .native
            .as_ref()
            .map(|native| native.request.options.language.as_str())
            .or(self.agent.task_language.as_deref())
            .unwrap_or("en")
    }

    pub(in crate::features) fn agent_conversation_snapshot(&self) -> Vec<AiMessage> {
        self.agent.conversation.clone()
    }

    pub(in crate::features) fn agent_uses_json_protocol(&self) -> bool {
        self.agent.json_protocol
    }

    pub(in crate::features) fn agent_thought_is_expanded(&self, step_index: u16) -> bool {
        self.agent.thought_expanded.contains(&step_index)
    }

    pub(in crate::features) fn agent_output_is_expanded(&self, step_index: u16) -> bool {
        self.agent.output_expanded.contains(&step_index)
    }

    fn auto_confirmation_target(&self) -> Option<AgentAutoConfirmation> {
        let kind = self.chat_agent_kind();
        let revision =
            nyaterm_core::ai::external_agents::resolve_profile(self.settings_config(), &kind)
                .map(|profile| profile.revision);
        Some(AgentAutoConfirmation {
            kind,
            revision,
            previous: self.command_execution_mode()?,
        })
    }

    pub(in crate::features::ai) fn request_agent_auto_confirm(
        &mut self,
    ) -> Option<AgentAutoConfirmation> {
        self.close_transient_menus();
        self.auto_confirmation_target()
    }

    pub(in crate::features::ai) fn confirm_agent_auto_execution(
        &mut self,
        target: &AgentAutoConfirmation,
    ) -> bool {
        if self.auto_confirmation_target().as_ref() != Some(target) {
            return false;
        }
        self.set_settings_command_mode(AgentCommandExecutionMode::Auto)
    }

    pub(in crate::features) fn last_agent_step_index(&self) -> u16 {
        if self.agent.native.is_some() {
            return self.agent.step_index;
        }
        self.agent
            .steps
            .last()
            .map(|step| step.step_index)
            .unwrap_or(0)
    }

    pub(in crate::features) fn agent_loop_snapshot(&self) -> Option<AiAgentLoopState> {
        self.agent.loop_state.clone()
    }

    pub(in crate::features) fn reset_agent_runtime(&mut self) {
        self.agent.loop_state = None;
    }

    pub(in crate::features) fn shutdown_agent_management_worker(
        &mut self,
    ) -> Option<std::thread::JoinHandle<()>> {
        self.agent_management.begin_shutdown()
    }

    pub(in crate::features) fn agent_management_view(&self) -> &AgentManagementView {
        self.agent_management.view()
    }

    pub(in crate::features) fn set_agent_management_error(&mut self, error: String) {
        self.agent_management.set_error(error);
    }

    pub(in crate::features) fn submit_agent_command(
        &mut self,
        command: AgentCommand,
        store: nyaterm_store::StoreBlockingClient,
        executor: gpui::BackgroundExecutor,
    ) -> bool {
        self.agent_management.submit(command, store, executor)
    }

    pub(in crate::features) fn take_agent_events(
        &mut self,
    ) -> Option<UnboundedReceiver<AgentJobEvent>> {
        self.agent_management.take_events()
    }

    pub(in crate::features) fn apply_agent_event(
        &mut self,
        event: AgentJobEvent,
    ) -> Option<String> {
        self.agent_management.apply_job(event)
    }
}
