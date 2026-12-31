use crate::models::KeywordHighlightRule;
use std::collections::{HashMap, HashSet};

/// Content and relative order changes against a global keyword rule baseline.
#[derive(Default)]
pub struct RuleChanges {
    changed: HashSet<String>,
    order_changed: bool,
}

impl RuleChanges {
    pub fn rebuild(&mut self, base: &[KeywordHighlightRule], rules: &[KeywordHighlightRule]) {
        let before: HashMap<_, _> = base
            .iter()
            .enumerate()
            .map(|(i, rule)| (rule.id.as_str(), (i, rule)))
            .collect();
        let after: HashMap<_, _> = rules.iter().map(|rule| (rule.id.as_str(), rule)).collect();
        // Only IDs shared with the baseline participate in ordering.
        let mut previous = None;
        self.order_changed = rules.iter().any(|rule| {
            let Some(&(position, _)) = before.get(rule.id.as_str()) else {
                return false;
            };
            previous
                .replace(position)
                .is_some_and(|last| last > position)
        });
        self.changed.clear();
        for (&id, &(_, old)) in &before {
            if after.get(id).copied() != Some(old) {
                self.changed.insert(id.to_owned());
            }
        }
        for &id in after.keys() {
            if !before.contains_key(id) {
                self.changed.insert(id.to_owned());
            }
        }
    }

    /// The ids whose content differs from the baseline.
    pub fn changed_ids(&self) -> &HashSet<String> {
        &self.changed
    }
    pub fn dirty(&self) -> bool {
        !self.changed.is_empty() || self.order_changed
    }

    pub fn order_changed(&self) -> bool {
        self.order_changed
    }
}

#[cfg(test)]
mod tests {
    use super::RuleChanges;
    use crate::models::KeywordHighlightRule;

    #[test]
    fn changed_ids_clear_after_reverting_edits_and_restoring_deleted_rules() {
        let base = vec![KeywordHighlightRule {
            id: "a".into(),
            name: "original".into(),
            ..Default::default()
        }];
        let mut rules = base.clone();
        let mut index = RuleChanges::default();
        index.rebuild(&base, &rules);
        assert!(!index.dirty());
        rules[0].name = "edited".into();
        index.rebuild(&base, &rules);
        assert!(index.dirty());
        assert!(index.changed_ids().contains("a"));
        rules[0].name = "original".into();
        index.rebuild(&base, &rules);
        assert!(!index.dirty());
        index.rebuild(&base, &[]);
        assert!(index.dirty());
        index.rebuild(&base, &base);
        assert!(!index.dirty());
    }

    /// A rule that only exists in the draft is a change on its own, even
    /// though the rules that both sides share stayed identical.
    #[test]
    fn a_new_rule_marks_the_draft_dirty() {
        let base = vec![KeywordHighlightRule {
            id: "a".into(),
            name: "original".into(),
            ..Default::default()
        }];
        let mut rules = base.clone();
        rules.push(KeywordHighlightRule {
            id: "b".into(),
            name: "new".into(),
            ..Default::default()
        });
        let mut index = RuleChanges::default();
        index.rebuild(&base, &rules);
        assert!(index.dirty());
        assert!(index.changed_ids().contains("b"));
        assert!(!index.changed_ids().contains("a"));
    }

    #[test]
    fn order_dirty_state_ignores_added_and_removed_ids_and_clears_on_restore() {
        let rules: Vec<_> = ["a", "b", "c", "new"]
            .map(|id| KeywordHighlightRule {
                id: id.into(),
                ..Default::default()
            })
            .into();
        let base = &rules[..3];
        let mut index = RuleChanges::default();
        index.rebuild(
            base,
            &[rules[3].clone(), rules[0].clone(), rules[2].clone()],
        );
        assert!(index.dirty());
        assert!(!index.order_changed());
        index.rebuild(
            base,
            &[rules[2].clone(), rules[3].clone(), rules[0].clone()],
        );
        assert!(index.order_changed());
        index.rebuild(
            base,
            &[rules[1].clone(), rules[0].clone(), rules[2].clone()],
        );
        assert!(index.dirty());
        assert!(
            index.changed_ids().is_empty(),
            "ordering must not mark rule contents dirty"
        );
        index.rebuild(base, base);
        assert!(!index.dirty());
        assert!(!index.order_changed());
    }
}
