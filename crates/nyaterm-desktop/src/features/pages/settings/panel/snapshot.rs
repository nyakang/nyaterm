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
use crate::models::CloudSyncSecretDraft;
use crate::models::GithubGistAuthState;
use crate::models::KeywordHighlightEditorField;
use crate::models::SettingsTab;
use crate::models::SnapshotPasswordPromptState;
use crate::theme::ThemePalette;
use gpui::Context;
use gpui::Entity;
use gpui::SharedString;
use nyaterm_core::AiSettings;
use nyaterm_core::AppSettingsSummary;
use nyaterm_core::CloudSyncHistoryEntry;
use nyaterm_core::CloudSyncSettings;
use nyaterm_core::CloudSyncState;
use nyaterm_core::KeywordHighlightConfig;
use nyaterm_ui::NyaNumberInputState;
use nyaterm_ui::NyaSelectOption;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use super::SettingsPanel;

/// Background colours are resolved by the app because the panel is cached: it
/// only repaints when a new snapshot arrives, so wallpaper, window material, and
/// content opacity must travel inside the snapshot to reach it.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::features) struct SettingsChrome {
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub palette: ThemePalette,
    /// The page's single tinted layer, honouring content opacity.
    pub surface: gpui::Rgba,
    pub transparent_bg: gpui::Rgba,
    pub transparent_surface: gpui::Rgba,
    pub transparent_section_header: gpui::Rgba,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum SettingsSectionPresentation {
    General,
    Appearance,
    Interaction,
    Keybindings,
    TerminalGeneral,
    RemoteMonitoring,
    Search,
    Translation,
    AiGeneral,
    AiModels,
    AiRules,
    AiAgents,
    Transfer,
    Security,
    SyncBackup,
}

#[derive(Clone)]
pub(in crate::features) struct SettingsSnapshot {
    pub chrome: SettingsChrome,
    pub active_tab: SettingsTab,
    pub settings: SettingsPresentation,
    pub ai: AiSettingsPresentation,
    pub cloud_sync: CloudSyncPresentation,
    pub translation: TranslationSettingsView,
    pub transfer: TransferSettingsPresentation,
    pub text_inputs: HashMap<SharedString, Entity<nyaterm_ui::NyaInputState>>,
    pub number_inputs: HashMap<SharedString, Entity<NyaNumberInputState>>,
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
            | SettingsTab::Search
            | SettingsTab::Security => self.settings == other.settings,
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
    pub(in crate::features) startup_options: Arc<[NyaSelectOption]>,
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
            startup_options: Arc::from([]),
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
            data_directory: SharedString::default(),
            data_directory_custom: false,
            data_directory_editable: false,
            data_directory_restart_pending: false,
            data_directory_notice: None,
            data_directory_sync_client: None,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::features) struct MasterPasswordPresentation {
    pub enabled: bool,
    pub draft: nyaterm_core::SecretString,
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

    pub(in crate::features) fn keyword_highlight_presentation(
        &self,
    ) -> KeywordHighlightPresentationState {
        self.keyword_highlight_presentation.clone()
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

    pub(in crate::features) fn builtin_keyword_swatch(&self, id: &str) -> String {
        nyaterm_core::keyword_highlight_presets::builtin_keyword_rule_swatch_ansi(
            id,
            self.terminal_ansi,
            self.terminal_theme_is_dark,
        )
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
    pub(in crate::features) background_tasks: crate::features::mcp::tasks::BackgroundTasksView,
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
            background_tasks: Default::default(),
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

#[derive(Clone, PartialEq)]
pub(in crate::features) struct CloudSyncPresentation {
    pub(in crate::features) v4_preview: Option<crate::features::sync::V4PreviewSummary>,
    pub(in crate::features) settings: Arc<CloudSyncSettings>,
    pub(in crate::features) state: CloudSyncState,
    pub(in crate::features) history: Vec<CloudSyncHistoryEntry>,
    pub(in crate::features) pending_settings: CloudSyncSettings,
    pub(in crate::features) secret_draft: CloudSyncSecretDraft,
    pub(in crate::features) status: String,
    pub(in crate::features) job_running: bool,
    pub(in crate::features) live_state: CloudSyncLiveState,
    pub(in crate::features) conflict: Option<CloudSyncConflictState>,
    pub(in crate::features) github_auth: GithubGistAuthState,
    pub(in crate::features) compatibility_repair_candidates:
        Option<Vec<nyaterm_core::cloud_sync::CompatibilityPointerCandidate>>,
}

impl Default for CloudSyncPresentation {
    fn default() -> Self {
        Self {
            v4_preview: None,
            settings: Arc::new(CloudSyncSettings::default()),
            state: CloudSyncState::default(),
            history: Vec::new(),
            pending_settings: CloudSyncSettings::default(),
            secret_draft: CloudSyncSecretDraft::default(),
            status: String::new(),
            job_running: false,
            live_state: CloudSyncLiveState::Idle,
            conflict: None,
            github_auth: GithubGistAuthState::default(),
            compatibility_repair_candidates: None,
        }
    }
}

impl CloudSyncPresentation {
    pub(in crate::features) fn settings(&self) -> &CloudSyncSettings {
        &self.settings
    }

    pub(in crate::features) fn state(&self) -> &CloudSyncState {
        &self.state
    }

    pub(in crate::features) fn history(&self) -> &[CloudSyncHistoryEntry] {
        &self.history
    }

    pub(in crate::features) fn pending_settings(&self) -> CloudSyncSettings {
        self.pending_settings.clone()
    }

    pub(in crate::features) fn secret_draft(&self) -> &CloudSyncSecretDraft {
        &self.secret_draft
    }

    pub(in crate::features) fn status(&self) -> &str {
        &self.status
    }

    pub(in crate::features) fn job_running(&self) -> bool {
        self.job_running
    }

    pub(in crate::features) fn live_state(&self) -> CloudSyncLiveState {
        self.live_state
    }

    pub(in crate::features) fn conflict(&self) -> Option<&CloudSyncConflictState> {
        self.conflict.as_ref()
    }

    pub(in crate::features) fn github_auth(&self) -> &GithubGistAuthState {
        &self.github_auth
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
