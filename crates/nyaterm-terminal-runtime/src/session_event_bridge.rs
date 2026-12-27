use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedReceiver;
use nyaterm_transport::{
    SessionDrainStats, SessionEvent, SessionEventConsumerId, SessionManager, TrzszDetector,
    ZmodemDetector,
};

use crate::frame::{TerminalFrameOutputSubmission, TerminalFramePipeline};
use nyaterm_core::runtime::wake::{ANY_INTEREST, EventWake};
use nyaterm_recording::pipeline::RecordingWriteHandle;

mod encoding_change;

/// Owned work item: run off the UI thread while logical input is suspended.
pub struct SessionEncodingChange {
    state: Arc<SessionEventBridgeState>,
    session_manager: Arc<SessionManager>,
    session_id: String,
    token: String,
    encoding: nyaterm_core::character_encoding::CharacterEncoding,
    cancelled: Arc<AtomicBool>,
}

const SESSION_EVENT_BRIDGE_DRAIN_BATCH: usize = 512;
const SESSION_EVENT_BRIDGE_OUTPUT_BUDGET: usize = 2 * 1024 * 1024;
const SESSION_EVENT_BRIDGE_IDLE_SLEEP: Duration = Duration::from_millis(4);
const SESSION_EVENT_BRIDGE_BUSY_SLEEP: Duration = Duration::from_millis(1);
const SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
const SESSION_EVENT_BRIDGE_UI_OUTPUT_LOW_WATERMARK: usize =
    SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT / 2;
const SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT: usize = 8192;
const SESSION_EVENT_BRIDGE_UI_EVENT_LOW_WATERMARK: usize = SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT / 2;
const SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE: usize = 8 * 1024 * 1024;
const SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_LOW_WATERMARK: usize =
    SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE / 2;
const SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_EVENTS: usize = 4;
const SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_WINDOW: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, Default)]
pub struct SessionEventBridgeStats {
    pub direct_output_events: u64,
    pub direct_output_bytes: u64,
    pub direct_backpressure_events: u64,
    pub direct_backpressure_bytes: u64,
    pub drained_ui_events: usize,
    pub drained_ui_output_bytes: usize,
    pub ui_queued_events: usize,
    pub ui_queued_output_bytes: usize,
    pub source_queued_events: usize,
    pub source_queued_output_bytes: usize,
    pub dropped_output_bytes: usize,
}

#[derive(Debug, Default)]
pub struct SessionEventBridgeDrain {
    pub events: Vec<SessionEvent>,
    pub stats: SessionEventBridgeStats,
}

pub struct SessionEventBridge {
    state: Arc<SessionEventBridgeState>,
    session_manager: Arc<SessionManager>,
    consumer_id: SessionEventConsumerId,
    worker: Option<thread::JoinHandle<()>>,
}

struct SessionEventBridgeState {
    control: Mutex<SessionEventBridgeControl>,
    transfer_gate: Mutex<()>,
    ui_queue: SessionEventBridgeQueue,
    /// Handed to `NyaTermApp::start_runtime_data_plane_drain` once, at window open.
    ui_queue_wake_rx: Mutex<Option<UnboundedReceiver<()>>>,
    source_queued_events: AtomicUsize,
    source_queued_output_bytes: AtomicUsize,
    direct_output_events: AtomicU64,
    direct_output_bytes: AtomicU64,
    direct_backpressure_events: AtomicU64,
    direct_backpressure_bytes: AtomicU64,
    stop: AtomicBool,
}

#[derive(Default)]
struct SessionEventBridgeControl {
    owned_sessions: HashSet<String>,
    protocol_consumers: HashMap<String, SessionEventConsumerId>,
    ui_routed_sessions: HashSet<String>,
    /// A UI handoff remains ordered until the UI has submitted its whole drain
    /// to the frame worker, including events already removed from `ui_queue`.
    pending_ui_sessions: HashSet<String>,
    encoding: String,
    // Read-only projection of effective session metadata, including temporary overrides.
    session_encodings: HashMap<String, String>,
    scrollback_limit: usize,
    source_queued_events: usize,
    source_queued_output_bytes: usize,
}

#[derive(Clone, Copy, Debug)]
struct SessionEventBridgeSidebandProbe {
    events_remaining: usize,
    expires_at: Instant,
}

#[derive(Clone)]
struct SessionEventBridgeQueue {
    inner: Arc<Mutex<SessionEventBridgeQueueInner>>,
    /// Signalled after every push. `None` only in the queue's own unit tests.
    wake: Option<EventWake>,
}

#[derive(Default)]
struct SessionEventBridgeQueueInner {
    events: VecDeque<SessionEvent>,
    queued_output_bytes: usize,
}

impl SessionEventBridge {
    pub fn prepare_encoding_change(
        &self,
        session_id: String,
        token: String,
        encoding: nyaterm_core::character_encoding::CharacterEncoding,
        cancelled: Arc<AtomicBool>,
    ) -> SessionEncodingChange {
        SessionEncodingChange {
            state: self.state.clone(),
            session_manager: self.session_manager.clone(),
            session_id,
            token,
            encoding,
            cancelled,
        }
    }

    pub fn spawn(
        session_manager: Arc<SessionManager>,
        frame_pipeline: TerminalFramePipeline,
        recording_writer: Option<RecordingWriteHandle>,
        encoding: String,
        scrollback_limit: usize,
    ) -> Self {
        let (ui_queue, ui_queue_wake_rx) = SessionEventBridgeQueue::new_with_wake();
        let consumer_id = session_manager.register_event_consumer();
        let state = Arc::new(SessionEventBridgeState {
            control: Mutex::new(SessionEventBridgeControl {
                owned_sessions: HashSet::new(),
                protocol_consumers: HashMap::new(),
                ui_routed_sessions: HashSet::new(),
                pending_ui_sessions: HashSet::new(),
                encoding,
                session_encodings: HashMap::new(),
                scrollback_limit,
                source_queued_events: 0,
                source_queued_output_bytes: 0,
            }),
            transfer_gate: Mutex::new(()),
            ui_queue,
            ui_queue_wake_rx: Mutex::new(Some(ui_queue_wake_rx)),
            source_queued_events: AtomicUsize::new(0),
            source_queued_output_bytes: AtomicUsize::new(0),
            direct_output_events: AtomicU64::new(0),
            direct_output_bytes: AtomicU64::new(0),
            direct_backpressure_events: AtomicU64::new(0),
            direct_backpressure_bytes: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        });
        let worker_state = state.clone();
        let worker_manager = Arc::clone(&session_manager);
        let worker = thread::Builder::new()
            .name("nyaterm-session-event-bridge".to_string())
            .spawn(move || {
                run_session_event_bridge(
                    worker_manager,
                    consumer_id,
                    frame_pipeline,
                    recording_writer,
                    worker_state,
                )
            })
            .expect("failed to spawn session event bridge");
        Self {
            state,
            session_manager,
            consumer_id,
            worker: Some(worker),
        }
    }

    pub fn claim_session(&self, session_id: &str) {
        if session_id.is_empty() {
            return;
        }
        let mut consumer = self.consumer_id;
        if let Ok(mut control) = self.state.control.lock() {
            control.owned_sessions.insert(session_id.to_string());
            consumer = control
                .protocol_consumers
                .get(session_id)
                .copied()
                .unwrap_or(consumer);
        }
        self.session_manager
            .assign_session_event_consumer(session_id, consumer);
    }

    pub fn protocol_wake(&self) -> nyaterm_transport::zmodem::runtime::RuntimeWake {
        let wake = self.state.ui_queue.wake.clone();
        Arc::new(move || {
            if let Some(wake) = &wake {
                wake.signal(ANY_INTEREST);
            }
        })
    }

    pub fn bind_protocol_consumer(&self, session_id: &str, consumer: SessionEventConsumerId) {
        self.state
            .control
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .protocol_consumers
            .insert(session_id.into(), consumer);
    }

    /// Fence the bridge's complete dequeue/routing turn before transferring input.
    pub fn begin_protocol_handoff(
        &self,
        session_id: &str,
        consumer: SessionEventConsumerId,
    ) -> VecDeque<SessionEvent> {
        let _gate = self
            .state
            .transfer_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.bind_protocol_consumer(session_id, consumer);
        self.session_manager
            .assign_session_event_consumer(session_id, consumer);
        self.state.ui_queue.take_sessions(&[session_id.to_string()])
    }

    pub fn finish_protocol_handoff(&self, session_id: &str) {
        let _gate = self
            .state
            .transfer_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let mut control = self.state.control.lock().unwrap_or_else(|p| p.into_inner());
        control.protocol_consumers.remove(session_id);
        control.pending_ui_sessions.insert(session_id.into());
        drop(control);
        self.session_manager
            .assign_session_event_consumer(session_id, self.consumer_id);
    }

    /// Finish submission of any dequeued output before the caller removes the
    /// frame session. Otherwise a late batch can recreate the removed parser.
    pub fn release_session(&self, session_id: &str) {
        let _gate = self
            .state
            .transfer_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Ok(mut control) = self.state.control.lock() {
            control.owned_sessions.remove(session_id);
            control.protocol_consumers.remove(session_id);
            control.ui_routed_sessions.remove(session_id);
            control.pending_ui_sessions.remove(session_id);
            control.session_encodings.remove(session_id);
        }
        self.session_manager
            .clear_session_event_consumer(session_id, self.consumer_id);
    }

