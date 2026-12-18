//! The accelerator set handed to an embedded browser while its page owns the
//! keyboard.
//!
//! A webview is a native child window: once it has focus, keystrokes never
//! reach GPUI's keymap. The helper takes only the combinations the application
//! owns and reports them back as `AcceleratorKey` events. This module turns the
//! resolved keymap into that owned set so a rebound shortcut keeps working in
//! a browser tab exactly as it does in a terminal.
//!
//! Only `Global` and `Workspace` shortcuts cross the boundary. Terminal,
//! text-input, file-explorer and saved-connection scopes belong to the surface
//! itself: their keys (copy, paste, find, select-all, reload and so on) must
//! reach the page, which is the whole reason the helper forwards a small set.

use nyaterm_browser::protocol::{Accelerator, modifier, vk_for_key_name};

use super::gpui_keymap::resolved_keymap;
use super::registry::{SHORTCUT_REGISTRY, ShortcutScope};
use super::resolution::{ResolvedKeymap, ShortcutInvocation, expanded_chords};
use gpui::{Keystroke, Modifiers};

/// Modifiers expressible in the browser protocol.
///
/// `function` cannot be represented and is left to the page. The protocol's
/// CTRL bit is the primary shortcut modifier: Ctrl on Windows/Linux, Command
/// (GPUI's `platform`) on macOS.
fn protocol_modifiers(keystroke: &Keystroke) -> Option<u32> {
    if keystroke.modifiers.function {
        return None;
    }
    let mut bits = 0;
    if keystroke.modifiers.control || (cfg!(target_os = "macos") && keystroke.modifiers.platform) {
        bits |= modifier::CTRL;
    }
    if keystroke.modifiers.shift {
        bits |= modifier::SHIFT;
    }
    if keystroke.modifiers.alt {
        bits |= modifier::ALT;
    }
    Some(bits)
}

/// Builds the application-owned accelerator set from `resolved`.
///
/// Called both when a helper reports `ACCELERATOR_POLICY` and after a keymap
/// rebuild, so the helper always sees the user's current bindings. Duplicate
/// entries are harmless on the wire (the helper matches "any") but deduplicated
/// here to keep the frame small.
fn accelerators_from(resolved: &ResolvedKeymap) -> Vec<Accelerator> {
    let mut keys: Vec<Accelerator> = Vec::new();
    for shortcut in &resolved.shortcuts {
        let Some(definition) = SHORTCUT_REGISTRY
            .iter()
            .find(|definition| definition.id == shortcut.id)
        else {
            continue;
        };
        if !matches!(
            definition.scope,
            ShortcutScope::Global | ShortcutScope::Workspace
        ) {
            continue;
        }
        // IndexedTab bindings are templates over digits; expanded_chords turns
        // them into concrete keys, so one loop covers every kind.
        for chord in expanded_chords(definition, &shortcut.binding) {
            let keystroke = chord.keystroke();
            let Some(modifiers) = protocol_modifiers(keystroke) else {
                continue;
            };
            if modifiers == 0 {
                continue;
            }
            let Some(key) = vk_for_key_name(&keystroke.key) else {
                continue;
            };
            let accelerator = Accelerator { key, modifiers };
            if !keys.contains(&accelerator) {
                keys.push(accelerator);
            }
        }
    }
    keys
}

/// The accelerator set for the keymap currently installed in `cx`.
///
/// Returns an empty vector before the keymap is initialised. The keymap is
/// installed before a browser tab can be opened, so that state is not expected
/// while a helper is running.
pub(crate) fn browser_accelerators(cx: &gpui::App) -> Vec<Accelerator> {
    resolved_keymap(cx)
        .map(accelerators_from)
        .unwrap_or_default()
}

/// Reconstructs the keymap binding for a shortcut the helper took from the page.
///
/// The helper reports a virtual key and modifier bits; this rebuilds the GPUI
/// keystroke and resolves it against the workspace context, so the same action
/// runs as if the key had been pressed in a terminal. Returns `None` if the
/// combination is no longer bound after a keymap change.
pub(crate) fn resolve_accelerator(
    key: u32,
    modifiers: u32,
    cx: &gpui::App,
) -> Option<ShortcutInvocation> {
    // A missing keymap means nothing was bound, so no accelerator can resolve.
    if resolved_keymap(cx).is_none() {
        return None;
    }
    let keystroke = Keystroke {
        key: key_name_for_vk(key)?.to_string(),
        key_char: None,
        modifiers: Modifiers {
            control: !cfg!(target_os = "macos") && modifiers & modifier::CTRL != 0,
            platform: cfg!(target_os = "macos") && modifiers & modifier::CTRL != 0,
            shift: modifiers & modifier::SHIFT != 0,
            alt: modifiers & modifier::ALT != 0,
            ..Default::default()
        },
    };
    let context = [gpui::KeyContext::parse(super::registry::WORKSPACE_KEY_CONTEXT).ok()?];
    super::gpui_keymap::resolve_shortcut_invocation(&keystroke, &context, cx)
}

