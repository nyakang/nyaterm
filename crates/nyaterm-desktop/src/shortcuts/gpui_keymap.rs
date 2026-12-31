use super::actions::{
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
    ToggleRecording, ToggleRightSidebar, ToggleTerminalCommandNotesPanel, ToggleWorkspaceFocus,
    UploadFile, ZoomIn, ZoomOut,
};
use super::binding::ShortcutChord;
use super::browser_accelerators::BrowserBindings;
use super::registry::{SHORTCUT_REGISTRY, ShortcutId, ShortcutKind, ShortcutScope};
use super::resolution::{ResolvedKeymap, ShortcutInvocation, resolve_invocation};
use gpui::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, KeyContext, Keystroke, Modifiers,
};
use std::collections::HashMap;

pub(crate) fn keymap_revision(cx: &App) -> u64 {
    cx.try_global::<ShortcutKeymapGlobal>()
        .map_or(0, |keymap| keymap.revision)
}

struct ShortcutKeymapGlobal {
    baseline: Vec<KeyBinding>,
    revision: u64,
    browser: BrowserBindings,
    resolved: ResolvedKeymap,
}

impl Global for ShortcutKeymapGlobal {}

pub(crate) fn init(cx: &mut App) {
    ensure_global(cx);
}

fn ensure_global(cx: &mut App) {
    if cx.has_global::<ShortcutKeymapGlobal>() {
        return;
    }
    let baseline = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(ShortcutKeymapGlobal {
        baseline,
        resolved: ResolvedKeymap::default(),
        revision: 0,
        browser: BrowserBindings::default(),
    });
}

pub(crate) fn rebuild_keymap(overrides: &HashMap<String, String>, cx: &mut App) {
    ensure_global(cx);
    let resolved = ResolvedKeymap::resolve(overrides);
    let baseline = cx.global::<ShortcutKeymapGlobal>().baseline.clone();
    let bindings = gpui_bindings(&resolved, cx);
    cx.clear_key_bindings();
    cx.bind_keys(baseline.clone());
    cx.bind_keys(bindings);
    crate::features::init_protection_key_bindings(cx);
    let revision = keymap_revision(cx).wrapping_add(1);
    let browser = BrowserBindings::new(&resolved);
    cx.set_global(ShortcutKeymapGlobal {
        baseline,
        resolved,
        browser,
        revision,
    });
    crate::app_shell::native_menu::keymap_changed(cx);
}

pub(crate) fn resolve_shortcut_invocation(
    keystroke: &Keystroke,
    context_stack: &[KeyContext],
    cx: &App,
) -> Option<ShortcutInvocation> {
    let keymap = cx.try_global::<ShortcutKeymapGlobal>()?;
    resolve_invocation(&keymap.resolved, keystroke, context_stack)
}

pub(super) fn browser_bindings(cx: &App) -> Option<&BrowserBindings> {
    cx.try_global::<ShortcutKeymapGlobal>()
        .map(|keymap| &keymap.browser)
}

pub(super) fn gpui_bindings(resolved: &ResolvedKeymap, cx: &App) -> Vec<KeyBinding> {
    // Suppress inherited UI Copy without synthesizing a key event. User bindings
    // are registered after this guard, so a declined Ctrl+C Copy action falls
    // through to the original terminal KeyDown (including repeat/IME metadata).
    let mut bindings = vec![KeyBinding::new(
        "ctrl-c",
        gpui::NoAction,
        ShortcutScope::Terminal.context(),
    )];
    for shortcut in &resolved.shortcuts {
        let definition = SHORTCUT_REGISTRY
            .iter()
            .find(|definition| definition.id == shortcut.id)
            .expect("resolved shortcut must have a definition");
        match definition.kind {
            ShortcutKind::Direct => {
                for chord in shortcut.binding.chords() {
                    bindings.push(binding_for_action(
                        definition.action,
                        chord,
                        if definition.id == ShortcutId::ToggleRdpFullscreen {
                            // The detached host owns only this workspace action. Keep its
                            // binding in the same rebuildable keymap as the main window.
                            Some("(NyaWorkspace || NyaRdpFullscreen) && !Dialog && !NyaModal && !ScreenLocked")
                        } else if definition.preserves_remote_input(chord) {
                            Some("NyaWorkspace && !RemoteDesktop && !Dialog && !NyaModal && !ScreenLocked")
                        } else {
                            definition.scope.context()
                        },
                        cx,
                    ));
                }
            }
            ShortcutKind::IndexedTab { first, last } => {
                for template in shortcut.binding.chords() {
                    for index in first..=last {
                        let chord = template.with_key(index.to_string());
                        bindings.push(dynamic_key_binding(
                            &chord.gpui_source(),
                            SwitchToTab {
                                index: usize::from(index),
                            },
                            definition.scope.context(),
                            cx,
                        ));
                    }
                }
            }
        }
    }
    bindings
}

fn dynamic_key_binding(
    source: &str,
    action: impl Action,
    context: Option<&str>,
    cx: &App,
) -> KeyBinding {
    let predicate = context.map(|context| {
        KeyBindingContextPredicate::parse(context)
            .expect("shortcut registry context must be valid")
            .into()
    });
    KeyBinding::load(source, Box::new(action), predicate, false, None, cx)
        .expect("resolved shortcut must remain a valid GPUI binding")
}

