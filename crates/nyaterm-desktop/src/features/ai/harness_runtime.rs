use gpui::Context;
use nyaterm_core::ai::AiCommandCard;
use nyaterm_core::ai::harness::{
    AgentPlan, AgentTool, AgentToolCall, AgentToolResult, AgentVerification,
};
use nyaterm_core::capabilities::{AgentApprovalDecision, CapabilityScopeSnapshot};
use nyaterm_i18n::t;
use nyaterm_mcp_protocol::{RpcError, TerminalExecuteArgs};
use serde_json::{Value, json};

use crate::features::NyaTermApp;
use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};

use super::presentation::AiAgentStepKind;

fn terminal_result_failed(value: &Value) -> bool {
    value["exitCode"].as_i64() != Some(0)
        || value["timedOut"] == true
        || value["sourceTruncated"] == true
}

fn terminal_result_detail(value: &Value, is_error: bool) -> String {
    if value["timedOut"] == true || value["code"] == "timeout" {
        return t!("ai.toolTimeout").to_string();
    }
    if is_error {
        return match value["code"].as_str() {
            Some("target_busy") => t!("ai.terminalBusy").to_string(),
            Some("target_recovery_required" | "target_not_ready") => {
                t!("ai.checkPrompt").to_string()
            }
            Some("target_disconnected") => t!("terminal.sessionDisconnected").to_string(),
            _ => value["message"]
                .as_str()
                .map(|s| nyaterm_core::truncate_preview(s, 300))
                .unwrap_or_else(|| t!("ai.unknownResult").to_string()),
        };
    }
    if value["exitCode"].is_null() || value["sourceTruncated"] == true {
        return t!("ai.unknownResult").to_string();
    }
    value["durationMs"]
        .as_u64()
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_default()
}

impl NyaTermApp {
    pub(in crate::features) fn respond_to_native_capability_approval(
        &mut self,
        run_id: &str,
        ai_session_id: &str,
        request_id: &str,
        decision: AgentApprovalDecision,
        cx: &mut Context<Self>,
    ) {
        // A virtualized row can outlive its conversation or tool call. Never
        // let a stale callback approve another run, even after a scope switch.
        if self.ai.chat_session_id() != ai_session_id
            || !self.ai.native_run_is_live(run_id, ai_session_id)
            || !self.ai.native_run_view().is_some_and(|view| {
                view.run_id == run_id
                    && view
                        .call_id
                        .as_ref()
                        .is_some_and(|call_id| request_id == format!("native:{run_id}:{call_id}"))
            })
            || !self
                .mcp
                .capabilities
                .native_approval_requests(run_id, ai_session_id)
                .iter()
                .any(|view| view.approval.request_id == request_id)
        {
            return;
        }
        self.respond_to_mcp_approval(request_id, decision, cx);
    }

    pub(in crate::features) fn cancel_ai_run_for_closed_session(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        // A run can target a different terminal from the one that owns its
        // conversation. Closing either must make its pending buttons inert.
        for request in self
            .mcp
            .capabilities
            .cancel_native_approvals_for_target(session_id)
        {
            let _ = request.reply.send(Err(RpcError {
                code: "target_disconnected".into(),
                message: "The authorization target was closed.".into(),
            }));
        }
        self.cancel_native_runs_for_disconnected_session(session_id, cx);
        self.defer_ai_panel_snapshot_flush(cx);
        let scope = format!("terminal:{session_id}");
        if !self.ai.chat_or_agent_is_running_in_scope(&scope)
            && self.ai.native_owner_in_scope(&scope).is_none()
        {
            return;
        }
        let visible = self.ai.active_scope_key().to_string();
        self.ai.switch_scope(&scope);
        self.cancel_ai_chat(cx);
        self.ai.switch_scope(&visible);
    }

