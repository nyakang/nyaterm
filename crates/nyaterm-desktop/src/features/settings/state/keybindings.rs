//! settings keybindings state and transitions.

use super::SettingsFeatureState;
use crate::shortcuts::{ShortcutBinding, ShortcutId, append_shortcut_binding};
use gpui::FocusHandle;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum KeybindingRecordingMode {
    Replace,
    Append,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) struct KeybindingRecording {
    pub shortcut_id: ShortcutId,
    pub mode: KeybindingRecordingMode,
}

impl KeybindingRecording {
    // Preview and confirmation must check the same complete set of configured chords.
    pub(in crate::features) fn candidate(
        self,
        pending: &ShortcutBinding,
        overrides: &HashMap<String, String>,
    ) -> Result<Option<ShortcutBinding>, String> {
        match self.mode {
            KeybindingRecordingMode::Replace => Ok(Some(pending.clone())),
            KeybindingRecordingMode::Append => {
                append_shortcut_binding(self.shortcut_id, pending, overrides)
            }
        }
    }
}

pub(super) struct KeybindingSettingsState {
    pub(super) recording: Option<KeybindingRecording>,
    pub(super) pending_binding: Option<ShortcutBinding>,
    pub(super) search_draft: String,
    pub(super) focus: FocusHandle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::features) struct KeybindingPresentationState {
    pub recording: Option<KeybindingRecording>,
    pub pending_binding: Option<ShortcutBinding>,
    pub search_draft: String,
}

impl SettingsFeatureState {
    pub(in crate::features) fn set_keybindings(&mut self, keybindings: HashMap<String, String>) {
        self.summary.keybindings = keybindings;
    }
    pub(in crate::features) fn keybinding_presentation(&self) -> KeybindingPresentationState {
        KeybindingPresentationState {
            recording: self.keybindings.recording,
            pending_binding: self.keybindings.pending_binding.clone(),
            search_draft: self.keybindings.search_draft.clone(),
        }
    }
    pub(in crate::features) fn keybinding_focus(&self) -> &FocusHandle {
        &self.keybindings.focus
    }
    pub(in crate::features) fn begin_keybinding_recording(
        &mut self,
        shortcut_id: ShortcutId,
        mode: KeybindingRecordingMode,
    ) {
        self.keybindings.recording = Some(KeybindingRecording { shortcut_id, mode });
        self.keybindings.pending_binding = None;
    }
    pub(in crate::features) fn cancel_keybinding_recording(&mut self) {
        self.keybindings.recording = None;
        self.keybindings.pending_binding = None;
    }
    pub(in crate::features) fn keybinding_recording(&self) -> Option<KeybindingRecording> {
        self.keybindings.recording
    }
    pub(in crate::features) fn pending_keybinding(&self) -> Option<&ShortcutBinding> {
        self.keybindings.pending_binding.as_ref()
    }
    pub(in crate::features) fn set_pending_keybinding(&mut self, binding: ShortcutBinding) {
        self.keybindings.pending_binding = Some(binding);
    }
    pub(in crate::features) fn finish_keybinding_recording(&mut self) {
        self.cancel_keybinding_recording();
    }
    pub(in crate::features) fn set_keybinding_search(&mut self, text: String) {
        self.keybindings.search_draft = text;
    }
    pub(in crate::features) fn clear_keybinding_search(&mut self) {
        self.keybindings.search_draft.clear();
    }
}
