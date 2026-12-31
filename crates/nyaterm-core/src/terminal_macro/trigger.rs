//! Version 3 terminal automation documents for passive output triggers.

pub mod editor;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::regex_engine::{CompiledPattern, PatternError, RegexEnginePolicy, RegexLimits};
use crate::terminal_macro::{MAX_WAIT_MS, MacroError, TerminalMacro};

pub const TRIGGER_DOCUMENT_VERSION: u32 = 3;
pub const TRIGGER_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_TRIGGER_COOLDOWN_MS: u64 = 500;
pub const MAX_TRIGGER_PATTERN_BYTES: usize = 4 * 1024;
pub const MAX_TRIGGER_SEND_BYTES: usize = 16 * 1024;
pub const MAX_TRIGGER_CONNECTIONS: usize = 512;

fn default_true() -> bool {
    true
}

fn default_cooldown_ms() -> u64 {
    DEFAULT_TRIGGER_COOLDOWN_MS
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMatchMode {
    #[default]
    Text,
    Regex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKey {
    Space,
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

impl TriggerKey {
    pub const ALL: [Self; 14] = [
        Self::Space,
        Self::Enter,
        Self::Tab,
        Self::Escape,
        Self::Backspace,
        Self::Delete,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Home,
        Self::End,
        Self::ControlC,
        Self::ControlD,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Space => "space",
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
            Self::ControlC => "control_c",
            Self::ControlD => "control_d",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value {
            "space" => Some(Self::Space),
            "enter" => Some(Self::Enter),
            "tab" => Some(Self::Tab),
            "escape" => Some(Self::Escape),
            "backspace" => Some(Self::Backspace),
            "delete" => Some(Self::Delete),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "home" => Some(Self::Home),
            "end" => Some(Self::End),
            "control_c" => Some(Self::ControlC),
            "control_d" => Some(Self::ControlD),
            _ => None,
        }
    }

    pub fn key_name(self) -> &'static str {
        match self {
            Self::Space => "space",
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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TriggerAction {
    SendText {
        text: String,
        #[serde(default)]
        append_enter: bool,
        #[serde(default)]
        interpret_escapes: bool,
    },
    SendKey {
        key: TriggerKey,
    },
}

impl std::fmt::Debug for TriggerAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SendText {
                text,
                append_enter,
                interpret_escapes,
            } => f
                .debug_struct("SendText")
                .field("bytes", &text.len())
                .field("append_enter", append_enter)
                .field("interpret_escapes", interpret_escapes)
                .finish(),
            Self::SendKey { key } => f.debug_struct("SendKey").field("key", key).finish(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TriggerScope {
    #[default]
    Global,
    Connections {
        #[serde(default)]
        connection_ids: Vec<String>,
    },
}

impl TriggerScope {
    pub fn matches_connection(&self, connection_id: Option<&str>) -> bool {
        match self {
            Self::Global => true,
            Self::Connections { connection_ids } => {
                connection_id.is_some_and(|id| connection_ids.iter().any(|entry| entry == id))
            }
        }
    }

    pub fn normalized(&self) -> Self {
        match self {
            Self::Global => Self::Global,
            Self::Connections { connection_ids } => {
                let unique: BTreeSet<String> = connection_ids
                    .iter()
                    .map(|id| id.trim().to_owned())
                    .filter(|id| !id.is_empty())
                    .collect();
                Self::Connections {
                    connection_ids: unique.into_iter().collect(),
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerDocument {
    #[serde(rename = "type")]
    kind: String,
    pub schema_version: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub match_mode: TriggerMatchMode,
    pub pattern: String,
    #[serde(default)]
    pub case_sensitive: bool,
    pub action: TriggerAction,
    #[serde(default)]
    pub scope: TriggerScope,
    #[serde(default)]
    pub one_shot: bool,
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: u64,
    #[serde(default = "default_true")]
    pub ignore_alternate_screen: bool,
}

impl std::fmt::Debug for TriggerDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TriggerDocument")
            .field("schema_version", &self.schema_version)
            .field("enabled", &self.enabled)
            .field("match_mode", &self.match_mode)
            .field("pattern_bytes", &self.pattern.len())
            .field("case_sensitive", &self.case_sensitive)
            .field("action", &self.action)
            .field("scope", &self.scope)
            .field("one_shot", &self.one_shot)
            .field("cooldown_ms", &self.cooldown_ms)
            .field("ignore_alternate_screen", &self.ignore_alternate_screen)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerValidationError {
    EmptyPattern,
    PatternTooLong,
    InvalidRegex {
        message: String,
        needs_enhanced: bool,
    },
    EmptyMatchRegex,
    EmptySendText,
    SendTextTooLong,
    CooldownOutOfRange,
    EmptyConnectionScope,
    TooManyConnections,
}

impl TriggerDocument {
    pub fn new(pattern: String, action: TriggerAction) -> Self {
        Self {
            kind: "trigger".into(),
            schema_version: TRIGGER_SCHEMA_VERSION,
            enabled: true,
            match_mode: TriggerMatchMode::Text,
            pattern,
            case_sensitive: false,
            action,
            scope: TriggerScope::Global,
            one_shot: false,
            cooldown_ms: DEFAULT_TRIGGER_COOLDOWN_MS,
            ignore_alternate_screen: true,
        }
    }

    pub fn normalized(&self) -> Self {
        let mut copy = self.clone();
        copy.scope = copy.scope.normalized();
        copy
    }

    pub fn compile_pattern(&self) -> Result<CompiledPattern, PatternError> {
        let source = trigger_pattern_source(&self.pattern, self.match_mode, self.case_sensitive);
        CompiledPattern::compile(
            &source,
            RegexEnginePolicy::LinearOnly,
            RegexLimits::highlight(),
        )
    }

    pub fn validate(&self) -> Result<(), TriggerValidationError> {
        self.validate_pattern()?;
        self.validate_options()
    }

    fn validate_pattern(&self) -> Result<(), TriggerValidationError> {
        if self.pattern.is_empty() {
            return Err(TriggerValidationError::EmptyPattern);
        }
        if self.pattern.len() > MAX_TRIGGER_PATTERN_BYTES {
            return Err(TriggerValidationError::PatternTooLong);
        }
        let compiled =
            self.compile_pattern()
                .map_err(|error| TriggerValidationError::InvalidRegex {
                    message: error.message,
                    needs_enhanced: error.needs_enhanced,
                })?;
        if matches!(
            compiled.scan_from("", 0),
            crate::regex_engine::RegexScan::Match(_)
        ) {
            return Err(TriggerValidationError::EmptyMatchRegex);
        }
        Ok(())
    }

    fn validate_options(&self) -> Result<(), TriggerValidationError> {
        match &self.action {
            TriggerAction::SendText {
                text, append_enter, ..
            } => {
                if text.is_empty() && !append_enter {
                    return Err(TriggerValidationError::EmptySendText);
                }
                if text.len() > MAX_TRIGGER_SEND_BYTES {
                    return Err(TriggerValidationError::SendTextTooLong);
                }
            }
            TriggerAction::SendKey { .. } => {}
        }
        if self.cooldown_ms > MAX_WAIT_MS {
            return Err(TriggerValidationError::CooldownOutOfRange);
        }
        if let TriggerScope::Connections { connection_ids } = self.scope.normalized() {
            if connection_ids.is_empty() {
                return Err(TriggerValidationError::EmptyConnectionScope);
            }
            if connection_ids.len() > MAX_TRIGGER_CONNECTIONS {
                return Err(TriggerValidationError::TooManyConnections);
            }
        }
        Ok(())
    }
}

pub fn trigger_pattern_source(
    pattern: &str,
    mode: TriggerMatchMode,
    case_sensitive: bool,
) -> String {
    let body = match mode {
        TriggerMatchMode::Text => regex::escape(pattern),
        TriggerMatchMode::Regex => pattern.to_owned(),
    };
    if case_sensitive {
        body
    } else {
        format!("(?i:{body})")
    }
}

impl TerminalMacro {
    pub fn new_trigger(id: String, name: String, trigger: TriggerDocument) -> Self {
        let mut document = Self::new(id, name);
        document.version = TRIGGER_DOCUMENT_VERSION;
        document.steps = vec![
            serde_json::to_value(trigger.normalized()).expect("trigger document serialization"),
        ];
        document
    }

    pub fn is_trigger(&self) -> bool {
        self.version == TRIGGER_DOCUMENT_VERSION
    }

    /// Decodes a v3 trigger document while rejecting unknown future semantics.
    pub fn trigger_document(&self) -> Result<TriggerDocument, MacroError> {
        self.validate_storage()?;
        if self.version != TRIGGER_DOCUMENT_VERSION
            || !self.extra.is_empty()
            || self.steps.len() != 1
        {
            return Err(MacroError::Unsupported);
        }
        let trigger: TriggerDocument =
            serde_json::from_value(self.steps[0].clone()).map_err(|_| MacroError::Unsupported)?;
        if trigger.kind != "trigger" || trigger.schema_version != TRIGGER_SCHEMA_VERSION {
            return Err(MacroError::Unsupported);
        }
        Ok(trigger)
    }

    pub fn set_trigger_document(&mut self, trigger: TriggerDocument) -> Result<(), MacroError> {
        self.trigger_document()?;
        let mut candidate = self.clone();
        candidate.steps = vec![
            serde_json::to_value(trigger.normalized()).expect("trigger document serialization"),
        ];
        candidate.validate_storage()?;
        *self = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::terminal_macro::trigger::{
        TriggerAction, TriggerDocument, TriggerKey, TriggerMatchMode, TriggerScope,
        TriggerValidationError,
    };
    use crate::terminal_macro::{MacroError, TerminalMacro};

    #[test]
    fn trigger_documents_round_trip_and_reject_macro_or_script_decoding() {
        let mut trigger = TriggerDocument::new(
            "--More--".into(),
            TriggerAction::SendKey {
                key: TriggerKey::Space,
            },
        );
        trigger.scope = TriggerScope::Connections {
            connection_ids: vec!["b".into(), "a".into(), "a".into(), " ".into()],
        };
        let document = TerminalMacro::new_trigger("trig-1".into(), "Pager".into(), trigger);
        document.validate_storage().unwrap();
        assert_eq!(document.program(), Err(MacroError::Unsupported));
        assert_eq!(document.script_source(), Err(MacroError::Unsupported));
        let decoded = document.trigger_document().unwrap();
        assert_eq!(
            decoded.scope,
            TriggerScope::Connections {
                connection_ids: vec!["a".into(), "b".into()],
            }
        );
        let bytes = serde_json::to_vec(&document).unwrap();
        let reloaded: TerminalMacro = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(document, reloaded);
    }

    #[test]
    fn future_trigger_fields_survive_storage_but_refuse_execution_decoding() {
        let trigger = TriggerDocument::new(
            "Continue?".into(),
            TriggerAction::SendText {
                text: "y".into(),
                append_enter: true,
                interpret_escapes: false,
            },
        );
        let mut document = TerminalMacro::new_trigger("trig-2".into(), "Confirm".into(), trigger);
        document.steps[0]["future_guard"] = serde_json::json!(true);
        document.validate_storage().unwrap();
        assert_eq!(document.trigger_document(), Err(MacroError::Unsupported));
        let reloaded: TerminalMacro =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        assert_eq!(reloaded, document);
    }

    #[test]
    fn trigger_validation_rejects_empty_non_linear_and_zero_width_regexes() {
        let mut doc = TriggerDocument::new(
            String::new(),
            TriggerAction::SendKey {
                key: TriggerKey::Enter,
            },
        );
        assert_eq!(doc.validate(), Err(TriggerValidationError::EmptyPattern));

        doc.match_mode = TriggerMatchMode::Regex;
        doc.pattern = "(?=lookahead)foo".into();
        assert!(matches!(
            doc.validate(),
            Err(TriggerValidationError::InvalidRegex {
                needs_enhanced: true,
                ..
            })
        ));

        doc.pattern = "a*".into();
        assert_eq!(doc.validate(), Err(TriggerValidationError::EmptyMatchRegex));

        doc.pattern = r"--More--".into();
        assert_eq!(doc.validate(), Ok(()));

        doc.scope = TriggerScope::Connections {
            connection_ids: Vec::new(),
        };
        assert_eq!(
            doc.validate(),
            Err(TriggerValidationError::EmptyConnectionScope)
        );
    }
}
