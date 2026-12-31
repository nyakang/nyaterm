//! Desktop owns terminal admission and leases. The frame worker marks the
//! start of observation and the background reader owns the bounded transcript.
mod reader;

use crate::features::NyaTermApp;
use futures::{FutureExt, StreamExt, channel::mpsc};
use gpui::Context;
use nyaterm_core::{
    automation::stream::{StreamEndReason, StreamId},
    plugins::extension::{HostRequest, SessionHandle, TaskEvent, TerminalCursor, TerminalPattern},
};
use nyaterm_plugin_host::tasks::{MAX_TASK_BYTES, ObservationLease, TaskContext};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(60);
const ATTACH_TIMEOUT: Duration = Duration::from_secs(10);

struct Read {
    cursor: TerminalCursor,
    pattern: Option<TerminalPattern>,
    limit: usize,
    deadline: Instant,
}
enum Response {
    Ready(u64),
    Result(TaskEvent),
    End(&'static str),
}

pub(super) struct Observer {
    id: String,
    stream: StreamId,
    input: u64,
    session: SessionHandle,
    context: TaskContext,
    _lease: ObservationLease,
    last_use: Instant,
    ready: bool,
    reader: Option<mpsc::Sender<Read>>,
    pending: Option<TaskContext>,
}

fn failure(code: &str) -> TaskEvent {
    TaskEvent::Failed { code: code.into() }
}

impl Drop for Observer {
    fn drop(&mut self) {
        if !self.ready {
            self.context.finish(TaskEvent::Cancelled);
        }
        if let Some(task) = self.pending.take() {
            task.finish(TaskEvent::Cancelled);
        }
    }
}

impl NyaTermApp {
    pub(in crate::features) fn plugin_observes_terminal(&self, session: &str) -> bool {
        self.plugins.observers.contains_key(session)
    }

    fn observation_available(&self, id: &str) -> bool {
        self.script_target_available(id)
            && !self.script_owns_terminal(id)
            && !self.commands.staged.has_owner(id)
            && self
                .commands
                .macros
                .running
                .as_ref()
                .is_none_or(|run| run.session != id)
            && !self.mcp.capabilities.terminal_executions.busy(id)
    }

    pub(super) fn plugin_write_allowed(&mut self, session: &str, ctx: &TaskContext) -> bool {
        if !self.plugin_observes_terminal(session) {
            return true;
        }
        if !self.observer_valid(session) {
            return false;
        }
        let o = self.plugins.observers.get_mut(session).unwrap();
        if o.context.instance_id() != ctx.instance_id() || !o.ready {
            return false;
        }
        o.last_use = Instant::now();
        true
    }

    fn observer_valid(&self, id: &str) -> bool {
        self.plugins.observers.get(id).is_some_and(|o| {
            self.session.input_instance(id) == Some(o.input)
                && self.session.metadata(id).is_some_and(|m| {
                    !m.disconnected && m.source_connection_id == o.session.connection_id
                })
                && o.context.is_active()
                && o.pending.as_ref().is_none_or(TaskContext::is_active)
                && self.observation_available(id)
        })
    }

    pub(in crate::features) fn stop_plugin_observers(&mut self) {
        while let Some(id) = self.plugins.observers.keys().next().cloned() {
            self.stop_plugin_observer(&id, "ScreenLocked");
        }
    }

    pub(in crate::features) fn stop_plugin_observer(&mut self, id: &str, code: &str) {
        if let Some(mut o) = self.plugins.observers.remove(id) {
            if !o.ready {
                o.context.finish(failure(code));
                o.ready = true;
            }
            if let Some(task) = o.pending.take() {
                task.finish(failure(code));
            }
            if o.reader.is_some() {
                self.terminal.detach_script_output(
                    id.to_owned(),
                    o.stream,
                    StreamEndReason::Detached,
                );
            } else {
                self.session.resume_session_direct_output(id);
            }
        }
    }

