//! AppKit keyboard-event arbitration, kept independent of Objective-C so the
//! mapping and exact-match policy can be tested on every platform.

use nyaterm_native_protocol::browser::{Accelerator, modifier};

/// NSEventModifierFlag bits used by the wire protocol. Caps Lock, numeric
/// keypad and Function do not change which application shortcut was pressed.
const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;
const FUNCTION: usize = 1 << 23;

/// The application-owned set for one in-process WKWebView.
///
/// Commands and responder callbacks both run on AppKit's main thread, so the
/// policy needs no lock. An empty set deliberately takes nothing.
#[derive(Debug, Default)]
pub(crate) struct MacAcceleratorPolicy {
    keys: Vec<Accelerator>,
}

impl MacAcceleratorPolicy {
    pub(crate) fn replace(&mut self, keys: Vec<Accelerator>) {
        self.keys = keys;
    }

    /// Returns the protocol key/modifiers when this exact event is owned by the
    /// application. Characters are tried first so a non-US keyboard layout
    /// resolves to the key the user sees; the virtual key code handles named
    /// keys and keys with no printable character.
    pub(crate) fn take(
        &self,
        key_code: u16,
        characters: Option<&str>,
        flags: usize,
    ) -> Option<(u32, u32)> {
        if flags & (FUNCTION | CONTROL) != 0 {
            return None;
        }
        let key = characters
            .and_then(single_ascii_key)
            .or_else(|| vk_for_mac_key_code(key_code))?;
        let mut modifiers = 0;
        // On macOS the platform shortcut modifier is Command. GPUI stores it
        // as `platform`; the wire protocol's CTRL bit is its primary-modifier
        // slot, just as it is Ctrl on Windows and Linux.
        if flags & COMMAND != 0 {
            modifiers |= modifier::CTRL;
        }
        if flags & SHIFT != 0 {
            modifiers |= modifier::SHIFT;
        }
        if flags & OPTION != 0 {
            modifiers |= modifier::ALT;
        }
        self.keys
            .iter()
            .any(|entry| entry.key == key && entry.modifiers == modifiers)
            .then_some((key, modifiers))
    }
}

fn single_ascii_key(characters: &str) -> Option<u32> {
    let mut chars = characters.chars();
    let key = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    crate::protocol::vk_for_key_name(&key.to_string())
}

/// Carbon virtual key codes for the named keys the shared table can express.
fn vk_for_mac_key_code(key_code: u16) -> Option<u32> {
    let key = match key_code {
        36 => 0x0d,  // Return
        48 => 0x09,  // Tab
        49 => 0x20,  // Space
        51 => 0x08,  // Delete (Backspace)
        53 => 0x1b,  // Escape
        115 => 0x24, // Home
        116 => 0x21, // Page Up
        119 => 0x23, // End (main keyboard)
        117 => 0x2e, // Forward Delete
        121 => 0x22, // Page Down
        123 => 0x25, // Left
        124 => 0x27, // Right
        125 => 0x28, // Down
        126 => 0x26, // Up
        122 => 0x70, // F1
        120 => 0x71, // F2
        99 => 0x72,  // F3
        118 => 0x73, // F4
        96 => 0x74,  // F5
        97 => 0x75,  // F6
        98 => 0x76,  // F7
        100 => 0x77, // F8
        101 => 0x78, // F9
        109 => 0x79, // F10
        103 => 0x7a, // F11
        111 => 0x7b, // F12
        _ => return None,
    };
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::MacAcceleratorPolicy;
    use nyaterm_native_protocol::browser::{Accelerator, modifier};

    const COMMAND: usize = 1 << 20;
    const SHIFT: usize = 1 << 17;

    fn policy() -> MacAcceleratorPolicy {
        let mut policy = MacAcceleratorPolicy::default();
        policy.replace(vec![
            Accelerator {
                key: 0x57,
                modifiers: modifier::CTRL,
            },
            Accelerator {
                key: 0x54,
                modifiers: modifier::CTRL | modifier::SHIFT,
            },
            Accelerator {
                key: 0x09,
                modifiers: modifier::CTRL,
            },
            Accelerator {
                key: 0x7a,
                modifiers: modifier::CTRL,
            },
        ]);
        policy
    }

    #[test]
    fn command_shortcuts_are_taken_but_page_shortcuts_pass_through() {
        let policy = policy();
        assert_eq!(
            policy.take(13, Some("w"), COMMAND),
            Some((0x57, modifier::CTRL))
        );
        assert_eq!(policy.take(48, None, COMMAND), Some((0x09, modifier::CTRL)));
        assert_eq!(
            policy.take(103, None, COMMAND),
            Some((0x7a, modifier::CTRL))
        );
        assert_eq!(
            policy.take(0, Some("a"), COMMAND),
            None,
            "Cmd+A stays in the page"
        );
        assert_eq!(
            policy.take(15, Some("r"), COMMAND),
            None,
            "Cmd+R stays in the page"
        );
        assert_eq!(
            policy.take(17, Some("t"), COMMAND | SHIFT),
            Some((0x54, modifier::CTRL | modifier::SHIFT))
        );
    }

    #[test]
    fn control_is_never_interpreted_as_command() {
        let policy = policy();
        for flags in [super::CONTROL, super::CONTROL | COMMAND] {
            assert_eq!(policy.take(13, Some("w"), flags), None);
        }
    }

    #[test]
    fn characters_follow_the_active_keyboard_layout() {
        let policy = policy();
        // Physical W in Dvorak produces a comma, not the ANSI letter W.
        assert_eq!(policy.take(13, Some(","), COMMAND), None);
    }

    #[test]
    fn matching_is_exact_and_empty_policy_takes_nothing() {
        let mut policy = policy();
        assert_eq!(policy.take(13, Some("w"), COMMAND | SHIFT), None);
        policy.replace(Vec::new());
        assert_eq!(policy.take(13, Some("w"), COMMAND), None);
    }

    #[test]
    fn ime_composition_and_function_keys_are_not_intercepted() {
        let policy = policy();
        assert_eq!(policy.take(13, Some("w"), COMMAND | (1 << 23)), None);
        assert_eq!(policy.take(13, Some(""), COMMAND), None);
    }
}
