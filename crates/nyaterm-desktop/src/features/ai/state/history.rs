use super::AiFeatureState;
use super::agent::AiAgentState;
use crate::features::ai::presentation::AiResponsePhase;
use gpui::FocusHandle;
use nyaterm_core::{
    AiAgentKind, AiMessage, AiMessageRole, AiMode, AiSession, truncate_preview, uuid,
};
use std::sync::{Arc, Mutex};

/// Stored sessions, the history browser and the counters shown beside it.
pub(super) struct AiHistoryState {
    pub(super) open: bool,
    pub(super) restore_focus: Option<FocusHandle>,
    pub(super) error: Option<String>,
    pub(super) query: String,
    pub(super) job_id: u64,
    pub(super) pending: bool,
    pub(super) sessions: Vec<AiSession>,
    pub(super) session_count: usize,
    pub(super) message_count: usize,
    pub(super) audit_count: usize,
    pub(super) usage_count_job_id: u64,
    pub(super) audit_write_lock: Arc<Mutex<()>>,
}
impl AiFeatureState {
    pub(in crate::features) fn history_is_open(&self) -> bool {
        self.history.open
    }

    pub(in crate::features) fn remember_history_focus(&mut self, focus: Option<FocusHandle>) {
        self.history.restore_focus = focus;
    }

    pub(in crate::features) fn take_history_focus(&mut self) -> Option<FocusHandle> {
        self.history.restore_focus.take()
    }

    pub(in crate::features) fn history_has_restore_focus(&self) -> bool {
        self.history.restore_focus.is_some()
    }

    pub(in crate::features) fn history_error(&self) -> Option<&str> {
        self.history.error.as_deref()
    }

    pub(in crate::features) fn history_load_is_current(
        &self,
        job_id: u64,
        scope: &str,
        source: &str,
    ) -> bool {
        self.history.job_id == job_id
            && self.history.pending
            && self.active_scope_key == scope
            && self.chat.session_id == source
            && !self.chat_or_agent_is_running()
    }

    pub(in crate::features) fn history_query(&self) -> &str {
        &self.history.query
    }

    pub(in crate::features) fn history_sessions(&self) -> &[AiSession] {
        &self.history.sessions
    }

    pub(in crate::features) fn history_session(&self, session_id: &str) -> Option<&AiSession> {
        self.history
            .sessions
            .iter()
            .find(|session| session.id == session_id)
    }

    pub(in crate::features) fn apply_loaded_session_kind(&mut self, kind: AiAgentKind) {
        self.chat.run_mode = if kind == AiAgentKind::Nyaterm {
            self.chat.run_mode.clone()
        } else {
            AiMode::Agent
        };
        self.chat.agent_kind = kind;
    }

    pub(in crate::features) fn replace_history_session(&mut self, session: AiSession) {
        if let Some(existing) = self
            .history
            .sessions
            .iter_mut()
            .find(|existing| existing.id == session.id)
        {
            *existing = session;
        } else {
            self.history.sessions.push(session);
        }
    }

    pub(in crate::features) fn history_is_pending(&self) -> bool {
        self.history.pending
    }

    pub(in crate::features) fn request_history_clear_confirm(&mut self) -> bool {
        if self.history.sessions.is_empty() {
            return false;
        }
        self.discovery.menu_open = false;
        self.panel.execution_menu_open = false;
        self.panel.reasoning_menu_open = false;
        true
    }

    pub(in crate::features) fn confirm_history_clear(&mut self) -> bool {
        self.history.open = false;
        true
    }

    pub(in crate::features) fn close_history(&mut self) {
        self.history.open = false;
        self.history.query.clear();
    }

    pub(in crate::features) fn clear_history_query(&mut self) {
        self.history.query.clear();
    }

    pub(in crate::features) fn toggle_history(&mut self) -> bool {
        self.panel.execution_menu_open = false;
        self.panel.reasoning_menu_open = false;
        self.history.open = !self.history.open;
        if self.history.open {
            self.discovery.menu_open = false;
        } else {
            self.history.query.clear();
        }
        self.history.open
    }

    pub(in crate::features) fn history_actions_are_disabled(&self) -> bool {
        self.history.sessions.is_empty() || self.history.pending || self.any_chat_or_agent_running()
    }

