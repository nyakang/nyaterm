use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

#[derive(Clone)]
pub struct RunControl {
    pub(super) state: Arc<State>,
}
pub(super) struct State {
    cancelled: AtomicBool,
    clock: Mutex<Clock>,
    pub notify: Notify,
}
struct Clock {
    start: Instant,
    paused: Option<Instant>,
    paused_total: Duration,
}
impl Default for RunControl {
    fn default() -> Self {
        Self {
            state: Arc::new(State {
                cancelled: AtomicBool::new(false),
                clock: Mutex::new(Clock {
                    start: Instant::now(),
                    paused: None,
                    paused_total: Duration::ZERO,
                }),
                notify: Notify::new(),
            }),
        }
    }
}
impl RunControl {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::Release);
        self.state.notify.notify_waiters();
    }
    pub fn pause(&self) {
        let mut clock = self.state.clock.lock().unwrap_or_else(|e| e.into_inner());
        if clock.paused.is_none() {
            clock.paused = Some(Instant::now());
        }
        drop(clock);
        self.state.notify.notify_waiters();
    }
    pub fn resume(&self) {
        let mut clock = self.state.clock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(paused) = clock.paused.take() {
            clock.paused_total += paused.elapsed();
        }
        drop(clock);
        self.state.notify.notify_waiters();
    }
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }
    pub fn is_paused(&self) -> bool {
        self.state
            .clock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .paused
            .is_some()
    }
    pub(super) fn elapsed(&self) -> Duration {
        let clock = self.state.clock.lock().unwrap_or_else(|e| e.into_inner());
        clock
            .paused
            .unwrap_or_else(Instant::now)
            .duration_since(clock.start)
            .saturating_sub(clock.paused_total)
    }
}
