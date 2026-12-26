//! Shared capability authorization, execution, bounded output and audit adapters.
pub(in crate::features) mod approvals;
mod audit;
mod authorization;
mod background_targets;
pub(in crate::features) use background_targets::BackgroundTarget;
mod dispatch;
mod file_transfers;
mod idempotency;
mod queries;
mod request;
mod rpc;
mod session_open;
mod sftp;
mod state;
pub(in crate::features) mod terminal_execution;

#[cfg(test)]
pub(in crate::features) use authorization::mcp_grant_key;
pub(in crate::features) use authorization::mcp_request_target;
#[cfg(test)]
pub(in crate::features) use queries::connection_group_path;
pub(in crate::features) use queries::connection_type_name;
pub(in crate::features) use request::{
    CapabilityApprovalOutcome, CapabilityApprovalRequest, CapabilityCaller, CapabilityRequest,
    PendingCapabilityApproval,
};
pub(in crate::features) use rpc::to_value;

use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Default)]
pub(in crate::features) struct CapabilityRuntimeState {
    pub(in crate::features) pending_approvals: HashMap<String, PendingCapabilityApproval>,
    pub(in crate::features) approval_order: VecDeque<String>,
    pub(in crate::features) session_grants: HashSet<(String, String, String)>,
    pub(in crate::features) terminal_executions: terminal_execution::TerminalExecutionState,
    pub(in crate::features) file_transfers: file_transfers::FileTransferState,
    session_opens: session_open::SessionOpenState,
    ledger: idempotency::IdempotencyLedger,
    pub(in crate::features) outputs: HashMap<String, nyaterm_core::OutputStore>,
    active_requests: HashMap<String, (String, tokio_util::sync::CancellationToken)>,
    owners: HashMap<String, (CapabilityCaller, String)>,
}

#[cfg(test)]
mod tests;
