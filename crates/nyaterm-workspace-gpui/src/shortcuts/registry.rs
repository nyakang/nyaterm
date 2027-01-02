use super::binding::{ShortcutBinding, ShortcutChord};
pub const WORKSPACE_KEY_CONTEXT: &str = "NyaWorkspace";
pub const RDP_FULLSCREEN_KEY_CONTEXT: &str = "NyaRdpFullscreen";
pub const FILE_EXPLORER_KEY_CONTEXT: &str = "FileExplorer";
pub(super) use nyaterm_ui::key_context::SAVED_CONNECTIONS_KEY_CONTEXT;
pub(super) use nyaterm_ui::overlay::MODAL_KEY_CONTEXT;
pub const SCREEN_LOCKED_KEY_CONTEXT: &str = "ScreenLocked";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutId {
    TerminalCopy,
    TerminalPaste,
    TerminalPasteSelected,
    TerminalFind,
    TerminalClear,
    TerminalClearAll,
    TerminalCommandPrevious,
    TerminalCommandNext,
    TerminalCommandSelect,
    FocusTerminalCommandNotes,
    ToggleTerminalCommandNotesPanel,
    TerminalSelectAll,
    TerminalLocalMode,
    ManageSyncGroups,
    ShowCommandSuggestions,
    ToggleRecording,
    NewSession,
    OpenNewSessionMenu,
    TemporarySshLink,
    QuickSwitch,
    NewLocalTerminal,
    CloseTab,
    NextTab,
    PreviousTab,
    NextTerminalGroup,
    PreviousTerminalGroup,
    SwitchToTab,
    DuplicateSession,
    MultiplexSsh,
    DuplicateSessionWithCommand,
    MultiplexSshWithCommand,
    ToggleLeftSidebar,
    ToggleRightSidebar,
    TogglePaneFocus,
    ToggleWorkspaceFocus,
    SetStandardLayout,
    SetCompactLayout,
    SetModernLayout,
    OpenLayoutMenu,
    ToggleNativeFullscreen,
    ToggleRdpFullscreen,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    OpenAssets,
    OpenMonitoring,
    OpenSettings,
    OpenChat,
    ShowAllCommands,
    RenameFile,
    UploadFile,
    DownloadFiles,
    CopySelectedConnections,
    BrowserFillCredentials,
    LockScreen,
}

