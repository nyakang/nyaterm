use super::{CapabilityCaller, CapabilityRequest};
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use crate::features::runtime_jobs::await_blocking_result;
use crate::features::terminal::ai_execution::{
    AutomatedCommand, CommandDisplay, TerminalExecutionEvent, TerminalExecutionStatus,
};
use crate::models::SessionLaunchConfig;
use crate::models::recording::ExecutionRecordingEvent;
use gpui::Context;
use nyaterm_core::McpTerminalDisplayMode;
use nyaterm_core::agent_capture::build_agent_capture_command;
use nyaterm_core::agent_capture::local::LocalCommandShell;
use nyaterm_core::completion::types::ShellDialect;
use nyaterm_core::models::connection::AiExecutionProfile;
use nyaterm_core::network_cli_prompt::{
    looks_like_network_cli_prompt, looks_like_posix_readline_prompt, posix_shell_prompt_is_ready,
};
use nyaterm_core::raw_cli_capture::{RawCliCapture, RawCliEnd};
use nyaterm_core::sql_cli_prompt::looks_like_sql_prompt;
use nyaterm_mcp_protocol::{RpcError, TerminalBackend, TerminalExecuteArgs, TerminalExecuteResult};
use nyaterm_terminal::agent_capture::{
    AgentCaptureProcessResult, AgentOutputCaptureProcessor, RetiredCaptureFilter,
};
use nyaterm_transport::ssh_execution::run_local_shell_command;
use nyaterm_transport::{SessionKind, SshSessionConfig};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

enum BackgroundTerminalTarget {
    Ssh(Box<SshSessionConfig>),
    Local {
        program: std::sync::Arc<str>,
        working_dir: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) struct TerminalExecutionPolicy {
    pub background: bool,
    pub max_lines: u16,
}

#[derive(Clone, Copy)]
pub(in crate::features) struct McpTerminalExecutionPlan {
    pub backend: TerminalBackend,
    pub policy: TerminalExecutionPolicy,
}

fn external_mcp_terminal_policy(
    integrated: Option<TerminalExecutionPolicy>,
    display_mode: McpTerminalDisplayMode,
    terminal_output_lines: u16,
) -> TerminalExecutionPolicy {
    integrated.unwrap_or(TerminalExecutionPolicy {
        background: false,
        max_lines: match display_mode {
            McpTerminalDisplayMode::Inline => terminal_output_lines,
            McpTerminalDisplayMode::Silent => 0,
        },
    })
}

pub(in crate::features) struct TerminalExecutionRequest {
    pub mcp_owned: bool,
    pub async_job: bool,
    pub return_job: bool,
    pub operation_id: Option<String>,
    pub id: String,
    pub owner: String,
    pub source: String,
    pub session_id: String,
    pub command: String,
    pub timeout: Option<Duration>,
    pub cancellation: CancellationToken,
    pub policy: TerminalExecutionPolicy,
    pub track_insertion: bool,
    pub reply: oneshot::Sender<Result<Value, RpcError>>,
}

struct TerminalExecutionTask {
    request: TerminalExecutionRequest,
    step_index: u64,
    started: Instant,
    capture: Option<AgentOutputCaptureProcessor>,
    raw_capture: Option<RawCliCapture>,
    capture_started: bool,
    observe_posix_prompt: bool,
    capture_marker_id: String,
    worker_cancellation: CancellationToken,
}

const POST_POSIX_PROMPT_WAIT: Duration = Duration::from_secs(1);

struct PendingPosixExecution {
    request: TerminalExecutionRequest,
    deadline: Instant,
}

struct TerminalExecutionWaiter {
    cancellation: CancellationToken,
    reply: oneshot::Sender<Result<Value, RpcError>>,
}
struct TerminalExecutionCompletion {
    event: Option<TerminalExecutionEvent>,
    reply: oneshot::Sender<Result<Value, RpcError>>,
    result: Result<Value, RpcError>,
    recording_tail: String,
    recording_boundary: bool,
    operation_id: Option<String>,
}

struct TerminalRecoveryGuard {
    marker_id: String,
    owner: String,
    mcp_owned: bool,
}

/// Owns every automatic terminal execution, independently of the visible AI scope.
#[derive(Default)]
pub(in crate::features) struct TerminalExecutionState {
    tasks: HashMap<String, TerminalExecutionTask>,
    next_steps: HashMap<String, u64>,
    inserted_requests: HashSet<String>,
    // Consume the prompt following an END marker, even after its reply was sent.
    draining: HashMap<String, (AgentOutputCaptureProcessor, Instant, bool)>,
    retired: HashMap<String, Vec<RetiredCaptureFilter>>,
    recovery: HashMap<String, TerminalRecoveryGuard>,
    // Runtime-only confirmation of the foreground shell in one session.
    confirmed_posix_shells: HashSet<String>,
    // A private post-marker prompt was hidden by the capture filter.
    posix_shells_after_marker: HashSet<String>,
    jobs: HashMap<String, jobs::TerminalJob>,
    pending_inline_starts: HashMap<String, connection_inline::PendingInlineStart>,
    waiters: HashMap<String, Vec<TerminalExecutionWaiter>>,
    pending_posix_executions: HashMap<String, PendingPosixExecution>,
    clock_armed: bool,
    background_closed: bool,
}

impl TerminalExecutionState {
    pub fn busy(&self, session_id: &str) -> bool {
        self.tasks.contains_key(session_id) || self.recovery.contains_key(session_id)
    }

    pub fn revoke_posix_shell_confirmation(&mut self, session_id: &str) {
        self.confirmed_posix_shells.remove(session_id);
        self.invalidate_posix_marker_prompt(session_id);
        if let Some((capture, _, _)) = self.draining.get_mut(session_id) {
            // Manual takeover ends prompt suppression. Preserve only an unfinished
            // control string; subsequent shell integration is ordinary session I/O.
            capture.finish_post_capture_observation();
        }
    }

    pub fn invalidate_posix_marker_prompt(&mut self, session_id: &str) {
        self.posix_shells_after_marker.remove(session_id);
        if let Some((_, _, observe)) = self.draining.get_mut(session_id) {
            *observe = false;
        }
        if let Some(task) = self.tasks.get_mut(session_id) {
            task.observe_posix_prompt = false;
        }
    }

    pub fn recovery_required(&self, session_id: &str) -> bool {
        self.recovery.contains_key(session_id)
    }

    pub fn confirm_recovered(&mut self, session_id: &str) -> bool {
        self.recovery.remove(session_id).is_some()
    }

    pub fn capturing(&self, session_id: &str) -> bool {
        self.tasks
            .get(session_id)
            .is_some_and(|task| task.capture.is_some() || task.raw_capture.is_some())
            || self.draining.contains_key(session_id)
    }

    pub fn intercepting(&self, session_id: &str) -> bool {
        self.capturing(session_id) || self.retired.contains_key(session_id)
    }

