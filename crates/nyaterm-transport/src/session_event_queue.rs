use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::{SessionDrain, SessionDrainStats, SessionEvent, SessionEventConsumerId};

pub(super) const SESSION_EVENT_QUEUE_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
pub(super) const SESSION_EVENT_QUEUE_OUTPUT_LOW_WATERMARK: usize =
    SESSION_EVENT_QUEUE_OUTPUT_LIMIT / 2;
pub(super) const SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT: usize = 1024 * 1024;
/// Control events do not contribute to the byte budget. Keep a separate hard
/// cap so a stalled consumer cannot retain an unbounded stream of metadata.
pub(super) const SESSION_EVENT_QUEUE_EVENT_LIMIT: usize = 8192;
/// Session ids are usually UUIDs and can churn for the lifetime of the app.
/// Keep enough tombstones to reject late producers without retaining every id
/// ever closed by the transport manager.
pub(super) const SESSION_EVENT_QUEUE_CANCELLED_SESSION_LIMIT: usize = 8192;

#[derive(Clone)]
pub(super) struct SessionEventQueue {
    shared: Arc<SessionEventQueueShared>,
}

struct SessionEventQueueShared {
    inner: Mutex<SessionEventQueueInner>,
    /// Serializes complete producer events so splitting a large output event
    /// cannot interleave its chunks with another producer. The turn lives in
    /// `inner` so cancellation can wake a waiter without acquiring the turn.
    producer_order: Condvar,
    /// Signalled on every push so a consumer can park instead of polling.
    ready: Condvar,
    /// Signalled after a drain crosses the low watermark, or when cancellation
    /// makes a producer ineligible to enqueue more output.
    output_space: Condvar,
    async_changed: tokio::sync::Notify,
}

#[derive(Default)]
struct SessionEventQueueInner {
    events: VecDeque<SessionEvent>,
    control_event_count: usize,
    queued_output_bytes: usize,
    peak_output_bytes: usize,
    output_backpressured: bool,
    producer_active: bool,
    closed: bool,
    cancelled_sessions: HashSet<String>,
    cancelled_session_order: VecDeque<String>,
    consumers: HashMap<String, SessionEventConsumerId>,
    #[cfg(test)]
    waiting_output_producers: usize,
    #[cfg(test)]
    waiting_consumers: usize,
}

struct ProducerOrderGuard<'a> {
    shared: &'a SessionEventQueueShared,
}

impl Drop for ProducerOrderGuard<'_> {
    fn drop(&mut self) {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        inner.producer_active = false;
        drop(inner);
        self.shared.producer_order.notify_all();
        self.shared.async_changed.notify_waiters();
    }
}

impl SessionEventQueue {
    pub(super) fn peak_output_bytes(&self) -> usize {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .peak_output_bytes
    }

    pub(super) fn session_cancelled(&self, session_id: &str) -> bool {
        let inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
        inner.closed || inner.cancelled_sessions.contains(session_id)
    }

    /// Inspect lifecycle without removing data while a file picker owns input.
    pub(super) fn session_ended(&self, session_id: &str) -> bool {
        let inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
        inner.closed
            || inner.cancelled_sessions.contains(session_id)
            || inner.events.iter().any(|event| {
                matches!(
                    event,
                    SessionEvent::Exited { .. } | SessionEvent::Error { .. }
                ) && event_session_id(event) == session_id
            })
    }

    pub(super) fn new() -> Self {
        Self {
            shared: Arc::new(SessionEventQueueShared {
                inner: Mutex::new(SessionEventQueueInner::default()),
                producer_order: Condvar::new(),
                ready: Condvar::new(),
                output_space: Condvar::new(),
                async_changed: tokio::sync::Notify::new(),
            }),
        }
    }

    pub(super) fn consumer_for(&self, session_id: &str) -> Option<SessionEventConsumerId> {
        self.shared
            .inner
            .lock()
            .ok()?
            .consumers
            .get(session_id)
            .copied()
    }

    pub(super) fn push_cleanup_failure(&self, event: SessionEvent) {
        let mut inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
        if inner.closed {
            return;
        }
        // Cleanup can run immediately after its session is cancelled. Bypass
        // `accepts` so the diagnostic remains visible to its dedicated cleanup
        // consumer, while retaining a per-queue bound.
        if inner
            .events
            .iter()
            .filter(|event| matches!(event, SessionEvent::CleanupFailed { .. }))
            .count()
            >= 256
        {
            return;
        }
        if let Err(event) = push_control_event(&mut inner, event) {
            // The 256-item cleanup cap keeps this exceptional path bounded
            // even when actionable controls already fill the normal budget.
            inner.control_event_count = inner.control_event_count.saturating_add(1);
            inner.events.push_back(event);
        }
        drop(inner);
        self.shared.ready.notify_all();
        self.shared.async_changed.notify_waiters();
    }

