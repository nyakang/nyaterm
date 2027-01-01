use crate::features::FontAvailability;
use crate::features::FontCatalogKind;
use crate::features::FontCatalogLoadState;
use crate::features::FontCatalogPresentation;
use crate::features::FontResolutionStatus;
use crate::features::ai::agent_management::AgentManagementView;
use crate::features::settings::KeybindingPresentationState;
use crate::features::settings::KeywordHighlightPresentationState;
use crate::features::settings::SearchEnginePresentationState;
use crate::features::sync::CloudSyncLiveState;
use crate::features::translation::state::settings::TranslationSettingsView;
use crate::models::CloudSyncConflictState;
use crate::models::GithubGistAuthState;
use crate::models::KeywordHighlightEditorField;
use crate::models::SettingsTab;
use crate::models::SnapshotPasswordPromptState;
use gpui::Context;
use gpui::Entity;
use gpui::SharedString;
use nyaterm_core::AiSettings;
use nyaterm_core::AppSettingsSummary;
use nyaterm_core::KeywordHighlightConfig;
use nyaterm_core::sync_schema::selection::CloudSyncSelection;
use nyaterm_ui::NyaNumberInputState;
use std::collections::HashMap;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use super::SettingsPanel;

pub(in crate::features) use nyaterm_settings_gpui::{
    MasterPasswordPresentation, SettingsChrome, SettingsSectionPresentation,
};

/// A rule's local controls can change without copying the long-lived tab fields.
#[derive(Clone, PartialEq)]
pub(in crate::features) struct SettingsTextInputs {
    pub registered: Rc<HashMap<SharedString, Entity<nyaterm_ui::NyaInputState>>>,
    pub row: HashMap<SharedString, Entity<nyaterm_ui::NyaInputState>>,
}

impl SettingsTextInputs {
    pub(super) fn get(&self, id: &str) -> Option<&Entity<nyaterm_ui::NyaInputState>> {
        self.row.get(id).or_else(|| self.registered.get(id))
    }

    #[cfg(test)]
    pub(in crate::features) fn contains_key(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    #[cfg(test)]
    pub(in crate::features) fn len(&self) -> usize {
        self.registered.len() + self.row.len()
    }
}

#[derive(Clone)]
pub(in crate::features) struct SettingsSnapshot {
    pub chrome: SettingsChrome,
    pub active_tab: SettingsTab,
    pub settings: SettingsPresentation,
    pub ai: AiSettingsPresentation,
    pub cloud_sync: Rc<CloudSyncPresentation>,
    pub translation: TranslationSettingsView,
    pub transfer: TransferSettingsPresentation,
    pub text_inputs: SettingsTextInputs,
    pub number_inputs: Rc<HashMap<SharedString, Entity<NyaNumberInputState>>>,
    pub draft_open: bool,
    pub draft_dirty: bool,
    pub validation_error: Option<String>,
    pub backup_prompt: Option<SnapshotPasswordPromptState>,
    pub expanded_groups: Arc<[String]>,
    pub section: SettingsSectionPresentation,
}

impl PartialEq for SettingsSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.chrome == other.chrome
            && self.active_tab == other.active_tab
            && self.draft_open == other.draft_open
            && self.draft_dirty == other.draft_dirty
            && self.validation_error == other.validation_error
            && self.backup_prompt == other.backup_prompt
            && self.expanded_groups == other.expanded_groups
            && self.section == other.section
            // The input handles are compared too: a flush whose only change is a newly
            // built input must reach the panel, or the row that revealed it draws an
            // empty box.
            && self.text_inputs == other.text_inputs
            && self.number_inputs == other.number_inputs
            && self.active_section_eq(other)
    }
}