    pub(super) fn dispatch_observer(
        &mut self,
        request: HostRequest,
        context: TaskContext,
        cx: &mut Context<Self>,
    ) -> TaskEvent {
        let session = request.session().expect("terminal request").clone();
        let id = &session.id;
        if matches!(request, HostRequest::TerminalObserve { .. }) {
            if self.plugin_observes_terminal(id) || !self.observation_available(id) {
                return failure("SessionBusy");
            }
            let token = format!("plugin-{}", uuid::Uuid::new_v4());
            let Some((lease, cancelled)) = context.reserve_observer(id, &token) else {
                return failure("ObserverLimit");
            };
            let Some(input) = self.session.input_instance(id) else {
                return failure("Disconnected");
            };
            if !self.session.begin_terminal_execution_boundary(id, &token) {
                return failure("Unavailable");
            }
            // Script operation IDs count up from zero. Reserve the high bit so
            // stale detach commands cannot affect a script's replacement stream.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 63);
            let stream = StreamId(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            self.plugins.observers.insert(
                id.clone(),
                Observer {
                    id: token,
                    stream,
                    input,
                    session: session.clone(),
                    context,
                    _lease: lease,
                    last_use: Instant::now(),
                    ready: false,
                    reader: None,
                    pending: None,
                },
            );
            let id = id.clone();
            cx.spawn(async move |this, cx| {
                let mut cancelled = cancelled.fuse();
                let mut delay = ATTACH_TIMEOUT;
                loop {
                    let tick = cx.background_executor().timer(delay).fuse();
                    futures::pin_mut!(tick);
                    let cancelled = futures::select_biased! {
                        _ = cancelled => true,
                        _ = tick => false,
                    };
                    let next = this.update(cx, |this, _| {
                        let o = this
                            .plugins
                            .observers
                            .get(&id)
                            .filter(|o| o.stream == stream)?;
                        let code = if cancelled || !this.observer_valid(&id) {
                            "Unavailable"
                        } else if !o.ready {
                            "Timeout"
                        } else if o.pending.is_some() {
                            return Some(IDLE);
                        } else if let Some(remaining) = IDLE.checked_sub(o.last_use.elapsed()) {
                            return Some(remaining);
                        } else {
                            "ObserverExpired"
                        };
                        this.stop_plugin_observer(&id, code);
                        None
                    });
                    let Ok(Some(remaining)) = next else {
                        break;
                    };
                    delay = remaining;
                }
            })
            .detach();
            return TaskEvent::Pending;
        }
        let Some(o) =
            self.plugins.observers.get(id).filter(|o| {
                o.session == session && o.context.instance_id() == context.instance_id()
            })
        else {
            return failure("InvalidCursor");
        };
        if let HostRequest::TerminalCloseObserver { observer_id, .. } = request {
            if o.id != observer_id {
                return failure("InvalidCursor");
            }
            self.stop_plugin_observer(id, "ObserverClosed");
            return TaskEvent::Completed {
                bytes: vec![],
                exit_code: None,
            };
        }
        if !self.observer_valid(id) {
            return failure("Unavailable");
        }
        let (cursor, pattern, limit, ms) = match request {
            HostRequest::TerminalReadSince {
                cursor, max_bytes, ..
            } => (cursor, None, max_bytes, 0),
            HostRequest::TerminalWait {
                cursor,
                max_bytes,
                pattern,
                timeout_ms,
                ..
            } if (1..=300_000).contains(&timeout_ms) => {
                (cursor, Some(pattern), max_bytes, timeout_ms)
            }
            _ => return failure("InvalidRequest"),
        };
        if cursor.observer_id != o.id || !o.ready {
            return failure("InvalidCursor");
        }
        if o.pending.is_some() {
            return failure("SessionBusy");
        }
        if !(4..=MAX_TASK_BYTES).contains(&(limit as usize)) {
            return failure("InvalidLimit");
        }
        let o = self.plugins.observers.get_mut(id).unwrap();
        let read = Read {
            cursor,
            pattern,
            limit: limit as usize,
            deadline: Instant::now() + Duration::from_millis(ms.into()),
        };
        if o.reader.as_mut().unwrap().try_send(read).is_err() {
            return failure("Unavailable");
        }
        o.pending = Some(context);
        TaskEvent::Pending
    }

    pub(in crate::features) fn is_plugin_boundary(&self, id: &str, token: &str) -> bool {
        self.plugins
            .observers
            .get(id)
            .is_some_and(|o| o.id == token && o.reader.is_none())
    }

    pub(in crate::features) fn plugin_output_boundary(
        &mut self,
        id: &str,
        token: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.is_plugin_boundary(id, token) {
            return;
        }
        if !self.observer_valid(id) {
            self.stop_plugin_observer(id, "Unavailable");
            return;
        }
        let o = self.plugins.observers.get_mut(id).unwrap();
        let stream = o.stream;
        let id = id.to_owned();
        let subscription = self.terminal.attach_script_output(id.clone(), stream);
        self.session.resume_session_direct_output(&id);
        let (sender, reads) = mpsc::channel(1);
        o.reader = Some(sender);
        // At most one read can be outstanding. No frame data passes through this channel.
        let (tx, mut rx) = mpsc::unbounded();
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(code) =
                    reader::run(stream, subscription, reads, tx.clone(), executor).await
                {
                    let _ = tx.unbounded_send(Response::End(code));
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Some(response) = rx.next().await {
                let handled = this.update(cx, |this, _| {
                    if this
                        .plugins
                        .observers
                        .get(&id)
                        .is_none_or(|o| o.stream != stream)
                    {
                        return false;
                    }
                    if let Response::End(code) = response {
                        this.stop_plugin_observer(&id, code);
                        return false;
                    }
                    if !this.observer_valid(&id) {
                        this.stop_plugin_observer(&id, "Unavailable");
                        return false;
                    }
                    let o = this.plugins.observers.get_mut(&id).unwrap();
                    o.last_use = Instant::now();
                    match response {
                        Response::Ready(offset) => {
                            o.ready = true;
                            let cursor = TerminalCursor {
                                observer_id: o.id.clone(),
                                offset,
                            };
                            o.context.finish(TaskEvent::Completed {
                                bytes: serde_json::to_vec(&cursor).unwrap(),
                                exit_code: None,
                            });
                        }
                        Response::Result(event) => {
                            if let Some(task) = o.pending.take() {
                                task.finish(event);
                            }
                        }
                        Response::End(_) => unreachable!(),
                    }
                    true
                });
                if !handled.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