    pub fn begin_capture(&mut self, session_id: &str, id: &str) -> Option<TerminalExecutionEvent> {
        let task = self.tasks.get_mut(session_id)?;
        if task.capture_marker_id != id
            || task.capture_started
            || (task.capture.is_none() && task.raw_capture.is_none())
        {
            return None;
        }
        task.capture_started = true;
        if let Some((previous, _, _)) = self.draining.remove(session_id)
            && let Some(capture) = task.capture.as_mut()
        {
            capture.continue_control_sequences_from(previous);
        }
        Some(TerminalExecutionEvent::Started {
            id: id.into(),
            session_id: session_id.into(),
            source: task.request.source.clone(),
            command: task.request.command.clone(),
            step_index: task.step_index,
            max_lines: task.request.policy.max_lines,
        })
    }

    pub fn process_output(
        &mut self,
        session_id: &str,
        shell_dialect: Option<ShellDialect>,
        text: &str,
    ) -> AgentCaptureProcessResult {
        let mut text = text.to_string();
        let mut late_ends = Vec::new();
        let mut late_output = Vec::new();
        if let Some(filters) = self.retired.get_mut(session_id) {
            filters.retain_mut(|filter| {
                if !self
                    .recovery
                    .get(session_id)
                    .is_some_and(|guard| guard.marker_id == filter.marker_id())
                    || !self
                        .jobs
                        .get(filter.marker_id())
                        .is_some_and(|job| !job.manual_takeover)
                {
                    filter.disable_observation();
                }
                let (visible, finished) = filter.process(&text);
                text = visible;
                let observed = filter.take_observed_output();
                if self
                    .recovery
                    .get(session_id)
                    .is_some_and(|guard| guard.marker_id == filter.marker_id())
                    && self
                        .jobs
                        .get(filter.marker_id())
                        .is_some_and(|job| !job.manual_takeover)
                {
                    late_output.push((filter.marker_id().to_owned(), observed));
                }
                if let Some((id, _)) = filter.completed_marker()
                    && self
                        .recovery
                        .get(session_id)
                        .is_some_and(|guard| guard.marker_id == id)
                {
                    self.recovery.remove(session_id);
                    late_ends.push((id.to_string(), filter.completed_marker().unwrap().1));
                }
                !finished
            });
            if filters.is_empty() {
                self.retired.remove(session_id);
            }
        }
        for (id, output) in late_output {
            self.append_job_output(&id, &output);
        }
        for (id, code) in late_ends {
            self.observe_late_job_end(&id, code);
        }
        if let Some(raw) = self
            .tasks
            .get_mut(session_id)
            .filter(|task| task.capture_started)
            .and_then(|task| task.raw_capture.as_mut())
        {
            raw.feed(&text, Instant::now());
            return AgentCaptureProcessResult {
                visible_text: text,
                recording_text: String::new(),
                completed: Vec::new(),
            };
        }
        let capture_id = self
            .tasks
            .get(session_id)
            .map(|task| task.capture_marker_id.clone());
        if let Some(capture) = self
            .tasks
            .get_mut(session_id)
            .filter(|task| task.capture_started)
            .and_then(|task| task.capture.as_mut())
        {
            let result = capture.process(&text);
            let started = capture.marker_started(capture_id.as_deref().unwrap());
            let id = capture_id.unwrap();
            if started && let Some(job) = self.jobs.get_mut(&id) {
                job.process_state = nyaterm_mcp_protocol::TerminalProcessState::Active;
                if job.stop_started.is_none() {
                    job.status = nyaterm_mcp_protocol::TerminalJobStatus::Running;
                }
            }
            let prompt_ready = !result.completed.is_empty()
                && Self::finish_posix_prompt_observation(capture, shell_dialect);
            self.append_job_output(&id, &result.recording_text);
            if self.tasks[session_id].observe_posix_prompt && prompt_ready {
                self.posix_shells_after_marker.insert(session_id.to_owned());
            }
            return result;
        }
        if let Some((capture, _, observe_posix_prompt)) = self.draining.get_mut(session_id) {
            let result = capture.process(&text);
            if *observe_posix_prompt
                && Self::finish_posix_prompt_observation(capture, shell_dialect)
            {
                self.posix_shells_after_marker.insert(session_id.to_owned());
            }
            if !capture.has_active() {
                self.draining.remove(session_id);
            }
            return result;
        }
        AgentCaptureProcessResult {
            visible_text: text,
            recording_text: String::new(),
            completed: Vec::new(),
        }
    }

    fn finish_posix_prompt_observation(
        capture: &mut AgentOutputCaptureProcessor,
        shell_dialect: Option<ShellDialect>,
    ) -> bool {
        let ready = !capture.has_pending_control()
            && posix_shell_prompt_is_ready(
                shell_dialect,
                capture.post_capture_input_boundary(),
                looks_like_posix_readline_prompt(capture.post_capture_text()),
            );
        if ready {
            capture.finish_post_capture_observation();
        }
        ready
    }

    fn insert(
        &mut self,
        request: TerminalExecutionRequest,
        capture: Option<AgentOutputCaptureProcessor>,
    ) -> Result<TerminalExecutionEvent, Box<TerminalExecutionRequest>> {
        if self.busy(&request.session_id) {
            return Err(Box::new(request));
        }
        self.jobs.insert(
            request.id.clone(),
            jobs::TerminalJob::from_request(&request),
        );
        let step = self.next_steps.entry(request.owner.clone()).or_default();
        let step_index = *step;
        *step = step.saturating_add(1);
        let event = TerminalExecutionEvent::Started {
            id: request.id.clone(),
            session_id: request.session_id.clone(),
            source: request.source.clone(),
            command: request.command.clone(),
            step_index,
            max_lines: request.policy.max_lines,
        };
        self.tasks.insert(
            request.session_id.clone(),
            TerminalExecutionTask {
                worker_cancellation: request.cancellation.child_token(),
                capture_marker_id: request.id.clone(),
                request,
                step_index,
                started: Instant::now(),
                capture,
                raw_capture: None,
                capture_started: false,
                observe_posix_prompt: false,
            },
        );
        Ok(event)
    }

    pub fn execution_id_for_capture(&self, session_id: &str, marker_id: &str) -> Option<String> {
        self.tasks
            .get(session_id)
            .filter(|task| task.capture_marker_id == marker_id)
            .map(|task| task.capture_marker_id.clone())
    }

    pub fn take_inserted(&mut self, id: &str) -> bool {
        self.inserted_requests.remove(id)
    }

