//! Authoritative AI feature composition and initial state.
//! Domain modules own their records and transitions; this facade keeps one
//! mutable owner for each concern and preserves the desktop integration API.

pub(in crate::features::ai) mod acp;
mod agent;
pub(in crate::features) mod attachments;
mod chat;
mod chat_jobs;
mod codex_models;
pub(in crate::features::ai) use codex_models::CodexControls;
mod conversations;
mod discovery;
pub(in crate::features) mod harness;
mod history;
mod panel;
pub(in crate::features) mod pending;
mod permissions;
pub(in crate::features::ai) use permissions::{PermissionEdit, ProfilePolicy};
mod presentation;
mod providers;
pub(super) mod references;
mod settings;

pub(in crate::features) use chat::AiChatLaunch;
pub(in crate::features) use providers::{ConnectionStatus, ProviderMessage, ProviderSettingsView};
pub(in crate::features) use settings::{AiFullAccessSetting, AiSettingsMutation};

use crate::features::ai::agent_management::AgentManagementState;
use crate::features::ai::presentation::AiResponsePhase;
use crate::models::AiInputField;
use agent::AiAgentState;
use chat::AiChatState;
use conversations::AiConversationState;
use discovery::AiDiscoveryState;
use futures::channel::mpsc::unbounded;
use gpui::FocusHandle;
use history::AiHistoryState;
use nyaterm_core::AiSettings;
use panel::AiPanelState;
use settings::AiSettingsState;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

pub(in crate::features) struct AiFeatureState {
    pub(in crate::features) skills: super::skills::AiSkillsState,
    settings: AiSettingsState,
    chat: AiChatState,
    codex_catalogs: HashMap<String, codex_models::CatalogEntry>,
    active_scope_key: String,
    visible_scope_epoch: Arc<AtomicU64>,
    inactive_scopes: HashMap<String, AiConversationState>,
    archived_sessions: HashMap<String, (String, AiConversationState)>,
    history: AiHistoryState,
    discovery: AiDiscoveryState,
    agent: AiAgentState,
    agent_management: AgentManagementState,
    panel: AiPanelState,
}

/// Focus handles the AI feature needs at construction time.
pub(in crate::features) struct AiFeatureFocus {
    pub chat: FocusHandle,
    pub manual_model: FocusHandle,
}

pub(in crate::features) struct AiFeatureInit {
    pub settings: AiSettings,
    pub model_draft: String,
    pub base_url_draft: String,
    pub chat_session_id: String,
    pub session_count: usize,
    pub message_count: usize,
    pub audit_count: usize,
}
impl AiFeatureState {
    pub(in crate::features) fn new(init: AiFeatureInit, focus: AiFeatureFocus) -> Self {
        let AiFeatureInit {
            settings,
            model_draft,
            base_url_draft,
            chat_session_id,
            session_count,
            message_count,
            audit_count,
        } = init;
        let (chat_tx, chat_rx) = unbounded();
        let (_discovery_tx, discovery_rx) = unbounded();
        let default_mode = settings.default_mode.clone();
        let default_agent_kind = settings.default_agent_kind.clone();
        let last_agent_kind_seed = default_agent_kind.clone();
        Self {
            skills: Default::default(),
            settings: AiSettingsState {
                agent_editor: Default::default(),
                providers: ProviderSettingsView::default(),
                config: settings,
                model_draft,
                base_url_draft,
                secret_draft: nyaterm_core::SecretString::default(),
                manual_model_drafts: HashMap::new(),
                manual_model_focus: focus.manual_model,
                manual_model_edit_group: None,
                credential_secret_drafts: HashMap::new(),
                credential_header_secret_drafts: HashMap::new(),
                action_editor: Default::default(),
                persistence_generation: 0,
                persistence_in_flight: None,
                persistence_pending: None,
                persistence_dirty: false,
                pending_full_access: None,
            },
            codex_catalogs: HashMap::new(),
            chat: AiChatState {
                codex_choices: HashMap::new(),
                acp_approvals: Vec::new(),
                acp_questions: Vec::new(),
                native_task: None,
                response_metadata: HashMap::new(),
                provider_session: None,
                tx: chat_tx,
                rx: Some(chat_rx),
                pending: false,
                job_id: 0,
                cancel: None,
                session_id: chat_session_id,
                run_mode: default_mode,
                agent_kind: default_agent_kind,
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
                focus: focus.chat,
                focus_pending: false,
            },
            active_scope_key: "unbound:".to_string(),
            visible_scope_epoch: Arc::new(AtomicU64::new(0)),
            inactive_scopes: HashMap::new(),
            archived_sessions: HashMap::new(),
            history: AiHistoryState {
                open: false,
                restore_focus: None,
                error: None,
                query: String::new(),
                job_id: 0,
                pending: false,
                sessions: Vec::new(),
                session_count,
                message_count,
                audit_count,
                usage_count_job_id: 0,
                audit_write_lock: Arc::new(Mutex::new(())),
            },
            discovery: AiDiscoveryState {
                #[cfg(test)]
                tx: _discovery_tx,
                rx: Some(discovery_rx),
                pending: false,
                menu_open: false,
                query: String::new(),
                index: 0,
            },
            agent: AiAgentState::fresh(),
            agent_management: AgentManagementState::new(),
            panel: AiPanelState {
                execution_menu_open: false,
                permission_edit: None,
                reasoning_menu_open: false,
                last_agent_kind: last_agent_kind_seed,
                status: "AI settings ready".to_string(),
                focused_field: AiInputField::Model,
                detected_error: None,
                error_notice_at: HashMap::new(),
                panel_refresh_requested: false,
                stream_refresh_generation: 0,
                stream_refresh_pending: false,
                composer_min_height: 0.,
                composer_resize: None,
            },
        }
    }
}

#[cfg(test)]
mod tests;