    /// Stop this bridge from consuming the selected sessions after all work
    /// already being processed by its worker has completed. Events produced
    /// after this returns remain queued in the shared manager until another
    /// workspace claims the sessions.
    pub fn pause_sessions_for_transfer(&self, session_ids: &[String]) -> VecDeque<SessionEvent> {
        let Ok(_gate) = self.state.transfer_gate.lock() else {
            return VecDeque::new();
        };
        if let Ok(mut control) = self.state.control.lock() {
            for session_id in session_ids {
                control.owned_sessions.remove(session_id);
                control.protocol_consumers.remove(session_id);
                control.ui_routed_sessions.remove(session_id);
                control.pending_ui_sessions.remove(session_id);
            }
        }
        for session_id in session_ids {
            self.session_manager
                .clear_session_event_consumer(session_id, self.consumer_id);
        }
        self.state.ui_queue.take_sessions(session_ids)
    }

    /// Taken once, by the drain task that consumes this queue.
    pub fn take_ui_queue_wake_receiver(&self) -> Option<UnboundedReceiver<()>> {
        self.state.ui_queue_wake_rx.lock().ok()?.take()
    }

    /// Declare interest in the next UI-queue push. Call before draining; see
    /// [`nyaterm_core::runtime::wake`] for why the other order loses wakes.
    pub fn arm_ui_queue_wake(&self) {
        self.state.ui_queue.arm_wake();
    }

    /// Enqueue as the bridge worker thread would, so a test can exercise the wake
    /// and the drain without a live PTY.
    #[cfg(any(test, feature = "test-support"))]
    pub fn push_ui_event_for_test(&self, event: SessionEvent) {
        if let Ok(mut control) = self.state.control.lock() {
            self.state.push_ui_event(&mut control, event);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn session_requires_ui_for_test(&self, session_id: &str) -> bool {
        let control = self.state.control.lock().unwrap();
        control.ui_routed_sessions.contains(session_id)
            || control.pending_ui_sessions.contains(session_id)
    }

    pub fn configure(
        &self,
        encoding: String,
        scrollback_limit: usize,
        session_encodings: HashMap<String, String>,
    ) {
        let Ok(mut control) = self.state.control.lock() else {
            return;
        };
        if control.encoding == encoding
            && control.scrollback_limit == scrollback_limit
            && control.session_encodings == session_encodings
        {
            return;
        }
        control.encoding = encoding;
        control.session_encodings = session_encodings;
        control.scrollback_limit = scrollback_limit;
    }

    pub fn route_session_to_ui(&self, session_id: &str) {
        if session_id.is_empty() {
            return;
        }
        if let Ok(mut control) = self.state.control.lock() {
            if control.ui_routed_sessions.contains(session_id) {
                return;
            }
            control.ui_routed_sessions.insert(session_id.to_string());
        }
    }

    pub fn begin_output_boundary(&self, session_id: &str, token: &str) -> bool {
        // The bridge only holds this gate while draining and routing one
        // bounded batch. Waiting briefly preserves the output fence ordering
        // without making normal producer contention look like a failed
        // terminal command.
        let Ok(_gate) = self.state.transfer_gate.lock() else {
            return false;
        };
        let Ok(mut control) = self.state.control.lock() else {
            return false;
        };
        let was_ui_routed = control.ui_routed_sessions.contains(session_id);
        control.ui_routed_sessions.insert(session_id.to_string());
        if !self
            .session_manager
            .enqueue_output_boundary(session_id, token)
        {
            if !was_ui_routed {
                control.ui_routed_sessions.remove(session_id);
            }
            return false;
        }
        true
    }

    pub fn resume_session_direct_output(&self, session_id: &str) {
        if let Ok(mut control) = self.state.control.lock() {
            control.ui_routed_sessions.remove(session_id);
        }
    }

    /// Install the ordering boundary before a transferred session is claimed.
    pub fn hold_session_for_ui(&self, session_id: &str) {
        if let Ok(mut control) = self.state.control.lock() {
            control.pending_ui_sessions.insert(session_id.to_string());
        }
    }

    /// Called only after the UI has submitted all accepted output in its drain.
    /// Feature routing still protects detector-held bytes and active AI capture.
    pub fn complete_ui_drain(&self, pending_sessions: &HashSet<String>) {
        self.state.complete_ui_drain(pending_sessions);
    }

    /// Take a bounded batch of output from a UI handoff.
    ///
    /// The pending fence remains installed until the caller has submitted the
    /// returned bytes to the frame pipeline and calls
    /// [`Self::release_ui_handoff_for_direct_output`]. Keeping the fence across
    /// that submission closes the ordering window in which a newly-produced
    /// direct event could overtake the bytes being handed off.
    pub fn take_ui_handoff_for_direct_output(
        &self,
        session_id: &str,
        max_events: usize,
        max_output_bytes: usize,
    ) -> Vec<Vec<u8>> {
        let Ok(control) = self.state.control.lock() else {
            return Vec::new();
        };
        if !control.pending_ui_sessions.contains(session_id)
            || control.ui_routed_sessions.contains(session_id)
            || !control.session_encodings.contains_key(session_id)
        {
            return Vec::new();
        }
        self.state
            .ui_queue
            .take_output_only_session(session_id, max_events, max_output_bytes)
            .unwrap_or_default()
    }

    /// Release a completed UI handoff after its extracted output has been
    /// submitted. A new queued output keeps the fence installed for the next
    /// drain cycle.
    pub fn release_ui_handoff_for_direct_output(&self, session_id: &str) {
        let Ok(mut control) = self.state.control.lock() else {
            return;
        };
        if !control.pending_ui_sessions.contains(session_id)
            || control.ui_routed_sessions.contains(session_id)
            || self.state.ui_queue.has_session_events(session_id)
        {
            return;
        }
        control.pending_ui_sessions.remove(session_id);
    }

    pub fn clear_session(&self, session_id: &str) {
        self.resume_session_direct_output(session_id);
    }

    pub fn drain_events_with_output_budget(
        &self,
        max_events: usize,
        max_output_bytes: usize,
    ) -> SessionEventBridgeDrain {
        let mut drain = self
            .state
            .ui_queue
            .drain_with_output_budget(max_events, max_output_bytes);
        drain.stats.direct_output_events =
            self.state.direct_output_events.swap(0, Ordering::Relaxed);
        drain.stats.direct_output_bytes = self.state.direct_output_bytes.swap(0, Ordering::Relaxed);
        drain.stats.direct_backpressure_events = self
            .state
            .direct_backpressure_events
            .swap(0, Ordering::Relaxed);
        drain.stats.direct_backpressure_bytes = self
            .state
            .direct_backpressure_bytes
            .swap(0, Ordering::Relaxed);
        drain.stats.source_queued_events = self.state.source_queued_events.load(Ordering::Relaxed);
        drain.stats.source_queued_output_bytes = self
            .state
            .source_queued_output_bytes
            .load(Ordering::Relaxed);
        drain
    }

    pub fn queued_event_count(&self) -> usize {
        self.state.ui_queue.len()
    }

    pub fn queued_output_bytes(&self) -> usize {
        self.state.ui_queue.queued_output_bytes()
    }

    pub fn source_queued_event_count(&self) -> usize {
        self.state.source_queued_events.load(Ordering::Relaxed)
    }

    pub fn source_queued_output_bytes(&self) -> usize {
        self.state
            .source_queued_output_bytes
            .load(Ordering::Relaxed)
    }

    pub fn has_pending_ui_work(&self) -> bool {
        self.queued_event_count() > 0
            || self.source_queued_event_count() > 0
            || self.source_queued_output_bytes() > 0
    }

    /// Harvest direct/source counters without locking the UI queue.
    /// Used on idle ticks when there is no UI-routed work to drain.
    pub fn harvest_direct_stats(&self) -> SessionEventBridgeStats {
        SessionEventBridgeStats {
            direct_output_events: self.state.direct_output_events.swap(0, Ordering::Relaxed),
            direct_output_bytes: self.state.direct_output_bytes.swap(0, Ordering::Relaxed),
            direct_backpressure_events: self
                .state
                .direct_backpressure_events
                .swap(0, Ordering::Relaxed),
            direct_backpressure_bytes: self
                .state
                .direct_backpressure_bytes
                .swap(0, Ordering::Relaxed),
            drained_ui_events: 0,
            drained_ui_output_bytes: 0,
            ui_queued_events: self.queued_event_count(),
            ui_queued_output_bytes: self.queued_output_bytes(),
            source_queued_events: self.source_queued_event_count(),
            source_queued_output_bytes: self.source_queued_output_bytes(),
            dropped_output_bytes: 0,
        }
    }

    pub fn take_shutdown(&mut self) -> impl FnOnce() + Send + 'static {
        self.state.stop.store(true, Ordering::Release);
        let worker = self.worker.take();
        let state = Arc::clone(&self.state);
        let manager = Arc::clone(&self.session_manager);
        let consumer_id = self.consumer_id;
        move || {
            if let Some(worker) = worker {
                manager.wake_event_consumers();
                if worker.join().is_err() {
                    tracing::warn!("session event bridge panicked during shutdown");
                }
            }
            let owned_sessions = state
                .control
                .lock()
                .map(|mut control| std::mem::take(&mut control.owned_sessions))
                .unwrap_or_default();
            for session_id in owned_sessions {
                manager.clear_session_event_consumer(&session_id, consumer_id);
            }
        }
    }

    pub fn shutdown(&mut self) {
        self.take_shutdown()();
    }
}

impl Drop for SessionEventBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl SessionEventBridgeState {
    fn push_ui_event(&self, control: &mut SessionEventBridgeControl, event: SessionEvent) -> bool {
        let session_id = bridge_event_session_id(&event).to_string();
        if self.ui_queue.push(event) {
            control.pending_ui_sessions.insert(session_id);
            true
        } else {
            false
        }
    }

