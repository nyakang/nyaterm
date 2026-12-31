use super::AiFeatureState;
use super::agent::AiAgentState;
use super::chat::AiChatState;
use crate::features::ai::presentation::AiResponsePhase;
use nyaterm_core::{AiMode, AiSettings, uuid};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct AiConversationState {
    pub(super) chat: AiChatState,
    pub(super) agent: AiAgentState,
    pub(super) status: String,
}
impl AiFeatureState {
    pub(in crate::features) fn cancel_removed_provider_runs(&mut self, config: &AiSettings) {
        let visible = self.active_scope_key.clone();
        let mut scopes = self.inactive_scopes.keys().cloned().collect::<Vec<_>>();
        scopes.push(visible.clone());
        for scope in scopes {
            self.switch_scope(&scope);
            if self.chat.provider_session.as_ref().is_some_and(|session| {
                !config.provider_credentials.iter().any(|credential| {
                    credential.id == session.credential_id() && credential.enabled
                })
            }) {
                self.cancel_chat_and_agent();
                self.chat.provider_session = None;
            }
        }
        self.switch_scope(&visible);
    }

    pub(in crate::features) fn active_scope_key(&self) -> &str {
        &self.active_scope_key
    }

    pub(in crate::features) fn visible_scope_guard(&self) -> (Arc<AtomicU64>, u64) {
        (
            Arc::clone(&self.visible_scope_epoch),
            self.visible_scope_epoch.load(Ordering::Acquire),
        )
    }

    pub(in crate::features) fn switch_visible_scope(&mut self, scope_key: &str) -> bool {
        if !self.switch_scope(scope_key) {
            return false;
        }
        self.visible_scope_epoch.fetch_add(1, Ordering::AcqRel);
        true
    }

    pub(in crate::features) fn switch_scope(&mut self, scope_key: &str) -> bool {
        if self.active_scope_key == scope_key {
            return false;
        }
        let next = self
            .inactive_scopes
            .remove(scope_key)
            .unwrap_or_else(|| AiConversationState {
                chat: AiChatState::fresh(
                    self.chat.tx.clone(),
                    self.chat.focus.clone(),
                    self.settings.config.default_mode.clone(),
                    self.settings.config.default_agent_kind.clone(),
                ),
                agent: AiAgentState::fresh(),
                status: "AI assistant ready".to_string(),
            });
        let mut previous = AiConversationState {
            chat: std::mem::replace(&mut self.chat, next.chat),
            agent: std::mem::replace(&mut self.agent, next.agent),
            status: std::mem::replace(&mut self.panel.status, next.status),
        };
        if self.chat.rx.is_none() {
            self.chat.rx = previous.chat.rx.take();
        }
        self.inactive_scopes.insert(
            std::mem::replace(&mut self.active_scope_key, scope_key.to_string()),
            previous,
        );
        true
    }

    pub(in crate::features) fn scope_for_ai_session(&self, session_id: &str) -> Option<String> {
        if self.chat.session_id == session_id {
            return Some(self.active_scope_key.clone());
        }
        self.inactive_scopes
            .iter()
            .find(|(_, state)| state.chat.session_id == session_id)
            .map(|(scope, _)| scope.clone())
            .or_else(|| {
                self.archived_sessions
                    .get(session_id)
                    .map(|(scope, _)| scope.clone())
            })
    }

    pub(in crate::features) fn ai_session_is_running(&self, session_id: &str) -> bool {
        if self.chat.session_id == session_id {
            return self.chat_or_agent_is_running();
        }
        self.inactive_scopes.values().any(|scope| {
            scope.chat.session_id == session_id
                && (scope.chat.pending
                    || scope.agent.loop_state.is_some()
                    || scope.agent.task_prompt.is_some())
        })
    }

    pub(in crate::features) fn release_ai_session(&mut self, session_id: &str) {
        if self.chat.session_id == session_id {
            return;
        }
        if let Some((_, scope)) = self.inactive_scopes.iter_mut().find(|(_, scope)| {
            scope.chat.session_id == session_id
                && !scope.chat.pending
                && scope.agent.loop_state.is_none()
        }) {
            scope.chat = AiChatState::fresh(
                scope.chat.tx.clone(),
                scope.chat.focus.clone(),
                self.settings.config.default_mode.clone(),
                self.settings.config.default_agent_kind.clone(),
            );
            scope.agent = AiAgentState::fresh();
            scope.status = "AI assistant ready".to_string();
        }
    }

