use super::{
    CapabilityApprovalRequest, CapabilityCaller, CapabilityRequest, PendingCapabilityApproval,
};
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use gpui::Context;
use nyaterm_core::ai::RiskLevel;
use nyaterm_core::ai::external_agents::permissions::{Operation, Rule};
use nyaterm_core::capabilities::{
    CapabilityScopeSnapshot, CommandShell, PolicyDecision, RiskAssessment,
    assess_tool_risk_for_shell, decide_native_policy, decide_policy, requires_single_approval,
};
use nyaterm_core::models::connection::AiExecutionProfile;
use nyaterm_mcp_protocol::{definition_for_tool, tool, validate_tool_arguments};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Valid only for the immediate dispatch that follows these live checks.
pub(super) struct AuthorizedRequest {
    pub(super) request: CapabilityRequest,
    pub(super) scope: CapabilityScopeSnapshot,
    pub(super) assessment: Option<RiskAssessment>,
    pub(super) approval_decision: Option<String>,
}

impl NyaTermApp {
    fn is_sudo_pull(request: &CapabilityRequest) -> bool {
        matches!(
            request.tool.as_str(),
            tool::TERMINAL_EXECUTE | tool::TERMINAL_START
        ) && request
            .arguments
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(nyaterm_core::docker_command::needs_sudo_approval)
    }

    pub(in crate::features) fn assess_capability_request_risk(
        &self,
        request: &CapabilityRequest,
    ) -> Option<RiskAssessment> {
        if Self::is_sudo_pull(request) {
            return Some(RiskAssessment {
                level: RiskLevel::Critical,
                reason: nyaterm_core::docker_command::SUDO_NOTICE.to_owned(),
                auto_executable: false,
            });
        }
        // Only the legacy local background executor selects a fixed shell. SSH
        // exec uses the remote login shell, and an interactive PTY can have entered
        // a nested shell. Neither the configured profile nor tool arguments prove
        // which parser will execute the command.
        let fixed_local_shell = request.tool == tool::TERMINAL_EXECUTE
            && request.terminal_plan.is_none()
            && self.terminal_execution_policy(request).background
            && request.resolved_session_id.as_deref().is_some_and(|id| {
                self.session
                    .session_info(id)
                    .is_some_and(|session| session.kind == nyaterm_transport::SessionKind::LocalPty)
            });
        let shell = if fixed_local_shell {
            if cfg!(windows) {
                CommandShell::Cmd
            } else {
                CommandShell::Posix
            }
        } else {
            CommandShell::Unknown
        };
        assess_tool_risk_for_shell(&request.tool, &request.arguments, shell)
    }

