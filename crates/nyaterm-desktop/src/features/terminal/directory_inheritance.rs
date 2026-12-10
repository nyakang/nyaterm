use std::collections::HashMap;

/// One-shot input ownership, independent of the asynchronous SSH start task.
#[derive(Default)]
pub(super) struct PendingDirectoryInheritance {
    next_token: u64,
    pending: HashMap<String, u64>,
}

impl PendingDirectoryInheritance {
    pub(super) fn arm(&mut self, session_id: String) -> u64 {
        self.next_token = self.next_token.wrapping_add(1);
        self.pending.insert(session_id, self.next_token);
        self.next_token
    }

    pub(super) fn take(&mut self, session_id: &str, token: u64) -> bool {
        if self.pending.get(session_id) != Some(&token) {
            return false;
        }
        self.pending.remove(session_id);
        true
    }

    pub(super) fn cancel(&mut self, session_id: &str) {
        self.pending.remove(session_id);
    }

    pub(super) fn clear(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::PendingDirectoryInheritance;

    #[test]
    fn cancellation_and_rearming_never_revalidate_old_commands() {
        let mut pending = PendingDirectoryInheritance::default();
        let old = pending.arm("one".into());
        let other = pending.arm("two".into());
        pending.cancel("one");
        let new = pending.arm("one".into());
        assert!(!pending.take("one", old));
        assert!(!pending.take("two", new));
        assert!(pending.take("one", new));
        assert!(!pending.take("one", new));
        assert!(pending.take("two", other));
        let waiting = pending.arm("three".into());
        pending.clear();
        assert!(!pending.take("three", waiting));
    }
}
