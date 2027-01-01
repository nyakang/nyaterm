//! Typed trigger edits. The storage envelope stays immutable until submission.
use super::{
    TriggerAction, TriggerDocument, TriggerKey, TriggerMatchMode, TriggerScope,
    TriggerValidationError,
};
use crate::terminal_macro::TerminalMacro;
use std::sync::Arc;

pub struct TriggerEditor {
    baseline: Arc<TerminalMacro>,
    expected: Option<Arc<TerminalMacro>>,
    original: TriggerDocument,
    rule: TriggerDocument,
    pattern_error: Option<TriggerValidationError>,
    pub name: String,
    pub description: String,
    pub category_id: Option<String>,
    cooldown_input: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    NameRequired,
    InvalidCooldown,
    InvalidRule,
}

pub enum RuleEdit {
    Pattern(String),
    MatchMode(TriggerMatchMode),
    CaseSensitive(bool),
    Enabled(bool),
    OneShot(bool),
    IgnoreAlternateScreen(bool),
    Cooldown(String),
    SendKey,
    SendText,
    Text(String),
    Key(TriggerKey),
    Enter(bool),
    Escapes(bool),
    Global,
    Connections,
    ToggleConnection(String),
}

impl TriggerEditor {
    pub fn new(document: TerminalMacro, expected: Option<TerminalMacro>) -> Option<Self> {
        let rule = document.trigger_document().ok()?;
        let baseline = Arc::new(document);
        let expected = expected.map(|value| {
            if value == *baseline {
                baseline.clone()
            } else {
                Arc::new(value)
            }
        });
        Some(Self {
            name: baseline.name.clone(),
            description: baseline.description.clone(),
            category_id: baseline.category_id.clone(),
            cooldown_input: rule.cooldown_ms.to_string(),
            pattern_error: rule.validate_pattern().err(),
            original: rule.clone(),
            rule,
            baseline,
            expected,
        })
    }

    pub fn id(&self) -> &str {
        &self.baseline.id
    }

    pub fn expected(&self) -> Option<&Arc<TerminalMacro>> {
        self.expected.as_ref()
    }

    pub fn rule(&self) -> &TriggerDocument {
        &self.rule
    }

    pub fn cooldown(&self) -> &str {
        &self.cooldown_input
    }

    pub fn dirty(&self) -> bool {
        self.expected.is_none()
            || self.name != self.baseline.name
            || self.description != self.baseline.description
            || self.category_id != self.baseline.category_id
            || self.cooldown_input.trim().parse::<u64>().is_err()
            || self.rule != self.original
    }

    pub fn validation_error(&self) -> Option<TriggerValidationError> {
        if self.cooldown_input.trim().parse::<u64>().is_err() {
            return Some(TriggerValidationError::CooldownOutOfRange);
        }
        self.pattern_error
            .clone()
            .or_else(|| self.rule.validate_options().err())
    }

    pub fn edit(&mut self, edit: RuleEdit) {
        let rule = &mut self.rule;
        match edit {
            RuleEdit::Pattern(pattern) if rule.pattern != pattern => rule.pattern = pattern,
            RuleEdit::MatchMode(mode) if rule.match_mode != mode => rule.match_mode = mode,
            RuleEdit::CaseSensitive(value) if rule.case_sensitive != value => {
                rule.case_sensitive = value
            }
            other => {
                self.edit_options(other);
                return;
            }
        }
        self.pattern_error = rule.validate_pattern().err();
    }

    fn edit_options(&mut self, edit: RuleEdit) {
        let rule = &mut self.rule;
        match edit {
            RuleEdit::Enabled(value) => rule.enabled = value,
            RuleEdit::OneShot(value) => rule.one_shot = value,
            RuleEdit::IgnoreAlternateScreen(value) => rule.ignore_alternate_screen = value,
            RuleEdit::Cooldown(text) => {
                if let Ok(number) = text.trim().parse() {
                    rule.cooldown_ms = number;
                }
                self.cooldown_input = text;
            }
            RuleEdit::SendKey if matches!(rule.action, TriggerAction::SendText { .. }) => {
                rule.action = TriggerAction::SendKey {
                    key: TriggerKey::Space,
                };
            }
            RuleEdit::SendText if matches!(rule.action, TriggerAction::SendKey { .. }) => {
                rule.action = TriggerAction::SendText {
                    text: String::new(),
                    append_enter: true,
                    interpret_escapes: false,
                };
            }
            RuleEdit::Key(value) => {
                if let TriggerAction::SendKey { key } = &mut rule.action {
                    *key = value;
                }
            }
            RuleEdit::Text(value) => {
                if let TriggerAction::SendText { text, .. } = &mut rule.action {
                    *text = value;
                }
            }
            RuleEdit::Enter(value) => {
                if let TriggerAction::SendText { append_enter, .. } = &mut rule.action {
                    *append_enter = value;
                }
            }
            RuleEdit::Escapes(value) => {
                if let TriggerAction::SendText {
                    interpret_escapes, ..
                } = &mut rule.action
                {
                    *interpret_escapes = value;
                }
            }
            RuleEdit::Global => rule.scope = TriggerScope::Global,
            RuleEdit::Connections if matches!(rule.scope, TriggerScope::Global) => {
                rule.scope = TriggerScope::Connections {
                    connection_ids: Vec::new(),
                };
            }
            RuleEdit::ToggleConnection(id) => {
                if let TriggerScope::Connections { connection_ids } = &mut rule.scope {
                    if connection_ids.contains(&id) {
                        connection_ids.retain(|item| item != &id);
                    } else {
                        connection_ids.push(id);
                    }
                    rule.scope = rule.scope.normalized();
                }
            }
            _ => {}
        }
    }