    pub(crate) fn push_mosh_frame(
        &self,
        session_id: String,
        frame: crate::mosh::MoshFrame,
    ) -> bool {
        let Some(_turn) = self.begin_push(&session_id) else {
            return false;
        };
        let bytes = frame.byte_len();
        let Ok(mut inner) = self.shared.inner.lock() else {
            return false;
        };
        loop {
            if !inner.accepts(&session_id) {
                return false;
            }
            // One oversize frame can make progress without allowing an unbounded queue.
            if inner.queued_output_bytes == 0
                || (!inner.output_backpressured
                    && inner.queued_output_bytes.saturating_add(bytes)
                        <= SESSION_EVENT_QUEUE_OUTPUT_LIMIT)
            {
                inner.queued_output_bytes = inner.queued_output_bytes.saturating_add(bytes);
                inner.peak_output_bytes = inner.peak_output_bytes.max(inner.queued_output_bytes);
                inner.output_backpressured =
                    inner.queued_output_bytes >= SESSION_EVENT_QUEUE_OUTPUT_LIMIT;
                inner
                    .events
                    .push_back(SessionEvent::MoshFrame { session_id, frame });
                self.shared.ready.notify_all();
                return true;
            }
            inner.output_backpressured = true;
            inner.output_wait_started();
            let Ok(waited) = self.shared.output_space.wait(inner) else {
                return false;
            };
            let mut waited = waited;
            waited.output_wait_finished();
            inner = waited;
        }
    }