    fn complete_ui_drain(&self, pending_sessions: &HashSet<String>) {
        // Routing, enqueue and release use the same lock. A new UI event cannot
        // be chosen using stale policy and enqueued after its boundary is released.
        let Ok(mut control) = self.control.lock() else {
            return;
        };
        let Ok(queue) = self.ui_queue.inner.lock() else {
            return;
        };
        let queued_sessions = queue
            .events
            .iter()
            .map(bridge_event_session_id)
            .collect::<HashSet<_>>();
        control.pending_ui_sessions.retain(|session_id| {
            pending_sessions.contains(session_id) || queued_sessions.contains(session_id.as_str())
        });
    }

    fn update_source_stats(&self, stats: &SessionDrainStats) {
        self.source_queued_events
            .store(stats.queued_events, Ordering::Relaxed);
        self.source_queued_output_bytes
            .store(stats.queued_output_bytes, Ordering::Relaxed);
        if let Ok(mut control) = self.control.lock() {
            control.source_queued_events = stats.queued_events;
            control.source_queued_output_bytes = stats.queued_output_bytes;
        }
    }
}

fn bridge_event_session_id(event: &SessionEvent) -> &str {
    match event {
        SessionEvent::MoshFrame { session_id, .. }
        | SessionEvent::Output { session_id, .. }
        | SessionEvent::OutputBoundary { session_id, .. }
        | SessionEvent::OutputDropped { session_id, .. }
        | SessionEvent::CwdChanged { session_id, .. }
        | SessionEvent::CommandContext { session_id, .. }
        | SessionEvent::CommandAccepted { session_id, .. }
        | SessionEvent::Exited { session_id, .. }
        | SessionEvent::CleanupFailed { session_id, .. }
        | SessionEvent::TmuxState { session_id, .. }
        | SessionEvent::Notice { session_id, .. }
        | SessionEvent::SshRuntimeModeConfirmed { session_id, .. }
        | SessionEvent::Error { session_id, .. } => session_id,
    }
}

impl SessionEventBridgeQueue {
    /// Remove a bounded batch of one session's queued output, refusing when
    /// that session also has a non-output event queued. The latter carries
    /// ordering semantics the caller cannot reproduce, so the handoff remains
    /// with the UI in that case.
    fn take_output_only_session(
        &self,
        session_id: &str,
        max_events: usize,
        max_output_bytes: usize,
    ) -> Option<Vec<Vec<u8>>> {
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        for event in &inner.events {
            if bridge_event_session_id(event) == session_id
                && !matches!(event, SessionEvent::Output { .. })
            {
                return None;
            }
        }
        if max_events == 0 || max_output_bytes == 0 {
            return Some(Vec::new());
        }

        let mut payloads = Vec::new();
        let mut removed_output_bytes = 0usize;
        let mut remaining_events = max_events;
        let mut remaining_bytes = max_output_bytes;
        let mut retained = VecDeque::with_capacity(inner.events.len());
        while let Some(event) = inner.events.pop_front() {
            if let SessionEvent::Output {
                session_id: owner,
                mut data,
            } = event
            {
                if owner == session_id && remaining_events > 0 && remaining_bytes > 0 {
                    let take = data.len().min(remaining_bytes);
                    let remainder = data.split_off(take);
                    let chunk = std::mem::replace(&mut data, remainder);
                    let bytes = chunk.len();
                    removed_output_bytes = removed_output_bytes.saturating_add(bytes);
                    remaining_events = remaining_events.saturating_sub(1);
                    remaining_bytes = remaining_bytes.saturating_sub(bytes);
                    payloads.push(chunk);
                    if !data.is_empty() {
                        retained.push_back(SessionEvent::Output {
                            session_id: owner,
                            data,
                        });
                    }
                    continue;
                }
                retained.push_back(SessionEvent::Output {
                    session_id: owner,
                    data,
                });
            } else {
                retained.push_back(event);
            }
        }
        inner.events = retained;
        inner.queued_output_bytes = inner
            .queued_output_bytes
            .saturating_sub(removed_output_bytes);
        Some(payloads)
    }

    fn has_session_events(&self, session_id: &str) -> bool {
        self.inner
            .lock()
            .map(|inner| {
                inner
                    .events
                    .iter()
                    .any(|event| bridge_event_session_id(event) == session_id)
            })
            .unwrap_or(true)
    }

    fn take_sessions(&self, session_ids: &[String]) -> VecDeque<SessionEvent> {
        let selected = session_ids
            .iter()
            .map(String::as_str)
            .collect::<HashSet<_>>();
        let Ok(mut inner) = self.inner.lock() else {
            return VecDeque::new();
        };
        let mut selected_events = VecDeque::new();
        let mut retained = VecDeque::new();
        while let Some(event) = inner.events.pop_front() {
            let session_id = match &event {
                SessionEvent::MoshFrame { session_id, .. }
                | SessionEvent::Output { session_id, .. }
                | SessionEvent::OutputBoundary { session_id, .. }
                | SessionEvent::OutputDropped { session_id, .. }
                | SessionEvent::CwdChanged { session_id, .. }
                | SessionEvent::CommandContext { session_id, .. }
                | SessionEvent::CommandAccepted { session_id, .. }
                | SessionEvent::Exited { session_id, .. }
                | SessionEvent::CleanupFailed { session_id, .. }
                | SessionEvent::TmuxState { session_id, .. }
                | SessionEvent::Notice { session_id, .. }
                | SessionEvent::SshRuntimeModeConfirmed { session_id, .. }
                | SessionEvent::Error { session_id, .. } => session_id,
            };
            if selected.contains(session_id.as_str()) {
                if let SessionEvent::Output { data, .. } = &event {
                    inner.queued_output_bytes =
                        inner.queued_output_bytes.saturating_sub(data.len());
                }
                selected_events.push_back(event);
            } else {
                retained.push_back(event);
            }
        }
        inner.events = retained;
        selected_events
    }

    #[cfg(test)]
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SessionEventBridgeQueueInner::default())),
            wake: None,
        }
    }

    fn new_with_wake() -> (Self, UnboundedReceiver<()>) {
        let (wake, wake_rx) = EventWake::new();
        (
            Self {
                inner: Arc::new(Mutex::new(SessionEventBridgeQueueInner::default())),
                wake: Some(wake),
            },
            wake_rx,
        )
    }

    fn arm_wake(&self) {
        if let Some(wake) = &self.wake {
            wake.arm(ANY_INTEREST);
        }
    }

    #[cfg(test)]
    fn wake_count(&self) -> u64 {
        self.wake.as_ref().map(EventWake::signal_count).unwrap_or(0)
    }

    /// The single place the bridge's UI queue signals its consumer.
    ///
    /// The wake lives here rather than at the six `ui_queue.push` sites in
    /// `run_session_event_bridge`, so no producer path can be added later that
    /// enqueues without waking. `ANY_INTEREST` because the consumer treats every
    /// entry the same; the interest gate is what turns a flood into one wake per
    /// drain cycle instead of one per event.
    fn push(&self, event: SessionEvent) -> bool {
        {
            let Ok(mut inner) = self.inner.lock() else {
                return false;
            };
            if !inner.push(event) {
                return false;
            }
        }
        // Signalled outside the lock: nothing here needs it, and the consumer may
        // start draining the moment it is woken.
        if let Some(wake) = &self.wake {
            wake.signal(ANY_INTEREST);
        }
        true
    }

    fn drain_with_output_budget(
        &self,
        max_events: usize,
        max_output_bytes: usize,
    ) -> SessionEventBridgeDrain {
        let Ok(mut inner) = self.inner.lock() else {
            return SessionEventBridgeDrain::default();
        };
        inner.drain(max_events, max_output_bytes)
    }

    fn len(&self) -> usize {
        self.inner
            .lock()
            .map(|inner| inner.events.len())
            .unwrap_or(0)
    }

    fn queued_output_bytes(&self) -> usize {
        self.inner
            .lock()
            .map(|inner| inner.queued_output_bytes)
            .unwrap_or(0)
    }
}

impl SessionEventBridgeQueueInner {
    fn push(&mut self, event: SessionEvent) -> bool {
        match &event {
            SessionEvent::Output { data, .. } if data.is_empty() => return false,
            SessionEvent::Output { data, .. } => {
                self.queued_output_bytes = self.queued_output_bytes.saturating_add(data.len());
            }
            SessionEvent::MoshFrame { .. }
            | SessionEvent::OutputBoundary { .. }
            | SessionEvent::OutputDropped { .. }
            | SessionEvent::CwdChanged { .. }
            | SessionEvent::CommandContext { .. }
            | SessionEvent::CommandAccepted { .. }
            | SessionEvent::Exited { .. }
            | SessionEvent::CleanupFailed { .. }
            | SessionEvent::TmuxState { .. }
            | SessionEvent::Notice { .. }
            | SessionEvent::SshRuntimeModeConfirmed { .. }
            | SessionEvent::Error { .. } => {}
        }
        self.events.push_back(event);
        true
    }

