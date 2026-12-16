use std::collections::HashMap;

use serde::Deserialize;

use nyaterm_core::keyword_highlight_matching::keyword_pattern_source;
use nyaterm_core::regex_engine::{CompiledPattern, RegexEnginePolicy, RegexLimits};
use nyaterm_core::{
    KeywordHighlightImportRejection, KeywordHighlightImportResult, KeywordHighlightRule, uuid,
};

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum KeywordHighlightImportFile {
    Config {
        keyword_highlights: Vec<KeywordHighlightRule>,
    },
    Rules(Vec<KeywordHighlightRule>),
}

pub(super) fn parse_keyword_highlight_import(
    raw: &str,
) -> Result<Vec<KeywordHighlightRule>, serde_json::Error> {
    match serde_json::from_str(raw)? {
        KeywordHighlightImportFile::Config { keyword_highlights } => Ok(keyword_highlights),
        KeywordHighlightImportFile::Rules(rules) => Ok(rules),
    }
}

pub(super) fn normalize_keyword_highlight_rule(
    mut rule: KeywordHighlightRule,
) -> Option<KeywordHighlightRule> {
    rule.id = rule.id.trim().to_string();
    rule.name = rule.name.trim().to_string();
    // Keep blank pattern lines for editor drafts (Tauri joins patterns with newlines).
    // Drop completely empty pattern lists only when name is also empty.
    rule.patterns = rule
        .patterns
        .into_iter()
        .map(|pattern| pattern.trim_end().to_string())
        .collect();
    let has_pattern = rule.patterns.iter().any(|p| !p.trim().is_empty());
    if rule.name.is_empty() && !has_pattern {
        return None;
    }
    if rule.name.is_empty() {
        rule.name = "Untitled rule".to_string();
    }
    if rule.color_dark.trim().is_empty() {
        rule.color_dark = "#79c0ff".to_string();
    }
    if rule.color_light.trim().is_empty() {
        rule.color_light = "#0969da".to_string();
    }
    rule.bg_color_dark = rule.bg_color_dark.trim().to_string();
    rule.bg_color_light = rule.bg_color_light.trim().to_string();
    Some(rule)
}

/// Split the imported rules into the ones that compile and the ones that do not.
///
/// A rule whose pattern does not compile on the current engine policy would
/// never match, so it is refused and reported instead of landing in the
/// settings as a dead rule.
pub(super) fn partition_importable_rules(
    rules: Vec<KeywordHighlightRule>,
    policy: RegexEnginePolicy,
) -> (
    Vec<KeywordHighlightRule>,
    Vec<KeywordHighlightImportRejection>,
) {
    let mut accepted = Vec::with_capacity(rules.len());
    let mut rejected = Vec::new();
    for rule in rules {
        match first_rejected_pattern(&rule, policy) {
            Some(rejection) => rejected.push(rejection),
            None => accepted.push(rule),
        }
    }
    (accepted, rejected)
}

/// The first pattern of a rule that the engine policy rejects.
fn first_rejected_pattern(
    rule: &KeywordHighlightRule,
    policy: RegexEnginePolicy,
) -> Option<KeywordHighlightImportRejection> {
    for pattern in &rule.patterns {
        let pattern = pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        let source = keyword_pattern_source(
            pattern,
            rule.case_sensitive,
            rule.whole_word,
            rule.use_regex,
        );
        let Err(error) = CompiledPattern::compile(&source, policy, RegexLimits::highlight()) else {
            continue;
        };
        return Some(KeywordHighlightImportRejection {
            rule_name: rule.name.clone(),
            pattern: pattern.to_string(),
            message: error.message,
            needs_enhanced: error.needs_enhanced,
        });
    }
    None
}