    /// Try to append a presentation fence without waiting on a producer or
    /// consumer. The bridge holds its transfer gate while placing a fence, and
    /// blocking here would prevent the bridge worker from draining the queue
    /// that can unblock the producer.
    pub(super) fn try_push_output_boundary(&self, session_id: &str, token: &str) -> bool {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return false;
        };
        if !inner.accepts(session_id) {
            return false;
        }
        let event = SessionEvent::OutputBoundary {
            session_id: session_id.to_owned(),
            token: token.to_owned(),
        };
        if inner.producer_active {
            return false;
        }
        if push_control_event(&mut inner, event).is_err() {
            return false;
        }
        drop(inner);
        self.shared.ready.notify_all();
        self.shared.async_changed.notify_waiters();
        true
    }

    pub(super) fn push(&self, event: SessionEvent) -> bool {
        if let SessionEvent::MoshFrame { session_id, frame } = event {
            return self.push_mosh_frame(session_id, frame);
        }
        let session_id = event_session_id(&event).to_string();
        let Some(_producer_order) = self.begin_push(&session_id) else {
            return false;
        };
        match event {
            SessionEvent::Output { session_id, data } => {
                for chunk in data.chunks(SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT) {
                    if chunk.is_empty() {
                        continue;
                    }
                    if !self.push_output_chunk(session_id.clone(), chunk.to_vec()) {
                        return false;
                    }
                }
                true
            }
            other => {
                let Ok(mut inner) = self.shared.inner.lock() else {
                    return false;
                };
                if !inner.accepts(&session_id) {
                    return false;
                }
                let mut event = other;
                loop {
                    if !inner.accepts(&session_id) {
                        return false;
                    }
                    match push_control_event(&mut inner, event) {
                        Ok(()) => {
                            drop(inner);
                            self.shared.ready.notify_all();
                            return true;
                        }
                        Err(rejected) => {
                            event = rejected;
                            let Ok(waited) = self.shared.ready.wait(inner) else {
                                return false;
                            };
                            inner = waited;
                        }
                    }
                }
            }
        }
    }

    /// The SSH receive task must park without blocking the Tokio executor. It
    /// shares the synchronous producers' ordering turn and byte accounting.
    pub(super) async fn push_async(&self, event: SessionEvent) {
        let session_id = event_session_id(&event).to_string();
        let _turn = loop {
            let changed = self.shared.async_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let acquired = {
                let mut inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
                if !inner.accepts(&session_id) {
                    return;
                }
                if inner.producer_active {
                    false
                } else {
                    inner.producer_active = true;
                    true
                }
            };
            if acquired {
                break ProducerOrderGuard {
                    shared: &self.shared,
                };
            }
            changed.await;
        };
        match event {
            SessionEvent::MoshFrame { session_id, frame } => {
                // Mosh frames carry the same untrusted byte payload as normal
                // output. Keep them inside the byte budget even when they
                // arrive through the asynchronous SSH receive task.
                let bytes = frame.byte_len();
                let mut frame = Some(frame);
                loop {
                    let changed = self.shared.async_changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    let pushed = {
                        let mut inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
                        if !inner.accepts(&session_id) {
                            return;
                        }
                        if inner.queued_output_bytes == 0
                            || (!inner.output_backpressured
                                && inner.queued_output_bytes.saturating_add(bytes)
                                    <= SESSION_EVENT_QUEUE_OUTPUT_LIMIT)
                        {
                            inner.queued_output_bytes =
                                inner.queued_output_bytes.saturating_add(bytes);
                            inner.peak_output_bytes =
                                inner.peak_output_bytes.max(inner.queued_output_bytes);
                            inner.output_backpressured =
                                inner.queued_output_bytes >= SESSION_EVENT_QUEUE_OUTPUT_LIMIT;
                            inner.events.push_back(SessionEvent::MoshFrame {
                                session_id: session_id.clone(),
                                frame: frame.take().expect("Mosh frame must be pending"),
                            });
                            true
                        } else {
                            inner.output_backpressured = true;
                            false
                        }
                    };
                    if pushed {
                        self.shared.ready.notify_all();
                        break;
                    }
                    changed.await;
                }
            }
            SessionEvent::Output { session_id, data } => {
                for chunk in data.chunks(SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT) {
                    if chunk.is_empty() {
                        continue;
                    }
                    loop {
                        let changed = self.shared.async_changed.notified();
                        tokio::pin!(changed);
                        changed.as_mut().enable();
                        let pushed = {
                            let mut inner =
                                self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
                            if !inner.accepts(&session_id) {
                                return;
                            }
                            let fits = inner.queued_output_bytes.saturating_add(chunk.len())
                                <= SESSION_EVENT_QUEUE_OUTPUT_LIMIT;
                            if !inner.output_backpressured && fits {
                                inner.queued_output_bytes += chunk.len();
                                inner.peak_output_bytes =
                                    inner.peak_output_bytes.max(inner.queued_output_bytes);
                                inner.events.push_back(SessionEvent::Output {
                                    session_id: session_id.clone(),
                                    data: chunk.to_vec(),
                                });
                                inner.output_backpressured =
                                    inner.queued_output_bytes >= SESSION_EVENT_QUEUE_OUTPUT_LIMIT;
                                true
                            } else {
                                inner.output_backpressured = true;
                                false
                            }
                        };
                        if pushed {
                            self.shared.ready.notify_all();
                            break;
                        }
                        changed.await;
                    }
                }
            }
            other => {
                let mut pending = Some(other);
                loop {
                    // Register before checking the queue predicate. A drain or
                    // cancellation may notify immediately after releasing the
                    // mutex, and registering afterwards would lose that wakeup
                    // while this producer still owns `producer_active`.
                    let changed = self.shared.async_changed.notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    let should_wait = {
                        let mut inner = self.shared.inner.lock().unwrap_or_else(|p| p.into_inner());
                        if !inner.accepts(&session_id) {
                            return;
                        }
                        let event = pending.take().expect("pending control event");
                        match push_control_event(&mut inner, event) {
                            Ok(()) => {
                                drop(inner);
                                self.shared.ready.notify_all();
                                false
                            }
                            Err(rejected) => {
                                pending = Some(rejected);
                                true
                            }
                        }
                    };
                    if !should_wait {
                        break;
                    }
                    changed.await;
                }
            }
        }
    }

    fn begin_push(&self, session_id: &str) -> Option<ProducerOrderGuard<'_>> {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return None;
        };
        loop {
            if !inner.accepts(session_id) {
                return None;
            }
            if !inner.producer_active {
                inner.producer_active = true;
                return Some(ProducerOrderGuard {
                    shared: &self.shared,
                });
            }
            let Ok(waited) = self.shared.producer_order.wait(inner) else {
                return None;
            };
            inner = waited;
        }
    }

    /// A UI-owned fence must be cancellable even when another session's
    /// producer is parked on output capacity and this consumer is shutting down.
    pub(super) fn push_output_boundary_cancellable(
        &self,
        session_id: &str,
        token: &str,
        cancelled: &AtomicBool,
    ) -> bool {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return false;
        };
        loop {
            if !inner.accepts(session_id) || cancelled.load(Ordering::Acquire) {
                return false;
            }
            if !inner.producer_active
                && let Ok(()) = push_control_event(
                    &mut inner,
                    SessionEvent::OutputBoundary {
                        session_id: session_id.to_owned(),
                        token: token.to_owned(),
                    },
                )
            {
                drop(inner);
                self.shared.ready.notify_all();
                return true;
            }
            let condition = if inner.producer_active {
                &self.shared.producer_order
            } else {
                &self.shared.ready
            };
            let Ok((waited, _)) = condition.wait_timeout(inner, Duration::from_millis(10)) else {
                return false;
            };
            inner = waited;
        }
    }

    fn push_output_chunk(&self, session_id: String, data: Vec<u8>) -> bool {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return false;
        };
        loop {
            if !inner.accepts(&session_id) {
                return false;
            }
            let fits = inner.queued_output_bytes.saturating_add(data.len())
                <= SESSION_EVENT_QUEUE_OUTPUT_LIMIT;
            if !inner.output_backpressured && fits {
                inner.queued_output_bytes = inner.queued_output_bytes.saturating_add(data.len());
                inner.peak_output_bytes = inner.peak_output_bytes.max(inner.queued_output_bytes);
                inner
                    .events
                    .push_back(SessionEvent::Output { session_id, data });
                if inner.queued_output_bytes >= SESSION_EVENT_QUEUE_OUTPUT_LIMIT {
                    inner.output_backpressured = true;
                }
                drop(inner);
                self.shared.ready.notify_all();
                return true;
            }
            inner.output_backpressured = true;
            inner.output_wait_started();
            let waited = self.shared.output_space.wait(inner);
            let Ok(mut waited) = waited else {
                return false;
            };
            waited.output_wait_finished();
            inner = waited;
        }
    }

    pub(super) fn cancel_session(&self, session_id: &str) {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        if inner.cancelled_sessions.insert(session_id.to_string()) {
            inner
                .cancelled_session_order
                .push_back(session_id.to_string());
            while inner.cancelled_session_order.len() > SESSION_EVENT_QUEUE_CANCELLED_SESSION_LIMIT
            {
                let Some(expired) = inner.cancelled_session_order.pop_front() else {
                    break;
                };
                inner.cancelled_sessions.remove(&expired);
            }
        }
        inner.consumers.remove(session_id);
        let removed_output_bytes = inner
            .events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::MoshFrame {
                    session_id: event_session_id,
                    frame,
                } if event_session_id == session_id => Some(frame.byte_len()),
                SessionEvent::Output {
                    session_id: event_session_id,
                    data,
                } if event_session_id == session_id => Some(data.len()),
                _ => None,
            })
            .sum::<usize>();
        inner
            .events
            .retain(|event| event_session_id(event) != session_id);
        inner.queued_output_bytes = inner
            .queued_output_bytes
            .saturating_sub(removed_output_bytes);
        inner.recompute_control_event_count();
        inner.resume_output_if_below_low_watermark();
        drop(inner);
        self.shared.producer_order.notify_all();
        self.shared.output_space.notify_all();
        self.shared.async_changed.notify_waiters();
        self.shared.ready.notify_all();
    }

    /// Lift a previous `cancel_session` for a session id that legitimately
    /// comes back. tmux pane virtual sessions respawn under the same
    /// `<host>::pane<N>` id on reattach, window re-activation, and layout
    /// churn — keeping them in `cancelled_sessions` would make `accepts`
    /// silently refuse every subsequent push. Producers parked in
    /// `begin_push` are woken so they re-check `accepts`.
    pub(super) fn resume_session(&self, session_id: &str) {
        if session_id.is_empty() {
            return;
        }
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        let resumed = inner.cancelled_sessions.remove(session_id);
        if resumed {
            inner
                .cancelled_session_order
                .retain(|existing| existing != session_id);
        }
        drop(inner);
        if resumed {
            self.shared.producer_order.notify_all();
            self.shared.async_changed.notify_waiters();
        }
    }

    pub(super) fn assign_consumer(&self, session_id: &str, consumer_id: SessionEventConsumerId) {
        if session_id.is_empty() {
            return;
        }
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        inner.consumers.insert(session_id.to_string(), consumer_id);
        drop(inner);
        self.shared.ready.notify_all();
    }

    pub(super) fn clear_consumer(&self, session_id: &str, consumer_id: SessionEventConsumerId) {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        if inner.consumers.get(session_id) == Some(&consumer_id) {
            inner.consumers.remove(session_id);
        }
        drop(inner);
        self.shared.ready.notify_all();
    }

    pub(super) fn close(&self) {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return;
        };
        inner.closed = true;
        drop(inner);
        self.shared.producer_order.notify_all();
        self.shared.output_space.notify_all();
        self.shared.async_changed.notify_waiters();
        self.shared.ready.notify_all();
    }

    pub(super) fn drain(&self, max_events: usize) -> SessionDrain {
        self.drain_with_output_budget(max_events, None)
    }

    pub(super) fn drain_with_output_budget(
        &self,
        max_events: usize,
        max_output_bytes: Option<usize>,
    ) -> SessionDrain {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return SessionDrain::default();
        };
        let drain = inner.drain(max_events, max_output_bytes);
        let resumed = inner.resume_output_if_below_low_watermark();
        drop(inner);
        self.shared.ready.notify_all();
        self.shared.async_changed.notify_waiters();
        if resumed {
            self.shared.output_space.notify_all();
            self.shared.async_changed.notify_waiters();
        }
        drain
    }

    /// Drain, parking up to `timeout` for the first event rather than returning
    /// empty. Lets a dedicated consumer thread wake on the producer's push
    /// instead of sleeping on a fixed interval and eating the latency.
    ///
    /// The timeout still bounds the park so a caller keeps its shutdown flag
    /// and periodic bookkeeping on schedule. A globally closed empty queue
    /// returns immediately, including when close races with entering the wait.
    pub(super) fn drain_blocking_with_output_budget(
        &self,
        max_events: usize,
        max_output_bytes: Option<usize>,
        timeout: Duration,
    ) -> SessionDrain {
        let wait_started = Instant::now();
        let Ok(mut inner) = self.shared.inner.lock() else {
            return SessionDrain::default();
        };
        while inner.events.is_empty() && !inner.closed {
            let remaining = timeout.saturating_sub(wait_started.elapsed());
            if remaining.is_zero() {
                break;
            }
            inner.consumer_wait_started();
            let waited = self.shared.ready.wait_timeout(inner, remaining);
            let Ok((mut waited, wait_result)) = waited else {
                return SessionDrain::default();
            };
            waited.consumer_wait_finished();
            inner = waited;
            if wait_result.timed_out() {
                break;
            }
        }
        let drain = inner.drain(max_events, max_output_bytes);
        let resumed = inner.resume_output_if_below_low_watermark();
        drop(inner);
        self.shared.ready.notify_all();
        self.shared.async_changed.notify_waiters();
        if resumed {
            self.shared.output_space.notify_all();
            self.shared.async_changed.notify_waiters();
        }
        drain
    }

    pub(super) fn drain_blocking_for_consumer_with_output_budget(
        &self,
        consumer_id: SessionEventConsumerId,
        max_events: usize,
        max_output_bytes: Option<usize>,
        timeout: Duration,
    ) -> SessionDrain {
        let Ok(inner) = self.shared.inner.lock() else {
            return SessionDrain::default();
        };
        let Some(mut inner) = self.wait_for_consumer(inner, consumer_id, timeout) else {
            return SessionDrain::default();
        };
        let drain = inner.drain_for_consumer(consumer_id, max_events, max_output_bytes);
        let resumed = inner.resume_output_if_below_low_watermark();
        drop(inner);
        self.shared.ready.notify_all();
        self.shared.async_changed.notify_waiters();
        if resumed {
            self.shared.output_space.notify_all();
            self.shared.async_changed.notify_waiters();
        }
        drain
    }

    pub(super) fn wait_for_events_for_consumer(
        &self,
        consumer_id: SessionEventConsumerId,
        timeout: Duration,
    ) -> bool {
        let Ok(inner) = self.shared.inner.lock() else {
            return false;
        };
        self.wait_for_consumer(inner, consumer_id, timeout)
            .is_some_and(|inner| inner.has_event_for_consumer(consumer_id))
    }

    pub(super) fn wait_until_ready(
        &self,
        consumer_id: SessionEventConsumerId,
        cancelled: &AtomicBool,
    ) -> bool {
        let Ok(mut inner) = self.shared.inner.lock() else {
            return false;
        };
        while !cancelled.load(Ordering::Acquire) {
            if inner.has_event_for_consumer(consumer_id) {
                return true;
            }
            if inner.closed {
                break;
            }
            inner.consumer_wait_started();
            let Ok(waited) = self.shared.ready.wait(inner) else {
                return false;
            };
            inner = waited;
            inner.consumer_wait_finished();
        }
        false
    }

    pub(super) fn wake_consumers(&self) {
        // Synchronize with the predicate check so cancellation cannot be lost
        // between checking the flag and parking on the condition variable.
        let _guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.shared.ready.notify_all();
    }

    fn wait_for_consumer<'a>(
        &self,
        mut inner: MutexGuard<'a, SessionEventQueueInner>,
        consumer_id: SessionEventConsumerId,
        timeout: Duration,
    ) -> Option<MutexGuard<'a, SessionEventQueueInner>> {
        let wait_started = Instant::now();
        while !inner.has_event_for_consumer(consumer_id) && !inner.closed {
            let remaining = timeout.saturating_sub(wait_started.elapsed());
            if remaining.is_zero() {
                break;
            }
            inner.consumer_wait_started();
            let waited = self.shared.ready.wait_timeout(inner, remaining);
            let Ok((mut waited, wait_result)) = waited else {
                return None;
            };
            waited.consumer_wait_finished();
            inner = waited;
            if wait_result.timed_out() {
                break;
            }
        }
        Some(inner)
    }

    #[cfg(test)]
    pub(super) fn waiting_output_producers(&self) -> usize {
        self.shared
            .inner
            .lock()
            .map(|inner| inner.waiting_output_producers)
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn waiting_consumers(&self) -> usize {
        self.shared
            .inner
            .lock()
            .map(|inner| inner.waiting_consumers)
            .unwrap_or_default()
    }
}

