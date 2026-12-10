use futures::FutureExt;
use nyaterm_core::capabilities::{CapabilityScope, CapabilitySession};
use nyaterm_executor::blocking::{BlockingJobScheduler, JobRejected, JobTask};
use nyaterm_files::sftp::SftpTransferControl;
use nyaterm_mcp_protocol::transfers::{TransferJobResult, TransferStatus};
use nyaterm_mcp_protocol::{ExecutionTarget, RpcError};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::features::mcp::server::rpc_failure;

#[derive(Clone, Copy)]
pub(super) struct Progress {
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransferDirection {
    Upload,
    Download,
}

pub(super) struct TransferJob {
    pub direction: TransferDirection,
    pub owner: String,
    pub window: String,
    pub result: TransferJobResult,
    pub control: SftpTransferControl,
    pub cancellation: CancellationToken,
    pub progress: watch::Receiver<Option<Progress>>,
    task: Option<JobTask<Result<u64, &'static str>>>,
    finished: Option<Instant>,
    completion_pending: bool,
}

impl TransferJob {
    pub fn new(
        id: String,
        owner: String,
        window: String,
        target: ExecutionTarget,
        direction: TransferDirection,
        progress: watch::Receiver<Option<Progress>>,
    ) -> Self {
        Self {
            direction,
            owner,
            window,
            result: TransferJobResult {
                job_id: id,
                target,
                status: TransferStatus::Queued,
                bytes_transferred: 0,
                total_bytes: None,
                error_code: None,
            },
            control: SftpTransferControl::new(),
            cancellation: CancellationToken::new(),
            progress,
            task: None,
            finished: None,
            completion_pending: false,
        }
    }

    pub fn submit(
        &mut self,
        executor: &BlockingJobScheduler,
        run: impl FnOnce() -> Result<u64, &'static str> + Send + 'static,
    ) -> Result<(), JobRejected> {
        let id = self.result.job_id.clone();
        let direction = self.direction;
        self.task = Some(executor.submit_task("mcp-file-transfer", move |_| {
            let _span =
                tracing::info_span!("mcp_file_transfer", job_id = %id, ?direction).entered();
            tracing::info!(stage = "started", "MCP file transfer worker started");
            let result = run();
            tracing::info!(stage = "returned", "MCP file transfer worker returned");
            result
        })?);
        tracing::info!(
            job_id = %self.result.job_id,
            stage = "submitted",
            queue_depth = executor.metrics().queue_depth,
            "MCP file transfer submitted"
        );
        Ok(())
    }

    pub fn cancel(&mut self) {
        // Consume an already confirmed result before considering cancellation.
        self.refresh();
        if self.result.status.is_finished() || self.result.status == TransferStatus::Cancelling {
            return;
        }
        self.control.cancel();
        self.cancellation.cancel();
        self.result.status = TransferStatus::Cancelling;
        let cancelled_before_start = self.task.as_mut().is_some_and(JobTask::try_cancel_queued);
        tracing::info!(
            job_id = %self.result.job_id,
            stage = "cancel_requested",
            cancelled_before_start,
            "MCP file transfer cancellation requested"
        );
        if cancelled_before_start {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        if self.result.status.is_finished() {
            return;
        }
        self.refresh_progress();
        if let Some(result) = self.task.as_mut().and_then(|task| task.now_or_never()) {
            self.task = None;
            self.finish(result.unwrap_or(Err("worker_failed")));
        }
    }

    fn refresh_progress(&mut self) {
        if let Some(progress) = *self.progress.borrow_and_update() {
            self.result.bytes_transferred = progress.bytes;
            self.result.total_bytes = progress.total;
            if self.result.status != TransferStatus::Cancelling {
                self.result.status = TransferStatus::Running;
            }
        }
    }

    pub fn finish(&mut self, result: Result<u64, &'static str>) {
        self.refresh_progress();
        // A confirmed transfer commit wins a cancellation arriving after successful transfer.
        match result {
            Ok(bytes) => {
                self.result.status = TransferStatus::Completed;
                self.result.bytes_transferred = bytes;
                self.result.total_bytes = Some(bytes);
            }
            Err(code) => {
                self.result.status = if self.control.is_cancelled() {
                    TransferStatus::Cancelled
                } else {
                    TransferStatus::Failed
                };
                self.result.error_code = Some(if self.control.is_cancelled() {
                    "cancelled".into()
                } else {
                    code.into()
                });
            }
        }
        self.finished = Some(Instant::now());
        self.completion_pending = true;
        tracing::info!(
            job_id = %self.result.job_id,
            stage = "finished",
            status = ?self.result.status,
            error_code = self.result.error_code.as_deref(),
            "MCP file transfer finished"
        );
    }
}

#[derive(Default)]
pub(in crate::features) struct FileTransferState {
    pub(super) jobs: HashMap<String, TransferJob>,
}

impl FileTransferState {
    pub fn target(&self, owner: &str, id: &str) -> Option<&ExecutionTarget> {
        self.jobs
            .get(id)
            .filter(|job| job.owner == owner)
            .map(|job| &job.result.target)
    }

