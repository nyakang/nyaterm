//! Authoritative inline command and credential assistance state.

use nyaterm_core::CredentialPromptKind;
use nyaterm_core::credential_autofill::matching::CredentialAutofillMatcher;
use nyaterm_terminal::TerminalLineId;

use super::command_suggestions::state::CommandSuggestionFeatureState;
use super::state::TerminalFeatureState;
use crate::models::{
    CredentialAutofillMatchPipeline, CredentialAutofillMatchRequestKey, CredentialSuggestionState,
    PendingCredentialAutofill,
};

/// Both the input row and a separate TUI label belong to a fill authorization.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CredentialPromptInstance {
    pub(super) input: (Option<TerminalLineId>, u64),
    pub(super) label: (Option<TerminalLineId>, u64),
}

/// Inline command completion and terminal-output credential prompt assistance.
/// These states share the terminal input lifecycle and reset on session switches.
/// Prompt classification caches patterns; candidate matching runs in the worker.
pub(super) struct TerminalAssistState {
    pub(super) commands: CommandSuggestionFeatureState,
    pub(super) credential_scroll: gpui::ScrollHandle,
    pub(super) credential_suggestions: Option<CredentialSuggestionState>,
    pub(super) credential_autofill_buffer: String,
    pub(super) credential_autofill_recent: Option<(CredentialPromptKind, String)>,
    credential_prompt_instance: Option<CredentialPromptInstance>,
    pub(super) credential_prompt_classifier: CredentialAutofillMatcher,
    pub(super) credential_prompt_awaiting_output: bool,
    pub(super) credential_autofill_generation: u64,
    pub(super) credential_access_stamp: Option<(u64, u64)>,
    pub(super) credential_autofill_pending: Option<PendingCredentialAutofill>,
    pub(super) credential_autofill_detection_pending: bool,
    pub(super) credential_autofill_next_request_id: u64,
    pub(super) credential_autofill_pending_request: Option<CredentialAutofillMatchRequestKey>,
    pub(super) credential_autofill_match_pipeline: CredentialAutofillMatchPipeline,
    pub(super) credential_autofill_sending: bool,
    pub(super) credential_prompt_input_until_ms: u64,
    /// When the current prompt instance first appeared. Detection waits for it
    /// to stay unchanged, so transient startup output cannot open the panel.
    pub(super) credential_autofill_prompt_stable_since_ms: u64,
}

impl TerminalAssistState {
    pub(super) fn new() -> Self {
        Self {
            commands: CommandSuggestionFeatureState::default(),
            credential_scroll: gpui::ScrollHandle::new(),
            credential_suggestions: None,
            credential_autofill_buffer: String::new(),
            credential_autofill_recent: None,
            credential_prompt_instance: None,
            credential_prompt_classifier: CredentialAutofillMatcher::default(),
            credential_prompt_awaiting_output: false,
            credential_autofill_generation: 0,
            credential_access_stamp: None,
            credential_autofill_pending: None,
            credential_autofill_detection_pending: false,
            credential_autofill_next_request_id: 0,
            credential_autofill_pending_request: None,
            credential_autofill_match_pipeline: CredentialAutofillMatchPipeline::spawn(),
            credential_autofill_sending: false,
            credential_prompt_input_until_ms: 0,
            credential_autofill_prompt_stable_since_ms: 0,
        }
    }

    fn reset_for_session_switch(&mut self) {
        self.cancel_credential_autofill();
        self.credential_prompt_instance = None;
        self.credential_prompt_awaiting_output = false;
        self.credential_prompt_input_until_ms = 0;
        self.commands.reset_for_session_switch();
    }

    pub(super) fn dismiss_credential_suggestions(&mut self) -> bool {
        let had_panel = self.credential_suggestions.take().is_some();
        self.credential_autofill_buffer.clear();
        // Keep this prompt instance suppressed while it remains on screen,
        // including no-echo input. New line evidence or output after submission
        // releases suppression, so an identical retry can offer credentials.
        self.credential_autofill_detection_pending = false;
        self.credential_autofill_pending_request = None;
        had_panel
    }