    pub(super) fn authorize_capability_request(
        &mut self,
        mut request: CapabilityRequest,
        cx: &mut Context<Self>,
    ) -> Option<AuthorizedRequest> {
        if matches!(request.caller, CapabilityCaller::Native { .. }) {
            request.permission_mode = if self.ai.run_settings().agent_command_execution_mode
                == nyaterm_core::AgentCommandExecutionMode::ConfirmEach
            {
                nyaterm_core::AiPermissionMode::Confirm
            } else {
                nyaterm_core::AiPermissionMode::Auto
            };
        }
        let _client_identity = request.client.as_str();
        if matches!(request.caller, CapabilityCaller::Mcp)
            && !self.mcp.generation_matches(&request.generation)
        {
            self.reject_capability(
                request,
                "authentication_failed",
                "MCP credential was rotated or expired.",
                cx,
            );
            return None;
        }
        if request.cancellation.is_cancelled() {
            self.reject_capability(request, "cancelled", "The MCP request was cancelled.", cx);
            return None;
        }
        let Some(definition) = definition_for_tool(&request.tool) else {
            self.reject_capability(request, "invalid_argument", "Unknown NyaTerm MCP tool.", cx);
            return None;
        };
        if validate_tool_arguments(&request.tool, &request.arguments).is_err() {
            self.reject_capability(
                request,
                "invalid_argument",
                "Invalid capability arguments.",
                cx,
            );
            return None;
        }
        if let CapabilityCaller::Native {
            run_id,
            ai_session_id,
            ..
        } = &request.caller
            && !self.ai.native_run_is_live(run_id, ai_session_id)
        {
            self.reject_capability(request, "cancelled", "Native run is no longer active.", cx);
            return None;
        }
        nyaterm_mcp_protocol::normalize_session_target(&mut request.arguments);
        if nyaterm_mcp_protocol::transfers::is_transfer_tool(&request.tool)
            && (self.security.screen_locked()
                || !matches!(request.caller, CapabilityCaller::Mcp)
                || !self.mcp.is_external_generation(&request.generation))
        {
            self.reject_capability(
                request,
                "scope_denied",
                "Local file transfers require an unlocked Host and an external MCP credential.",
                cx,
            );
            return None;
        }
        if request.terminal_plan.is_none() {
            request.terminal_plan = self.resolve_public_mcp_terminal_plan(&request);
        }
        let saved_target = request
            .arguments
            .get("target")
            .and_then(|value| {
                serde_json::from_value::<nyaterm_mcp_protocol::ExecutionTarget>(value.clone()).ok()
            })
            .and_then(|target| target.connection_id().map(str::to_owned));
        if let Some(id) = &saved_target
            && let Err(error) = self.authorize_saved_target(&request, id)
        {
            self.reject_capability(request, &error.code, &error.message, cx);
            return None;
        }
        let scope = request.scope.resolve(&self.mcp_live_sessions());
        if definition.requires_session && saved_target.is_none() {
            let requested = request.arguments.get("sessionId").and_then(Value::as_str);
            let session_id = match scope.resolve_session(requested) {
                Ok(id) => id,
                Err(_) => {
                    self.reject_capability(
                        request,
                        "scope_denied",
                        "Target is unavailable or outside this capability scope.",
                        cx,
                    );
                    return None;
                }
            };
            request.arguments["sessionId"] = Value::String(session_id.clone());
            request.resolved_session_id = Some(session_id.clone());
            if matches!(
                request.tool.as_str(),
                tool::TERMINAL_EXECUTE | tool::TERMINAL_START
            ) && self.session.metadata(&session_id).is_some_and(|metadata| {
                metadata.ai_execution_profile == AiExecutionProfile::Disabled
            }) {
                self.reject_capability(
                    request,
                    "permission_denied",
                    "AI execution is disabled for this session.",
                    cx,
                );
                return None;
            }
        }
        if matches!(
            request.tool.as_str(),
            tool::TERMINAL_POLL | tool::TERMINAL_STOP
        ) {
            let job_id = request
                .arguments
                .get("jobId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match self.authorize_terminal_job(&request.connection_id, &request.scope, job_id) {
                Ok(target) => {
                    if let Some(id) = target.connection_id()
                        && let Err(error) = self.authorize_saved_target(&request, id)
                    {
                        self.reject_capability(request, &error.code, &error.message, cx);
                        return None;
                    }
                    request.resolved_session_id = target.session_id().map(str::to_owned);
                }
                Err(error) => {
                    self.reject_capability(request, &error.code, &error.message, cx);
                    return None;
                }
            }
        }
        if matches!(
            request.tool.as_str(),
            tool::SFTP_TRANSFER_STATUS | tool::SFTP_TRANSFER_CANCEL
        ) {
            let id = request.arguments["jobId"].as_str().unwrap_or_default();
            match self.mcp.capabilities.file_transfers.authorize(
                id,
                &request.connection_id,
                &request.scope,
                &self.mcp_live_sessions(),
            ) {
                Ok(target) => {
                    if let Some(id) = target.connection_id()
                        && let Err(error) = self.authorize_saved_target(&request, id)
                    {
                        self.reject_capability(request, &error.code, &error.message, cx);
                        return None;
                    }
                    request.resolved_session_id = target.session_id().map(str::to_owned);
                }
                Err(error) => {
                    self.reject_capability(request, &error.code, &error.message, cx);
                    return None;
                }
            }
        }
        // Only an embedded agent has a profile. Authorization for the public MCP
        // host, the native runner and tools outside the profile stays independent.
        let operation = Operation::for_tool(&request.tool);
        let agent_rule = if matches!(request.caller, CapabilityCaller::Mcp)
            && request.permission_mode != nyaterm_core::AiPermissionMode::Observer
        {
            operation.and_then(|op| {
                self.mcp
                    .agent_permissions(&request.generation)
                    .map(|p| p.rule(op))
            })
        } else {
            None
        };
        if let Some(rule) = agent_rule {
            request.permission_mode = rule.permission_mode();
        }
        let agent_mode = agent_rule
            .filter(|_| operation == Some(Operation::Commands))
            .and_then(Rule::command_mode);
        let mut assessment = self.assess_capability_request_risk(&request);
        let sudo_pull = Self::is_sudo_pull(&request);
        if saved_target.is_some()
            && request
                .terminal_plan
                .is_some_and(|plan| !plan.policy.background)
            && let Some(risk) = assessment.as_mut()
        {
            // The same approval covers opening a terminal and running the command.
            risk.level = risk.level.clone().max(RiskLevel::Medium);
        }
        let known_operation = request
            .arguments
            .get("idempotencyKey")
            .and_then(Value::as_str)
            .is_some_and(|key| {
                self.mcp
                    .capabilities
                    .ledger
                    .contains(&request.connection_id, &request.tool, key)
            });
        let policy = if agent_rule == Some(Rule::Deny) {
            // Observer alone still prompts for sensitive reads. An explicit denial
            // in a custom profile must never be overridable by a session grant.
            PolicyDecision::Deny
        } else if matches!(
            request.tool.as_str(),
            tool::TERMINAL_POLL | tool::SFTP_TRANSFER_STATUS
        ) || known_operation
        {
            PolicyDecision::Allow
        } else if let Some(mode) = &agent_mode {
            decide_native_policy(
                mode,
                &RiskLevel::Low,
                definition.access,
                assessment.as_ref(),
            )
        } else {
            match &request.caller {
                CapabilityCaller::Mcp => decide_policy(
                    &request.permission_mode,
                    definition.access,
                    assessment.as_ref(),
                ),
                CapabilityCaller::Native { model_risk, .. } => {
                    if let (Some(risk), Some(model)) = (assessment.as_mut(), model_risk) {
                        risk.level = risk.level.clone().max(model.clone());
                    }
                    let settings = self.ai.run_settings();
                    decide_native_policy(
                        &settings.agent_command_execution_mode,
                        &settings.agent_smart_auto_execute_max_risk,
                        definition.access,
                        assessment.as_ref(),
                    )
                }
            }
        };
        // A handoff grants no session-wide permission, even under an auto profile.
        let handoff = match &request.caller {
            CapabilityCaller::Native { run_id, .. } => self.ai.native_handoff(run_id),
            _ => None,
        };
        if let Some((id, instance)) = handoff
            && self.session.input_instance(id) != Some(*instance)
        {
            self.reject_capability(
                request,
                "target_disconnected",
                "The handoff target changed.",
                cx,
            );
            return None;
        }
        let force_confirmation = matches!(&request.caller, CapabilityCaller::Native {run_id,..} if self.ai.native_requires_confirmation(run_id))
            && matches!(
                definition.access,
                nyaterm_mcp_protocol::CapabilityAccess::Write
                    | nyaterm_mcp_protocol::CapabilityAccess::DestructiveWrite
            );
        let policy = if force_confirmation && matches!(policy, PolicyDecision::Allow) {
            PolicyDecision::RequireApproval
        } else {
            policy
        };
        let repeated_stop = request.tool == tool::TERMINAL_STOP
            && request
                .arguments
                .get("jobId")
                .and_then(Value::as_str)
                .is_some_and(|id| self.mcp.capabilities.terminal_executions.stop_requested(id));
        let policy = if sudo_pull && !known_operation && policy != PolicyDecision::Deny {
            PolicyDecision::RequireApproval
        } else if repeated_stop
            && !force_confirmation
            && matches!(policy, PolicyDecision::RequireApproval)
        {
            PolicyDecision::Allow
        } else {
            policy
        };
        let single_approval =
            force_confirmation || requires_single_approval(definition.access, assessment.as_ref());
        // Session grants are per tool, not per argument. One approval must not
        // authorize a later high-risk command or a forced write in Smart mode.
        let confirm_each = agent_mode.is_some()
            || agent_rule == Some(Rule::Smart)
            || (matches!(request.caller, CapabilityCaller::Native { .. })
                && request.tool == tool::TERMINAL_EXECUTE
                && self.ai.run_settings().agent_command_execution_mode
                    == nyaterm_core::AgentCommandExecutionMode::ConfirmEach);
        self.mcp.capabilities.owners.insert(
            request.connection_id.clone(),
            (request.caller.clone(), request.generation.clone()),
        );
        self.mcp.capabilities.active_requests.insert(
            request.request_id.clone(),
            (request.connection_id.clone(), request.cancellation.clone()),
        );
        if request.approval_decision.as_deref() == Some("allow_session")
            && (single_approval || confirm_each)
        {
            request.approved = false;
        }
        match policy {
            PolicyDecision::Deny => {
                self.record_mcp_audit(
                    &request,
                    assessment.as_ref(),
                    Some("denied_by_policy"),
                    Some(false),
                    true,
                    None,
                    Some("permission denied"),
                    cx,
                );
                self.mcp
                    .capabilities
                    .active_requests
                    .remove(&request.request_id);
                let _ = request.reply.send(Err(rpc_failure(
                    "permission_denied",
                    "The current MCP permission mode denies this capability.",
                )));
                return None;
            }
            PolicyDecision::RequireApproval => {
                let grant_key = mcp_grant_key(&request);
                let session_granted = !single_approval
                    && !confirm_each
                    && grant_key
                        .as_ref()
                        .is_some_and(|key| self.mcp.capabilities.has_session_grant(key));
                if !request.approved && !session_granted {
                    let external_approval = matches!(request.caller, CapabilityCaller::Mcp);
                    let approval = CapabilityApprovalRequest {
                        request_id: request.request_id.clone(),
                        approval_instance_id: uuid::Uuid::new_v4().to_string(),
                        client: request.client.clone(),
                        capability: request.tool.clone(),
                        target: mcp_request_target(&request),
                        parameter_summary: {
                            let summary = mcp_parameter_summary(&request.tool, &request.arguments);
                            let summary = if sudo_pull {
                                format!("{summary} · {}", nyaterm_core::docker_command::SUDO_NOTICE)
                            } else {
                                summary
                            };
                            match request.terminal_plan {
                                Some(plan) if saved_target.is_some() && !plan.policy.background => {
                                    format!("{summary} · inline terminal (reuse or open)")
                                }
                                Some(plan) if plan.policy.background => {
                                    format!("{summary} · SSH exec")
                                }
                                Some(_) => format!("{summary} · inline terminal"),
                                None => summary,
                            }
                        },
                        risk_level: assessment
                            .as_ref()
                            .map(|risk| format!("{:?}", risk.level).to_ascii_lowercase())
                            .unwrap_or_else(|| "sensitive".to_string()),
                        allow_session: !single_approval && !confirm_each,
                        destructive: matches!(
                            definition.access,
                            nyaterm_mcp_protocol::CapabilityAccess::DestructiveWrite
                        ),
                    };
                    if let CapabilityCaller::Native { run_id, .. } = &request.caller {
                        self.ai.set_native_run_status(
                            run_id,
                            nyaterm_core::ai::harness::AgentRunStatus::NeedsApproval,
                        );
                    }
                    self.mcp
                        .capabilities
                        .queue_approval(PendingCapabilityApproval {
                            request,
                            approval,
                            grant_key,
                        });
                    if external_approval {
                        self.schedule_mcp_approval_notification_sync(cx);
                    }
                    self.defer_ai_panel_snapshot_flush(cx);
                    cx.notify();
                    return None;
                }
            }
            PolicyDecision::Allow => {}
        }

        if let CapabilityCaller::Native { run_id, .. } = &request.caller {
            self.ai
                .set_native_run_status(run_id, nyaterm_core::ai::harness::AgentRunStatus::Running);
        }

        let approval_decision = if request.approved {
            request.approval_decision.as_deref()
        } else if !single_approval
            && !confirm_each
            && mcp_grant_key(&request)
                .as_ref()
                .is_some_and(|key| self.mcp.capabilities.has_session_grant(key))
        {
            Some("session_grant")
        } else {
            None
        };
        let approval_decision = approval_decision.map(ToOwned::to_owned);
        Some(AuthorizedRequest {
            request,
            scope,
            assessment,
            approval_decision,
        })
    }