    pub(in crate::features) fn cancel_native_runs_for_disconnected_session(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        // A target can belong to a background conversation on another terminal.
        // Revoke its run before any queued model/tool completion is dispatched.
        let scopes = self.ai.native_run_scopes_for_session(session_id);
        let visible = self.ai.active_scope_key().to_string();
        for scope in scopes {
            self.ai.switch_scope(&scope);
            self.cancel_ai_chat(cx);
        }
        self.ai.switch_scope(&visible);
    }

    fn persist_native_chat_projection(&mut self, cx: &mut Context<Self>) {
        if !self.ai.run_settings().record_history {
            return;
        }
        let Some(message) = self
            .ai
            .chat_messages()
            .last()
            .map(|message| (**message).clone())
        else {
            return;
        };
        let store = self.store_blocking_client();
        let lock = self.ai.history_audit_write_lock();
        let task = self
            .blocking_jobs
            .submit_task("native-agent-history", move |_| {
                let _guard = lock
                    .lock()
                    .map_err(|_| "AI history lock poisoned".to_string())?;
                store
                    .request_fn(nyaterm_store::StoreDomain::Ai, move |database| {
                        database.append_ai_message(message)
                    })
                    .map_err(|_| "Cannot save Agent history".to_string())
            });
        cx.spawn(async move |_this, _cx| {
            let _ = crate::features::runtime_jobs::await_blocking_result(task).await;
        })
        .detach();
    }

