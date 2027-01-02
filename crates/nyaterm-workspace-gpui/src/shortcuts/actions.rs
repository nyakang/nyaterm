//! Semantic GPUI actions dispatched by the resolved NyaTerm keymap.

use gpui::actions;

actions!(
    nyaterm_shortcuts,
    [
        TerminalCopy,
        TerminalCopyOrInterrupt,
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
        LockScreen
    ]
);

#[derive(Clone, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = nyaterm_shortcuts, no_json)]
pub struct SwitchToTab {
    pub index: usize,
}