/// Inverse of `vk_for_key_name` for the keys the protocol can represent.
fn key_name_for_vk(vk: u32) -> Option<&'static str> {
    match vk {
        0x41..=0x5A => NAMES.get((vk - 0x41) as usize).copied(),
        0x30..=0x39 => {
            const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
            DIGITS.get((vk - 0x30) as usize).copied()
        }
        0x09 => Some("tab"),
        0x0D => Some("enter"),
        0x1B => Some("escape"),
        0x20 => Some("space"),
        0x08 => Some("backspace"),
        0x2E => Some("delete"),
        0x2D => Some("insert"),
        0x24 => Some("home"),
        0x23 => Some("end"),
        0x21 => Some("pageup"),
        0x22 => Some("pagedown"),
        0x26 => Some("up"),
        0x28 => Some("down"),
        0x25 => Some("left"),
        0x27 => Some("right"),
        0xBC => Some("comma"),
        0xBE => Some("period"),
        0xBF => Some("slash"),
        0xBA => Some("semicolon"),
        0xDE => Some("quote"),
        0xDB => Some("bracketleft"),
        0xDD => Some("bracketright"),
        0xDC => Some("backslash"),
        0xBD => Some("minus"),
        0xBB => Some("equal"),
        0xC0 => Some("backquote"),
        0x70..=0x7B => {
            const FUNCTIONS: [&str; 12] = [
                "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
            ];
            FUNCTIONS.get((vk - 0x70) as usize).copied()
        }
        _ => None,
    }
}

const NAMES: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

#[cfg(test)]
mod tests {
    use super::accelerators_from;
    use crate::shortcuts::resolution::ResolvedKeymap;
    use nyaterm_browser::protocol::modifier;
    use std::collections::HashMap;

    #[test]
    fn workspace_bindings_cross_but_terminal_bindings_stay_with_the_page() {
        let resolved = ResolvedKeymap::resolve(&HashMap::new());
        let keys = accelerators_from(&resolved);

        // Ctrl+Tab (NextTab) and Ctrl+Shift+T (NewSession) are workspace-wide.
        assert!(
            keys.iter()
                .any(|key| key.key == 0x09 && key.modifiers == modifier::CTRL)
        );
        assert!(
            keys.iter()
                .any(|key| key.key == 0x54 && key.modifiers == (modifier::CTRL | modifier::SHIFT))
        );
        // Terminal copy is Ctrl+Insert / Ctrl+Shift+C and must reach the page.
        assert!(
            !keys
                .iter()
                .any(|key| key.key == 0x2D && key.modifiers == modifier::CTRL),
            "Ctrl+Insert (terminal copy) must not be taken from the page"
        );
    }

    #[test]
    fn a_rebound_workspace_shortcut_changes_the_set() {
        let mut overrides = HashMap::new();
        // CloseTab defaults to Ctrl+Shift+W; rebind it to Ctrl+Alt+Shift+K.
        overrides.insert("tab.close".to_string(), "ctrl+alt+shift+k".to_string());
        let resolved = ResolvedKeymap::resolve(&overrides);
        let keys = accelerators_from(&resolved);

        assert!(keys.iter().any(|key| key.key == 0x4B
            && key.modifiers == (modifier::CTRL | modifier::ALT | modifier::SHIFT)));
        assert!(
            !keys
                .iter()
                .any(|key| key.key == 0x57 && key.modifiers == (modifier::CTRL | modifier::SHIFT)),
            "the old Ctrl+Shift+W must be handed back to the page"
        );
    }

    #[test]
    fn the_platform_primary_modifier_uses_the_same_wire_slot() {
        let keys = accelerators_from(&ResolvedKeymap::resolve(&HashMap::new()));
        assert!(
            keys.iter()
                .any(|key| key.key == 0x09 && key.modifiers == modifier::CTRL),
            "Ctrl+Tab on Windows/Linux and Cmd+Tab on macOS both use CTRL"
        );
    }

    #[test]
    fn an_empty_keymap_takes_nothing() {
        assert!(accelerators_from(&ResolvedKeymap::default()).is_empty());
    }

    #[test]
    fn every_forwarded_key_name_round_trips_through_the_vk_table() {
        // The helper reports VK codes; the app rebuilds a GPUI key name from
        // them. A mismatch here would silently drop a shortcut the helper took.
        let names = [
            "w",
            "t",
            "q",
            "1",
            "tab",
            "enter",
            "f11",
            "insert",
            "left",
            "right",
            "comma",
            "equal",
            "backquote",
            "up",
            "down",
            "delete",
            "home",
            "end",
        ];
        for name in names {
            let vk = nyaterm_browser::protocol::vk_for_key_name(name).expect("name has a VK");
            let rebuilt = super::key_name_for_vk(vk).expect("VK has a name");
            assert_eq!(rebuilt, name, "round trip failed for {name}");
        }
    }
}
