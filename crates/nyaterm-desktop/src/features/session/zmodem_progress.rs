use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use nyaterm_terminal::local_progress::{LocalProgressCommand, LocalProgressFrame};

use crate::features::NyaTermApp;
use crate::features::pages::transfers::format_browser_file_size;
use crate::models::TransferJobKind;

static NEXT_PROGRESS_ID: AtomicU64 = AtomicU64::new(1);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Scheduling and identity only; the transfer queue owns bytes, speed and status.
pub(super) struct ZmodemTerminalProgressState {
    id: u64,
    job_id: String,
    started: Instant,
    emitted: Instant,
}

fn size(bytes: u64) -> String {
    if bytes == 0 {
        "0 B".into()
    } else {
        format_browser_file_size(Some(bytes))
    }
}

impl NyaTermApp {
    pub(super) fn present_zmodem_progress(&mut self, session_id: &str, force: bool) {
        let Some(progress) = self.zmodem_progress_presentation(session_id) else {
            return;
        };
        let previous = self
            .session
            .zmodem_state(session_id)
            .and_then(|state| state.terminal_progress.as_ref());
        let new_file = previous.is_none_or(|state| state.job_id != progress.job_id);
        let now = Instant::now();
        if !new_file
            && !force
            && previous.is_some_and(|state| now.duration_since(state.emitted) < PROGRESS_INTERVAL)
        {
            return;
        }
        if new_file {
            self.finish_zmodem_progress(
                session_id,
                &nyaterm_i18n::t!("fileTransfer.completed"),
                true,
            );
            self.session
                .zmodem_state_mut_or_default(session_id)
                .terminal_progress = Some(ZmodemTerminalProgressState {
                id: NEXT_PROGRESS_ID.fetch_add(1, Ordering::Relaxed),
                job_id: progress.job_id,
                started: now,
                emitted: now,
            });
        }
        let state = self
            .session
            .zmodem_state(session_id)
            .unwrap()
            .terminal_progress
            .as_ref()
            .unwrap();
        let id = state.id;
        let status = if progress.cancelling {
            nyaterm_i18n::t!("fileTransfer.cancelling").into_owned()
        } else {
            String::new()
        };
        let frame = self.zmodem_terminal_frame(state, now, status, false);
        self.submit_terminal_local_progress(
            session_id,
            if new_file {
                LocalProgressCommand::Begin { id, frame }
            } else {
                LocalProgressCommand::Update { id, frame }
            },
        );
        self.session
            .zmodem_state_mut(session_id)
            .unwrap()
            .terminal_progress
            .as_mut()
            .unwrap()
            .emitted = now;
    }

    pub(super) fn finish_zmodem_progress(
        &mut self,
        session_id: &str,
        status: &str,
        completed: bool,
    ) {
        let Some(state) = self
            .session
            .zmodem_state_mut(session_id)
            .and_then(|state| state.terminal_progress.take())
        else {
            return;
        };
        let frame = self.zmodem_terminal_frame(&state, Instant::now(), status.into(), completed);
        self.submit_terminal_local_progress(
            session_id,
            LocalProgressCommand::Finish {
                id: state.id,
                frame,
            },
        );
    }

    fn zmodem_terminal_frame(
        &self,
        state: &ZmodemTerminalProgressState,
        now: Instant,
        status: String,
        completed: bool,
    ) -> LocalProgressFrame {
        let job = self
            .transfer
            .transfer_jobs()
            .iter()
            .find(|job| job.id == state.job_id);
        let progress = job.and_then(|job| job.progress.as_ref());
        let title = match job.map(|job| &job.kind) {
            Some(TransferJobKind::ZmodemUpload { file_name, .. }) => {
                nyaterm_i18n::t!("zmodem.sendingFile", fileName = file_name.as_str()).into_owned()
            }
            Some(TransferJobKind::ZmodemDownload { file_name, .. }) => {
                nyaterm_i18n::t!("zmodem.receivingFile", fileName = file_name.as_str()).into_owned()
            }
            _ => String::new(),
        };
        let bytes = progress.map_or(0, |progress| progress.bytes_transferred);
        let ratio = progress
            .and_then(|progress| progress.total_bytes)
            .filter(|total| *total > 0)
            .map(|total| {
                if completed {
                    1.
                } else {
                    bytes.min(total) as f64 / total as f64
                }
            });
        let speed = job.map_or(0., |job| job.speed.bytes_per_second());
        LocalProgressFrame {
            title,
            amount: size(bytes),
            ratio,
            elapsed_secs: now.duration_since(state.started).as_secs(),
            speed: format!("{}/s", size(speed.max(0.) as u64)),
            status,
        }
    }

    pub(in crate::features) fn zmodem_owns_terminal_input(&self, session_id: &str) -> bool {
        self.session
            .zmodem_state(session_id)
            .is_some_and(|state| state.runtime_consumer().is_some())
    }

    pub(in crate::features) fn cancel_active_terminal_zmodem(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        let Some(session_id) = self
            .session
            .active_id_owned()
            .filter(|id| self.zmodem_owns_terminal_input(id))
        else {
            return false;
        };
        self.cancel_zmodem_transfer(&session_id, cx);
        true
    }
}