impl ShortcutId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TerminalCopy => "terminal.copy",
            Self::TerminalPaste => "terminal.paste",
            Self::TerminalPasteSelected => "terminal.pasteSelected",
            Self::TerminalFind => "terminal.find",
            Self::TerminalClear => "terminal.clear",
            Self::TerminalClearAll => "terminal.clearAll",
            Self::TerminalCommandPrevious => "terminal.commandNav.prev",
            Self::TerminalCommandNext => "terminal.commandNav.next",
            Self::TerminalCommandSelect => "terminal.commandNav.select",
            Self::FocusTerminalCommandNotes => "terminal.commandNotes.focus",
            Self::ToggleTerminalCommandNotesPanel => "terminal.commandNotes.panel",
            Self::TerminalSelectAll => "terminal.selectAll",
            Self::TerminalLocalMode => "terminal.localMode",
            Self::ManageSyncGroups => "terminal.manageSyncGroups",
            Self::ShowCommandSuggestions => "terminal.showCommandSuggestions",
            Self::ToggleRecording => "terminal.recording.toggle",
            Self::NewSession => "tab.newSession",
            Self::OpenNewSessionMenu => "tab.openNewSessionMenu",
            Self::TemporarySshLink => "tab.temporarySshLink",
            Self::QuickSwitch => "tab.quickSwitch",
            Self::NewLocalTerminal => "tab.newLocalTerminal",
            Self::CloseTab => "tab.close",
            Self::NextTab => "tab.next",
            Self::PreviousTab => "tab.prev",
            Self::NextTerminalGroup => "workspace.nextGroup",
            Self::PreviousTerminalGroup => "workspace.previousGroup",
            Self::SwitchToTab => "tab.switchTo",
            Self::DuplicateSession => "tab.duplicateSession",
            Self::MultiplexSsh => "tab.multiplexSsh",
            Self::DuplicateSessionWithCommand => "tab.duplicateSessionWithCommand",
            Self::MultiplexSshWithCommand => "tab.multiplexSshWithCommand",
            Self::ToggleLeftSidebar => "view.toggleLeftSidebar",
            Self::ToggleRightSidebar => "view.toggleRightSidebar",
            Self::TogglePaneFocus => "view.togglePaneFocus",
            Self::ToggleWorkspaceFocus => "view.toggleWorkspaceFocus",
            Self::SetStandardLayout => "view.layoutStandard",
            Self::SetCompactLayout => "view.layoutCompact",
            Self::SetModernLayout => "view.layoutModern",
            Self::OpenLayoutMenu => "view.openLayoutMenu",
            Self::ToggleNativeFullscreen => "view.toggleNativeFullscreen",
            Self::ToggleRdpFullscreen => "view.toggleRdpFullscreen",
            Self::ZoomIn => "view.zoomIn",
            Self::ZoomOut => "view.zoomOut",
            Self::ResetZoom => "view.resetZoom",
            Self::OpenAssets => "view.openAssets",
            Self::OpenMonitoring => "view.openMonitoring",
            Self::OpenSettings => "view.openSettings",
            Self::OpenChat => "view.openChat",
            Self::ShowAllCommands => "view.showAllCommands",
            Self::RenameFile => "fileExplorer.rename",
            Self::UploadFile => "fileExplorer.upload",
            Self::DownloadFiles => "fileExplorer.downloadSelected",
            Self::CopySelectedConnections => "savedConnections.copySelected",
            Self::BrowserFillCredentials => "browser.fillCredentials",
            Self::LockScreen => "special.lockScreen",
        }
    }

    pub fn definition(self) -> &'static ShortcutDefinition {
        SHORTCUT_REGISTRY
            .iter()
            .find(|item| item.id == self)
            .expect("shortcut ID must have a definition")
    }

    pub fn parse(value: &str) -> Option<Self> {
        SHORTCUT_REGISTRY
            .iter()
            .find(|definition| definition.id.as_str() == value)
            .map(|definition| definition.id)
    }
}

/// Stable semantic action identity stored by every registry definition.
pub type ShortcutSemanticAction = ShortcutId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutCategory {
    Terminal,
    Tab,
    View,
    FileExplorer,
    SavedConnections,
    Special,
}

impl ShortcutCategory {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Terminal => "settings.shortcutCategories.terminal",
            Self::Tab => "settings.shortcutCategories.tab",
            Self::View => "settings.shortcutCategories.view",
            Self::FileExplorer => "settings.shortcutCategories.fileExplorer",
            Self::SavedConnections => "settings.shortcutCategories.savedConnections",
            Self::Special => "settings.shortcutCategories.special",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutNativeStatus {
    Supported,
    Partial,
    Contextual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)] // Reserved scopes are part of the shortcut compatibility model.
pub enum ShortcutScope {
    Global,
    Workspace,
    Terminal,
    TextInput,
    FileExplorer,
    SavedConnections,
    Modal,
}

