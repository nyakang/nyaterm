//! Versioned terminal automation documents. Execution never interprets shell syntax.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod editor;
pub mod exchange;
pub mod recorder;
pub mod runner;
pub mod script;
pub mod trigger;

pub const MAX_STEPS: usize = 1_000;
pub const MAX_PROGRAM_BYTES: usize = 1024 * 1024;
pub const MAX_IMPORT_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_WAIT_MS: u64 = 24 * 60 * 60 * 1_000;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroCatalog {
    #[serde(default)]
    pub macros: Vec<TerminalMacro>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalMacro {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub description: String,
    pub version: u32,
    /// Raw step objects retain future fields without silently executing them.
    pub steps: Vec<Value>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl std::fmt::Debug for TerminalMacro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalMacro")
            .field("version", &self.version)
            .field("steps", &self.steps.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for MacroCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacroCatalog")
            .field("count", &self.macros.len())
            .finish()
    }
}

/// Missing modes retain the released v1 variable-substitution behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroTextMode {
    #[default]
    Template,
    Literal,
}

impl MacroTextMode {
    pub fn is_template(&self) -> bool {
        *self == Self::Template
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MacroStep {
    SendText {
        text: String,
        enter: bool,
        #[serde(default, skip_serializing_if = "MacroTextMode::is_template")]
        text_mode: MacroTextMode,
    },
    PasteText {
        text: String,
        #[serde(default, skip_serializing_if = "MacroTextMode::is_template")]
        text_mode: MacroTextMode,
    },
    SendKey {
        key: MacroKey,
    },
    WaitCommand {
        timeout_ms: u64,
    },
    WaitText {
        text: String,
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "MacroTextMode::is_template")]
        text_mode: MacroTextMode,
    },
    Delay {
        milliseconds: u64,
    },
    RequestInput {
        prompt: String,
        sensitive: bool,
        enter: bool,
    },
}

impl std::fmt::Debug for MacroStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PasteText { .. } => "PasteText(<redacted>)",
            Self::SendText { .. } => "SendText(<redacted>)",
            Self::SendKey { .. } => "SendKey",
            Self::WaitCommand { .. } => "WaitCommand",
            Self::WaitText { .. } => "WaitText(<redacted>)",
            Self::Delay { .. } => "Delay",
            Self::RequestInput { .. } => "RequestInput(<redacted>)",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroKey {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    ControlC,
    ControlD,
}

impl MacroKey {
    pub fn key_name(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Tab => "tab",
            Self::Escape => "escape",
            Self::Backspace => "backspace",
            Self::Delete => "delete",
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::Home => "home",
            Self::End => "end",
            Self::ControlC => "c",
            Self::ControlD => "d",
        }
    }
    pub fn control(self) -> bool {
        matches!(self, Self::ControlC | Self::ControlD)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MacroError {
    #[error("Unsupported macro version or step")]
    Unsupported,
    #[error("Invalid macro document")]
    Invalid,
    #[error("Macro size or step limit exceeded")]
    Limit,
    #[error("Macro archive exceeds the import/export size limit")]
    ArchiveLimit,
    #[error("A macro variable has no value")]
    MissingVariable,
    #[error("A macro category path is ambiguous")]
    CategoryConflict,
    #[error("Unknown macro metadata conflicts with existing data")]
    MetadataConflict,
    #[error("The selected macro no longer exists")]
    NotFound,
}

impl MacroStep {
    pub fn text_mode(&self) -> Option<MacroTextMode> {
        match self {
            Self::SendText { text_mode, .. }
            | Self::PasteText { text_mode, .. }
            | Self::WaitText { text_mode, .. } => Some(*text_mode),
            _ => None,
        }
    }

    pub fn set_text_mode(&mut self, mode: MacroTextMode) {
        match self {
            Self::SendText { text_mode, .. }
            | Self::PasteText { text_mode, .. }
            | Self::WaitText { text_mode, .. } => *text_mode = mode,
            _ => {}
        }
    }

    pub fn template_text(&self) -> Option<&str> {
        match self {
            Self::SendText {
                text,
                text_mode: MacroTextMode::Template,
                ..
            }
            | Self::PasteText {
                text,
                text_mode: MacroTextMode::Template,
            }
            | Self::WaitText {
                text,
                text_mode: MacroTextMode::Template,
                ..
            } => Some(text),
            _ => None,
        }
    }

    /// Keep editable structural decoding separate from template syntax validation.
    pub fn validate_template(&self) -> Result<(), MacroError> {
        if let Some(text) = self.template_text() {
            visit_variables(text, |_| {})?;
        }
        Ok(())
    }

    pub fn value(&self) -> Value {
        serde_json::to_value(self).expect("macro step serialization")
    }
    pub fn validate(&self) -> Result<(), MacroError> {
        match self {
            Self::WaitCommand { timeout_ms } | Self::WaitText { timeout_ms, .. }
                if *timeout_ms == 0 || *timeout_ms > MAX_WAIT_MS =>
            {
                Err(MacroError::Invalid)
            }
            Self::Delay { milliseconds } if *milliseconds > MAX_WAIT_MS => Err(MacroError::Invalid),
            Self::WaitText { text, .. } if text.is_empty() || text.len() > 4096 => {
                Err(MacroError::Invalid)
            }
            Self::SendText { text, .. } | Self::PasteText { text, .. }
                if text.len() > MAX_PROGRAM_BYTES =>
            {
                Err(MacroError::Limit)
            }
            Self::RequestInput { prompt, .. } if prompt.trim().is_empty() => {
                Err(MacroError::Invalid)
            }
            _ => Ok(()),
        }
    }
}

impl TerminalMacro {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            shortcut: None,
            category_id: None,
            description: String::new(),
            version: 1,
            steps: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
    /// Storage validation deliberately accepts opaque future programs.
    pub fn validate_storage(&self) -> Result<(), MacroError> {
        if self.id.is_empty() || self.name.trim().is_empty() || self.version == 0 {
            return Err(MacroError::Invalid);
        }
        if self.steps.len() > MAX_STEPS
            || serde_json::to_vec(self)
                .map_err(|_| MacroError::Invalid)?
                .len()
                > MAX_PROGRAM_BYTES
        {
            return Err(MacroError::Limit);
        }
        Ok(())
    }
    /// Decode a single row for display without accepting it for execution.
    pub fn step_at(&self, index: usize) -> Option<MacroStep> {
        MacroStep::deserialize(self.steps.get(index)?).ok()
    }

    pub fn program(&self) -> Result<Vec<MacroStep>, MacroError> {
        self.validate_storage()?;
        if self.version != 1 || !self.extra.is_empty() {
            return Err(MacroError::Unsupported);
        }
        self.steps
            .iter()
            .map(|value| {
                let step: MacroStep =
                    serde_json::from_value(value.clone()).map_err(|_| MacroError::Unsupported)?;
                step.validate()?;
                Ok(step)
            })
            .collect()
    }
    pub fn variables(&self) -> Result<Vec<String>, MacroError> {
        let mut names = BTreeSet::new();
        for step in self.program()? {
            if let Some(text) = step.template_text() {
                visit_variables(text, |name| {
                    names.insert(name.to_owned());
                })?;
            }
        }
        Ok(names.into_iter().collect())
    }
}

impl MacroCatalog {
    pub fn validate(&self) -> Result<(), MacroError> {
        let mut ids = BTreeSet::new();
        for item in &self.macros {
            item.validate_storage()?;
            if !ids.insert(&item.id) {
                return Err(MacroError::Invalid);
            }
        }
        Ok(())
    }
}

fn visit_variables(text: &str, mut visit: impl FnMut(&str)) -> Result<(), MacroError> {
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let suffix = &rest[start + 2..];
        let end = suffix.find("}}").ok_or(MacroError::Invalid)?;
        let name = &suffix[..end];
        if name.is_empty() || name.contains(['{', '\n', '\r']) {
            return Err(MacroError::Invalid);
        }
        visit(name);
        rest = &suffix[end + 2..];
    }
    Ok(())
}

