//! Per-session lifetime and routing. Core reconciles ordered shell reports.
use super::SessionFeatureState;
use nyaterm_core::completion::session_history::{
    CommandHistoryFilter, CommandHistoryLearning, CommandHistorySource, SessionCommandHistory,
    SessionHistoryEntry,
};

impl SessionFeatureState {
    pub(in crate::features) fn history_view(
        &self,
        session_id: &str,
    ) -> std::sync::Weak<Vec<SessionHistoryEntry>> {
        self.command_history
            .get(session_id)
            .map(SessionCommandHistory::view)
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(in crate::features) fn session_history_snapshot(
        &self,
        session_id: &str,
    ) -> Vec<SessionHistoryEntry> {
        self.session_history_search_snapshot(session_id, "")
    }

    #[cfg(test)]
    pub(in crate::features) fn session_history_search_snapshot(
        &self,
        session_id: &str,
        query: &str,
    ) -> Vec<SessionHistoryEntry> {
        let Some(history) = self.command_history.get(session_id) else {
            return Vec::new();
        };
        let entries = history.entries();
        history
            .filter()
            .matching_indices(entries, query)
            .into_iter()
            .map(|index| entries[index].clone())
            .collect()
    }

    pub(in crate::features) fn session_history_entry(
        &self,
        session_id: &str,
        entry_id: &str,
    ) -> Option<&SessionHistoryEntry> {
        self.command_history
            .get(session_id)?
            .entries()
            .iter()
            .find(|entry| entry.id == entry_id)
    }

    pub(in crate::features) fn command_history_filter(
        &self,
        session_id: &str,
    ) -> CommandHistoryFilter {
        self.command_history
            .get(session_id)
            .map(SessionCommandHistory::filter)
            .unwrap_or_default()
    }

    pub(in crate::features) fn set_command_history_filter(
        &mut self,
        session_id: &str,
        filter: CommandHistoryFilter,
    ) {
        if self.has_session(session_id) {
            self.command_history
                .entry(session_id.to_owned())
                .or_default()
                .set_filter(filter);
        }
    }

    pub(in crate::features) fn record_automatic_command_history(
        &mut self,
        session_id: &str,
        execution_id: &str,
        command: &str,
        wire: &str,
        source: CommandHistorySource,
        sensitive: bool,
    ) {
        self.command_history
            .entry(session_id.to_owned())
            .or_default()
            .record_automatic(execution_id, command, wire, source, sensitive);
    }

    #[cfg(test)]
    pub(in crate::features) fn command_history_for(&self, session_id: &str) -> Option<Vec<String>> {
        self.command_history.get(session_id).map(|history| {
            history
                .entries()
                .iter()
                .map(|entry| entry.command.clone())
                .collect()
        })
    }

    #[cfg(test)]
    pub(in crate::features) fn active_command_history_snapshot(&self) -> Vec<String> {
        self.active_id()
            .and_then(|id| self.command_history_for(id))
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(in crate::features) fn active_command_history_entry(&self, index: usize) -> Option<String> {
        self.command_history_for(self.active_id()?)?
            .get(index)
            .cloned()
    }

    pub(in crate::features) fn record_submitted_command_history(
        &mut self,
        session_id: &str,
        command: &str,
        learning: CommandHistoryLearning,
    ) {
        let command = command.trim();
        if !command.is_empty() {
            self.command_history
                .entry(session_id.to_owned())
                .or_default()
                .record_submission(command, learning);
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn record_command_history(&mut self, session_id: &str, command: &str) {
        self.record_submitted_command_history(
            session_id,
            command,
            CommandHistoryLearning::GlobalOnly,
        );
    }

    pub(in crate::features) fn note_manual_command_submission(
        &mut self,
        session_id: &str,
        command: &str,
    ) {
        if let Some(history) = self.command_history.get_mut(session_id) {
            history.note_manual_submission(command);
        }
    }

    pub(in crate::features) fn take_recorded_command_submission(
        &mut self,
        session_id: &str,
        command: &str,
    ) -> Option<CommandHistoryLearning> {
        self.command_history
            .get_mut(session_id)
            .and_then(|history| history.take_submission(command))
    }

    pub(in crate::features) fn record_accepted_command_history(
        &mut self,
        session_id: &str,
        command: &str,
    ) {
        let command = command.trim();
        if !command.is_empty() {
            self.command_history
                .entry(session_id.to_owned())
                .or_default()
                .record(command);
        }
    }

    pub(in crate::features) fn migrate_command_history(&mut self, old_id: &str, new_id: &str) {
        if let Some(mut history) = self.command_history.remove(old_id) {
            history.reset_reports();
            self.command_history.insert(new_id.to_owned(), history);
        }
    }

    pub(super) fn clear_pending_command_submissions(&mut self, session_id: &str) {
        if let Some(history) = self.command_history.get_mut(session_id) {
            history.reset_reports();
        }
    }

    pub(in crate::features) fn remove_command_from_all_history(&mut self, command: &str) {
        SessionCommandHistory::remove_from_all(self.command_history.values_mut(), command);
    }
}