    pub fn submission(&self) -> Result<TerminalMacro, SaveError> {
        if self.name.trim().is_empty() {
            return Err(SaveError::NameRequired);
        }
        if self.cooldown_input.trim().parse::<u64>().is_err() {
            return Err(SaveError::InvalidCooldown);
        }
        self.rule.validate().map_err(|_| SaveError::InvalidRule)?;
        let mut submitted = (*self.baseline).clone();
        submitted.name.clone_from(&self.name);
        submitted.description.clone_from(&self.description);
        submitted.category_id.clone_from(&self.category_id);
        submitted
            .set_trigger_document(self.rule.clone())
            .map_err(|_| SaveError::InvalidRule)?;
        Ok(submitted)
    }

    pub fn saved(&mut self, submitted: Arc<TerminalMacro>) {
        if self.id() != submitted.id {
            return;
        }
        let Ok(original) = submitted.trigger_document() else {
            return;
        };
        self.original = original;
        self.expected = Some(submitted.clone());
        self.baseline = submitted;
    }

    pub fn library_toggle_saved(&mut self, submitted: Arc<TerminalMacro>) {
        if self.id() != submitted.id {
            return;
        }
        self.saved(submitted);
        self.rule.enabled = self.original.enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::{RuleEdit, SaveError, TriggerEditor};
    use crate::terminal_macro::{
        TerminalMacro,
        trigger::{
            TriggerAction, TriggerDocument, TriggerKey, TriggerMatchMode, TriggerValidationError,
        },
    };
    use std::sync::Arc;

    fn fixture() -> TriggerEditor {
        let rule = TriggerDocument::new(
            "Pager".into(),
            TriggerAction::SendKey {
                key: TriggerKey::Space,
            },
        );
        let document = TerminalMacro::new_trigger("id".into(), "Rule".into(), rule);
        TriggerEditor::new(document.clone(), Some(document)).unwrap()
    }

    #[test]
    fn invalid_duration_is_dirty_and_cannot_publish_the_previous_value() {
        let mut editor = fixture();
        let initial = editor.cooldown().to_owned();
        editor.edit(RuleEdit::Cooldown("".into()));
        assert!(editor.dirty());
        assert_eq!(editor.submission(), Err(SaveError::InvalidCooldown));
        editor.edit(RuleEdit::Cooldown(initial));
        assert!(!editor.dirty());
        editor.edit(RuleEdit::Cooldown(u64::MAX.to_string()));
        assert_eq!(
            editor.validation_error(),
            Some(TriggerValidationError::CooldownOutOfRange)
        );
        assert_eq!(editor.submission(), Err(SaveError::InvalidRule));
    }

    #[test]
    fn pattern_validation_survives_unrelated_edits_and_prevents_invalid_writes() {
        let mut editor = fixture();
        editor.edit(RuleEdit::MatchMode(TriggerMatchMode::Regex));
        editor.edit(RuleEdit::Pattern("(".into()));
        editor.edit(RuleEdit::SendText);
        editor.edit(RuleEdit::Enter(false));
        assert!(matches!(
            editor.validation_error(),
            Some(TriggerValidationError::InvalidRegex { .. })
        ));
        assert_eq!(editor.submission(), Err(SaveError::InvalidRule));
        editor.edit(RuleEdit::MatchMode(TriggerMatchMode::Text));
        assert_eq!(
            editor.validation_error(),
            Some(TriggerValidationError::EmptySendText)
        );
        editor.edit(RuleEdit::Text("x".into()));
        editor.edit(RuleEdit::SendText);
        assert_eq!(editor.validation_error(), None);
        assert!(editor.submission().is_ok());
    }

    #[test]
    fn save_receipt_preserves_new_changes_and_advances_the_conditional_write() {
        let mut editor = fixture();
        editor.edit(RuleEdit::Connections);
        assert_eq!(
            editor.validation_error(),
            Some(TriggerValidationError::EmptyConnectionScope)
        );
        for id in ["b", "a"] {
            editor.edit(RuleEdit::ToggleConnection(id.into()));
        }
        let submitted = Arc::new(editor.submission().unwrap());
        editor.edit(RuleEdit::OneShot(true));
        editor.saved(submitted.clone());
        assert!(editor.dirty());
        assert!(Arc::ptr_eq(editor.expected().unwrap(), &submitted));
        editor.edit(RuleEdit::OneShot(false));
        assert!(!editor.dirty());
        editor.name.clear();
        assert_eq!(editor.submission(), Err(SaveError::NameRequired));
        editor.edit(RuleEdit::Pattern("changed".into()));
        editor.name = "Renamed".into();
        let saved = editor.submission().unwrap();
        assert_eq!(saved.trigger_document().unwrap().pattern, "changed");
        assert_eq!(saved.name, "Renamed");
    }
}
