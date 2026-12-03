//! In-memory screen peer for application lifecycle tests; launches no process.
use std::sync::Arc;
use std::time::Instant;

use crate::ipc::{Control, Frame};
use crate::screen::{CleanupStatus, Mailbox, ScreenHandle};

pub struct ScreenPeer(Arc<Mailbox>);

impl ScreenPeer {
    pub fn new() -> (ScreenHandle, Self) {
        let mailbox = Arc::new(Mailbox::new());
        (
            ScreenHandle {
                mailbox: mailbox.clone(),
                cleanup_ticket: Arc::new(CleanupStatus::default()),
            },
            Self(mailbox),
        )
    }

    pub fn frame(&self, frame: Frame) {
        let mut state = self.0.state.lock().unwrap();
        assert!(state.latest.is_none(), "fixture must respect frame credit");
        state.latest = Some((frame, Instant::now()));
        drop(state);
        self.0.wake();
    }

    pub fn event(&self, event: Control) {
        self.0.state.lock().unwrap().events.push_back(event);
        self.0.wake();
    }

    pub fn controls(&self) -> Vec<Control> {
        self.0.state.lock().unwrap().input.drain(..).collect()
    }
}