    pub(in crate::features) fn history_audit_write_lock(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.history.audit_write_lock)
    }

    pub(in crate::features) fn begin_history_operation(
        &mut self,
        status: impl Into<String>,
    ) -> Option<u64> {
        if self.history.pending {
            self.panel.status = "AI history operation already in progress".to_string();
            return None;
        }
        self.history.job_id = self.history.job_id.wrapping_add(1).max(1);
        self.history.pending = true;
        self.history.error = None;
        self.panel.status = status.into();
        Some(self.history.job_id)
    }

    pub(in crate::features) fn finish_history_session_list(
        &mut self,
        job_id: u64,
        result: Result<Vec<AiSession>, String>,
    ) -> bool {
        if self.history.job_id != job_id {
            return false;
        }
        self.history.pending = false;
        match result {
            Ok(sessions) => {
                self.history.sessions = sessions;
                self.panel.status = "AI history loaded".to_string();
            }
            Err(error) => {
                self.history.error = Some(error.clone());
                self.panel.status = format!("failed to load AI history: {error}");
            }
        }
        true
    }

    pub(in crate::features) fn finish_history_message_load(
        &mut self,
        job_id: u64,
        source_session_id: &str,
        target_session_id: String,
        result: Result<Vec<AiMessage>, String>,
        loaded_status: String,
    ) -> bool {
        if self.history.job_id != job_id {
            return false;
        }
        self.history.pending = false;
        if self.chat.session_id != source_session_id || self.chat_or_agent_is_running() {
            self.panel.status = "AI session load cancelled".to_string();
            return true;
        }
        match result {
            Ok(messages) => {
                if !self.restore_archived_session(&target_session_id) {
                    self.archive_current_session();
                    self.chat.references = Default::default();
                    self.chat.attachments = Default::default();
                    self.chat.codex_choices.clear();
                    if let Some(session) = self.history_session(&target_session_id)
                        && let Some(selection) = session.codex_selection.clone()
                        && let Some(id) =
                            nyaterm_core::ai::external_agents::profile_id(&session.agent_kind)
                    {
                        self.chat.codex_choices.insert(id.to_owned(), selection);
                    }
                }
                self.chat.session_id = target_session_id;
                self.chat.messages = messages.into_iter().map(Arc::new).collect();
                self.chat.streaming_assistant_id = None;
                self.chat.response_phase = AiResponsePhase::Ended;
                self.history.open = false;
                self.chat.quoted_text = None;
                self.chat.command_cards.clear();
                if let Some(last) = self
                    .chat
                    .messages
                    .iter()
                    .rev()
                    .find(|message| matches!(message.role, AiMessageRole::Assistant))
                {
                    self.chat.response_preview = truncate_preview(&last.content, 320);
                    self.chat.command_cards = last.command_cards.clone();
                } else {
                    self.chat.response_preview.clear();
                }
                self.panel.status = loaded_status;
            }
            Err(error) => {
                self.history.error = Some(error.clone());
                self.panel.status = format!("failed to load AI session: {error}");
            }
        }
        true
    }

    pub(in crate::features) fn finish_history_session_delete(
        &mut self,
        job_id: u64,
        session_id: &str,
        result: Result<(), String>,
    ) -> Option<bool> {
        if self.history.job_id != job_id {
            return None;
        }
        self.history.pending = false;
        match result {
            Ok(()) => {
                self.archived_sessions.remove(session_id);
                self.release_ai_session(session_id);
                if self.chat.session_id == session_id {
                    self.chat.messages.clear();
                    self.chat.references = Default::default();
                    self.chat.attachments = Default::default();
                    self.chat.command_cards.clear();
                    self.chat.streaming_assistant_id = None;
                    self.chat.response_phase = AiResponsePhase::Ended;
                    self.chat.quoted_text = None;
                    self.chat.session_id = format!("ai-session-{}", uuid());
                    self.chat.response_preview = "Ask mode ready".to_string();
                    self.agent = AiAgentState::fresh();
                }
                self.history
                    .sessions
                    .retain(|session| session.id != session_id);
                self.panel.status = "AI session deleted".to_string();
                Some(true)
            }
            Err(error) => {
                self.panel.status = format!("failed to delete AI session: {error}");
                Some(false)
            }
        }
    }

    pub(in crate::features) fn finish_history_clear(
        &mut self,
        job_id: u64,
        source_session_id: &str,
        result: Result<(), String>,
    ) -> Option<bool> {
        if self.history.job_id != job_id {
            return None;
        }
        self.history.pending = false;
        match result {
            Ok(()) => {
                self.history.sessions.clear();
                self.history.query.clear();
                self.archived_sessions.clear();
                for state in self.inactive_scopes.values_mut() {
                    state.chat.messages.clear();
                    state.chat.references = Default::default();
                    state.chat.attachments = Default::default();
                    state.chat.command_cards.clear();
                    state.chat.session_id = format!("ai-session-{}", uuid());
                    state.agent = AiAgentState::fresh();
                }
                if self.chat.session_id == source_session_id {
                    self.chat.messages.clear();
                    self.chat.references = Default::default();
                    self.chat.attachments = Default::default();
                    self.chat.command_cards.clear();
                    self.chat.streaming_assistant_id = None;
                    self.chat.response_phase = AiResponsePhase::Ended;
                    self.chat.quoted_text = None;
                    self.clear_detected_error();
                    self.chat.session_id = format!("ai-session-{}", uuid());
                    self.chat.response_preview = if self.chat.run_mode == AiMode::Agent {
                        "Agent mode ready".to_string()
                    } else {
                        "Ask mode ready".to_string()
                    };
                    self.agent = AiAgentState::fresh();
                }
                self.panel.status = "AI history cleared".to_string();
                Some(true)
            }
            Err(error) => {
                self.panel.status = format!("failed to clear AI history: {error}");
                Some(false)
            }
        }
    }

    pub(in crate::features) fn set_history_query(&mut self, query: String) {
        self.history.query = query;
    }

    pub(in crate::features) fn begin_history_usage_count_job(&mut self) -> u64 {
        self.history.usage_count_job_id = self.history.usage_count_job_id.wrapping_add(1).max(1);
        self.history.usage_count_job_id
    }

    pub(in crate::features) fn finish_history_usage_counts(
        &mut self,
        job_id: u64,
        result: Result<(usize, usize, usize), String>,
    ) -> bool {
        if self.history.usage_count_job_id != job_id {
            return false;
        }
        let Ok((sessions, messages, audits)) = result else {
            return false;
        };
        self.history.session_count = sessions;
        self.history.message_count = messages;
        self.history.audit_count = audits;
        true
    }
}
