//! A compiled user pattern with a linear fast path and an enhanced fallback.
//!
//! The keyword highlights and the buffer search compile patterns that the user
//! typed. The linear `regex` engine covers the common syntax and never
//! backtracks, but it rejects look-around and backreferences. The enhanced
//! `fancy-regex` engine accepts them at the price of a backtracking search.
//!
//! The engine is picked while compiling, not by the user: a pattern the linear
//! engine accepts keeps the linear engine, everything else falls back to the
//! enhanced one. The order matters, because the linear engine never
//! backtracks, so it keeps its linear time guarantee on the paths that run for
//! every painted line.
//!
//! The enhanced engine is only meant for the batch paths of the application:
//! the highlight precomputation and the buffer search. It runs in a worker
//! that can be cancelled, so a pattern that backtracks too long costs one
//! chunk and not the window.

use std::ops::Range;

/// The engine that compiled a pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegexEngineKind {
    /// The linear time `regex` engine.
    Linear,
    /// The backtracking `fancy-regex` engine.
    Enhanced,
}

/// Which engines a user pattern may use.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RegexEnginePolicy {
    /// Compile with the linear engine and fall back to the enhanced engine.
    #[default]
    Auto,
    /// Compile with the linear engine only. A pattern the linear engine
    /// rejects is reported instead of being matched by the enhanced one.
    LinearOnly,
}

/// The runtime limits of the enhanced engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegexLimits {
    /// How many backtracking steps a single match may take.
    pub backtrack: usize,
}

impl Default for RegexLimits {
    fn default() -> Self {
        Self::highlight()
    }
}

impl RegexLimits {
    /// The limits of the keyword highlight scan.
    pub fn highlight() -> Self {
        Self {
            backtrack: 1_000_000,
        }
    }

    /// The limits of the buffer search. The search runs over the whole
    /// scrollback, so it gets a tighter budget than the highlight scan.
    pub fn search() -> Self {
        Self { backtrack: 250_000 }
    }
}

/// The outcome of one scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegexScan {
    /// A match with its byte range.
    Match(Range<usize>),
    /// The pattern did not match.
    NoMatch,
    /// The enhanced engine hit its backtracking limit and gave up on the rest
    /// of the haystack.
    Limit,
}

/// One match of a compiled pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternMatch {
    /// A match with its byte range.
    Match(Range<usize>),
    /// The enhanced engine stopped the scan.
    Limit,
}

/// A pattern that no engine could compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    /// The message for the user.
    pub message: String,
    /// The engine whose complaint the message holds.
    pub engine: RegexEngineKind,
    /// Whether the enhanced engine would have compiled the pattern. The flag
    /// only carries a decision for a caller that wants to explain that the
    /// pattern needs the enhanced engine.
    pub needs_enhanced: bool,
}

/// A compiled user pattern.
#[derive(Debug)]
pub struct CompiledPattern {
    kind: RegexEngineKind,
    inner: PatternImpl,
}

#[derive(Debug)]
enum PatternImpl {
    Linear(regex::Regex),
    Enhanced(fancy_regex::Regex),
}

impl CompiledPattern {
    /// Compile a pattern with the engine the policy allows.
    ///
    /// The linear engine is always tried first: it never backtracks, so a
    /// pattern it accepts keeps its linear time guarantee on the paths that
    /// run for every painted line.
    pub fn compile(
        source: &str,
        policy: RegexEnginePolicy,
        limits: RegexLimits,
    ) -> Result<Self, PatternError> {
        match policy {
            RegexEnginePolicy::LinearOnly => match regex::Regex::new(source) {
                Ok(regex) => Ok(Self::linear(regex)),
                Err(error) => {
                    // The enhanced engine is only consulted to tell the user
                    // that the pattern is fine but needs another engine.
                    let needs_enhanced = build_enhanced(source, limits).is_ok();
                    Err(PatternError {
                        message: error.to_string(),
                        engine: RegexEngineKind::Linear,
                        needs_enhanced,
                    })
                }
            },
            RegexEnginePolicy::Auto => match regex::Regex::new(source) {
                Ok(regex) => Ok(Self::linear(regex)),
                Err(_) => match build_enhanced(source, limits) {
                    Ok(regex) => Ok(Self {
                        kind: RegexEngineKind::Enhanced,
                        inner: PatternImpl::Enhanced(regex),
                    }),
                    Err(enhanced_error) => Err(PatternError {
                        // The enhanced parser understands a superset of the
                        // linear syntax, so its message describes the real
                        // problem.
                        message: enhanced_error.to_string(),
                        engine: RegexEngineKind::Enhanced,
                        needs_enhanced: false,
                    }),
                },
            },
        }
    }

