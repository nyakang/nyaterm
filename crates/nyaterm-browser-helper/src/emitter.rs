//! Event emitter: the only writer of the helper's stdout.
//!
//! Stdout carries the protocol. A single lock-guarded writer means the UI thread
//! and any timer callback cannot interleave two frames, and a write failure is
//! remembered instead of retried forever — once the application closes the pipe
//! there is nobody left to tell.

use std::sync::{Arc, Mutex};

use nyaterm_browser::{BrowserEvent, write_frame};

#[derive(Debug, Clone, Default)]
pub struct Emitter {
    inner: Arc<Mutex<EmitterState>>,
}

#[derive(Debug, Default)]
struct EmitterState {
    failed: bool,
}

impl Emitter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes one event frame. Failure is silent except for the one stderr line
    /// that explains it: a helper must never panic because its parent went away.
    pub fn send(&self, event: BrowserEvent) {
        let mut state = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.failed {
            return;
        }
        let mut stdout = std::io::stdout();
        if let Err(error) = write_frame(&mut stdout, &event) {
            state.failed = true;
            eprintln!("nyaterm-browser-helper: cannot report an event: {error}");
        }
    }

    /// Whether the application side of the channel is gone.
    pub fn failed(&self) -> bool {
        let state = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.failed
    }
}

#[cfg(test)]
mod tests {
    use super::Emitter;

    #[test]
    fn a_fresh_emitter_is_usable() {
        assert!(!Emitter::new().failed());
    }
}