/// One pass: inserted values are literal data and cannot introduce new substitutions.
pub fn substitute(text: &str, variables: &BTreeMap<String, String>) -> Result<String, MacroError> {
    visit_variables(text, |_| {})?;
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        result.push_str(&rest[..start]);
        let suffix = &rest[start + 2..];
        let end = suffix.find("}}").ok_or(MacroError::Invalid)?;
        result.push_str(
            variables
                .get(&suffix[..end])
                .ok_or(MacroError::MissingVariable)?,
        );
        if result.len() > MAX_PROGRAM_BYTES {
            return Err(MacroError::Limit);
        }
        rest = &suffix[end + 2..];
    }
    result.push_str(rest);
    if result.len() > MAX_PROGRAM_BYTES {
        return Err(MacroError::Limit);
    }
    Ok(result)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MacroExport {
    pub format: String,
    pub version: u32,
    pub macros: Vec<TerminalMacro>,
    #[serde(default)]
    pub categories: Vec<crate::models::quick_commands::QuickCommandCategory>,
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl MacroExport {
    pub fn parse(bytes: &[u8]) -> Result<Self, MacroError> {
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err(MacroError::ArchiveLimit);
        }
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| MacroError::Invalid)?;
        // Shared categories have no extension storage; reject rather than discard new fields.
        if let Some(categories) = raw.get("categories").and_then(Value::as_array) {
            for category in categories {
                if category.as_object().is_some_and(|fields| {
                    fields.keys().any(|key| {
                        !matches!(key.as_str(), "id" | "name" | "parent_id" | "sort_order")
                    })
                }) {
                    return Err(MacroError::Unsupported);
                }
            }
        }
        let export: Self = serde_json::from_value(raw).map_err(|_| MacroError::Invalid)?;
        export.validate_archive()?;
        Ok(export)
    }

    fn validate_archive(&self) -> Result<(), MacroError> {
        if self
            .extra
            .keys()
            .any(|key| matches!(key.as_str(), "format" | "version" | "macros" | "categories"))
        {
            return Err(MacroError::MetadataConflict);
        }
        if self.format != "nyaterm-terminal-macros" || self.version != 1 {
            return Err(MacroError::Unsupported);
        }
        MacroCatalog {
            macros: self.macros.clone(),
            extra: BTreeMap::new(),
        }
        .validate()?;
        let mut ids = BTreeSet::new();
        for category in &self.categories {
            if category.id.is_empty() || !ids.insert(&category.id) {
                return Err(MacroError::Invalid);
            }
        }
        let parents: BTreeMap<_, _> = self
            .categories
            .iter()
            .map(|category| (category.id.as_str(), category.parent_id.as_deref()))
            .collect();
        let mut verified = BTreeSet::new();
        for category in &self.categories {
            let mut visited = BTreeSet::new();
            let mut current = Some(category.id.as_str());
            while let Some(id) = current {
                if verified.contains(id) {
                    break;
                }
                if !visited.insert(id) {
                    return Err(MacroError::Invalid);
                }
                current = *parents.get(id).ok_or(MacroError::Invalid)?;
            }
            verified.extend(visited);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