    pub(super) fn cancel_credential_autofill(&mut self) -> bool {
        let had_panel = self.dismiss_credential_suggestions();
        self.credential_autofill_pending = None;
        self.credential_prompt_input_until_ms = 0;
        self.credential_prompt_awaiting_output = false;
        self.credential_autofill_sending = false;
        self.credential_autofill_recent = None;
        self.credential_autofill_prompt_stable_since_ms = 0;
        self.credential_autofill_generation = self.credential_autofill_generation.saturating_add(1);
        had_panel
    }

    pub(super) fn credential_fill_is_current(&self, enabled: bool, generation: u64) -> bool {
        enabled && self.credential_autofill_generation == generation
    }

    pub(super) fn observe_credential_prompt_instance(
        &mut self,
        instance: Option<CredentialPromptInstance>,
    ) -> bool {
        if self.credential_prompt_instance == instance {
            return false;
        }
        self.credential_prompt_instance = instance;
        // Secret reads may finish after this prompt has returned to a shell.
        // Retain the username/password flow, but revoke in-flight fills.
        self.credential_autofill_generation = self.credential_autofill_generation.saturating_add(1);
        let had_panel = self.dismiss_credential_suggestions();
        self.credential_autofill_recent = None;
        had_panel
    }

    pub(super) fn observe_credential_prompt_output(&mut self) -> bool {
        if !self.credential_prompt_awaiting_output {
            return false;
        }
        self.credential_prompt_awaiting_output = false;
        let had_panel = self.dismiss_credential_suggestions();
        self.credential_autofill_recent = None;
        had_panel
    }

    pub(super) fn remember_credential_prompt(
        &mut self,
        kind: CredentialPromptKind,
        prompt_text: &str,
    ) -> bool {
        let key = (kind, prompt_text.to_string());
        if self.credential_autofill_recent.as_ref() == Some(&key) {
            return false;
        }
        self.credential_autofill_recent = Some(key);
        true
    }

    pub(super) fn credential_prompt_input_mode(&self, now_ms: u64) -> bool {
        self.credential_prompt_input_until_ms > now_ms
    }

    pub(super) fn shutdown_workers(&mut self) {
        self.credential_autofill_match_pipeline.shutdown();
    }
}

impl TerminalFeatureState {
    pub(in crate::features) fn command_suggestions_open(&self) -> bool {
        self.assist.commands.popup.is_some()
    }

    pub(in crate::features) fn credential_suggestions_open(&self) -> bool {
        self.assist.credential_suggestions.is_some()
    }

    pub(in crate::features) fn take_pending_command_history_entry(
        &mut self,
    ) -> Option<super::command_suggestions::state::PendingCommandHistoryEntry> {
        self.assist.commands.take_pending_history_entry()
    }

    pub(in crate::features) fn clear_command_tracking(&mut self) {
        self.assist.commands.clear_tracking();
    }

    pub(in crate::features) fn reset_assist_for_session_switch(&mut self) {
        self.assist.reset_for_session_switch();
    }