    fn reject_capability(
        &mut self,
        request: CapabilityRequest,
        code: &str,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        self.record_mcp_audit(
            &request,
            None,
            Some("denied_before_execution"),
            Some(false),
            true,
            Some(0),
            Some(code),
            cx,
        );
        self.mcp
            .capabilities
            .active_requests
            .remove(&request.request_id);
        let _ = request.reply.send(Err(rpc_failure(code, message)));
    }
}

pub(in crate::features) fn mcp_request_target(request: &CapabilityRequest) -> Option<String> {
    if let Some(id) = request
        .arguments
        .get("target")
        .and_then(|target| target.get("connectionId"))
        .and_then(Value::as_str)
    {
        return Some(id.to_string());
    }
    request
        .resolved_session_id
        .as_deref()
        .or_else(|| {
            request
                .arguments
                .get("sessionId")
                .or_else(|| request.arguments.get("connectionId"))
                .and_then(Value::as_str)
        })
        .map(ToOwned::to_owned)
}

pub(in crate::features) fn mcp_grant_key(
    request: &CapabilityRequest,
) -> Option<(String, String, String)> {
    mcp_request_target(request).map(|target| {
        let target = format!(
            "{}:{target}",
            if request.arguments.get("target").is_some() {
                "connection"
            } else {
                "session"
            }
        );
        let tool_scope = if matches!(request.caller, CapabilityCaller::Native { .. }) {
            format!(
                "{}:{}",
                request.tool,
                hex::encode(Sha256::digest(request.arguments.to_string().as_bytes()))
            )
        } else {
            request.tool.clone()
        };
        (request.connection_id.clone(), target, tool_scope)
    })
}