impl SettingsSnapshot {
    fn active_section_eq(&self, other: &Self) -> bool {
        match self.active_tab {
            SettingsTab::AiGeneral
            | SettingsTab::AiModels
            | SettingsTab::AiRules
            | SettingsTab::AiAgents => self.ai == other.ai,
            SettingsTab::SyncBackup => {
                self.settings == other.settings && self.cloud_sync == other.cloud_sync
            }
            SettingsTab::Translation => self.translation == other.translation,
            SettingsTab::Transfer => {
                self.settings == other.settings && self.transfer == other.transfer
            }
            SettingsTab::General
            | SettingsTab::Appearance
            | SettingsTab::Interaction
            | SettingsTab::Keybindings
            | SettingsTab::RemoteMonitoring
            | SettingsTab::TerminalGeneral
            | SettingsTab::Search => self.settings == other.settings,
            SettingsTab::Security => {
                self.settings == other.settings
                    && self.cloud_sync.enabled == other.cloud_sync.enabled
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub(in crate::features) struct SettingsPresentation {
    pub(in crate::features) summary: Arc<AppSettingsSummary>,
    pub(in crate::features) workspace_layout:
        Option<crate::features::settings::SettingsWorkspaceLayoutDraft>,
    pub(in crate::features) workspace_layout_mode:
        nyaterm_core::models::workspace_layout::BaseLayoutMode,
    pub(in crate::features) workspace_focus_active: bool,
    pub(in crate::features) startup_options:
        Option<Arc<nyaterm_settings_gpui::sections::startup::StartupOptions>>,
    pub(in crate::features) theme_options: Arc<[(String, String)]>,
    pub(in crate::features) system_appearance: nyaterm_core::themes::appearance::SystemAppearance,
    pub(in crate::features) effective_theme: SharedString,
    pub(in crate::features) theme_diagnostics: Arc<[String]>,
    pub(in crate::features) theme_designer:
        crate::features::settings::theme_designer::ThemeDesignerState,
    pub(in crate::features) keyword_config: Arc<KeywordHighlightConfig>,
    pub(in crate::features) search_engine_presentation: SearchEnginePresentationState,
    pub(in crate::features) keyword_highlight_presentation: KeywordHighlightPresentationState,
    pub(in crate::features) keybinding_presentation: KeybindingPresentationState,
    pub(in crate::features) master_password: MasterPasswordPresentation,
    pub(in crate::features) font_catalog: FontCatalogPresentation,
    pub(in crate::features) search_engine_focus: gpui::FocusHandle,
    pub(in crate::features) keyword_highlight_focus: gpui::FocusHandle,
    pub(in crate::features) keybinding_focus: gpui::FocusHandle,
    pub(in crate::features) snapshot_password_prompt: Option<SnapshotPasswordPromptState>,
    pub(in crate::features) snapshot_password_prompt_active: bool,
    pub(in crate::features) config_path_prompt_active: bool,
    pub(in crate::features) terminal_theme_is_dark: bool,
    /// Read-only palette projection from the settings owner, matching terminal paint.
    pub(in crate::features) terminal_ansi: [u32; 16],
    pub(in crate::features) terminal_background: u32,
    /// Active data directory and its bootstrap state, sourced from `AppRuntime`.
    pub(in crate::features) data_directory: SharedString,
    pub(in crate::features) data_directory_custom: bool,
    pub(in crate::features) data_directory_editable: bool,
    pub(in crate::features) data_directory_restart_pending: bool,
    pub(in crate::features) data_directory_notice: Option<SharedString>,
    pub(in crate::features) data_directory_sync_client: Option<SharedString>,
}

impl SettingsPresentation {
    pub(super) fn empty(cx: &mut Context<SettingsPanel>) -> Self {
        Self {
            summary: Arc::new(AppSettingsSummary::default()),
            workspace_layout: None,
            workspace_layout_mode: Default::default(),
            workspace_focus_active: false,
            startup_options: None,
            theme_options: nyaterm_ui::available_themes(&Default::default()).into(),
            system_appearance: Default::default(),
            effective_theme: "github-dark".into(),
            theme_diagnostics: Arc::from([]),
            theme_designer: Default::default(),
            keyword_config: Arc::new(KeywordHighlightConfig::default()),
            search_engine_presentation: SearchEnginePresentationState {
                expanded_index: None,
                icon_picker_index: None,
            },
            keyword_highlight_presentation: KeywordHighlightPresentationState {
                expanded_id: None,
                edit_id: None,
                edit_field: KeywordHighlightEditorField::Name,
            },
            keybinding_presentation: KeybindingPresentationState {
                recording: None,
                pending_binding: None,
                search_draft: String::new(),
            },
            master_password: MasterPasswordPresentation::default(),
            font_catalog: FontCatalogPresentation::empty(),
            search_engine_focus: cx.focus_handle(),
            keyword_highlight_focus: cx.focus_handle(),
            keybinding_focus: cx.focus_handle(),
            snapshot_password_prompt: None,
            snapshot_password_prompt_active: false,
            config_path_prompt_active: false,
            terminal_theme_is_dark: true,
            terminal_ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
            terminal_background: nyaterm_ui::theme_palette("github-dark").terminal_bg,
            data_directory: SharedString::default(),
            data_directory_custom: false,
            data_directory_editable: false,
            data_directory_restart_pending: false,
            data_directory_notice: None,
            data_directory_sync_client: None,
        }
    }
}

impl SettingsPresentation {
    pub(in crate::features) fn summary(&self) -> &AppSettingsSummary {
        &self.summary
    }

    pub(in crate::features) fn keyword_config(&self) -> &KeywordHighlightConfig {
        &self.keyword_config
    }

    pub(in crate::features) fn search_engine_presentation(&self) -> SearchEnginePresentationState {
        self.search_engine_presentation
    }

    pub(in crate::features) fn keybinding_presentation(&self) -> KeybindingPresentationState {
        self.keybinding_presentation.clone()
    }

    pub(in crate::features) fn master_password(&self) -> &MasterPasswordPresentation {
        &self.master_password
    }

    pub(in crate::features) fn font_catalog_state(&self) -> FontCatalogLoadState {
        self.font_catalog.state()
    }

    pub(in crate::features) fn font_availability(
        &self,
        family: &str,
        terminal: bool,
    ) -> FontAvailability {
        self.font_catalog.availability(
            family,
            if terminal {
                FontCatalogKind::Terminal
            } else {
                FontCatalogKind::Ui
            },
        )
    }

    pub(in crate::features) fn resolve_font_stack(
        &self,
        families: &[String],
        terminal: bool,
        platform_default: &str,
    ) -> Option<FontResolutionStatus> {
        self.font_catalog.resolve_stack(
            families,
            if terminal {
                FontCatalogKind::Terminal
            } else {
                FontCatalogKind::Ui
            },
            platform_default,
        )
    }

    pub(in crate::features) fn search_engine_focus(&self) -> &gpui::FocusHandle {
        &self.search_engine_focus
    }

    pub(in crate::features) fn keyword_highlight_focus(&self) -> &gpui::FocusHandle {
        &self.keyword_highlight_focus
    }

    pub(in crate::features) fn keybinding_focus(&self) -> &gpui::FocusHandle {
        &self.keybinding_focus
    }

    pub(in crate::features) fn snapshot_password_prompt_active(&self) -> bool {
        self.snapshot_password_prompt_active
    }

    pub(in crate::features) fn config_path_prompt_active(&self) -> bool {
        self.config_path_prompt_active
    }

    pub(in crate::features) fn terminal_theme_is_dark(&self) -> bool {
        self.terminal_theme_is_dark
    }

    pub(in crate::features) fn keyword_terminal_colors(
        &self,
    ) -> nyaterm_settings_gpui::sections::keyword_rules::TerminalColors {
        nyaterm_settings_gpui::sections::keyword_rules::TerminalColors {
            ansi: self.terminal_ansi,
            dark: self.terminal_theme_is_dark,
            background: self.terminal_background,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(in crate::features) struct AiSettingsPresentation {
    pub(in crate::features) action_editor: crate::features::ai::action_editor::AiActionEditorState,
    pub(in crate::features) providers: crate::features::ai::ProviderSettingsView,
    pub(in crate::features) config: Arc<AiSettings>,
    pub(in crate::features) manual_model_drafts: Arc<HashMap<String, String>>,
    pub(in crate::features) credential_draft_key_ids: Arc<HashSet<String>>,
    pub(in crate::features) header_errors:
        Arc<HashMap<(String, String), nyaterm_core::ai::provider_settings::CustomHeaderError>>,
    pub(in crate::features) agent_management: AgentManagementView,
    pub(in crate::features) agent_editor: crate::features::ai::agent_settings::AgentEditorView,
    pub(in crate::features) mcp_activity: crate::features::mcp::activity::McpActivityView,
}

impl AiSettingsPresentation {
    pub(super) fn empty(_cx: &mut Context<SettingsPanel>) -> Self {
        Self {
            action_editor: Default::default(),
            providers: Default::default(),
            config: Arc::new(AiSettings::default()),
            manual_model_drafts: Arc::new(HashMap::new()),
            credential_draft_key_ids: Arc::new(HashSet::new()),
            header_errors: Arc::new(HashMap::new()),
            agent_management: AgentManagementView::default(),
            agent_editor: Default::default(),
            mcp_activity: Default::default(),
        }
    }
}

impl AiSettingsPresentation {
    pub(in crate::features) fn settings_config(&self) -> &AiSettings {
        &self.config
    }

    pub(in crate::features) fn settings_manual_model_drafts(&self) -> &HashMap<String, String> {
        &self.manual_model_drafts
    }
}

/// Display data only. Provider credentials stay with the sync feature and
/// the input controls that own the user's edits.
#[derive(Default, PartialEq)]
pub(in crate::features) struct CloudSyncPresentation {
    pub enabled: bool,
    pub provider: String,
    pub provider_label_id: String,
    pub selection: CloudSyncSelection,
    pub causal: bool,
    pub auto_check_on_startup: bool,
    pub auto_push_on_change: bool,
    pub auto_pull_remote_changes: bool,
    pub s3_virtual_host_style: bool,
    pub github_connected: bool,
    pub gist_id: String,
    pub validation_key: Option<&'static str>,
    pub last_checked_at_ms: Option<u64>,
    pub last_synced_at_ms: Option<u64>,
    pub preview_generation: u64,
    pub v4_preview:
        Option<Rc<nyaterm_settings_gpui::sections::cloud_sync_preview::SyncPreviewView>>,
    pub status: String,
    pub job_running: bool,
    pub live_state: CloudSyncLiveState,
    pub conflict: Option<Arc<CloudSyncConflictState>>,
    pub github_auth: GithubGistAuthState,
    pub compatibility_repair_candidates:
        Option<Vec<nyaterm_core::cloud_sync::CompatibilityPointerCandidate>>,
}

impl CloudSyncPresentation {
    pub(in crate::features) fn for_tab(
        sync: &crate::features::sync::CloudSyncFeatureState,
        tab: SettingsTab,
        form_enabled: bool,
    ) -> Self {
        let settings = sync.settings();
        if tab != SettingsTab::SyncBackup {
            return Self {
                enabled: tab == SettingsTab::Security && settings.enabled,
                ..Default::default()
            };
        }
        Self {
            enabled: settings.enabled,
            provider: settings.provider.clone(),
            provider_label_id: crate::features::formatting::configured_cloud_sync_provider(
                settings,
            ),
            selection: settings.selection.clone(),
            causal: crate::features::sync::uses_causal_sync(settings),
            auto_check_on_startup: settings.auto_check_on_startup,
            auto_push_on_change: settings.auto_push_on_change,
            auto_pull_remote_changes: settings.auto_pull_remote_changes,
            s3_virtual_host_style: settings.s3.virtual_host_style,
            github_connected: !sync.secret_draft().github_token.is_empty()
                || settings
                    .github_gist
                    .access_token
                    .as_deref()
                    .is_some_and(|token| !token.trim().is_empty()),
            gist_id: settings.github_gist.gist_id.clone(),
            validation_key: sync.pending_validation_key(),
            last_checked_at_ms: sync.state().last_checked_at_ms,
            last_synced_at_ms: sync.state().last_synced_at_ms,
            preview_generation: sync.preview_generation(),
            v4_preview: sync
                .v4_summary()
                .map(super::SettingsPanel::preview_view)
                .map(Rc::new),
            status: sync.status().to_string(),
            job_running: sync.job_running(),
            live_state: sync.display_state(form_enabled),
            conflict: sync.conflict().cloned(),
            github_auth: sync.github_auth().clone(),
            compatibility_repair_candidates: sync
                .compatibility_repair_candidates()
                .map(<[_]>::to_vec),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(in crate::features) struct TransferSettingsPresentation {
    pub(in crate::features) duplicate_policy:
        nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy,
}

impl TransferSettingsPresentation {
    pub(in crate::features) fn duplicate_policy(
        &self,
    ) -> nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy {
        self.duplicate_policy
    }
}
