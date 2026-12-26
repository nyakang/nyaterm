use std::time::{Duration, Instant};

pub(crate) const TYPEAHEAD_TIMEOUT: Duration = Duration::from_millis(700);

#[derive(Default)]
pub(crate) struct FileTypeaheadState {
    query: String,
    last_input: Option<Instant>,
    last_text: Option<String>,
}

impl FileTypeaheadState {
    pub(crate) fn clear(&mut self) {
        self.query.clear();
        self.last_input = None;
        self.last_text = None;
    }

    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    pub(crate) fn push(&mut self, text: &str, now: Instant) -> bool {
        let restarted = self
            .last_input
            .is_none_or(|last| now.duration_since(last) > TYPEAHEAD_TIMEOUT);
        if restarted {
            self.query.clear();
        }
        let normalized = text.to_lowercase();
        let repeated_single_character = !restarted
            && normalized.chars().count() == 1
            && self.last_text.as_deref() == Some(normalized.as_str())
            && self.query == normalized;
        if !repeated_single_character {
            self.query.push_str(&normalized);
        }
        self.last_input = Some(now);
        self.last_text = Some(normalized);
        restarted
    }
}

pub(crate) fn name_matches_prefix(name: &str, query: &str) -> bool {
    name.to_lowercase().starts_with(query)
}

#[cfg(test)]
mod tests {
    use super::{FileTypeaheadState, TYPEAHEAD_TIMEOUT, name_matches_prefix};
    use std::time::{Duration, Instant};

    #[test]
    fn query_accumulates_until_the_timeout() {
        let now = Instant::now();
        let mut state = FileTypeaheadState::default();
        assert!(state.push("A", now));
        assert!(!state.push("b", now + Duration::from_millis(100)));
        assert_eq!(state.query(), "ab");
        assert!(state.push(
            "c",
            now + Duration::from_millis(100) + TYPEAHEAD_TIMEOUT + Duration::from_millis(1)
        ));
        assert_eq!(state.query(), "c");
    }

    #[test]
    fn repeated_character_keeps_prefix_for_cycling() {
        let now = Instant::now();
        let mut state = FileTypeaheadState::default();
        assert!(state.push("a", now));
        assert!(!state.push("a", now + Duration::from_millis(100)));
        assert_eq!(state.query(), "a");
    }

    #[test]
    fn name_matching_is_case_insensitive_and_prefix_based() {
        assert!(name_matches_prefix("Config.yaml", "con"));
        assert!(!name_matches_prefix("my-config.yaml", "con"));
    }
}
