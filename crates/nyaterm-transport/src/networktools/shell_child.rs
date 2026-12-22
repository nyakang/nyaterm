//! The blocking owner reaps the process even if the async shell launch or
//! bridge is cancelled before its first poll.
use portable_pty::{Child, WriteCancellation};
use std::time::Duration;
use tokio::sync::oneshot;

pub(super) struct ShellChild {
    pub(super) status: oneshot::Receiver<u32>,
    cancellation: WriteCancellation,
}

impl ShellChild {
    pub(super) fn new(
        mut child: Box<dyn Child + Send + Sync>,
        cancellation: WriteCancellation,
    ) -> Self {
        let (tx, status) = oneshot::channel();
        tokio::task::spawn_blocking(move || {
            loop {
                match child.try_wait() {
                    Ok(Some(exit)) => {
                        let _ = tx.send(exit.exit_code());
                        return;
                    }
                    Ok(None) if !tx.is_closed() => std::thread::sleep(Duration::from_millis(50)),
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                }
            }
        });
        Self {
            status,
            cancellation,
        }
    }
}

impl Drop for ShellChild {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}
