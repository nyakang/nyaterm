use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// One dial attempt, shared by the pending tab, jump chain and authentication prompts.
#[derive(Clone, Debug, Default)]
pub struct ConnectionAttempt(Arc<AttemptState>);

#[derive(Debug, Default)]
struct AttemptState {
    cancellation: CancellationToken,
    shell: AtomicU8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellAvailability {
    #[default]
    Unknown,
    Available,
    Unavailable,
}

#[derive(Debug, thiserror::Error)]
#[error("This SSH connection does not support shell commands (SFTP-only server)")]
pub struct ShellUnavailable;

impl ConnectionAttempt {
    pub fn shell_availability(&self) -> ShellAvailability {
        match self.0.shell.load(Ordering::Acquire) {
            1 => ShellAvailability::Available,
            2 => ShellAvailability::Unavailable,
            _ => ShellAvailability::Unknown,
        }
    }

    pub(crate) fn ensure_shell_available(&self) -> Result<(), ShellUnavailable> {
        if self.shell_availability() == ShellAvailability::Unavailable {
            Err(ShellUnavailable)
        } else {
            Ok(())
        }
    }

    pub(crate) fn record_shell_reply(&self, accepted: bool) {
        self.0
            .shell
            .store(if accepted { 1 } else { 2 }, Ordering::Release);
    }

    pub fn cancel(&self) {
        self.0.cancellation.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancellation.is_cancelled()
    }

    pub(crate) fn cancelled(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.0.cancellation.cancelled()
    }

    pub fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err("connection attempt cancelled".into())
        } else {
            Ok(())
        }
    }

    pub async fn until_cancelled<T>(
        &self,
        operation: impl std::future::Future<Output = T>,
    ) -> Result<T, String> {
        self.check()?;
        tokio::select! {
            result = operation => { self.check()?; Ok(result) },
            _ = self.cancelled() => Err("connection attempt cancelled".into()),
        }
    }

    pub fn receive<T>(&self, receiver: &mpsc::Receiver<T>, timeout: Duration) -> Result<T, String> {
        let deadline = Instant::now() + timeout;
        loop {
            self.check()?;
            if Instant::now() >= deadline {
                return Err("connection prompt timed out".into());
            }
            match receiver.recv_timeout(Duration::from_millis(25)) {
                Ok(value) => {
                    self.check()?;
                    return Ok(value);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("connection prompt closed".into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConnectionAttempt;
    use futures::FutureExt;
    use std::future::poll_fn;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Poll;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn pending_dial_stays_idle_and_wakes_on_cancellation_without_a_timer_tick() {
        let attempt = ConnectionAttempt::default();
        let cancel = attempt.clone();
        let polls = Arc::new(AtomicUsize::new(0));
        let observed = polls.clone();
        let task = tokio::spawn(async move {
            let dial = poll_fn(|_| {
                observed.fetch_add(1, Ordering::Relaxed);
                Poll::<()>::Pending
            });
            attempt.until_cancelled(dial).await
        });

        tokio::task::yield_now().await;
        // Paused time advances to each timer deadline while the runtime is idle.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(polls.load(Ordering::Relaxed), 1);
        let now = tokio::time::Instant::now();
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.unwrap_err(), "connection attempt cancelled");
        assert_eq!(tokio::time::Instant::now(), now);
    }

    #[test]
    fn cancellation_is_visible_to_late_waiters() {
        let attempt = ConnectionAttempt::default();
        attempt.clone().cancel();
        assert_eq!(attempt.cancelled().now_or_never(), Some(()));
        let dial = attempt.until_cancelled(async { panic!("cancelled dial started") });
        assert!(matches!(dial.now_or_never(), Some(Err(_))));
    }
}

#[cfg(test)]
mod capability_tests {
    use super::{ConnectionAttempt, ShellAvailability};

    #[test]
    fn shell_capability_is_shared_only_within_one_connection_attempt() {
        let first = ConnectionAttempt::default();
        let clone = first.clone();
        assert_eq!(first.shell_availability(), ShellAvailability::Unknown);
        first.record_shell_reply(true);
        assert_eq!(clone.shell_availability(), ShellAvailability::Available);
        first.record_shell_reply(false);
        assert!(clone.ensure_shell_available().is_err());
        assert_eq!(
            ConnectionAttempt::default().shell_availability(),
            ShellAvailability::Unknown
        );
    }

    #[tokio::test]
    async fn timeout_and_cancellation_do_not_claim_the_server_rejected_shell() {
        let attempt = ConnectionAttempt::default();
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(1),
            attempt.until_cancelled(std::future::pending::<()>()),
        )
        .await;
        assert_eq!(attempt.shell_availability(), ShellAvailability::Unknown);
        attempt.cancel();
        assert_eq!(attempt.shell_availability(), ShellAvailability::Unknown);
    }
}