pub(super) fn merge_keyword_highlight_rules(
    existing: &mut Vec<KeywordHighlightRule>,
    imported: Vec<KeywordHighlightRule>,
    policy: RegexEnginePolicy,
) -> KeywordHighlightImportResult {
    let (importable, rejected) = partition_importable_rules(imported, policy);
    let mut imported_rules = 0;
    let mut updated_rules = 0;
    let mut indexes = existing
        .iter()
        .enumerate()
        .filter(|(_, rule)| !rule.id.trim().is_empty())
        .map(|(index, rule)| (rule.id.clone(), index))
        .collect::<HashMap<_, _>>();

    for mut rule in importable
        .into_iter()
        .filter_map(normalize_keyword_highlight_rule)
    {
        if rule.id.is_empty() {
            rule.id = format!("highlight-{}", uuid());
        }
        if let Some(index) = indexes.get(&rule.id).copied() {
            existing[index] = rule;
            updated_rules += 1;
        } else {
            let id = rule.id.clone();
            existing.push(rule);
            indexes.insert(id, existing.len() - 1);
            imported_rules += 1;
        }
    }

    KeywordHighlightImportResult {
        imported_rules,
        updated_rules,
        total_rules: existing.len(),
        skipped_rules: rejected.len(),
        first_rejection: rejected.into_iter().next(),
    }
}