impl SessionEventQueueInner {
    fn recompute_control_event_count(&mut self) {
        self.control_event_count = self
            .events
            .iter()
            .filter(|event| session_event_is_control(event))
            .count();
    }

    fn event_belongs_to_consumer(
        &self,
        event: &SessionEvent,
        consumer_id: SessionEventConsumerId,
    ) -> bool {
        if let SessionEvent::CleanupFailed {
            consumer_id: owner, ..
        } = event
        {
            return *owner == Some(consumer_id);
        }
        self.consumers.get(event_session_id(event)) == Some(&consumer_id)
    }

    fn has_event_for_consumer(&self, consumer_id: SessionEventConsumerId) -> bool {
        self.events
            .iter()
            .any(|event| self.event_belongs_to_consumer(event, consumer_id))
    }

    fn output_wait_started(&mut self) {
        #[cfg(test)]
        {
            self.waiting_output_producers = self.waiting_output_producers.saturating_add(1);
        }
    }

    fn output_wait_finished(&mut self) {
        #[cfg(test)]
        {
            self.waiting_output_producers = self.waiting_output_producers.saturating_sub(1);
        }
    }

    fn consumer_wait_started(&mut self) {
        #[cfg(test)]
        {
            self.waiting_consumers = self.waiting_consumers.saturating_add(1);
        }
    }

