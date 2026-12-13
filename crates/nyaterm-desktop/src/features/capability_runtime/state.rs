#[cfg(test)]
use super::CapabilityApprovalRequest;
use super::{
    CapabilityApprovalOutcome, CapabilityRequest, CapabilityRuntimeState,
    PendingCapabilityApproval, to_value,
};
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use gpui::Context;
use nyaterm_core::capabilities::AgentApprovalDecision;
use nyaterm_mcp_protocol::{
    MAX_INLINE_OUTPUT_BYTES, OutputReadArgs, RpcError, tool, validate_tool_result,
};
use serde_json::Value;

impl CapabilityRuntimeState {
    pub(in crate::features) fn has_active_requests(&self) -> bool {
        self.file_transfers.has_active()
            || self
                .active_requests
                .values()
                .any(|(_, cancellation)| !cancellation.is_cancelled())
    }

    pub(in crate::features) fn expire_mcp_owner(&mut self, owner: &str) {
        self.file_transfers.cancel_owner(owner);
        self.ledger.forget_expired_owner(owner);
        // Recovery has expired, rather than merely losing a socket. Stop these
        // jobs before discarding the owner-to-generation association.
        self.terminal_executions
            .request_owner_background_shutdown(owner);
        self.terminal_executions
            .cancel_unbounded_inline_jobs_for_owner(owner);
    }

    pub(super) fn read_output(
        &mut self,
        owner: &str,
        args: OutputReadArgs,
    ) -> Result<Value, RpcError> {
        self.outputs
            .get_mut(owner)
            .ok_or_else(|| rpc_failure("output_not_found", "Output is unavailable or expired."))
            .and_then(|store| {
                store
                    .read(
                        &args.output_id,
                        args.offset,
                        args.max_bytes.unwrap_or(MAX_INLINE_OUTPUT_BYTES),
                    )
                    .map_err(|_| {
                        rpc_failure(
                            "output_not_found",
                            "Output is unavailable or offset is invalid.",
                        )
                    })
            })
            .and_then(to_value)
    }

    pub(in crate::features) fn protect_output(
        &mut self,
        owner: &str,
        tool_name: &str,
        value: Value,
    ) -> Result<Value, RpcError> {
        validate_tool_result(tool_name, &value)
            .map_err(|_| rpc_failure("internal_error", "Invalid capability result."))?;
        if matches!(
            tool_name,
            tool::OUTPUT_READ | tool::TERMINAL_POLL | tool::SFTP_READ_IMAGE
        ) {
            return Ok(value);
        }
        let text = serde_json::to_string(&value)
            .map_err(|_| rpc_failure("internal_error", "Cannot serialize capability result."))?;
        if text.len() <= MAX_INLINE_OUTPUT_BYTES {
            return Ok(value);
        }
        let store = self.outputs.entry(owner.to_string()).or_default();
        to_value(store.protect(text, MAX_INLINE_OUTPUT_BYTES))
    }

    pub(in crate::features) fn revoke_generation(&mut self, generation: &str) {
        let owners = self
            .owners
            .iter()
            .filter(|(_, (_, owner_generation))| owner_generation == generation)
            .map(|(owner, _)| owner.clone())
            .collect::<Vec<_>>();
        for owner in owners {
            self.file_transfers.cancel_owner(&owner);
            self.terminal_executions
                .request_owner_background_shutdown(&owner);
            self.terminal_executions
                .cancel_unbounded_inline_jobs_for_owner(&owner);
            for request in self.connection_disconnected(&owner) {
                let _ = request.reply.send(Err(rpc_failure(
                    "cancelled",
                    "Capability credential expired.",
                )));
            }
        }
    }

    pub(in crate::features) fn prune_cancelled(&mut self) {
        self.active_requests
            .retain(|_, (_, cancellation)| !cancellation.is_cancelled());
        self.outputs
            .values_mut()
            .for_each(nyaterm_core::OutputStore::cleanup);
        self.pending_approvals
            .retain(|_, pending| !pending.request.cancellation.is_cancelled());
        self.approval_order
            .retain(|request_id| self.pending_approvals.contains_key(request_id));
        self.session_opens.prune_waiters();
        self.ledger.cleanup();
    }

    #[cfg(test)]
    pub(in crate::features) fn pending_approval_requests(
        &mut self,
    ) -> Vec<CapabilityApprovalRequest> {
        self.prune_cancelled();
        self.approval_order
            .iter()
            .filter_map(|request_id| self.pending_approvals.get(request_id))
            .map(|pending| pending.approval.clone())
            .collect()
    }

