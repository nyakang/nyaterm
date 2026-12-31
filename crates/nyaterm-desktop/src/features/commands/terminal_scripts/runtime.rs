use futures::{
    FutureExt, StreamExt,
    channel::{mpsc, oneshot},
};
use gpui::Context;
use nyaterm_automation_runtime::{
    host::{AutomationError, ErrorKind, RunEvent, RunStatus},
    runtime::{MAX_WORKERS, RunControl, RunOptions},
    syntax,
};
use nyaterm_core::terminal_macro::TerminalMacro;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use super::host::{DesktopScriptHost, ScriptMessage};
use super::{ActiveRun, ScriptBindings, ScriptLogBuffer, ScriptRunView};
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};

impl NyaTermApp {
    pub(super) fn snapshot_script_connections<'a>(
        &self,
        targets: impl Iterator<Item = &'a super::ScriptTarget>,
    ) -> Result<Arc<std::collections::BTreeMap<String, nyaterm_core::SavedConnection>>, String>
    {
        let mut connections = std::collections::BTreeMap::new();
        for target in targets {
            if let super::ScriptTarget::Saved { connection_id } = target
                && !connections.contains_key(connection_id)
            {
                let connection = self
                    .connection_state
                    .connection_by_id(connection_id)
                    .ok_or("A bound connection no longer exists")?
                    .clone();
                connections.insert(connection_id.clone(), connection);
            }
        }
        Ok(Arc::new(connections))
    }

    pub(in crate::features) fn run_terminal_script(
        &mut self,
        document: TerminalMacro,
        bindings: ScriptBindings,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        if self.security.screen_locked() || self.commands.scripts.active.len() >= MAX_WORKERS {
            return Err("Script execution is unavailable".into());
        }
        let source = document
            .script_source()
            .map_err(|_| "Invalid NyaScript document")?;
        let connections = self.snapshot_script_connections(bindings.targets.values())?;
        self.start_script_run(
            document.name,
            source.source.into(),
            bindings,
            connections,
            cx,
        )
    }

    pub(super) fn start_script_run(
        &mut self,
        name: String,
        source: Arc<str>,
        bindings: ScriptBindings,
        connections: Arc<std::collections::BTreeMap<String, nyaterm_core::SavedConnection>>,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        if self.security.screen_locked() || self.commands.scripts.active.len() >= MAX_WORKERS {
            return Err("Script execution is unavailable".into());
        }
        let target_label = bindings
            .targets
            .iter()
            .map(|(alias, target)| {
                let label = match target {
                    super::ScriptTarget::Saved { connection_id } => connections
                        .get(connection_id)
                        .map(|connection| format!("{} · {}", connection.name, connection.id))
                        .unwrap_or_else(|| connection_id.clone()),
                    super::ScriptTarget::Existing { session_id, .. } => self
                        .session
                        .session_info(session_id)
                        .map(|info| format!("{} · {session_id}", info.name))
                        .unwrap_or_else(|| session_id.clone()),
                };
                format!("{alias}: {label}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        self.commands.scripts.next_id = self
            .commands
            .scripts
            .next_id
            .checked_add(1)
            .expect("script run exhausted");
        let id = self.commands.scripts.next_id;
        let (sender, mut receiver) = mpsc::channel(128);
        let (finish_sender, finish_receiver) = oneshot::channel();
        let started = Instant::now();
        let logs = Arc::new(Mutex::new(ScriptLogBuffer::new(started)));
        let deliveries = Arc::new(Mutex::new(std::collections::HashMap::new()));
        let host = Arc::new(DesktopScriptHost {
            sender: Mutex::new(sender.clone()),
            finished: Mutex::new(Some(finish_sender)),
            logs: logs.clone(),
            deliveries: deliveries.clone(),
        });
        let access_stamp = self.credential_access_stamp();
        let frozen_program = bindings.frozen_program.clone();
        self.commands.scripts.active.insert(
            id,
            ActiveRun {
                bindings,
                connections,
                control: RunControl::default(),
                access_stamp,
                worker: None,
                logs: logs.clone(),
                deferred: VecDeque::new(),
                operations: Default::default(),
                deliveries,
            },
        );
        self.commands.scripts.runs.push(ScriptRunView::new(
            id,
            name,
            target_label,
            source.clone(),
            started,
        ));
        self.commands.scripts.trim_run_history();
        let compile = frozen_program.is_none().then(|| {
            self.blocking_jobs
                .submit_task("script-compile", move |_| syntax::compile(&source))
        });
        cx.spawn(async move |this, cx| {
            let compiled = if let Some(program) = frozen_program {
                Ok((*program).clone())
            } else {
                match await_blocking_job(compile.expect("compile task")).await {
                    Ok(Ok(program)) => Ok(program),
                    Ok(Err(diagnostics)) => {
                        let mut error = AutomationError::new(ErrorKind::Compile, "Script compilation failed");
                        if let Some(diagnostic) = diagnostics.into_iter().next() {
                            error.message = diagnostic.message;
                            error.line = diagnostic.line;
                            error.column = diagnostic.column;
                        }
                        Err(error)
                    }
                    Err(_) => Err(AutomationError::new(ErrorKind::Host, "Unable to check script")),
                }
            };
            let program = match compiled {
                Ok(program) => program,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.commands.scripts.active.contains_key(&id) {
                            if let Some(view) = this.commands.scripts.runs.iter_mut().find(|view| view.id == id) {
                                view.record_error(error);
                            }
                            this.finish_terminal_script(id, "compile_failed", cx);
                        }
                    });
                    return;
                }
            };
            let admission_started = std::time::Instant::now();
            loop {
                let started = this.update(cx, |this, cx| {
                    let Some(active) = this.commands.scripts.active.get(&id) else { return Some(false); };
                    if this.security.screen_locked() || active.control.is_cancelled() {
                        this.stop_terminal_script(id, cx);
                        return Some(false);
                    }
                    match nyaterm_automation_runtime::runtime::start_with_control(program.clone(), host.clone(), RunOptions::default(), active.control.clone()) {
                        Ok(handle) => {
                            this.commands.scripts.active.get_mut(&id).expect("active run").worker = Some(handle);
                            Some(true)
                        }
                        // Cancelled workers finish releasing their sessions asynchronously.
                        // Keep this root cancellable while their bounded cleanup releases a slot.
                        Err(error) if error.kind == nyaterm_automation_runtime::host::ErrorKind::Limit
                            && admission_started.elapsed() < Duration::from_secs(10) => None,
                        Err(error) => {
                            if let Some(view) = this.commands.scripts.runs.iter_mut().find(|view| view.id == id) {
                                view.record_error(error);
                            }
                            this.finish_terminal_script(id, "failed", cx);
                            Some(false)
                        }
                    }
                }).unwrap_or(Some(false));
                match started {
                    Some(true) => break,
                    Some(false) => return,
                    None => cx.background_executor().timer(Duration::from_millis(25)).await,
                }
            }
            let mut finished = finish_receiver.fuse();
            loop {
                let message = receiver.next().fuse();
                let tick = cx.background_executor().timer(Duration::from_millis(25)).fuse();
                futures::pin_mut!(message, tick);
                futures::select_biased! {
                    completion = finished => {
                        let mut events = Vec::new();
                        while let Ok(message) = receiver.try_recv() {
                            if let ScriptMessage::Event(event) = message { events.push(event); }
                        }
                        let queued_logs: Vec<_> = logs.lock().expect("script logs").drain().collect();
                        let _ = this.update(cx, |this, cx| {
                            for event in events { this.apply_script_event(id, event, cx); }
                            if let Some(view) = this.commands.scripts.runs.iter_mut().find(|view| view.id == id) {
                                for message in queued_logs { view.append_log(message); }
                            }
                            match completion { Ok(event) => this.apply_script_event(id, event, cx), Err(_) => this.finish_terminal_script(id, "failed", cx) }
                        });
                        break;
                    }
                    message = message => {
                        let Some(message) = message else { break; };
                        if !this.update(cx, |this, cx| {
                            match message {
                                ScriptMessage::Request { task, operation, request, reply } => this.admit_script_request(id, task, operation, request, reply, cx),
                                ScriptMessage::Event(event) => this.apply_script_event(id, event, cx),
                                ScriptMessage::Wake => {
                                    if let Some(view) = this.commands.scripts.runs.iter_mut().find(|view| view.id == id) {
                                        for message in logs.lock().expect("script logs").drain() { view.append_log(message); }
                                    }
                                    this.commands.scripts.trim_run_history();
                                    cx.notify();
                                }
                            }
                            if !this.commands.scripts.active.contains_key(&id) { this.stop_terminal_script(id, cx); return false; }
                            true
                        }).unwrap_or(false) { break; }
                    }
                    _ = tick => {
                        let keep = this.update(cx, |this, cx| {
                            let invalid = this.security.screen_locked() || this.commands.scripts.owners.values()
                                .filter(|lease| lease.run == id).any(|lease| !this.script_target_available(&lease.handle.id)
                                    || this.session.input_instance(&lease.handle.id) != Some(lease.handle.instance));
                            if invalid || !this.commands.scripts.active.contains_key(&id) { this.stop_terminal_script(id, cx); }
                            this.drain_script_deliveries(id, cx);
                            this.commands.scripts.active.contains_key(&id)
                        }).unwrap_or(false);
                        if !keep { break; }
                    }
                }
            }
        }).detach();
        cx.notify();
        Ok(id)
    }

    fn apply_script_event(&mut self, id: u64, event: RunEvent, cx: &mut Context<Self>) {
        if let RunEvent::Finished { error } = event {
            if !self.commands.scripts.active.contains_key(&id) {
                return;
            }
            let status = match error.as_ref().map(|error| error.kind) {
                None => "succeeded",
                Some(nyaterm_automation_runtime::host::ErrorKind::Cancelled) => "cancelled",
                _ => "failed",
            };
            if let Some(error) = error
                && let Some(view) = self
                    .commands
                    .scripts
                    .runs
                    .iter_mut()
                    .find(|view| view.id == id)
            {
                view.record_error(error);
            }
            self.finish_terminal_script(id, status, cx);
            return;
        }
        let Some(view) = self
            .commands
            .scripts
            .runs
            .iter_mut()
            .find(|view| view.id == id && !view.finished)
        else {
            return;
        };
        match event {
            RunEvent::Status(status) => {
                view.paused = self
                    .commands
                    .scripts
                    .active
                    .get(&id)
                    .is_some_and(|active| active.control.is_paused());
                view.status = match status {
                    RunStatus::Running if view.paused => "paused",
                    RunStatus::Running => "running",
                    RunStatus::Paused => "paused",
                    RunStatus::Succeeded => "succeeded",
                    RunStatus::Failed => "failed",
                    RunStatus::Cancelled => "cancelled",
                }
                .into();
            }
            RunEvent::Location { task, line, column } => {
                view.step = line;
                if let Some(projection) = view.task_projection(task) {
                    projection.line = line;
                    projection.column = column;
                }
            }
            RunEvent::Task { task, status } => {
                if let Some(projection) = view.task_projection(task) {
                    projection.status = format!("{status:?}").to_lowercase();
                }
                view.trim_completed_tasks();
            }
            RunEvent::Waiting { task, session } => {
                if let Some(projection) = view.task_projection(task) {
                    projection.status = "waiting".into();
                    projection.session_id = session.map(|session| session.id);
                }
            }
            RunEvent::Session { task, session } => {
                if let Some(projection) = view.task_projection(task) {
                    projection.session_id = Some(session.id);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn finish_terminal_script(&mut self, id: u64, status: &str, cx: &mut Context<Self>) {
        if !self.commands.scripts.active.contains_key(&id) {
            return;
        }
        self.end_script_run_inner(id, status);
        self.close_cancelled_script_starts(cx);
        self.pump_script_batch(cx);
        self.commands.scripts.trim_run_history();
        cx.notify();
    }

    fn close_cancelled_script_starts(&mut self, cx: &mut Context<Self>) {
        let orphaned = std::mem::take(&mut self.commands.scripts.orphaned_sessions);
        for handle in orphaned {
            if self.session.input_instance(&handle.id) == Some(handle.instance) {
                self.disconnect_session(handle.id, cx);
            }
        }
        let requests: Vec<_> = self
            .commands
            .scripts
            .starts
            .iter()
            .filter(|(_, operation)| !self.commands.scripts.pending.contains_key(operation))
            .map(|(request, _)| request.clone())
            .collect();
        for request in requests {
            self.close_pending_session_start(request, cx);
        }
    }

    pub(in crate::features) fn stop_terminal_script(&mut self, id: u64, cx: &mut Context<Self>) {
        self.end_script_run_inner(id, "cancelled");
        self.close_cancelled_script_starts(cx);
        self.pump_script_batch(cx);
        self.commands.scripts.trim_run_history();
        cx.notify();
    }

    pub(in crate::features) fn stop_all_terminal_scripts(&mut self, cx: &mut Context<Self>) {
        self.commands.scripts.ui.cancel_batch();
        let runs: Vec<_> = self.commands.scripts.active.keys().copied().collect();
        for id in runs {
            self.end_script_run_inner(id, "cancelled");
        }
        self.close_cancelled_script_starts(cx);
        self.commands.scripts.trim_run_history();
        cx.notify();
    }

    pub(in crate::features) fn stop_scripts_for_session(
        &mut self,
        session: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self
            .commands
            .scripts
            .owners
            .get(session)
            .map(|lease| lease.run)
        {
            self.stop_terminal_script(id, cx);
        }
    }

    pub(in crate::features) fn fail_scripts_for_session(
        &mut self,
        session: &str,
        kind: ErrorKind,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self
            .commands
            .scripts
            .owners
            .get(session)
            .map(|lease| lease.run)
        {
            let logs: Vec<_> = if let Some(active) = self.commands.scripts.active.get(&id) {
                let mut logs = active.logs.lock().expect("script logs");
                logs.close();
                logs.drain().collect()
            } else {
                Vec::new()
            };
            if let Some(view) = self
                .commands
                .scripts
                .runs
                .iter_mut()
                .find(|view| view.id == id)
            {
                for entry in logs {
                    view.append_log(entry);
                }
                view.record_error(nyaterm_automation_runtime::host::AutomationError::new(
                    kind, message,
                ));
            }
            self.finish_terminal_script(id, "failed", cx);
        }
    }

    pub(in crate::features) fn pause_terminal_script(
        &mut self,
        id: u64,
        pause: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(active) = self.commands.scripts.active.get(&id) {
            if pause {
                active.control.pause();
            } else {
                active.control.resume();
            }
            if let Some(view) = self
                .commands
                .scripts
                .runs
                .iter_mut()
                .find(|view| view.id == id && !view.finished)
            {
                view.paused = pause;
                view.status = if pause {
                    "paused"
                } else if active.worker.is_some() {
                    "running"
                } else {
                    "compiling"
                }
                .into();
            }
        }
        cx.notify();
    }
}