    fn finish(
        &mut self,
        session_id: &str,
        id: &str,
        mut result: Result<TerminalExecuteResult, RpcError>,
        mut status: TerminalExecutionStatus,
    ) -> Option<TerminalExecutionCompletion> {
        if !self
            .tasks
            .get(session_id)
            .is_some_and(|task| task.capture_marker_id == id)
        {
            return None;
        }
        let mut task = self.tasks.remove(session_id).expect("matched task");
        let manual_takeover = self.jobs.get(id).is_some_and(|job| job.manual_takeover);
        // Ending the waiter cannot erase exit evidence already received from the worker.
        let confirmed_exit_code = (status == TerminalExecutionStatus::Completed)
            .then(|| result.as_ref().ok().and_then(|result| result.exit_code))
            .flatten();
        let recording_boundary = task.request.policy.background || task.capture.is_some();
        let mut recording_tail = String::new();
        let duration_ms = task
            .started
            .elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX);
        if let Ok(result) = &mut result {
            result.duration_ms = duration_ms;
        }
        if task.request.cancellation.is_cancelled() {
            status = TerminalExecutionStatus::Cancelled;
            result = Err(rpc_failure(
                "cancelled",
                if manual_takeover {
                    "Terminal input was taken over by the user; stopped waiting. The command may still be running."
                } else if confirmed_exit_code.is_some() {
                    "The request was cancelled after the command's exit was confirmed."
                } else {
                    "Stopped waiting for the command; it may still be running."
                },
            ));
        }
        if result.is_err() && status == TerminalExecutionStatus::Completed {
            status = TerminalExecutionStatus::Failed;
        }
        if !task.request.policy.background && status != TerminalExecutionStatus::Completed {
            self.revoke_posix_shell_confirmation(session_id);
        }
        if !task.request.policy.background
            && confirmed_exit_code.is_none()
            && !matches!(
                status,
                TerminalExecutionStatus::Completed | TerminalExecutionStatus::Disconnected
            )
        {
            self.recovery.insert(
                session_id.into(),
                TerminalRecoveryGuard {
                    marker_id: task.capture_marker_id.clone(),
                    owner: task.request.owner.clone(),
                    mcp_owned: task.request.mcp_owned,
                },
            );
        }
        let streaming = task.request.async_job && task.capture.is_some();
        let mut partial_output = String::new();
        let mut partial_truncated = false;
        if task.capture.is_some() || task.raw_capture.is_some() {
            if let Some(raw) = task.raw_capture.take() {
                partial_truncated = raw.is_truncated();
                let output = raw.into_output();
                match &mut result {
                    Ok(value) => {
                        // The caller supplies the completion explanation.
                        value.output = format!("{output}\n{}", value.output);
                        value.source_truncated |= partial_truncated;
                    }
                    Err(_) => {
                        partial_output =
                            nyaterm_terminal::recording_sanitizer::RecordingSanitizer::default()
                                .feed(&output)
                    }
                }
            }
            if let Some(mut capture) = task.capture.take() {
                if status == TerminalExecutionStatus::Completed && capture.has_active() {
                    self.draining.insert(
                        session_id.into(),
                        (
                            capture,
                            Instant::now()
                                + if task.observe_posix_prompt {
                                    POST_POSIX_PROMPT_WAIT
                                } else {
                                    Duration::from_millis(150)
                                },
                            task.observe_posix_prompt,
                        ),
                    );
                } else if status != TerminalExecutionStatus::Completed {
                    let filter = capture.retire(&task.capture_marker_id);
                    let filters = self.retired.entry(session_id.into()).or_default();
                    // The newest observer always carries the current recovery guard.
                    if filters.len() == 8 {
                        filters.remove(0);
                    }
                    filters.push(filter);
                    if let Some(partial) = capture.cancel(&task.capture_marker_id) {
                        recording_tail = partial.recording_text;
                        partial_truncated = partial.source_truncated;
                        match &mut result {
                            Ok(value) => {
                                value.output = partial.output;
                                value.source_truncated |= partial.source_truncated;
                            }
                            Err(_) => {
                                partial_output =
                                nyaterm_terminal::recording_sanitizer::RecordingSanitizer::default(
                                )
                                .feed(&partial.output);
                            }
                        }
                    }
                }
            }
            if let Ok(value) = &mut result {
                value.output = nyaterm_terminal::recording_sanitizer::RecordingSanitizer::default()
                    .feed(&value.output);
            }
        }
        self.append_job_output(id, &recording_tail);
        self.finish_job(id, status, result.as_ref().ok(), &task.request);
        if status == TerminalExecutionStatus::Cancelled
            && let Some(code) = confirmed_exit_code
        {
            self.observe_late_job_end(id, code);
        }
        let event = task.capture_started.then(|| {
            let max_lines = task.request.policy.max_lines;
            // Streaming captures keep the bytes in the job, leaving the marker
            // result empty. Read the preview only after the final tail is stored.
            let (mut output, source_truncated) = if streaming && let Some(job) = self.jobs.get(id) {
                job.output_preview(max_lines)
            } else if let Ok(value) = &result {
                (value.output.clone(), value.source_truncated)
            } else {
                (partial_output, partial_truncated)
            };
            if let Err(error) = &result {
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str(&error.message);
            }
            TerminalExecutionEvent::Finished {
                id: id.into(),
                session_id: session_id.into(),
                source: task.request.source.clone(),
                command: task.request.command.clone(),
                step_index: task.step_index,
                max_lines,
                output,
                exit_code: result.as_ref().ok().and_then(|value| value.exit_code),
                duration_ms,
                source_truncated,
                status,
            }
        });
        if task.request.return_job
            && let Ok(value) = &mut result
        {
            value.job_id = Some(id.into());
        }
        // Stop queued background work without changing the caller's outcome.
        task.worker_cancellation.cancel();
        Some(TerminalExecutionCompletion {
            operation_id: if task.request.async_job {
                None
            } else {
                task.request.operation_id.clone()
            },
            event,
            recording_tail,
            recording_boundary,
            reply: task.request.reply,
            result: result.and_then(|value| {
                serde_json::to_value(value)
                    .map_err(|_| rpc_failure("internal_error", "Cannot encode terminal result."))
            }),
        })
    }

    fn complete_waiters(&mut self, operation: &str, result: &Result<Value, RpcError>) {
        if let Some(waiters) = self.waiters.remove(operation) {
            for waiter in waiters {
                if !waiter.cancellation.is_cancelled() {
                    let _ = waiter.reply.send(result.clone());
                }
            }
        }
    }
    fn prune_waiters(&mut self, now: Instant) {
        for waiters in self.waiters.values_mut() {
            waiters.retain(|waiter| !waiter.cancellation.is_cancelled());
        }
        for task in self.tasks.values() {
            if !task.request.mcp_owned
                || task.request.async_job
                || task.request.timeout.is_some()
                || now.duration_since(task.started) < Duration::from_secs(30)
            {
                continue;
            }
            let Some(waiters) = task
                .request
                .operation_id
                .as_ref()
                .and_then(|id| self.waiters.get_mut(id))
            else {
                continue;
            };
            if waiters.is_empty() {
                continue;
            }
            // The operation and its idempotency record remain live for polling.
            let error = rpc_failure(
                "execution_pending",
                &format!(
                    "The command is still being tracked. Use terminal_poll or terminal_stop with jobId {}.",
                    task.capture_marker_id,
                ),
            );
            for waiter in waiters.drain(..) {
                let _ = waiter.reply.send(Err(error.clone()));
            }
        }
    }
    pub fn forget_owner(&mut self, owner: &str) {
        self.next_steps.remove(owner);
        for pending in self.pending_posix_executions.values() {
            if pending.request.owner == owner {
                pending.request.cancellation.cancel();
            }
        }
        for task in self.tasks.values() {
            if task.request.owner == owner
                && task.request.operation_id.is_none()
                && !task.request.async_job
            {
                task.request.cancellation.cancel();
            }
        }
    }

    pub(super) fn cancel_unbounded_inline_jobs_for_owner(&self, owner: &str) {
        // A detached client can resume its jobs. Once its owner expires, there
        // is no authorized client left to poll or stop an unbounded job.
        for task in self.tasks.values() {
            if task.request.owner == owner && task.request.timeout.is_none() {
                task.request.cancellation.cancel();
            }
        }
    }

