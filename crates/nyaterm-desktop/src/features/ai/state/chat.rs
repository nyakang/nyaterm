use super::{AiFeatureState, attachments};
use crate::features::ai::presentation::{AiAgentStepKind, AiResponsePhase};
use crate::features::runtime_jobs::{AiAgentStepStatus, AiChatWorkerEvent};
use crate::models::AiPreparedRequest;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui::FocusHandle;
use nyaterm_core::{AiAgentKind, AiCommandCard, AiMessage, AiMode, AiSettings, uuid};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Composer, in-flight request and the visible transcript.
pub(super) struct AiChatState {
    pub(super) codex_choices: HashMap<String, nyaterm_core::ai::external_agents::CodexSelection>,
    pub(super) references: super::references::References,
    pub(super) attachments: attachments::AttachmentState,
    pub(super) acp_questions: Vec<super::acp::PendingQuestions>,
    pub(super) acp_approvals: Vec<nyaterm_agent_client::acp::permissions::AgentPermissionRequest>,
    pub(super) native_task: Option<crate::ai_runtime::AiTask>,
    pub(super) response_metadata: HashMap<String, nyaterm_core::ai::completion::AiResponseMetadata>,
    pub(super) provider_session: Option<Arc<crate::http::ai::AiProviderSession>>,
    pub(super) tx: UnboundedSender<AiChatWorkerEvent>,
    /// Taken once by `NyaTermApp::start_ai_chat_event_drain`, which owns
    /// delivery from then on. `None` afterwards, so a second start is a no-op.
    pub(super) rx: Option<UnboundedReceiver<AiChatWorkerEvent>>,
    pub(super) pending: bool,
    pub(super) job_id: u64,
    pub(super) cancel: Option<Arc<AtomicBool>>,
    pub(super) session_id: String,
    pub(super) run_mode: AiMode,
    pub(super) agent_kind: AiAgentKind,
    pub(super) prompt_draft: String,
    pub(super) handoff_target: Option<(String, u64)>,
    pub(super) target_session_ids: Vec<String>,
    pub(super) mention_open: bool,
    pub(super) mention_query: String,
    pub(super) mention_index: usize,
    pub(super) prepared_request: Option<AiPreparedRequest>,
    pub(super) response_preview: String,
    /// True while `response_preview` holds the localized "Running AI request…"
    /// placeholder rather than streamed text. Prevents comparing translated copy.
    pub(super) response_preview_placeholder: bool,
    pub(super) messages: Vec<Arc<AiMessage>>,
    pub(super) streaming_assistant_id: Option<String>,
    pub(super) response_phase: AiResponsePhase,
    pub(super) thought_expanded: HashSet<String>,
    pub(super) command_details_expanded: HashSet<String>,
    pub(super) command_scripts_expanded: HashSet<String>,
    pub(super) agent_history_expanded: bool,
    pub(super) execution_groups_expanded: HashSet<String>,
    pub(super) execution_plans_expanded: HashSet<String>,
    pub(super) quoted_text: Option<String>,
    pub(super) command_cards: Vec<AiCommandCard>,
    pub(super) focus: FocusHandle,
    pub(super) focus_pending: bool,
}
impl AiChatState {
    pub(super) fn fresh(
        tx: UnboundedSender<AiChatWorkerEvent>,
        focus: FocusHandle,
        run_mode: AiMode,
        agent_kind: AiAgentKind,
    ) -> Self {
        Self {
            tx,
            rx: None,
            codex_choices: HashMap::new(),
            acp_approvals: Vec::new(),
            acp_questions: Vec::new(),
            native_task: None,
            response_metadata: HashMap::new(),
            provider_session: None,
            pending: false,
            job_id: 0,
            cancel: None,
            session_id: format!("ai-session-{}", uuid()),
            run_mode,
            agent_kind,
            references: Default::default(),
            attachments: Default::default(),
            prompt_draft: String::new(),
            handoff_target: None,
            target_session_ids: Vec::new(),
            mention_open: false,
            mention_query: String::new(),
            mention_index: 0,
            prepared_request: None,
            response_preview: "Ask mode ready".to_string(),
            response_preview_placeholder: false,
            messages: Vec::new(),
            streaming_assistant_id: None,
            response_phase: AiResponsePhase::Ended,
            thought_expanded: HashSet::new(),
            command_details_expanded: HashSet::new(),
            command_scripts_expanded: HashSet::new(),
            agent_history_expanded: false,
            execution_groups_expanded: HashSet::new(),
            execution_plans_expanded: HashSet::new(),
            quoted_text: None,
            command_cards: Vec::new(),
            focus,
            focus_pending: false,
        }
    }
}
pub(in crate::features) struct AiChatLaunch {
    pub(in crate::features) job_id: u64,
    pub(in crate::features) cancel: Arc<AtomicBool>,
    pub(in crate::features) tx: UnboundedSender<AiChatWorkerEvent>,
    pub(in crate::features) session_id: String,
}

