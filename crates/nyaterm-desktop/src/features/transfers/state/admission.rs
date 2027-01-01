use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobResult, TransferJobState, TransferJobStatus,
};
use crate::thread_owner::spawn_joinable;
use futures::channel::mpsc::UnboundedSender;
use nyaterm_files::transfer_admission::{Direction, Queue};
use std::thread::JoinHandle;

#[cfg(test)]
mod tests;

fn direction(kind: &TransferJobKind) -> Option<Direction> {
    match kind {
        TransferJobKind::Download { .. } => Some(Direction::Download),
        TransferJobKind::Upload { .. } => Some(Direction::Upload),
        TransferJobKind::SendTo { .. } => Some(Direction::Copy),
        TransferJobKind::Delete { .. } => Some(Direction::Delete),
        _ => None,
    }
}

struct Task {
    name: &'static str,
    tx: UnboundedSender<TransferJobResult>,
    work: Option<Box<dyn FnOnce() + Send>>,
    thread: Option<JoinHandle<()>>,
}

/// Row state is authoritative. Files computes admission and this adapter
/// translates cancellation and worker failures into terminal events.
#[derive(Default)]
pub(super) struct TransferAdmission {
    tasks: Queue<Task>,
}

impl TransferAdmission {
    pub(super) fn manages(&self, id: &str) -> bool {
        self.tasks.contains(id)
    }

    pub(super) fn enqueue(
        &mut self,
        job: &mut TransferJobState,
        name: &'static str,
        tx: UnboundedSender<TransferJobResult>,
        work: Box<dyn FnOnce() + Send>,
    ) {
        let direction = direction(&job.kind).expect("bulk transfer direction");
        self.enqueue_in_direction(job, direction, name, tx, work);
    }

    pub(super) fn enqueue_delete(
        &mut self,
        job: &mut TransferJobState,
        name: &'static str,
        tx: UnboundedSender<TransferJobResult>,
        work: Box<dyn FnOnce() + Send>,
    ) {
        self.enqueue_in_direction(job, Direction::Delete, name, tx, work);
    }

    fn enqueue_in_direction(
        &mut self,
        job: &mut TransferJobState,
        direction: Direction,
        name: &'static str,
        tx: UnboundedSender<TransferJobResult>,
        work: Box<dyn FnOnce() + Send>,
    ) {
        job.status = TransferJobStatus::Queued;
        job.detail = "Queued".to_string();
        self.tasks.enqueue(
            job.id.clone(),
            direction,
            Task {
                name,
                tx,
                work: Some(work),
                thread: None,
            },
        );
    }

    pub(super) fn supports(kind: &TransferJobKind) -> bool {
        direction(kind).is_some()
    }

    pub(super) fn reconcile(
        &mut self,
        jobs: &mut [TransferJobState],
        download: u32,
        upload: u32,
    ) -> Vec<JoinHandle<()>> {
        self.reconcile_with_spawn(jobs, download, upload, |name, work| {
            spawn_joinable(name, work)
        })
    }

    fn reconcile_with_spawn(
        &mut self,
        jobs: &mut [TransferJobState],
        download: u32,
        upload: u32,
        mut spawn: impl FnMut(&'static str, Box<dyn FnOnce() + Send>) -> std::io::Result<JoinHandle<()>>,
    ) -> Vec<JoinHandle<()>> {
        self.tasks
            .reconcile(
                jobs,
                download,
                upload,
                |job| &job.id,
                Task::status,
                |job, direction, task| task.start(job, direction, &mut spawn),
            )
            .into_iter()
            .filter_map(|task| task.thread)
            .collect()
    }

    pub(super) fn shutdown(&mut self) -> Vec<JoinHandle<()>> {
        self.tasks.drain().filter_map(|task| task.thread).collect()
    }
}

impl Task {
    fn status(job: &mut TransferJobState, task: &Self) -> Option<TransferJobStatus> {
        if task.work.is_some()
            && matches!(
                job.status,
                TransferJobStatus::Queued
                    | TransferJobStatus::Paused
                    | TransferJobStatus::Running
                    | TransferJobStatus::Cancelling
            )
            && (job.status == TransferJobStatus::Cancelling
                || job
                    .control
                    .as_ref()
                    .is_some_and(|control| control.is_cancelled()))
        {
            // Remain non-retryable until the terminal event is consumed.
            job.status = TransferJobStatus::Cancelling;
            job.detail = "Cancelling".to_string();
            job.control = None;
            let _ = task.tx.unbounded_send(TransferJobResult {
                id: job.id.clone(),
                event: TransferJobEvent::Finished(Err(
                    nyaterm_files::sftp::SFTP_TRANSFER_CANCELLED.into(),
                )),
            });
            return None;
        }
        Some(job.status)
    }

    fn start(
        &mut self,
        job: &mut TransferJobState,
        direction: Direction,
        spawn: &mut impl FnMut(
            &'static str,
            Box<dyn FnOnce() + Send>,
        ) -> std::io::Result<JoinHandle<()>>,
    ) {
        job.status = TransferJobStatus::Running;
        job.detail = if direction == Direction::Delete {
            nyaterm_i18n::t!(
                "fileTransfer.detailDeleting",
                path = job.display_name.clone()
            )
            .to_string()
        } else {
            "Transferring".to_string()
        };
        if let Some(control) = &job.control {
            control.resume();
        }
        if let Some(work) = self.work.take() {
            let tx = self.tx.clone();
            let failure_id = job.id.clone();
            let control = job.control.clone();
            // A paused transfer must not occupy a shared blocking-pool slot:
            // its operation retains its runtime and can be readmitted later.
            match spawn(
                self.name,
                Box::new(move || {
                    // Cancellation may arrive after admission but before the worker starts.
                    // Once work starts, its own result remains authoritative.
                    if control
                        .as_ref()
                        .is_some_and(|control| control.is_cancelled())
                    {
                        let _ = tx.unbounded_send(TransferJobResult {
                            id: failure_id,
                            event: TransferJobEvent::Finished(Err(
                                nyaterm_files::sftp::SFTP_TRANSFER_CANCELLED.into(),
                            )),
                        });
                        return;
                    }
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
                        let _ = tx.unbounded_send(TransferJobResult {
                            id: failure_id,
                            event: TransferJobEvent::Finished(Err(
                                "transfer worker panicked".into()
                            )),
                        });
                    }
                }),
            ) {
                Ok(thread) => self.thread = Some(thread),
                Err(_) => {
                    let _ = self.tx.unbounded_send(TransferJobResult {
                        id: job.id.clone(),
                        event: TransferJobEvent::Finished(Err(
                            "failed to start transfer worker".into()
                        )),
                    });
                }
            }
        }
    }
}
