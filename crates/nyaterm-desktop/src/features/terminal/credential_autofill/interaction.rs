use crate::features::NyaTermApp;
use crate::models::{CredentialAutofillTarget, CredentialSuggestionState};
use gpui::{Context, KeyDownEvent};
use nyaterm_core::CredentialPromptKind;

impl NyaTermApp {
    pub(in crate::features) fn dismiss_credential_suggestions(&mut self, cx: &mut Context<Self>) {
        let had_panel = self.terminal.assist.dismiss_credential_suggestions();
        if had_panel {
            cx.notify();
        }
    }
    pub(super) fn show_credential_panel(
        &mut self,
        kind: CredentialPromptKind,
        matches: Vec<CredentialAutofillTarget>,
        prompt_text: String,
        cx: &mut Context<Self>,
    ) {
        self.sync_credential_authorization(cx);
        if !self.credential_autofill_enabled() || matches.is_empty() {
            return;
        }
        let Some(session_id) = self.session.active_id_owned() else {
            return;
        };
        self.dismiss_command_suggestions(cx);
        let selected_index = (matches.len() == 1).then_some(0);
        self.terminal.assist.credential_suggestions = Some(CredentialSuggestionState {
            session_id,
            kind,
            matches,
            prompt_text,
            selected_index,
        });
        cx.notify();
    }
    pub(in crate::features) fn select_credential_suggestion(
        &mut self,
        target: CredentialAutofillTarget,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_credential_authorization(cx) {
            return;
        }
        if !self.credential_autofill_enabled() {
            return;
        }
        self.sync_credential_autofill_from_active_snapshot(cx);
        let Some(state) = self.terminal.assist.credential_suggestions.clone() else {
            return;
        };
        if !state.matches.contains(&target) {
            return;
        }
        if self.terminal.assist.credential_autofill_sending {
            return;
        }
        let was_username = state.kind == CredentialPromptKind::Username;
        self.terminal.assist.credential_autofill_sending = true;
        // A new choice revokes the previous account before its asynchronous read.
        self.terminal.assist.credential_autofill_pending = None;
        self.send_credential_value(&target, state.kind, &state.session_id, cx);
        self.terminal.assist.credential_autofill_sending = false;
        self.terminal.assist.credential_suggestions = None;
        self.terminal
            .assist
            .remember_credential_prompt(state.kind, &state.prompt_text);

        if was_username {
            // Keep buffer so a password prompt that arrived during selection can still be detected.
            if !self.terminal.assist.credential_autofill_buffer.is_empty() {
                self.detect_credential_prompt(cx);
            }
        } else {
            self.terminal.assist.credential_autofill_buffer.clear();
        }
        cx.notify();
    }
    pub(in crate::features) fn handle_credential_suggestion_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.terminal.assist.credential_suggestions.as_ref() else {
            return false;
        };
        if state.matches.is_empty() {
            return false;
        }
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            // A chord such as Ctrl+V is input the panel cannot act on, so it
            // dismisses like any other key. Leaving the panel open let the next
            // Enter submit the highlighted password on top of the pasted one.
            self.dismiss_credential_suggestions(cx);
            return false;
        }
        match keystroke.key.as_str() {
            "escape" => {
                self.dismiss_credential_suggestions(cx);
                true
            }
            "up" => {
                if let Some(state) = self.terminal.assist.credential_suggestions.as_mut() {
                    state.selected_index = credential_suggestion_step_selection(
                        state.selected_index,
                        state.matches.len(),
                        -1,
                    );
                    cx.notify();
                }
                true
            }
            "down" => {
                if let Some(state) = self.terminal.assist.credential_suggestions.as_mut() {
                    state.selected_index = credential_suggestion_step_selection(
                        state.selected_index,
                        state.matches.len(),
                        1,
                    );
                    cx.notify();
                }
                true
            }
            "enter" => {
                if self.apply_selected_credential_suggestion(cx) {
                    true
                } else {
                    self.dismiss_credential_suggestions(cx);
                    false
                }
            }
            _ => {
                // Typing while the panel is open dismisses it (Tauri parity).
                self.dismiss_credential_suggestions(cx);
                false
            }
        }
    }
}
pub(super) fn credential_suggestion_step_selection(
    current: Option<usize>,
    len: usize,
    direction: i32,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if direction > 0 {
        return match current {
            None => Some(0),
            Some(index) if index + 1 < len => Some(index + 1),
            Some(_) => None,
        };
    }
    if direction < 0 {
        return match current {
            None => Some(len - 1),
            Some(0) => None,
            Some(index) => Some(index.min(len - 1).saturating_sub(1)),
        };
    }
    current.map(|index| index.min(len - 1))
}