    pub(in crate::features) fn dispatch_native_agent_decision(
        &mut self,
        decision: nyaterm_core::ai::harness::AgentDecision,
        cx: &mut Context<Self>,
    ) {
        match decision {
            nyaterm_core::ai::harness::AgentDecision::Tools(batch) => {
                if let Err(error) = self.ai.queue_native_batch(batch) {
                    let owner = self.ai.native_owner();
                    self.ai.cancel_chat_and_agent();
                    self.ai.set_native_message(error);
                    if let Some(owner) = owner {
                        self.clear_capability_owner(&owner, cx);
                    }
                } else {
                    self.start_native_agent_continuation(cx);
                }
            }
            nyaterm_core::ai::harness::AgentDecision::FinalText(answer) => {
                let answer = format!("{answer}\n\n[{}]", t!("ai.harness.unverified"));
                match self.ai.finish_native_text(answer) {
                    Ok(()) => self.record_native_control_audit("text_answer", true, cx),
                    Err(error) => self.ai.set_native_message(error),
                }
                if let Some(owner) = self.ai.ended_native_owner() {
                    self.clear_capability_owner(&owner, cx);
                }
                self.persist_native_chat_projection(cx);
            }
        }
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn dispatch_native_agent_call(
        &mut self,
        call: AgentToolCall,
        cx: &mut Context<Self>,
    ) {
        let (run_id, scope, cancellation) = match self.ai.begin_native_call(call.clone()) {
            Ok(context) => context,
            Err(error) => {
                if self.ai.reject_native_over_limit(call.clone()) {
                    self.start_native_agent_continuation(cx);
                    return;
                }
                let owner = self.ai.native_owner();
                self.ai.cancel_chat_and_agent();
                self.ai.set_native_message(error);
                if let Some(owner) = owner {
                    self.clear_capability_owner(&owner, cx);
                }
                return;
            }
        };
        let index = self.ai.last_agent_step_index();
        self.upsert_ai_agent_step(
            index,
            crate::features::runtime_jobs::AiAgentStepStatus::Running,
            AiAgentStepKind::ToolProgress,
            call.tool.name(),
            &call.thought,
        );
        self.ai.link_native_step();
        // Tool identity belongs to the card; the message carries only model narration.
        self.ai.set_native_message(call.thought.clone());
        match call.tool {
            AgentTool::LoadSkill => {
                let name = call.arguments["name"].as_str().unwrap_or_default();
                let result = self.ai.load_native_skill(name).map(|title| {
                    self.ai
                        .set_native_message(format!("{} · {title} (/{name})", t!("skills.used")));
                    json!({"loaded":name})
                });
                self.complete_native_control(&run_id, &call.id, result, cx);
            }
            AgentTool::UpdatePlan => {
                let result = serde_json::from_value::<AgentPlan>(call.arguments.clone())
                    .map_err(|_| "Invalid plan".to_string())
                    .and_then(|plan| self.ai.update_native_plan(plan));
                self.complete_native_control(
                    &run_id,
                    &call.id,
                    result.map(|()| json!({"updated":true})),
                    cx,
                );
            }
            AgentTool::RequestUserInput => {
                let questions = serde_json::from_value(call.arguments["questions"].clone())
                    .expect("validated questions");
                if let Err(error) = self.ai.wait_native_user(questions) {
                    self.complete_native_control(&run_id, &call.id, Err(error), cx);
                } else {
                    let view = self.ai.native_run_view().expect("waiting run");
                    self.ai.set_native_message(format!(
                        "{}\n{}",
                        t!("ai.harness.waitingForUser"),
                        view.questions
                            .iter()
                            .map(|question| question.question.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    ));
                    self.persist_native_chat_projection(cx);
                    self.upsert_ai_agent_step(
                        index,
                        crate::features::runtime_jobs::AiAgentStepStatus::Tool,
                        AiAgentStepKind::ToolProgress,
                        "Waiting for user",
                        &call.thought,
                    );
                }
            }
            AgentTool::FinalAnswer => {
                let verification: AgentVerification =
                    serde_json::from_value(call.arguments["verification"].clone())
                        .expect("validated verification");
                let label = match verification.status {
                    nyaterm_core::ai::harness::AgentVerificationStatus::Verified => {
                        t!("ai.harness.verified")
                    }
                    nyaterm_core::ai::harness::AgentVerificationStatus::Unverified => {
                        t!("ai.harness.unverified")
                    }
                    nyaterm_core::ai::harness::AgentVerificationStatus::Blocked => {
                        t!("ai.harness.blocked")
                    }
                };
                let answer = format!(
                    "{}\n\n[{}] {}",
                    call.arguments["answer"].as_str().expect("validated answer"),
                    label,
                    verification.summary
                );
                match self.ai.finish_native_run(verification, answer.clone()) {
                    Ok(()) => {
                        self.record_native_control_audit("final_answer", true, cx);
                        self.upsert_ai_agent_step(
                            index,
                            crate::features::runtime_jobs::AiAgentStepStatus::Completed,
                            AiAgentStepKind::FinalAnswer,
                            "Final Answer",
                            answer,
                        );
                        self.clear_capability_owner(&format!("native:{run_id}"), cx);
                        self.persist_native_chat_projection(cx);
                    }
                    Err(error) => self.complete_native_control(&run_id, &call.id, Err(error), cx),
                }
            }
            _ => {
                let (reply, result) = tokio::sync::oneshot::channel();
                let ai_session_id = self.ai.chat_session_id().to_string();
                let tool_kind = call.tool;
                let call_id = call.id.clone();
                let callback_run = run_id.clone();
                let callback_session = ai_session_id.clone();
                cx.spawn(async move |this, cx| {
                    let result = result.await.unwrap_or_else(|_| {
                        Err(RpcError {
                            code: "host_unavailable".into(),
                            message: "Capability request was closed.".into(),
                        })
                    });
                    let _ = this.update(cx, |this, cx| {
                        let Some(scope) = this.ai.scope_for_ai_session(&callback_session) else {
                            return;
                        };
                        let visible = this.ai.active_scope_key().to_string();
                        this.ai.switch_scope(&scope);
                        let (value, is_error) = match result {
                            Ok(value) => (value, false),
                            Err(error) => {
                                (json!({"code":error.code,"message":error.message}), true)
                            }
                        };
                        let failed_execution = tool_kind == AgentTool::TerminalExecute
                            && terminal_result_failed(&value);
                        let stop_run = matches!(
                            value["code"].as_str(),
                            Some("target_disconnected" | "cancelled")
                        );
                        if this.ai.complete_native_call(
                            &callback_run,
                            AgentToolResult {
                                call_id,
                                value: value.clone(),
                                is_error,
                            },
                        ) {
                            this.upsert_ai_agent_step(
                                this.ai.last_agent_step_index(),
                                if value["code"] == "cancelled" {
                                    crate::features::runtime_jobs::AiAgentStepStatus::Cancelled
                                } else if is_error || failed_execution {
                                    crate::features::runtime_jobs::AiAgentStepStatus::Failed
                                } else {
                                    crate::features::runtime_jobs::AiAgentStepStatus::Completed
                                },
                                if tool_kind == AgentTool::TerminalExecute {
                                    AiAgentStepKind::Command
                                } else {
                                    AiAgentStepKind::ToolProgress
                                },
                                tool_kind.name(),
                                if tool_kind == AgentTool::TerminalExecute {
                                    terminal_result_detail(&value, is_error)
                                } else {
                                    nyaterm_core::truncate_preview(&value.to_string(), 500)
                                },
                            );
                            this.ai.record_native_tool_output(&value);
                            if stop_run {
                                this.ai.cancel_chat_and_agent();
                                this.clear_capability_owner(&format!("native:{callback_run}"), cx);
                            } else {
                                this.start_native_agent_continuation(cx);
                            }
                            this.persist_native_chat_projection(cx);
                        }
                        this.ai.switch_scope(&visible);
                        this.defer_ai_panel_snapshot_flush(cx);
                    });
                })
                .detach();
                self.dispatch_capability_request(
                    CapabilityRequest {
                        terminal_plan: None,
                        extended_results: true,
                        resolved_session_id: None,
                        connection_id: format!("native:{run_id}"),
                        request_id: format!("native:{run_id}:{}", call.id),
                        generation: String::new(),
                        client: "NyaTerm Native Agent".into(),
                        permission_mode: nyaterm_core::AiPermissionMode::Confirm,
                        scope,
                        tool: call.tool.name().into(),
                        arguments: call.arguments,
                        cancellation,
                        approved: false,
                        approval_decision: None,
                        caller: CapabilityCaller::Native {
                            run_id,
                            ai_session_id,
                            model_risk: call.model_risk,
                        },
                        reply,
                    },
                    cx,
                );
            }
        }
        self.defer_ai_panel_snapshot_flush(cx);
    }

    fn complete_native_control(
        &mut self,
        run_id: &str,
        call_id: &str,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let (value, is_error) = match result {
            Ok(value) => (value, false),
            Err(error) => (json!({"code":"invalid_argument","message":error}), true),
        };
        let pending_call = self.ai.native_pending_call();
        if let Some(call) = &pending_call {
            self.record_native_control_audit(call.tool.name(), !is_error, cx);
        }
        if self.ai.complete_native_call(
            run_id,
            AgentToolResult {
                call_id: call_id.into(),
                value,
                is_error,
            },
        ) {
            let loaded = pending_call
                .as_ref()
                .filter(|c| !is_error && c.tool == AgentTool::LoadSkill)
                .and_then(|c| c.arguments["name"].as_str());
            let title = if let Some(name) = loaded {
                format!("{} · /{name}", t!("skills.used"))
            } else {
                pending_call
                    .as_ref()
                    .map(|call| call.tool.name())
                    .unwrap_or("Tool result")
                    .to_owned()
            };
            self.upsert_ai_agent_step(
                self.ai.last_agent_step_index(),
                if is_error {
                    crate::features::runtime_jobs::AiAgentStepStatus::Failed
                } else {
                    crate::features::runtime_jobs::AiAgentStepStatus::Completed
                },
                AiAgentStepKind::ToolProgress,
                &title,
                if is_error {
                    "Control tool rejected"
                } else {
                    loaded.unwrap_or("Control tool completed")
                },
            );
            self.persist_native_chat_projection(cx);
            self.start_native_agent_continuation(cx);
        }
    }

    pub(in crate::features) fn resume_native_agent(
        &mut self,
        run_id: &str,
        action: nyaterm_core::ai::harness::ResumeAction,
        instruction: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked()
            || (instruction.is_some() && !self.ai.attachment_drafts().is_empty())
            || !self.ai.resume_native(run_id, action, instruction)
        {
            return;
        }
        if instruction.is_some() {
            self.persist_native_chat_projection(cx);
            self.set_ai_prompt_draft("", cx);
        }
        self.start_native_agent_continuation(cx);
    }

    pub(in crate::features) fn start_native_agent_continuation(&mut self, cx: &mut Context<Self>) {
        if self.ai.native_paused() {
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        }
        if let Some(call) = self.ai.next_native_call() {
            self.dispatch_native_agent_call(call, cx);
            return;
        }
        // An invalid model decision may itself have consumed the last step.
        if self.ai.native_paused() {
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        }
        let Some((launch, request)) = self.ai.begin_native_continuation() else {
            return;
        };
        let agent_history = self.ai.native_initial_history();
        self.launch_native_chat(request, launch, agent_history, false, cx);
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn submit_native_agent_answers(
        &mut self,
        run_id: &str,
        call_id: &str,
        answers: &[(String, String)],
        cx: &mut Context<Self>,
    ) {
        let Some(answers) = self.ai.native_answers(run_id, call_id, answers) else {
            return;
        };
        self.record_native_control_audit("request_user_input", true, cx);
        if self.ai.complete_native_call(
            run_id,
            AgentToolResult {
                call_id: call_id.into(),
                value: answers,
                is_error: false,
            },
        ) {
            self.upsert_ai_agent_step(
                self.ai.last_agent_step_index(),
                crate::features::runtime_jobs::AiAgentStepStatus::Completed,
                AiAgentStepKind::ToolProgress,
                t!("ai.harness.submitAnswers"),
                String::new(),
            );
            self.start_native_agent_continuation(cx);
            self.defer_ai_panel_snapshot_flush(cx);
        }
    }

    pub(in crate::features) fn dispatch_native_terminal_execute(
        &mut self,
        request: CapabilityRequest,
        scope: &CapabilityScopeSnapshot,
        cx: &mut Context<Self>,
    ) {
        let args: TerminalExecuteArgs = serde_json::from_value(request.arguments.clone())
            .expect("validated terminal arguments");
        let session_id = scope
            .resolve_session(args.session_id.as_deref())
            .expect("validated scope");
        let call = self.ai.native_pending_call().expect("live native call");
        let local_risk = self
            .assess_capability_request_risk(&request)
            .expect("validated terminal command risk")
            .level;
        let risk = call
            .model_risk
            .unwrap_or(local_risk.clone())
            .max(local_risk);
        let card = AiCommandCard {
            id: call.id,
            title: "Agent Command".into(),
            command: args.command,
            explanation: call.thought,
            risk_level: Some(risk),
            risk_reason: None,
            expected_effect: "Run the next Agent tool".into(),
            rollback: None,
            category: Some("AI Agent".into()),
            references: Vec::new(),
            target_terminal_session_id: Some(session_id.clone()),
            target: self
                .ai_terminal_targets_for_sessions(std::slice::from_ref(&session_id))
                .into_iter()
                .next(),
        };
        self.ai.present_native_command(card.clone());
        self.dispatch_shared_terminal_execute(request, session_id, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{terminal_result_detail, terminal_result_failed};
    use serde_json::json;

    #[test]
    fn terminal_success_requires_a_confirmed_zero_exit() {
        assert!(!terminal_result_failed(&json!({"exitCode": 0})));
        for value in [
            json!({"exitCode": 1}),
            json!({"exitCode": null}),
            json!({"exitCode": 0, "timedOut": true}),
            json!({"exitCode": 0, "sourceTruncated": true}),
        ] {
            assert!(terminal_result_failed(&value));
        }
        assert_eq!(
            terminal_result_detail(&json!({"exitCode": 0, "durationMs": 42}), false),
            "42 ms"
        );
    }
}
