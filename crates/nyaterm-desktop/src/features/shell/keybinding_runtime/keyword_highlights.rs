use nyaterm_i18n::t;

use gpui::{Context, KeyDownEvent, PathPromptOptions, SharedString, Window};
use nyaterm_core::KeywordHighlightRule;
use nyaterm_core::regex_engine::RegexEnginePolicy;
use nyaterm_store::StoreDomain;
use std::io::Read as _;

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};
use crate::models::{KeywordHighlightEditorField, KeywordHighlightPathPromptResult};

const MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES: u64 = 4 * 1024 * 1024;

impl NyaTermApp {
    pub(in crate::features) fn toggle_keyword_highlights(&mut self, cx: &mut Context<Self>) {
        let enabled = self.settings.toggle_keyword_highlights();
        if !enabled {
            self.settings.clear_keyword_highlight_edit();
            self.forget_text_inputs("keyword.highlight.");
        }
        self.save_keyword_highlights(cx);
    }

    /// Toggle the line-role highlighter from Settings → Terminal → Keyword highlights.
    pub(in crate::features) fn toggle_line_role_highlights(&mut self, cx: &mut Context<Self>) {
        let Some(enabled) = self.settings.toggle_line_role_highlights() else {
            return;
        };
        // Open terminals compiled the flag into their highlighter, so push the
        // new value to them instead of waiting for the session to be reopened.
        self.terminal.apply_line_role_highlighting(enabled, cx);
        self.invalidate_paint_theme_caches();
        self.save_appearance_settings(cx);
    }

    /// Set which engines a user pattern may use.
    ///
    /// The policy decides which patterns compile at all, so the open terminals
    /// have to hear about the change.
    pub(in crate::features) fn set_keyword_engine_policy(
        &mut self,
        policy: RegexEnginePolicy,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.set_keyword_engine_policy(policy) {
            return;
        }
        self.save_keyword_highlights(cx);
    }

