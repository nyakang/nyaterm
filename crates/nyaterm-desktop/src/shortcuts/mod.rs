//! Typed shortcut registry, binding grammar, resolution and GPUI installation.
mod actions;
mod binding;
mod browser_accelerators;
mod gpui_keymap;
mod registry;
mod resolution;

pub(crate) use actions::{
    BrowserFillCredentials, CloseTab, CopySelectedConnections, DownloadFiles, DuplicateSession,
    DuplicateSessionWithCommand, FocusTerminalCommandNotes, LockScreen, ManageSyncGroups,
    MultiplexSsh, MultiplexSshWithCommand, NewLocalTerminal, NewSession, NextTab,
    NextTerminalGroup, OpenAssets, OpenChat, OpenLayoutMenu, OpenMonitoring, OpenNewSessionMenu,
    OpenSettings, PreviousTab, PreviousTerminalGroup, QuickSwitch, RenameFile, ResetZoom,
    SetCompactLayout, SetStandardLayout, ShowAllCommands, ShowCommandSuggestions, SwitchToTab,
    TemporarySshLink, TerminalClear, TerminalClearAll, TerminalCommandNext,
    TerminalCommandPrevious, TerminalCommandSelect, TerminalCopy, TerminalCopyOrInterrupt,
    TerminalFind, TerminalLocalMode, TerminalPaste, TerminalPasteSelected, TerminalSelectAll,
    ToggleLeftSidebar, ToggleNativeFullscreen, TogglePaneFocus, ToggleRdpFullscreen,
    ToggleRecording, ToggleRightSidebar, ToggleWorkspaceFocus, UploadFile, ZoomIn, ZoomOut,
};
pub(crate) use binding::{
    ShortcutBinding, compact_indexed_hotkey_keystrokes_for_display, format_hotkey_for_display,
    format_label_with_shortcut, hotkey_keystrokes_for_display, keystroke_to_hotkey_string,
};
pub(crate) use browser_accelerators::{browser_accelerators, resolve_accelerator};
pub(crate) use gpui_keymap::{init, keymap_revision, rebuild_keymap, resolve_shortcut_invocation};
pub(crate) use registry::{
    FILE_EXPLORER_KEY_CONTEXT, RDP_FULLSCREEN_KEY_CONTEXT, SCREEN_LOCKED_KEY_CONTEXT,
    SHORTCUT_CATEGORIES, SHORTCUT_REGISTRY, ShortcutCategory, ShortcutDefinition, ShortcutId,
    ShortcutNativeStatus, WORKSPACE_KEY_CONTEXT,
};
pub(crate) use resolution::{
    CommandShortcutRegistry, CommandShortcutTarget, ResolvedKeymap, ShortcutDiagnosticKind,
    ShortcutInvocation, append_shortcut_binding, conflicting_shortcut, reset_known_overrides,
    shortcut_keys_for, validate_command_shortcut,
};

#[cfg(test)]
mod tests;