    pub(super) fn archive_current_session(&mut self) {
        if self.chat.messages.is_empty() || self.chat_or_agent_is_running() {
            return;
        }
        let mut fresh = AiChatState::fresh(
            self.chat.tx.clone(),
            self.chat.focus.clone(),
            self.chat.run_mode.clone(),
            self.chat.agent_kind.clone(),
        );
        fresh.rx = self.chat.rx.take();
        let chat = std::mem::replace(&mut self.chat, fresh);
        let agent = std::mem::replace(&mut self.agent, AiAgentState::fresh());
        let status = std::mem::replace(&mut self.panel.status, "AI assistant ready".to_string());
        if !self.settings.config.record_history {
            return;
        }
        self.archived_sessions.insert(
            chat.session_id.clone(),
            (
                self.active_scope_key.clone(),
                AiConversationState {
                    chat,
                    agent,
                    status,
                },
            ),
        );
    }

    pub(super) fn restore_archived_session(&mut self, session_id: &str) -> bool {
        if !self
            .archived_sessions
            .get(session_id)
            .is_some_and(|(scope, _)| scope == &self.active_scope_key)
        {
            return false;
        }
        let Some((_, mut archived)) = self.archived_sessions.remove(session_id) else {
            return false;
        };
        self.archive_current_session();
        archived.chat.rx = self.chat.rx.take();
        self.chat = archived.chat;
        self.agent = archived.agent;
        self.panel.status = archived.status;
        true
    }

    pub(in crate::features) fn any_chat_or_agent_running(&self) -> bool {
        self.chat_or_agent_is_running()
            || self.inactive_scopes.values().any(|state| {
                state.chat.pending
                    || state.agent.loop_state.is_some()
                    || state.agent.task_prompt.is_some()
            })
    }

    pub(in crate::features) fn agent_target_busy(&self, terminal_session_id: &str) -> bool {
        self.agent
            .loop_state
            .as_ref()
            .is_some_and(|state| state.terminal_session_id == terminal_session_id)
            || self.inactive_scopes.values().any(|scope| {
                scope
                    .agent
                    .loop_state
                    .as_ref()
                    .is_some_and(|state| state.terminal_session_id == terminal_session_id)
            })
    }

    /// Resets every per-conversation concern and mints a new session id.
    ///
    /// Provider settings are deliberately untouched; the response preview is
    /// seeded from the configured default mode exactly as before.
    pub(in crate::features) fn start_new_chat(&mut self) {
        self.visible_scope_epoch.fetch_add(1, Ordering::AcqRel);
        self.archive_current_session();
        self.chat.codex_choices.clear();
        self.chat.prompt_draft.clear();
        self.chat.handoff_target = None;
        self.chat.references = Default::default();
        self.chat.attachments = Default::default();
        self.chat.target_session_ids.clear();

        self.chat.quoted_text = None;
        self.chat.close_mention();
        self.chat.response_preview = if self.chat.run_mode == AiMode::Agent {
            "Agent mode ready".to_string()
        } else {
            "Ask mode ready".to_string()
        };
        self.chat.command_cards.clear();
        self.chat.messages.clear();
        self.chat.thought_expanded.clear();
        self.chat.command_details_expanded.clear();
        self.chat.command_scripts_expanded.clear();
        self.chat.agent_history_expanded = false;
        self.chat.execution_groups_expanded.clear();
        self.chat.execution_plans_expanded.clear();
        self.chat.response_phase = AiResponsePhase::Ended;
        self.chat.streaming_assistant_id = None;
        self.chat.prepared_request = None;
        self.chat.session_id = format!("ai-session-{}", uuid());

        self.agent.task_prompt = None;
        self.agent.conversation.clear();
        self.agent.json_protocol = false;
        self.agent.step_index = 0;
        self.agent.loop_state = None;
        self.agent.steps.clear();
        self.agent.thought_expanded.clear();
        self.agent.output_expanded.clear();

        self.history.open = false;
        self.history.query.clear();

        self.discovery.menu_open = false;
        self.discovery.query.clear();
        self.discovery.index = 0;

        self.panel.detected_error = None;
        self.close_execution_menu();
        self.panel.reasoning_menu_open = false;
        self.panel.status = "new AI chat".to_string();
    }
}