    fn drain(&mut self, max_events: usize, max_output_bytes: usize) -> SessionEventBridgeDrain {
        let mut events = Vec::new();
        let mut stats = SessionEventBridgeStats::default();
        let mut drained_events = 0usize;
        let mut drained_output_bytes = 0usize;
        for _ in 0..max_events {
            if drained_output_bytes >= max_output_bytes
                && drained_events > 0
                && matches!(self.events.front(), Some(SessionEvent::Output { .. }))
            {
                break;
            }
            let remaining_output_budget = max_output_bytes.saturating_sub(drained_output_bytes);
            if remaining_output_budget == 0
                && matches!(self.events.front(), Some(SessionEvent::Output { .. }))
            {
                break;
            }
            if let Some(SessionEvent::Output { session_id, data }) = self.events.front_mut() {
                let take = data.len().min(remaining_output_budget);
                if data.len() > take {
                    let remaining = data.split_off(take);
                    let chunk = std::mem::replace(data, remaining);
                    let session_id = session_id.clone();
                    self.queued_output_bytes = self.queued_output_bytes.saturating_sub(chunk.len());
                    drained_events = drained_events.saturating_add(1);
                    drained_output_bytes = drained_output_bytes.saturating_add(chunk.len());
                    events.push(SessionEvent::Output {
                        session_id,
                        data: chunk,
                    });
                    continue;
                }
            }
            let Some(event) = self.events.pop_front() else {
                break;
            };
            drained_events = drained_events.saturating_add(1);
            match &event {
                SessionEvent::Output { data, .. } => {
                    drained_output_bytes = drained_output_bytes.saturating_add(data.len());
                    self.queued_output_bytes = self.queued_output_bytes.saturating_sub(data.len());
                }
                SessionEvent::OutputDropped { bytes, .. } => {
                    stats.dropped_output_bytes = stats.dropped_output_bytes.saturating_add(*bytes);
                }
                SessionEvent::MoshFrame { .. }
                | SessionEvent::OutputBoundary { .. }
                | SessionEvent::CwdChanged { .. }
                | SessionEvent::CommandContext { .. }
                | SessionEvent::CommandAccepted { .. }
                | SessionEvent::Exited { .. }
                | SessionEvent::CleanupFailed { .. }
                | SessionEvent::TmuxState { .. }
                | SessionEvent::Notice { .. }
                | SessionEvent::SshRuntimeModeConfirmed { .. }
                | SessionEvent::Error { .. } => {}
            }
            events.push(event);
        }
        stats.drained_ui_events = drained_events;
        stats.drained_ui_output_bytes = drained_output_bytes;
        stats.ui_queued_events = self.events.len();
        stats.ui_queued_output_bytes = self.queued_output_bytes;
        SessionEventBridgeDrain { events, stats }
    }
}

fn run_session_event_bridge(
    session_manager: Arc<SessionManager>,
    consumer_id: SessionEventConsumerId,
    frame_pipeline: TerminalFramePipeline,
    recording_writer: Option<RecordingWriteHandle>,
    state: Arc<SessionEventBridgeState>,
) {
    let mut sideband_probe_sessions: HashMap<String, SessionEventBridgeSidebandProbe> =
        HashMap::new();
    let mut source_drain_backpressured = false;
    while !state.stop.load(Ordering::Relaxed) {
        source_drain_backpressured = bridge_should_pause_source_drain(
            frame_pipeline.queued_output_bytes(),
            state.ui_queue.queued_output_bytes(),
            state.ui_queue.len(),
            source_drain_backpressured,
        );
        if source_drain_backpressured {
            thread::sleep(SESSION_EVENT_BRIDGE_BUSY_SLEEP);
            continue;
        }
        // Never hold the transfer gate while waiting or sleeping: repeatedly
        // reacquiring it after an idle wait can starve a workspace transfer.
        // Waiting leaves events queued, so a transfer can still change their
        // owner before the non-blocking drain below.
        if !session_manager.wait_for_events_until_cancelled(consumer_id, &state.stop) {
            break;
        }
        if state.stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(transfer_gate) = state.transfer_gate.lock() else {
            thread::sleep(SESSION_EVENT_BRIDGE_IDLE_SLEEP);
            continue;
        };
        // Keep dequeue, routing and frame submission inside the same handoff
        // boundary. A pause must see every event already removed from transport.
        let Ok(drain) = session_manager.drain_events_blocking_for_consumer_with_output_budget(
            consumer_id,
            SESSION_EVENT_BRIDGE_DRAIN_BATCH,
            SESSION_EVENT_BRIDGE_OUTPUT_BUDGET,
            Duration::ZERO,
        ) else {
            drop(transfer_gate);
            thread::sleep(SESSION_EVENT_BRIDGE_IDLE_SLEEP);
            continue;
        };
        state.update_source_stats(&drain.stats);
        if drain.events.is_empty() {
            // Ownership may have changed since readiness was observed.
            continue;
        }
        let mut pending_direct_outputs = Vec::new();
        for event in drain.events {
            bridge_route_event(
                &state,
                &frame_pipeline,
                recording_writer.as_ref(),
                &mut sideband_probe_sessions,
                &mut pending_direct_outputs,
                event,
                Instant::now(),
            );
        }
        flush_bridge_direct_outputs(&frame_pipeline, &mut pending_direct_outputs);
    }
}

fn bridge_route_event(
    state: &SessionEventBridgeState,
    frame_pipeline: &TerminalFramePipeline,
    recording_writer: Option<&RecordingWriteHandle>,
    sideband_probe_sessions: &mut HashMap<String, SessionEventBridgeSidebandProbe>,
    pending_direct_outputs: &mut Vec<TerminalFrameOutputSubmission>,
    event: SessionEvent,
    now: Instant,
) {
    // Use live policy for every event, and hold it through enqueue. In particular,
    // a UI handoff earlier in this batch must fence every later event in it.
    let Ok(mut control) = state.control.lock() else {
        return;
    };
    match event {
        SessionEvent::MoshFrame { session_id, frame } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            frame_pipeline.submit_mosh_frame(session_id, frame, control.scrollback_limit);
        }
        SessionEvent::Output { session_id, data } => {
            let sideband_probe_active =
                bridge_sideband_probe_active(sideband_probe_sessions, &session_id, now);
            let sideband_probe_detected = bridge_output_may_contain_sideband_trigger(&data);
            if sideband_probe_detected {
                bridge_arm_sideband_probe(sideband_probe_sessions, &session_id, now);
            }
            let needs_ui_probe = sideband_probe_active || sideband_probe_detected;
            let frame_queued_output_bytes = frame_pipeline.queued_output_bytes();
            if bridge_output_can_go_direct(
                &control,
                frame_queued_output_bytes,
                &session_id,
                needs_ui_probe,
            ) {
                state.direct_output_events.fetch_add(1, Ordering::Relaxed);
                state
                    .direct_output_bytes
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
                if let Some(writer) = recording_writer {
                    writer.write_raw_output(&session_id, &data);
                }
                pending_direct_outputs.push(TerminalFrameOutputSubmission {
                    raw_already_captured: true,
                    session_id: session_id.clone(),
                    data,
                    encoding: control.session_encodings[&session_id].clone(),
                    scrollback_limit: control.scrollback_limit,
                });
            } else if bridge_output_is_backpressured(
                frame_queued_output_bytes,
                &control,
                &session_id,
                needs_ui_probe,
            ) {
                state
                    .direct_backpressure_events
                    .fetch_add(1, Ordering::Relaxed);
                state
                    .direct_backpressure_bytes
                    .fetch_add(data.len() as u64, Ordering::Relaxed);
                if let Some(writer) = recording_writer {
                    writer.write_raw_output(&session_id, &data);
                }
                pending_direct_outputs.push(TerminalFrameOutputSubmission {
                    raw_already_captured: true,
                    session_id: session_id.clone(),
                    data,
                    encoding: control.session_encodings[&session_id].clone(),
                    scrollback_limit: control.scrollback_limit,
                });
            } else {
                flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
                // Probe expiry must not let later bytes overtake this handoff.
                // Only completion of the UI drain can release its boundary.
                let routed_session_id = session_id.clone();
                state.push_ui_event(&mut control, SessionEvent::Output { session_id, data });
                bridge_consume_sideband_probe(sideband_probe_sessions, &routed_session_id);
            }
        }
        SessionEvent::OutputDropped { session_id, bytes } => {
            if let Some(writer) = recording_writer {
                writer.report_output_gap(&session_id, bytes);
            }
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            sideband_probe_sessions.remove(&session_id);
            let routed_session_id = session_id.clone();
            if state.push_ui_event(
                &mut control,
                SessionEvent::OutputDropped { session_id, bytes },
            ) {
                control.ui_routed_sessions.insert(routed_session_id);
            }
        }
        event @ SessionEvent::OutputBoundary { .. } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(&mut control, event);
        }
        event @ SessionEvent::CommandContext { .. } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(&mut control, event);
        }
        SessionEvent::CwdChanged { session_id, cwd } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(&mut control, SessionEvent::CwdChanged { session_id, cwd });
        }
        SessionEvent::CommandAccepted {
            session_id,
            command,
        } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(
                &mut control,
                SessionEvent::CommandAccepted {
                    session_id,
                    command,
                },
            );
        }
        SessionEvent::Exited { session_id, reason } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            sideband_probe_sessions.remove(&session_id);
            state.push_ui_event(&mut control, SessionEvent::Exited { session_id, reason });
        }
        event @ (SessionEvent::Notice { .. } | SessionEvent::SshRuntimeModeConfirmed { .. }) => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(&mut control, event);
        }
        event @ SessionEvent::CleanupFailed { .. } => {
            state.push_ui_event(&mut control, event);
        }
        event @ SessionEvent::TmuxState { .. } => {
            // Flush first: pane state may reorder the visible projection and
            // must not overtake output already submitted for the session.
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(&mut control, event);
        }
        SessionEvent::Error {
            session_id,
            message,
        } => {
            flush_bridge_direct_outputs(frame_pipeline, pending_direct_outputs);
            state.push_ui_event(
                &mut control,
                SessionEvent::Error {
                    session_id,
                    message,
                },
            );
        }
    }
}

