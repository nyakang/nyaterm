//! Desktop ownership and host adapters for NyaScript runs.
use std::collections::{BTreeMap, HashMap, VecDeque};

use futures::channel::oneshot;
use nyaterm_automation_runtime::host::{AutomationError, HostRequest, HostResponse};
use nyaterm_automation_runtime::syntax::Program;
use nyaterm_core::automation::{SessionHandle, stream::StreamId};

use crate::models::CredentialAutofillTarget;

mod batch;
mod bindings;
mod editor;
mod editor_language;
mod host;
mod ownership;
mod run_history;
mod run_source;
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
    frozen_source: Option<std::sync::Arc<str>>,
    frozen_connections: Option<std::sync::Arc<BTreeMap<String, nyaterm_core::SavedConnection>>>,
    frozen_program: Option<std::sync::Arc<Program>>,
}

use run_history::{ScriptLogBuffer, ScriptRunView};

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
    source_window: Option<nyaterm_ui::NyaWindowHandle>,
}

struct ActiveRun {
    bindings: ScriptBindings,
    connections: std::sync::Arc<BTreeMap<String, nyaterm_core::SavedConnection>>,
    control: nyaterm_automation_runtime::runtime::RunControl,
    access_stamp: (u64, u64),
    worker: Option<nyaterm_automation_runtime::runtime::RunHandle>,
    logs: std::sync::Arc<std::sync::Mutex<ScriptLogBuffer>>,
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
