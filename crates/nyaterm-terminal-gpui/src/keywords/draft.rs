//! Validation identities belong to the editor, not the applied terminal rules.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::validation::{KeywordPatternDiagnostic, validate_keyword_highlight_patterns};
use nyaterm_core::KeywordHighlightRule;
use nyaterm_core::regex_engine::RegexEnginePolicy;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchInput {
    patterns: Arc<[String]>,
    case_sensitive: bool,
    whole_word: bool,
    use_regex: bool,
}

impl From<&KeywordHighlightRule> for MatchInput {
    fn from(rule: &KeywordHighlightRule) -> Self {
        Self {
            patterns: Arc::from(rule.patterns.as_slice()),
            case_sensitive: rule.case_sensitive,
            whole_word: rule.whole_word,
            use_regex: rule.use_regex,
        }
    }
}

impl MatchInput {
    pub fn uses_enhanced_engine(&self, policy: RegexEnginePolicy) -> bool {
        super::validation::keyword_pattern_engines(
            &self.patterns,
            self.case_sensitive,
            self.whole_word,
            self.use_regex,
            policy,
        )
        .iter()
        .any(|entry| entry.engine == nyaterm_core::regex_engine::RegexEngineKind::Enhanced)
    }

    fn matches(&self, rule: &KeywordHighlightRule) -> bool {
        self.patterns.as_ref() == rule.patterns
            && self.case_sensitive == rule.case_sensitive
            && self.whole_word == rule.whole_word
            && self.use_regex == rule.use_regex
    }

    pub fn validate(&self, policy: RegexEnginePolicy) -> Option<KeywordPatternDiagnostic> {
        validate_keyword_highlight_patterns(
            &self.patterns,
            self.case_sensitive,
            self.whole_word,
            self.use_regex,
            policy,
        )
        .into_iter()
        .next()
    }
}

/// Global saves validate changes to matching behavior in draft order.
/// Names, colors and other cosmetic edits reuse the previous validation.
pub fn changed_match_inputs(
    base: &[KeywordHighlightRule],
    draft: &[KeywordHighlightRule],
) -> Vec<(String, String, MatchInput)> {
    let before: HashMap<_, _> = base.iter().map(|rule| (rule.id.as_str(), rule)).collect();
    draft
        .iter()
        .filter(|rule| {
            before.get(rule.id.as_str()).is_none_or(|old| {
                old.patterns != rule.patterns
                    || old.case_sensitive != rule.case_sensitive
                    || old.whole_word != rule.whole_word
                    || old.use_regex != rule.use_regex
            })
        })
        .map(|rule| (rule.id.clone(), rule.name.clone(), MatchInput::from(rule)))
        .collect()
}

struct Entry {
    input: MatchInput,
    generation: u64,
    result: Option<Option<KeywordPatternDiagnostic>>,
}

#[derive(Default)]
pub struct SessionValidation {
    entries: HashMap<String, Entry>,
    generation: u64,
}

impl SessionValidation {
    /// Existing applied rules are a baseline, not new input to compile on open.
    pub fn from_applied(rules: &[KeywordHighlightRule]) -> Self {
        let mut state = Self::default();
        state.reset(rules);
        state
    }