fn bridge_should_pause_source_drain(
    frame_pipeline_queued_output_bytes: usize,
    ui_queued_output_bytes: usize,
    ui_queued_events: usize,
    currently_backpressured: bool,
) -> bool {
    if currently_backpressured {
        frame_pipeline_queued_output_bytes > SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_LOW_WATERMARK
            || ui_queued_output_bytes > SESSION_EVENT_BRIDGE_UI_OUTPUT_LOW_WATERMARK
            || ui_queued_events > SESSION_EVENT_BRIDGE_UI_EVENT_LOW_WATERMARK
    } else {
        frame_pipeline_queued_output_bytes >= SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE
            || ui_queued_output_bytes >= SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT
            || ui_queued_events >= SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT
    }
}

fn flush_bridge_direct_outputs(
    frame_pipeline: &TerminalFramePipeline,
    pending_outputs: &mut Vec<TerminalFrameOutputSubmission>,
) {
    if !pending_outputs.is_empty() {
        frame_pipeline.submit_outputs(std::mem::take(pending_outputs));
    }
}

fn bridge_output_can_go_direct(
    control: &SessionEventBridgeControl,
    frame_pipeline_queued_output_bytes: usize,
    session_id: &str,
    needs_ui_probe: bool,
) -> bool {
    control.session_encodings.contains_key(session_id)
        && !control.ui_routed_sessions.contains(session_id)
        && !control.pending_ui_sessions.contains(session_id)
        && frame_pipeline_queued_output_bytes < SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE
        && !needs_ui_probe
}

fn bridge_output_is_backpressured(
    frame_pipeline_queued_output_bytes: usize,
    control: &SessionEventBridgeControl,
    session_id: &str,
    needs_ui_probe: bool,
) -> bool {
    control.session_encodings.contains_key(session_id)
        && !control.ui_routed_sessions.contains(session_id)
        && !control.pending_ui_sessions.contains(session_id)
        && frame_pipeline_queued_output_bytes >= SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE
        && !needs_ui_probe
}

fn bridge_output_may_contain_sideband_trigger(data: &[u8]) -> bool {
    ZmodemDetector::output_may_contain_trigger(data)
        || TrzszDetector::output_may_contain_trigger(data)
}

fn bridge_arm_sideband_probe(
    probes: &mut HashMap<String, SessionEventBridgeSidebandProbe>,
    session_id: &str,
    now: Instant,
) {
    probes.insert(
        session_id.to_string(),
        SessionEventBridgeSidebandProbe {
            events_remaining: SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_EVENTS,
            expires_at: now + SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_WINDOW,
        },
    );
}

fn bridge_sideband_probe_active(
    probes: &mut HashMap<String, SessionEventBridgeSidebandProbe>,
    session_id: &str,
    now: Instant,
) -> bool {
    let Some(probe) = probes.get(session_id).copied() else {
        return false;
    };
    if probe.events_remaining == 0 || now >= probe.expires_at {
        probes.remove(session_id);
        return false;
    }
    true
}