pub(in crate::features) struct AiChatFinishEffect {
    pub(in crate::features) session_id: String,
    pub(in crate::features) succeeded: bool,
    pub(in crate::features) clear_prompt_input: bool,
    pub(in crate::features) refresh_usage_counts: bool,
    pub(in crate::features) auto_execute_first: bool,
}
impl AiChatState {
    /// Tracks the trailing `@mention` the composer is currently completing.
    ///
    /// Only a trailing run with no whitespace counts, so the picker closes as
    /// soon as the user types past the mention. The rules are unchanged.
    pub(super) fn sync_mention_from_prompt(&mut self) {
        let Some(at_index) = self.prompt_draft.rfind('@') else {
            self.close_mention();
            return;
        };
        let query = &self.prompt_draft[at_index + 1..];
        if query.chars().any(char::is_whitespace) {
            self.close_mention();
            return;
        }
        if self.mention_query != query {
            self.mention_query = query.to_string();
            self.mention_index = 0;
        }
        self.mention_open = true;
    }

    pub(super) fn close_mention(&mut self) {
        self.mention_open = false;
        self.mention_query.clear();
        self.mention_index = 0;
    }
}
impl AiFeatureState {
    pub(in crate::features) fn run_settings(&self) -> &AiSettings {
        self.chat
            .provider_session
            .as_ref()
            .map(|session| &session.settings)
            .unwrap_or(&self.settings.config)
    }

    pub(in crate::features) fn provider_session(
        &mut self,
        request: &nyaterm_core::ai::AiChatRequest,
    ) -> Result<Arc<crate::http::ai::AiProviderSession>, String> {
        if let Some(session) = &self.chat.provider_session {
            return Ok(session.clone());
        }
        let session =
            crate::http::ai::AiProviderSession::new(self.settings.config.clone(), request)
                .map_err(|error| error.to_string())?;
        self.chat.provider_session = Some(session.clone());
        Ok(session)
    }

    pub(in crate::features) fn native_network_cancel(&self) -> tokio_util::sync::CancellationToken {
        self.agent
            .native
            .as_ref()
            .map(|native| native.cancellation.child_token())
            .unwrap_or_default()
    }

    pub(in crate::features) fn own_native_task(&mut self, task: crate::ai_runtime::AiTask) {
        self.chat.native_task = Some(task);
    }

    pub(in crate::features) fn chat_or_agent_is_running(&self) -> bool {
        self.chat.pending || self.agent.loop_state.is_some() || self.agent.task_prompt.is_some()
    }

    pub(in crate::features) fn chat_or_agent_is_running_in_scope(&self, scope: &str) -> bool {
        if scope == self.active_scope_key {
            return self.chat_or_agent_is_running();
        }
        self.inactive_scopes.get(scope).is_some_and(|state| {
            state.chat.pending
                || state.agent.loop_state.is_some()
                || state.agent.task_prompt.is_some()
        })
    }

    pub(in crate::features) fn agent_task_is_active(&self) -> bool {
        self.agent.task_prompt.is_some()
    }

    pub(in crate::features) fn current_agent_command_card(&self, card_id: &str) -> bool {
        self.agent_task_is_active()
            && self.agent.steps.iter().any(|step| {
                step.command_card_id.as_deref() == Some(card_id)
                    && (step.status == AiAgentStepStatus::NeedsApproval
                        || (step.status == AiAgentStepStatus::Running
                            && step.kind == AiAgentStepKind::ToolProgress))
            })
            && self
                .chat
                .command_cards
                .iter()
                .any(|card| card.id == card_id)
    }

    pub(in crate::features) fn chat_is_pending(&self) -> bool {
        self.chat.pending
    }

    pub(in crate::features) fn chat_focus(&self) -> &FocusHandle {
        &self.chat.focus
    }

    pub(in crate::features) fn chat_focus_is_pending(&self) -> bool {
        self.chat.focus_pending
    }

