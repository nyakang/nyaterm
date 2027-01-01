use std::sync::Arc;

use gpui::Context;

use crate::features::{FontCatalogPresentation, NyaTermApp};
use crate::models::SettingsTab;

use super::panel::{
    AiSettingsPresentation, CloudSyncPresentation, MasterPasswordPresentation, SettingsChrome,
    SettingsPresentation, SettingsSectionPresentation, SettingsSnapshot,
    TransferSettingsPresentation,
};

impl NyaTermApp {
    pub(in crate::features) fn request_settings_panel_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.settings.request_panel_refresh() {
            return;
        }
        self.defer_app_update(cx, |app, cx| {
            app.flush_settings_panel_snapshots(cx);
        });
    }

    pub(in crate::features) fn flush_settings_panel_snapshots(&mut self, cx: &mut Context<Self>) {
        self.reconcile_mcp_activity_visibility(cx);
        self.settings.clear_panel_refresh_request();
        self.ensure_keyword_highlight_inputs(cx);
        let main = self.build_settings_snapshot(cx);
        self.settings_panel
            .clone()
            .update(cx, |panel, cx| panel.set_snapshot(main, cx));
    }

    pub(in crate::features) fn build_settings_snapshot(&self, cx: &gpui::App) -> SettingsSnapshot {
        let active_tab = self.shell.settings_active_tab();
        let backup_prompt = self.settings.snapshot_password_prompt();
        let draft_dirty = self.settings_draft_dirty() || self.settings.theme_designer().dirty();
        let palette = self.theme_palette();
        let data_directory_notice = self.runtime.data_dir_notice().map(str::to_string);
        SettingsSnapshot {
            chrome: SettingsChrome {
                metrics: self.effective_ui_metrics(),
                palette,
                surface: self.shell_surface_color(palette.bg),
                transparent_bg: self.shell_transparent_color(palette.bg),
                transparent_surface: self.shell_transparent_color(palette.surface),
                transparent_section_header: self.shell_transparent_color(palette.section_header),
            },
            active_tab,
            settings: SettingsPresentation {
                summary: Arc::new(self.settings.summary().clone()),
                workspace_layout: Some(
                    self.settings
                        .workspace_layout_draft()
                        .cloned()
                        .unwrap_or_else(|| self.live_workspace_layout_preferences()),
                ),
                workspace_layout_mode: self.workspace_layout_mode(),
                workspace_focus_active: self.workspace_focus_active(),
                startup_options: (self.settings.has_settings_draft()
                    && active_tab == SettingsTab::General
                    && self.settings.summary().startup_mode
                        == nyaterm_core::models::startup::StartupMode::Specified)
                    .then(|| {
                        let previous = self
                            .settings_panel
                            .read(cx)
                            .settings
                            .startup_options
                            .as_ref();
                        nyaterm_settings_gpui::sections::startup::StartupOptions::project(
                            previous,
                            self.connection_state.catalog_revisions(),
                            self.connection_state.groups(),
                            self.connection_state.connections(),
                        )
                    }),
                theme_options: self.settings.theme_options(),
                system_appearance: self.settings.system_appearance(),
                effective_theme: self.settings.effective_theme_id().to_owned().into(),
                theme_diagnostics: self.settings.theme_diagnostics(),
                theme_designer: self.settings.theme_designer().clone(),
                keyword_config: self.settings.keyword_config_snapshot(),
                search_engine_presentation: self.settings.search_engine_presentation(),
                keyword_highlight_presentation: self.settings.keyword_highlight_presentation(),
                keybinding_presentation: self.settings.keybinding_presentation(),
                master_password: {
                    let master_password = self.settings.master_password();
                    MasterPasswordPresentation {
                        enabled: master_password.enabled,
                        draft: master_password.draft.to_owned().into(),
                    }
                },
                font_catalog: FontCatalogPresentation::new(
                    self.settings.font_catalog_state(),
                    self.settings.font_catalog_generation(),
                    self.settings.font_catalog_snapshot(),
                ),
                search_engine_focus: self.settings.search_engine_focus().clone(),
                keyword_highlight_focus: self.settings.keyword_highlight_focus().clone(),
                keybinding_focus: self.settings.keybinding_focus().clone(),
                snapshot_password_prompt: self.settings.snapshot_password_prompt(),
                snapshot_password_prompt_active: self.settings.snapshot_password_prompt_active(),
                config_path_prompt_active: self.settings.config_path_prompt_active(),
                terminal_theme_is_dark: self.terminal_theme_is_dark(),
                terminal_ansi: self.terminal_theme_palette().terminal_ansi,
                terminal_background: self.terminal_theme_palette().terminal_bg,
                data_directory: self.runtime.data_dir().display().to_string().into(),
                data_directory_custom: self.runtime.data_dir_custom(),
                data_directory_editable: self.runtime.mode() != nyaterm_core::RuntimeMode::Portable,
                data_directory_restart_pending: self.runtime.data_directory_pending(),
                data_directory_notice: data_directory_notice.map(Into::into),
                data_directory_sync_client: self
                    .runtime
                    .data_directory_sync_client()
                    .map(Into::into),
            },
            ai: AiSettingsPresentation {
                action_editor: self.ai.action_editor().clone(),
                providers: self.ai.provider_view().clone(),
                config: Arc::new(nyaterm_core::mask_ai_settings(self.ai.pending_settings())),
                header_errors: Arc::new(self.ai.settings_header_errors()),
                manual_model_drafts: Arc::new(self.ai.settings_manual_model_drafts().clone()),
                credential_draft_key_ids: Arc::new(
                    self.ai
                        .settings_credential_secret_drafts()
                        .iter()
                        .filter(|(_, secret)| !secret.trim().is_empty())
                        .map(|(id, _)| id.clone())
                        .collect(),
                ),
                agent_management: self.ai.agent_management_view().clone(),
                agent_editor: self.ai.agent_editor_view().clone(),
                mcp_activity: self.mcp.activity.view.clone(),
            },
            cloud_sync: CloudSyncPresentation {
                v4_preview: self.cloud_sync.v4_summary().cloned(),
                settings: Arc::new(self.cloud_sync.settings().clone()),
                state: self.cloud_sync.state().clone(),
                pending_settings: self.cloud_sync.pending_settings(),
                secret_draft: self.cloud_sync.secret_draft().clone(),
                status: self.cloud_sync.status().to_string(),
                job_running: self.cloud_sync.job_running(),
                live_state: self
                    .cloud_sync
                    .display_state(self.cloud_sync_form_enabled()),
                preview_generation: self.cloud_sync.preview_generation(),
                conflict: self.cloud_sync.conflict().cloned(),
                github_auth: self.cloud_sync.github_auth().clone(),
                compatibility_repair_candidates: self
                    .cloud_sync
                    .compatibility_repair_candidates()
                    .map(|candidates| candidates.to_vec()),
            },
            translation: self.translation.settings_view(
                self.settings
                    .settings_draft_snapshot()
                    .map(|base| (&base.translation_settings, &base.translation_secret_draft)),
            ),
            transfer: TransferSettingsPresentation {
                duplicate_policy: self.transfer.duplicate_policy(),
            },
            text_inputs: super::panel::SettingsTextInputs {
                registered: self.text_inputs.settings_text_fields(),
                row: self.settings.keyword_inputs().input_handles().collect(),
            },
            number_inputs: self.text_inputs.settings_number_fields(),
            draft_open: self.settings.has_settings_draft(),
            draft_dirty,
            validation_error: draft_dirty
                .then(|| self.pending_settings_validation_error())
                .flatten(),
            backup_prompt,
            expanded_groups: Arc::from(
                ["workspace", "terminal_session", "ai_group"]
                    .into_iter()
                    .filter(|group| self.shell.settings_group_is_expanded(group))
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ),
            section: match active_tab {
                SettingsTab::General => SettingsSectionPresentation::General,
                SettingsTab::Appearance => SettingsSectionPresentation::Appearance,
                SettingsTab::Interaction => SettingsSectionPresentation::Interaction,
                SettingsTab::Keybindings => SettingsSectionPresentation::Keybindings,
                SettingsTab::TerminalGeneral => SettingsSectionPresentation::TerminalGeneral,
                SettingsTab::RemoteMonitoring => SettingsSectionPresentation::RemoteMonitoring,
                SettingsTab::Search => SettingsSectionPresentation::Search,
                SettingsTab::Translation => SettingsSectionPresentation::Translation,
                SettingsTab::AiGeneral => SettingsSectionPresentation::AiGeneral,
                SettingsTab::AiModels => SettingsSectionPresentation::AiModels,
                SettingsTab::AiRules => SettingsSectionPresentation::AiRules,
                SettingsTab::AiAgents => SettingsSectionPresentation::AiAgents,
                SettingsTab::Transfer => SettingsSectionPresentation::Transfer,
                SettingsTab::Security => SettingsSectionPresentation::Security,
                SettingsTab::SyncBackup => SettingsSectionPresentation::SyncBackup,
            },
        }
    }
}
