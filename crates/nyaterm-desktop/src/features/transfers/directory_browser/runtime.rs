use crate::features::transfers::file_operations::FileOperationEndpoint;
use nyaterm_files::sftp::SftpTransferControl;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct AdmissionState {
    running: HashMap<FileOperationEndpoint, usize>,
    waiting: Vec<(u64, u8, FileOperationEndpoint, usize)>,
    sequence: u64,
}
#[derive(Default)]
pub(super) struct Admission {
    state: Mutex<AdmissionState>,
    changed: Condvar,
}

pub(super) struct Permit {
    admission: Arc<Admission>,
    endpoint: FileOperationEndpoint,
}

impl Admission {
    pub(super) fn acquire(
        self: &Arc<Self>,
        endpoint: &FileOperationEndpoint,
        limit: usize,
        priority: u8,
        control: &SftpTransferControl,
    ) -> anyhow::Result<Permit> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.sequence = state.sequence.wrapping_add(1);
        let ticket = state.sequence;
        state
            .waiting
            .push((ticket, priority, endpoint.clone(), limit));
        loop {
            if let Err(error) = control.check_cancelled() {
                state.waiting.retain(|(id, _, _, _)| *id != ticket);
                self.changed.notify_all();
                return Err(error);
            }
            let next = state
                .waiting
                .iter()
                .filter(|(_, _, endpoint, limit)| {
                    state.running.get(endpoint).copied().unwrap_or(0) < *limit
                })
                .min_by_key(|(id, priority, _, _)| (*priority, *id))
                .map(|(id, _, _, _)| *id);
            if state.running.values().sum::<usize>() < 4 && next == Some(ticket) {
                state.waiting.retain(|(id, _, _, _)| *id != ticket);
                *state.running.entry(endpoint.clone()).or_default() += 1;
                return Ok(Permit {
                    admission: self.clone(),
                    endpoint: endpoint.clone(),
                });
            }
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self
            .admission
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(count) = state.running.get_mut(&self.endpoint) {
            *count -= 1;
            if *count == 0 {
                state.running.remove(&self.endpoint);
            }
        }
        self.admission.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::{Admission, Permit};
    use crate::features::transfers::file_operations::FileOperationEndpoint;
    use crate::thread_owner::spawn_joinable;
    use nyaterm_files::sftp::SftpTransferControl;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    fn wait_for_waiters(admission: &Admission, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while admission.state.lock().unwrap().waiting.len() != count {
            assert!(Instant::now() < deadline, "admission waiter did not arrive");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn waiter(
        admission: &Arc<Admission>,
        endpoint: FileOperationEndpoint,
        limit: usize,
        priority: u8,
        control: SftpTransferControl,
    ) -> (
        std::thread::JoinHandle<()>,
        mpsc::Receiver<anyhow::Result<Permit>>,
    ) {
        let admission = admission.clone();
        let (tx, rx) = mpsc::channel();
        let thread = spawn_joinable("directory-admission-test", move || {
            tx.send(admission.acquire(&endpoint, limit, priority, &control))
                .ok();
        })
        .unwrap();
        (thread, rx)
    }

    #[test]
    fn admission_prioritizes_foreground_and_cancels_waiters_without_leaking_slots() {
        let admission = Arc::new(Admission::default());
        let endpoint = FileOperationEndpoint::Session("compatibility".into());
        let first = admission
            .acquire(&endpoint, 1, 0, &SftpTransferControl::new())
            .unwrap();
        let cancel = SftpTransferControl::new();
        let (background, bg) = waiter(&admission, endpoint.clone(), 1, 1, cancel.clone());
        wait_for_waiters(&admission, 1);
        let (foreground, fg) = waiter(&admission, endpoint, 1, 0, SftpTransferControl::new());
        wait_for_waiters(&admission, 2);
        drop(first);
        let active = fg.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert!(bg.try_recv().is_err());
        cancel.cancel();
        assert!(bg.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        drop(active);
        foreground.join().unwrap();
        background.join().unwrap();
        let state = admission.state.lock().unwrap();
        assert!(state.running.is_empty());
        assert!(state.waiting.is_empty());
    }

    #[test]
    fn admission_limits_global_reads_to_four_and_each_endpoint_to_two() {
        let admission = Arc::new(Admission::default());
        let first_endpoint = FileOperationEndpoint::Session("a".into());
        let second_endpoint = FileOperationEndpoint::Session("b".into());
        let control = SftpTransferControl::new();
        let mut permits = Vec::new();
        for endpoint in [&first_endpoint, &second_endpoint] {
            for _ in 0..2 {
                permits.push(admission.acquire(endpoint, 2, 0, &control).unwrap());
            }
        }
        let (global, global_rx) = waiter(
            &admission,
            FileOperationEndpoint::Session("c".into()),
            2,
            0,
            control.clone(),
        );
        wait_for_waiters(&admission, 1);
        assert!(global_rx.try_recv().is_err());
        drop(permits.pop());
        let extra = global_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        drop(extra);
        let (endpoint, endpoint_rx) = waiter(&admission, first_endpoint, 2, 0, control.clone());
        wait_for_waiters(&admission, 1);
        assert!(endpoint_rx.try_recv().is_err());
        drop(permits.remove(0));
        drop(
            endpoint_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap(),
        );
        drop(permits);
        global.join().unwrap();
        endpoint.join().unwrap();
        assert!(admission.state.lock().unwrap().running.is_empty());
    }
}