impl ShortcutScope {
    pub(super) fn context(self) -> Option<&'static str> {
        match self {
            Self::Global => None,
            Self::Workspace => Some("NyaWorkspace && !Dialog && !NyaModal && !ScreenLocked"),
            Self::Terminal => Some("Terminal && !Input && !Dialog && !NyaModal && !ScreenLocked"),
            Self::TextInput => Some("Input"),
            Self::FileExplorer => Some(FILE_EXPLORER_KEY_CONTEXT),
            Self::SavedConnections => Some(SAVED_CONNECTIONS_KEY_CONTEXT),
            Self::Modal => Some(MODAL_KEY_CONTEXT),
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        use ShortcutScope::*;
        match (self, other) {
            (Global, _) | (_, Global) => true,
            (Workspace, Workspace | Terminal | TextInput | FileExplorer | SavedConnections)
            | (Terminal | TextInput | FileExplorer | SavedConnections, Workspace) => true,
            _ => self == other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutKind {
    Direct,
    IndexedTab { first: u8, last: u8 },
}

#[derive(Debug, Clone, Copy)]
pub struct ShortcutDefinition {
    pub id: ShortcutId,
    pub action: ShortcutSemanticAction,
    pub category: ShortcutCategory,
    pub label_key: &'static str,
    pub scope: ShortcutScope,
    pub kind: ShortcutKind,
    non_macos_defaults: &'static str,
    macos_defaults: &'static str,
    pub native_status: ShortcutNativeStatus,
    pub note: &'static str,
}

impl ShortcutDefinition {
    pub(super) fn preserves_remote_input(&self, chord: &ShortcutChord) -> bool {
        // Alt+Enter belongs to the remote application while its surface has focus.
        // Other user-selected bindings keep their existing workspace scope.
        self.id == ShortcutId::ToggleWorkspaceFocus
            && chord.keystroke().key == "enter"
            && chord.keystroke().modifiers
                == (gpui::Modifiers {
                    alt: true,
                    ..Default::default()
                })
    }

    pub fn default_binding(&self) -> ShortcutBinding {
        self.default_binding_for(if cfg!(target_os = "macos") {
            ShortcutPlatform::MacOs
        } else if cfg!(target_os = "windows") {
            ShortcutPlatform::Windows
        } else {
            ShortcutPlatform::Linux
        })
    }

    pub fn default_binding_for(&self, platform: ShortcutPlatform) -> ShortcutBinding {
        let source = if platform == ShortcutPlatform::MacOs {
            self.macos_defaults
        } else {
            self.non_macos_defaults
        };
        if source.is_empty() {
            ShortcutBinding { chords: Vec::new() }
        } else {
            ShortcutBinding::parse(source).expect("registry defaults must be valid")
        }
    }

    pub fn default_keys(&self) -> String {
        self.default_binding().canonical()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutPlatform {
    Windows,
    Linux,
    MacOs,
}

pub const SHORTCUT_CATEGORIES: [ShortcutCategory; 6] = [
    ShortcutCategory::Terminal,
    ShortcutCategory::Tab,
    ShortcutCategory::View,
    ShortcutCategory::FileExplorer,
    ShortcutCategory::SavedConnections,
    ShortcutCategory::Special,
];

macro_rules! shortcut {
    ($id:ident, $category:ident, $label:literal, $scope:ident, $kind:expr, $ctrl:literal, $mac:literal, $status:ident, $note:literal) => {
        ShortcutDefinition {
            id: ShortcutId::$id,
            action: ShortcutId::$id,
            category: ShortcutCategory::$category,
            label_key: $label,
            scope: ShortcutScope::$scope,
            kind: $kind,
            non_macos_defaults: $ctrl,
            macos_defaults: $mac,
            native_status: ShortcutNativeStatus::$status,
            note: $note,
        }
    };
}

pub const SHORTCUT_REGISTRY: [ShortcutDefinition; 55] = [
    shortcut!(
        TerminalCopy,
        Terminal,
        "settings.shortcutLabels.copy",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+insert,ctrl+shift+c",
        "meta+shift+c",
        Supported,
        "Copies the current selection, otherwise the visible terminal text."
    ),
    shortcut!(
        TerminalPaste,
        Terminal,
        "settings.shortcutLabels.paste",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+v,shift+insert",
        "meta+shift+v,shift+insert",
        Partial,
        "Pastes clipboard text into the active terminal."
    ),
    shortcut!(
        TerminalPasteSelected,
        Terminal,
        "settings.shortcutLabels.pasteSelectedText",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+x",
        "meta+shift+x",
        Supported,
        "Pastes the current terminal selection."
    ),
    shortcut!(
        TerminalFind,
        Terminal,
        "settings.shortcutLabels.find",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+f",
        "meta+shift+f",
        Supported,
        "Opens terminal buffer search."
    ),
    shortcut!(
        TerminalClearAll,
        Terminal,
        "terminalCtx.clearAll",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+alt+shift+l",
        "meta+alt+shift+l",
        Supported,
        "Clears completed output and history while preserving input."
    ),
    shortcut!(
        TerminalCommandPrevious,
        Terminal,
        "settings.shortcutLabels.commandNavPrev",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+left",
        "meta+shift+left",
        Supported,
        "Go to the previous command."
    ),
    shortcut!(
        TerminalCommandNext,
        Terminal,
        "settings.shortcutLabels.commandNavNext",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+right",
        "meta+shift+right",
        Supported,
        "Go to the next command."
    ),
    shortcut!(
        TerminalCommandSelect,
        Terminal,
        "settings.shortcutLabels.commandNavSelect",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+/",
        "meta+shift+/",
        Supported,
        "Select and extend command blocks."
    ),
    shortcut!(
        FocusTerminalCommandNotes,
        Terminal,
        "settings.shortcutLabels.focusCommandNotes",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+alt+shift+n",
        "meta+alt+shift+n",
        Supported,
        "Focuses command notes for keyboard navigation."
    ),
    shortcut!(
        ToggleTerminalCommandNotesPanel,
        Terminal,
        "settings.shortcutLabels.toggleCommandNotesPanel",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+alt+shift+m",
        "meta+alt+shift+m",
        Supported,
        "Opens or closes the command notes panel."
    ),
    shortcut!(
        TerminalClear,
        Terminal,
        "settings.shortcutLabels.clearScreen",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+l",
        "meta+l",
        Supported,
        "Clears the active terminal screen."
    ),
    shortcut!(
        TerminalSelectAll,
        Terminal,
        "settings.shortcutLabels.selectAll",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+shift+a",
        "meta+shift+a",
        Supported,
        "Selects the visible terminal grid."
    ),
    shortcut!(
        TerminalLocalMode,
        Terminal,
        "settings.shortcutLabels.localMode",
        Terminal,
        ShortcutKind::Direct,
        "ctrl+enter",
        "meta+enter",
        Supported,
        "Toggles keyboard-driven local selection mode."
    ),
    shortcut!(
        ManageSyncGroups,
        Terminal,
        "settings.shortcutLabels.manageSyncGroups",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+g",
        "meta+shift+g",
        Supported,
        "Opens synchronized input groups."
    ),
    shortcut!(
        ShowCommandSuggestions,
        Terminal,
        "settings.shortcutLabels.showCommandSuggestions",
        Terminal,
        ShortcutKind::Direct,
        "alt+r",
        "alt+r",
        Supported,
        "Shows recent history and pinned quick commands."
    ),
    shortcut!(
        ToggleRecording,
        Terminal,
        "settings.shortcutLabels.toggleSessionRecording",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+alt+r",
        "meta+alt+r",
        Supported,
        "Starts or stops transcript recording."
    ),
    shortcut!(
        NewSession,
        Tab,
        "settings.shortcutLabels.newSession",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+t",
        "meta+shift+t",
        Supported,
        "Opens saved connections."
    ),
    shortcut!(
        OpenNewSessionMenu,
        Tab,
        "settings.shortcutLabels.openNewSessionMenu",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+o",
        "meta+shift+o",
        Supported,
        "Opens the new session menu."
    ),
    shortcut!(
        TemporarySshLink,
        Tab,
        "settings.shortcutLabels.temporarySshLink",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+alt+n",
        "meta+alt+n",
        Supported,
        "Opens a temporary connection dialog."
    ),
    shortcut!(
        QuickSwitch,
        Tab,
        "settings.shortcutLabels.quickSwitch",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+s",
        "meta+shift+s",
        Supported,
        "Opens the session switcher."
    ),
    shortcut!(
        NewLocalTerminal,
        Tab,
        "settings.shortcutLabels.newLocalTerminal",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+backquote",
        "meta+backquote",
        Supported,
        "Starts a local PTY session."
    ),
    shortcut!(
        CloseTab,
        Tab,
        "settings.shortcutLabels.closeTab",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+w",
        "meta+w,meta+shift+w",
        Supported,
        "Closes the active session."
    ),
    shortcut!(
        NextTab,
        Tab,
        "settings.shortcutLabels.nextTab",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+tab",
        "meta+tab",
        Supported,
        "Cycles forward through sessions."
    ),
    shortcut!(
        PreviousTab,
        Tab,
        "settings.shortcutLabels.prevTab",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+tab",
        "meta+shift+tab",
        Supported,
        "Cycles backward through sessions."
    ),
    shortcut!(
        NextTerminalGroup,
        Tab,
        "settings.shortcutLabels.nextTerminalGroup",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Focuses the next terminal group."
    ),
    shortcut!(
        PreviousTerminalGroup,
        Tab,
        "settings.shortcutLabels.previousTerminalGroup",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Focuses the previous terminal group."
    ),
    shortcut!(
        SwitchToTab,
        Tab,
        "settings.shortcutLabels.switchTab",
        Workspace,
        ShortcutKind::IndexedTab { first: 1, last: 9 },
        "ctrl+1",
        "meta+1",
        Supported,
        "Switches to tabs 1-8, or the last tab with 9."
    ),
    shortcut!(
        DuplicateSession,
        Tab,
        "settings.shortcutLabels.duplicateSession",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+d",
        "meta+shift+d",
        Supported,
        "Duplicates the active session."
    ),
    shortcut!(
        MultiplexSsh,
        Tab,
        "settings.shortcutLabels.multiplexSsh",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+m",
        "meta+shift+m",
        Supported,
        "Creates a multiplexed SSH session."
    ),
    shortcut!(
        DuplicateSessionWithCommand,
        Tab,
        "settings.shortcutLabels.duplicateSessionWithCommand",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+alt+d",
        "meta+alt+d",
        Supported,
        "Opens the duplicate-and-run dialog."
    ),
    shortcut!(
        MultiplexSshWithCommand,
        Tab,
        "settings.shortcutLabels.multiplexSshWithCommand",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+alt+m",
        "meta+alt+m",
        Supported,
        "Opens the multiplex-and-run dialog."
    ),
    shortcut!(
        ToggleLeftSidebar,
        View,
        "settings.shortcutLabels.toggleLeftSidebar",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+e",
        "meta+shift+e",
        Supported,
        "Toggles the Explorer panel."
    ),
    shortcut!(
        ToggleRightSidebar,
        View,
        "settings.shortcutLabels.toggleRightSidebar",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+b",
        "meta+shift+b",
        Supported,
        "Toggles the Inspector panel."
    ),
    shortcut!(
        TogglePaneFocus,
        View,
        "settings.shortcutLabels.togglePaneFocus",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+enter",
        "meta+shift+enter",
        Supported,
        "Focuses the active pane."
    ),
    shortcut!(
        ToggleWorkspaceFocus,
        View,
        "settings.shortcutLabels.toggleWorkspaceFocus",
        Workspace,
        ShortcutKind::Direct,
        "alt+enter",
        "alt+enter",
        Supported,
        "Temporarily hides auxiliary workspace chrome while preserving the current layout."
    ),
    shortcut!(
        SetStandardLayout,
        View,
        "settings.shortcutLabels.layoutStandard",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Selects the standard workspace layout for the current window."
    ),
    shortcut!(
        SetCompactLayout,
        View,
        "settings.shortcutLabels.layoutCompact",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Selects the compact workspace layout for the current window."
    ),
    shortcut!(
        SetModernLayout,
        View,
        "settings.shortcutLabels.layoutModern",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Selects the modern framed workspace layout for the current window."
    ),
    shortcut!(
        OpenLayoutMenu,
        View,
        "settings.shortcutLabels.openLayoutMenu",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Opens the workspace layout menu for the current window."
    ),
    shortcut!(
        ToggleNativeFullscreen,
        View,
        "settings.shortcutLabels.toggleNativeFullscreen",
        Workspace,
        ShortcutKind::Direct,
        "f11",
        "ctrl+meta+f",
        Supported,
        "Toggles native fullscreen."
    ),
    shortcut!(
        ToggleRdpFullscreen,
        View,
        "settings.shortcutLabels.toggleRdpFullscreen",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+alt+f11",
        "ctrl+shift+alt+f11",
        Supported,
        "Toggles RDP fullscreen."
    ),
    shortcut!(
        ZoomIn,
        View,
        "settings.shortcutLabels.zoomIn",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+equal,ctrl+shift+equal",
        "meta+equal,meta+shift+equal",
        Supported,
        "Increases terminal font size."
    ),
    shortcut!(
        ZoomOut,
        View,
        "settings.shortcutLabels.zoomOut",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+-",
        "meta+-",
        Supported,
        "Decreases terminal font size."
    ),
    shortcut!(
        ResetZoom,
        View,
        "settings.shortcutLabels.resetZoom",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+0",
        "meta+0",
        Supported,
        "Resets terminal font size."
    ),
    shortcut!(
        OpenAssets,
        View,
        "settings.shortcutLabels.openAssets",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Opens or activates the Assets tab."
    ),
    shortcut!(
        OpenMonitoring,
        View,
        "settings.shortcutLabels.openMonitoring",
        Workspace,
        ShortcutKind::Direct,
        "",
        "",
        Supported,
        "Opens or activates the Monitoring tab."
    ),
    shortcut!(
        OpenSettings,
        View,
        "settings.shortcutLabels.openSettings",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+comma",
        "meta+comma",
        Supported,
        "Opens Settings."
    ),
    shortcut!(
        OpenChat,
        View,
        "settings.shortcutLabels.openChat",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+alt+i",
        "meta+alt+i",
        Supported,
        "Shows or hides the AI panel."
    ),
    shortcut!(
        ShowAllCommands,
        View,
        "settings.shortcutLabels.showAllCommands",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+p",
        "meta+shift+p",
        Supported,
        "Shows or hides the bottom quick commands panel."
    ),
    shortcut!(
        RenameFile,
        FileExplorer,
        "settings.shortcutLabels.renameFile",
        FileExplorer,
        ShortcutKind::Direct,
        "f2",
        "f2",
        Contextual,
        "Renames the selected SFTP entry."
    ),
    shortcut!(
        UploadFile,
        FileExplorer,
        "fileExplorer.upload",
        FileExplorer,
        ShortcutKind::Direct,
        "f3",
        "f3",
        Contextual,
        "Selects local files to upload to the current remote directory."
    ),
    shortcut!(
        DownloadFiles,
        FileExplorer,
        "fileExplorer.downloadSelected",
        FileExplorer,
        ShortcutKind::Direct,
        "f4",
        "f4",
        Contextual,
        "Downloads the selected remote entries."
    ),
    shortcut!(
        CopySelectedConnections,
        SavedConnections,
        "settings.shortcutLabels.copySelectedSavedConnections",
        SavedConnections,
        ShortcutKind::Direct,
        "ctrl+alt+c",
        "meta+alt+c",
        Supported,
        "Duplicates selected saved connections without secrets."
    ),
    shortcut!(
        BrowserFillCredentials,
        View,
        "settings.shortcutLabels.browserFillCredentials",
        Workspace,
        ShortcutKind::Direct,
        // KeePassXC's global auto-type chord, so the habit carries over. Linux
        // input methods may claim it for Unicode entry; the binding is editable.
        "ctrl+shift+u",
        "meta+shift+u",
        Supported,
        "Fills the browser page's login form with the connection's credentials."
    ),
    shortcut!(
        LockScreen,
        Special,
        "settings.shortcutLabels.lockScreen",
        Workspace,
        ShortcutKind::Direct,
        "ctrl+shift+l",
        "meta+shift+l",
        Supported,
        "Locks the workspace."
    ),
];