    fn consumer_wait_finished(&mut self) {
        #[cfg(test)]
        {
            self.waiting_consumers = self.waiting_consumers.saturating_sub(1);
        }
    }

    fn accepts(&self, session_id: &str) -> bool {
        !self.closed && !self.cancelled_sessions.contains(session_id)
    }

    fn resume_output_if_below_low_watermark(&mut self) -> bool {
        if self.output_backpressured
            && self.queued_output_bytes <= SESSION_EVENT_QUEUE_OUTPUT_LOW_WATERMARK
        {
            self.output_backpressured = false;
            true
        } else {
            false
        }
    }

    fn drain(&mut self, max_events: usize, max_output_bytes: Option<usize>) -> SessionDrain {
        let mut events = Vec::new();
        let mut stats = SessionDrainStats::default();
        for _ in 0..max_events {
            if let Some(max_output_bytes) = max_output_bytes {
                if mosh_frame_exceeds_budget(self.events.front(), &stats, max_output_bytes) {
                    break;
                }
                if stats.drained_output_bytes >= max_output_bytes
                    && stats.drained_events > 0
                    && matches!(self.events.front(), Some(SessionEvent::Output { .. }))
                {
                    break;
                }
                let remaining_output_budget =
                    max_output_bytes.saturating_sub(stats.drained_output_bytes);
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
                        stats.drained_events = stats.drained_events.saturating_add(1);
                        stats.drained_output_bytes =
                            stats.drained_output_bytes.saturating_add(chunk.len());
                        self.queued_output_bytes =
                            self.queued_output_bytes.saturating_sub(chunk.len());
                        events.push(SessionEvent::Output {
                            session_id,
                            data: chunk,
                        });
                        continue;
                    }
                }
            }
            let Some(event) = self.events.pop_front() else {
                break;
            };
            stats.drained_events = stats.drained_events.saturating_add(1);
            match &event {
                SessionEvent::MoshFrame { frame, .. } => {
                    stats.drained_output_bytes =
                        stats.drained_output_bytes.saturating_add(frame.byte_len());
                    self.queued_output_bytes =
                        self.queued_output_bytes.saturating_sub(frame.byte_len());
                }
                SessionEvent::Output { data, .. } => {
                    stats.drained_output_bytes =
                        stats.drained_output_bytes.saturating_add(data.len());
                    self.queued_output_bytes = self.queued_output_bytes.saturating_sub(data.len());
                }
                SessionEvent::OutputDropped { bytes, .. } => {
                    stats.dropped_output_bytes = stats.dropped_output_bytes.saturating_add(*bytes);
                }
                SessionEvent::CwdChanged { .. }
                | SessionEvent::CommandContext { .. }
                | SessionEvent::CommandAccepted { .. }
                | SessionEvent::Exited { .. }
                | SessionEvent::CleanupFailed { .. }
                | SessionEvent::OutputBoundary { .. }
                | SessionEvent::TmuxState { .. }
                | SessionEvent::Notice { .. }
                | SessionEvent::SshRuntimeModeConfirmed { .. }
                | SessionEvent::Error { .. } => {}
            }
            events.push(event);
        }
        self.recompute_control_event_count();
        stats.queued_events = self.events.len();
        stats.queued_output_bytes = self.queued_output_bytes;
        SessionDrain { events, stats }
    }

    fn drain_for_consumer(
        &mut self,
        consumer_id: SessionEventConsumerId,
        max_events: usize,
        max_output_bytes: Option<usize>,
    ) -> SessionDrain {
        let mut events = Vec::new();
        let mut stats = SessionDrainStats::default();
        while events.len() < max_events {
            let Some(index) = self
                .events
                .iter()
                .position(|event| self.event_belongs_to_consumer(event, consumer_id))
            else {
                break;
            };
            if let Some(max_output_bytes) = max_output_bytes {
                if mosh_frame_exceeds_budget(self.events.get(index), &stats, max_output_bytes) {
                    break;
                }
                let remaining = max_output_bytes.saturating_sub(stats.drained_output_bytes);
                let is_output = matches!(self.events.get(index), Some(SessionEvent::Output { .. }));
                if remaining == 0 && is_output {
                    break;
                }
                if let Some(SessionEvent::Output { session_id, data }) = self.events.get_mut(index)
                {
                    let take = data.len().min(remaining);
                    if data.len() > take {
                        let remaining_data = data.split_off(take);
                        let chunk = std::mem::replace(data, remaining_data);
                        let session_id = session_id.clone();
                        stats.drained_events = stats.drained_events.saturating_add(1);
                        stats.drained_output_bytes =
                            stats.drained_output_bytes.saturating_add(chunk.len());
                        self.queued_output_bytes =
                            self.queued_output_bytes.saturating_sub(chunk.len());
                        events.push(SessionEvent::Output {
                            session_id,
                            data: chunk,
                        });
                        continue;
                    }
                }
            }
            let Some(event) = self.events.remove(index) else {
                break;
            };
            stats.drained_events = stats.drained_events.saturating_add(1);
            match &event {
                SessionEvent::MoshFrame { frame, .. } => {
                    stats.drained_output_bytes =
                        stats.drained_output_bytes.saturating_add(frame.byte_len());
                    self.queued_output_bytes =
                        self.queued_output_bytes.saturating_sub(frame.byte_len());
                }
                SessionEvent::Output { data, .. } => {
                    stats.drained_output_bytes =
                        stats.drained_output_bytes.saturating_add(data.len());
                    self.queued_output_bytes = self.queued_output_bytes.saturating_sub(data.len());
                }
                SessionEvent::OutputDropped { bytes, .. } => {
                    stats.dropped_output_bytes = stats.dropped_output_bytes.saturating_add(*bytes);
                }
                SessionEvent::CwdChanged { .. }
                | SessionEvent::CommandContext { .. }
                | SessionEvent::CommandAccepted { .. }
                | SessionEvent::Exited { .. }
                | SessionEvent::CleanupFailed { .. }
                | SessionEvent::OutputBoundary { .. }
                | SessionEvent::TmuxState { .. }
                | SessionEvent::Notice { .. }
                | SessionEvent::SshRuntimeModeConfirmed { .. }
                | SessionEvent::Error { .. } => {}
            }
            events.push(event);
        }
        self.recompute_control_event_count();
        stats.queued_events = self
            .events
            .iter()
            .filter(|event| self.event_belongs_to_consumer(event, consumer_id))
            .count();
        stats.queued_output_bytes = self
            .events
            .iter()
            .filter(|event| self.event_belongs_to_consumer(event, consumer_id))
            .filter_map(|event| match event {
                SessionEvent::MoshFrame { frame, .. } => Some(frame.byte_len()),
                SessionEvent::Output { data, .. } => Some(data.len()),
                _ => None,
            })
            .sum();
        SessionDrain { events, stats }
    }
}