    pub fn has_active(&self) -> bool {
        self.jobs
            .values()
            .any(|job| !job.result.status.is_finished())
    }

    pub fn has_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub(super) fn check_capacity(
        &self,
        owner: &str,
        direction: TransferDirection,
        concurrent: usize,
    ) -> Result<(), RpcError> {
        if self.jobs.len() >= 128
            || self.jobs.values().filter(|job| job.owner == owner).count() >= 32
            || self
                .jobs
                .values()
                .filter(|job| job.direction == direction && !job.result.status.is_finished())
                .count()
                >= concurrent.clamp(1, 10)
        {
            return Err(rpc_failure(
                "resource_limit",
                "The file transfer capacity is full; wait for an existing job to finish.",
            ));
        }
        Ok(())
    }

    pub fn authorize(
        &self,
        id: &str,
        owner: &str,
        scope: &CapabilityScope,
        sessions: &[CapabilitySession],
    ) -> Result<ExecutionTarget, RpcError> {
        let job = self
            .jobs
            .get(id)
            .filter(|job| job.owner == owner)
            .ok_or_else(|| {
                rpc_failure(
                    "job_not_found",
                    "Transfer is unavailable or owned by another client.",
                )
            })?;
        let allowed = match &job.result.target {
            ExecutionTarget::Session { session_id }
                if sessions.iter().any(|s| s.id == *session_id && s.live) =>
            {
                scope.resolve(sessions).session_ids.contains(session_id)
            }
            target => match scope {
                CapabilityScope::AllSessions => true,
                CapabilityScope::CurrentWindow { owner_window_label } => {
                    *owner_window_label == job.window
                }
                CapabilityScope::Explicit { session_ids, .. } => target
                    .session_id()
                    .is_some_and(|id| session_ids.contains(id)),
            },
        };
        if !allowed {
            return Err(rpc_failure(
                "scope_denied",
                "The transfer target is outside the current scope.",
            ));
        }
        Ok(job.result.target.clone())
    }

    pub fn cancel_owner(&mut self, owner: &str) {
        for job in self.jobs.values_mut().filter(|job| job.owner == owner) {
            job.cancel();
        }
    }

    pub fn cancel_all(&mut self) {
        for job in self.jobs.values_mut() {
            job.cancel();
        }
    }

    pub fn refresh(&mut self, sessions: &[CapabilitySession]) -> Vec<String> {
        self.refresh_at(sessions, Instant::now())
    }

    pub(super) fn refresh_at(
        &mut self,
        sessions: &[CapabilitySession],
        now: Instant,
    ) -> Vec<String> {
        let mut completed = Vec::new();
        for job in self.jobs.values_mut() {
            if let Some(id) = job.result.target.session_id()
                && !sessions.iter().any(|s| {
                    s.id == id
                        && s.live
                        && s.owner_window_label
                            .as_deref()
                            .is_none_or(|window| window == job.window)
                })
            {
                job.cancel();
            }
            job.refresh();
            if std::mem::take(&mut job.completion_pending) {
                completed.push(job.result.job_id.clone());
            }
        }
        // Report completion before expiry, including after a suspended window
        // resumes, so the idempotency ledger never retains an orphaned pin.
        self.jobs.retain(|_, job| {
            !job.finished
                .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(600))
        });
        completed
    }
}

impl Drop for FileTransferState {
    fn drop(&mut self) {
        self.cancel_all();
    }
}
