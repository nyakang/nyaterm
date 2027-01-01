//! Session activation and tab order policies, independent of the transport and workspace.
use std::collections::{HashMap, HashSet};

// Also bounds the history of sessions activated before registration.
const HISTORY_LIMIT: usize = 64;

#[derive(Default)]
pub struct Activation {
    current: Option<String>,
    generation: u64,
    // Least recent first, never including the current session.
    history: Vec<String>,
}

impl Activation {
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// A pending authorization must detect even a switch away and back.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn select(&mut self, next: Option<String>) -> Option<String> {
        if self.current == next {
            return next;
        }
        self.generation = self
            .generation
            .checked_add(1)
            .expect("session selection generation exhausted");
        let previous = std::mem::replace(&mut self.current, next);
        if let Some(current) = &self.current {
            self.history.retain(|id| id != current);
            if let Some(old) = &previous {
                self.history.push(old.clone());
                if self.history.len() > HISTORY_LIMIT {
                    self.history.remove(0);
                }
            }
        }
        previous
    }

    pub fn retain_history(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.history.retain(|id| keep(id));
    }

    /// A provisional reconnect may be in the catalog before it gets a tab.
    pub fn successor<'a, T>(
        &'a self,
        order: &'a [String],
        catalog: &'a HashMap<String, T>,
        skip: Option<&str>,
    ) -> Option<&'a str> {
        self.history
            .iter()
            .rev()
            .chain(order)
            .find(|id| Some(id.as_str()) != skip && catalog.contains_key(*id))
            .or_else(|| catalog.keys().find(|id| Some(id.as_str()) != skip))
            .map(String::as_str)
    }
}

pub enum Destination<'a> {
    Before(&'a [String]),
    After(&'a [String]),
    End,
}

/// Move a split tab's members as one block, preserving catalog order even if
/// the supplied pane order differs. An absent target leaves the order intact.
pub fn move_group(
    order: &mut Vec<String>,
    sources: &[String],
    destination: Destination<'_>,
) -> bool {
    let sources: HashSet<_> = sources.iter().collect();
    if sources.is_empty() {
        return false;
    }
    let boundary = match destination {
        Destination::End => order.len(),
        Destination::Before(ids) | Destination::After(ids) => {
            let targets: HashSet<_> = ids.iter().collect();
            if !sources.is_disjoint(&targets) {
                return false;
            }
            let mut indices = order
                .iter()
                .enumerate()
                .filter_map(|(i, id)| targets.contains(id).then_some(i));
            let index = if matches!(destination, Destination::After(_)) {
                indices.next_back().map(|last| last + 1)
            } else {
                indices.next()
            };
            let Some(index) = index else { return false };
            index
        }
    };
    // Translate the boundary into the reduced list before extracting any ids.
    let mut insert_at = boundary;
    let mut first = None;
    let mut last = 0;
    let mut count = 0;
    for (index, id) in order.iter().enumerate() {
        if sources.contains(id) {
            first.get_or_insert(index);
            last = index;
            count += 1;
            if index < boundary {
                insert_at -= 1;
            }
        }
    }
    let Some(first) = first else { return false };
    if first == insert_at && last + 1 == first + count {
        return false;
    }
    let mut block = Vec::with_capacity(count);
    block.extend(order.extract_if(.., |id| sources.contains(&*id)));
    order.splice(insert_at..insert_at, block);
    true
}

#[cfg(test)]
mod tests {
    use super::{Activation, Destination, HISTORY_LIMIT, move_group};
    use std::collections::HashMap;

    #[test]
    fn selection_epoch_pruning_and_handover_are_independent_of_tab_order() {
        let mut state = Activation::default();
        let mut live = HashMap::from([("a".into(), ()), ("b".into(), ()), ("c".into(), ())]);
        let order = ["c", "a", "b"].map(String::from);
        for id in ["a", "b", "a", "a"] {
            state.select(Some(id.into()));
        }
        assert_eq!(state.generation(), 3);
        assert_eq!(state.successor(&order, &live, Some("a")), Some("b"));
        state.retain_history(|id| id != "b");
        assert_eq!(state.successor(&order, &live, Some("a")), Some("c"));
        assert_eq!(state.select(None).as_deref(), Some("a"));
        state.select(None);
        assert_eq!(state.generation(), 4);
        live.remove("c");
        live.remove("b");
        assert_eq!(state.successor(&[], &live, None), Some("a"));
        assert_eq!(state.successor(&order, &live, Some("a")), None);
        for i in 0..100 {
            state.select(Some(i.to_string()));
        }
        assert_eq!(state.history.len(), HISTORY_LIMIT);
        assert_eq!(state.successor(&order, &live, None), Some("a"));
    }

    #[test]
    fn group_placement_matches_stable_partition_for_every_five_tab_assignment() {
        let ids = ["a", "b", "c", "d", "e"].map(String::from);
        for mut mask in 0..3usize.pow(5) {
            let mut sources = Vec::new();
            let mut targets = Vec::new();
            for id in &ids {
                match mask % 3 {
                    1 => sources.push(id.clone()),
                    2 => targets.push(id.clone()),
                    _ => {}
                }
                mask /= 3;
            }
            for placement in [
                Destination::Before(&targets),
                Destination::After(&targets),
                Destination::End,
            ] {
                let mut expected: Vec<_> = ids
                    .iter()
                    .filter(|id| !sources.contains(id))
                    .cloned()
                    .collect();
                let at = match placement {
                    Destination::Before(_) => expected.iter().position(|id| targets.contains(id)),
                    Destination::After(_) => expected
                        .iter()
                        .rposition(|id| targets.contains(id))
                        .map(|i| i + 1),
                    Destination::End => Some(expected.len()),
                };
                if let Some(at) = at {
                    expected.splice(at..at, sources.clone());
                } else {
                    expected = ids.to_vec();
                }
                let mut order = ids.to_vec();
                let original: Vec<_> = order.iter().map(|id| id.as_ptr()).collect();
                assert_eq!(move_group(&mut order, &sources, placement), expected != ids);
                assert_eq!(order, expected);
                for id in &order {
                    assert!(original.contains(&id.as_ptr()));
                }
            }
        }
        let mut order = ids.to_vec();
        assert!(!move_group(
            &mut order,
            &ids[..2],
            Destination::After(&ids[1..])
        ));
        assert_eq!(order, ids);
    }
}
