//! Editor diagnostics use the same normalization and the same engine as the
//! runtime matcher.

use nyaterm_core::regex_engine::{
    CompiledPattern, RegexEngineKind, RegexEnginePolicy, RegexLimits,
};

use super::matching::keyword_pattern_source;

/// A one-based pattern line and its regex compiler diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordPatternDiagnostic {
    pub line: usize,
    /// The complaint of the engine that rejected the pattern.
    pub message: String,
    /// The pattern only compiles on the enhanced engine, which the current
    /// policy disables. The caller adds the explanation in its own language.
    pub needs_enhanced: bool,
}

/// The engine that accepts a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeywordPatternEngine {
    pub line: usize,
    pub engine: RegexEngineKind,
}

/// Check the patterns of a rule against the same options the runtime matcher
/// uses.
///
/// A pattern that is not a regular expression matches literally, so it never
/// produces a diagnostic.
pub fn validate_keyword_highlight_patterns(
    patterns: &[String],
    case_sensitive: bool,
    whole_word: bool,
    use_regex: bool,
    policy: RegexEnginePolicy,
) -> Vec<KeywordPatternDiagnostic> {
    patterns
        .iter()
        .enumerate()
        .filter_map(|(index, pattern)| {
            let source = pattern_source(pattern, case_sensitive, whole_word, use_regex)?;
            match compile(&source, policy) {
                Ok(_) => None,
                Err(error) => Some(KeywordPatternDiagnostic {
                    line: index + 1,
                    message: error.message,
                    needs_enhanced: error.needs_enhanced,
                }),
            }
        })
        .collect()
}

/// The engine that accepts every pattern of a rule.
///
/// The rule editor uses this to mark the patterns that need the enhanced
/// engine, so a user can tell a pattern that works from one that silently
/// stays unhighlighted.
pub fn keyword_pattern_engines(
    patterns: &[String],
    case_sensitive: bool,
    whole_word: bool,
    use_regex: bool,
    policy: RegexEnginePolicy,
) -> Vec<KeywordPatternEngine> {
    patterns
        .iter()
        .enumerate()
        .filter_map(|(index, pattern)| {
            let source = pattern_source(pattern, case_sensitive, whole_word, use_regex)?;
            compile(&source, policy)
                .ok()
                .map(|compiled| KeywordPatternEngine {
                    line: index + 1,
                    engine: compiled.kind(),
                })
        })
        .collect()
}

/// The regular expression source of a pattern line.
///
/// A blank line carries no pattern, so it has neither a diagnostic nor an
/// engine.
fn pattern_source(
    pattern: &str,
    case_sensitive: bool,
    whole_word: bool,
    use_regex: bool,
) -> Option<String> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return None;
    }
    Some(keyword_pattern_source(
        pattern,
        case_sensitive,
        whole_word,
        use_regex,
    ))
}

/// Compile a pattern with the policy of the caller.
fn compile(
    source: &str,
    policy: RegexEnginePolicy,
) -> Result<CompiledPattern, nyaterm_core::regex_engine::PatternError> {
    CompiledPattern::compile(source, policy, RegexLimits::highlight())
}

#[cfg(test)]
mod tests {
    use super::{keyword_pattern_engines, validate_keyword_highlight_patterns};
    use nyaterm_core::regex_engine::{RegexEngineKind, RegexEnginePolicy};

    #[test]
    fn diagnostics_keep_blank_line_offsets_and_accept_runtime_case_flags() {
        let patterns = ["", "(?-i)ERROR", "[", "(?i)warning", "中文"].map(str::to_string);
        let errors = validate_keyword_highlight_patterns(
            &patterns,
            false,
            false,
            true,
            RegexEnginePolicy::Auto,
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].line, 3);
        assert!(!errors[0].message.is_empty());
        assert!(
            !errors[0].needs_enhanced,
            "a broken pattern needs no other engine"
        );
    }

    #[test]
    fn escaped_terminal_selections_are_valid_literal_patterns() {
        for text in ["192.168.1.1", "[ERROR]", "[", r"C:\work\file", "中文(a+b)"] {
            let pattern = regex::escape(text);
            assert!(
                validate_keyword_highlight_patterns(
                    std::slice::from_ref(&pattern),
                    false,
                    false,
                    true,
                    RegexEnginePolicy::Auto,
                )
                .is_empty()
            );
            assert!(
                regex::Regex::new(&format!("^(?:{pattern})$"))
                    .unwrap()
                    .is_match(text)
            );
        }
    }

    #[test]
    fn a_literal_pattern_never_reports_a_regex_error() {
        // The pattern is broken as a regular expression but matches literally.
        let patterns = vec!["[".to_string()];
        assert_eq!(
            validate_keyword_highlight_patterns(
                &patterns,
                false,
                false,
                true,
                RegexEnginePolicy::Auto
            )
            .len(),
            1,
            "a regular expression still reports its error"
        );
        assert!(
            validate_keyword_highlight_patterns(
                &patterns,
                false,
                false,
                false,
                RegexEnginePolicy::Auto
            )
            .is_empty(),
            "a literal pattern matches without a diagnostic"
        );
    }

    #[test]
    fn word_boundaries_and_case_sensitivity_stay_valid() {
        let patterns = vec!["ERROR".to_string()];
        assert!(
            validate_keyword_highlight_patterns(
                &patterns,
                true,
                true,
                true,
                RegexEnginePolicy::Auto
            )
            .is_empty(),
            "word boundaries around a literal word are valid"
        );
        assert!(
            validate_keyword_highlight_patterns(
                &patterns,
                false,
                true,
                false,
                RegexEnginePolicy::Auto
            )
            .is_empty(),
            "an escaped literal with word boundaries is valid"
        );
    }

    #[test]
    fn a_look_around_is_valid_with_the_enhanced_engine() {
        let patterns = vec!["(?<=ERROR)\\w+".to_string()];
        assert!(
            validate_keyword_highlight_patterns(
                &patterns,
                false,
                false,
                true,
                RegexEnginePolicy::Auto
            )
            .is_empty(),
            "the look around compiles on the enhanced engine"
        );
    }

    #[test]
    fn the_linear_only_policy_reports_a_pattern_that_needs_the_enhanced_engine() {
        let patterns = vec!["(?<=ERROR)\\w+".to_string()];
        let errors = validate_keyword_highlight_patterns(
            &patterns,
            false,
            false,
            true,
            RegexEnginePolicy::LinearOnly,
        );
        assert_eq!(errors.len(), 1, "the linear engine rejects the look around");
        assert!(
            errors[0].needs_enhanced,
            "the diagnostic names the missing engine"
        );
    }

    #[test]
    fn the_engine_of_a_pattern_is_reported() {
        let patterns = vec![
            "ERROR".to_string(),
            "(?<=ERROR)\\w+".to_string(),
            String::new(),
        ];
        let engines =
            keyword_pattern_engines(&patterns, false, false, true, RegexEnginePolicy::Auto);
        assert_eq!(engines.len(), 2, "the blank line is skipped");
        assert_eq!(engines[0].line, 1);
        assert_eq!(engines[0].engine, RegexEngineKind::Linear);
        assert_eq!(engines[1].line, 2);
        assert_eq!(engines[1].engine, RegexEngineKind::Enhanced);
    }
}