fn mcp_parameter_summary(tool_name: &str, arguments: &Value) -> String {
    match tool_name {
        tool::SFTP_DOWNLOAD => format!(
            "download remote file {} -> Host {} (overwrite: {})",
            arguments["remotePath"].as_str().unwrap_or("?"),
            arguments["localPath"].as_str().unwrap_or("?"),
            arguments["overwrite"].as_bool().unwrap_or(false),
        ),
        tool::SFTP_UPLOAD => format!(
            "upload Host file {} -> {} (overwrite: {})",
            arguments["localPath"].as_str().unwrap_or("?"),
            arguments["remotePath"].as_str().unwrap_or("?"),
            arguments["overwrite"].as_bool().unwrap_or(false),
        ),
        tool::SFTP_TRANSFER_STATUS | tool::SFTP_TRANSFER_CANCEL => {
            format!(
                "transfer job {}",
                arguments["jobId"].as_str().unwrap_or("?")
            )
        }
        tool::TERMINAL_EXECUTE | tool::TERMINAL_START => arguments
            .get("command")
            .and_then(Value::as_str)
            .map(|command| truncate_summary(command, 240))
            .unwrap_or_else(|| "terminal command".to_string()),
        tool::SFTP_RENAME => format!(
            "{} -> {}",
            arguments
                .get("oldPath")
                .and_then(Value::as_str)
                .unwrap_or("?"),
            arguments
                .get("newPath")
                .and_then(Value::as_str)
                .unwrap_or("?"),
        ),
        tool::SFTP_WRITE_TEXT => format!(
            "write {} bytes to {}{}",
            arguments
                .get("content")
                .and_then(Value::as_str)
                .map(str::len)
                .unwrap_or(0),
            arguments.get("path").and_then(Value::as_str).unwrap_or("?"),
            if arguments
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                " (force)"
            } else {
                ""
            },
        ),
        _ => arguments
            .get("path")
            .or_else(|| arguments.get("connectionId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| tool_name.to_string()),
    }
}

fn truncate_summary(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let summary = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{summary}…")
    } else {
        summary
    }
}