    /// Compile a pattern with the linear engine only.
    ///
    /// The internal patterns of the application stay inside the linear syntax,
    /// so they never need the fallback and never pay its cost.
    pub fn compile_linear(source: &str) -> Result<Self, PatternError> {
        match regex::Regex::new(source) {
            Ok(regex) => Ok(Self::linear(regex)),
            Err(error) => Err(PatternError {
                message: error.to_string(),
                engine: RegexEngineKind::Linear,
                needs_enhanced: false,
            }),
        }
    }

    fn linear(regex: regex::Regex) -> Self {
        Self {
            kind: RegexEngineKind::Linear,
            inner: PatternImpl::Linear(regex),
        }
    }

    /// The engine that compiled the pattern.
    pub fn kind(&self) -> RegexEngineKind {
        self.kind
    }

    /// Whether the pattern runs on the backtracking engine.
    pub fn is_enhanced(&self) -> bool {
        self.kind == RegexEngineKind::Enhanced
    }

    /// Find the first match at or after `start`.
    ///
    /// The scan mirrors `regex::Regex::find_at`: the returned range starts at
    /// or after `start`, so a caller can advance its cursor with the end of
    /// the match.
    pub fn scan_from(&self, haystack: &str, start: usize) -> RegexScan {
        match &self.inner {
            PatternImpl::Linear(regex) => match regex.find_at(haystack, start) {
                Some(found) => RegexScan::Match(found.start()..found.end()),
                None => RegexScan::NoMatch,
            },
            PatternImpl::Enhanced(regex) => {
                let start = clamp_char_boundary(haystack, start);
                match regex.find_from_pos(haystack, start) {
                    Ok(Some(found)) => RegexScan::Match(found.start()..found.end()),
                    Ok(None) => RegexScan::NoMatch,
                    // A runtime failure of the enhanced engine means the rest
                    // of the haystack stays unmatched. The caller decides how
                    // to report it.
                    Err(_) => RegexScan::Limit,
                }
            }
        }
    }

    /// Iterate the non overlapping matches of a haystack.
    pub fn find_iter<'a>(&'a self, haystack: &'a str) -> PatternMatches<'a> {
        match &self.inner {
            PatternImpl::Linear(regex) => PatternMatches::Linear(regex.find_iter(haystack)),
            PatternImpl::Enhanced(regex) => PatternMatches::Enhanced(regex.find_iter(haystack)),
        }
    }
}

/// The matches of a compiled pattern.
pub enum PatternMatches<'a> {
    /// The matches of the linear engine.
    Linear(regex::Matches<'a, 'a>),
    /// The matches of the enhanced engine.
    Enhanced(fancy_regex::Matches<'a, 'a, str>),
}

impl Iterator for PatternMatches<'_> {
    type Item = PatternMatch;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Linear(matches) => matches
                .next()
                .map(|found| PatternMatch::Match(found.start()..found.end())),
            Self::Enhanced(matches) => match matches.next() {
                Some(Ok(found)) => Some(PatternMatch::Match(found.start()..found.end())),
                // The enhanced engine reports a runtime failure as an error
                // item. The scan of this haystack ends here.
                Some(Err(_)) => Some(PatternMatch::Limit),
                None => None,
            },
        }
    }
}

fn build_enhanced(
    source: &str,
    limits: RegexLimits,
) -> Result<fancy_regex::Regex, fancy_regex::Error> {
    fancy_regex::RegexBuilder::new(source)
        .backtrack_limit(limits.backtrack)
        .build()
}

