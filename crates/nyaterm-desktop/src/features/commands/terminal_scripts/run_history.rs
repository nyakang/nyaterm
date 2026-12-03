//! Bounded, memory-only run observations. These are never application diagnostics.
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fmt::Write as _,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use nyaterm_automation_runtime::{host::AutomationError, syntax::SourceLocation};

use super::ScriptFeatureState;

const LOG_BYTES: usize = 1024 * 1024;
const LOG_ENTRIES: usize = 2000;
const HISTORY_BYTES: usize = 64 * 1024 * 1024;
const HISTORY_RUNS: usize = 512;
const TRUNCATED: &str = "[Earlier script log entries were truncated]";

#[derive(Clone)]
pub(in crate::features) struct ScriptLogEntry {
    pub sequence: u64,
    pub elapsed: Duration,
    pub task: Option<u64>,
    pub location: Option<SourceLocation>,
    pub message: Arc<str>,
    truncated: bool,
    global: bool,
}

pub(super) struct ScriptLogBuffer {
    started: Instant,
    entries: VecDeque<ScriptLogEntry>,
    closed: bool,
    next_sequence: u64,
}

impl ScriptLogBuffer {
    pub fn new(started: Instant) -> Self {
        Self {
            started,
            entries: VecDeque::new(),
            closed: false,
            next_sequence: 1,
        }
    }

    pub fn push(&mut self, task: u64, location: SourceLocation, message: String, global: bool) {
        // Runtime limits the lifetime payload and entry count. Closing under this
        // same lock makes manual cancellation's final drain an exact boundary.
        if !self.closed && self.entries.len() < LOG_ENTRIES {
            let sequence = self.next_sequence;
            self.next_sequence += 1;
            self.entries.push_back(ScriptLogEntry {
                sequence,
                elapsed: self.started.elapsed(),
                task: Some(task),
                location: Some(location),
                message: message.into(),
                truncated: false,
                global,
            });
        }
    }

    pub fn drain(&mut self) -> impl Iterator<Item = ScriptLogEntry> + '_ {
        self.entries.drain(..)
    }

    pub fn close(&mut self) {
        self.closed = true;
    }
}

#[derive(Clone)]
pub(in crate::features) struct ScriptRunView {
    pub id: u64,
    pub document_name: String,
    pub target_label: String,
    pub status: String,
    pub paused: bool,
    pub step: usize,
    pub logs: VecDeque<ScriptLogEntry>,
    pub finished: bool,
    pub tasks: BTreeMap<u64, ScriptTaskView>,
    pub source: Arc<str>,
    pub started_at: SystemTime,
    pub error: Option<AutomationError>,
    pub selected_task: Option<u64>,
    started: Instant,
    duration: Option<Duration>,
    evicted_task_through: u64,
    log_bytes: usize,
}

#[derive(Clone, Default)]
pub(in crate::features) struct ScriptTaskView {
    pub status: String,
    pub line: usize,
    pub column: usize,
    pub session_id: Option<String>,
}