/// The reason an import brought in no rule at all.
///
/// A rejected pattern names the rule it belongs to, so the user can fix the
/// file instead of guessing why the import did nothing.
pub(super) fn keyword_highlight_import_error(result: &KeywordHighlightImportResult) -> String {
    match &result.first_rejection {
        Some(rejection) if rejection.needs_enhanced => format!(
            "Rule \"{}\" needs the enhanced regex engine, which the current engine policy disables: {}",
            rejection.rule_name, rejection.message
        ),
        Some(rejection) => format!(
            "Rule \"{}\" has an invalid pattern: {}",
            rejection.rule_name, rejection.message
        ),
        None => "No valid highlight rules found in import file".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::KeywordHighlightRule;

    use super::{
        keyword_highlight_import_error, merge_keyword_highlight_rules,
        normalize_keyword_highlight_rule, parse_keyword_highlight_import,
    };
    use nyaterm_core::regex_engine::RegexEnginePolicy;

    #[test]
    fn parses_object_and_array_keyword_highlight_imports() {
        let object_rules = parse_keyword_highlight_import(
            r##"{"keyword_highlights":[{"id":"panic","name":"Panic","patterns":["panic"]}]}"##,
        )
        .expect("object import");
        assert_eq!(object_rules.len(), 1);
        assert_eq!(object_rules[0].id, "panic");

        let array_rules = parse_keyword_highlight_import(
            r##"[{"id":"warn","name":"Warn","patterns":["warn"]}]"##,
        )
        .expect("array import");
        assert_eq!(array_rules.len(), 1);
        assert_eq!(array_rules[0].id, "warn");
    }

    #[test]
    fn normalizes_blank_names_and_colors_without_dropping_named_drafts() {
        let normalized = normalize_keyword_highlight_rule(KeywordHighlightRule {
            id: "  id  ".to_string(),
            name: "   ".to_string(),
            patterns: vec!["warn  ".to_string()],
            color_dark: " ".to_string(),
            color_light: String::new(),
            bg_color_dark: String::new(),
            bg_color_light: String::new(),
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
        })
        .expect("rule");

        assert_eq!(normalized.id, "id");
        assert_eq!(normalized.name, "Untitled rule");
        assert_eq!(normalized.patterns, vec!["warn".to_string()]);
        assert_eq!(normalized.color_dark, "#79c0ff");
        assert_eq!(normalized.color_light, "#0969da");

        assert!(
            normalize_keyword_highlight_rule(KeywordHighlightRule {
                id: String::new(),
                name: String::new(),
                patterns: vec![" ".to_string()],
                color_dark: String::new(),
                color_light: String::new(),
                bg_color_dark: String::new(),
                bg_color_light: String::new(),
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
            })
            .is_none()
        );
    }

    #[test]
    fn merge_updates_existing_ids_and_imports_new_rules() {
        let mut existing = vec![KeywordHighlightRule {
            id: "panic".to_string(),
            name: "Panic".to_string(),
            patterns: vec!["panic".to_string()],
            ..KeywordHighlightRule::default()
        }];
        let result = merge_keyword_highlight_rules(
            &mut existing,
            vec![
                KeywordHighlightRule {
                    id: "panic".to_string(),
                    name: "Panic Updated".to_string(),
                    patterns: vec!["fatal".to_string()],
                    ..KeywordHighlightRule::default()
                },
                KeywordHighlightRule {
                    name: "Deploy".to_string(),
                    patterns: vec!["deploy".to_string()],
                    ..KeywordHighlightRule::default()
                },
            ],
            RegexEnginePolicy::Auto,
        );

        assert_eq!(result.imported_rules, 1);
        assert_eq!(result.updated_rules, 1);
        assert_eq!(result.total_rules, 2);
        assert_eq!(existing[0].name, "Panic Updated");
        assert!(existing[1].id.starts_with("highlight-"));
        assert_eq!(result.skipped_rules, 0);
        assert!(result.first_rejection.is_none());
    }

    #[test]
    fn a_rule_that_does_not_compile_is_skipped_and_reported() {
        let mut existing = Vec::new();
        let result = merge_keyword_highlight_rules(
            &mut existing,
            vec![KeywordHighlightRule {
                id: "look".to_string(),
                name: "Look behind".to_string(),
                patterns: vec!["(?<=ERROR )\\w+".to_string()],
                use_regex: true,
                ..KeywordHighlightRule::default()
            }],
            RegexEnginePolicy::LinearOnly,
        );

        assert_eq!(result.imported_rules, 0);
        assert_eq!(result.updated_rules, 0);
        assert_eq!(result.skipped_rules, 1);
        assert!(existing.is_empty(), "a dead rule stays out of the settings");
        let rejection = result.first_rejection.expect("the reason is reported");
        assert_eq!(rejection.rule_name, "Look behind");
        assert_eq!(rejection.pattern, "(?<=ERROR )\\w+");
        assert!(rejection.needs_enhanced);
    }

    #[test]
    fn the_enhanced_engine_accepts_the_same_rule() {
        let mut existing = Vec::new();
        let result = merge_keyword_highlight_rules(
            &mut existing,
            vec![KeywordHighlightRule {
                id: "look".to_string(),
                name: "Look behind".to_string(),
                patterns: vec!["(?<=ERROR )\\w+".to_string()],
                use_regex: true,
                ..KeywordHighlightRule::default()
            }],
            RegexEnginePolicy::Auto,
        );

        assert_eq!(result.imported_rules, 1);
        assert_eq!(result.skipped_rules, 0);
        assert_eq!(existing.len(), 1);
    }

    #[test]
    fn a_literal_pattern_is_never_skipped() {
        let mut existing = Vec::new();
        let result = merge_keyword_highlight_rules(
            &mut existing,
            vec![KeywordHighlightRule {
                id: "literal".to_string(),
                name: "Literal".to_string(),
                patterns: vec!["[".to_string()],
                use_regex: false,
                ..KeywordHighlightRule::default()
            }],
            RegexEnginePolicy::LinearOnly,
        );

        assert_eq!(result.imported_rules, 1);
        assert_eq!(result.skipped_rules, 0);
    }

    #[test]
    fn the_import_error_names_the_rule_that_blocked_the_import() {
        let mut existing = Vec::new();
        let result = merge_keyword_highlight_rules(
            &mut existing,
            vec![KeywordHighlightRule {
                id: "look".to_string(),
                name: "Look behind".to_string(),
                patterns: vec!["(?<=ERROR )\\w+".to_string()],
                use_regex: true,
                ..KeywordHighlightRule::default()
            }],
            RegexEnginePolicy::LinearOnly,
        );
        let message = keyword_highlight_import_error(&result);
        assert!(message.contains("Look behind"), "{message}");
        assert!(message.contains("enhanced regex engine"), "{message}");
    }
}
