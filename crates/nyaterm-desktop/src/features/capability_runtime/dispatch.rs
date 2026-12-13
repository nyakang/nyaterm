use super::audit::McpAuditContext;
use super::authorization::AuthorizedRequest;
use super::rpc::respond;
use super::{CapabilityCaller, CapabilityRequest};
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use gpui::Context;
use nyaterm_core::ai::sanitize_ai_diagnostic;
use nyaterm_core::capabilities::CapabilityScopeSnapshot;
use nyaterm_mcp_protocol::{OutputReadArgs, SessionArgs, TerminalRecentOutputArgs, tool};
use serde_json::Value;
use std::time::Instant;

impl NyaTermApp {
    pub(in crate::features) fn dispatch_capability_request(
        &mut self,
        request: CapabilityRequest,
        cx: &mut Context<Self>,
    ) {
        let Some(AuthorizedRequest {
            mut request,
            scope,
            assessment,
            approval_decision,
        }) = self.authorize_capability_request(request, cx)
        else {
            return;
        };
        let audit_context = McpAuditContext {
            source: match request.caller {
                CapabilityCaller::Mcp => "mcp",
                CapabilityCaller::Native { .. } => "native",
            }
            .into(),
            connection_id: self.mcp_audit_connection_target(&request),
            client: sanitize_ai_diagnostic(&request.client, 128),
            capability: request.tool.clone(),
            session_id: request.resolved_session_id.clone().or_else(|| {
                request
                    .arguments
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            permission_mode: request.permission_mode.clone(),
            risk_level: assessment.as_ref().map(|risk| risk.level.clone()),
            approval_decision,
            started_at: Instant::now(),
            inserted_to_terminal: false,
        };
        let (audit_reply, audit_result) = tokio::sync::oneshot::channel();
        let original_reply = std::mem::replace(&mut request.reply, audit_reply);
        let owner = request.connection_id.clone();
        let request_id = request.request_id.clone();
        let output_tool = request.tool.clone();
        let cancellation = request.cancellation.clone();
        let generation = request.generation.clone();
        let caller = request.caller.clone();
        cx.spawn(async move |this, cx| {
            let result = audit_result.await.unwrap_or_else(|_| {
                Err(rpc_failure(
                    "host_unavailable",
                    "Capability request was closed.",
                ))
            });
            let result = this
                .update(cx, |this, cx| {
                    this.mcp.capabilities.active_requests.remove(&request_id);
                    let valid_caller = match &caller {
                        CapabilityCaller::Mcp => this.mcp.generation_matches(&generation),
                        CapabilityCaller::Native {
                            run_id,
                            ai_session_id,
                            ..
                        } => this.ai.native_run_is_live(run_id, ai_session_id),
                    };
                    let successful = result.as_ref().is_ok_and(|value| {
                        output_tool != tool::TERMINAL_EXECUTE
                            || (value["exitCode"] == 0
                                && value["timedOut"] == false
                                && value["sourceTruncated"] == false)
                    });
                    let mut audit_context = audit_context;
                    if audit_context.session_id.is_none() && output_tool == tool::TERMINAL_START {
                        audit_context.session_id = result
                            .as_ref()
                            .ok()
                            .and_then(|value| value["sessionId"].as_str())
                            .map(str::to_owned);
                    }
                    let result = if cancellation.is_cancelled() || !valid_caller {
                        Err(rpc_failure(
                            "cancelled",
                            "Capability caller is no longer active.",
                        ))
                    } else {
                        result.and_then(|value| {
                            this.mcp
                                .capabilities
                                .protect_output(&owner, &output_tool, value)
                        })
                    };
                    audit_context.inserted_to_terminal = this
                        .mcp
                        .capabilities
                        .terminal_executions
                        .take_inserted(&request_id);
                    this.record_mcp_audit_result(
                        audit_context,
                        successful && result.is_ok(),
                        result.as_ref().err().map(|error| error.code.as_str()),
                        cx,
                    );
                    result
                })
                .unwrap_or_else(|_| {
                    Err(rpc_failure(
                        "host_unavailable",
                        "Capability host was closed.",
                    ))
                });
            let _ = original_reply.send(result);
        })
        .detach();

        match request.tool.as_str() {
            tool::OUTPUT_READ => {
                let args = serde_json::from_value::<OutputReadArgs>(request.arguments)
                    .expect("validated output arguments");
                let result = self
                    .mcp
                    .capabilities
                    .read_output(&request.connection_id, args);
                respond(request.reply, result);
            }
            tool::GET_ENVIRONMENT => {
                respond(
                    request.reply,
                    self.mcp_environment(&scope, &request.connection_id, request.extended_results),
                );
            }
            tool::CONNECTION_LIST => {
                respond(request.reply, self.mcp_connection_list());
            }
            tool::SESSION_GET => {
                let args = serde_json::from_value::<SessionArgs>(request.arguments)
                    .expect("sidecar validated session arguments");
                respond(
                    request.reply,
                    self.mcp_session_get(
                        &scope,
                        &args.session_id,
                        &request.connection_id,
                        request.extended_results,
                    ),
                );
            }
            tool::TERMINAL_RECENT_OUTPUT => {
                let args = serde_json::from_value::<TerminalRecentOutputArgs>(request.arguments)
                    .expect("sidecar validated terminal output arguments");
                respond(
                    request.reply,
                    self.mcp_recent_output(&scope, &args.session_id, args.lines.unwrap_or(100)),
                );
            }
            tool::SFTP_HOME
            | tool::SFTP_LIST
            | tool::SFTP_STAT
            | tool::SFTP_READ_TEXT
            | tool::SFTP_READ_IMAGE => {
                self.dispatch_mcp_sftp_read(request, &scope, cx);
            }
            tool::SFTP_UPLOAD | tool::SFTP_DOWNLOAD => self.dispatch_mcp_transfer(request, cx),
            tool::SFTP_TRANSFER_STATUS | tool::SFTP_TRANSFER_CANCEL => {
                self.dispatch_mcp_transfer_control(request)
            }
            tool::SFTP_WRITE_TEXT
            | tool::SFTP_MKDIR
            | tool::SFTP_RENAME
            | tool::SFTP_DELETE
            | tool::SFTP_CHMOD => {
                self.dispatch_mcp_sftp_mutation(request, &scope, cx);
            }
            tool::TERMINAL_EXECUTE => {
                if matches!(request.caller, CapabilityCaller::Native { .. }) {
                    let CapabilityCaller::Native { ai_session_id, .. } = &request.caller else {
                        unreachable!()
                    };
                    let visible_scope = self.ai.active_scope_key().to_string();
                    if let Some(owner_scope) = self.ai.scope_for_ai_session(ai_session_id) {
                        self.ai.switch_scope(&owner_scope);
                        self.dispatch_native_terminal_execute(request, &scope, cx);
                        self.ai.switch_scope(&visible_scope);
                    } else {
                        respond(
                            request.reply,
                            Err(rpc_failure("cancelled", "Native conversation ended.")),
                        );
                    }
                } else {
                    self.dispatch_mcp_terminal_execute(request, &scope, cx);
                }
            }
            tool::TERMINAL_START => self.dispatch_terminal_start(request, cx),
            tool::TERMINAL_POLL => self.dispatch_terminal_poll(request),
            tool::TERMINAL_STOP => self.dispatch_terminal_stop(request, cx),
            tool::SESSION_OPEN => {
                self.dispatch_mcp_session_open(request, cx);
            }
            _ => {
                let _ = request.reply.send(Err(rpc_failure(
                    "invalid_argument",
                    "The requested MCP capability is not implemented.",
                )));
            }
        }
    }

    pub(super) fn dispatch_mcp_terminal_execute(
        &mut self,
        request: CapabilityRequest,
        scope: &CapabilityScopeSnapshot,
        cx: &mut Context<Self>,
    ) {
        let requested = request.arguments.get("sessionId").and_then(Value::as_str);
        let session_id = match scope.resolve_session(requested) {
            Ok(id) => id,
            Err(error) => {
                let _ = request
                    .reply
                    .send(Err(rpc_failure("scope_denied", &error.to_string())));
                return;
            }
        };
        self.dispatch_shared_terminal_execute(request, session_id, cx);
    }
}
