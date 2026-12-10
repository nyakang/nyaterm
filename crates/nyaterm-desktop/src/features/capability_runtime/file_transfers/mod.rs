mod state;
#[cfg(test)]
mod tests;
mod worker;

pub(in crate::features) use state::FileTransferState;

use super::idempotency::Lookup;
use super::{CapabilityRequest, to_value};
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use gpui::Context;
use nyaterm_mcp_protocol::transfers::{SftpDownloadArgs, SftpUploadArgs, TransferJobArgs};
use nyaterm_mcp_protocol::{ExecutionTarget, RpcError, tool};
use serde_json::Value;
use state::{TransferDirection, TransferJob};

enum TransferRequest {
    Upload(SftpUploadArgs),
    Download(SftpDownloadArgs),
}

impl TransferRequest {
    fn direction(&self) -> TransferDirection {
        match self {
            Self::Upload(_) => TransferDirection::Upload,
            Self::Download(_) => TransferDirection::Download,
        }
    }

    fn idempotency_key(&self) -> Option<&str> {
        match self {
            Self::Upload(args) => args.idempotency_key.as_deref(),
            Self::Download(args) => args.idempotency_key.as_deref(),
        }
    }

    fn target(&self) -> ExecutionTarget {
        let (target, session_id) = match self {
            Self::Upload(args) => (&args.target, &args.session_id),
            Self::Download(args) => (&args.target, &args.session_id),
        };
        target.clone().unwrap_or_else(|| ExecutionTarget::Session {
            session_id: session_id.clone(),
        })
    }
}

impl NyaTermApp {
    pub(super) fn dispatch_mcp_transfer(
        &mut self,
        request: CapabilityRequest,
        cx: &mut Context<Self>,
    ) {
        let result = self.start_mcp_transfer(&request, cx);
        let _ = request.reply.send(result);
    }

    fn start_mcp_transfer(
        &mut self,
        request: &CapabilityRequest,
        cx: &mut Context<Self>,
    ) -> Result<Value, RpcError> {
        let args = match request.tool.as_str() {
            tool::SFTP_DOWNLOAD => TransferRequest::Download(
                serde_json::from_value(request.arguments.clone()).expect("validated download"),
            ),
            _ => TransferRequest::Upload(
                serde_json::from_value(request.arguments.clone()).expect("validated upload"),
            ),
        };
        let id = match self.mcp.capabilities.ledger.begin(
            &request.connection_id,
            &request.tool,
            args.idempotency_key(),
            &request.arguments,
        )? {
            Lookup::New(id) => id,
            Lookup::Complete(result) => return result,
            Lookup::Pending(_) => {
                return Err(rpc_failure(
                    "operation_pending",
                    "Transfer registration is pending.",
                ));
            }
        };
        self.poll_mcp_transfers();
        let result = self.register_mcp_transfer(request, args, &id);
        self.mcp.capabilities.ledger.finish(&id, result.clone());
        if result.is_ok() {
            self.mcp.capabilities.ledger.pin(&id, true);
        }
        self.ensure_terminal_execution_clock(cx);
        result
    }

    fn register_mcp_transfer(
        &mut self,
        request: &CapabilityRequest,
        args: TransferRequest,
        id: &str,
    ) -> Result<Value, RpcError> {
        if !self
            .mcp
            .capabilities
            .terminal_executions
            .accepts_background_operations()
        {
            return Err(rpc_failure("host_unavailable", "The workspace is closing."));
        }
        let direction = args.direction();
        let concurrent = match direction {
            TransferDirection::Upload => self.settings.summary().transfer_upload_threads,
            TransferDirection::Download => self.settings.summary().transfer_download_threads,
        };
        self.mcp.capabilities.file_transfers.check_capacity(
            &request.connection_id,
            direction,
            concurrent as usize,
        )?;
        let target = args.target();
        let prepared = self.prepare_mcp_file_service(request)?;
        let options = self.sftp_transfer_options();
        let (progress, receiver) = tokio::sync::watch::channel(None);
        let window = target
            .session_id()
            .and_then(|id| {
                self.mcp_live_sessions()
                    .into_iter()
                    .find(|session| session.id == id)
            })
            .and_then(|session| session.owner_window_label)
            .unwrap_or_else(|| self.mcp.owner_window_label.clone());
        let mut job = TransferJob::new(
            id.into(),
            request.connection_id.clone(),
            window,
            target,
            direction,
            receiver,
        );
        let control = job.control.clone();
        let cancellation = job.cancellation.clone();
        let executor = self.transfer.bulk_executor().map_err(|_| {
            rpc_failure("host_unavailable", "The transfer executor is unavailable.")
        })?;
        job.submit(executor, move || match args {
            TransferRequest::Upload(args) => {
                worker::upload(prepared, args, options, control, cancellation, progress)
            }
            TransferRequest::Download(args) => {
                worker::download(prepared, args, options, control, cancellation, progress)
            }
        })
        .map_err(|_| rpc_failure("resource_limit", "The transfer executor queue is full."))?;
        let response = to_value(job.result.clone());
        self.mcp
            .capabilities
            .file_transfers
            .jobs
            .insert(id.into(), job);
        response
    }

    pub(super) fn dispatch_mcp_transfer_control(&mut self, request: CapabilityRequest) {
        let args: TransferJobArgs =
            serde_json::from_value(request.arguments).expect("validated transfer job");
        let result = self
            .mcp
            .capabilities
            .file_transfers
            .jobs
            .get_mut(&args.job_id)
            .filter(|job| job.owner == request.connection_id)
            .ok_or_else(|| rpc_failure("job_not_found", "Transfer is unavailable."))
            .and_then(|job| {
                if request.tool == tool::SFTP_TRANSFER_CANCEL {
                    job.cancel();
                }
                job.refresh();
                to_value(job.result.clone())
            });
        self.poll_mcp_transfers();
        let _ = request.reply.send(result);
    }

    pub(in crate::features) fn poll_mcp_transfers(&mut self) {
        let sessions = self.mcp_live_sessions();
        for id in self.mcp.capabilities.file_transfers.refresh(&sessions) {
            self.mcp.capabilities.ledger.pin(&id, false);
        }
    }
}