    pub(in crate::features) fn has_session_grant(&self, key: &(String, String, String)) -> bool {
        self.session_grants.contains(key)
    }

    pub(in crate::features) fn queue_approval(&mut self, pending: PendingCapabilityApproval) {
        let request_id = pending.approval.request_id.clone();
        if self
            .pending_approvals
            .insert(request_id.clone(), pending)
            .is_none()
        {
            self.approval_order.push_back(request_id);
        }
    }

    pub(in crate::features) fn decide_approval(
        &mut self,
        request_id: &str,
        decision: AgentApprovalDecision,
    ) -> Option<CapabilityApprovalOutcome> {
        self.prune_cancelled();
        let mut pending = self.pending_approvals.remove(request_id)?;
        self.approval_order.retain(|id| id != request_id);
        if pending.request.cancellation.is_cancelled() {
            return None;
        }
        match decision {
            AgentApprovalDecision::Deny => {
                self.active_requests.remove(request_id);
                pending.request.approval_decision = Some("deny".to_string());
                Some(CapabilityApprovalOutcome::Denied(pending.request))
            }
            AgentApprovalDecision::AllowOnce => {
                pending.request.approved = true;
                pending.request.approval_decision = Some("allow_once".to_string());
                Some(CapabilityApprovalOutcome::Dispatch(pending.request))
            }
            AgentApprovalDecision::AllowSession => {
                if pending.approval.allow_session
                    && let Some(key) = pending.grant_key
                {
                    self.session_grants.insert(key);
                }
                pending.request.approved = true;
                pending.request.approval_decision = Some(
                    if pending.approval.allow_session {
                        "allow_session"
                    } else {
                        "allow_once"
                    }
                    .to_string(),
                );
                Some(CapabilityApprovalOutcome::Dispatch(pending.request))
            }
        }
    }

    pub(in crate::features) fn request_cancelled(
        &mut self,
        request_id: &str,
    ) -> Vec<CapabilityRequest> {
        let mut cancelled = Vec::new();
        if let Some((_, cancellation)) = self.active_requests.remove(request_id) {
            cancellation.cancel();
        }
        self.approval_order.retain(|id| id != request_id);
        if let Some(pending) = self.pending_approvals.remove(request_id) {
            pending.request.cancellation.cancel();
            cancelled.push(pending.request);
        }
        self.session_opens.cancel_request(request_id);
        cancelled
    }

    pub(in crate::features) fn connection_disconnected(
        &mut self,
        client_connection_id: &str,
    ) -> Vec<CapabilityRequest> {
        let mut disconnected = Vec::new();
        self.outputs.remove(client_connection_id);
        self.owners.remove(client_connection_id);
        self.active_requests.retain(|_, (owner, cancellation)| {
            if owner == client_connection_id {
                cancellation.cancel();
                false
            } else {
                true
            }
        });
        let request_ids = self
            .pending_approvals
            .iter()
            .filter(|(_, pending)| pending.request.connection_id == client_connection_id)
            .map(|(request_id, _)| request_id.clone())
            .collect::<Vec<_>>();
        for request_id in request_ids {
            self.approval_order.retain(|id| id != &request_id);
            if let Some(pending) = self.pending_approvals.remove(&request_id) {
                pending.request.cancellation.cancel();
                disconnected.push(pending.request);
            }
        }
        self.session_opens.disconnect(client_connection_id);
        self.session_grants
            .retain(|(connection_id, _, _)| connection_id != client_connection_id);
        disconnected
    }
}
impl NyaTermApp {
    pub(in crate::features) fn clear_capability_owner(
        &mut self,
        owner: &str,
        cx: &mut Context<Self>,
    ) {
        self.mcp.capabilities.file_transfers.cancel_owner(owner);
        self.mcp
            .capabilities
            .terminal_executions
            .forget_owner(owner);
        self.mcp.capabilities.outputs.remove(owner);
        for request in self.mcp.capabilities.connection_disconnected(owner) {
            request.cancellation.cancel();
            let _ = request
                .reply
                .send(Err(rpc_failure("cancelled", "Capability caller ended.")));
        }
        self.poll_terminal_executions(cx);
        self.defer_ai_panel_snapshot_flush(cx);
        cx.notify();
    }
}
