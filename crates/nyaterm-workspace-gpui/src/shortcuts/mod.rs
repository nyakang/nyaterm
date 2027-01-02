//! Workspace key grammar, scoped resolution and GPUI binding construction.
//! The application installs the keymap and routes invocations to live targets.
mod actions;
mod binding;
mod gpui_keymap;
mod registry;
mod resolution;

pub use actions::{
    BrowserFillCredentials, CloseTab, CopySelectedConnections, DownloadFiles, DuplicateSession,
    DuplicateSessionWithCommand, FocusTerminalCommandNotes, LockScreen, ManageSyncGroups,
    MultiplexSsh, MultiplexSshWithCommand, NewLocalTerminal, NewSession, NextTab,
    NextTerminalGroup, OpenAssets, OpenChat, OpenLayoutMenu, OpenMonitoring, OpenNewSessionMenu,
    OpenSettings, PreviousTab, PreviousTerminalGroup, QuickSwitch, RenameFile, ResetZoom,
    SetCompactLayout, SetModernLayout, SetStandardLayout, ShowAllCommands, ShowCommandSuggestions,
    SwitchToTab, TemporarySshLink, TerminalClear, TerminalClearAll, TerminalCommandNext,
    TerminalCommandPrevious, TerminalCommandSelect, TerminalCopy, TerminalCopyOrInterrupt,
    TerminalFind, TerminalLocalMode, TerminalPaste, TerminalPasteSelected, TerminalSelectAll,
    ToggleLeftSidebar, ToggleNativeFullscreen, TogglePaneFocus, ToggleRdpFullscreen,
    ToggleRecording, ToggleRightSidebar, ToggleWorkspaceFocus, UploadFile, ZoomIn, ZoomOut,
};
pub use binding::{
    ShortcutBinding, compact_indexed_hotkey_keystrokes_for_display, format_hotkey_for_display,
    format_label_with_shortcut, hotkey_keystrokes_for_display, keystroke_to_hotkey_string,
};
pub use gpui_keymap::gpui_bindings;
pub use registry::{
    FILE_EXPLORER_KEY_CONTEXT, RDP_FULLSCREEN_KEY_CONTEXT, SCREEN_LOCKED_KEY_CONTEXT,
    SHORTCUT_CATEGORIES, SHORTCUT_REGISTRY, ShortcutCategory, ShortcutDefinition, ShortcutId,
    ShortcutNativeStatus, WORKSPACE_KEY_CONTEXT,
};
pub use resolution::resolve_invocation;
pub use resolution::{
    CommandShortcutRegistry, CommandShortcutTarget, ResolvedKeymap, ShortcutDiagnosticKind,
    ShortcutInvocation, append_shortcut_binding, conflicting_shortcut, reset_known_overrides,
    shortcut_keys_for, validate_command_shortcut,
};

#[cfg(test)]
mod tests;