fn binding_for_action(
    id: ShortcutId,
    chord: &ShortcutChord,
    context: Option<&str>,
    cx: &App,
) -> KeyBinding {
    let source = chord.gpui_source();
    macro_rules! binding {
        ($action:ident) => {
            dynamic_key_binding(&source, $action, context, cx)
        };
    }
    match id {
        ShortcutId::TerminalCopy
            if chord.keystroke().key == "c"
                && chord.keystroke().modifiers
                    == (Modifiers {
                        control: true,
                        ..Modifiers::default()
                    }) =>
        {
            binding!(TerminalCopyOrInterrupt)
        }
        ShortcutId::TerminalCopy => binding!(TerminalCopy),
        ShortcutId::TerminalPaste => binding!(TerminalPaste),
        ShortcutId::TerminalPasteSelected => binding!(TerminalPasteSelected),
        ShortcutId::TerminalFind => binding!(TerminalFind),
        ShortcutId::TerminalClear => binding!(TerminalClear),
        ShortcutId::TerminalClearAll => binding!(TerminalClearAll),
        ShortcutId::TerminalCommandPrevious => binding!(TerminalCommandPrevious),
        ShortcutId::TerminalCommandNext => binding!(TerminalCommandNext),
        ShortcutId::TerminalCommandSelect => binding!(TerminalCommandSelect),
        ShortcutId::FocusTerminalCommandNotes => binding!(FocusTerminalCommandNotes),
        ShortcutId::ToggleTerminalCommandNotesPanel => binding!(ToggleTerminalCommandNotesPanel),
        ShortcutId::TerminalSelectAll => binding!(TerminalSelectAll),
        ShortcutId::TerminalLocalMode => binding!(TerminalLocalMode),
        ShortcutId::ManageSyncGroups => binding!(ManageSyncGroups),
        ShortcutId::ShowCommandSuggestions => binding!(ShowCommandSuggestions),
        ShortcutId::ToggleRecording => binding!(ToggleRecording),
        ShortcutId::NewSession => binding!(NewSession),
        ShortcutId::OpenNewSessionMenu => binding!(OpenNewSessionMenu),
        ShortcutId::TemporarySshLink => binding!(TemporarySshLink),
        ShortcutId::QuickSwitch => binding!(QuickSwitch),
        ShortcutId::NewLocalTerminal => binding!(NewLocalTerminal),
        ShortcutId::CloseTab => binding!(CloseTab),
        ShortcutId::NextTab => binding!(NextTab),
        ShortcutId::PreviousTab => binding!(PreviousTab),
        ShortcutId::NextTerminalGroup => binding!(NextTerminalGroup),
        ShortcutId::PreviousTerminalGroup => binding!(PreviousTerminalGroup),
        ShortcutId::SwitchToTab => unreachable!("indexed actions are expanded separately"),
        ShortcutId::DuplicateSession => binding!(DuplicateSession),
        ShortcutId::MultiplexSsh => binding!(MultiplexSsh),
        ShortcutId::DuplicateSessionWithCommand => binding!(DuplicateSessionWithCommand),
        ShortcutId::MultiplexSshWithCommand => binding!(MultiplexSshWithCommand),
        ShortcutId::ToggleLeftSidebar => binding!(ToggleLeftSidebar),
        ShortcutId::ToggleRightSidebar => binding!(ToggleRightSidebar),
        ShortcutId::TogglePaneFocus => binding!(TogglePaneFocus),
        ShortcutId::ToggleWorkspaceFocus => binding!(ToggleWorkspaceFocus),
        ShortcutId::SetStandardLayout => binding!(SetStandardLayout),
        ShortcutId::SetCompactLayout => binding!(SetCompactLayout),
        ShortcutId::OpenLayoutMenu => binding!(OpenLayoutMenu),
        ShortcutId::ToggleNativeFullscreen => binding!(ToggleNativeFullscreen),
        ShortcutId::ToggleRdpFullscreen => binding!(ToggleRdpFullscreen),
        ShortcutId::ZoomIn => binding!(ZoomIn),
        ShortcutId::ZoomOut => binding!(ZoomOut),
        ShortcutId::ResetZoom => binding!(ResetZoom),
        ShortcutId::OpenAssets => binding!(OpenAssets),
        ShortcutId::OpenMonitoring => binding!(OpenMonitoring),
        ShortcutId::OpenSettings => binding!(OpenSettings),
        ShortcutId::OpenChat => binding!(OpenChat),
        ShortcutId::ShowAllCommands => binding!(ShowAllCommands),
        ShortcutId::RenameFile => binding!(RenameFile),
        ShortcutId::UploadFile => binding!(UploadFile),
        ShortcutId::DownloadFiles => binding!(DownloadFiles),
        ShortcutId::CopySelectedConnections => binding!(CopySelectedConnections),
        ShortcutId::LockScreen => binding!(LockScreen),
        ShortcutId::BrowserFillCredentials => binding!(BrowserFillCredentials),
    }
}
