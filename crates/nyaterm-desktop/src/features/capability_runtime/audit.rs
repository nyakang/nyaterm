use super::{CapabilityCaller, CapabilityRequest};
use crate::features::NyaTermApp;
use crate::features::runtime_jobs::await_blocking_result;
use gpui::Context;
use nyaterm_core::ai::{AppendAiAuditRequest, RiskLevel, sanitize_ai_diagnostic};
use nyaterm_core::capabilities::RiskAssessment;
use nyaterm_mcp_protocol::{definition_for_tool, tool};
use nyaterm_store::StoreDomain;
use serde_json::Value;
use std::time::Instant;

pub(super) struct McpAuditContext {
    pub(super) source: String,
    pub(super) connection_id: Option<String>,
    pub(super) client: String,
    pub(super) capability: String,
    pub(super) session_id: Option<String>,
    pub(super) permission_mode: nyaterm_core::AiPermissionMode,
    pub(super) risk_level: Option<RiskLevel>,
    pub(super) approval_decision: Option<String>,
    pub(super) started_at: Instant,
    pub(super) inserted_to_terminal: bool,
}

impl NyaTermApp {
    pub(in crate::features) fn record_native_control_audit(
        &mut self,
        capability: &str,
        success: bool,
        cx: &mut Context<Self>,
    ) {
        let permission_mode = if self.ai.run_settings().agent_command_execution_mode
            == nyaterm_core::AgentCommandExecutionMode::ConfirmEach
        {
            nyaterm_core::AiPermissionMode::Confirm
        } else {
            nyaterm_core::AiPermissionMode::Auto
        };
        self.persist_mcp_audit(
            AppendAiAuditRequest {
                connection_id: None,
                action: "agent.capability".into(),
                user_input: None,
                generated_command: None,
                risk_level: None,
                inserted_to_terminal: false,
                executed: success,
                blocked: !success,
                source: Some("native".into()),
                client: Some("NyaTerm Native Agent".into()),
                capability: Some(capability.into()),
                session_id: None,
                permission_mode: Some(permission_mode),
                approval_decision: None,
                success: Some(success),
                duration_ms: self.ai.native_call_elapsed_ms(),
                error: (!success).then(|| "capability_failed".into()),
            },
            cx,
        );
    }

    pub(super) fn persist_mcp_audit(
        &mut self,
        audit: AppendAiAuditRequest,
        cx: &mut Context<Self>,
    ) {
        let store = self.store_blocking_client();
        let write_lock = self.ai.history_audit_write_lock();
        let task = self.blocking_jobs.submit_task("mcp-audit-save", move |_| {
            let _guard = write_lock
                .lock()
                .map_err(|_| "AI audit write lock poisoned".to_string())?;
            store
                .request_fn(StoreDomain::Ai, move |database| {
                    database.append_ai_audit(audit)
                })
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |_this, _cx| {
            if let Err(error) = await_blocking_result(task).await {
                tracing::warn!(error = %error, "failed to persist MCP audit event");
            }
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::features) fn record_mcp_audit(
        &mut self,
        request: &CapabilityRequest,
        assessment: Option<&RiskAssessment>,
        approval_decision: Option<&str>,
        success: Option<bool>,
        blocked: bool,
        duration_ms: Option<u64>,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let audit = AppendAiAuditRequest {
            connection_id: self.mcp_audit_connection_target(request),
            action: "mcp.capability".to_string(),
            user_input: None,
            generated_command: None,
            risk_level: assessment.map(|risk| risk.level.clone()),
            inserted_to_terminal: false,
            executed: success == Some(true),
            blocked,
            source: Some(
                match request.caller {
                    CapabilityCaller::Mcp => "mcp",
                    CapabilityCaller::Native { .. } => "native",
                }
                .to_string(),
            ),
            client: Some(sanitize_ai_diagnostic(&request.client, 128)),
            capability: Some(
                definition_for_tool(&request.tool)
                    .map_or("unknown", |definition| definition.tool)
                    .to_string(),
            ),
            session_id: request.resolved_session_id.clone().or_else(|| {
                request
                    .arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            permission_mode: Some(request.permission_mode.clone()),
            approval_decision: approval_decision.map(ToOwned::to_owned),
            success,
            duration_ms,
            error: error.map(|_| "capability_failed".to_string()),
        };
        self.persist_mcp_audit(audit, cx);
    }

    pub(super) fn record_mcp_audit_result(
        &mut self,
        audit_context: McpAuditContext,
        success: bool,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let duration_ms =
            u64::try_from(audit_context.started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
        let audit = AppendAiAuditRequest {
            connection_id: audit_context.connection_id,
            action: "mcp.capability".to_string(),
            user_input: None,
            generated_command: None,
            risk_level: audit_context.risk_level,
            inserted_to_terminal: audit_context.inserted_to_terminal,
            executed: success,
            blocked: !success,
            source: Some(audit_context.source),
            client: Some(audit_context.client),
            capability: Some(audit_context.capability),
            session_id: audit_context.session_id,
            permission_mode: Some(audit_context.permission_mode),
            approval_decision: audit_context.approval_decision,
            success: Some(success),
            duration_ms: Some(duration_ms),
            error: error.map(|_| "capability_failed".to_string()),
        };
        self.persist_mcp_audit(audit, cx);
    }
}