fn bridge_consume_sideband_probe(
    probes: &mut HashMap<String, SessionEventBridgeSidebandProbe>,
    session_id: &str,
) {
    let Some(probe) = probes.get_mut(session_id) else {
        return;
    };
    probe.events_remaining = probe.events_remaining.saturating_sub(1);
    if probe.events_remaining == 0 {
        probes.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    use super::{
        SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE,
        SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_LOW_WATERMARK,
        SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_EVENTS, SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_WINDOW,
        SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT, SESSION_EVENT_BRIDGE_UI_EVENT_LOW_WATERMARK,
        SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT, SESSION_EVENT_BRIDGE_UI_OUTPUT_LOW_WATERMARK,
        SessionEventBridge, SessionEventBridgeControl, SessionEventBridgeQueue,
        SessionEventBridgeSidebandProbe, SessionEventBridgeState, bridge_arm_sideband_probe,
        bridge_consume_sideband_probe, bridge_output_can_go_direct, bridge_output_is_backpressured,
        bridge_output_may_contain_sideband_trigger, bridge_route_event,
        bridge_should_pause_source_drain, bridge_sideband_probe_active,
        flush_bridge_direct_outputs,
    };
    use crate::frame::{TerminalFrameOutputSubmission, TerminalFramePipeline};
    use nyaterm_recording::pipeline::RecordingWritePipeline;
    use nyaterm_transport::{SessionEvent, SessionManager};

    #[test]
    fn release_waits_for_pending_output_before_parser_removal() {
        let manager = Arc::new(SessionManager::new());
        let pipeline = TerminalFramePipeline::default();
        let bridge =
            SessionEventBridge::spawn(manager, pipeline.clone(), None, "UTF-8".into(), 1000);
        bridge.claim_session("live");
        let mut probes = HashMap::new();
        let mut closed_ids = Vec::new();
        let mut expected_live_text = String::new();
        for round in 0..20 {
            let id = format!("closing-{round}");
            bridge.claim_session(&id);
            bridge.configure(
                "UTF-8".into(),
                1000,
                [
                    (id.clone(), "UTF-8".into()),
                    ("live".into(), "UTF-8".into()),
                ]
                .into(),
            );
            pipeline.ensure_session(&id, "UTF-8", 1000);
            pipeline.finish_pending_output().unwrap();

            // Reproduce a worker batch paused between routing and submission.
            // Closing runs on another thread, as it does in the application.
            let gate = bridge.state.transfer_gate.lock().unwrap();
            let mut pending = Vec::new();
            let live_text = format!("round-{round}\r\n");
            expected_live_text.push_str(&format!("round-{round}\n"));
            for (session_id, data) in [
                (id.clone(), b"closing output\r\n".repeat(256)),
                ("live".into(), live_text.into_bytes()),
            ] {
                bridge_route_event(
                    &bridge.state,
                    &pipeline,
                    None,
                    &mut probes,
                    &mut pending,
                    SessionEvent::Output { session_id, data },
                    Instant::now(),
                );
            }
            assert_eq!(pending.len(), 2);
            let released_before_flush = std::thread::scope(|scope| {
                let (started_tx, started_rx) = mpsc::channel();
                let (done_tx, done_rx) = mpsc::channel();
                let bridge = &bridge;
                let pipeline = &pipeline;
                let id = &id;
                scope.spawn(move || {
                    started_tx.send(()).unwrap();
                    bridge.release_session(id);
                    bridge.clear_session(id);
                    pipeline.remove_session(id);
                    pipeline.finish_pending_output().unwrap();
                    done_tx.send(()).unwrap();
                });
                started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                let early = done_rx.recv_timeout(Duration::from_millis(50)).is_ok();
                // Always unblock the closer before asserting, including on failure.
                flush_bridge_direct_outputs(pipeline, &mut pending);
                drop(gate);
                if !early {
                    done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                early
            });
            pipeline.finish_pending_output().unwrap();
            assert!(
                futures::executor::block_on(pipeline.request_all_text(id.clone()))
                    .unwrap()
                    .is_none(),
                "late output recreated {id}"
            );
            assert!(!released_before_flush, "release overtook a pending batch");
            assert!(
                !bridge
                    .state
                    .control
                    .lock()
                    .unwrap()
                    .session_encodings
                    .contains_key(&id)
            );
            closed_ids.push(id);
            drop(pipeline.take_events_for_transfer(&closed_ids));
        }
        let live_text = futures::executor::block_on(pipeline.request_all_text("live".into()))
            .unwrap()
            .unwrap();
        assert_eq!(live_text.trim_end(), expected_live_text.trim_end());
        for id in closed_ids {
            assert!(
                futures::executor::block_on(pipeline.request_all_text(id))
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn bounded_ui_handoff_keeps_fence_until_submitted_and_queue_empty() {
        let manager = Arc::new(SessionManager::new());
        let bridge = SessionEventBridge::spawn(
            manager,
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        bridge.claim_session("s1");
        bridge.configure("UTF-8".into(), 1000, [("s1".into(), "UTF-8".into())].into());
        bridge.push_ui_event_for_test(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"abc".to_vec(),
        });
        bridge.push_ui_event_for_test(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"def".to_vec(),
        });

        let first = bridge.take_ui_handoff_for_direct_output("s1", 1, 3);
        assert_eq!(first, vec![b"abc".to_vec()]);
        assert!(bridge.session_requires_ui_for_test("s1"));
        bridge.release_ui_handoff_for_direct_output("s1");
        assert!(bridge.session_requires_ui_for_test("s1"));

        let second = bridge.take_ui_handoff_for_direct_output("s1", 1, 3);
        assert_eq!(second, vec![b"def".to_vec()]);
        bridge.release_ui_handoff_for_direct_output("s1");
        assert!(!bridge.session_requires_ui_for_test("s1"));
    }

    #[test]
    fn bounded_ui_handoff_extracts_prefix_when_byte_budget_splits_output() {
        let manager = Arc::new(SessionManager::new());
        let bridge = SessionEventBridge::spawn(
            manager,
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        bridge.claim_session("s1");
        bridge.configure("UTF-8".into(), 1000, [("s1".into(), "UTF-8".into())].into());
        bridge.push_ui_event_for_test(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"abcdef".to_vec(),
        });

        let first = bridge.take_ui_handoff_for_direct_output("s1", 1, 2);
        assert_eq!(first, vec![b"ab".to_vec()]);
        bridge.release_ui_handoff_for_direct_output("s1");
        assert!(bridge.session_requires_ui_for_test("s1"));

        let second = bridge.take_ui_handoff_for_direct_output("s1", 1, 4);
        assert_eq!(second, vec![b"cdef".to_vec()]);
        bridge.release_ui_handoff_for_direct_output("s1");
        assert!(!bridge.session_requires_ui_for_test("s1"));
    }

    #[test]
    fn ui_handoff_refuses_to_extract_around_non_output_events() {
        let manager = Arc::new(SessionManager::new());
        let bridge = SessionEventBridge::spawn(
            manager,
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        bridge.claim_session("s1");
        bridge.configure("UTF-8".into(), 1000, [("s1".into(), "UTF-8".into())].into());
        bridge.push_ui_event_for_test(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"abc".to_vec(),
        });
        bridge.push_ui_event_for_test(SessionEvent::CwdChanged {
            session_id: "s1".into(),
            cwd: "/tmp".into(),
        });

        assert!(
            bridge
                .take_ui_handoff_for_direct_output("s1", 10, 1024)
                .is_empty()
        );
        assert!(bridge.session_requires_ui_for_test("s1"));
    }

    #[test]
    fn protocol_handoff_extracts_only_its_session_and_keeps_migration_consumer() {
        let manager = Arc::new(SessionManager::new());
        let bridge = SessionEventBridge::spawn(
            manager.clone(),
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        bridge.claim_session("protocol");
        for (id, bytes) in [
            ("protocol", b"first".as_slice()),
            ("other", b"unrelated".as_slice()),
            ("protocol", b"second".as_slice()),
        ] {
            bridge.push_ui_event_for_test(SessionEvent::Output {
                session_id: id.into(),
                data: bytes.to_vec(),
            });
        }
        let consumer = manager.register_event_consumer();
        let pending = bridge.begin_protocol_handoff("protocol", consumer);
        let bytes: Vec<u8> = pending
            .into_iter()
            .flat_map(|event| match event {
                SessionEvent::Output { data, .. } => data,
                _ => panic!("output"),
            })
            .collect();
        assert_eq!(bytes, b"firstsecond");
        bridge.claim_session("protocol");
        assert_eq!(
            bridge
                .state
                .control
                .lock()
                .unwrap()
                .protocol_consumers
                .get("protocol"),
            Some(&consumer)
        );
        assert_eq!(
            bridge.state.ui_queue.take_sessions(&["other".into()]).len(),
            1
        );
        bridge.finish_protocol_handoff("protocol");
        let control = bridge.state.control.lock().unwrap();
        assert!(!control.protocol_consumers.contains_key("protocol"));
        assert!(control.pending_ui_sessions.contains("protocol"));
    }

    #[test]
    fn repeated_transfers_finish_while_both_event_bridges_are_idle() {
        assert_repeated_transfers_finish(false);
    }

    #[test]
    fn repeated_transfers_finish_while_both_event_bridges_are_backpressured() {
        assert_repeated_transfers_finish(true);
    }

    fn assert_repeated_transfers_finish(backpressured: bool) {
        let manager = Arc::new(SessionManager::new());
        let source = SessionEventBridge::spawn(
            Arc::clone(&manager),
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        let target = SessionEventBridge::spawn(
            manager,
            TerminalFramePipeline::default(),
            None,
            "UTF-8".into(),
            1000,
        );
        source.claim_session("moved");
        if backpressured {
            for bridge in [&source, &target] {
                bridge.state.ui_queue.push(SessionEvent::Output {
                    session_id: "unmoved".into(),
                    data: vec![b'x'; SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT],
                });
            }
        }
        let source_state = Arc::clone(&source.state);
        let target_state = Arc::clone(&target.state);
        // Let idle workers enter their event waits before competing for the
        // transfer gate. The old loop kept the gate locked throughout each wait.
        std::thread::sleep(Duration::from_millis(20));
        let (done_tx, done_rx) = mpsc::channel();
        let mover = std::thread::spawn(move || {
            let ids = vec!["moved".to_string()];
            for _ in 0..64 {
                assert!(source.pause_sessions_for_transfer(&ids).is_empty());
                target.claim_session("moved");
                assert!(target.pause_sessions_for_transfer(&ids).is_empty());
                source.claim_session("moved");
            }
            done_tx.send(()).expect("report completed transfers");
        });
        let completed = done_rx.recv_timeout(Duration::from_secs(5));
        // Stop both workers even on timeout, so a regression cannot leave the
        // test itself stuck in a starved lock acquisition or worker join.
        source_state.stop.store(true, Ordering::Release);
        target_state.stop.store(true, Ordering::Release);
        mover.join().expect("transfer worker");
        completed.expect("event waits and backpressure must not starve workspace transfers");
    }

    struct BridgeFixture {
        state: SessionEventBridgeState,
        pipeline: TerminalFramePipeline,
        recording: RecordingWritePipeline,
        probes: HashMap<String, SessionEventBridgeSidebandProbe>,
        outputs: Vec<TerminalFrameOutputSubmission>,
    }

    impl BridgeFixture {
        fn new() -> Self {
            let recording = RecordingWritePipeline::spawn(4096);
            let pipeline = TerminalFramePipeline::spawn(recording.writer());
            Self {
                state: SessionEventBridgeState {
                    control: Mutex::new(SessionEventBridgeControl {
                        session_encodings: [
                            ("s1".into(), "UTF-8".into()),
                            ("s2".into(), "UTF-8".into()),
                        ]
                        .into_iter()
                        .collect(),
                        scrollback_limit: 1000,
                        ..SessionEventBridgeControl::default()
                    }),
                    transfer_gate: Mutex::new(()),
                    ui_queue: SessionEventBridgeQueue::new(),
                    ui_queue_wake_rx: Mutex::new(None),
                    source_queued_events: AtomicUsize::new(0),
                    source_queued_output_bytes: AtomicUsize::new(0),
                    direct_output_events: AtomicU64::new(0),
                    direct_output_bytes: AtomicU64::new(0),
                    direct_backpressure_events: AtomicU64::new(0),
                    direct_backpressure_bytes: AtomicU64::new(0),
                    stop: AtomicBool::new(false),
                },
                pipeline,
                recording,
                probes: HashMap::new(),
                outputs: Vec::new(),
            }
        }

        fn event(&mut self, event: SessionEvent, now: Instant) {
            bridge_route_event(
                &self.state,
                &self.pipeline,
                None,
                &mut self.probes,
                &mut self.outputs,
                event,
                now,
            );
        }

        fn output(&mut self, session_id: &str, data: &[u8], now: Instant) {
            self.event(
                SessionEvent::Output {
                    session_id: session_id.into(),
                    data: data.to_vec(),
                },
                now,
            );
        }

        fn flush(&mut self) {
            flush_bridge_direct_outputs(&self.pipeline, &mut self.outputs);
        }

        fn text(&self, session_id: &str) -> String {
            futures::executor::block_on(self.pipeline.request_all_text(session_id.into()))
                .unwrap()
                .unwrap_or_default()
                .trim_end()
                .to_string()
        }

        fn submit_ui_events(&self, events: Vec<SessionEvent>) {
            self.pipeline.submit_outputs(
                events
                    .into_iter()
                    .filter_map(|event| {
                        let SessionEvent::Output { session_id, data } = event else {
                            return None;
                        };
                        Some(TerminalFrameOutputSubmission {
                            session_id,
                            data,
                            encoding: "UTF-8".into(),
                            scrollback_limit: 1000,
                            raw_already_captured: true,
                        })
                    })
                    .collect(),
            );
        }
    }

    impl Drop for BridgeFixture {
        fn drop(&mut self) {
            self.pipeline.shutdown();
            self.recording.shutdown();
        }
    }

    #[test]
    fn delayed_yaml_handoff_keeps_output_and_prompt_in_wire_order_after_probe_expiry() {
        let mut fixture = BridgeFixture::new();
        let now = Instant::now();
        fixture.output("s1", b"kind: ConfigMap\r\n", now);
        fixture.output("s1", b"---\r\nkind: Deployment\r\nmetadata:", now);
        for index in 0..8 {
            fixture.output("s1", format!("\r\n  field{index}: value").as_bytes(), now);
        }
        fixture.output(
            "s1",
            b"\r\n---\r\nkind: Service\r\n$ ",
            now + Duration::from_secs(1),
        );
        fixture.flush();
        assert_eq!(fixture.text("s1"), "kind: ConfigMap");

        let drain = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        fixture.submit_ui_events(drain.events);
        fixture.state.complete_ui_drain(&HashSet::new());
        fixture.output("s1", b"done\r\n", now + Duration::from_secs(2));
        assert_eq!(
            fixture.outputs.len(),
            1,
            "normal output must resume the direct path"
        );
        fixture.flush();
        let mut expected = "kind: ConfigMap\n---\nkind: Deployment\nmetadata:".to_string();
        for index in 0..8 {
            expected.push_str(&format!("\n  field{index}: value"));
        }
        expected.push_str("\n---\nkind: Service\n$ done");
        assert_eq!(fixture.text("s1"), expected);
    }

    #[test]
    fn partial_ui_drains_and_events_already_in_ui_keep_the_session_fenced() {
        let mut fixture = BridgeFixture::new();
        let now = Instant::now();
        fixture.output("s1", b"metadata:", now);
        let first = fixture.state.ui_queue.drain_with_output_budget(1, 4);
        fixture.submit_ui_events(first.events);
        fixture.state.complete_ui_drain(&HashSet::new());
        assert!(
            fixture
                .state
                .control
                .lock()
                .unwrap()
                .pending_ui_sessions
                .contains("s1")
        );

        let rest = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        fixture
            .state
            .complete_ui_drain(&HashSet::from(["s1".into()]));
        fixture
            .state
            .control
            .lock()
            .unwrap()
            .ui_routed_sessions
            .remove("s1");
        fixture.output("s1", b"\r\nkind: Service\r\n", now + Duration::from_secs(1));
        fixture.state.complete_ui_drain(&HashSet::new());
        assert!(
            fixture
                .state
                .control
                .lock()
                .unwrap()
                .pending_ui_sessions
                .contains("s1")
        );
        fixture.submit_ui_events(rest.events);
        let later = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        fixture.submit_ui_events(later.events);
        fixture.state.complete_ui_drain(&HashSet::new());
        assert!(
            !fixture
                .state
                .control
                .lock()
                .unwrap()
                .pending_ui_sessions
                .contains("s1")
        );
        assert_eq!(fixture.text("s1"), "metadata:\nkind: Service");
    }

    #[test]
    fn sideband_handoffs_fence_only_their_session_for_trzsz_and_zmodem() {
        for prefix in [b":".as_slice(), b"*", b"::TRZSZ"] {
            let mut fixture = BridgeFixture::new();
            let now = Instant::now();
            fixture.output("s1", prefix, now);
            // Queued UI work must survive both limits of the speculative probe.
            for _ in 0..8 {
                fixture.output("s1", b" continuation", now);
            }
            fixture.output("s1", b" tail", now + Duration::from_secs(1));
            fixture.output("s2", b"other session\r\n", now);
            fixture.flush();
            assert_eq!(fixture.text("s1"), "");
            assert_eq!(fixture.text("s2"), "other session");
            assert_eq!(fixture.state.ui_queue.len(), 10);
        }
    }

    #[test]
    fn live_ai_routing_and_metadata_handoffs_apply_between_events_in_one_batch() {
        let mut fixture = BridgeFixture::new();
        let now = Instant::now();
        fixture.output("s1", b"before\r\n", now);
        fixture
            .state
            .control
            .lock()
            .unwrap()
            .ui_routed_sessions
            .insert("s1".into());
        fixture.output("s1", b"captured\r\n", now);
        fixture
            .state
            .control
            .lock()
            .unwrap()
            .ui_routed_sessions
            .remove("s1");
        fixture.output("s1", b"after\r\n", now);
        fixture.flush();
        assert_eq!(fixture.text("s1"), "before");
        let drain = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        fixture.submit_ui_events(drain.events);
        fixture.state.complete_ui_drain(&HashSet::new());
        assert_eq!(fixture.text("s1"), "before\ncaptured\nafter");

        fixture.event(
            SessionEvent::CwdChanged {
                session_id: "s1".into(),
                cwd: "/tmp".into(),
            },
            now,
        );
        fixture.output("s1", b"after metadata\r\n", now);
        fixture.flush();
        assert_eq!(fixture.state.ui_queue.len(), 2);
        assert_eq!(fixture.text("s1"), "before\ncaptured\nafter");
    }

    #[test]
    fn ui_completion_keeps_detector_held_bytes_and_ai_capture_on_the_ui_path() {
        let mut fixture = BridgeFixture::new();
        let now = Instant::now();
        fixture.output("s1", b":", now);
        let drain = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        assert_eq!(drain.events.len(), 1);
        // The UI has consumed this event, but a detector still holds its colon.
        fixture
            .state
            .control
            .lock()
            .unwrap()
            .ui_routed_sessions
            .insert("s1".into());
        fixture.state.complete_ui_drain(&HashSet::new());
        fixture.output("s1", b" continuation\r\n", now + Duration::from_secs(1));
        fixture.flush();
        assert_eq!(fixture.text("s1"), "");
        let later = fixture
            .state
            .ui_queue
            .drain_with_output_budget(100, usize::MAX);
        // A resolved prefix is submitted before the UI requests direct routing.
        fixture.submit_ui_events(drain.events);
        fixture.submit_ui_events(later.events);
        fixture
            .state
            .control
            .lock()
            .unwrap()
            .ui_routed_sessions
            .remove("s1");
        fixture.state.complete_ui_drain(&HashSet::new());
        fixture.output("s1", b"$ ", now + Duration::from_secs(2));
        fixture.flush();
        assert_eq!(fixture.text("s1"), ": continuation\n$");
    }

    #[test]
    fn repeated_zmodem_startup_after_direct_output_never_reaches_the_terminal() {
        use nyaterm_transport::{ZmodemDetectResult, ZmodemDetector};

        let mut fixture = BridgeFixture::new();
        let mut detector = ZmodemDetector::new();
        let now = Instant::now();
        for (round, (command, startup)) in [
            (b"sz file\r\n".as_slice(), b"rz\r**\x18B00".as_slice()),
            (b"rz -e -y\r\n", b"rz waiting to receive.**\x18B01"),
            (b"sz file\r\n", b"rz\r**\x18B00"),
        ]
        .into_iter()
        .enumerate()
        {
            let now = now + Duration::from_secs(round as u64 + 1);
            detector.note_passthrough(b"shell> ");
            // The command echo can go straight to the frame worker. Its line
            // ending never updates the detector that last saw the prompt.
            fixture.output("s1", command, now);
            fixture.flush();
            for byte in startup {
                fixture.output("s1", &[*byte], now);
            }
            fixture.flush();
            let drain = fixture
                .state
                .ui_queue
                .drain_with_output_budget(100, usize::MAX);
            let mut detected = false;
            for event in drain.events {
                let SessionEvent::Output { data, .. } = event else {
                    panic!("expected output")
                };
                match detector.feed(&data) {
                    ZmodemDetectResult::NoMatch { passthrough } => assert!(passthrough.is_empty()),
                    ZmodemDetectResult::Detected { passthrough, .. } => {
                        assert!(passthrough.is_empty());
                        detected = true;
                    }
                }
            }
            assert!(detected);
            assert!(!fixture.text("s1").contains("waiting to receive"));
            fixture.state.complete_ui_drain(&HashSet::new());
            detector.reset();
        }
        assert!(fixture.state.direct_output_events.load(Ordering::Relaxed) > 0);
        assert_eq!(fixture.text("s1"), "sz file\nrz -e -y\nsz file");
    }

    #[test]
    fn bridge_direct_policy_rejects_sideband_triggers() {
        let control = SessionEventBridgeControl {
            ui_routed_sessions: HashSet::new(),
            session_encodings: [
                ("s1".to_string(), "UTF-8".to_string()),
                ("s2".to_string(), "UTF-8".to_string()),
            ]
            .into_iter()
            .collect(),
            scrollback_limit: 1000,
            ..SessionEventBridgeControl::default()
        };
        assert!(bridge_output_can_go_direct(&control, 0, "s1", false));
        assert!(!bridge_output_can_go_direct(&control, 0, "s1", true));
        assert!(bridge_output_may_contain_sideband_trigger(b"**\x18B"));
        assert!(bridge_output_may_contain_sideband_trigger(b"::TRZSZ:"));
    }

    #[test]
    fn bridge_direct_policy_honors_ui_routed_sessions() {
        let mut routed = HashSet::new();
        routed.insert("s1".to_string());
        let control = SessionEventBridgeControl {
            ui_routed_sessions: routed,
            session_encodings: [
                ("s1".to_string(), "UTF-8".to_string()),
                ("s2".to_string(), "UTF-8".to_string()),
            ]
            .into_iter()
            .collect(),
            scrollback_limit: 1000,
            ..SessionEventBridgeControl::default()
        };
        assert!(!bridge_output_can_go_direct(&control, 0, "s1", false));
        assert!(bridge_output_can_go_direct(&control, 0, "s2", false));
    }

    #[test]
    fn bridge_direct_policy_yields_under_frame_backpressure() {
        let control = SessionEventBridgeControl {
            ui_routed_sessions: HashSet::new(),
            session_encodings: [
                ("s1".to_string(), "UTF-8".to_string()),
                ("s2".to_string(), "UTF-8".to_string()),
            ]
            .into_iter()
            .collect(),
            scrollback_limit: 1000,
            ..SessionEventBridgeControl::default()
        };

        assert!(bridge_output_can_go_direct(
            &control,
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE - 1,
            "s1",
            false
        ));
        assert!(!bridge_output_can_go_direct(
            &control,
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE,
            "s1",
            false
        ));
        assert!(bridge_output_is_backpressured(
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE,
            &control,
            "s1",
            false
        ));
        assert!(!bridge_output_is_backpressured(
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE,
            &control,
            "s1",
            true
        ));
    }

    #[test]
    fn bridge_ui_queue_coalesces_a_burst_into_one_wake() {
        let (queue, mut wake_rx) = SessionEventBridgeQueue::new_with_wake();

        // Unarmed: the consumer is already draining, so a push must cost nothing.
        queue.push(SessionEvent::Output {
            session_id: "s1".to_string(),
            data: b"before the arm".to_vec(),
        });
        assert_eq!(queue.wake_count(), 0);

        queue.arm_wake();
        for index in 0..64 {
            queue.push(SessionEvent::Output {
                session_id: "s1".to_string(),
                data: format!("chunk {index}").into_bytes(),
            });
        }

        assert_eq!(
            queue.wake_count(),
            1,
            "a flood must cost one wake per drain cycle, not one per event"
        );
        assert!(matches!(wake_rx.try_recv(), Ok(())));
        assert!(
            wake_rx.try_recv().is_err(),
            "only the first push after an arm should have queued a wake"
        );

        // And the next cycle's arm re-enables delivery.
        queue.arm_wake();
        queue.push(SessionEvent::CwdChanged {
            session_id: "s1".to_string(),
            cwd: "/srv/app".to_string(),
        });
        assert_eq!(queue.wake_count(), 2);
    }

    #[test]
    fn bridge_ui_queue_preserves_critical_controls_when_metadata_is_busy() {
        let queue = SessionEventBridgeQueue::new();
        for _ in 0..SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT {
            assert!(queue.push(SessionEvent::Notice {
                session_id: "s1".into(),
                notice: nyaterm_transport::session_notice::SessionNotice::TmuxControlUnconfirmed,
            }));
        }
        assert!(queue.push(SessionEvent::Error {
            session_id: "s1".into(),
            message: "critical failure".into(),
        }));
        assert_eq!(queue.len(), SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT + 1);
    }

    #[test]
    fn bridge_ui_queue_without_a_wake_still_queues() {
        let queue = SessionEventBridgeQueue::new();
        queue.arm_wake();
        queue.push(SessionEvent::CwdChanged {
            session_id: "s1".to_string(),
            cwd: "/srv/app".to_string(),
        });

        assert_eq!(queue.len(), 1);
        assert_eq!(queue.wake_count(), 0);
    }

    #[test]
    fn bridge_ui_queue_transfer_keeps_other_sessions_and_output_accounting() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::Output {
            session_id: "source".into(),
            data: b"before move".to_vec(),
        });
        queue.push(SessionEvent::CwdChanged {
            session_id: "other".into(),
            cwd: "/tmp".into(),
        });
        queue.push(SessionEvent::Exited {
            session_id: "source".into(),
            reason: "done".into(),
        });
        let moved = queue.take_sessions(&["source".into()]);
        assert_eq!(moved.len(), 2);
        assert_eq!(queue.queued_output_bytes(), 0);
        let remaining = queue.drain_with_output_budget(8, usize::MAX);
        assert!(matches!(remaining.events.as_slice(),
            [SessionEvent::CwdChanged { session_id, .. }] if session_id == "other"));
    }

    #[test]
    fn bridge_ui_queue_drains_metadata_when_output_budget_is_zero() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::CwdChanged {
            session_id: "s1".to_string(),
            cwd: "/srv/app".to_string(),
        });
        queue.push(SessionEvent::CommandAccepted {
            session_id: "s1".to_string(),
            command: "cargo test".to_string(),
        });

        let drain = queue.drain_with_output_budget(8, 0);

        assert_eq!(drain.events.len(), 2);
        assert!(matches!(
            &drain.events[0],
            SessionEvent::CwdChanged { cwd, .. } if cwd == "/srv/app"
        ));
        assert!(matches!(
            &drain.events[1],
            SessionEvent::CommandAccepted { command, .. } if command == "cargo test"
        ));
    }

    #[test]
    fn bridge_ui_queue_zero_output_budget_does_not_emit_empty_output() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::Output {
            session_id: "s1".to_string(),
            data: b"preserve all bytes".to_vec(),
        });
        let drain = queue.drain_with_output_budget(8, 0);
        assert!(drain.events.is_empty());
        assert_eq!(queue.queued_output_bytes(), b"preserve all bytes".len());
        let drain = queue.drain_with_output_budget(8, usize::MAX);
        assert!(matches!(
            drain.events.as_slice(),
            [SessionEvent::Output { data, .. }] if data == b"preserve all bytes"
        ));
    }

    #[test]
    fn bridge_pauses_source_drain_with_high_low_watermark_hysteresis() {
        assert!(bridge_should_pause_source_drain(
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_BACKPRESSURE,
            0,
            0,
            false,
        ));
        assert!(bridge_should_pause_source_drain(
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_LOW_WATERMARK + 1,
            0,
            0,
            true,
        ));
        assert!(!bridge_should_pause_source_drain(
            SESSION_EVENT_BRIDGE_DIRECT_OUTPUT_LOW_WATERMARK,
            SESSION_EVENT_BRIDGE_UI_OUTPUT_LOW_WATERMARK,
            0,
            true,
        ));
        assert!(bridge_should_pause_source_drain(
            0,
            SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT,
            0,
            false,
        ));
        assert!(bridge_should_pause_source_drain(
            0,
            0,
            SESSION_EVENT_BRIDGE_UI_EVENT_LIMIT,
            false,
        ));
        assert!(bridge_should_pause_source_drain(
            0,
            0,
            SESSION_EVENT_BRIDGE_UI_EVENT_LOW_WATERMARK + 1,
            true,
        ));
        assert!(!bridge_should_pause_source_drain(
            0,
            0,
            SESSION_EVENT_BRIDGE_UI_EVENT_LOW_WATERMARK,
            true,
        ));
    }

    #[test]
    fn bridge_ui_queue_preserves_output_above_the_old_limit() {
        let queue = SessionEventBridgeQueue::new();
        let first = vec![b'a'; SESSION_EVENT_BRIDGE_UI_OUTPUT_LIMIT];
        let second = vec![b'b'; 32];
        queue.push(SessionEvent::Output {
            session_id: "s1".to_string(),
            data: first.clone(),
        });
        queue.push(SessionEvent::Output {
            session_id: "s1".to_string(),
            data: second.clone(),
        });

        let drain = queue.drain_with_output_budget(8, usize::MAX);
        let output = drain
            .events
            .into_iter()
            .flat_map(|event| match event {
                SessionEvent::Output { data, .. } => data,
                _ => Vec::new(),
            })
            .collect::<Vec<_>>();
        assert_eq!(output.len(), first.len() + second.len());
        assert_eq!(&output[..first.len()], first.as_slice());
        assert_eq!(&output[first.len()..], second.as_slice());
        assert_eq!(drain.stats.dropped_output_bytes, 0);
    }

    #[test]
    fn bridge_sideband_probe_is_bounded_by_events_and_time() {
        let mut probes = HashMap::new();
        let now = Instant::now();
        bridge_arm_sideband_probe(&mut probes, "s1", now);

        assert!(bridge_sideband_probe_active(&mut probes, "s1", now));
        for _ in 0..SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_EVENTS {
            bridge_consume_sideband_probe(&mut probes, "s1");
        }
        assert!(!bridge_sideband_probe_active(&mut probes, "s1", now));

        bridge_arm_sideband_probe(&mut probes, "s2", now);
        assert!(!bridge_sideband_probe_active(
            &mut probes,
            "s2",
            now + SESSION_EVENT_BRIDGE_SIDEBAND_PROBE_WINDOW + Duration::from_millis(1)
        ));
    }
}