    pub(in crate::features) fn clear_active_session_assist(&mut self) {
        self.editing.clear_active();
        self.assist.commands.hide();
        self.assist.credential_suggestions = None;
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::CredentialPromptKind;
    use nyaterm_terminal::TerminalLineId;

    use super::{CredentialPromptInstance, TerminalAssistState};
    use crate::models::{CredentialAutofillMatchRequestKey, PendingCredentialAutofill};

    fn instance(line: i64, revision: u64) -> Option<CredentialPromptInstance> {
        let row = (
            Some(TerminalLineId {
                epoch: 1,
                logical_line: line,
            }),
            revision,
        );
        Some(CredentialPromptInstance {
            input: row,
            label: row,
        })
    }

    #[test]
    fn cancellation_clears_pending_and_invalidates_password_read_callbacks() {
        let mut state = TerminalAssistState::new();
        state.credential_autofill_pending = Some(PendingCredentialAutofill {
            session_id: "session".into(),
            candidate: "credential".into(),
            expires_at_ms: u64::MAX,
        });
        state.credential_autofill_pending_request = Some(CredentialAutofillMatchRequestKey {
            session_id: "session".into(),
            request_id: 1,
            prompt_text: "Password:".into(),
        });
        state.credential_autofill_detection_pending = true;
        state.credential_autofill_buffer = "Password:".into();
        state.credential_prompt_input_until_ms = u64::MAX;
        assert!(state.credential_prompt_input_mode(1));
        let generation = state.credential_autofill_generation;
        assert!(state.credential_fill_is_current(true, generation));
        assert!(!state.credential_fill_is_current(false, generation));
        state.cancel_credential_autofill();
        assert!(state.credential_autofill_pending.is_none());
        assert!(state.credential_autofill_pending_request.is_none());
        assert!(!state.credential_autofill_detection_pending);
        assert!(state.credential_autofill_buffer.is_empty());
        assert!(!state.credential_prompt_input_mode(1));
        // Re-enabling cannot authorize a password read started before cancellation.
        assert!(!state.credential_fill_is_current(true, generation));
        assert!(state.credential_fill_is_current(true, state.credential_autofill_generation));
    }

    #[test]
    fn prompt_changes_invalidate_in_flight_fills_even_when_text_is_reused() {
        let mut state = TerminalAssistState::new();
        state.observe_credential_prompt_instance(instance(3, 1));
        let generation = state.credential_autofill_generation;
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(state.credential_fill_is_current(true, generation));
        state.observe_credential_prompt_instance(instance(3, 2));
        assert!(!state.credential_fill_is_current(true, generation));
        let generation = state.credential_autofill_generation;
        state.observe_credential_prompt_instance(instance(4, 2));
        assert!(!state.credential_fill_is_current(true, generation));
    }

    #[test]
    fn tui_label_redraw_and_input_row_movement_revoke_fills() {
        let mut state = TerminalAssistState::new();
        let mut prompt = instance(4, 1).unwrap();
        prompt.label = instance(3, 1).unwrap().input;
        state.observe_credential_prompt_instance(Some(prompt));
        let generation = state.credential_autofill_generation;
        prompt.label.1 += 1;
        state.observe_credential_prompt_instance(Some(prompt));
        assert!(!state.credential_fill_is_current(true, generation));
        let generation = state.credential_autofill_generation;
        prompt.input = instance(5, 1).unwrap().input;
        state.observe_credential_prompt_instance(Some(prompt));
        assert!(!state.credential_fill_is_current(true, generation));
    }

    #[test]
    fn dismissal_suppresses_same_prompt_until_new_line_or_line_revision() {
        let mut state = TerminalAssistState::new();
        let kind = CredentialPromptKind::Password;
        let prompt = "Enter password:";
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(state.remember_credential_prompt(kind, prompt));
        state.dismiss_credential_suggestions();
        for _ in 0..3 {
            // Output elsewhere does not identify a new prompt on this line.
            state.observe_credential_prompt_output();
            state.observe_credential_prompt_instance(instance(3, 1));
            assert!(!state.remember_credential_prompt(kind, prompt));
        }
        state.observe_credential_prompt_instance(instance(4, 1));
        assert!(state.remember_credential_prompt(kind, prompt));
        state.dismiss_credential_suggestions();
        state.observe_credential_prompt_instance(instance(4, 2));
        assert!(state.remember_credential_prompt(kind, prompt));
    }

    #[test]
    fn identical_prompt_redrawn_after_submission_can_offer_credentials_again() {
        let mut state = TerminalAssistState::new();
        let kind = CredentialPromptKind::Password;
        let prompt = "Enter password:";
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(state.remember_credential_prompt(kind, prompt));
        state.dismiss_credential_suggestions();
        state.credential_prompt_awaiting_output = true;
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(!state.remember_credential_prompt(kind, prompt));
        // A program can reuse the same line with identical final contents.
        state.observe_credential_prompt_output();
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(state.remember_credential_prompt(kind, prompt));
        assert!(!state.credential_prompt_awaiting_output);
        state.observe_credential_prompt_instance(instance(3, 1));
        assert!(!state.remember_credential_prompt(kind, prompt));
    }
}