fn push_control_event(
    inner: &mut SessionEventQueueInner,
    event: SessionEvent,
) -> Result<(), SessionEvent> {
    if inner.control_event_count >= SESSION_EVENT_QUEUE_EVENT_LIMIT {
        if let Some(index) = inner
            .events
            .iter()
            .position(|queued| session_event_can_coalesce(queued, &event))
        {
            // Cwd and tmux state are snapshots. Remove the older snapshot and
            // append the latest one so it remains ordered after actionable
            // controls that arrived in between.
            inner.events.remove(index);
            inner.control_event_count = inner.control_event_count.saturating_sub(1);
        } else {
            return Err(event);
        }
    }
    inner.control_event_count = inner.control_event_count.saturating_add(1);
    inner.events.push_back(event);
    Ok(())
}

fn session_event_is_control(event: &SessionEvent) -> bool {
    !matches!(
        event,
        SessionEvent::Output { .. } | SessionEvent::MoshFrame { .. }
    )
}

fn session_event_can_coalesce(queued: &SessionEvent, incoming: &SessionEvent) -> bool {
    match (queued, incoming) {
        (
            SessionEvent::CwdChanged {
                session_id: queued_session,
                ..
            },
            SessionEvent::CwdChanged {
                session_id: incoming_session,
                ..
            },
        )
        | (
            SessionEvent::TmuxState {
                session_id: queued_session,
                ..
            },
            SessionEvent::TmuxState {
                session_id: incoming_session,
                ..
            },
        ) => queued_session == incoming_session,
        _ => false,
    }
}

