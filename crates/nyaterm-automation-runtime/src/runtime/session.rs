use futures::StreamExt;
use nyaterm_core::automation::{SessionHandle, stream::OutputStreamEvent};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

use super::Shared;
use crate::expect::{MatchResult, Patterns, ReceiveBuffer};
use crate::host::{AutomationError, ErrorKind, SessionConnection};
use crate::syntax::SourceLocation;

pub(super) struct Session {
    pub handle: SessionHandle,
    pub state: Arc<State>,
    pub pump: tokio::task::JoinHandle<()>,
    _permit: SessionPermit,
}

pub(super) struct SessionPermit(Arc<Shared>);
impl SessionPermit {
    pub fn reserve(shared: Arc<Shared>) -> Result<Self, AutomationError> {
        shared
            .session_slots
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < shared.options.max_sessions).then_some(count + 1)
            })
            .map_err(|_| AutomationError::new(ErrorKind::Limit, "Session limit exceeded"))?;
        Ok(Self(shared))
    }
}
impl Drop for SessionPermit {
    fn drop(&mut self) {
        self.0.session_slots.fetch_sub(1, Ordering::AcqRel);
    }
}
pub(super) struct State {
    buffer: Mutex<ReceiveBuffer>,
    pub changed: Notify,
    pub closing: AtomicBool,
    shared: Arc<Shared>,
}
impl State {
    pub fn error(&self) -> Option<AutomationError> {
        self.buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .error()
    }
    pub fn ready(&self) -> bool {
        self.buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ready()
    }
    pub fn received_cursor(&self) -> u64 {
        self.buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .received_cursor()
    }
    pub fn matched(&self, patterns: &Patterns) -> Result<Option<MatchResult>, AutomationError> {
        let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let before = buffer.pending_bytes();
        let result = buffer.expect(patterns);
        let removed = before - buffer.pending_bytes();
        self.shared
            .receive_bytes
            .fetch_sub(removed, Ordering::AcqRel);
        result
    }
    pub fn discard(&self, cursor: u64) -> Result<bool, AutomationError> {
        let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let before = buffer.pending_bytes();
        let result = buffer.discard_through(cursor);
        self.shared
            .receive_bytes
            .fetch_sub(before - buffer.pending_bytes(), Ordering::AcqRel);
        result
    }
    fn feed(&self, event: OutputStreamEvent) -> Result<(), AutomationError> {
        let mut buffer = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = buffer.retained_bytes(&event);
        if self
            .shared
            .receive_bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes)
                    .filter(|value| *value <= self.shared.options.max_receive_bytes)
            })
            .is_err()
        {
            let error =
                AutomationError::new(ErrorKind::Limit, "Run receive buffer budget exceeded");
            buffer.fail(error.clone());
            return Err(error);
        }
        let before = buffer.pending_bytes();
        let result = buffer.feed(event);
        let retained = buffer.pending_bytes() - before;
        self.shared
            .receive_bytes
            .fetch_sub(bytes - retained, Ordering::AcqRel);
        result
    }
    fn fail(&self, error: AutomationError) {
        self.buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fail(error);
    }
}
impl Drop for State {
    fn drop(&mut self) {
        let remaining = self
            .buffer
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .pending_bytes();
        self.shared
            .receive_bytes
            .fetch_sub(remaining, Ordering::AcqRel);
    }
}

impl Session {
    pub fn start(
        connection: SessionConnection,
        shared: Arc<Shared>,
        permit: SessionPermit,
        task: u64,
        location: SourceLocation,
    ) -> Self {
        let state = Arc::new(State {
            buffer: Mutex::new(ReceiveBuffer::default()),
            changed: Notify::new(),
            closing: AtomicBool::new(false),
            shared: shared.clone(),
        });
        let output_state = state.clone();
        let mut output = connection.output;
        let pump = tokio::spawn(async move {
            while let Some(event) = output.next().await {
                let result = output_state.feed(event);
                output_state.changed.notify_waiters();
                if let Err(error) = result {
                    if !output_state.closing.load(Ordering::Acquire) {
                        shared.fail(error.located(task, location));
                    }
                    return;
                }
            }
            let error =
                AutomationError::new(ErrorKind::OutputLost, "Terminal output subscription closed");
            output_state.fail(error.clone());
            output_state.changed.notify_waiters();
            if !output_state.closing.load(Ordering::Acquire) {
                shared.fail(error.located(task, location));
            }
        });
        Self {
            handle: connection.handle,
            state,
            pump,
            _permit: permit,
        }
    }
}
