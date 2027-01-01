//! settings keyword_highlights state and transitions.

use super::SettingsFeatureState;
use crate::features::local_form::LocalForm;
use crate::features::text_inputs::TextInputSetup;
use crate::models::KeywordHighlightEditorField;
use crate::models::KeywordMatchOption;
use gpui::{Context, Entity, FocusHandle};
use nyaterm_core::regex_engine::RegexEnginePolicy;
use nyaterm_core::{KeywordHighlightConfig, KeywordHighlightRule};
use nyaterm_i18n::t;
use nyaterm_ui::NyaInputState;
use std::sync::Arc;

pub(super) struct KeywordHighlightSettingsState {
    pub(super) inputs: LocalForm,
    pub(super) expanded_id: Option<String>,
    pub(super) edit_id: Option<String>,
    pub(super) edit_field: KeywordHighlightEditorField,
    pub(super) focus: FocusHandle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::features) struct KeywordHighlightPresentationState {
    pub expanded_id: Option<String>,
    pub edit_id: Option<String>,
    pub edit_field: KeywordHighlightEditorField,
}

impl KeywordHighlightPresentationState {
    pub(in crate::features) fn input_id(
        rule_id: &str,
        field: KeywordHighlightEditorField,
    ) -> String {
        format!("keyword.highlight.{rule_id}.{}", field.input_key())
    }
}

impl SettingsFeatureState {
    pub(in crate::features) fn active_keyword_rule_id(&self) -> Option<&str> {
        // Adding a row starts an explicit edit even before highlighting is enabled.
        // Disabling highlighting ends that edit and releases the form.
        self.keyword_highlights
            .expanded_id
            .as_deref()
            .filter(|_| self.keyword_config.enabled || self.keyword_highlights.edit_id.is_some())
    }

    pub(in crate::features) fn keyword_inputs(&self) -> &LocalForm {
        &self.keyword_highlights.inputs
    }

    pub(in crate::features) fn close_keyword_row(&mut self) {
        self.keyword_highlights.inputs = LocalForm::default();
        self.keyword_highlights.expanded_id = None;
        self.keyword_highlights.edit_id = None;
    }

