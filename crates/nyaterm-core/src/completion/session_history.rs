//! Per-session history and reconciliation of input with ordered shell reports.

use crate::completion::privacy::automatic_command_may_be_retained;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::sync::{Arc, Weak};

const COMMAND_HISTORY_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandHistoryLearning {
    GlobalOnly,
    Scoped,
    Deleted,
    Automatic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandHistorySource {
    Manual,
    Ai,
    Mcp,
}

#[derive(Clone)]
pub struct SessionHistoryEntry {
    pub id: String,
    pub command: String,
    pub source: CommandHistorySource,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CommandHistoryFilter {
    #[default]
    All,
    Manual,
    Automatic,
}

impl CommandHistoryFilter {
    fn includes(self, source: CommandHistorySource) -> bool {
        match self {
            Self::All => true,
            Self::Manual => source == CommandHistorySource::Manual,
            Self::Automatic => source != CommandHistorySource::Manual,
        }
    }
}

struct PendingSubmission {
    fingerprint: [u8; 32],
    learning: CommandHistoryLearning,
    execution_id: Option<String>,
}

struct AutomaticReport {
    execution_id: String,
    wire_fingerprint: [u8; 32],
    wrapped: bool,
}

#[derive(Default)]
pub struct SessionCommandHistory {
    entries: Arc<Vec<SessionHistoryEntry>>,
    pending_submissions: VecDeque<PendingSubmission>,
    // Keep wrapper tombstones after completion/deletion for delayed shell reports.
    // No rejected command text is retained here.
    automatic_reports: VecDeque<AutomaticReport>,
    filter: CommandHistoryFilter,
}

fn fingerprint(command: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    let mut lines = command.trim().split("\r\n");
    if let Some(first) = lines.next() {
        digest.update(first.as_bytes());
    }
    for line in lines {
        digest.update(b"\n");
        digest.update(line.as_bytes());
    }
    digest.finalize().into()
}

impl SessionCommandHistory {
    fn record_entry(&mut self, entry: SessionHistoryEntry) {
        let automatic = entry.source != CommandHistorySource::Manual;
        let entries = Arc::make_mut(&mut self.entries);
        entries.insert(0, entry);
        let mut count = 0;
        entries.retain(|entry| {
            if (entry.source != CommandHistorySource::Manual) == automatic {
                count += 1;
            }
            (entry.source != CommandHistorySource::Manual) != automatic
                || count <= COMMAND_HISTORY_LIMIT
        });
    }

    pub fn record(&mut self, command: &str) {
        self.record_entry(SessionHistoryEntry {
            id: crate::uuid(),
            command: command.to_owned(),
            source: CommandHistorySource::Manual,
        });
    }

    fn push_submission(&mut self, submission: PendingSubmission) {
        let automatic = submission.execution_id.is_some();
        if self
            .pending_submissions
            .iter()
            .filter(|pending| pending.execution_id.is_some() == automatic)
            .count()
            >= COMMAND_HISTORY_LIMIT
            && let Some(index) = self
                .pending_submissions
                .iter()
                .position(|pending| pending.execution_id.is_some() == automatic)
        {
            self.pending_submissions.remove(index);
        }
        self.pending_submissions.push_back(submission);
    }

    pub fn record_submission(&mut self, command: &str, learning: CommandHistoryLearning) {
        let fingerprint = fingerprint(command);
        self.retire_automatic(fingerprint);
        self.record(command);
        self.push_submission(PendingSubmission {
            fingerprint,
            learning,
            execution_id: None,
        });
    }

    pub fn record_automatic(
        &mut self,
        execution_id: &str,
        command: &str,
        wire: &str,
        source: CommandHistorySource,
        sensitive: bool,
    ) {
        if self
            .automatic_reports
            .iter()
            .any(|report| report.execution_id == execution_id)
        {
            return;
        }
        if automatic_command_may_be_retained(command, sensitive) {
            self.record_entry(SessionHistoryEntry {
                id: execution_id.to_owned(),
                command: command.to_owned(),
                source,
            });
        }
        self.push_submission(PendingSubmission {
            fingerprint: fingerprint(command),
            learning: CommandHistoryLearning::Automatic,
            execution_id: Some(execution_id.to_owned()),
        });
        self.automatic_reports.push_back(AutomaticReport {
            execution_id: execution_id.to_owned(),
            wire_fingerprint: fingerprint(wire),
            wrapped: wire.contains(execution_id),
        });
        if self.automatic_reports.len() > COMMAND_HISTORY_LIMIT {
            self.automatic_reports.pop_front();
        }
    }

    pub fn take_submission(&mut self, command: &str) -> Option<CommandHistoryLearning> {
        let fingerprint = fingerprint(command);
        // The locally generated marker identifies a wrapper even if the shell
        // changes its whitespace. Never suppress unrelated reports by busy state.
        if self.automatic_reports.iter().any(|report| {
            report.wrapped
                && (report.wire_fingerprint == fingerprint
                    || command.contains(&report.execution_id))
        }) {
            // Some shells report both the wrapper and its logical command.
            // Keep the one-shot logical acknowledgement after the wrapper.
            return Some(CommandHistoryLearning::Automatic);
        }
        if let Some(index) = self
            .pending_submissions
            .iter()
            .position(|entry| entry.fingerprint == fingerprint)
        {
            let learning = self.pending_submissions[index].learning;
            self.pending_submissions.drain(..=index);
            Some(learning)
        } else {
            None
        }
    }

    pub fn note_manual_submission(&mut self, command: &str) {
        self.retire_automatic(fingerprint(command));
    }

    fn retire_automatic(&mut self, fingerprint: [u8; 32]) {
        // HISTCONTROL can omit automatic wrappers entirely. A later explicit
        // user submission must not be claimed by an unacknowledged automatic
        // command with the same text. Wrapper markers remain independently fenced.
        self.pending_submissions
            .retain(|pending| pending.fingerprint != fingerprint || pending.execution_id.is_none());
    }

    pub fn reset_reports(&mut self) {
        self.pending_submissions.clear();
        self.automatic_reports.clear();
    }

    pub fn filter(&self) -> CommandHistoryFilter {
        self.filter
    }

    pub fn set_filter(&mut self, filter: CommandHistoryFilter) {
        self.filter = filter;
    }

    pub fn entries(&self) -> &[SessionHistoryEntry] {
        &self.entries
    }

    /// A hidden panel cannot keep deleted commands alive. A write detaches
    /// existing weak readers and gives the next projection a new identity.
    pub fn view(&self) -> Weak<Vec<SessionHistoryEntry>> {
        Arc::downgrade(&self.entries)
    }

    pub fn remove_from_all<'a>(histories: impl Iterator<Item = &'a mut Self>, command: &str) {
        let fingerprint = fingerprint(command);
        for history in histories {
            if history.entries.iter().any(|entry| entry.command == command) {
                Arc::make_mut(&mut history.entries).retain(|entry| entry.command != command);
            }
            for pending in &mut history.pending_submissions {
                if pending.fingerprint == fingerprint {
                    pending.learning = CommandHistoryLearning::Deleted;
                }
            }
        }
    }
}

impl CommandHistoryFilter {
    pub fn matching_indices(self, entries: &[SessionHistoryEntry], query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (self.includes(entry.source)
                    && (query.is_empty() || entry.command.to_lowercase().contains(&query)))
                .then_some(index)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMAND_HISTORY_LIMIT, CommandHistoryLearning, SessionCommandHistory};

    #[test]
    fn view_identity_changes_only_for_entry_mutations_and_does_not_retain_deleted_rows() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("git status", CommandHistoryLearning::Scoped);
        let view = history.view();
        history.set_filter(super::CommandHistoryFilter::Manual);
        assert!(view.ptr_eq(&history.view()));
        assert_eq!(
            history
                .filter()
                .matching_indices(history.entries(), "  GIT "),
            [0]
        );
        assert!(
            history
                .filter()
                .matching_indices(history.entries(), "x")
                .is_empty()
        );
        SessionCommandHistory::remove_from_all(std::iter::once(&mut history), "other");
        assert!(view.ptr_eq(&history.view()));
        SessionCommandHistory::remove_from_all(std::iter::once(&mut history), "git status");
        assert!(view.upgrade().is_none());
        assert!(history.entries().is_empty());
        assert_eq!(
            history.take_submission("git status"),
            Some(CommandHistoryLearning::Deleted)
        );
    }

    #[test]
    fn delayed_reports_reconcile_each_repeated_submission_once() {
        let mut history = SessionCommandHistory::default();
        for command in ["ls", "ls", "pwd"] {
            history.record_submission(command, CommandHistoryLearning::GlobalOnly);
        }
        for command in ["ls", "ls", "pwd"] {
            assert_eq!(
                history.take_submission(command),
                Some(CommandHistoryLearning::GlobalOnly)
            );
        }
        assert_eq!(
            history
                .entries
                .iter()
                .map(|entry| entry.command.as_str())
                .collect::<Vec<_>>(),
            ["pwd", "ls", "ls"]
        );
        assert!(history.take_submission("ls").is_none());
    }

    #[test]
    fn unmatched_reports_preserve_later_pending_submissions() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("ll", CommandHistoryLearning::GlobalOnly);
        history.record_submission("pwd", CommandHistoryLearning::GlobalOnly);
        assert!(history.take_submission("ls -l").is_none());
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::GlobalOnly)
        );
        assert!(history.take_submission("ll").is_none());
    }

    #[test]
    fn osc_only_reports_do_not_consume_unrelated_pending_input() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("ls", CommandHistoryLearning::GlobalOnly);
        assert!(history.take_submission("pwd").is_none());
        assert_eq!(
            history.take_submission("ls"),
            Some(CommandHistoryLearning::GlobalOnly)
        );
    }

    #[test]
    fn matching_later_reports_retire_earlier_unreported_input() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("unreported", CommandHistoryLearning::GlobalOnly);
        history.record_submission("pwd", CommandHistoryLearning::GlobalOnly);
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::GlobalOnly)
        );
        assert!(history.take_submission("unreported").is_none());
    }

    #[test]
    fn unintegrated_shell_history_and_pending_evidence_stay_bounded() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("oldest", CommandHistoryLearning::GlobalOnly);
        for _ in 0..COMMAND_HISTORY_LIMIT {
            history.record_submission("ls", CommandHistoryLearning::GlobalOnly);
        }
        assert_eq!(history.entries.len(), COMMAND_HISTORY_LIMIT);
        assert_eq!(history.pending_submissions.len(), COMMAND_HISTORY_LIMIT);
        assert!(history.take_submission("oldest").is_none());
    }
}

