//! Per-direction FIFO policy. Desktop supplies live row status and keeps
//! worker handles, cancellation and completion events in the opaque payload.
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferJobStatus {
    Queued,
    Running,
    Paused,
    Cancelling,
    Cancelled,
    Completed,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Download,
    Upload,
    Copy,
    Delete,
}

#[derive(PartialEq, Eq)]
enum Slot {
    Waiting,
    Held,
    Released,
}

struct Entry<T> {
    direction: Direction,
    slot: Slot,
    row: Option<usize>,
    task: T,
}

pub struct Queue<T> {
    entries: HashMap<String, Entry<T>>,
    waiting: VecDeque<String>,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            waiting: VecDeque::new(),
        }
    }
}

impl<T> Queue<T> {
    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn enqueue(&mut self, id: String, direction: Direction, task: T) {
        self.waiting.push_back(id.clone());
        self.entries.insert(
            id,
            Entry {
                direction,
                slot: Slot::Waiting,
                row: None,
                task,
            },
        );
    }

    pub fn drain(&mut self) -> impl Iterator<Item = T> {
        self.waiting.clear();
        self.entries.drain().map(|(_, entry)| entry.task)
    }

    /// Visit managed rows only. Returning None retires a task whose terminal
    /// event is pending, e.g. cancellation before first admission.
    /// Retired payloads are returned to the caller for asynchronous cleanup.
    pub fn reconcile<R>(
        &mut self,
        rows: &mut [R],
        download: u32,
        upload: u32,
        id: fn(&R) -> &str,
        status: fn(&mut R, &T) -> Option<TransferJobStatus>,
        mut admit: impl FnMut(&mut R, Direction, &mut T),
    ) -> Vec<T> {
        use TransferJobStatus::{
            Cancelled, Cancelling, Completed, Failed, Paused, Queued, Running,
        };
        if self.entries.is_empty() {
            return Vec::new();
        }
        let limit = |value: u32| value.clamp(1, 10).saturating_sub(1).max(1) as usize;
        let mut available = [
            limit(download),
            limit(upload),
            limit(download.min(upload)),
            2,
        ];
        for entry in self.entries.values_mut() {
            entry.row = None;
        }
        // Existing waiters precede readmissions. Multiple resumes append in row order.
        for (index, row) in rows.iter_mut().enumerate() {
            let Some(entry) = self.entries.get_mut(id(row)) else {
                continue;
            };
            match status(row, &entry.task) {
                None | Some(Cancelled | Completed | Failed) => continue,
                Some(Paused) => entry.slot = Slot::Released,
                Some(Queued) => {
                    if entry.slot != Slot::Waiting {
                        self.waiting.push_back(id(row).to_owned());
                        entry.slot = Slot::Waiting;
                    }
                }
                Some(Running | Cancelling) => {
                    // Cancellation holds a previous slot, but cannot reclaim a paused one.
                    if entry.slot == Slot::Held {
                        let quota = &mut available[entry.direction as usize];
                        *quota = quota.saturating_sub(1);
                    } else {
                        entry.slot = Slot::Released;
                    }
                }
            }
            entry.row = Some(index);
        }
        let retired = self
            .entries
            .extract_if(|_, entry| entry.row.is_none())
            .map(|(_, entry)| entry.task)
            .collect();
        self.waiting.retain(|id| {
            let Some(entry) = self.entries.get_mut(id) else {
                return false;
            };
            if entry.slot != Slot::Waiting {
                return false;
            }
            let quota = &mut available[entry.direction as usize];
            if *quota == 0 {
                return true;
            }
            *quota -= 1;
            entry.slot = Slot::Held;
            let row = &mut rows[entry.row.expect("live transfer row")];
            admit(row, entry.direction, &mut entry.task);
            false
        });
        retired
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Direction::{Copy, Delete, Download, Upload},
        Queue, TransferJobStatus,
    };
    use TransferJobStatus::{Cancelling, Completed, Paused, Queued, Running};

    type Row = (&'static str, TransferJobStatus);

    fn step(
        queue: &mut Queue<&'static str>,
        rows: &mut [Row],
        down: u32,
        up: u32,
    ) -> (Vec<&'static str>, Vec<&'static str>) {
        let mut started = Vec::new();
        let retired = queue.reconcile(
            rows,
            down,
            up,
            |row| row.0,
            |row, _| Some(row.1),
            |row, _, task| {
                assert_eq!(*task, row.0);
                row.1 = Running;
                started.push(*task);
            },
        );
        (started, retired)
    }

    #[test]
    fn deletion_is_independent_and_copy_uses_the_smaller_limit() {
        let mut q = Queue::default();
        let mut rows = Vec::new();
        for (id, direction) in [
            ("c1", Copy),
            ("c2", Copy),
            ("d1", Download),
            ("d2", Download),
            ("u1", Upload),
            ("u2", Upload),
            ("x1", Delete),
            ("x2", Delete),
            ("x3", Delete),
        ] {
            q.enqueue(id.into(), direction, id);
            rows.push((id, Queued));
        }
        rows.reverse();
        assert_eq!(
            step(&mut q, &mut rows, 0, 3).0,
            ["c1", "d1", "u1", "u2", "x1", "x2"]
        );
        assert_eq!(step(&mut q, &mut rows, 3, 3).0, ["c2", "d2"]);
        rows[1].1 = Completed;
        let (started, retired) = step(&mut q, &mut rows, 0, 0);
        assert_eq!(started, ["x3"]);
        assert_eq!(retired, ["x2"]);
    }

    #[test]
    fn resumes_follow_existing_waiters_and_cancelling_only_keeps_held_slots() {
        let mut q = Queue::default();
        for id in ["a", "b", "c", "d"] {
            q.enqueue(id.into(), Download, id);
        }
        let mut rows = ["b", "a", "c", "d"].map(|id| (id, Queued));
        assert_eq!(step(&mut q, &mut rows, 3, 1).0, ["a", "b"]);
        rows[0].1 = Paused;
        rows[1].1 = Paused;
        assert_eq!(step(&mut q, &mut rows, 1, 1).0, ["c"]);
        rows[2].1 = Cancelling;
        rows[0].1 = Queued;
        rows[1].1 = Queued;
        assert!(step(&mut q, &mut rows, 1, 1).0.is_empty());
        rows[2].1 = Completed;
        assert_eq!(step(&mut q, &mut rows, 3, 1).0, ["d", "b"]);
        rows[0].1 = Paused;
        assert!(step(&mut q, &mut rows, 1, 1).0.is_empty());
        rows[0].1 = Cancelling;
        rows[3].1 = Completed;
        assert_eq!(step(&mut q, &mut rows, 1, 1).0, ["a"]);
    }

    #[test]
    fn missing_rows_retire_once_and_history_never_enters_the_waiting_list() {
        let mut q = Queue::default();
        q.enqueue("gone".into(), Upload, "gone");
        q.enqueue("live".into(), Upload, "live");
        let mut rows = vec![("historical", Completed); 10000];
        rows.push(("live", Queued));
        let (started, retired) = step(&mut q, &mut rows, 1, 1);
        assert_eq!(started, ["live"]);
        assert_eq!(retired, ["gone"]);
        assert!(q.waiting.is_empty());
        assert_eq!(q.entries.len(), 1);
        assert_eq!(step(&mut q, &mut [], 1, 1).1, ["live"]);
        assert!(q.is_empty());
    }
}