impl ScriptRunView {
    pub fn new(
        id: u64,
        document_name: String,
        target_label: String,
        source: Arc<str>,
        started: Instant,
    ) -> Self {
        Self {
            id,
            document_name,
            target_label,
            source,
            started,
            started_at: SystemTime::now(),
            status: "compiling".into(),
            paused: false,
            step: 0,
            logs: VecDeque::new(),
            finished: false,
            tasks: BTreeMap::new(),
            error: None,
            selected_task: None,
            duration: None,
            evicted_task_through: 0,
            log_bytes: 0,
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.duration.unwrap_or_else(|| self.started.elapsed())
    }

    pub fn finish(&mut self, status: &str) {
        // Cancellation is also used internally to release successful workers.
        self.duration.get_or_insert_with(|| self.started.elapsed());
        self.status = status.into();
        self.finished = true;
        self.paused = false;
    }

    pub fn task_projection(&mut self, task: u64) -> Option<&mut ScriptTaskView> {
        if task != 0 && task <= self.evicted_task_through && !self.tasks.contains_key(&task) {
            return None;
        }
        if !self.tasks.contains_key(&task)
            && self.tasks.len() >= 289
            && let Some(oldest) = self.tasks.keys().copied().find(|id| *id != 0)
        {
            self.tasks.remove(&oldest);
            self.evicted_task_through = self.evicted_task_through.max(oldest);
        }
        Some(self.tasks.entry(task).or_default())
    }

    pub fn trim_completed_tasks(&mut self) {
        let completed: Vec<_> = self
            .tasks
            .iter()
            .filter(|(id, task)| {
                **id != 0 && matches!(task.status.as_str(), "succeeded" | "failed" | "cancelled")
            })
            .map(|(id, _)| *id)
            .collect();
        for id in completed.iter().take(completed.len().saturating_sub(256)) {
            self.tasks.remove(id);
            self.evicted_task_through = self.evicted_task_through.max(*id);
        }
    }

    pub fn append_log(&mut self, entry: ScriptLogEntry) {
        let elapsed = entry.elapsed;
        let mut truncated = self.logs.front().is_some_and(|entry| entry.truncated);
        if truncated {
            let old = self.logs.pop_front().expect("truncation marker");
            self.log_bytes -= old.message.len();
        }
        if entry.message.len() <= LOG_BYTES - TRUNCATED.len() {
            self.log_bytes += entry.message.len();
            self.logs.push_back(entry);
        } else {
            truncated = true;
        }
        while self.logs.len() > LOG_ENTRIES - 1 || self.log_bytes > LOG_BYTES - TRUNCATED.len() {
            if let Some(old) = self.logs.pop_front() {
                self.log_bytes -= old.message.len();
            }
            truncated = true;
        }
        if truncated {
            self.logs.push_front(ScriptLogEntry {
                sequence: 0,
                elapsed,
                task: None,
                location: None,
                message: TRUNCATED.into(),
                truncated: true,
                global: true,
            });
            self.log_bytes += TRUNCATED.len();
        }
    }

    pub fn record_error(&mut self, error: AutomationError) {
        if error.line > 0 {
            self.step = error.line;
        }
        self.append_log(ScriptLogEntry {
            sequence: self.logs.back().map_or(1, |entry| entry.sequence + 1),
            elapsed: self.elapsed(),
            task: error.task,
            location: (error.line > 0).then_some(SourceLocation {
                line: error.line,
                column: error.column,
            }),
            message: error.message.clone().into(),
            truncated: false,
            global: true,
        });
        self.error = Some(error);
    }

    /// Preserve the original message-only export for existing text workflows.
    pub fn plain_log(&self) -> String {
        self.logs
            .iter()
            .map(|entry| entry.message.as_ref())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn export_snapshot(&self) -> Self {
        let mut snapshot = self.clone();
        snapshot.duration = Some(self.elapsed());
        snapshot
    }

    pub fn report(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "NyaScript run report\nRun: {}\nScript: {}\nTargets: {}",
            self.id, self.document_name, self.target_label
        );
        let started = time::OffsetDateTime::from(self.started_at)
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        let _ = writeln!(
            text,
            "Started: {started}\nStatus: {}\nDuration: {} ms",
            self.status,
            self.elapsed().as_millis()
        );
        if self.finished
            && let Some(duration) = self.duration
        {
            let ended = self
                .started_at
                .checked_add(duration)
                .unwrap_or(self.started_at);
            let ended = time::OffsetDateTime::from(ended)
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            let _ = writeln!(text, "Ended: {ended}");
        }
        if let Some(error) = &self.error {
            let _ = writeln!(
                text,
                "Error: {:?} | task {} | {}:{} | {}",
                error.kind,
                error
                    .task
                    .map_or_else(|| "-".into(), |task| task.to_string()),
                error.line,
                error.column,
                error.message
            );
        }
        text.push_str("\nLogs:\n");
        for entry in &self.logs {
            let _ = writeln!(text, "{} {}", entry.label("task"), entry.message);
        }
        text
    }

    fn retained_bytes(&self) -> usize {
        self.log_bytes
            + self.document_name.len()
            + self.target_label.len()
            + self.status.len()
            + self.error.as_ref().map_or(0, |error| error.message.len())
            + self.logs.len() * std::mem::size_of::<ScriptLogEntry>()
            + self
                .tasks
                .values()
                .map(|task| {
                    std::mem::size_of::<ScriptTaskView>()
                        + task.status.len()
                        + task.session_id.as_ref().map_or(0, String::len)
                })
                .sum::<usize>()
    }
}

impl ScriptLogEntry {
    pub fn matches_task(&self, task: Option<u64>) -> bool {
        self.global || task.is_none() || self.task.is_none() || self.task == task
    }

