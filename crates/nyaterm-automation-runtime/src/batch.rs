//! FIFO admission and accounting for NyaScript root runs. The host owns
//! target identities, permission checks, worker cancellation and run IDs.
use std::collections::BTreeSet;

use crate::runtime::MAX_WORKERS;

pub const MAX_TARGETS: usize = 256;

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Summary {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
}

pub struct Batch<T> {
    targets: std::vec::IntoIter<T>,
    active: BTreeSet<u64>,
    concurrency: usize,
    summary: Summary,
}

#[derive(Clone, Copy)]
pub enum Outcome {
    Succeeded,
    Failed,
    Cancelled,
}

impl<T> Batch<T> {
    pub fn new(targets: Vec<T>, concurrency: usize) -> Option<Self> {
        let total = targets.len();
        (total <= MAX_TARGETS).then(|| Self {
            targets: targets.into_iter(),
            active: BTreeSet::new(),
            concurrency: concurrency.clamp(1, MAX_WORKERS),
            summary: Summary {
                total,
                ..Summary::default()
            },
        })
    }

    pub fn queued(&self) -> &[T] {
        self.targets.as_slice()
    }

    pub fn summary(&self) -> Summary {
        self.summary
    }

    pub fn is_finished(&self) -> bool {
        self.queued().is_empty() && self.active.is_empty()
    }

    /// Occupancy includes unrelated runs. A rejected start consumes its
    /// target but leaves the worker slot available to the next target.
    pub fn admit(&mut self, mut occupied: usize, mut start: impl FnMut(T) -> Option<u64>) {
        while occupied < MAX_WORKERS && self.active.len() < self.concurrency {
            let Some(target) = self.targets.next() else {
                break;
            };
            if let Some(id) = start(target)
                && self.active.insert(id)
            {
                occupied += 1;
            } else {
                self.summary.failed += 1;
            }
        }
    }

    pub fn complete(&mut self, id: u64, outcome: Outcome) {
        if !self.active.remove(&id) {
            return;
        }
        match outcome {
            Outcome::Succeeded => self.summary.succeeded += 1,
            Outcome::Failed => self.summary.failed += 1,
            Outcome::Cancelled => self.summary.cancelled += 1,
        }
    }

    pub fn cancel(mut self) -> Summary {
        self.summary.cancelled += self.targets.len() + self.active.len();
        self.summary
    }
}

#[cfg(test)]
mod tests {
    use super::{Batch, MAX_TARGETS, Outcome, Summary};
    use crate::runtime::MAX_WORKERS;

    #[test]
    fn limits_cover_foreign_runs_and_do_not_materialize_waiting_targets() {
        assert!(Batch::new(vec![0; MAX_TARGETS + 1], 1).is_none());
        let mut batch = Batch::new((0..MAX_TARGETS as u64).collect(), usize::MAX).unwrap();
        batch.admit(MAX_WORKERS, |_| panic!("all slots occupied"));
        assert_eq!(batch.queued().len(), MAX_TARGETS);
        batch.admit(MAX_WORKERS - 1, Some);
        assert_eq!(batch.queued()[0], 1);
        batch.admit(1, Some);
        assert_eq!(batch.active.len(), MAX_WORKERS);
        assert_eq!(batch.queued().len(), MAX_TARGETS - MAX_WORKERS);
        assert_eq!(batch.cancel().cancelled, MAX_TARGETS);
    }

    #[test]
    fn failed_starts_reuse_slots_and_late_completions_are_ignored() {
        let mut batch = Batch::new(vec![1, 2, 3, 4], 0).unwrap();
        batch.admit(0, |id| (id != 1).then_some(id));
        assert_eq!(batch.queued(), &[3, 4]);
        batch.complete(8, Outcome::Succeeded);
        batch.complete(2, Outcome::Succeeded);
        batch.complete(2, Outcome::Failed);
        batch.admit(0, Some);
        batch.complete(3, Outcome::Failed);
        batch.admit(0, Some);
        assert!(!batch.is_finished());
        batch.complete(4, Outcome::Cancelled);
        assert!(batch.is_finished());
        assert_eq!(
            batch.summary(),
            Summary {
                total: 4,
                succeeded: 1,
                failed: 2,
                cancelled: 1
            }
        );
    }

    #[test]
    fn cancellation_counts_waiting_and_active_runs_once() {
        let mut batch = Batch::new(vec![1, 2, 3], 2).unwrap();
        batch.admit(0, Some);
        batch.complete(1, Outcome::Succeeded);
        assert_eq!(
            batch.cancel(),
            Summary {
                total: 3,
                succeeded: 1,
                failed: 0,
                cancelled: 2
            }
        );
    }
}
