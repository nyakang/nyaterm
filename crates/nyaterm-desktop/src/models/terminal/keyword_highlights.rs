//! Session-owned rules survive presentation replacement and window transfers.

use nyaterm_core::models::KeywordHighlightRule;
use std::sync::Arc;

/// The id of the selector that picks the regex engine of the user patterns.
///
/// The settings page and the select handler have to agree on it, because the
/// handler routes the committed value by id.
pub(crate) const KEYWORD_REGEX_ENGINE_SELECT_ID: &str = "settings-keyword-regex-engine";

#[derive(Default)]
pub(crate) struct TerminalSessionHighlightState {
    rules: Arc<Vec<KeywordHighlightRule>>,
}

impl TerminalSessionHighlightState {
    pub(crate) fn rules(&self) -> &[KeywordHighlightRule] {
        &self.rules
    }

    pub(crate) fn snapshot(&self) -> Arc<Vec<KeywordHighlightRule>> {
        Arc::clone(&self.rules)
    }

    pub(crate) fn replace(&mut self, rules: Vec<KeywordHighlightRule>) -> bool {
        if self.rules.as_ref() == &rules {
            return false;
        }
        self.rules = Arc::new(rules);
        true
    }
}
