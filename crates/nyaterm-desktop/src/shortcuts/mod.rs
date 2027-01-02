//! Install workspace shortcuts and adapt them to native browser accelerators.
mod browser_accelerators;
mod gpui_keymap;

pub(crate) use browser_accelerators::{browser_accelerators, resolve_accelerator};
pub(crate) use gpui_keymap::{init, keymap_revision, rebuild_keymap, resolve_shortcut_invocation};
pub(crate) use nyaterm_workspace_gpui::shortcuts::{
    BrowserFillCredentials, CloseTab, CommandShortcutRegistry, CommandShortcutTarget,
    CopySelectedConnections, DownloadFiles, DuplicateSession, DuplicateSessionWithCommand,
    FILE_EXPLORER_KEY_CONTEXT, FocusTerminalCommandNotes, LockScreen, ManageSyncGroups,
    MultiplexSsh, MultiplexSshWithCommand, NewLocalTerminal, NewSession, NextTab,
    NextTerminalGroup, OpenAssets, OpenChat, OpenLayoutMenu, OpenMonitoring, OpenNewSessionMenu,
    OpenSettings, PreviousTab, PreviousTerminalGroup, QuickSwitch, RDP_FULLSCREEN_KEY_CONTEXT,
    RenameFile, ResetZoom, ResolvedKeymap, SCREEN_LOCKED_KEY_CONTEXT, SHORTCUT_CATEGORIES,
    SHORTCUT_REGISTRY, SetCompactLayout, SetModernLayout, SetStandardLayout, ShortcutBinding,
    ShortcutCategory, ShortcutDefinition, ShortcutDiagnosticKind, ShortcutId, ShortcutInvocation,
    ShortcutNativeStatus, ShowAllCommands, ShowCommandSuggestions, SwitchToTab, TemporarySshLink,
    TerminalClear, TerminalClearAll, TerminalCommandNext, TerminalCommandPrevious,
    TerminalCommandSelect, TerminalCopy, TerminalCopyOrInterrupt, TerminalFind, TerminalLocalMode,
    TerminalPaste, TerminalPasteSelected, TerminalSelectAll, ToggleLeftSidebar,
    ToggleNativeFullscreen, TogglePaneFocus, ToggleRdpFullscreen, ToggleRecording,
    ToggleRightSidebar, ToggleWorkspaceFocus, UploadFile, WORKSPACE_KEY_CONTEXT, ZoomIn, ZoomOut,
    append_shortcut_binding, compact_indexed_hotkey_keystrokes_for_display, conflicting_shortcut,
    format_hotkey_for_display, format_label_with_shortcut, hotkey_keystrokes_for_display,
    keystroke_to_hotkey_string, reset_known_overrides, shortcut_keys_for,
    validate_command_shortcut,
};