    pub(in crate::features) fn keyword_input<T: 'static>(
        &mut self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        changed: fn(&mut T, &str, KeywordHighlightEditorField, &str, &mut Context<T>),
        cx: &mut Context<T>,
    ) -> Option<Entity<NyaInputState>> {
        use KeywordHighlightEditorField as Field;
        if self.active_keyword_rule_id() != Some(rule_id) {
            return None;
        }
        let id = KeywordHighlightPresentationState::input_id(rule_id, field);
        if let Some(input) = self.keyword_highlights.inputs.field(&id) {
            return Some(input);
        }
        let rule = self
            .keyword_config
            .rules
            .iter()
            .find(|rule| rule.id == rule_id)?;
        let patterns;
        let (seed, setup) = match field {
            Field::Name => (
                rule.name.as_str(),
                TextInputSetup::placeholder(t!("settings.keywordHighlightNewRule")),
            ),
            Field::Patterns => {
                patterns = rule.patterns.join("\n");
                (patterns.as_str(), TextInputSetup::multi_line(""))
            }
            _ => (
                nyaterm_ui::keyword_editor::KeywordColorPickerControls::color_of(rule, field),
                TextInputSetup::placeholder("#rrggbb"),
            ),
        };
        let rule_id = rule_id.to_owned();
        Some(self.keyword_highlights.inputs.input(
            id.into(),
            seed,
            setup,
            move |owner, value, cx| {
                changed(owner, &rule_id, field, value, cx);
            },
            cx,
        ))
    }

    pub(in crate::features) fn keyword_config(&self) -> &KeywordHighlightConfig {
        &self.keyword_config
    }
    pub(in crate::features) fn keyword_config_snapshot(&self) -> Arc<KeywordHighlightConfig> {
        self.keyword_config.clone()
    }
    pub(in crate::features) fn replace_keyword_config(&mut self, config: KeywordHighlightConfig) {
        self.reconcile_keyword_inputs(&config.rules, config.enabled);
        self.keyword_config = Arc::new(config);
    }
    fn reconcile_keyword_inputs(&mut self, rules: &[KeywordHighlightRule], enabled: bool) {
        let Some(id) = self.keyword_highlights.expanded_id.as_ref() else {
            return;
        };
        let Some(next) = rules.iter().find(|rule| rule.id == *id) else {
            self.close_keyword_row();
            return;
        };
        if !enabled || self.keyword_config.rules.iter().find(|rule| rule.id == *id) != Some(next) {
            self.keyword_highlights.inputs = LocalForm::default();
            self.clear_keyword_highlight_edit();
        }
    }

    pub(in crate::features) fn toggle_keyword_highlights(&mut self) -> bool {
        Arc::make_mut(&mut self.keyword_config).enabled = !self.keyword_config.enabled;
        if !self.keyword_config.enabled {
            self.keyword_highlights.inputs = LocalForm::default();
            self.clear_keyword_highlight_edit();
        }
        self.keyword_config.enabled
    }

    /// Set which engines a user pattern may use.
    pub(in crate::features) fn set_keyword_engine_policy(
        &mut self,
        policy: RegexEnginePolicy,
    ) -> bool {
        if self.keyword_config.engine_policy == policy {
            return false;
        }
        Arc::make_mut(&mut self.keyword_config).engine_policy = policy;
        true
    }
    pub(in crate::features) fn toggle_keyword_highlight_builtin(&mut self, rule_id: String) {
        let enabled = self
            .keyword_config
            .builtin_rules
            .get(&rule_id)
            .copied()
            .unwrap_or(true);
        Arc::make_mut(&mut self.keyword_config)
            .builtin_rules
            .insert(rule_id, !enabled);
    }
    pub(in crate::features) fn toggle_keyword_highlight_rule(&mut self, rule_id: &str) -> bool {
        let Some(rule) = Arc::make_mut(&mut self.keyword_config)
            .rules
            .iter_mut()
            .find(|rule| rule.id == rule_id)
        else {
            return false;
        };
        rule.enabled = !rule.enabled;
        true
    }
    /// Write a colour field (text or background, dark or light) of a rule.
    pub(in crate::features) fn set_keyword_highlight_rule_color_field(
        &mut self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        color: String,
    ) -> bool {
        let Some(rule) = Arc::make_mut(&mut self.keyword_config)
            .rules
            .iter_mut()
            .find(|rule| rule.id == rule_id)
        else {
            return false;
        };
        match field {
            KeywordHighlightEditorField::ColorDark => rule.color_dark = color,
            KeywordHighlightEditorField::ColorLight => rule.color_light = color,
            KeywordHighlightEditorField::BgDark => rule.bg_color_dark = color,
            KeywordHighlightEditorField::BgLight => rule.bg_color_light = color,
            _ => return false,
        }
        true
    }
    pub(in crate::features) fn apply_keyword_highlight_rule_input(
        &mut self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        text: String,
    ) -> bool {
        let Some(rule) = Arc::make_mut(&mut self.keyword_config)
            .rules
            .iter_mut()
            .find(|rule| rule.id == rule_id)
        else {
            return false;
        };
        match field {
            KeywordHighlightEditorField::Name => rule.name = text,
            KeywordHighlightEditorField::Patterns => {
                rule.patterns = text.split('\n').map(ToOwned::to_owned).collect();
            }
            KeywordHighlightEditorField::ColorDark => rule.color_dark = text,
            KeywordHighlightEditorField::ColorLight => rule.color_light = text,
            KeywordHighlightEditorField::BgDark => rule.bg_color_dark = text,
            KeywordHighlightEditorField::BgLight => rule.bg_color_light = text,
        }
        self.begin_keyword_highlight_edit(rule_id.to_string(), field);
        true
    }
    /// Toggle one of the matching options of a rule and report the new state.
    ///
    /// `None` means the rule does not exist.
    pub(in crate::features) fn toggle_keyword_highlight_rule_match_option(
        &mut self,
        rule_id: &str,
        option: KeywordMatchOption,
    ) -> Option<bool> {
        let rule = Arc::make_mut(&mut self.keyword_config)
            .rules
            .iter_mut()
            .find(|rule| rule.id == rule_id)?;
        let enabled = !option.is_enabled(rule);
        option.apply(rule, enabled);
        Some(enabled)
    }
    /// Toggle field-level highlighting for recognised command output.
    pub(in crate::features) fn toggle_line_role_highlights(&mut self) -> Option<bool> {
        if !self.keyword_config.enabled {
            return None;
        }
        self.summary.ui_highlight_line_roles = !self.summary.ui_highlight_line_roles;
        Some(self.summary.ui_highlight_line_roles)
    }
    pub(in crate::features) fn keyword_highlight_presentation(
        &self,
    ) -> KeywordHighlightPresentationState {
        KeywordHighlightPresentationState {
            expanded_id: self.keyword_highlights.expanded_id.clone(),
            edit_id: self.keyword_highlights.edit_id.clone(),
            edit_field: self.keyword_highlights.edit_field,
        }
    }
    pub(in crate::features) fn keyword_highlight_focus(&self) -> &FocusHandle {
        &self.keyword_highlights.focus
    }
    pub(in crate::features) fn clear_keyword_highlight_edit(&mut self) {
        self.keyword_highlights.edit_id = None;
    }
    pub(in crate::features) fn toggle_keyword_highlight_expanded(
        &mut self,
        rule_id: String,
    ) -> Option<String> {
        let previous = self.keyword_highlights.expanded_id.take();
        self.close_keyword_row();
        if previous.as_ref() != Some(&rule_id) {
            self.keyword_highlights.expanded_id = Some(rule_id);
        }
        previous
    }
    pub(in crate::features) fn begin_keyword_highlight_edit(
        &mut self,
        rule_id: String,
        field: KeywordHighlightEditorField,
    ) {
        if self.keyword_highlights.expanded_id.as_ref() != Some(&rule_id) {
            self.close_keyword_row();
            self.keyword_highlights.expanded_id = Some(rule_id.clone());
        }
        self.keyword_highlights.edit_id = Some(rule_id);
        self.keyword_highlights.edit_field = field;
    }
    pub(super) fn remove_keyword_highlight_rule_reference(&mut self, rule_id: &str) {
        if self.keyword_highlights.expanded_id.as_deref() == Some(rule_id) {
            self.close_keyword_row();
        }
    }
    pub(in crate::features) fn remove_keyword_highlight_rule(&mut self, rule_id: &str) -> bool {
        let previous_len = self.keyword_config.rules.len();
        Arc::make_mut(&mut self.keyword_config)
            .rules
            .retain(|rule| rule.id != rule_id);
        if self.keyword_config.rules.len() == previous_len {
            return false;
        }
        self.remove_keyword_highlight_rule_reference(rule_id);
        true
    }
    pub(in crate::features) fn add_keyword_highlight_rule(&mut self, rule: KeywordHighlightRule) {
        let id = rule.id.clone();
        Arc::make_mut(&mut self.keyword_config).rules.push(rule);
        self.begin_keyword_highlight_edit(id, KeywordHighlightEditorField::Name);
    }
    /// Replace the whole set of global custom rules (used by the popup editor).
    pub(in crate::features) fn replace_keyword_highlight_rules(
        &mut self,
        rules: Vec<KeywordHighlightRule>,
    ) {
        self.reconcile_keyword_inputs(&rules, self.keyword_config.enabled);
        Arc::make_mut(&mut self.keyword_config).rules = rules;
    }
}
