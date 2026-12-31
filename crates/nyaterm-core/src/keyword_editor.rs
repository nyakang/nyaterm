mod changes;
pub use changes::RuleChanges;

use crate::KeywordHighlightRule;
use std::collections::HashMap;
#[derive(Debug, PartialEq, Eq)]
pub struct RuleConflict;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordHighlightEditorField {
    Name,
    Patterns,
    ColorDark,
    ColorLight,
    BgDark,
    BgLight,
}

impl KeywordHighlightEditorField {
    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Patterns,
            Self::Patterns => Self::ColorDark,
            Self::ColorDark => Self::BgDark,
            Self::BgDark => Self::ColorLight,
            Self::ColorLight => Self::BgLight,
            Self::BgLight => Self::Name,
        }
    }

    pub fn input_key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Patterns => "patterns",
            Self::ColorDark => "color-dark",
            Self::ColorLight => "color-light",
            Self::BgDark => "bg-dark",
            Self::BgLight => "bg-light",
        }
    }

    pub fn from_input_key(key: &str) -> Option<Self> {
        match key {
            "name" => Some(Self::Name),
            "patterns" => Some(Self::Patterns),
            "color-dark" => Some(Self::ColorDark),
            "color-light" => Some(Self::ColorLight),
            "bg-dark" => Some(Self::BgDark),
            "bg-light" => Some(Self::BgLight),
            _ => None,
        }
    }
}
/// Apply the draft's ordering to a merged rule set. Rules added concurrently
/// (absent from the draft) keep their relative order at the end.
pub fn reorder_merged(
    mut merged: Vec<KeywordHighlightRule>,
    draft: &[KeywordHighlightRule],
) -> Vec<KeywordHighlightRule> {
    let positions: HashMap<&str, usize> = draft
        .iter()
        .enumerate()
        .map(|(index, rule)| (rule.id.as_str(), index))
        .collect();
    merged.sort_by_key(|rule| {
        positions
            .get(rule.id.as_str())
            .copied()
            .unwrap_or(usize::MAX)
    });
    merged
}

/// Three-way merge changes only IDs edited by this draft. Ordering of existing
/// rules is preserved; independently added rules are never discarded.
pub fn merge_rules(
    base: &[KeywordHighlightRule],
    draft: &[KeywordHighlightRule],
    current: &[KeywordHighlightRule],
) -> Result<Vec<KeywordHighlightRule>, RuleConflict> {
    let before: HashMap<&str, &KeywordHighlightRule> =
        base.iter().map(|r| (r.id.as_str(), r)).collect();
    let after: HashMap<&str, &KeywordHighlightRule> =
        draft.iter().map(|r| (r.id.as_str(), r)).collect();
    let now: HashMap<&str, &KeywordHighlightRule> =
        current.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut changes = HashMap::new();
    for id in before.keys().chain(after.keys()) {
        let old = before.get(id).copied();
        let new = after.get(id).copied();
        if old == new {
            continue;
        }
        let latest = now.get(id).copied();
        if latest != old && latest != new {
            return Err(RuleConflict);
        }
        changes.insert(*id, new);
    }
    let mut merged: Vec<KeywordHighlightRule> = Vec::with_capacity(current.len() + draft.len());
    for rule in current {
        match changes.get(rule.id.as_str()) {
            // The draft replaces the rule in place, so the order of the
            // surrounding rules stays untouched.
            Some(Some(replacement)) => merged.push((*replacement).clone()),
            Some(None) => {}
            None => merged.push(rule.clone()),
        }
    }
    for rule in draft {
        // A rule that only exists in the draft is appended.
        if !now.contains_key(rule.id.as_str()) && changes.contains_key(rule.id.as_str()) {
            merged.push(rule.clone());
        }
    }
    Ok(merged)
}

/// Build a session rule from a terminal selection: name is the first non-empty
/// line, patterns are the trimmed non-empty lines.
pub fn prefill_rule_from_text(selection: String) -> Option<KeywordHighlightRule> {
    let lines: Vec<String> = selection
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let name = lines.first().cloned().unwrap_or_default();
    Some(KeywordHighlightRule {
        id: format!("kh-{}", uuid::Uuid::new_v4()),
        name: if name.chars().count() > 40 {
            name.chars().take(40).collect()
        } else {
            name
        },
        patterns: lines.iter().map(|line| regex::escape(line)).collect(),
        color_dark: "#79c0ff".into(),
        color_light: "#0969da".into(),
        bg_color_dark: String::new(),
        bg_color_light: String::new(),
        enabled: true,
        case_sensitive: false,
        whole_word: false,
        use_regex: true,
    })
}

pub fn normalize_popup_color(value: &str) -> String {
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

pub fn parse_popup_swatch(value: &str) -> Option<u32> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    if digits.len() != 6 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}
