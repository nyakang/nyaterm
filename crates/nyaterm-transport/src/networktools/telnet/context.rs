//! Shared state for one Telnet listener generation.
//!
//! Events use nonblocking delivery. Registry snapshots remain authoritative.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use nyaterm_core::models::networktools::TelnetSettings;
use tokio_util::sync::CancellationToken;

use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::NetworkToolKind;

pub(super) struct TelnetContext {
    pub(super) settings: TelnetSettings,
    /// Working directory handed to every shell.
    pub(super) shell_dir: PathBuf,
    pub(super) events: SyncSender<NetworkToolEvent>,
    pub(super) generation: u64,
    /// Broadcasts listener shutdown to the accept loop and every session.
    pub(super) shutdown: CancellationToken,
}

impl TelnetContext {
    pub(super) fn send(&self, event: NetworkToolEvent) {
        let _ = self.events.try_send(event);
    }

    pub(super) fn send_failed(&self, message: String) {
        let _ = self.events.try_send(NetworkToolEvent::Failed {
            kind: NetworkToolKind::Telnet,
            generation: self.generation,
            message,
        });
    }

    pub(super) fn idle_timeout(&self) -> Duration {
        Duration::from_secs(u64::from(self.settings.idle_timeout_secs))
    }
}

/// The last moment a connection moved data, used for the idle timeout.
///
/// The PTY reader thread and the socket reader task both touch it, so it is a
/// plain atomic rather than a mutex.
pub(super) struct Activity {
    start: Instant,
    millis: std::sync::atomic::AtomicU64,
}

impl Activity {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            millis: std::sync::atomic::AtomicU64::new(0),
        })
    }

    pub(super) fn touch(&self) {
        let elapsed = self.start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        self.millis
            .store(elapsed, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn idle(&self) -> Duration {
        let last = self.millis.load(std::sync::atomic::Ordering::Relaxed);
        let now = self.start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        Duration::from_millis(now.saturating_sub(last))
    }
}