    /// Keep the generation counter so an in-flight reply cannot match an
    /// edit made after reloading the same rule ID.
    pub fn reset(&mut self, rules: &[KeywordHighlightRule]) {
        self.entries.clear();
        for rule in rules {
            self.entries.insert(
                rule.id.clone(),
                Entry {
                    input: MatchInput::from(rule),
                    generation: 0,
                    result: Some(None),
                },
            );
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Keep the last applied version of a pending or rejected rule. A new
    /// invalid rule is omitted. Clone only when the visible rules change.
    pub fn publication(
        &self,
        draft: &[KeywordHighlightRule],
        applied: &[KeywordHighlightRule],
    ) -> Option<Vec<KeywordHighlightRule>> {
        let mut previous = None;
        let mut next = draft.iter().filter_map(|rule| {
            if self.valid(&rule.id) {
                return Some(rule);
            }
            previous
                .get_or_insert_with(|| {
                    applied
                        .iter()
                        .map(|r| (r.id.as_str(), r))
                        .collect::<HashMap<_, _>>()
                })
                .get(rule.id.as_str())
                .copied()
        });
        for (index, current) in applied.iter().enumerate() {
            let candidate = next.next();
            if candidate != Some(current) {
                return Some(
                    applied[..index]
                        .iter()
                        .chain(candidate)
                        .chain(next)
                        .cloned()
                        .collect(),
                );
            }
        }
        let extra = next.next()?;
        Some(
            applied
                .iter()
                .chain(std::iter::once(extra))
                .chain(next)
                .cloned()
                .collect(),
        )
    }

    /// Retain applied baselines. Pending and previously rejected edits need
    /// fresh generations so late results cannot apply under a different policy.
    pub fn invalidate_unapplied(&mut self) {
        self.entries.retain(|_, entry| entry.result == Some(None));
    }

    /// Return only changed matching inputs. Cosmetic changes reuse validation.
    pub fn reconcile(&mut self, rules: &[KeywordHighlightRule]) -> Vec<(String, u64, MatchInput)> {
        let ids: HashSet<_> = rules.iter().map(|rule| rule.id.as_str()).collect();
        self.entries.retain(|id, _| ids.contains(id.as_str()));
        let mut jobs = Vec::new();
        for rule in rules {
            if self
                .entries
                .get(&rule.id)
                .is_some_and(|entry| entry.input.matches(rule))
            {
                continue;
            }
            let input = MatchInput::from(rule);
            self.generation = self.generation.wrapping_add(1);
            let empty = input
                .patterns
                .iter()
                .all(|pattern| pattern.trim().is_empty());
            self.entries.insert(
                rule.id.clone(),
                Entry {
                    input: input.clone(),
                    generation: self.generation,
                    result: empty.then_some(None),
                },
            );
            if !empty {
                jobs.push((rule.id.clone(), self.generation, input));
            }
        }
        jobs
    }

    pub fn pending(&self) -> Vec<(String, u64, MatchInput)> {
        self.entries
            .iter()
            .filter(|(_, entry)| entry.result.is_none())
            .map(|(id, entry)| (id.clone(), entry.generation, entry.input.clone()))
            .collect()
    }

    pub fn finish(
        &mut self,
        id: &str,
        generation: u64,
        error: Option<KeywordPatternDiagnostic>,
    ) -> bool {
        let Some(entry) = self
            .entries
            .get_mut(id)
            .filter(|entry| entry.generation == generation)
        else {
            return false;
        };
        entry.result = Some(error);
        true
    }

    pub fn valid(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|entry| entry.result == Some(None))
    }

    pub fn has_pending(&self) -> bool {
        self.entries.values().any(|entry| entry.result.is_none())
    }

    pub fn has_unapplied(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.result != Some(None))
    }

