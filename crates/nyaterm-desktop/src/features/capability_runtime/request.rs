use super::terminal_execution;
use nyaterm_core::ai::RiskLevel;
use nyaterm_core::capabilities::CapabilityScope;
use nyaterm_mcp_protocol::RpcError;
use serde_json::Value;

#[derive(Clone)]
pub(in crate::features) enum CapabilityCaller {
    Mcp,
    Native {
        run_id: String,
        ai_session_id: String,
        model_risk: Option<RiskLevel>,
    },
}

pub(in crate::features) struct CapabilityRequest {
    pub terminal_plan: Option<terminal_execution::McpTerminalExecutionPlan>,
    pub extended_results: bool,
    pub resolved_session_id: Option<String>,
    /// Server-issued MCP client owner identity; never a saved host ID.
    pub connection_id: String,
    pub request_id: String,
    pub generation: String,
    pub client: String,
    pub permission_mode: nyaterm_core::AiPermissionMode,
    pub scope: CapabilityScope,
    pub tool: String,
    pub arguments: Value,
    pub cancellation: tokio_util::sync::CancellationToken,
    pub approved: bool,
    pub approval_decision: Option<String>,
    pub caller: CapabilityCaller,
    pub reply: tokio::sync::oneshot::Sender<Result<Value, RpcError>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct CapabilityApprovalRequest {
    pub request_id: String,
    pub approval_instance_id: String,
    pub client: String,
    pub capability: String,
    pub target: Option<String>,
    pub parameter_summary: String,
    pub risk_level: String,
    pub destructive: bool,
    pub allow_session: bool,
}

pub(in crate::features) struct PendingCapabilityApproval {
    pub(in crate::features) request: CapabilityRequest,
    pub(in crate::features) approval: CapabilityApprovalRequest,
    pub(in crate::features) grant_key: Option<(String, String, String)>,
}

pub(in crate::features) enum CapabilityApprovalOutcome {
    Dispatch(CapabilityRequest),
    Denied(CapabilityRequest),
}