    pub fn label(&self, task_label: &str) -> String {
        let mut label = if self.sequence > 0 {
            format!("[#{}] ", self.sequence)
        } else {
            String::new()
        };
        let _ = write!(label, "[+{} ms]", self.elapsed.as_millis());
        if let Some(task) = self.task {
            let _ = write!(label, " [{task_label} {task}]");
        }
        if let Some(location) = self.location {
            let _ = write!(label, " [{}:{}]", location.line, location.column);
        }
        label
    }
}

impl ScriptFeatureState {
    pub(super) fn trim_run_history(&mut self) {
        self.trim_run_history_to(HISTORY_BYTES, HISTORY_RUNS);
    }

    fn trim_run_history_to(&mut self, bytes: usize, count: usize) {
        while self.runs.len() > count || self.retained_run_bytes() > bytes {
            let Some(index) = self.runs.iter().position(|run| {
                run.finished
                    && self
                        .ui
                        .batch
                        .as_ref()
                        .is_none_or(|batch| !batch.active.contains(&run.id))
            }) else {
                break;
            };
            let run = self.runs.remove(index);
            if self.ui.selected_run == Some(run.id) {
                self.ui.selected_run = None;
            }
        }
    }

    fn retained_run_bytes(&self) -> usize {
        let mut sources = HashSet::new();
        self.runs
            .iter()
            .map(|run| {
                let source = if sources.insert(Arc::as_ptr(&run.source) as *const u8 as usize) {
                    run.source.len()
                } else {
                    0
                };
                source + run.retained_bytes()
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::{LOG_BYTES, ScriptLogBuffer, ScriptLogEntry, ScriptRunView};
    use crate::features::commands::terminal_scripts::ScriptFeatureState;
    use nyaterm_automation_runtime::{
        host::{AutomationError, ErrorKind},
        syntax::SourceLocation,
    };
    use std::{
        sync::Arc,
        time::{Duration, Instant, SystemTime},
    };

    fn entry(task: u64, line: usize, message: &str) -> ScriptLogEntry {
        ScriptLogEntry {
            sequence: task,
            elapsed: Duration::from_millis(task),
            task: Some(task),
            location: Some(SourceLocation { line, column: 2 }),
            message: message.into(),
            truncated: false,
            global: false,
        }
    }
    fn run(id: u64, source: Arc<str>) -> ScriptRunView {
        ScriptRunView::new(
            id,
            "Inspection".into(),
            "target: router".into(),
            source,
            Instant::now(),
        )
    }

    #[test]
    fn interleaved_logs_and_report_keep_task_locations_and_legacy_text() {
        let mut run = run(1, Arc::from("private source must not appear in reports"));
        run.started_at = SystemTime::UNIX_EPOCH;
        run.append_log(entry(1, 12, "first"));
        run.append_log(entry(2, 34, "second"));
        assert_eq!(run.plain_log(), "first\nsecond");
        let mut error = AutomationError::new(ErrorKind::Timeout, "No prompt");
        error.task = Some(2);
        error.line = 35;
        error.column = 8;
        run.record_error(error);
        run.finish("failed");
        let report = run.report();
        assert!(report.contains("[task 1] [12:2] first"));
        assert!(report.contains("[task 2] [34:2] second"));
        assert!(report.contains("Timeout | task 2 | 35:8 | No prompt"));
        assert!(report.contains("target: router"));
        assert!(report.contains("1970-01-01T00:00:00Z"));
        assert!(!report.contains(run.source.as_ref()));
    }

    #[test]
    fn cancellation_closes_and_drains_accepted_logs_once() {
        let mut buffer = ScriptLogBuffer::new(Instant::now());
        buffer.push(
            3,
            SourceLocation { line: 7, column: 9 },
            "accepted".into(),
            false,
        );
        buffer.close();
        buffer.push(
            3,
            SourceLocation { line: 8, column: 1 },
            "too late".into(),
            false,
        );
        let logs: Vec<_> = buffer.drain().collect();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].message.as_ref(), "accepted");
        assert_eq!(logs[0].task, Some(3));
        assert_eq!(logs[0].sequence, 1);
        assert_eq!(buffer.drain().count(), 0);
    }

    #[test]
    fn log_budget_keeps_one_marker_and_retains_final_error() {
        let mut run = run(1, Arc::from(""));
        for _ in 0..2200 {
            run.append_log(entry(1, 2, &"x".repeat(600)));
        }
        run.record_error(AutomationError::new(ErrorKind::Host, "Unavailable"));
        assert!(run.log_bytes <= LOG_BYTES);
        assert!(run.logs.len() <= 2000);
        assert_eq!(run.logs.iter().filter(|entry| entry.truncated).count(), 1);
        assert_eq!(run.error.as_ref().unwrap().message, "Unavailable");
    }

    #[test]
    fn sequence_survives_drains_and_task_filter_keeps_global_messages() {
        let mut buffer = ScriptLogBuffer::new(Instant::now());
        buffer.push(
            7,
            SourceLocation { line: 4, column: 1 },
            "first".into(),
            false,
        );
        let first = buffer.drain().next().unwrap();
        buffer.push(
            3,
            SourceLocation { line: 2, column: 1 },
            "second".into(),
            false,
        );
        let second = buffer.drain().next().unwrap();
        assert_eq!((first.sequence, second.sequence), (1, 2));
        assert!(first.matches_task(Some(7)));
        assert!(!second.matches_task(Some(7)));
        let mut global = entry(1, 1, "run error");
        global.task = None;
        assert!(global.matches_task(Some(7)));
        assert!(second.matches_task(None));
        buffer.push(
            3,
            SourceLocation { line: 5, column: 1 },
            "Script log truncated".into(),
            true,
        );
        let marker = buffer.drain().next().unwrap();
        assert!(marker.matches_task(Some(7)));
        let ordinary = entry(3, 5, "Script log truncated");
        assert!(!ordinary.matches_task(Some(7)));
    }

    #[test]
    fn history_counts_shared_source_once_and_evicts_only_completed_runs() {
        let source: Arc<str> = Arc::from("x".repeat(4096));
        let mut state = ScriptFeatureState::default();
        state.runs.push(run(1, source.clone()));
        state.runs.push(run(2, source.clone()));
        let without_shared = state
            .runs
            .iter()
            .map(ScriptRunView::retained_bytes)
            .sum::<usize>();
        assert_eq!(state.retained_run_bytes(), without_shared + source.len());
        state.runs[0].finish("succeeded");
        state.ui.selected_run = Some(1);
        state.trim_run_history_to(1, 512);
        assert_eq!(state.runs.len(), 1);
        assert_eq!(state.runs[0].id, 2);
        assert!(state.ui.selected_run.is_none());
    }
}