fn event_session_id(event: &SessionEvent) -> &str {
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

// A frame cannot be split from its prediction. Allow one oversized frame to
// progress, then leave subsequent output for the consumer's next turn.
fn mosh_frame_exceeds_budget(
    event: Option<&SessionEvent>,
    stats: &SessionDrainStats,
    budget: usize,
) -> bool {
    matches!(event, Some(SessionEvent::MoshFrame { frame, .. })
        if budget == 0 || (stats.drained_output_bytes > 0
            && frame.byte_len() > budget.saturating_sub(stats.drained_output_bytes)))
}

#[cfg(test)]
mod encoding_boundary_tests {
    use super::SessionEventQueue;
    use crate::SessionEvent;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use std::time::Duration;

    #[test]
    fn idle_consumer_wakes_on_cancel_or_queue_close() {
        for close in [false, true] {
            let queue = SessionEventQueue::new();
            let pending = queue.clone();
            let cancelled = Arc::new(AtomicBool::new(false));
            let stop = cancelled.clone();
            let (done, result) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                done.send(pending.wait_until_ready(crate::SessionEventConsumerId(1), &stop))
                    .unwrap();
            });
            let start = std::time::Instant::now();
            while queue.waiting_consumers() == 0 {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
            if close {
                queue.close();
            } else {
                cancelled.store(true, Ordering::Release);
                queue.wake_consumers();
            }
            assert!(!result.recv_timeout(Duration::from_secs(5)).unwrap());
            worker.join().unwrap();
        }
    }

    #[test]
    fn cancelling_an_encoding_boundary_releases_it_behind_a_blocked_producer() {
        let queue = SessionEventQueue::new();
        let producer = queue.begin_push("other").unwrap();
        let pending = queue.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancelled.clone();
        let (done, result) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            done.send(pending.push_output_boundary_cancellable(
                "terminal",
                "encoding:test",
                &worker_cancel,
            ))
            .unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(20)).is_err());
        cancelled.store(true, Ordering::Release);
        let completed = result.recv_timeout(Duration::from_secs(2));
        // Unblock even on failure so the worker cannot hang the test process.
        drop(producer);
        worker.join().unwrap();
        assert!(!completed.expect("cancellation must not wait for source drain"));
        assert!(queue.drain(10).events.is_empty());
    }

    #[test]
    fn try_output_boundary_fails_fast_behind_an_active_producer() {
        let queue = SessionEventQueue::new();
        let producer = queue.begin_push("terminal").unwrap();
        assert!(!queue.try_push_output_boundary("terminal", "execution:test"));
        drop(producer);
        assert!(queue.try_push_output_boundary("terminal", "execution:test"));
        assert!(matches!(
            queue.drain(10).events.as_slice(),
            [SessionEvent::OutputBoundary { token, .. }] if token == "execution:test"
        ));
    }

    #[test]
    fn cancelled_session_tombstones_are_bounded() {
        let queue = SessionEventQueue::new();
        for index in 0..=super::SESSION_EVENT_QUEUE_CANCELLED_SESSION_LIMIT {
            queue.cancel_session(&format!("session-{index}"));
        }
        assert!(!queue.session_cancelled("session-0"));
        assert!(queue.session_cancelled(&format!(
            "session-{}",
            super::SESSION_EVENT_QUEUE_CANCELLED_SESSION_LIMIT
        )));
    }

    #[test]
    fn full_control_queue_waits_for_critical_command_event_instead_of_dropping_it() {
        let queue = SessionEventQueue::new();
        for index in 0..super::SESSION_EVENT_QUEUE_EVENT_LIMIT {
            assert!(queue.push(SessionEvent::CwdChanged {
                session_id: format!("session-{index}"),
                cwd: "/tmp".into(),
            }));
        }
        let producer_queue = queue.clone();
        let producer = std::thread::spawn(move || {
            producer_queue.push(SessionEvent::CommandAccepted {
                session_id: "critical".into(),
                command: "echo preserved".into(),
            })
        });
        // The producer waits while all slots contain distinct snapshots.
        let first = queue.drain(1);
        assert_eq!(first.events.len(), 1);
        assert!(producer.join().expect("producer must complete"));
        let events = queue
            .drain(super::SESSION_EVENT_QUEUE_EVENT_LIMIT + 1)
            .events;
        assert!(events.iter().any(|event| matches!(
            event,
            SessionEvent::CommandAccepted { session_id, .. } if session_id == "critical"
        )));
    }
}

