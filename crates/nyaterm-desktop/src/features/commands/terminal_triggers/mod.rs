//! Desktop state, arbitration, and UI for passive terminal output triggers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_core::terminal_macro::trigger::{TriggerDocument, TriggerValidationError};

mod dispatch;
mod editor;
mod runtime;
#[cfg(test)]
mod tests;
mod view;

pub(in crate::features) use view::trigger_action_summary as view_action_summary;

pub(super) const TRIGGER_LOOP_WINDOW: Duration = Duration::from_secs(5);
pub(super) const TRIGGER_LOOP_MAX_FIRES: usize = 30;
const TRIGGER_ACTIVITY_CAP: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum TriggerActivityOutcome {
    Sent,
    Suppressed,
    Tripped,
    Failed,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(in crate::features) struct TriggerActivityEntry {
    pub outcome: TriggerActivityOutcome,
    pub session_id: String,
    pub session_name: String,
    pub rule_id: String,
    pub rule_name: String,
    pub detail: String,
    pub timestamp: Instant,
}

#[derive(Debug, Clone)]
pub(in crate::features) struct TriggerTripInfo {
    pub rule_name: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::features) struct SessionTriggerSummary {
    pub active_rules: usize,
    pub muted: bool,
    pub tripped: bool,
}

#[derive(Default)]
pub(super) struct TriggerSessionRuntime {
    pub generation: u64,
    pub last_fired: HashMap<String, Instant>,
    pub one_shot_fired: HashSet<String>,
    pub recent_fires: VecDeque<Instant>,
}

pub(in crate::features) struct TriggerEditorState {
    pub document: TerminalMacro,
    pub baseline: TerminalMacro,
    pub expected: Option<TerminalMacro>,
    pub draft: TriggerDocument,
    pub cooldown_input: String,
    pub connection_query: String,
    pub validation_error: Option<TriggerValidationError>,
}

impl TriggerEditorState {
    pub(super) fn from_document(
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
    ) -> Option<Self> {
        let draft = document.trigger_document().ok()?;
        let cooldown_input = draft.cooldown_ms.to_string();
        let validation_error = draft.validate().err();
        Some(Self {
            baseline: document.clone(),
            document,
            expected,
            draft,
            cooldown_input,
            connection_query: String::new(),
            validation_error,
        })
    }

    pub(super) fn sync_document_from_draft(&mut self) {
        let _ = self.document.set_trigger_document(self.draft.clone());
        self.validation_error = self.draft.validate().err();
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.expected.is_none() || self.document != self.baseline
    }
}

#[derive(Default)]
pub(in crate::features) struct TriggerFeatureState {
    pub(super) next_generation: u64,
    pub(super) sessions: HashMap<String, TriggerSessionRuntime>,
    pub(super) muted_sessions: HashSet<String>,
    pub(super) tripped_sessions: HashMap<String, TriggerTripInfo>,
    pub(in crate::features) events: VecDeque<TriggerActivityEntry>,
    pub(in crate::features) editor: Option<TriggerEditorState>,
    pub(in crate::features) status: String,
}

impl TriggerFeatureState {
    pub(super) fn next_generation(&mut self) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1).max(1);
        self.next_generation
    }

    pub(super) fn push_activity(&mut self, entry: TriggerActivityEntry) {
        if self.events.len() >= TRIGGER_ACTIVITY_CAP {
            self.events.pop_front();
        }
        self.events.push_back(entry);
    }

    pub(super) fn remove_session(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
        self.muted_sessions.remove(session_id);
        self.tripped_sessions.remove(session_id);
    }

    pub(super) fn rekey_session(&mut self, old_id: &str, new_id: &str) {
        if old_id == new_id {
            if let Some(state) = self.sessions.get_mut(old_id) {
                state.recent_fires.clear();
            }
            return;
        }
        if let Some(mut state) = self.sessions.remove(old_id) {
            state.recent_fires.clear();
            self.sessions.insert(new_id.to_owned(), state);
        }
        if self.muted_sessions.remove(old_id) {
            self.muted_sessions.insert(new_id.to_owned());
        }
        if let Some(trip) = self.tripped_sessions.remove(old_id) {
            self.tripped_sessions.insert(new_id.to_owned(), trip);
        }
    }
}