    fn expire_draining(&mut self, now: Instant) -> Vec<String> {
        let expired = self
            .draining
            .iter_mut()
            .filter_map(|(session, (capture, until, observing))| {
                if now < *until {
                    return None;
                }
                if *observing {
                    *observing = false;
                    capture.finish_post_capture_observation();
                }
                // A time limit cannot turn a split OSC title into printable text.
                (!capture.has_pending_control()).then_some(session.clone())
            })
            .collect::<Vec<_>>();
        for session in &expired {
            self.draining.remove(session);
        }
        expired
    }
}

impl NyaTermApp {
    pub(super) fn resolve_public_mcp_terminal_plan(
        &self,
        request: &CapabilityRequest,
    ) -> Option<McpTerminalExecutionPlan> {
        if !matches!(request.caller, CapabilityCaller::Mcp)
            || !self.mcp.is_external_generation(&request.generation)
            || !matches!(
                request.tool.as_str(),
                nyaterm_mcp_protocol::tool::TERMINAL_EXECUTE
                    | nyaterm_mcp_protocol::tool::TERMINAL_START
            )
        {
            return None;
        }
        let settings = self.ai.settings_config();
        let requested = request
            .arguments
            .get("backend")
            .and_then(|value| serde_json::from_value(value.clone()).ok());
        let saved = request
            .arguments
            .get("target")
            .is_some_and(|target| target["type"] == "connection");
        let backend = settings
            .external_mcp
            .terminal_execution_mode
            .resolve_backend(requested, saved);
        let mut policy = external_mcp_terminal_policy(
            None,
            settings.external_mcp.terminal_display_mode,
            settings.terminal_output_lines,
        );
        policy.background = backend == TerminalBackend::SshExec;
        Some(McpTerminalExecutionPlan { backend, policy })
    }
}

impl NyaTermApp {
    pub(in crate::features) fn can_confirm_current_posix_shell(&self, session_id: &str) -> bool {
        self.session.active_id() == Some(session_id)
            && !self.security.screen_locked()
            && !self.session.is_disconnected(session_id)
            && !self.session.session_is_busy(session_id)
            && !self.automation_owns_terminal(session_id)
            && !self.mcp.capabilities.terminal_executions.busy(session_id)
            && self
                .session
                .session_info(session_id)
                .is_some_and(|session| {
                    matches!(
                        session.kind,
                        SessionKind::Ssh | SessionKind::Et | SessionKind::Mosh
                    )
                })
            && self.ai_execution_profile_for_session(session_id) == AiExecutionProfile::SendOnly
            && self.posix_confirmation_can_apply(session_id)
    }

    pub(in crate::features) fn confirm_current_posix_shell(&mut self, session_id: &str) -> bool {
        if !self.can_confirm_current_posix_shell(session_id) {
            return false;
        }
        self.mcp
            .capabilities
            .terminal_executions
            .confirmed_posix_shells
            .insert(session_id.to_owned());
        true
    }

    pub(in crate::features) fn current_posix_shell_is_confirmed(&self, session_id: &str) -> bool {
        self.mcp
            .capabilities
            .terminal_executions
            .confirmed_posix_shells
            .contains(session_id)
    }

    fn posix_confirmation_can_apply(&self, session_id: &str) -> bool {
        // Known nested CLIs can veto confirmation using only this session's output.
        self.terminal_session_output_tail(session_id)
            .is_some_and(|tail| {
                !looks_like_sql_prompt(tail) && !looks_like_network_cli_prompt(tail)
            })
    }

    fn current_posix_shell_has_evidence(&self, session_id: &str) -> bool {
        let Some((protocol, raw_output)) = self.terminal_session_shell_evidence(session_id) else {
            return false;
        };
        if protocol.alternate_screen
            || protocol.mouse_reporting
            || !self.posix_confirmation_can_apply(session_id)
        {
            return false;
        }
        if raw_output.is_empty()
            && self
                .mcp
                .capabilities
                .terminal_executions
                .posix_shells_after_marker
                .contains(session_id)
        {
            return true;
        }
        let dialect = self
            .commands
            .command_context(session_id)
            .map(|context| context.dialect);
        // Open-time shell detection can describe the outer shell. Pair it with
        // the current OSC 133 input boundary before using its dialect.
        posix_shell_prompt_is_ready(
            dialect,
            raw_output.ends_with("\x1b]133;B\x07") || raw_output.ends_with("\x1b]133;B\x1b\\"),
            protocol.bracketed_paste && looks_like_posix_readline_prompt(raw_output),
        )
    }

    fn terminal_execution_profile(
        &mut self,
        session_id: &str,
        background: bool,
    ) -> AiExecutionProfile {
        let profile = self.ai_execution_profile_for_session(session_id);
        if background || profile == AiExecutionProfile::Disabled {
            return profile;
        }
        if self.current_posix_shell_is_confirmed(session_id) {
            if self.posix_confirmation_can_apply(session_id) {
                return AiExecutionProfile::Posix;
            }
            self.mcp
                .capabilities
                .terminal_executions
                .revoke_posix_shell_confirmation(session_id);
        }
        if profile == AiExecutionProfile::SendOnly
            && self.allows_auto_posix_promotion(session_id)
            && self.current_posix_shell_has_evidence(session_id)
        {
            return AiExecutionProfile::Posix;
        }
        profile
    }

    fn allows_auto_posix_promotion(&self, session_id: &str) -> bool {
        self.session.metadata(session_id).is_some_and(|metadata| {
            metadata.ai_execution_profile == AiExecutionProfile::Auto
                && matches!(
                    metadata.launch_config,
                    SessionLaunchConfig::Ssh(_)
                        | SessionLaunchConfig::Et(_)
                        | SessionLaunchConfig::Mosh(_)
                )
        })
    }

