use gpui::{Keystroke, Modifiers};
use std::borrow::Cow;
use std::collections::HashSet;
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShortcutChord(Keystroke);

impl ShortcutChord {
    pub fn new(keystroke: Keystroke) -> Result<Self, String> {
        if is_modifier_key(&keystroke.key) {
            return Err("a shortcut must include a non-modifier key".to_string());
        }
        if keystroke.key.trim().is_empty() {
            return Err("a shortcut key cannot be empty".to_string());
        }
        Ok(Self(keystroke))
    }

    pub(super) fn into_keystroke(self) -> Keystroke {
        self.0
    }

    pub fn keystroke(&self) -> &Keystroke {
        &self.0
    }

    pub(super) fn with_key(&self, key: impl Into<String>) -> Self {
        let mut keystroke = self.0.clone();
        keystroke.key = key.into();
        keystroke.key_char = None;
        Self(keystroke)
    }

    pub(super) fn gpui_source(&self) -> String {
        let mut parts = Vec::new();
        if self.0.modifiers.control {
            parts.push("ctrl".to_string());
        }
        if self.0.modifiers.platform {
            parts.push("cmd".to_string());
        }
        if self.0.modifiers.alt {
            parts.push("alt".to_string());
        }
        if self.0.modifiers.shift {
            parts.push("shift".to_string());
        }
        if self.0.modifiers.function {
            parts.push("fn".to_string());
        }
        parts.push(self.0.key.clone());
        parts.join("-")
    }

    fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if self.0.modifiers.control {
            parts.push("ctrl".to_string());
        }
        if self.0.modifiers.platform {
            parts.push("meta".to_string());
        }
        if self.0.modifiers.alt {
            parts.push("alt".to_string());
        }
        if self.0.modifiers.shift {
            parts.push("shift".to_string());
        }
        if self.0.modifiers.function {
            parts.push("fn".to_string());
        }
        parts.push(canonical_key_name(&self.0.key));
        parts.join("+")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutBinding {
    pub(super) chords: Vec<ShortcutChord>,
}

impl ShortcutBinding {
    pub fn parse(source: &str) -> Result<Self, String> {
        let alternatives = split_alternatives(source);
        if alternatives.is_empty() {
            return Err("shortcut binding is empty".to_string());
        }
        let mut chords = Vec::with_capacity(alternatives.len());
        let mut seen = HashSet::new();
        for alternative in alternatives {
            let chord = parse_chord(alternative)?;
            if seen.insert(chord.clone()) {
                chords.push(chord);
            }
        }
        Ok(Self { chords })
    }

    pub fn from_keystroke(keystroke: Keystroke) -> Result<Self, String> {
        Ok(Self {
            chords: vec![ShortcutChord::new(keystroke)?],
        })
    }

    pub fn chords(&self) -> &[ShortcutChord] {
        &self.chords
    }

    pub fn canonical(&self) -> String {
        self.chords
            .iter()
            .map(ShortcutChord::canonical)
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn contains(&self, chord: &ShortcutChord) -> bool {
        self.chords.contains(chord)
    }

    pub fn is_indexed_template(&self) -> bool {
        !self.chords.is_empty() && self.chords.iter().all(|chord| chord.keystroke().key == "1")
    }
}

pub fn keystroke_to_hotkey_string(keystroke: &Keystroke) -> Option<String> {
    ShortcutBinding::from_keystroke(keystroke.clone())
        .ok()
        .map(|binding| binding.canonical())
}
pub fn format_hotkey_for_display(keys: &str) -> String {
    ShortcutBinding::parse(keys)
        .map(|binding| {
            binding
                .chords()
                .iter()
                .map(|chord| {
                    chord
                        .canonical()
                        .split('+')
                        .map(format_hotkey_part)
                        .collect::<Vec<_>>()
                        .join("+")
                })
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_else(|_| keys.to_string())
}

pub fn format_label_with_shortcut(label: &str, shortcut: &str) -> String {
    if shortcut.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({shortcut})")
    }
}

pub fn hotkey_keystrokes_for_display(keys: &str) -> Option<Vec<Keystroke>> {
    ShortcutBinding::parse(keys)
        .ok()
        .map(|binding| binding.chords.into_iter().map(|chord| chord.0).collect())
}
pub fn compact_indexed_hotkey_keystrokes_for_display(
    mut keystrokes: Vec<Keystroke>,
) -> Vec<Keystroke> {
    for stroke in &mut keystrokes {
        if stroke.key == "1" {
            stroke.key = "1–9".to_string();
            stroke.key_char = None;
        }
    }
    keystrokes
}
pub(super) fn parse_chord(source: &str) -> Result<ShortcutChord, String> {
    let mut modifiers = Modifiers::default();
    let parts = source
        .trim()
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return Err("shortcut chord is empty".to_string());
    }
    let mut key = None;
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.control = true,
            "cmd" | "command" | "meta" | "super" | "win" | "windows" => modifiers.platform = true,
            "alt" | "option" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "fn" | "function" => modifiers.function = true,
            value if key.is_none() => key = Some(normalize_key_name(value).into_owned()),
            _ => return Err("shortcut chord contains more than one key".to_string()),
        }
    }
    let key = key.ok_or_else(|| "shortcut chord has only modifiers".to_string())?;
    ShortcutChord::new(Keystroke {
        modifiers,
        key,
        key_char: None,
    })
}
fn split_alternatives(source: &str) -> Vec<&str> {
    let trimmed = source.trim();
    if trimmed.ends_with("+,") && trimmed.matches(',').count() == 1 {
        vec![trimmed]
    } else {
        trimmed
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    }
}
pub(super) fn normalize_key_name(key: &str) -> Cow<'_, str> {
    let trimmed = key.trim();
    let lower = if trimmed.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(trimmed.to_ascii_lowercase())
    } else {
        Cow::Borrowed(trimmed)
    };
    match lower.as_ref() {
        "comma" => Cow::Borrowed(","),
        "backquote" | "grave" | "backtick" => Cow::Borrowed("`"),
        "equal" | "equals" | "plus" => Cow::Borrowed("="),
        "return" => Cow::Borrowed("enter"),
        "esc" => Cow::Borrowed("escape"),
        "spacebar" => Cow::Borrowed("space"),
        _ => lower,
    }
}
fn canonical_key_name(key: &str) -> String {
    match normalize_key_name(key).as_ref() {
        "," => "comma".to_string(),
        "`" => "backquote".to_string(),
        "=" => "equal".to_string(),
        other => other.to_string(),
    }
}
fn is_modifier_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "ctrl"
            | "control"
            | "shift"
            | "alt"
            | "option"
            | "meta"
            | "cmd"
            | "command"
            | "super"
            | "win"
            | "windows"
            | "fn"
            | "function"
    )
}
fn format_hotkey_part(part: &str) -> String {
    match part.to_ascii_lowercase().as_str() {
        "ctrl" => "Ctrl".to_string(),
        "meta" => {
            if cfg!(target_os = "macos") {
                "Cmd".to_string()
            } else if cfg!(target_os = "windows") {
                "Win".to_string()
            } else {
                "Super".to_string()
            }
        }
        "alt" => "Alt".to_string(),
        "shift" => "Shift".to_string(),
        "fn" => "Fn".to_string(),
        "comma" => ",".to_string(),
        "backquote" => "`".to_string(),
        "equal" => "=".to_string(),
        key if key.starts_with('f') && key[1..].chars().all(|char| char.is_ascii_digit()) => {
            key.to_ascii_uppercase()
        }
        key if key.len() == 1 => key.to_ascii_uppercase(),
        key => {
            let mut chars = key.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        }
    }
}