#[cfg(test)]
mod notice_tests {
    use super::SessionEventBridgeQueue;
    use nyaterm_transport::SessionEvent;
    use nyaterm_transport::session_notice::SessionNotice;

    #[test]
    fn notice_stays_ordered_between_outputs_and_moves_without_byte_accounting() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"before".to_vec(),
        });
        queue.push(SessionEvent::Notice {
            session_id: "s1".into(),
            notice: SessionNotice::X11ForwardingDenied,
        });
        queue.push(SessionEvent::Output {
            session_id: "s1".into(),
            data: b"after".to_vec(),
        });
        assert_eq!(queue.queued_output_bytes(), 11);
        let moved = queue.take_sessions(&["s1".into()]);
        assert!(matches!(moved[0], SessionEvent::Output { .. }));
        assert!(matches!(moved[1], SessionEvent::Notice { .. }));
        assert!(matches!(moved[2], SessionEvent::Output { .. }));
        assert_eq!(queue.queued_output_bytes(), 0);
    }

    #[test]
    fn notice_drains_with_zero_output_budget() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::Notice {
            session_id: "s1".into(),
            notice: SessionNotice::TmuxControlUnconfirmed,
        });
        let drain = queue.drain_with_output_budget(1, 0);
        assert!(matches!(drain.events[0], SessionEvent::Notice { .. }));
        assert_eq!(drain.stats.drained_ui_output_bytes, 0);
    }
}

