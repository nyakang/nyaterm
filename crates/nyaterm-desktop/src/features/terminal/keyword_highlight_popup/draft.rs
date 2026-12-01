use nyaterm_core::models::KeywordHighlightRule;
use std::collections::{HashMap, HashSet};

/// Derived indexes and changed IDs. The editor's vectors own the draft data.
#[derive(Default)]
pub(super) struct RuleDraftIndex {
    positions: HashMap<String, usize>,
    base_positions: HashMap<String, usize>,
    changed: HashSet<String>,
    order_changed: bool,
}

impl RuleDraftIndex {
    pub(super) fn rebuild(
        &mut self,
        base: &[KeywordHighlightRule],
        rules: &[KeywordHighlightRule],
    ) {
        self.positions = rules
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        self.base_positions = base
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        // Only shared IDs participate in ordering; additions and removals
        // have their own dirty markers. Compute once per edit, never in render.
        let mut previous = None;
        self.order_changed = rules.iter().any(|rule| {
            let Some(&position) = self.base_positions.get(&rule.id) else {
                return false;
            };
            previous
                .replace(position)
                .is_some_and(|last| last > position)
        });
        self.changed.clear();
        for id in self.positions.keys().chain(self.base_positions.keys()) {
            if self.get(rules, id) != self.base_positions.get(id).map(|&i| &base[i]) {
                self.changed.insert(id.clone());
            }
        }
    }

    pub(super) fn get<'a>(
        &self,
        rules: &'a [KeywordHighlightRule],
        id: &str,
    ) -> Option<&'a KeywordHighlightRule> {
        self.positions.get(id).map(|&i| &rules[i])
    }

    /// The ids whose content differs from the baseline.
    pub(super) fn changed_ids(&self) -> &HashSet<String> {
        &self.changed
    }
    pub(super) fn dirty(&self) -> bool {
        !self.changed.is_empty() || self.order_changed
    }

    pub(super) fn order_changed(&self) -> bool {
        self.order_changed
    }
}

#[cfg(test)]
mod tests {
    use super::RuleDraftIndex;
    use nyaterm_core::models::KeywordHighlightRule;

    #[test]
    fn changed_ids_clear_after_reverting_edits_and_restoring_deleted_rules() {
        let base = vec![KeywordHighlightRule {
            id: "a".into(),
            name: "original".into(),
            ..Default::default()
        }];
        let mut rules = base.clone();
        let mut index = RuleDraftIndex::default();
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
        let mut index = RuleDraftIndex::default();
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
        let mut index = RuleDraftIndex::default();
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