/// Move an offset back onto a character boundary.
///
/// The scan positions come from the caller and are usually boundaries already,
/// but a pattern that matches an empty range can hand back the position of a
/// combining mark.
fn clamp_char_boundary(haystack: &str, start: usize) -> usize {
    if start >= haystack.len() {
        return haystack.len();
    }
    if haystack.is_char_boundary(start) {
        return start;
    }
    let mut offset = start + 1;
    while offset < haystack.len() && !haystack.is_char_boundary(offset) {
        offset += 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::{
        CompiledPattern, PatternError, PatternMatch, RegexEngineKind, RegexEnginePolicy,
        RegexLimits, RegexScan,
    };

    fn compile(source: &str) -> CompiledPattern {
        CompiledPattern::compile(source, RegexEnginePolicy::Auto, RegexLimits::highlight())
            .expect("the pattern compiles")
    }

    #[test]
    fn the_linear_engine_keeps_the_patterns_it_accepts() {
        let pattern = compile(r"ERROR\d+");
        assert_eq!(pattern.kind(), RegexEngineKind::Linear);
        assert!(!pattern.is_enhanced());
    }

    #[test]
    fn the_line_anchor_of_the_linear_syntax_survives() {
        // `\b{start}` is a line anchor of the `regex` syntax. The linear
        // engine owns it, so the fallback order keeps it working.
        let pattern = compile(r"\b{start}ERROR");
        assert_eq!(pattern.kind(), RegexEngineKind::Linear);
        assert_eq!(
            pattern.scan_from("ERROR", 0),
            RegexScan::Match(0..5),
            "the linear extension still matches"
        );
    }

    #[test]
    fn look_around_falls_back_to_the_enhanced_engine() {
        let pattern = compile(r"(?<=ERROR )\w+");
        assert_eq!(pattern.kind(), RegexEngineKind::Enhanced);
        assert_eq!(
            pattern.scan_from("an ERROR here", 0),
            RegexScan::Match(9..13),
            "only the word after the look behind is matched"
        );
    }

    #[test]
    fn a_look_behind_only_matches_right_after_its_text() {
        let pattern = compile(r"(?<=ERROR)\w+");
        assert_eq!(
            pattern.scan_from("an ERROR here", 0),
            RegexScan::NoMatch,
            "the space after the word breaks the look behind"
        );
        assert_eq!(
            pattern.scan_from("an ERRORhere", 0),
            RegexScan::Match(8..12),
            "the word that follows the look behind is matched"
        );
    }

    #[test]
    fn a_variable_length_look_behind_falls_back_as_well() {
        let pattern = compile(r"(?<=ERROR\s+)\w+");
        assert_eq!(pattern.kind(), RegexEngineKind::Enhanced);
        assert_eq!(
            pattern.scan_from("an ERROR here", 0),
            RegexScan::Match(9..13),
            "the word behind the variable length look behind is matched"
        );
    }

    #[test]
    fn the_linear_only_policy_reports_the_missing_feature() {
        let error = CompiledPattern::compile(
            r"(?<=ERROR)\w+",
            RegexEnginePolicy::LinearOnly,
            RegexLimits::highlight(),
        )
        .expect_err("the linear engine rejects the look around");
        assert_eq!(error.engine, RegexEngineKind::Linear);
        assert!(error.needs_enhanced, "the enhanced engine could compile it");
        assert!(
            error.message.contains("look-around"),
            "the message names the missing feature: {}",
            error.message
        );
    }

    #[test]
    fn a_broken_pattern_reports_the_error_of_the_enhanced_engine() {
        let error = CompiledPattern::compile(
            "(?<=ERROR",
            RegexEnginePolicy::Auto,
            RegexLimits::highlight(),
        )
        .expect_err("the pattern is broken");
        assert_eq!(error.engine, RegexEngineKind::Enhanced);
        assert!(!error.message.is_empty());
    }

    #[test]
    fn a_scan_starts_at_the_given_offset() {
        let pattern = compile("ERROR");
        assert_eq!(
            pattern.scan_from("ERROR ERROR", 6),
            RegexScan::Match(6..11),
            "the scan continues where the cursor is"
        );
        assert_eq!(
            pattern.scan_from("ERROR ERROR", 5),
            RegexScan::Match(6..11),
            "the scan finds the next match"
        );
        assert_eq!(
            pattern.scan_from("ERROR", 5),
            RegexScan::NoMatch,
            "a scan behind the haystack finds nothing"
        );
    }

    #[test]
    fn a_scan_never_reports_a_match_before_its_offset() {
        let pattern = compile("ERROR");
        match pattern.scan_from("ERROR ERROR", 6) {
            RegexScan::Match(range) => assert!(range.start >= 6),
            other => panic!("expected a match, got {other:?}"),
        }
    }

    #[test]
    fn the_find_iterator_yields_the_non_overlapping_matches() {
        let pattern = compile("ERROR");
        let ranges = pattern
            .find_iter("ERROR and ERROR")
            .filter_map(|found| match found {
                PatternMatch::Match(range) => Some(range),
                PatternMatch::Limit => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(ranges, vec![0..5, 10..15]);
    }

    #[test]
    fn a_pattern_that_backtracks_too_long_reports_the_limit() {
        // A nested quantifier over a long run of `a` needs more steps than
        // the budget allows. The look behind keeps the pattern on the
        // enhanced engine, because the linear engine would never backtrack.
        let limits = RegexLimits { backtrack: 10 };
        let pattern = CompiledPattern::compile(r"(?<=a)(a+)+$", RegexEnginePolicy::Auto, limits)
            .expect("the pattern compiles");
        assert_eq!(pattern.kind(), RegexEngineKind::Enhanced);
        let haystack = format!("{}b", "a".repeat(64));
        assert_eq!(
            pattern.scan_from(&haystack, 0),
            RegexScan::Limit,
            "the scan gives up instead of running forever"
        );
    }

    #[test]
    fn a_linear_pattern_never_reports_the_limit() {
        let pattern = compile_linear_for_test("a+b");
        assert_eq!(
            pattern.scan_from("aaab", 0),
            RegexScan::Match(0..4),
            "the linear engine always answers"
        );
    }

    fn compile_linear_for_test(source: &str) -> CompiledPattern {
        CompiledPattern::compile_linear(source).expect("the pattern compiles")
    }

    #[test]
    fn the_linear_only_policy_keeps_the_patterns_the_linear_engine_accepts() {
        let pattern = CompiledPattern::compile(
            "ERROR",
            RegexEnginePolicy::LinearOnly,
            RegexLimits::highlight(),
        )
        .expect("the pattern compiles");
        assert_eq!(pattern.kind(), RegexEngineKind::Linear);
    }

    #[test]
    fn a_broken_pattern_reports_the_message_of_the_engine_that_rejected_it() {
        let error: PatternError =
            CompiledPattern::compile("[", RegexEnginePolicy::Auto, RegexLimits::highlight())
                .expect_err("the pattern is broken");
        assert_eq!(error.engine, RegexEngineKind::Enhanced);
        assert!(!error.message.is_empty());
        assert!(
            !error.needs_enhanced,
            "a broken pattern needs no other engine"
        );
    }

    /// The syntax that separates the two engines.
    ///
    /// The table keeps the fallback honest: a pattern that only the enhanced
    /// engine accepts really needs it, and the fallback really covers it.
    /// A dependency upgrade that changes the answer fails here instead of
    /// silently changing what a user rule does.
    #[test]
    fn the_enhanced_engine_covers_the_syntax_the_linear_one_lacks() {
        for pattern in [
            r"(a)\1",
            r"(?<x>a)\k<x>",
            r"(a)\k<-1>",
            r"(?>a)b",
            r"(a)?(?(1)yes|no)",
            r"(?<=ERROR )\w+",
            r"(?<=ERROR\s+)\w+",
        ] {
            assert!(
                regex::Regex::new(pattern).is_err(),
                "{pattern} needs the enhanced engine"
            );
            assert!(
                fancy_regex::Regex::new(pattern).is_ok(),
                "{pattern} compiles on the enhanced engine"
            );
        }
    }

    /// The PCRE constructs that no engine of the application accepts.
    ///
    /// They are refused with a diagnostic instead of being silently ignored,
    /// so a user who writes them learns about it.
    #[test]
    fn the_pcrc_only_constructs_are_refused() {
        for pattern in [
            r"(?|a|b)",
            r"\Qa+b\E",
            r"\X",
            r"(?J)",
            r"(*SKIP)",
            r"(*PRUNE)",
            r"(*THEN)",
            r"(*COMMIT)",
            r"(?C1)a",
            r"(?1)",
            r"(?0)",
        ] {
            assert!(
                fancy_regex::Regex::new(pattern).is_err(),
                "{pattern} is refused by the enhanced engine"
            );
        }
    }

    /// The syntax that both engines share.
    ///
    /// A pattern both engines accept stays on the linear one, so its behavior
    /// does not depend on the policy the user picked.
    #[test]
    fn the_shared_syntax_stays_on_the_linear_engine() {
        for pattern in [r"\b{start}ERROR", r"\b{end}ERROR", r"\p{L}", r"a*+b"] {
            let compiled = compile(pattern);
            assert_eq!(
                compiled.kind(),
                RegexEngineKind::Linear,
                "{pattern} stays on the linear engine"
            );
        }
    }
}