#[cfg(test)]
mod mosh_tests {
    use super::SessionEventQueue;
    use crate::SessionEvent;
    use crate::mosh::MoshFrame;
    use nyaterm_terminal::prediction::TerminalPrediction;
    use std::sync::Arc;

    fn frame(sequence: u64, bytes: usize) -> SessionEvent {
        SessionEvent::MoshFrame {
            session_id: "mosh".into(),
            frame: MoshFrame {
                sequence,
                cols: 80,
                rows: 24,
                data: vec![0; bytes],
                prediction: Arc::new(TerminalPrediction::default()),
            },
        }
    }

    #[test]
    fn mosh_frames_are_atomic_and_respect_drain_budget() {
        let queue = SessionEventQueue::new();
        let SessionEvent::MoshFrame { frame: sample, .. } = frame(0, 100) else {
            unreachable!()
        };
        let bytes = sample.byte_len();
        queue.push(frame(1, 100));
        queue.push(frame(2, 100));
        assert!(
            queue
                .drain_with_output_budget(10, Some(0))
                .events
                .is_empty()
        );
        let first = queue.drain_with_output_budget(10, Some(50));
        assert_eq!(first.events.len(), 1);
        assert_eq!(first.stats.drained_output_bytes, bytes);
        assert_eq!(first.stats.queued_output_bytes, bytes);
        let second = queue.drain_with_output_budget(10, Some(50));
        assert!(
            matches!(&second.events[..], [SessionEvent::MoshFrame { frame, .. }] if frame.sequence == 2)
        );
        assert_eq!(second.stats.queued_output_bytes, 0);
    }
    #[test]
    fn mosh_consumer_budget_and_cancellation_release_pending_frames() {
        let queue = SessionEventQueue::new();
        let SessionEvent::MoshFrame { frame: sample, .. } = frame(0, 100) else {
            unreachable!()
        };
        let bytes = sample.byte_len();
        let consumer = crate::SessionEventConsumerId(42);
        queue.assign_consumer("mosh", consumer);
        queue.push(frame(1, 100));
        queue.push(frame(2, 100));
        let drained = queue.drain_blocking_for_consumer_with_output_budget(
            consumer,
            10,
            Some(50),
            std::time::Duration::ZERO,
        );
        assert_eq!(drained.events.len(), 1);
        assert_eq!(drained.stats.queued_output_bytes, bytes);
        queue.cancel_session("mosh");
        queue.push(frame(3, 100));
        let drained = queue.drain(10);
        assert!(drained.events.is_empty());
        assert_eq!(drained.stats.queued_output_bytes, 0);
    }
    #[test]
    fn cancelling_mosh_wakes_a_backpressured_producer() {
        let queue = SessionEventQueue::new();
        queue.push(frame(1, super::SESSION_EVENT_QUEUE_OUTPUT_LIMIT));
        let producer = queue.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            producer.push(frame(2, 1));
            tx.send(()).unwrap();
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(20))
                .is_err()
        );
        queue.cancel_session("mosh");
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        let drained = queue.drain(10);
        assert!(drained.events.is_empty());
        assert_eq!(drained.stats.queued_output_bytes, 0);
    }

    #[test]
    fn draining_mosh_output_wakes_a_backpressured_producer() {
        let queue = SessionEventQueue::new();
        queue.push(frame(1, super::SESSION_EVENT_QUEUE_OUTPUT_LIMIT));
        let producer = queue.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            producer.push(frame(2, 1));
            tx.send(()).unwrap();
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(20))
                .is_err()
        );
        let drained = queue.drain(1);
        assert_eq!(drained.events.len(), 1);
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        assert_eq!(queue.drain(10).events.len(), 1);
    }
}