    pub fn error<'a>(
        &'a self,
        rules: &'a [KeywordHighlightRule],
    ) -> Option<(&'a KeywordHighlightRule, &'a KeywordPatternDiagnostic)> {
        rules.iter().find_map(|rule| {
            self.entries
                .get(&rule.id)?
                .result
                .as_ref()?
                .as_ref()
                .map(|error| (rule, error))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionValidation, changed_match_inputs};
    use nyaterm_core::KeywordHighlightRule;
    use nyaterm_core::regex_engine::RegexEnginePolicy;

    fn rule() -> KeywordHighlightRule {
        KeywordHighlightRule {
            id: "rule".into(),
            patterns: vec!["ERROR".into()],
            ..Default::default()
        }
    }

    #[test]
    fn publication_keeps_rejected_predecessors_and_skips_unvalidated_additions() {
        let applied = [rule()];
        let mut state = SessionValidation::from_applied(&applied);
        let mut draft = applied.to_vec();
        draft[0].patterns = vec!["[".into()];
        draft[0].use_regex = true;
        draft.push(KeywordHighlightRule {
            id: "new".into(),
            ..rule()
        });
        let jobs = state.reconcile(&draft);
        assert!(state.publication(&draft, &applied).is_none());
        for (id, generation, input) in jobs {
            assert!(state.finish(&id, generation, input.validate(RegexEnginePolicy::Auto)));
        }
        let published = state.publication(&draft, &applied).unwrap();
        assert_eq!(published, [applied[0].clone(), draft[1].clone()]);
        draft.reverse();
        assert_eq!(
            state.publication(&draft, &published).unwrap(),
            [draft[0].clone(), applied[0].clone()]
        );
        assert_eq!(state.publication(&[], &published).unwrap(), Vec::new());
    }

    #[test]
    fn reload_does_not_reuse_validation_generations() {
        let mut state = SessionValidation::default();
        let (id, stale, _) = state.reconcile(&[rule()]).pop().unwrap();
        state.reset(&[]);
        let (_, current, _) = state.reconcile(&[rule()]).pop().unwrap();
        assert!(!state.finish(&id, stale, None));
        assert!(state.finish(&id, current, None));
    }

    #[test]
    fn global_inputs_skip_metadata_and_track_all_matching_options() {
        let base = [rule()];
        let mut edited = rule();
        edited.name = "renamed".into();
        assert!(changed_match_inputs(&base, &[edited.clone()]).is_empty());
        for changed in [
            KeywordHighlightRule {
                case_sensitive: !edited.case_sensitive,
                ..edited.clone()
            },
            KeywordHighlightRule {
                whole_word: !edited.whole_word,
                ..edited.clone()
            },
            KeywordHighlightRule {
                use_regex: !edited.use_regex,
                ..edited.clone()
            },
            KeywordHighlightRule {
                patterns: vec!["warning".into()],
                ..edited.clone()
            },
        ] {
            let pending = changed_match_inputs(&base, std::slice::from_ref(&changed));
            assert_eq!(pending.len(), 1);
            assert!(pending[0].2.matches(&changed));
        }
    }

    #[test]
    fn cosmetic_edits_do_not_schedule_validation_even_when_pattern_is_invalid() {
        let mut rules = vec![rule()];
        let mut state = SessionValidation::from_applied(&rules);
        rules[0].name = "renamed".into();
        rules[0].bg_color_dark = "#112233".into();
        assert!(state.reconcile(&rules).is_empty());
        rules[0].patterns = vec!["[".into()];
        let jobs = state.reconcile(&rules);
        assert_eq!(jobs.len(), 1);
        let (id, generation, input) = &jobs[0];
        assert!(state.finish(id, *generation, input.validate(RegexEnginePolicy::Auto)));
        rules[0].name = "renamed again".into();
        assert!(state.reconcile(&rules).is_empty());
        assert!(state.error(&rules).is_some());
        assert!(state.has_unapplied());
    }

    #[test]
    fn late_results_cannot_replace_new_input_or_resurrect_deleted_rules() {
        let mut rules = vec![rule()];
        let mut state = SessionValidation::default();
        let old = state.reconcile(&rules).pop().unwrap();
        rules[0].patterns = vec!["warning".into()];
        let new = state.reconcile(&rules).pop().unwrap();
        assert!(!state.finish(&old.0, old.1, old.2.validate(RegexEnginePolicy::Auto)));
        assert!(state.has_pending());
        assert!(state.finish(&new.0, new.1, new.2.validate(RegexEnginePolicy::Auto)));
        assert!(state.valid(&rules[0].id));
        state.reconcile(&[]);
        assert!(!state.finish(&new.0, new.1, None));
    }

    #[test]
    fn policy_change_retries_rejected_edits_and_discards_stale_results() {
        let rules = [KeywordHighlightRule {
            patterns: vec!["(?<=prefix)word".into()],
            use_regex: true,
            ..rule()
        }];
        let mut state = SessionValidation::default();
        let (id, old, input) = state.reconcile(&rules).pop().unwrap();
        assert!(state.finish(&id, old, input.validate(RegexEnginePolicy::LinearOnly)));
        assert!(state.has_unapplied());
        state.invalidate_unapplied();
        let (_, new, input) = state.reconcile(&rules).pop().unwrap();
        assert!(!state.finish(&id, old, None));
        assert!(input.uses_enhanced_engine(RegexEnginePolicy::Auto));
        assert!(state.finish(&id, new, input.validate(RegexEnginePolicy::Auto)));
        assert!(state.valid(&id));
    }

    #[test]
    fn thousand_rule_metadata_edit_and_reorder_schedule_no_compilations() {
        let mut rules: Vec<_> = (0..1000)
            .map(|i| KeywordHighlightRule {
                id: i.to_string(),
                ..rule()
            })
            .collect();
        let mut state = SessionValidation::from_applied(&rules);
        rules[500].name = "renamed".into();
        rules[500].color_dark = "#aabbcc".into();
        rules.reverse();
        assert!(state.reconcile(&rules).is_empty());
        rules[500].whole_word = true;
        assert_eq!(state.reconcile(&rules).len(), 1);
    }
    #[test]
    #[ignore = "manual metadata-edit timing probe"]
    fn metadata_edit_timing_probe() {
        for count in [10, 1000] {
            let mut rules: Vec<_> = (0..count)
                .map(|i| KeywordHighlightRule {
                    id: i.to_string(),
                    ..rule()
                })
                .collect();
            let mut state = SessionValidation::from_applied(&rules);
            let started = std::time::Instant::now();
            for i in 0..1000 {
                rules[0].name = i.to_string();
                assert!(state.reconcile(&rules).is_empty());
            }
            eprintln!(
                "{count} rules: 1000 metadata edits in {:?}, no regex compilations",
                started.elapsed()
            );
        }
    }
}
