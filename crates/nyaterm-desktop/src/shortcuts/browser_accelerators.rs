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

use super::gpui_keymap::browser_bindings;
use super::registry::{ShortcutId, ShortcutKind, ShortcutScope};
use super::resolution::{ResolvedKeymap, ShortcutInvocation, expanded_chords};
use gpui::Keystroke;

/// Modifiers expressible in the browser protocol.
///
/// `function` cannot be represented and is left to the page. The protocol's
/// CTRL bit is the primary shortcut modifier: Ctrl on Windows/Linux, Command
/// (GPUI's `platform`) on macOS.
fn protocol_modifiers(keystroke: &Keystroke) -> Option<u32> {
    let m = keystroke.modifiers;
    // Dropping a modifier could claim a different shortcut (e.g. Ctrl+W as Cmd+W).
    let (primary, unsupported) = if cfg!(target_os = "macos") {
        (m.platform, m.control)
    } else {
        (m.control, m.platform)
    };
    if m.function || unsupported {
        return None;
    }
    let mut bits = 0;
    if primary {
        bits |= modifier::CTRL;
    }
    if m.shift {
        bits |= modifier::SHIFT;
    }
    if m.alt {
        bits |= modifier::ALT;
    }
    Some(bits)
}

/// Use the same projection in both directions. This preserves the configured
/// chord even when native and GPUI names differ for the same key.
fn bindings(
    resolved: &ResolvedKeymap,
) -> impl Iterator<Item = (Accelerator, ShortcutInvocation)> + '_ {
    resolved
        .shortcuts
        .iter()
        .filter_map(|shortcut| {
            let definition = shortcut.id.definition();
            matches!(
                definition.scope,
                ShortcutScope::Global | ShortcutScope::Workspace
            )
            .then_some((shortcut, definition))
        })
        .flat_map(|(shortcut, definition)| {
            expanded_chords(definition, &shortcut.binding)
                .into_iter()
                .filter_map(move |chord| {
                    let stroke = chord.keystroke();
                    let modifiers = protocol_modifiers(stroke)?;
                    if modifiers == 0 {
                        return None;
                    }
                    let key = vk_for_key_name(&stroke.key)?;
                    let tab_index = match definition.kind {
                        ShortcutKind::Direct => None,
                        ShortcutKind::IndexedTab { .. } => Some(stroke.key.parse().ok()?),
                    };
                    Some((
                        Accelerator { key, modifiers },
                        ShortcutInvocation {
                            id: shortcut.id,
                            tab_index,
                        },
                    ))
                })
        })
}

/// Derived once per application keymap, shared by all tabs and key events.
#[derive(Default)]
pub(super) struct BrowserBindings {
    entries: Vec<(Accelerator, ShortcutInvocation)>,
    legacy_close: bool,
}

impl BrowserBindings {
    pub(super) fn new(resolved: &ResolvedKeymap) -> Self {
        let mut entries = Vec::new();
        for (key, action) in bindings(resolved) {
            if !entries.iter().any(|(existing, _)| *existing == key) {
                entries.push((key, action));
            }
        }
        let legacy_close = resolved.shortcuts.iter().any(|shortcut| {
            shortcut.id == ShortcutId::CloseTab
                && shortcut.binding == shortcut.id.definition().default_binding()
        });
        Self {
            entries,
            legacy_close,
        }
    }

    fn keys(&self) -> Vec<Accelerator> {
        self.entries.iter().map(|(key, _)| *key).collect()
    }

    fn resolve(&self, event: Accelerator, legacy: bool) -> Option<ShortcutInvocation> {
        if let Some((_, action)) = self.entries.iter().find(|(key, _)| *key == event) {
            return Some(*action);
        }
        // Old helpers always consume Ctrl+W. Honor explicit overrides first.
        (legacy && self.legacy_close && event.key == 0x57 && event.modifiers == modifier::CTRL)
            .then_some(ShortcutInvocation {
                id: ShortcutId::CloseTab,
                tab_index: None,
            })
    }
}

pub(crate) fn browser_accelerators(cx: &gpui::App) -> Vec<Accelerator> {
    browser_bindings(cx)
        .map(BrowserBindings::keys)
        .unwrap_or_default()
}

pub(crate) fn resolve_accelerator(
    key: u32,
    modifiers: u32,
    legacy: bool,
    cx: &gpui::App,
) -> Option<ShortcutInvocation> {
    browser_bindings(cx)?.resolve(Accelerator { key, modifiers }, legacy)
}

#[cfg(test)]
mod tests {
    use super::BrowserBindings;
    use crate::shortcuts::resolution::ResolvedKeymap;
    use nyaterm_browser::protocol::modifier;
    use std::collections::HashMap;

    #[test]
    fn workspace_bindings_cross_but_terminal_bindings_stay_with_the_page() {
        let resolved = ResolvedKeymap::resolve(&HashMap::new());
        let keys = BrowserBindings::new(&resolved).keys();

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
        let binding = if cfg!(target_os = "macos") {
            "meta+alt+shift+k"
        } else {
            "ctrl+alt+shift+k"
        };
        overrides.insert("tab.close".to_string(), binding.to_string());
        let resolved = ResolvedKeymap::resolve(&overrides);
        let keys = BrowserBindings::new(&resolved).keys();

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
        let keys = BrowserBindings::new(&ResolvedKeymap::resolve(&HashMap::new())).keys();
        assert!(
            keys.iter()
                .any(|key| key.key == 0x09 && key.modifiers == modifier::CTRL),
            "Ctrl+Tab on Windows/Linux and Cmd+Tab on macOS both use CTRL"
        );
    }

    #[test]
    fn an_empty_keymap_takes_nothing() {
        assert!(
            BrowserBindings::new(&ResolvedKeymap::default())
                .keys()
                .is_empty()
        );
    }

    #[test]
    fn default_punctuation_bindings_round_trip_through_the_resolved_keymap() {
        use super::ShortcutId;
        let resolved = ResolvedKeymap::resolve(&HashMap::new());
        for (key, id) in [
            (0xC0, ShortcutId::NewLocalTerminal),
            (0xBD, ShortcutId::ZoomOut),
            (0xBB, ShortcutId::ZoomIn),
        ] {
            let event = super::Accelerator {
                key,
                modifiers: modifier::CTRL,
            };
            assert!(BrowserBindings::new(&resolved).keys().contains(&event));
            assert_eq!(
                BrowserBindings::new(&resolved)
                    .resolve(event, false)
                    .unwrap()
                    .id,
                id
            );
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn legacy_ctrl_w_respects_rebinding_and_disabling() {
        let event = super::Accelerator {
            key: 0x57,
            modifiers: modifier::CTRL,
        };
        let defaults = ResolvedKeymap::resolve(&HashMap::new());
        assert_eq!(
            BrowserBindings::new(&defaults)
                .resolve(event, true)
                .unwrap()
                .id,
            super::ShortcutId::CloseTab
        );
        assert_eq!(BrowserBindings::new(&defaults).resolve(event, false), None);
        for binding in ["", "ctrl+alt+shift+k"] {
            let resolved =
                ResolvedKeymap::resolve(&HashMap::from([("tab.close".into(), binding.into())]));
            assert_eq!(BrowserBindings::new(&resolved).resolve(event, true), None);
        }
    }
}
