//! UI-independent capability authorization, scope and bounded output policy.

pub mod idempotency;
mod output_store;
mod policy;
mod scope;
mod sftp;
pub mod stream_output;
mod tools;

pub use output_store::{
    DEFAULT_OUTPUT_ENTRY_LIMIT, DEFAULT_OUTPUT_STORE_LIMIT, DEFAULT_OUTPUT_TTL,
    MAX_OUTPUT_CHUNK_BYTES, OutputChunk, OutputStore, OutputStoreConfig, OutputStoreError,
    ProtectedOutput,
};
pub(crate) use policy::tokenize_shell;
pub use policy::{
    AgentApprovalDecision, CommandShell, PolicyDecision, RiskAssessment, assess_command_risk,
    assess_command_risk_for_shell, decide_native_policy, decide_policy, requires_single_approval,
};
pub use scope::{
    CapabilityScope, CapabilityScopeError, CapabilityScopeSnapshot, CapabilitySession,
};
pub use sftp::{SftpRiskOperation, assess_sftp_risk};
pub use tools::{assess_tool_risk, assess_tool_risk_for_shell};

pub use nyaterm_mcp_protocol::CapabilityAccess;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityDefinition {
    pub id: &'static str,
    pub access: CapabilityAccess,
    pub requires_session: bool,
}
