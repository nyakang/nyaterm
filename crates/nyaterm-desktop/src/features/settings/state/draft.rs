//! Settings transaction baseline and dirty domains have one feature owner.
use super::{SettingsFeatureState, SettingsPersistenceDomain, SettingsWorkspaceLayoutDraft};
use std::collections::HashSet;

use nyaterm_core::{
    AiSettings, AppSettingsSummary, CloudSyncSettings, KeywordHighlightConfig, TranslationSettings,
};

use crate::models::TranslationSecretDraft;
use nyaterm_core::cloud_sync::provider_config::CloudSyncSecretDraft;

#[derive(Debug, Clone)]
pub(in crate::features) struct SettingsDraftSnapshot {
    pub revisions: crate::app_shell::SettingsDraftRevisions,
    pub settings: AppSettingsSummary,
    pub workspace_layout: SettingsWorkspaceLayoutDraft,
    pub ai_settings: AiSettings,
    pub ai_model_draft: String,
    pub ai_base_url_draft: String,
    pub ai_secret_draft: nyaterm_core::SecretString,
    pub cloud_sync_settings: CloudSyncSettings,
    pub cloud_sync_secret_draft: CloudSyncSecretDraft,
    pub translation_settings: TranslationSettings,
    pub translation_secret_draft: TranslationSecretDraft,
    pub keyword_highlights: KeywordHighlightConfig,
    pub master_password_enabled: bool,
    pub master_password_draft: nyaterm_core::SecretString,
}

#[derive(Default)]
pub(super) struct SettingsDraftState {
    snapshot: Option<SettingsDraftSnapshot>,
    quake_change: std::rc::Weak<()>,
    pub(super) workspace_layout: Option<SettingsWorkspaceLayoutDraft>,
    pub(super) dirty_domains: HashSet<SettingsPersistenceDomain>,
}

impl SettingsFeatureState {
    pub(in crate::features) fn stage_quake_hotkey(&mut self, keys: String) {
        self.draft.quake_change = Default::default();
        self.summary.quake_mode_hotkey = keys;
    }

    pub(in crate::features) fn restore_quake_hotkey(&mut self) {
        if let Some(base) = &self.draft.snapshot {
            self.summary
                .quake_mode_hotkey
                .clone_from(&base.settings.quake_mode_hotkey);
        }
    }

    // A dropped store request must also release the in-flight guard.
    pub(in crate::features) fn begin_quake_change(&mut self) -> Option<std::rc::Rc<()>> {
        if self.draft.quake_change.upgrade().is_some() {
            return None;
        }
        let guard = std::rc::Rc::new(());
        self.draft.quake_change = std::rc::Rc::downgrade(&guard);
        Some(guard)
    }

    pub(in crate::features) fn is_current_quake_change(&self, guard: &std::rc::Rc<()>) -> bool {
        self.draft
            .quake_change
            .ptr_eq(&std::rc::Rc::downgrade(guard))
    }

    pub(in crate::features) fn adopt_imported_keyword_config(
        &mut self,
        config: KeywordHighlightConfig,
    ) {
        // Import has already committed this domain. Other settings may have been
        // edited while the picker or worker was pending and retain their baseline.
        if let Some(snapshot) = self.draft.snapshot.as_mut() {
            snapshot.keyword_highlights = config.clone();
        }
        self.replace_keyword_config(config);
        self.keyword_persistence_dirty = false;
    }

    pub(in crate::features) fn settings_draft_snapshot(&self) -> Option<&SettingsDraftSnapshot> {
        self.draft.snapshot.as_ref()
    }

    pub(in crate::features) fn has_settings_draft(&self) -> bool {
        self.draft.snapshot.is_some()
    }

    pub(in crate::features) fn set_settings_draft_snapshot(
        &mut self,
        snapshot: SettingsDraftSnapshot,
    ) {
        self.draft.workspace_layout = Some(snapshot.workspace_layout.clone());
        self.draft.snapshot = Some(snapshot);
    }

    pub(in crate::features) fn take_settings_draft_snapshot(
        &mut self,
    ) -> Option<SettingsDraftSnapshot> {
        self.draft.quake_change = Default::default();
        self.draft.workspace_layout = None;
        self.draft.snapshot.take()
    }

    pub(in crate::features) fn clear_settings_draft_snapshot(&mut self) -> bool {
        self.draft.quake_change = Default::default();
        self.draft.workspace_layout = None;
        self.draft.snapshot.take().is_some()
    }
}
