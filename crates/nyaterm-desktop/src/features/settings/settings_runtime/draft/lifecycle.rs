use super::merge::{copy_settings_shell_state, settings_draft_matches};
use crate::features::NyaTermApp;
use crate::features::settings::SettingsDraftSnapshot;
use gpui::Context;
use nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy;
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn begin_settings_draft(&mut self, cx: &mut Context<Self>) {
        if self.settings.has_settings_draft() {
            return;
        }
        self.settings.clear_draft_dirty_domains();
        self.translation.open_settings_editor();
        let (translation_settings, translation_secret_draft) =
            self.translation.settings_draft_snapshot();
        let (cloud_sync_settings, cloud_sync_secret_draft) =
            self.cloud_sync.settings_draft_snapshot();
        let (ai_settings, ai_model_draft, ai_base_url_draft, ai_secret_draft) =
            self.ai.settings_draft_snapshot();
        let master_password = self.settings.master_password();
        self.settings
            .set_settings_draft_snapshot(SettingsDraftSnapshot {
                revisions: self.process_state.read(cx).settings_draft_revisions(),
                settings: self.settings.summary().clone(),
                workspace_layout: self.live_workspace_layout_preferences(),
                ai_settings,
                ai_model_draft,
                ai_base_url_draft,
                ai_secret_draft,
                cloud_sync_settings,
                cloud_sync_secret_draft,
                translation_settings,
                translation_secret_draft,
                keyword_highlights: self.settings.keyword_config().clone(),
                master_password_enabled: master_password.enabled,
                master_password_draft: master_password.draft.to_owned().into(),
            });
        self.request_settings_panel_refresh(cx);
    }

    pub(in crate::features) fn settings_draft_dirty(&self) -> bool {
        let Some(snapshot) = self.settings.settings_draft_snapshot() else {
            return false;
        };
        let master_password = self.settings.master_password();
        self.settings
            .workspace_layout_draft()
            .is_some_and(|draft| draft != &snapshot.workspace_layout)
            || !settings_draft_matches(&snapshot.settings, self.settings.summary())
            || !self.ai.settings_draft_matches(
                &snapshot.ai_settings,
                &snapshot.ai_model_draft,
                &snapshot.ai_base_url_draft,
                &snapshot.ai_secret_draft,
            )
            || !self.cloud_sync.settings_draft_matches(
                &snapshot.cloud_sync_settings,
                &snapshot.cloud_sync_secret_draft,
            )
            || !self.translation.settings_draft_matches(
                &snapshot.translation_settings,
                &snapshot.translation_secret_draft,
            )
            || snapshot.keyword_highlights != *self.settings.keyword_config()
            || snapshot.master_password_enabled != master_password.enabled
            || snapshot.master_password_draft.expose_secret() != master_password.draft
    }

    /// Returns true when a settings save should stay in the in-memory draft.
    pub(in crate::features) fn defer_settings_persistence(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.request_settings_panel_refresh(cx);
        if !self.settings.has_settings_draft() {
            return false;
        }
        self.settings
            .update_store_status(t!("settings.draftChanged").to_string(), true);
        self.shell
            .set_status(t!("settings.draftChanged").to_string());
        cx.notify();
        true
    }

    pub(in crate::features) fn defer_settings_domain_persistence(
        &mut self,
        domain: crate::features::settings::SettingsPersistenceDomain,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.defer_settings_persistence(cx) {
            return false;
        }
        self.settings.mark_draft_domain_dirty(domain);
        true
    }

    pub(in crate::features) fn block_cloud_sync_for_settings_draft(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings_draft_dirty() {
            return false;
        }
        self.cloud_sync
            .set_status(t!("settings.applySettingsFirst"));
        self.shell.set_status(self.cloud_sync.status().to_string());
        cx.notify();
        true
    }

    pub(in crate::features) fn block_import_for_settings_draft(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings_draft_dirty() {
            return false;
        }
        self.shell.set_status(t!("settings.syncApplyOrCancelFirst"));
        self.settings
            .update_store_status(self.shell.status().to_string(), false);
        cx.notify();
        true
    }

    pub(in crate::features) fn rebase_open_settings_draft(&mut self, cx: &mut Context<Self>) {
        if !self.settings.has_settings_draft() {
            return;
        }
        self.settings.clear_settings_draft_snapshot();
        self.settings.rebase_master_password();
        self.begin_settings_draft(cx);
    }

    pub(in crate::features) fn cancel_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.theme_designer().submitting {
            return;
        }
        if self.settings.theme_designer().dirty() {
            self.theme_designer_action(
                crate::features::settings::theme_designer::ThemeIntent::CloseSettings,
                cx,
            );
            return;
        }
        self.settings.theme_designer_mut().reset();
        self.hide_ai_provider_secret(cx);
        if let Some(mut snapshot) = self.settings.take_settings_draft_snapshot() {
            let previous_mcp = self.http_mcp_settings();
            let shared = self.process_state.read(cx);
            if shared.settings_draft_revisions().ai != snapshot.revisions.ai {
                // A cancelled draft must not restore a token another window revoked.
                snapshot.ai_settings.external_mcp =
                    shared.snapshot().ai_settings.external_mcp.clone();
            }
            copy_settings_shell_state(&mut snapshot.settings, self.settings.summary());
            self.apply_gpui_settings(snapshot.settings, cx);
            self.ai.restore_settings_draft(
                snapshot.ai_settings,
                snapshot.ai_model_draft,
                snapshot.ai_base_url_draft,
                snapshot.ai_secret_draft,
            );
            self.reconcile_mcp_after_shared_settings(&previous_mcp, cx);
            self.cloud_sync.replace_settings(
                snapshot.cloud_sync_settings,
                snapshot.cloud_sync_secret_draft,
            );
            self.translation.replace_settings(
                snapshot.translation_settings,
                snapshot.translation_secret_draft,
            );
            self.reset_translation_settings_inputs(cx);
            self.settings
                .replace_keyword_config(snapshot.keyword_highlights);
            self.settings.restore_master_password_draft(
                snapshot.master_password_enabled,
                snapshot.master_password_draft,
            );
            self.recording
                .set_memory_limit(self.settings.summary().recording_memory_limit_bytes as usize);
            self.transfer
                .set_duplicate_policy(SftpDuplicatePolicy::from_legacy_value(
                    &self.settings.summary().transfer_duplicate_strategy,
                ));
            self.sync_terminal_encodings_from_settings();
            self.invalidate_terminal_cell_metrics(cx);
            self.invalidate_paint_theme_caches();
            self.sync_ai_drafts_from_active_profile();
            self.reset_ai_settings_inputs(cx);
            self.refresh_visible_terminal_surfaces(cx);
        }
        self.settings.clear_draft_dirty_domains();
        self.finish_settings_page(cx);
        self.request_settings_panel_refresh(cx);
    }

    pub(in crate::features) fn confirm_settings_draft(&mut self, cx: &mut Context<Self>) {
        if self.settings_draft_dirty() || self.settings.theme_designer().dirty() {
            self.apply_settings_draft(true, cx);
        } else {
            self.settings.clear_settings_draft_snapshot();
            self.settings.clear_draft_dirty_domains();
            self.finish_settings_page(cx);
        }
        self.request_settings_panel_refresh(cx);
    }

    pub(in crate::features) fn toggle_settings_master_password(&mut self, cx: &mut Context<Self>) {
        self.shell.set_status(
            match self
                .settings
                .toggle_master_password(self.cloud_sync.settings().enabled)
            {
                Ok(true) => t!("settings.masterPasswordEnabled").to_string(),
                Ok(false) => t!("settings.masterPasswordRemovalStaged").to_string(),
                Err(error) => error.to_string(),
            },
        );
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }

    /// Apply an edit from the master password box.
    ///
    /// Like the cloud sync fields, the box must publish into the panel snapshot:
    /// the switch state, the "is set" badge, and the apply button all read the
    /// flushed snapshot, so an edit that only notifies leaves the button grey and
    /// looks like the keystroke never arrived.
    pub(in crate::features) fn apply_settings_master_password(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.edit_master_password_draft(text) {
            return;
        }
        self.cloud_sync.invalidate_preview();
        self.shell
            .set_status(t!("settings.masterPasswordEdited").to_string());
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }

    pub(super) fn finish_settings_page(&mut self, cx: &mut Context<Self>) {
        self.cloud_sync.invalidate_preview();
        self.translation.close_settings_editor();
        let browser_was_visible = self.transfer_browser_is_visible();
        self.collapse_open_search_engine(cx);
        self.hide_secret_inputs(cx);
        self.settings.theme_designer_mut().reset();
        self.forget_text_inputs("theme.designer.");
        self.cancel_github_gist_auth(cx);
        self.hide_ai_provider_secret(cx);
        self.ai.close_settings_editors();
        self.forget_text_inputs("ai.credential.");
        self.settings.clear_keyword_highlight_edit();
        self.forget_text_inputs("ai.settings.action.");
        self.forget_text_inputs("ai.settings.manual-model.");
        self.forget_text_inputs("keyword.highlight.");
        self.close_settings_workspace_tab(cx);
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.shell
            .set_status(t!("settings.settingsClosed").to_string());
        cx.notify();
    }
}
