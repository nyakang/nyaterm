//! Desktop state, arbitration, and UI for passive terminal output triggers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use gpui::{App, Entity, Subscription};
use panel::TriggerEditorPanel;

mod dispatch;
mod editor;
mod panel;
mod runtime;
#[cfg(test)]
mod tests;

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

pub(in crate::features) struct TriggerMount {
    pub(in crate::features) panel: Entity<TriggerEditorPanel>,
    _events: Subscription,
}

impl TriggerFeatureState {
    pub(in crate::features) fn dirty(&self, cx: &App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|mount| mount.panel.read(cx).dirty())
    }

    pub(in crate::features) fn editor_id<'a>(&'a self, cx: &'a App) -> Option<&'a str> {
        self.editor.as_ref().map(|mount| mount.panel.read(cx).id())
    }

    pub(in crate::features) fn feedback<'a>(&'a self, cx: &'a App) -> &'a str {
        if !self.status.is_empty() {
            return &self.status;
        }
        self.editor
            .as_ref()
            .map_or("", |mount| mount.panel.read(cx).status.as_ref())
    }

    pub(in crate::features) fn discard_controls(&self, cx: &mut App) {
        if let Some(mount) = &self.editor {
            mount.panel.update(cx, TriggerEditorPanel::discard_controls);
        }
    }
}

#[derive(Default)]
pub(in crate::features) struct TriggerFeatureState {
    pub(super) next_generation: u64,
    pub(super) sessions: HashMap<String, TriggerSessionRuntime>,
    pub(super) muted_sessions: HashSet<String>,
    pub(super) tripped_sessions: HashMap<String, TriggerTripInfo>,
    pub(in crate::features) events: VecDeque<TriggerActivityEntry>,
    pub(in crate::features) editor: Option<TriggerMount>,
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