#[cfg(test)]
mod ssh_mode_tests {
    use super::SessionEventBridgeQueue;
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
    use nyaterm_transport::SessionEvent;

    #[test]
    fn confirmation_survives_transfer_before_output_and_drains_without_output_budget() {
        let queue = SessionEventBridgeQueue::new();
        queue.push(SessionEvent::SshRuntimeModeConfirmed {
            session_id: "ssh".into(),
            mode: SshRuntimeMode::Standard,
        });
        queue.push(SessionEvent::Output {
            session_id: "ssh".into(),
            data: b"banner".to_vec(),
        });
        let moved = queue.take_sessions(&["ssh".into()]);
        assert!(matches!(
            moved[0],
            SessionEvent::SshRuntimeModeConfirmed { .. }
        ));
        assert!(matches!(moved[1], SessionEvent::Output { .. }));
        assert_eq!(queue.queued_output_bytes(), 0);
        for event in moved {
            queue.push(event);
        }
        let drain = queue.drain_with_output_budget(1, 0);
        assert!(matches!(
            drain.events[0],
            SessionEvent::SshRuntimeModeConfirmed { .. }
        ));
        assert_eq!(drain.stats.drained_ui_output_bytes, 0);
        assert_eq!(queue.queued_output_bytes(), 6);
    }
}