#[cfg(test)]
mod automatic_tests {
    use super::{
        COMMAND_HISTORY_LIMIT, CommandHistoryFilter, CommandHistoryLearning, CommandHistorySource,
        SessionCommandHistory,
    };

    #[test]
    fn automatic_history_preserves_scripts_without_learning_and_reconciles_wrappers() {
        let mut history = SessionCommandHistory::default();
        let command = "printf first\nprintf second";
        let wire = "__DF_CMD_START_unique__; printf first\nprintf second";
        history.record_automatic("unique", command, wire, CommandHistorySource::Ai, false);
        history.record_automatic("unique", command, wire, CommandHistorySource::Ai, false);
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].command, command);
        assert_eq!(history.entries[0].source, CommandHistorySource::Ai);
        assert_eq!(
            history.take_submission(command),
            Some(CommandHistoryLearning::Automatic)
        );
        assert_eq!(
            history.take_submission(wire),
            Some(CommandHistoryLearning::Automatic)
        );
        assert_eq!(
            history.take_submission(wire),
            Some(CommandHistoryLearning::Automatic)
        );
        history.record_automatic(
            "second",
            command,
            "__DF_CMD_START_second__",
            CommandHistorySource::Mcp,
            false,
        );
        assert_eq!(history.entries.len(), 2);
        assert_ne!(history.entries[0].id, history.entries[1].id);
        assert!(CommandHistoryFilter::Automatic.includes(history.entries[0].source));
        assert!(!CommandHistoryFilter::Manual.includes(history.entries[0].source));
    }

    #[test]
    fn automatic_history_wrapper_before_logical_report_does_not_hide_later_manual_input() {
        let mut history = SessionCommandHistory::default();
        history.record_automatic(
            "first",
            "pwd",
            "__DF_CMD_START_first__",
            CommandHistorySource::Ai,
            false,
        );
        assert_eq!(
            history.take_submission("__DF_CMD_START_first__"),
            Some(CommandHistoryLearning::Automatic)
        );
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::Automatic)
        );
        history.record_automatic(
            "second",
            "pwd",
            "__DF_CMD_START_second__",
            CommandHistorySource::Ai,
            false,
        );
        assert_eq!(
            history.take_submission("__DF_CMD_START_second__"),
            Some(CommandHistoryLearning::Automatic)
        );
        history.record_submission("pwd", CommandHistoryLearning::Scoped);
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::Scoped)
        );
        assert!(history.take_submission("pwd").is_none());
    }

    #[test]
    fn automatic_history_without_shell_acknowledgement_does_not_consume_manual_reuse() {
        let mut history = SessionCommandHistory::default();
        history.record_automatic(
            "ignored",
            "pwd",
            "__DF_CMD_START_ignored__",
            CommandHistorySource::Ai,
            false,
        );
        history.note_manual_submission("pwd");
        assert!(history.take_submission("pwd").is_none());
        assert_eq!(
            history.take_submission("__DF_CMD_START_ignored__"),
            Some(CommandHistoryLearning::Automatic)
        );
    }

    #[test]
    fn automatic_retention_never_evicts_manual_entries_and_evidence_is_bounded() {
        let mut history = SessionCommandHistory::default();
        history.record_submission("manual", CommandHistoryLearning::GlobalOnly);
        let manual_id = history.entries[0].id.clone();
        for index in 0..COMMAND_HISTORY_LIMIT + 10 {
            let id = format!("execution-{index}");
            history.record_automatic(
                &id,
                "pwd",
                &format!("__DF_CMD_START_{id}__"),
                CommandHistorySource::Ai,
                false,
            );
        }
        assert_eq!(history.entries.len(), COMMAND_HISTORY_LIMIT + 1);
        assert_eq!(history.entries.last().unwrap().id, manual_id);
        assert_eq!(history.automatic_reports.len(), COMMAND_HISTORY_LIMIT);
        assert_eq!(history.pending_submissions.len(), COMMAND_HISTORY_LIMIT + 1);
        assert_eq!(
            history.take_submission("manual"),
            Some(CommandHistoryLearning::GlobalOnly)
        );
    }

    #[test]
    fn rejected_commands_have_only_fingerprints_and_do_not_return_through_shell_reports() {
        for (command, sensitive) in [
            ("echo ordinary", true),
            ("export TOKEN=fixture", false),
            ("echo x\x1b[0m", false),
        ] {
            let mut history = SessionCommandHistory::default();
            history.record_automatic(
                "private-id",
                command,
                "__DF_CMD_START_private-id__",
                CommandHistorySource::Mcp,
                sensitive,
            );
            assert!(history.entries.is_empty());
            assert_eq!(
                history.take_submission(command),
                Some(CommandHistoryLearning::Automatic)
            );
            assert_eq!(
                history.take_submission("__DF_CMD_START_private-id__"),
                Some(CommandHistoryLearning::Automatic)
            );
            assert!(history.take_submission("ordinary manual command").is_none());
        }
    }

    #[test]
    fn raw_cli_repeated_executions_and_manual_reports_reconcile_in_order() {
        let mut history = SessionCommandHistory::default();
        history.record_automatic("one", "pwd", "pwd\r", CommandHistorySource::Ai, false);
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::Automatic)
        );
        history.record_submission("pwd", CommandHistoryLearning::Scoped);
        history.record_automatic("two", "pwd", "pwd\r", CommandHistorySource::Mcp, false);

        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::Scoped)
        );
        assert_eq!(
            history.take_submission("pwd"),
            Some(CommandHistoryLearning::Automatic)
        );
        assert!(history.take_submission("pwd").is_none());
        assert_eq!(history.entries.len(), 3);
    }

    #[test]
    fn reconnect_preserves_entries_but_retires_old_report_evidence() {
        let mut history = SessionCommandHistory::default();
        history.record_automatic(
            "old",
            "pwd",
            "__DF_CMD_START_old__",
            CommandHistorySource::Ai,
            false,
        );
        history.filter = CommandHistoryFilter::Automatic;
        let id = history.entries[0].id.clone();
        history.reset_reports();
        assert_eq!(history.entries[0].id, id);
        assert!(history.filter == CommandHistoryFilter::Automatic);
        assert!(history.take_submission("pwd").is_none());
        assert!(history.take_submission("__DF_CMD_START_old__").is_none());
    }
}