    pub(in crate::features) fn take_chat_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.chat.focus_pending)
    }

    pub(in crate::features) fn chat_session_id(&self) -> &str {
        &self.chat.session_id
    }

    pub(in crate::features) fn chat_run_mode(&self) -> AiMode {
        if self.chat.run_mode == AiMode::Agent
            && !nyaterm_core::ai::external_agents::is_enabled(
                &self.settings.config,
                &self.chat.agent_kind,
            )
        {
            return AiMode::Ask;
        }
        self.chat.run_mode.clone()
    }

    pub(in crate::features) fn chat_agent_kind(&self) -> AiAgentKind {
        if self.chat_run_mode() == AiMode::Ask {
            AiAgentKind::Nyaterm
        } else {
            self.chat.agent_kind.clone()
        }
    }

    /// The agent runtime to restore when switching from Ask to Agent, falling
    /// back to NyaTerm when the remembered external runtime was disabled.
    pub(in crate::features) fn last_agent_kind(&self) -> AiAgentKind {
        if nyaterm_core::ai::external_agents::is_enabled(
            &self.settings.config,
            &self.panel.last_agent_kind,
        ) {
            self.panel.last_agent_kind.clone()
        } else {
            AiAgentKind::Nyaterm
        }
    }

    pub(in crate::features) fn set_chat_run_mode(
        &mut self,
        mode: AiMode,
        kind: AiAgentKind,
    ) -> bool {
        if mode == AiMode::Agent
            && !nyaterm_core::ai::external_agents::is_enabled(&self.settings.config, &kind)
        {
            return false;
        }
        let kind = if mode == AiMode::Ask {
            AiAgentKind::Nyaterm
        } else {
            self.panel.last_agent_kind = kind.clone();
            kind
        };
        self.settings.config.default_mode = mode.clone();
        self.settings.config.default_agent_kind = kind.clone();
        self.close_execution_menu();
        self.chat.run_mode = mode;
        self.chat.agent_kind = kind;
        true
    }

    pub(in crate::features) fn prepare_handoff(&mut self, target: (String, u64)) {
        self.chat.run_mode = AiMode::Agent;
        self.chat.agent_kind = AiAgentKind::Nyaterm;
        self.chat.handoff_target = Some(target);
    }

    pub(in crate::features) fn handoff_target(&self) -> Option<&(String, u64)> {
        self.chat.handoff_target.as_ref()
    }

    pub(in crate::features) fn chat_prompt_draft(&self) -> &str {
        &self.chat.prompt_draft
    }

    pub(in crate::features) fn chat_request_prompt(&self) -> Option<String> {
        let prompt = self.chat.prompt_draft.trim();
        if prompt.is_empty() && self.chat.attachments.items.is_empty() {
            return None;
        }
        Some(
            self.chat
                .quoted_text
                .as_deref()
                .map(str::trim)
                .filter(|quoted| !quoted.is_empty())
                .map(|quoted| format!("> {quoted}\n\n{prompt}"))
                .unwrap_or_else(|| prompt.to_string()),
        )
    }

    pub(in crate::features) fn reject_chat_start(
        &mut self,
        message: impl Into<String>,
        update_panel: bool,
    ) {
        self.chat.response_preview = message.into();
        self.chat.response_preview_placeholder = false;
        if update_panel {
            self.panel.status = self.chat.response_preview.clone();
        }
    }

    pub(in crate::features) fn chat_prepared_request_cloned(&self) -> Option<AiPreparedRequest> {
        self.chat.prepared_request.clone()
    }

    pub(in crate::features) fn chat_target_session_ids(&self) -> &[String] {
        &self.chat.target_session_ids
    }

    pub(in crate::features) fn chat_mention_query(&self) -> &str {
        &self.chat.mention_query
    }

    pub(in crate::features) fn chat_targets_session(&self, session_id: &str) -> bool {
        self.chat
            .target_session_ids
            .iter()
            .any(|target_id| target_id == session_id)
    }

    pub(in crate::features) fn chat_mention_is_open(&self) -> bool {
        self.chat.mention_open
    }

    pub(in crate::features) fn chat_mention_index(&self) -> usize {
        self.chat.mention_index
    }

    pub(in crate::features) fn clamp_chat_mention_index(&mut self, len: usize) -> usize {
        if len == 0 {
            self.chat.mention_index = 0;
        } else {
            self.chat.mention_index = self.chat.mention_index.min(len - 1);
        }
        self.chat.mention_index
    }

    pub(in crate::features) fn set_chat_mention_index(&mut self, index: usize) {
        self.chat.mention_index = index;
    }

    pub(in crate::features) fn close_chat_mention(&mut self) {
        self.chat.close_mention();
    }

    pub(in crate::features) fn hide_chat_mention(&mut self) {
        self.chat.mention_open = false;
        self.chat.mention_query.clear();
    }

    pub(in crate::features) fn move_chat_mention_index(
        &mut self,
        candidate_count: usize,
        delta: isize,
    ) {
        if candidate_count == 0 {
            return;
        }
        self.chat.mention_index = if delta < 0 {
            (self.chat.mention_index + candidate_count - 1) % candidate_count
        } else {
            (self.chat.mention_index + 1) % candidate_count
        };
    }

    pub(in crate::features) fn set_chat_prompt_draft(&mut self, text: String) {
        if text.trim().is_empty() {
            self.chat.handoff_target = None;
        }
        self.chat.prompt_draft = text;
        self.chat.sync_mention_from_prompt();
    }

    pub(in crate::features) fn blur_chat_prompt(&mut self) {
        self.hide_chat_mention();
        self.chat.response_preview = "AI prompt blurred".to_string();
    }

    pub(in crate::features) fn remove_chat_target_session(&mut self, session_id: &str) {
        self.chat
            .target_session_ids
            .retain(|target_id| target_id != session_id);
        self.panel.status = if self.chat.target_session_ids.is_empty() {
            "AI target sessions cleared".to_string()
        } else {
            "AI target session removed".to_string()
        };
    }

    pub(in crate::features) fn select_chat_mention(
        &mut self,
        session_id: String,
        display_name: String,
    ) {
        if self
            .chat
            .target_session_ids
            .iter()
            .any(|target_id| target_id == &session_id)
        {
            self.chat
                .target_session_ids
                .retain(|target_id| target_id != &session_id);
        } else {
            self.chat.target_session_ids.push(session_id);
        }
        if let Some(at_index) = self.chat.prompt_draft.rfind('@') {
            let suffix = &self.chat.prompt_draft[at_index + 1..];
            if !suffix.chars().any(char::is_whitespace) {
                self.chat.prompt_draft.truncate(at_index);
            }
        }
        self.chat.close_mention();
        self.panel.status = format!("AI target session selected: {display_name}");
    }

    pub(in crate::features) fn chat_prepared_request(&self) -> Option<&AiPreparedRequest> {
        self.chat.prepared_request.as_ref()
    }

    pub(in crate::features) fn chat_response_preview(&self) -> &str {
        &self.chat.response_preview
    }

    pub(in crate::features) fn set_chat_response_preview(&mut self, preview: impl Into<String>) {
        self.chat.response_preview = preview.into();
        self.chat.response_preview_placeholder = false;
    }

    pub(in crate::features) fn chat_messages(&self) -> &[Arc<AiMessage>] {
        &self.chat.messages
    }

    pub(in crate::features) fn chat_snapshot_messages(&self) -> Arc<[Arc<AiMessage>]> {
        let streaming_id = self.chat_streaming_assistant_id();
        self.chat_messages()
            .iter()
            .map(|message| {
                if streaming_id == Some(message.id.as_str()) {
                    Arc::new((**message).clone())
                } else {
                    Arc::clone(message)
                }
            })
            .collect::<Vec<_>>()
            .into()
    }

    pub(in crate::features) fn chat_streaming_assistant_id(&self) -> Option<&str> {
        self.chat.streaming_assistant_id.as_deref()
    }

    pub(in crate::features) fn chat_command_cards(&self) -> &[AiCommandCard] {
        &self.chat.command_cards
    }

    pub(in crate::features) fn clear_chat_command_cards(&mut self) {
        self.chat.command_cards.clear();
    }

    pub(in crate::features) fn command_card(&self, index: usize) -> Option<AiCommandCard> {
        self.chat.command_cards.get(index).cloned()
    }

    pub(in crate::features) fn find_command_card(&self, card_id: &str) -> Option<AiCommandCard> {
        self.chat
            .command_cards
            .iter()
            .find(|card| card.id == card_id)
            .cloned()
            .or_else(|| {
                self.chat
                    .messages
                    .iter()
                    .flat_map(|message| message.command_cards.iter())
                    .find(|card| card.id == card_id)
                    .cloned()
            })
    }

    pub(in crate::features) fn chat_quote(&self) -> Option<&str> {
        self.chat.quoted_text.as_deref()
    }

    pub(in crate::features) fn quote_message(&mut self, text: String) -> bool {
        let value = text.trim().to_string();
        let quoted = !value.is_empty();
        if quoted {
            self.chat.quoted_text = Some(value);
            self.panel.status = "AI message quoted".to_string();
        } else {
            self.panel.status = "AI message is empty".to_string();
        }
        quoted
    }

    pub(in crate::features) fn prepare_external_request(
        &mut self,
        request: AiPreparedRequest,
        response_preview: impl Into<String>,
        status: impl Into<String>,
        focus: bool,
    ) {
        self.chat.prepared_request = Some(request);
        self.chat.response_preview = response_preview.into();
        self.chat.response_preview_placeholder = false;
        self.panel.status = status.into();
        self.chat.focus_pending = focus;
        self.close_transient_menus();
    }

    pub(in crate::features) fn prepare_detected_error_request(
        &mut self,
        request: AiPreparedRequest,
        session_id: String,
    ) {
        self.chat.prepared_request = Some(request);
        if !self.chat.target_session_ids.contains(&session_id) {
            self.chat.target_session_ids.push(session_id);
        }
        self.close_transient_menus();
    }

    pub(in crate::features) fn clear_quote(&mut self) {
        self.chat.quoted_text = None;
        self.panel.status = "AI quote cleared".to_string();
    }
}
