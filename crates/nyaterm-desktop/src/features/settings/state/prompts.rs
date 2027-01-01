//! settings prompts state and transitions.

use super::SettingsFeatureState;
use crate::models::{
    ConfigPathPromptKind, DiagnosticsPathPromptKind, KeywordHighlightPathPromptKind,
    SnapshotPasswordPromptKind, SnapshotPasswordPromptState,
};
use nyaterm_executor::blocking::JobCancellationHandle;
use nyaterm_settings_gpui::about::AboutDialog;
use nyaterm_ui::NyaDialogHandle;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct SettingsPromptState {
    about: Option<gpui::WeakEntity<AboutDialog>>,
    pub(super) config_path: Option<ConfigPathPromptKind>,
    pub(super) diagnostics_path: Option<DiagnosticsPathPromptKind>,
    pub(super) keyword_highlight_path: Option<KeywordHighlightPathPromptKind>,
    pub(super) snapshot_password: Option<SnapshotPasswordPromptState>,
    pub(super) pending_portable_import: Option<PathBuf>,
    snapshot_generation: u64,
    password_dialog: Option<NyaDialogHandle>,
    validation: Option<JobCancellationHandle>,
    validation_error: Option<String>,
    pub(super) quit_session_count: Option<usize>,
}

impl SettingsFeatureState {
    pub(in crate::features) fn track_about(&mut self, dialog: &gpui::Entity<AboutDialog>) {
        self.prompts.about = Some(dialog.downgrade());
    }

    pub(in crate::features) fn about(&self) -> Option<gpui::Entity<AboutDialog>> {
        self.prompts.about.as_ref()?.upgrade()
    }

    pub(in crate::features) fn begin_quit_confirmation(&mut self, count: usize) -> bool {
        if self.prompts.quit_session_count.is_some() {
            return false;
        }
        self.prompts.quit_session_count = Some(count);
        true
    }
    pub(in crate::features) fn take_quit_confirmation(&mut self) -> Option<usize> {
        self.prompts.quit_session_count.take()
    }
    pub(in crate::features) fn config_path_prompt_active(&self) -> bool {
        self.prompts.config_path.is_some()
    }
    pub(in crate::features) fn begin_config_path_prompt(
        &mut self,
        kind: ConfigPathPromptKind,
    ) -> bool {
        if self.prompts.config_path.is_some() {
            return false;
        }
        self.prompts.config_path = Some(kind);
        self.prompts.snapshot_generation = self.prompts.snapshot_generation.wrapping_add(1);
        true
    }
    pub(in crate::features) fn snapshot_generation(&self) -> u64 {
        self.prompts.snapshot_generation
    }
    pub(in crate::features) fn track_snapshot_dialog(&mut self, handle: NyaDialogHandle) {
        self.prompts.password_dialog = Some(handle);
    }
    pub(in crate::features) fn snapshot_dialog(&self) -> Option<&NyaDialogHandle> {
        self.prompts.password_dialog.as_ref()
    }
    pub(in crate::features) fn start_snapshot_validation(&mut self, handle: JobCancellationHandle) {
        self.prompts.validation = Some(handle);
        self.prompts.validation_error = None;
    }
    pub(in crate::features) fn snapshot_validating(&self) -> bool {
        self.prompts.validation.is_some()
    }
    pub(in crate::features) fn snapshot_validation_error(&self) -> Option<&str> {
        self.prompts.validation_error.as_deref()
    }
    pub(in crate::features) fn fail_snapshot_validation(&mut self, message: String) {
        self.prompts.validation = None;
        self.prompts.validation_error = Some(message);
    }
    pub(in crate::features) fn end_snapshot_dialog(&mut self) {
        if let Some(job) = self.prompts.validation.take() {
            job.cancel();
        }
        self.prompts.password_dialog = None;
        self.prompts.snapshot_password = None;
        self.prompts.pending_portable_import = None;
        self.prompts.validation_error = None;
    }
    pub(in crate::features) fn finish_config_path_prompt(
        &mut self,
        kind: ConfigPathPromptKind,
    ) -> bool {
        if self.prompts.config_path != Some(kind) {
            return false;
        }
        self.prompts.config_path = None;
        true
    }
    pub(in crate::features) fn begin_diagnostics_path_prompt(&mut self) -> bool {
        if self.prompts.diagnostics_path.is_some() {
            return false;
        }
        self.prompts.diagnostics_path = Some(DiagnosticsPathPromptKind::Export);
        true
    }
    pub(in crate::features) fn finish_diagnostics_path_prompt(&mut self) -> bool {
        if self.prompts.diagnostics_path != Some(DiagnosticsPathPromptKind::Export) {
            return false;
        }
        self.prompts.diagnostics_path = None;
        true
    }
    pub(in crate::features) fn begin_keyword_highlight_path_prompt(&mut self) -> bool {
        if self.prompts.keyword_highlight_path.is_some() {
            return false;
        }
        self.prompts.keyword_highlight_path = Some(KeywordHighlightPathPromptKind::Import);
        true
    }
    pub(in crate::features) fn finish_keyword_highlight_path_prompt(&mut self) -> bool {
        if self.prompts.keyword_highlight_path != Some(KeywordHighlightPathPromptKind::Import) {
            return false;
        }
        self.prompts.keyword_highlight_path = None;
        true
    }
    pub(in crate::features) fn snapshot_password_prompt(
        &self,
    ) -> Option<SnapshotPasswordPromptState> {
        self.prompts.snapshot_password.clone()
    }
    pub(in crate::features) fn snapshot_password_prompt_active(&self) -> bool {
        self.prompts.snapshot_password.is_some()
    }
    pub(in crate::features) fn begin_snapshot_password_prompt(
        &mut self,
        kind: SnapshotPasswordPromptKind,
    ) -> bool {
        if self.prompts.config_path.is_some() || self.prompts.snapshot_password.is_some() {
            return false;
        }
        self.prompts.snapshot_generation = self.prompts.snapshot_generation.wrapping_add(1);
        self.prompts.snapshot_password = Some(SnapshotPasswordPromptState {
            kind,
            value: nyaterm_core::SecretString::default(),
        });
        true
    }
    pub(in crate::features) fn take_snapshot_password_prompt(
        &mut self,
    ) -> Option<SnapshotPasswordPromptState> {
        self.prompts.snapshot_password.take()
    }
    pub(in crate::features) fn restore_snapshot_password_prompt(
        &mut self,
        kind: SnapshotPasswordPromptKind,
    ) {
        self.prompts.snapshot_password = Some(SnapshotPasswordPromptState {
            kind,
            value: nyaterm_core::SecretString::default(),
        });
    }
    pub(in crate::features) fn apply_snapshot_password_input(
        &mut self,
        text: String,
    ) -> Option<SnapshotPasswordPromptKind> {
        let state = self.prompts.snapshot_password.as_mut()?;
        state.value = text.into();
        self.prompts.validation_error = None;
        Some(state.kind)
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::features) fn set_pending_portable_import_path(&mut self, path: PathBuf) {
        self.prompts.pending_portable_import = Some(path);
    }
    pub(in crate::features) fn pending_portable_import_path(&self) -> Option<PathBuf> {
        self.prompts.pending_portable_import.clone()
    }
}