    pub(in crate::features) fn process_terminal_execution_output(
        &mut self,
        session_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> AgentCaptureProcessResult {
        let shell_dialect = self
            .commands
            .command_context(session_id)
            .map(|context| context.dialect);
        let previous_guard = self
            .mcp
            .capabilities
            .terminal_executions
            .recovery
            .get(session_id)
            .map(|guard| (guard.marker_id.clone(), guard.mcp_owned));
        let result = self.mcp.capabilities.terminal_executions.process_output(
            session_id,
            shell_dialect,
            text,
        );
        if let Some((marker_id, mcp_owned)) = previous_guard {
            let still_guarded = self
                .mcp
                .capabilities
                .terminal_executions
                .recovery
                .get(session_id)
                .is_some_and(|guard| guard.marker_id == marker_id);
            if !still_guarded && mcp_owned {
                self.audit_terminal_job_lifecycle(session_id, "mcp.remote_exit_confirmed", cx);
            }
        }
        result
    }

    pub(super) fn terminal_execution_policy(
        &self,
        request: &CapabilityRequest,
    ) -> TerminalExecutionPolicy {
        request
            .terminal_plan
            .map(|plan| plan.policy)
            .unwrap_or_else(|| match &request.caller {
                CapabilityCaller::Native { .. } => {
                    self.ai
                        .native_terminal_policy()
                        .unwrap_or(TerminalExecutionPolicy {
                            background: self.ai.run_settings().agent_background_execution_enabled,
                            max_lines: self.ai.run_settings().terminal_output_lines,
                        })
                }
                CapabilityCaller::Mcp => external_mcp_terminal_policy(
                    self.mcp.terminal_policy(&request.generation),
                    self.ai.settings_config().external_mcp.terminal_display_mode,
                    self.ai.settings_config().terminal_output_lines,
                ),
            })
    }

    pub(in crate::features) fn dispatch_shared_terminal_execute(
        &mut self,
        request: CapabilityRequest,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        let mut args: TerminalExecuteArgs = serde_json::from_value(request.arguments.clone())
            .expect("validated terminal arguments");
        let policy = self.terminal_execution_policy(&request);
        let native = matches!(&request.caller, CapabilityCaller::Native { .. });
        let default_timeout = if native {
            Some(
                self.ai
                    .run_settings()
                    .agent_step_timeout_ms
                    .unwrap_or(30_000),
            )
        } else if !request.extended_results || policy.background {
            Some(30_000)
        } else {
            None
        };
        let source = match &request.caller {
            CapabilityCaller::Native { .. } => "NyaTerm Agent".into(),
            CapabilityCaller::Mcp => request.client.clone(),
        };
        args.session_id = Some(session_id.clone());
        if native {
            args.timeout_ms = args.timeout_ms.or(default_timeout);
        }
        let canonical = serde_json::to_value(&args).expect("terminal arguments");
        let operation_id = match self.mcp.capabilities.ledger.begin(
            &request.connection_id,
            &request.tool,
            args.idempotency_key.as_deref(),
            &canonical,
        ) {
            Ok(super::idempotency::Lookup::Complete(result)) => {
                let _ = request.reply.send(result);
                return;
            }
            Ok(super::idempotency::Lookup::Pending(id)) => {
                if let Some(waiters) = self
                    .mcp
                    .capabilities
                    .terminal_executions
                    .waiters
                    .get_mut(&id)
                {
                    waiters.push(TerminalExecutionWaiter {
                        cancellation: request.cancellation,
                        reply: request.reply,
                    });
                } else {
                    let _ = request.reply.send(Err(rpc_failure(
                        "operation_pending",
                        "The original operation is still being observed.",
                    )));
                }
                return;
            }
            Ok(super::idempotency::Lookup::New(id)) => id,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        if request
            .terminal_plan
            .is_some_and(|plan| plan.policy.background)
            && !self
                .session
                .session_info(&session_id)
                .is_some_and(|session| {
                    matches!(
                        session.kind,
                        SessionKind::Ssh | SessionKind::Mosh | SessionKind::Et
                    )
                })
        {
            let result = Err(rpc_failure(
                "invalid_argument",
                "Public MCP background execution requires SSH.",
            ));
            self.mcp
                .capabilities
                .ledger
                .finish(&operation_id, result.clone());
            let _ = request.reply.send(result);
            return;
        }
        let (reply, cancellation) = if native {
            (request.reply, request.cancellation)
        } else {
            self.mcp.capabilities.terminal_executions.waiters.insert(
                operation_id.clone(),
                vec![TerminalExecutionWaiter {
                    cancellation: request.cancellation,
                    reply: request.reply,
                }],
            );
            let (reply, _) = oneshot::channel();
            (reply, CancellationToken::new())
        };
        self.ensure_terminal_execution_clock(cx);
        self.start_terminal_execution(
            TerminalExecutionRequest {
                mcp_owned: matches!(request.caller, CapabilityCaller::Mcp),
                async_job: false,
                return_job: args.return_job && request.extended_results,
                operation_id: Some(operation_id),
                id: request.request_id,
                owner: if native && self.mcp.terminal_policy(&request.generation).is_some() {
                    request.generation
                } else {
                    request.connection_id
                },
                source,
                track_insertion: true,
                session_id,
                command: args.command,
                timeout: args
                    .timeout_ms
                    .or(default_timeout)
                    .map(Duration::from_millis),
                cancellation,
                policy,
                reply,
            },
            cx,
        );
    }

    fn reject_terminal_execution(
        &mut self,
        request: TerminalExecutionRequest,
        code: &str,
        message: &str,
    ) {
        let result = Err(rpc_failure(code, message));
        if let Some(id) = &request.operation_id {
            self.mcp.capabilities.ledger.finish(id, result.clone());
            self.mcp
                .capabilities
                .terminal_executions
                .complete_waiters(id, &result);
        }
        let _ = request.reply.send(result);
    }

    pub(in crate::features) fn start_terminal_execution(
        &mut self,
        mut request: TerminalExecutionRequest,
        cx: &mut Context<Self>,
    ) {
        if request.cancellation.is_cancelled() {
            Self::reject_terminal_execution(
                self,
                request,
                "cancelled",
                "Terminal execution was cancelled.",
            );
            return;
        }
        if self.security.screen_locked() {
            Self::reject_terminal_execution(
                self,
                request,
                "permission_denied",
                "Screen is locked.",
            );
            return;
        }
        if self.automation_owns_terminal(&request.session_id) {
            Self::reject_terminal_execution(
                self,
                request,
                "target_busy",
                "A script owns this terminal.",
            );
            return;
        }
        if self
            .mcp
            .capabilities
            .terminal_executions
            .busy(&request.session_id)
            || self
                .mcp
                .capabilities
                .terminal_executions
                .pending_posix_executions
                .contains_key(&request.session_id)
        {
            let recovering = self
                .mcp
                .capabilities
                .terminal_executions
                .recovery_required(&request.session_id);
            Self::reject_terminal_execution(
                self,
                request,
                if recovering {
                    "target_recovery_required"
                } else {
                    "target_busy"
                },
                if recovering {
                    "The previous command may still be running or waiting for input. Recover the shell and confirm it is ready in the terminal tab menu."
                } else {
                    "Another automatic command is using this terminal."
                },
            );
            return;
        }
        if crate::models::is_playback_session_id(&request.session_id) {
            Self::reject_terminal_execution(
                self,
                request,
                "permission_denied",
                "Terminal execution is disabled during asciicast playback.",
            );
            return;
        }
        let Some(session) = self
            .session
            .session_info(&request.session_id)
            .filter(|_| !self.session.is_disconnected(&request.session_id))
        else {
            Self::reject_terminal_execution(
                self,
                request,
                "invalid_argument",
                "The target terminal session is unavailable.",
            );
            return;
        };
        if !self
            .mcp
            .capabilities
            .terminal_executions
            .can_register_job(&request.owner)
        {
            Self::reject_terminal_execution(
                self,
                request,
                "resource_limit",
                "Too many active or retained jobs.",
            );
            return;
        }
        if !request.policy.background && self.terminal.has_unsubmitted_input(&request.session_id) {
            self.reject_terminal_execution(
                request,
                "target_busy",
                "Unfinished terminal input is protected. No command was sent. Wait for the user to clear the line or use terminal_start with backend ssh_exec if an independent SSH shell is appropriate.",
            );
            return;
        }
        let profile =
            self.terminal_execution_profile(&request.session_id, request.policy.background);
        if !request.policy.background
            && profile == AiExecutionProfile::SendOnly
            && self.allows_auto_posix_promotion(&request.session_id)
            && let Some((_, until, true)) = self
                .mcp
                .capabilities
                .terminal_executions
                .draining
                .get(&request.session_id)
            && Instant::now() < *until
        {
            if request.async_job {
                self.reject_terminal_execution(
                    request,
                    "target_not_ready",
                    "The previous command exited and the shell prompt is still being detected. No command was sent.",
                );
                return;
            }
            // END can satisfy the first RPC before its shell returns to input.
            // Reserve this session without touching the PTY until a fresh boundary.
            let deadline = request
                .timeout
                .map_or(*until, |timeout| (*until).min(Instant::now() + timeout));
            self.mcp
                .capabilities
                .terminal_executions
                .pending_posix_executions
                .insert(
                    request.session_id.clone(),
                    PendingPosixExecution { request, deadline },
                );
            self.ensure_terminal_execution_clock(cx);
            return;
        }
        if profile == AiExecutionProfile::Disabled {
            Self::reject_terminal_execution(
                self,
                request,
                "permission_denied",
                "Terminal execution is disabled for this session.",
            );
            return;
        }
        if request.policy.background
            && let Err(error) = self.validate_ai_background_execution(&request.session_id)
        {
            Self::reject_terminal_execution(self, request, "permission_denied", &error);
            return;
        }
        let target = if request.policy.background {
            match session.kind {
                SessionKind::Ssh | SessionKind::Mosh => self
                    .session
                    .metadata(&request.session_id)
                    .and_then(|metadata| match &metadata.launch_config {
                        SessionLaunchConfig::Et(config) => {
                            Some(BackgroundTerminalTarget::Ssh(Box::new(config.ssh.clone())))
                        }
                        SessionLaunchConfig::Mosh(config) => {
                            Some(BackgroundTerminalTarget::Ssh(Box::new(config.ssh.clone())))
                        }
                        SessionLaunchConfig::Ssh(config) => Some(BackgroundTerminalTarget::Ssh(
                            Box::new(config.as_ref().clone()),
                        )),
                        _ => None,
                    }),
                SessionKind::LocalPty => {
                    let program = self
                        .session
                        .manager()
                        .local_shell_program(&request.session_id);
                    let Some(program) = program.filter(|program| {
                        let shell = LocalCommandShell::from_program(program);
                        matches!(
                            shell,
                            LocalCommandShell::PowerShell
                                | LocalCommandShell::Cmd
                                | LocalCommandShell::Posix
                        ) && shell.execution_profile(AiExecutionProfile::Auto) == profile
                    }) else {
                        self.reject_terminal_execution(
                            request, "permission_denied",
                            "This local shell requires inline execution. Disable Background Execution to use the current terminal.",
                        );
                        return;
                    };
                    Some(BackgroundTerminalTarget::Local {
                        program,
                        working_dir: session.working_dir,
                    })
                }
                _ => None,
            }
        } else {
            None
        };
        if request.return_job && matches!(target, Some(BackgroundTerminalTarget::Local { .. })) {
            Self::reject_terminal_execution(
                self,
                request,
                "invalid_argument",
                "Legacy local background execution cannot expose an SSH channel job. Use terminal_start with inline_pty.",
            );
            return;
        }
        if request.policy.background && target.is_none() {
            Self::reject_terminal_execution(
                self,
                request,
                "permission_denied",
                "Background execution is supported only for SSH and local sessions.",
            );
            return;
        }
        // Caller-provided RPC IDs must never become shell syntax or predictable markers.
        let capture_marker_id = nyaterm_core::uuid();
        let wrapped = if request.policy.background {
            None
        } else {
            let config =
                self.session
                    .metadata(&request.session_id)
                    .and_then(|m| match &m.launch_config {
                        SessionLaunchConfig::Ssh(config) => Some(config.as_ref()),
                        _ => None,
                    });
            let input = match docker::foreground(
                &request.command,
                config,
                profile == AiExecutionProfile::Posix,
            ) {
                Ok(input) => input,
                Err(message) => {
                    self.reject_terminal_execution(request, "permission_denied", message);
                    return;
                }
            };
            build_agent_capture_command(profile, &capture_marker_id, &input)
        };
        if request.timeout.is_none() {
            if wrapped.is_none() {
                // Raw CLI output cannot independently prove process completion.
                request.timeout = Some(Duration::from_secs(30));
            } else if !request.async_job
                && !self
                    .mcp
                    .capabilities
                    .terminal_executions
                    .can_register_job(&request.owner)
            {
                Self::reject_terminal_execution(
                    self,
                    request,
                    "resource_limit",
                    "The job registry is full.",
                );
                return;
            }
        }
        let async_job = request.async_job;
        let observe_posix_prompt = profile == AiExecutionProfile::Posix
            && self.allows_auto_posix_promotion(&request.session_id)
            && self.ai_execution_profile_for_session(&request.session_id)
                == AiExecutionProfile::SendOnly
            && !nyaterm_core::command_starts_interactive_input(&request.command);
        let capture = wrapped.as_ref().map(|_| {
            let mut capture = AgentOutputCaptureProcessor::new();
            if async_job {
                capture.register_streaming(
                    capture_marker_id.clone(),
                    profile != AiExecutionProfile::Cmd,
                );
            } else {
                capture.register_with_end_newline(
                    capture_marker_id.clone(),
                    profile != AiExecutionProfile::Cmd,
                );
            }
            if observe_posix_prompt {
                capture.observe_post_capture();
            }
            capture
        });
        let raw_capture = (profile == AiExecutionProfile::SendOnly).then(|| {
            let tail = self
                .terminal_session_output_tail(&request.session_id)
                .unwrap_or_default();
            let mut start = tail.len().saturating_sub(4096);
            while !tail.is_char_boundary(start) {
                start += 1;
            }
            RawCliCapture::new(&tail[start..], Instant::now())
        });
        let session_id = request.session_id.clone();
        let id = capture_marker_id.clone();
        let audit_request_id = request.id.clone();
        let command = request.command.clone();
        let timeout = request.timeout.unwrap_or(Duration::from_secs(30));
        let background = request.policy.background;
        let show_command = request.policy.max_lines > 0;
        if !background
            && !self
                .session
                .begin_terminal_execution_boundary(&session_id, &id)
        {
            Self::reject_terminal_execution(
                self,
                request,
                "resource_limit",
                "Terminal output queue unavailable.",
            );
            return;
        }
        let track_insertion = request.track_insertion;
        let history_source = if request.mcp_owned {
            nyaterm_core::completion::session_history::CommandHistorySource::Mcp
        } else {
            nyaterm_core::completion::session_history::CommandHistorySource::Ai
        };
        self.mcp
            .capabilities
            .terminal_executions
            .invalidate_posix_marker_prompt(&session_id);
        let _event = self
            .mcp
            .capabilities
            .terminal_executions
            .insert(request, capture)
            .unwrap_or_else(|_| unreachable!("target checked on UI thread"));
        let task = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get_mut(&session_id)
            .expect("inserted task");
        task.capture_marker_id = capture_marker_id.clone();
        if let Some(mut job) = self
            .mcp
            .capabilities
            .terminal_executions
            .jobs
            .remove(&audit_request_id)
        {
            job.window_label = self.mcp.owner_window_label.clone();
            self.mcp
                .capabilities
                .terminal_executions
                .jobs
                .insert(capture_marker_id, job);
        }
        task.raw_capture = raw_capture;
        let step_index = task.step_index;
        let max_lines = task.request.policy.max_lines;
        let cancellation = self.mcp.capabilities.terminal_executions.tasks[&session_id]
            .worker_cancellation
            .clone();
        self.sync_session_event_bridge_session_policy(&session_id);
        self.ensure_terminal_execution_clock(cx);
        if let Some(target) = target {
            let display = if show_command && matches!(target, BackgroundTerminalTarget::Ssh(_)) {
                if let Some(job) = self.mcp.capabilities.terminal_executions.jobs.get_mut(&id) {
                    job.enable_background_presentation(max_lines, step_index);
                }
                CommandDisplay::BackgroundSsh
            } else {
                CommandDisplay::Silent
            };
            self.record_automated_terminal_command(
                &session_id,
                AutomatedCommand {
                    text: &command,
                    display,
                },
            );
            let ssh = self.session.ssh_multiplex_handle_for_session(&session_id);
            let task = self
                .blocking_jobs
                .submit_task("terminal-background-execute", move |_| {
                    if cancellation.is_cancelled() {
                        return Err("Command was cancelled.".to_string());
                    }
                    let output = match target {
                        BackgroundTerminalTarget::Ssh(config) => {
                            docker::run(*config, ssh, &command, timeout, cancellation)
                        }
                        BackgroundTerminalTarget::Local {
                            program,
                            working_dir,
                        } => run_local_shell_command(&program, &command, working_dir, timeout),
                    }
                    .map_err(|error| error.to_string())?;
                    let mut combined = output.stdout;
                    if !output.stderr.is_empty() {
                        if !combined.is_empty() && !combined.ends_with('\n') {
                            combined.push('\n');
                        }
                        combined.push_str(&output.stderr);
                    }
                    Ok((
                        combined,
                        output.exit_status.and_then(|code| i32::try_from(code).ok()),
                    ))
                });
            cx.spawn(async move |this, cx| {
                let result = await_blocking_result(task).await;
                let _ = this.update(cx, |this, cx| {
                    let timed_out = result
                        .as_ref()
                        .err()
                        .is_some_and(|error| error.contains("timed out"));
                    let result = result
                        .map(|(output, exit_code)| TerminalExecuteResult {
                            job_id: None,
                            output,
                            exit_code,
                            duration_ms: 0,
                            timed_out: false,
                            source_truncated: false,
                        })
                        .map_err(|_| {
                            rpc_failure("execution_failed", "Background terminal execution failed.")
                        });
                    let (result, status) = if timed_out {
                        (
                            Ok(TerminalExecuteResult {
                                job_id: None,
                                output: String::new(),
                                exit_code: None,
                                duration_ms: 0,
                                timed_out: true,
                                source_truncated: false,
                            }),
                            TerminalExecutionStatus::TimedOut,
                        )
                    } else {
                        (result, TerminalExecutionStatus::Completed)
                    };
                    this.finish_terminal_execution(&session_id, &id, result, status, cx);
                });
            })
            .detach();
        } else {
            let recorded_command = wrapped.as_ref().map(|_| AutomatedCommand {
                text: &command,
                display: if show_command {
                    CommandDisplay::Inline
                } else {
                    CommandDisplay::Silent
                },
            });
            let input = wrapped.unwrap_or_else(|| format!("{command}\r"));
            // Automatic input never broadcasts or learns completion history.
            let sensitive = self.recording_input_is_sensitive(&session_id);
            let result = self.write_automated_terminal_input(
                &session_id,
                input.as_bytes(),
                recorded_command,
            );
            if result.is_err() {
                self.finish_terminal_execution(
                    &session_id,
                    &id,
                    Err(rpc_failure(
                        "execution_failed",
                        "Cannot write to the terminal.",
                    )),
                    TerminalExecutionStatus::Failed,
                    cx,
                );
            } else {
                let sensitive = self.commands.take_completion_sensitive(&session_id) || sensitive;
                self.commands.take_completion_confirmed(&session_id);
                self.session.record_automatic_command_history(
                    &session_id,
                    &id,
                    &command,
                    &input,
                    history_source,
                    sensitive,
                );
                cx.notify();
                self.mcp
                    .capabilities
                    .terminal_executions
                    .tasks
                    .get_mut(&session_id)
                    .expect("terminal write task")
                    .observe_posix_prompt = observe_posix_prompt;
                if track_insertion {
                    self.mcp
                        .capabilities
                        .terminal_executions
                        .inserted_requests
                        .insert(audit_request_id);
                }
            }
        }
    }

    pub(in crate::features) fn finish_terminal_execution(
        &mut self,
        session_id: &str,
        id: &str,
        result: Result<TerminalExecuteResult, RpcError>,
        status: TerminalExecutionStatus,
        cx: &mut Context<Self>,
    ) {
        let background_output = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get(session_id)
            .filter(|task| task.capture_marker_id == id && task.request.policy.background)
            .and_then(|_| result.as_ref().ok())
            .map(|result| result.output.clone());
        let Some(completion) = self
            .mcp
            .capabilities
            .terminal_executions
            .finish(session_id, id, result, status)
        else {
            return;
        };
        if self
            .mcp
            .capabilities
            .terminal_executions
            .jobs
            .get(id)
            .is_some_and(|job| {
                job.process_state == nyaterm_mcp_protocol::TerminalProcessState::ExitConfirmed
                    && job.mcp_owned
            })
        {
            self.audit_terminal_job_lifecycle(session_id, "mcp.remote_exit_confirmed", cx);
        }
        if let Some(operation_id) = &completion.operation_id {
            self.mcp
                .capabilities
                .ledger
                .finish(operation_id, completion.result.clone());
            self.mcp
                .capabilities
                .terminal_executions
                .complete_waiters(operation_id, &completion.result);
        }
        if let Some(output) = background_output {
            self.terminal
                .submit_execution_recording(session_id, ExecutionRecordingEvent::Output(output));
        }
        if !completion.recording_tail.is_empty() {
            self.terminal.submit_execution_recording(
                session_id,
                ExecutionRecordingEvent::Output(completion.recording_tail),
            );
        }
        if completion.recording_boundary {
            self.terminal.submit_execution_recording(
                session_id,
                ExecutionRecordingEvent::Boundary { command: None },
            );
        }
        if let Some(event) = completion.event {
            self.present_terminal_execution(event);
        }
        if let Some(event) = self
            .mcp
            .capabilities
            .terminal_executions
            .jobs
            .get_mut(id)
            .and_then(|job| job.take_background_result(id))
        {
            self.present_background_ssh(event);
        }
        let _ = completion.reply.send(completion.result);
        self.sync_session_event_bridge_session_policy(session_id);
        self.arm_terminal_input_wake(cx);
    }

    pub(in crate::features) fn close_terminal_executions_for_session(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(task) = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get(session_id)
        {
            let id = task.capture_marker_id.clone();
            self.finish_terminal_execution(
                session_id,
                &id,
                Err(rpc_failure(
                    "target_disconnected",
                    "The target terminal disconnected.",
                )),
                TerminalExecutionStatus::Disconnected,
                cx,
            );
        }
        let state = &mut self.mcp.capabilities.terminal_executions;
        for job in state
            .jobs
            .values_mut()
            .filter(|job| job.target.session_id() == Some(session_id) && job.finished.is_none())
        {
            job.receiver = None; // Receiver closure asks the auxiliary worker to close its own channel.
            job.disconnect();
        }
        state.draining.remove(session_id);
        state.retired.remove(session_id);
        state.recovery.remove(session_id);
        state.revoke_posix_shell_confirmation(session_id);
        self.sync_session_event_bridge_session_policy(session_id);
    }

    pub(in crate::features) fn note_terminal_execution_output_dropped(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.mcp
            .capabilities
            .terminal_executions
            .invalidate_posix_marker_prompt(session_id);
        let Some(task) = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get(session_id)
        else {
            return;
        };
        let id = task.capture_marker_id.clone();
        self.finish_terminal_execution(
            session_id,
            &id,
            Ok(TerminalExecuteResult {
                job_id: None,
                output: String::new(),
                exit_code: None,
                duration_ms: 0,
                timed_out: false,
                source_truncated: true,
            }),
            TerminalExecutionStatus::Failed,
            cx,
        );
    }

    pub(super) fn ensure_terminal_execution_clock(&mut self, cx: &mut Context<Self>) {
        if self.mcp.capabilities.terminal_executions.clock_armed {
            return;
        }
        self.mcp.capabilities.terminal_executions.clock_armed = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let Ok(running) = this.update(cx, |this, cx| {
                    this.poll_terminal_executions(cx);
                    let state = &mut this.mcp.capabilities.terminal_executions;
                    let running = !state.tasks.is_empty()
                        || !state.draining.is_empty()
                        || !state.pending_posix_executions.is_empty();
                    let running = running
                        || this.mcp.capabilities.session_opens.pending()
                        || this
                            .mcp
                            .capabilities
                            .terminal_executions
                            .has_pending_inline_starts()
                        || this.mcp.capabilities.ledger.requires_cleanup()
                        || this.mcp.capabilities.file_transfers.has_jobs()
                        || !this.mcp.capabilities.terminal_executions.jobs.is_empty();
                    this.mcp.capabilities.terminal_executions.clock_armed = running;
                    running
                }) else {
                    break;
                };
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_pending_posix_executions(&mut self, now: Instant, cx: &mut Context<Self>) {
        let state = &self.mcp.capabilities.terminal_executions;
        let releasable: Vec<_> = state
            .pending_posix_executions
            .iter()
            .filter_map(|(session, pending)| {
                let cancelled = pending.request.cancellation.is_cancelled()
                    || (!pending.request.async_job
                        && pending
                            .request
                            .operation_id
                            .as_ref()
                            .and_then(|id| state.waiters.get(id))
                            .is_some_and(|waiters| {
                                waiters.iter().all(|waiter| {
                                    waiter.cancellation.is_cancelled() || waiter.reply.is_closed()
                                })
                            }));
                let ready = !cancelled
                    && now < pending.deadline
                    && state.posix_shells_after_marker.contains(session)
                    && self.current_posix_shell_has_evidence(session);
                let waiting = !cancelled
                    && now < pending.deadline
                    && state
                        .draining
                        .get(session)
                        .is_some_and(|(_, _, observing)| *observing)
                    && !self.session.is_disconnected(session)
                    && !self.security.screen_locked();
                (ready || !waiting).then(|| (session.clone(), ready, cancelled))
            })
            .collect();
        for (session, ready, cancelled) in releasable {
            let pending = self
                .mcp
                .capabilities
                .terminal_executions
                .pending_posix_executions
                .remove(&session)
                .expect("pending POSIX execution");
            if ready
                && self.terminal_execution_profile(&session, false) == AiExecutionProfile::Posix
            {
                self.start_terminal_execution(pending.request, cx);
            } else if cancelled {
                self.reject_terminal_execution(
                    pending.request,
                    "cancelled",
                    "Terminal execution was cancelled before submission.",
                );
            } else {
                self.reject_terminal_execution(pending.request, "target_not_ready", "The previous command exited, but a fresh shell prompt could not be confirmed. No command was sent.");
            }
        }
    }

    pub(in crate::features) fn poll_terminal_executions(&mut self, cx: &mut Context<Self>) {
        self.poll_mcp_transfers();
        self.poll_terminal_jobs(cx);
        self.poll_mcp_session_opens(cx);
        self.poll_connection_inline_starts(cx);
        let now = Instant::now();
        self.poll_pending_posix_executions(now, cx);
        let raw_ended = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .iter()
            .filter_map(|(session, task)| {
                if task.request.cancellation.is_cancelled()
                    || self.session.is_disconnected(session)
                    || self.session.session_info(session).is_none()
                {
                    return None;
                }
                let end = task.raw_capture.as_ref()?.poll(
                    now,
                    task.started + task.request.timeout.unwrap_or(Duration::from_secs(30)),
                )?;
                Some((session.clone(), task.capture_marker_id.clone(), end))
            })
            .collect::<Vec<_>>();
        for (session, id, end) in raw_ended {
            let (result, status) = if end == RawCliEnd::Prompt {
                (
                    Ok(TerminalExecuteResult {
                        job_id: None,
                        output: end.description().into(),
                        exit_code: None,
                        duration_ms: 0,
                        timed_out: false,
                        source_truncated: false,
                    }),
                    TerminalExecutionStatus::Completed,
                )
            } else {
                (
                    Err(rpc_failure("execution_incomplete", end.description())),
                    if end == RawCliEnd::TimedOut {
                        TerminalExecutionStatus::TimedOut
                    } else {
                        TerminalExecutionStatus::Failed
                    },
                )
            };
            self.finish_terminal_execution(&session, &id, result, status, cx);
        }
        let ended = self
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .iter()
            .filter_map(|(session, task)| {
                let status = if task.request.cancellation.is_cancelled() {
                    TerminalExecutionStatus::Cancelled
                } else if self.session.is_disconnected(session)
                    || self.session.session_info(session).is_none()
                {
                    TerminalExecutionStatus::Disconnected
                } else if task
                    .request
                    .timeout
                    .is_some_and(|timeout| now.duration_since(task.started) >= timeout)
                {
                    TerminalExecutionStatus::TimedOut
                } else {
                    return None;
                };
                Some((session.clone(), task.capture_marker_id.clone(), status))
            })
            .collect::<Vec<_>>();
        for (session, id, status) in ended {
            let result = match status {
                TerminalExecutionStatus::TimedOut => Ok(TerminalExecuteResult {
                    job_id: None,
                    output: String::new(),
                    exit_code: None,
                    duration_ms: 0,
                    timed_out: true,
                    source_truncated: false,
                }),
                _ => Err(rpc_failure(
                    "cancelled",
                    "Stopped waiting for the command; it may still be running.",
                )),
            };
            self.finish_terminal_execution(&session, &id, result, status, cx);
        }
        self.mcp.capabilities.terminal_executions.prune_waiters(now);
        for session in self
            .mcp
            .capabilities
            .terminal_executions
            .expire_draining(now)
        {
            self.sync_session_event_bridge_session_policy(&session);
        }
    }
}

#[cfg(test)]
mod tests;

mod jobs;

mod background_jobs;
mod connection_inline;
mod docker;