    pub(in crate::features) fn save_keyword_highlights(&mut self, cx: &mut Context<Self>) {
        self.invalidate_paint_theme_caches();
        self.refresh_visible_terminal_surfaces(cx);
        self.settings.mark_keyword_persistence_dirty();
        if self.defer_settings_persistence(cx) {
            return;
        }
        let config = self.settings.keyword_config().clone();
        let submitted = config.clone();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.save_keyword_highlights(&config)
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok(config) => {
                        // A completion must not overwrite edits made after submission.
                        if this.settings.keyword_config() != &submitted {
                            return;
                        }
                        this.settings.replace_keyword_config(config.clone());
                        this.settings.finish_keyword_persistence(&config);
                        this.settings
                            .update_store_status("keyword highlight settings saved", true);
                    }
                    Err(error) => this.settings.update_store_status(
                        format!("keyword highlight settings save failed: {error}"),
                        false,
                    ),
                }
                this.shell
                    .set_status(this.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn prompt_keyword_highlight_import(&mut self, cx: &mut Context<Self>) {
        if self.block_import_for_settings_draft(cx) {
            return;
        }
        if !self.settings.begin_keyword_highlight_path_prompt() {
            self.shell
                .set_status(t!("settings.keywordHighlightImporting").to_string());
            cx.notify();
            return;
        }
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("settings.keywordHighlightImportTitle").to_string(),
            )),
        };
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status(t!("settings.keywordHighlightImportTitle").to_string());
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => {
                        let task = scheduler.submit_task("keyword-highlight-import", move |_| {
                            match read_keyword_highlight_import_text(&path) {
                                Ok(raw) => match store
                                    .request_mutation_fn(StoreDomain::Settings, move |database| {
                                        database.import_keyword_highlights_json(&raw)
                                    }) {
                                    Ok((config, result)) => {
                                        KeywordHighlightPathPromptResult::Imported {
                                            config,
                                            imported_rules: result.imported_rules,
                                            updated_rules: result.updated_rules,
                                            total_rules: result.total_rules,
                                            skipped_rules: result.skipped_rules,
                                            first_rejection: result.first_rejection,
                                        }
                                    }
                                    Err(error) => {
                                        KeywordHighlightPathPromptResult::Failed(error.to_string())
                                    }
                                },
                                Err(error) => {
                                    KeywordHighlightPathPromptResult::Failed(error.to_string())
                                }
                            }
                        });
                        await_blocking_job(task)
                            .await
                            .unwrap_or_else(KeywordHighlightPathPromptResult::Failed)
                    }
                    None => KeywordHighlightPathPromptResult::Cancelled,
                },
                Ok(Ok(None)) => KeywordHighlightPathPromptResult::Cancelled,
                Ok(Err(error)) => KeywordHighlightPathPromptResult::Failed(error.to_string()),
                Err(_) => KeywordHighlightPathPromptResult::Closed,
            };
            let _ = this.update(cx, |this, cx| {
                this.apply_keyword_highlight_import_result(result, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_keyword_highlight_import_result(
        &mut self,
        result: KeywordHighlightPathPromptResult,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.finish_keyword_highlight_path_prompt() {
            return;
        }
        match result {
            KeywordHighlightPathPromptResult::Imported {
                config,
                imported_rules,
                updated_rules,
                total_rules,
                skipped_rules,
                first_rejection,
            } => {
                // Adopt the persisted rules and their draft baseline together (#1449).
                self.settings.adopt_imported_keyword_config(config);
                self.invalidate_paint_theme_caches();
                self.refresh_visible_terminal_surfaces(cx);
                self.forget_text_inputs("keyword.highlight.");
                self.request_settings_panel_refresh(cx);
                let mut status = t!(
                    "settings.keywordHighlightImportSuccess",
                    imported = imported_rules,
                    updated = updated_rules,
                    total = total_rules
                )
                .to_string();
                if skipped_rules > 0 {
                    status.push(' ');
                    status.push_str(&t!(
                        "settings.keywordHighlightImportSkipped",
                        count = skipped_rules
                    ));
                    if let Some(rejection) = first_rejection {
                        let reason = if rejection.needs_enhanced {
                            t!("terminalCtx.invalidRulePatternNeedsEnhanced")
                        } else {
                            t!("settings.keywordHighlightInvalidRegex")
                        };
                        status.push_str(&format!(" ({} — {reason})", rejection.rule_name));
                    }
                }
                self.shell.set_status(status);
                self.settings
                    .update_store_status(self.shell.status().to_string(), true);
            }
            KeywordHighlightPathPromptResult::Cancelled
            | KeywordHighlightPathPromptResult::Closed => {
                self.shell
                    .set_status(t!("settings.keywordHighlightImportCancelled").to_string());
            }
            KeywordHighlightPathPromptResult::Failed(error) => {
                self.shell.set_status(
                    t!("settings.keywordHighlightImportFailed", error = error).to_string(),
                );
                self.settings
                    .update_store_status(self.shell.status().to_string(), false);
            }
        }
    }

    pub(in crate::features) fn toggle_keyword_highlight_builtin(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_keyword_highlight_builtin(rule_id);
        self.save_keyword_highlights(cx);
    }

    pub(in crate::features) fn toggle_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.settings.toggle_keyword_highlight_rule(&rule_id) {
            self.save_keyword_highlights(cx);
        }
    }

    /// Build the four inputs an opened keyword row draws.
    ///
    /// The row is the reveal boundary, so it is where they are created; the row's
    /// render only looks them up.
    pub(in crate::features) fn ensure_keyword_highlight_inputs(
        &mut self,
        rule_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(rule) = self
            .settings
            .keyword_config()
            .rules
            .iter()
            .find(|rule| rule.id == rule_id)
            .cloned()
        else {
            return;
        };
        for (field, value, setup) in [
            (
                KeywordHighlightEditorField::Name,
                rule.name.clone(),
                TextInputSetup::placeholder(t!("settings.keywordHighlightNewRule")),
            ),
            (
                KeywordHighlightEditorField::Patterns,
                rule.patterns.join("\n"),
                TextInputSetup::multi_line(""),
            ),
            (
                KeywordHighlightEditorField::ColorDark,
                rule.color_dark.clone(),
                TextInputSetup::placeholder("#rrggbb"),
            ),
            (
                KeywordHighlightEditorField::ColorLight,
                rule.color_light.clone(),
                TextInputSetup::placeholder("#rrggbb"),
            ),
        ] {
            let id = Self::keyword_highlight_text_input_id(rule_id, field);
            self.ensure_text_input(id, &value, setup, cx);
        }
    }

    pub(in crate::features) fn expand_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        for forgotten_id in self
            .settings
            .toggle_keyword_highlight_expanded(rule_id.clone())
        {
            self.forget_text_inputs(&keyword_highlight_text_input_prefix(&forgotten_id));
        }
        // Opening a row is what reveals its four fields, so it is what builds them.
        // A row that just closed forgot its inputs above, and re-opening rebuilds.
        if self
            .settings
            .keyword_highlight_presentation()
            .expanded_id
            .as_deref()
            == Some(rule_id.as_str())
        {
            self.ensure_keyword_highlight_inputs(&rule_id, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn add_keyword_highlight_rule(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = format!(
            "kh-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        self.settings
            .add_keyword_highlight_rule(KeywordHighlightRule {
                id: id.clone(),
                name: "New rule".to_string(),
                patterns: Vec::new(),
                color_dark: "#79c0ff".to_string(),
                color_light: "#0969da".to_string(),
                bg_color_dark: String::new(),
                bg_color_light: String::new(),
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
            });
        self.ensure_keyword_highlight_inputs(&id, cx);
        let input = self.text_input(
            keyword_highlight_text_input_id(&id, KeywordHighlightEditorField::Name),
            "New rule",
            TextInputSetup::placeholder(t!("settings.keywordHighlightNewRule")),
            cx,
        );
        window.focus(&input.read(cx).focus_handle(), cx);
        self.save_keyword_highlights(cx);
    }

    pub(in crate::features) fn remove_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.remove_keyword_highlight_rule(&rule_id) {
            return;
        }
        self.forget_text_inputs(&keyword_highlight_text_input_prefix(&rule_id));
        self.save_keyword_highlights(cx);
    }

    /// Set a text or background colour of a custom rule from a colour picker.
    /// An empty value clears a background but falls back to the default text colour.
    pub(in crate::features) fn set_keyword_highlight_rule_color_field(
        &mut self,
        rule_id: String,
        field: KeywordHighlightEditorField,
        color: &str,
        cx: &mut Context<Self>,
    ) {
        let is_background = matches!(
            field,
            KeywordHighlightEditorField::BgDark | KeywordHighlightEditorField::BgLight
        );
        let color = if color.trim().is_empty() {
            if is_background {
                String::new()
            } else {
                let dark = matches!(field, KeywordHighlightEditorField::ColorDark);
                if dark { "#79c0ff" } else { "#0969da" }.to_string()
            }
        } else {
            normalize_keyword_highlight_color(color)
        };
        if self
            .settings
            .set_keyword_highlight_rule_color_field(&rule_id, field, color.clone())
        {
            if !is_background {
                self.reset_text_input(
                    &keyword_highlight_text_input_id(&rule_id, field),
                    &color,
                    cx,
                );
            }
            self.save_keyword_highlights(cx);
        }
    }

    pub(in crate::features) fn focus_keyword_highlight_field(
        &mut self,
        rule_id: String,
        field: KeywordHighlightEditorField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self
            .settings
            .keyword_config()
            .rules
            .iter()
            .find(|rule| rule.id == rule_id)
            .map(|rule| match field {
                KeywordHighlightEditorField::Name => rule.name.clone(),
                KeywordHighlightEditorField::Patterns => rule.patterns.join("\n"),
                KeywordHighlightEditorField::ColorDark => rule.color_dark.clone(),
                KeywordHighlightEditorField::ColorLight => rule.color_light.clone(),
                KeywordHighlightEditorField::BgDark => rule.bg_color_dark.clone(),
                KeywordHighlightEditorField::BgLight => rule.bg_color_light.clone(),
            })
            .unwrap_or_default();
        let setup = match field {
            KeywordHighlightEditorField::Name => {
                TextInputSetup::placeholder(t!("settings.keywordHighlightNewRule"))
            }
            KeywordHighlightEditorField::Patterns => TextInputSetup::multi_line(""),
            KeywordHighlightEditorField::ColorDark
            | KeywordHighlightEditorField::ColorLight
            | KeywordHighlightEditorField::BgDark
            | KeywordHighlightEditorField::BgLight => TextInputSetup::placeholder("#rrggbb"),
        };
        let input = self.text_input(
            keyword_highlight_text_input_id(&rule_id, field),
            &value,
            setup,
            cx,
        );
        self.settings.begin_keyword_highlight_edit(rule_id, field);
        window.focus(&input.read(cx).focus_handle(), cx);
        cx.notify();
    }

    pub(in crate::features) fn handle_keyword_highlight_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let interaction = self.settings.keyword_highlight_presentation();
        let Some(rule_id) = interaction.edit_id else {
            return false;
        };
        let field = interaction.edit_field;
        match event.keystroke.key.as_str() {
            "escape" => {
                self.settings.clear_keyword_highlight_edit();
                window.focus(self.settings.keyword_highlight_focus(), cx);
                self.shell
                    .set_status("keyword rule edit cancelled".to_string());
                cx.notify();
            }
            "tab" => {
                self.focus_keyword_highlight_field(rule_id, field.next(), window, cx);
            }
            "enter" if field == KeywordHighlightEditorField::Name => {
                self.focus_keyword_highlight_field(
                    rule_id,
                    KeywordHighlightEditorField::Patterns,
                    window,
                    cx,
                );
            }
            "enter" => {
                self.settings.clear_keyword_highlight_edit();
                window.focus(self.settings.keyword_highlight_focus(), cx);
                self.save_keyword_highlights(cx);
            }
            _ => return false,
        }
        true
    }

    pub(in crate::features) fn apply_keyword_highlight_input(
        &mut self,
        field_id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some((rule_id, field)) = parse_keyword_highlight_text_input_id(field_id) else {
            return;
        };
        let normalized_color = matches!(
            field,
            KeywordHighlightEditorField::ColorDark | KeywordHighlightEditorField::ColorLight
        )
        .then(|| normalize_keyword_highlight_color(&text));
        let value = normalized_color.clone().unwrap_or(text);
        if !self
            .settings
            .apply_keyword_highlight_rule_input(rule_id, field, value)
        {
            return;
        }
        if let Some(color) = normalized_color {
            self.reset_text_input(&keyword_highlight_text_input_id(rule_id, field), &color, cx);
        }
        self.save_keyword_highlights(cx);
    }

    pub(in crate::features) fn keyword_highlight_text_input_id(
        rule_id: &str,
        field: KeywordHighlightEditorField,
    ) -> String {
        keyword_highlight_text_input_id(rule_id, field)
    }
}

fn keyword_highlight_text_input_id(rule_id: &str, field: KeywordHighlightEditorField) -> String {
    format!("keyword.highlight.{rule_id}.{}", field.input_key())
}

fn keyword_highlight_text_input_prefix(rule_id: &str) -> String {
    format!("keyword.highlight.{rule_id}.")
}

fn parse_keyword_highlight_text_input_id(
    field_id: &str,
) -> Option<(&str, KeywordHighlightEditorField)> {
    let (rule_id, field) = field_id.rsplit_once('.')?;
    if rule_id.is_empty() {
        return None;
    }
    Some((rule_id, KeywordHighlightEditorField::from_input_key(field)?))
}

fn normalize_keyword_highlight_color(value: &str) -> String {
    let value = value.trim();
    let digits = value.strip_prefix('#').unwrap_or(value);
    let mut normalized = String::from("#");
    normalized.extend(
        digits
            .chars()
            .filter(char::is_ascii_hexdigit)
            .take(6)
            .map(|ch| ch.to_ascii_lowercase()),
    );
    normalized
}

fn read_keyword_highlight_import_text(path: &std::path::Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES {
        return Err(format!(
            "import file is too large to import ({} bytes > {} bytes)",
            bytes.len(),
            MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES
        ));
    }
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES, normalize_keyword_highlight_color,
        parse_keyword_highlight_text_input_id, read_keyword_highlight_import_text,
    };
    use crate::models::KeywordHighlightEditorField;

    #[test]
    fn parses_keyword_highlight_rule_ids_containing_dots() {
        assert_eq!(
            parse_keyword_highlight_text_input_id("custom.rule.color-dark"),
            Some(("custom.rule", KeywordHighlightEditorField::ColorDark))
        );
    }

    #[test]
    fn rejects_invalid_keyword_highlight_text_input_ids() {
        for field_id in ["rule", ".name", "rule.unknown"] {
            assert_eq!(parse_keyword_highlight_text_input_id(field_id), None);
        }
    }

    #[test]
    fn normalizes_progressive_keyword_highlight_colors() {
        assert_eq!(normalize_keyword_highlight_color("A2-c4_FF9"), "#a2c4ff");
        assert_eq!(normalize_keyword_highlight_color(""), "#");
    }

    #[test]
    fn keyword_highlight_import_rejects_a_file_that_grows_after_open() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(
            temp.path(),
            vec![b'x'; MAX_KEYWORD_HIGHLIGHT_IMPORT_BYTES as usize + 1],
        )
        .unwrap();
        let error = read_keyword_highlight_import_text(temp.path()).unwrap_err();
        assert!(error.contains("too large"));
    }
}
