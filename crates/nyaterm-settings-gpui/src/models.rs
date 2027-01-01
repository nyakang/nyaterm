use gpui::{AnyElement, Rgba};
use nyaterm_ui::{NyaSelectOption, ThemePalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsTab {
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

impl SettingsTab {
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::General | Self::TerminalGeneral => "settings.general",
            Self::Appearance => "settings.appearance",
            Self::Interaction => "settings.interaction",
            Self::Keybindings => "settings.keybindings",
            Self::RemoteMonitoring => "settings.remoteMonitoring",
            Self::Search => "settings.search",
            Self::Translation => "settings.translation",
            Self::AiGeneral => "ai.general",
            Self::AiModels => "ai.models",
            Self::AiRules => "ai.rules",
            Self::AiAgents => "ai.localAgents",
            Self::Transfer => "settings.groupTransfer",
            Self::Security => "settings.groupSecurity",
            Self::SyncBackup => "settings.groupSyncBackup",
        }
    }

    pub fn icon_path(self) -> &'static str {
        match self {
            Self::General => "icons/settings/settings.svg",
            Self::Appearance => "icons/settings/palette.svg",
            Self::Interaction => "icons/settings/mouse.svg",
            Self::Keybindings => "icons/settings/keyboard.svg",
            Self::TerminalGeneral => "icons/settings/settings.svg",
            Self::RemoteMonitoring => "icons/resources.svg",
            Self::Search => "icons/settings/search.svg",
            Self::Translation => "icons/settings/translate.svg",
            Self::AiGeneral => "icons/settings/settings.svg",
            Self::AiModels => "icons/settings/model.svg",
            Self::AiRules => "icons/settings/rules.svg",
            Self::AiAgents => "icons/settings/agent.svg",
            Self::Transfer => "icons/settings/transfer.svg",
            Self::Security => "icons/settings/security.svg",
            Self::SyncBackup => "icons/settings/backup.svg",
        }
    }

    pub fn expandable_group_id(self) -> Option<&'static str> {
        match self {
            Self::General | Self::Appearance | Self::Interaction | Self::Keybindings => {
                Some("workspace")
            }
            Self::TerminalGeneral | Self::RemoteMonitoring | Self::Search | Self::Translation => {
                Some("terminal_session")
            }
            Self::AiGeneral | Self::AiModels | Self::AiRules | Self::AiAgents => Some("ai_group"),
            Self::Transfer | Self::Security | Self::SyncBackup => None,
        }
    }
}

/// Background colours resolved by the host application because the panel is cached:
/// it only repaints when a new snapshot arrives, so wallpaper, window material, and
/// content opacity travel inside the snapshot to reach it.
#[derive(Clone, Copy, PartialEq)]
pub struct SettingsChrome {
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub palette: ThemePalette,
    /// The page's single tinted layer, honouring content opacity.
    pub surface: Rgba,
    pub transparent_bg: Rgba,
    pub transparent_surface: Rgba,
    pub transparent_section_header: Rgba,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsSectionPresentation {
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

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MasterPasswordPresentation {
    pub enabled: bool,
    pub draft: nyaterm_core::SecretString,
}

/// Stable identities for the selects built by settings sections. The host
/// binds the field once and uses the string only for widget identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSelect {
    HostKeyPolicy,
    RecordingMode,
    RecordingRotation,
    RecordingExistingFile,
    TransferDuplicates,
    TransferEditor,
    InternalEditorDisplay,
    KeepAlive,
    X11Mode,
    WrapMode,
    Encoding,
}

impl SettingsSelect {
    pub fn id(self) -> &'static str {
        match self {
            Self::HostKeyPolicy => "settings.security.host-key-policy",
            Self::RecordingMode => "settings.recording.default-mode",
            Self::RecordingRotation => "settings.recording.rotation",
            Self::RecordingExistingFile => "settings.recording.existing-file",
            Self::TransferDuplicates => "settings.transfer.duplicate-strategy",
            Self::TransferEditor => "settings.transfer.editor-type",
            Self::InternalEditorDisplay => "settings.transfer.internal-editor-display",
            Self::KeepAlive => "settings.terminal.keep-alive-mode",
            Self::X11Mode => "settings.terminal.x11-mode",
            Self::WrapMode => "settings.terminal.wrap-mode",
            Self::Encoding => "settings.interaction.default-encoding",
        }
    }
}

/// Host adapter supplying caller-owned GPUI input entities, selects, and search-anchor wrappers
/// to pure settings section views without exposing `NyaTermApp` or `SettingsPanel`.
pub trait SettingsControlHost {
    fn text_input_box(&mut self, id: &str, multiline: bool) -> AnyElement;
    fn number_input_box(&mut self, id: &str) -> AnyElement;
    fn form_select_control(
        &mut self,
        field: SettingsSelect,
        options: Vec<NyaSelectOption>,
        selected: &str,
        disabled: bool,
    ) -> AnyElement;
    fn wrap_search_item(&self, key: &'static str, content: AnyElement) -> AnyElement;
}
