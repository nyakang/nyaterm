//! Desktop ownership and host adapters for NyaScript runs.
use std::collections::{BTreeMap, HashMap, VecDeque};

use futures::channel::oneshot;
use nyaterm_automation_runtime::host::{AutomationError, HostRequest, HostResponse};
use nyaterm_core::automation::{SessionHandle, stream::StreamId};

use crate::models::CredentialAutofillTarget;

mod batch;
mod bindings;
mod editor;
mod host;
mod ownership;
mod runtime;
#[cfg(test)]
mod start_stream_tests;
#[cfg(test)]
mod tests;
mod ui_state;
mod view;

use ui_state::ScriptUiState;

#[derive(Clone)]
pub(in crate::features) enum ScriptTarget {
    Existing { session_id: String, instance: u64 },
    Saved { connection_id: String },
}

#[derive(Clone, Default)]
pub(in crate::features) struct ScriptBindings {
    pub targets: BTreeMap<String, ScriptTarget>,
    pub secrets: BTreeMap<String, CredentialAutofillTarget>,
    frozen_connections: Option<std::sync::Arc<BTreeMap<String, nyaterm_core::SavedConnection>>>,
}

pub(in crate::features) struct ScriptRunView {
    pub id: u64,
    pub document_name: String,
    pub target_label: String,
    pub status: String,
    pub paused: bool,
    pub step: usize,
    pub logs: VecDeque<String>,
    pub finished: bool,
    pub tasks: BTreeMap<u64, ScriptTaskView>,
    evicted_task_through: u64,
    log_bytes: usize,
    log_truncated: bool,
}

#[derive(Default)]
pub(in crate::features) struct ScriptTaskView {
    pub status: String,
    pub line: usize,
    pub column: usize,
    pub session_id: Option<String>,
}

impl ScriptRunView {
    fn task_projection(&mut self, task: u64) -> Option<&mut ScriptTaskView> {
        if task != 0 && task <= self.evicted_task_through && !self.tasks.contains_key(&task) {
            return None;
        }
        if !self.tasks.contains_key(&task) && self.tasks.len() >= 289 {
            // Progress is best effort: a dropped completion must not make the
            // projection grow without bound. Root and recent tasks stay visible.
            if let Some(oldest) = self.tasks.keys().copied().find(|id| *id != 0) {
                self.tasks.remove(&oldest);
                self.evicted_task_through = self.evicted_task_through.max(oldest);
            }
        }
        Some(self.tasks.entry(task).or_default())
    }

    fn trim_completed_tasks(&mut self) {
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

    fn append_log(&mut self, message: String) {
        const LIMIT: usize = 1024 * 1024;
        const MARKER: &str = "[Earlier script log entries were truncated]";
        if message.len() > LIMIT {
            self.logs.clear();
            self.log_bytes = 0;
            self.log_truncated = true;
        } else {
            self.log_bytes += message.len();
            self.logs.push_back(message);
        }
        while self.logs.len() > 1999 || self.log_bytes > LIMIT - MARKER.len() {
            if let Some(old) = self.logs.pop_front() {
                self.log_bytes = self.log_bytes.saturating_sub(old.len());
            }
            self.log_truncated = true;
        }
        if self.log_truncated && self.logs.front().is_none_or(|entry| entry != MARKER) {
            self.logs.push_front(MARKER.into());
            self.log_bytes += MARKER.len();
        }
    }
}

#[derive(Default)]
pub(in crate::features) struct ScriptFeatureState {
    pub ui: ScriptUiState,
    pub runs: Vec<ScriptRunView>,
    next_id: u64,
    next_operation: u64,
    active: HashMap<u64, ActiveRun>,
    owners: HashMap<String, ScriptLease>,
    pending: HashMap<u64, PendingSession>,
    starts: HashMap<String, u64>,
    boundaries: HashMap<String, u64>,
    orphaned_sessions: Vec<SessionHandle>,
}

struct ActiveRun {
    bindings: ScriptBindings,
    connections: std::sync::Arc<BTreeMap<String, nyaterm_core::SavedConnection>>,
    control: nyaterm_automation_runtime::runtime::RunControl,
    access_stamp: (u64, u64),
    worker: Option<nyaterm_automation_runtime::runtime::RunHandle>,
    deferred: VecDeque<DeferredDelivery>,
    operations: HashMap<u64, u64>,
    deliveries:
        std::sync::Arc<std::sync::Mutex<HashMap<SessionHandle, std::sync::Arc<OutputDelivery>>>>,
}

#[derive(Default)]
struct OutputDelivery {
    received: std::sync::atomic::AtomicBool,
    dropped: std::sync::atomic::AtomicBool,
}

enum DeferredDelivery {
    Request {
        request: HostRequest,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
    },
    Payload {
        session: SessionHandle,
        bytes: nyaterm_core::SecretBytes,
        sensitive: bool,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
        started: std::time::Instant,
    },
}

pub(in crate::features) enum ScriptWriteError {
    Backpressure,
    Unavailable(AutomationError),
}

#[derive(Clone)]
struct ScriptLease {
    run: u64,
    handle: SessionHandle,
    stream: StreamId,
    created: bool,
    delivery: Option<std::sync::Arc<OutputDelivery>>,
}

struct PendingSession {
    run: u64,
    reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
    handle: Option<SessionHandle>,
    kind: PendingKind,
    created: bool,
    prepared: Option<nyaterm_terminal_runtime::frame::OutputStreamSubscription>,
}

enum PendingKind {
    Attach,
    Discard,
}
