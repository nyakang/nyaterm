use std::sync::{Arc, Mutex};

use futures::{
    SinkExt, Stream,
    channel::{mpsc, oneshot},
    future::BoxFuture,
    stream::BoxStream,
};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers};
use nyaterm_automation_runtime::host::{
    AutomationError, ErrorKind, Host, HostRequest, HostResponse, RunEvent, SendInput,
    SessionConnection,
};
use nyaterm_core::automation::{
    SessionHandle,
    stream::{OutputStreamEvent, StreamId},
};
use nyaterm_core::{CredentialPromptKind, SecretBytes};
use nyaterm_store::{StoreDomain, store_request};

use super::ownership::unavailable;
use super::{
    DeferredDelivery, OutputDelivery, PendingKind, PendingSession, ScriptLease, ScriptTarget,
    ScriptWriteError,
};
use crate::features::NyaTermApp;
use crate::models::CredentialAutofillTarget;

pub(super) enum ScriptMessage {
    Request {
        task: u64,
        operation: u64,
        request: HostRequest,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
    },
    Event(RunEvent),
    Wake,
}

pub(super) struct DesktopScriptHost {
    pub sender: Mutex<mpsc::Sender<ScriptMessage>>,
    pub finished: Mutex<Option<oneshot::Sender<RunEvent>>>,
    pub logs: Arc<Mutex<super::ScriptLogBuffer>>,
    pub deliveries: Arc<Mutex<std::collections::HashMap<SessionHandle, Arc<OutputDelivery>>>>,
}

struct ScriptOutput {
    inner: BoxStream<'static, OutputStreamEvent>,
    delivery: Arc<OutputDelivery>,
}
impl Stream for ScriptOutput {
    type Item = OutputStreamEvent;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}
impl Drop for ScriptOutput {
    fn drop(&mut self) {
        self.delivery
            .dropped
            .store(true, std::sync::atomic::Ordering::Release);
    }
}
impl Host for DesktopScriptHost {
    fn request(
        &self,
        request: HostRequest,
    ) -> BoxFuture<'static, Result<HostResponse, AutomationError>> {
        self.request_for(0, 0, request)
    }
    fn request_for(
        &self,
        task: u64,
        operation: u64,
        request: HostRequest,
    ) -> BoxFuture<'static, Result<HostResponse, AutomationError>> {
        let mut sender = self.sender.lock().expect("script host channel").clone();
        let deliveries = self.deliveries.clone();
        Box::pin(async move {
            let (reply, receiver) = oneshot::channel();
            sender
                .send(ScriptMessage::Request {
                    task,
                    operation,
                    request,
                    reply,
                })
                .await
                .map_err(|_| unavailable())?;
            let result = receiver.await.map_err(|_| unavailable())?;
            if let Ok(HostResponse::Session(session)) = &result
                && let Some(delivery) = deliveries
                    .lock()
                    .expect("script deliveries")
                    .remove(&session.handle)
            {
                // No await separates acknowledgement from handing the response
                // back to the interpreter, which immediately owns the session.
                delivery
                    .received
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            result
        })
    }
    fn event(&self, event: RunEvent) {
        if matches!(event, RunEvent::Finished { .. }) {
            if let Some(sender) = self.finished.lock().expect("script completion").take() {
                let _ = sender.send(event);
            }
            return;
        }
        if let RunEvent::Log {
            task,
            location,
            message,
            truncated,
        } = event
        {
            self.logs
                .lock()
                .expect("script logs")
                .push(task, location, message, truncated);
            let _ = self
                .sender
                .lock()
                .expect("script host channel")
                .try_send(ScriptMessage::Wake);
            return;
        }
        // UI progress is lossy; host requests and worker completion are not.
        let _ = self
            .sender
            .lock()
            .expect("script host channel")
            .try_send(ScriptMessage::Event(event));
    }
}

impl NyaTermApp {
    pub(super) fn admit_script_request(
        &mut self,
        run: u64,
        task: u64,
        operation: u64,
        request: HostRequest,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
        cx: &mut Context<Self>,
    ) {
        if reply.is_canceled() {
            return;
        }
        let Some(active) = self.commands.scripts.active.get_mut(&run) else {
            let _ = reply.send(Err(unavailable()));
            return;
        };
        if operation != 0
            && active
                .operations
                .get(&task)
                .is_some_and(|previous| *previous >= operation)
        {
            let _ = reply.send(Err(unavailable()));
            return;
        }
        active.operations.insert(task, operation);
        self.dispatch_script_request(run, request, reply, cx);
    }

    pub(super) fn dispatch_script_request(
        &mut self,
        run: u64,
        request: HostRequest,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
        cx: &mut Context<Self>,
    ) {
        if reply.is_canceled() {
            return;
        }
        if !self.commands.scripts.active.contains_key(&run) || self.security.screen_locked() {
            let _ = reply.send(Err(unavailable()));
            return;
        }
        if self.commands.scripts.active[&run].control.is_paused()
            && !matches!(request, HostRequest::Release { .. })
        {
            self.commands
                .scripts
                .active
                .get_mut(&run)
                .expect("active run")
                .deferred
                .push_back(DeferredDelivery::Request { request, reply });
            return;
        }
        match request {
            HostRequest::Connect { alias } => {
                let target = self.commands.scripts.active[&run]
                    .bindings
                    .targets
                    .get(&alias)
                    .cloned();
                let Some(ScriptTarget::Saved { connection_id }) = target else {
                    let _ = reply.send(Err(AutomationError::new(
                        ErrorKind::Host,
                        "connect requires a saved connection binding",
                    )));
                    return;
                };
                let Some(connection) = self.commands.scripts.active[&run]
                    .connections
                    .get(&connection_id)
                    .cloned()
                else {
                    let _ = reply.send(Err(unavailable()));
                    return;
                };
                if self
                    .connection_state
                    .connection_by_id(&connection_id)
                    .is_none()
                {
                    let _ = reply.send(Err(unavailable()));
                    return;
                }
                if !matches!(
                    connection.config,
                    nyaterm_core::ConnectionType::Ssh { .. }
                        | nyaterm_core::ConnectionType::Telnet { .. }
                        | nyaterm_core::ConnectionType::Serial { .. }
                        | nyaterm_core::ConnectionType::LocalTerminal { .. }
                ) {
                    let _ = reply.send(Err(unavailable()));
                    return;
                }
                let operation = self.next_script_operation();
                self.commands.scripts.pending.insert(
                    operation,
                    PendingSession {
                        run,
                        reply,
                        handle: None,
                        kind: PendingKind::Attach,
                        created: true,
                        prepared: None,
                    },
                );
                self.start_script_saved_connection(connection, operation, cx);
            }
            HostRequest::Attach { alias } => {
                let target = self.commands.scripts.active[&run]
                    .bindings
                    .targets
                    .get(&alias)
                    .cloned();
                let Some(ScriptTarget::Existing {
                    session_id,
                    instance,
                }) = target
                else {
                    let _ = reply.send(Err(AutomationError::new(
                        ErrorKind::Host,
                        "attach requires an existing session binding",
                    )));
                    return;
                };
                let handle = SessionHandle {
                    id: session_id,
                    instance,
                };
                if self.session.input_instance(&handle.id) != Some(instance)
                    || !self.script_target_available(&handle.id)
                    || self.automation_owns_terminal(&handle.id)
                    || self.commands.staged.has_owner(&handle.id)
                    || self.mcp.capabilities.terminal_executions.busy(&handle.id)
                {
                    let _ = reply.send(Err(unavailable()));
                    return;
                }
                if self
                    .session
                    .manager()
                    .cancel_telnet_auto_login(&handle.id)
                    .is_err()
                {
                    let _ = reply.send(Err(unavailable()));
                    return;
                }
                let operation = self.next_script_operation();
                self.terminal.cancel_pending_automatic_input(&handle.id);
                self.commands.scripts.owners.insert(
                    handle.id.clone(),
                    ScriptLease {
                        run,
                        handle: handle.clone(),
                        stream: StreamId(operation),
                        created: false,
                        delivery: None,
                    },
                );
                self.commands.scripts.pending.insert(
                    operation,
                    PendingSession {
                        run,
                        reply,
                        handle: Some(handle.clone()),
                        kind: PendingKind::Attach,
                        created: false,
                        prepared: None,
                    },
                );
                self.arm_script_boundary(operation, &handle.id);
            }
            HostRequest::Send {
                session,
                input,
                enter,
            } => {
                if let Err(error) = self.validate_script_lease(run, &session) {
                    let _ = reply.send(Err(error));
                    return;
                }
                match input {
                    SendInput::Text(mut text) => {
                        if enter {
                            text.push('\r');
                        }
                        self.deliver_script_payload(
                            run,
                            session,
                            text.into_bytes().into(),
                            false,
                            reply,
                            std::time::Instant::now(),
                        );
                    }
                    SendInput::Secret(secret) => {
                        self.resolve_script_secret(run, session, &secret.alias, enter, reply, cx)
                    }
                }
            }
            HostRequest::SendKey { session, key } => {
                use nyaterm_core::terminal_macro::MacroKey;
                let key = match key.to_ascii_lowercase().replace(['_', '+'], "-").as_str() {
                    "enter" | "return" => Some(MacroKey::Enter),
                    "tab" => Some(MacroKey::Tab),
                    "escape" | "esc" => Some(MacroKey::Escape),
                    "ctrl-c" | "control-c" => Some(MacroKey::ControlC),
                    "ctrl-d" | "control-d" => Some(MacroKey::ControlD),
                    "backspace" => Some(MacroKey::Backspace),
                    "delete" => Some(MacroKey::Delete),
                    "up" => Some(MacroKey::Up),
                    "down" => Some(MacroKey::Down),
                    "left" => Some(MacroKey::Left),
                    "right" => Some(MacroKey::Right),
                    "home" => Some(MacroKey::Home),
                    "end" => Some(MacroKey::End),
                    _ => None,
                };
                let bytes = key.and_then(|key| {
                    self.terminal_key_bytes_for_event_for_session(
                        Some(&session.id),
                        &KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers {
                                    control: key.control(),
                                    ..Default::default()
                                },
                                key: key.key_name().into(),
                                key_char: None,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        },
                    )
                });
                if let Some(bytes) = bytes {
                    self.deliver_script_payload(
                        run,
                        session,
                        bytes.into(),
                        false,
                        reply,
                        std::time::Instant::now(),
                    );
                } else {
                    let _ = reply.send(Err(AutomationError::new(
                        ErrorKind::Host,
                        "Unsupported script key",
                    )));
                }
            }
            HostRequest::DiscardPending { session } => {
                if let Err(error) = self.validate_script_lease(run, &session) {
                    let _ = reply.send(Err(error));
                    return;
                }
                let operation = self.next_script_operation();
                self.commands.scripts.pending.insert(
                    operation,
                    PendingSession {
                        run,
                        reply,
                        handle: Some(session.clone()),
                        kind: PendingKind::Discard,
                        created: false,
                        prepared: None,
                    },
                );
                self.arm_script_boundary(operation, &session.id);
            }
            HostRequest::Disconnect { session } => {
                let result = self.validate_script_lease(run, &session);
                if result.is_ok() {
                    self.release_script_session(run, &session);
                    self.disconnect_session(session.id.clone(), cx);
                }
                let _ = reply.send(result.map(|_| HostResponse::Unit));
            }
            HostRequest::Release { session } => {
                self.release_script_session(run, &session);
                let _ = reply.send(Ok(HostResponse::Unit));
            }
        }
    }

    fn next_script_operation(&mut self) -> u64 {
        self.commands.scripts.next_operation = self
            .commands
            .scripts
            .next_operation
            .checked_add(1)
            .expect("script operation exhausted");
        self.commands.scripts.next_operation
    }

    fn arm_script_boundary(&mut self, operation: u64, session: &str) {
        let token = format!("nyascript-{operation}");
        if self
            .session
            .begin_terminal_execution_boundary(session, &token)
        {
            self.commands.scripts.boundaries.insert(token, operation);
        } else if let Some(pending) = self.commands.scripts.pending.remove(&operation) {
            if matches!(pending.kind, PendingKind::Attach)
                && let Some(handle) = pending.handle
            {
                self.release_script_session(pending.run, &handle);
            }
            let _ = pending.reply.send(Err(unavailable()));
        }
    }

    pub(in crate::features) fn is_script_output_boundary(&self, token: &str) -> bool {
        self.commands.scripts.boundaries.contains_key(token)
    }

    pub(in crate::features) fn script_output_boundary(
        &mut self,
        session: &str,
        token: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(operation) = self.commands.scripts.boundaries.remove(token) else {
            return;
        };
        let Some(pending) = self.commands.scripts.pending.get(&operation) else {
            return;
        };
        if pending
            .handle
            .as_ref()
            .is_none_or(|handle| handle.id != session)
        {
            return;
        }
        match pending.kind {
            PendingKind::Attach => self.finish_script_stream(operation, cx),
            PendingKind::Discard => {
                let Some(pending) = self.commands.scripts.pending.remove(&operation) else {
                    return;
                };
                let handle = pending.handle.expect("discard target");
                let Some(lease) = self.commands.scripts.owners.get(session) else {
                    let _ = pending.reply.send(Err(unavailable()));
                    return;
                };
                let ready = self
                    .terminal
                    .discard_script_output(session.to_owned(), lease.stream);
                self.session.resume_session_direct_output(session);
                cx.spawn(async move |this, cx| {
                    let result = ready.await;
                    let result = this
                        .update(cx, |this, _| {
                            this.validate_script_lease(pending.run, &handle)?;
                            result
                                .map_err(|_| unavailable())?
                                .map(HostResponse::Cursor)
                                .map_err(|_| unavailable())
                        })
                        .unwrap_or_else(|_| Err(unavailable()));
                    let _ = pending.reply.send(result);
                })
                .detach();
            }
        }
    }

    fn finish_script_stream(&mut self, operation: u64, cx: &mut Context<Self>) {
        let Some(mut pending) = self.commands.scripts.pending.remove(&operation) else {
            return;
        };
        let Some(handle) = pending.handle else {
            let _ = pending.reply.send(Err(unavailable()));
            return;
        };
        if pending.reply.is_canceled() {
            self.cleanup_script_session_delivery(pending.run, &handle, pending.created, cx);
            return;
        }
        let subscription = pending.prepared.take().unwrap_or_else(|| {
            self.terminal
                .attach_script_output(handle.id.clone(), StreamId(operation))
        });
        self.session.resume_session_direct_output(&handle.id);
        cx.spawn(async move |this, cx| {
            let ready = subscription.ready.await;
            let _ = this.update(cx, |this, cx| {
                let delivery = Arc::new(OutputDelivery::default());
                if let Some(lease) = this
                    .commands
                    .scripts
                    .owners
                    .get_mut(&handle.id)
                    .filter(|lease| lease.run == pending.run && lease.handle == handle)
                {
                    lease.delivery = Some(delivery.clone());
                }
                if let Some(active) = this.commands.scripts.active.get(&pending.run) {
                    active
                        .deliveries
                        .lock()
                        .expect("script deliveries")
                        .insert(handle.clone(), delivery.clone());
                }
                let result = this
                    .validate_script_lease(pending.run, &handle)
                    .and_then(|()| ready.map_err(|_| unavailable())?.map_err(|_| unavailable()))
                    .map(|_| {
                        HostResponse::Session(SessionConnection {
                            handle: handle.clone(),
                            output: Box::pin(ScriptOutput {
                                inner: Box::pin(subscription.output),
                                delivery,
                            }),
                        })
                    });
                let failed = result.is_err();
                if pending.reply.send(result).is_err() || failed {
                    this.cleanup_script_session_delivery(pending.run, &handle, pending.created, cx);
                }
            });
        })
        .detach();
    }

    fn cleanup_script_session_delivery(
        &mut self,
        run: u64,
        handle: &SessionHandle,
        created: bool,
        cx: &mut Context<Self>,
    ) {
        self.release_script_session(run, handle);
        if created && self.session.input_instance(&handle.id) == Some(handle.instance) {
            self.disconnect_session(handle.id.clone(), cx);
        }
    }

    pub(in crate::features) fn bind_script_start(&mut self, operation: u64, request_id: String) {
        self.commands.scripts.starts.insert(request_id, operation);
    }

    pub(in crate::features) fn script_start_cancelled(&self, request: &str) -> bool {
        self.commands
            .scripts
            .starts
            .get(request)
            .is_some_and(|operation| {
                self.commands
                    .scripts
                    .pending
                    .get(operation)
                    .is_none_or(|pending| pending.reply.is_canceled())
            })
    }

    pub(in crate::features) fn prepare_script_start_stream(
        &mut self,
        request: &str,
        session: &str,
        encoding: &str,
    ) {
        let Some(operation) = self.commands.scripts.starts.get(request).copied() else {
            return;
        };
        let scrollback = self.terminal_scrollback_line_limit();
        self.terminal
            .ensure_script_output(session, encoding, scrollback);
        let subscription = self
            .terminal
            .attach_script_output(session.to_owned(), StreamId(operation));
        if let Some(pending) = self.commands.scripts.pending.get_mut(&operation) {
            pending.prepared = Some(subscription);
        }
    }

    pub(in crate::features) fn complete_script_start(
        &mut self,
        request: &str,
        session: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(operation) = self.commands.scripts.starts.remove(request) else {
            return;
        };
        let Some(session) = session else {
            self.fail_script_start_operation(operation);
            return;
        };
        let Some(instance) = self.session.input_instance(session) else {
            self.fail_script_start_operation(operation);
            return;
        };
        let Some(pending) = self.commands.scripts.pending.get_mut(&operation) else {
            return;
        };
        let handle = SessionHandle {
            id: session.to_owned(),
            instance,
        };
        pending.handle = Some(handle.clone());
        self.terminal.cancel_pending_automatic_input(session);
        self.commands.scripts.owners.insert(
            session.to_owned(),
            ScriptLease {
                run: pending.run,
                handle,
                stream: StreamId(operation),
                created: true,
                delivery: None,
            },
        );
        self.finish_script_stream(operation, cx);
    }

    pub(in crate::features) fn fail_script_start_operation(&mut self, operation: u64) {
        if let Some(pending) = self.commands.scripts.pending.remove(&operation) {
            let _ = pending.reply.send(Err(unavailable()));
        }
    }

    fn resolve_script_secret(
        &mut self,
        run: u64,
        session: SessionHandle,
        alias: &str,
        enter: bool,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
        cx: &mut Context<Self>,
    ) {
        let active = &self.commands.scripts.active[&run];
        if !self.security.secrets_unlocked()
            || active.access_stamp != self.credential_access_stamp()
        {
            let _ = reply.send(Err(unavailable()));
            return;
        }
        let Some(target) = active.bindings.secrets.get(alias).cloned() else {
            let _ = reply.send(Err(unavailable()));
            return;
        };
        if let CredentialAutofillTarget::Otp(otp) = target {
            let result: Option<nyaterm_core::SecretBytes> = self
                .session
                .prompt_otp_provider()
                .preview_otp_code(&otp.id)
                .ok()
                .flatten()
                .map(|preview| preview.code.into_bytes().into());
            if let Some(mut value) = result {
                if enter {
                    value.expose_secret_mut().push(b'\r');
                }
                self.deliver_script_payload(
                    run,
                    session,
                    value,
                    true,
                    reply,
                    std::time::Instant::now(),
                );
            } else {
                let _ = reply.send(Err(unavailable()));
            }
            return;
        }
        let CredentialAutofillTarget::Vault(expected) = target else {
            let _ = reply.send(Err(unavailable()));
            return;
        };
        self.submit_store_request(
            0,
            store_request(StoreDomain::Security, move |store| {
                store.resolve_credential_input(&expected, CredentialPromptKind::Password)
            }),
            move |this, event, _| match event.outcome {
                Ok(Some(mut value)) => {
                    if enter {
                        value.expose_secret_mut().push('\r');
                    }
                    this.deliver_script_payload(
                        run,
                        session,
                        value.into_secret().into_bytes().into(),
                        true,
                        reply,
                        std::time::Instant::now(),
                    );
                }
                _ => {
                    let _ = reply.send(Err(unavailable()));
                }
            },
            cx,
        );
    }

    pub(super) fn deliver_script_payload(
        &mut self,
        run: u64,
        session: SessionHandle,
        bytes: SecretBytes,
        sensitive: bool,
        reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
        started: std::time::Instant,
    ) {
        if reply.is_canceled() {
            return;
        }
        if let Err(error) = self.validate_script_lease(run, &session) {
            let _ = reply.send(Err(error));
            return;
        }
        let active = &self.commands.scripts.active[&run];
        if sensitive
            && (!self.security.secrets_unlocked()
                || active.access_stamp != self.credential_access_stamp())
        {
            let _ = reply.send(Err(unavailable()));
            return;
        }
        let paused = active.control.is_paused();
        if !paused {
            match self.write_script_input(run, &session, bytes.expose_secret(), sensitive) {
                Ok(()) => {
                    let _ = reply.send(Ok(HostResponse::Unit));
                    return;
                }
                Err(ScriptWriteError::Unavailable(error)) => {
                    let _ = reply.send(Err(error));
                    return;
                }
                Err(ScriptWriteError::Backpressure)
                    if started.elapsed() >= std::time::Duration::from_secs(10) =>
                {
                    let _ = reply.send(Err(AutomationError::new(
                        ErrorKind::Timeout,
                        "Terminal input remained busy",
                    )));
                    return;
                }
                Err(ScriptWriteError::Backpressure) => {}
            }
        }
        // Transport backpressure rejects the complete write, so only that case
        // can retry. Pausing retains plaintext solely in this zeroizing host buffer.
        self.commands
            .scripts
            .active
            .get_mut(&run)
            .expect("active run")
            .deferred
            .push_back(DeferredDelivery::Payload {
                session,
                bytes,
                sensitive,
                reply,
                started: if paused {
                    std::time::Instant::now()
                } else {
                    started
                },
            });
    }

    pub(super) fn drain_script_deliveries(&mut self, run: u64, cx: &mut Context<Self>) {
        let abandoned: Vec<_> = self
            .commands
            .scripts
            .owners
            .values()
            .filter(|lease| lease.run == run)
            .filter_map(|lease| {
                lease.delivery.as_ref().and_then(|delivery| {
                    delivery
                        .dropped
                        .load(std::sync::atomic::Ordering::Acquire)
                        .then(|| {
                            (
                                lease.handle.clone(),
                                lease.created
                                    && !delivery
                                        .received
                                        .load(std::sync::atomic::Ordering::Acquire),
                            )
                        })
                })
            })
            .collect();
        for (handle, close) in abandoned {
            self.cleanup_script_session_delivery(run, &handle, close, cx);
        }
        let cancelled: Vec<_> = self
            .commands
            .scripts
            .pending
            .iter()
            .filter(|(_, pending)| pending.run == run && pending.reply.is_canceled())
            .map(|(operation, _)| *operation)
            .collect();
        for operation in cancelled {
            if let Some(pending) = self.commands.scripts.pending.remove(&operation)
                && let Some(handle) = pending.handle
            {
                match pending.kind {
                    PendingKind::Attach => {
                        self.cleanup_script_session_delivery(run, &handle, pending.created, cx)
                    }
                    PendingKind::Discard => self.session.resume_session_direct_output(&handle.id),
                }
            }
            self.commands
                .scripts
                .boundaries
                .retain(|_, value| *value != operation);
            let starts: Vec<_> = self
                .commands
                .scripts
                .starts
                .iter()
                .filter(|(_, value)| **value == operation)
                .map(|(request, _)| request.clone())
                .collect();
            for request in starts {
                self.close_pending_session_start(request, cx);
            }
        }
        let Some(active) = self.commands.scripts.active.get_mut(&run) else {
            return;
        };
        active.deferred.retain(|delivery| match delivery {
            DeferredDelivery::Request { reply, .. } | DeferredDelivery::Payload { reply, .. } => {
                !reply.is_canceled()
            }
        });
        if active.control.is_paused() {
            for delivery in &mut active.deferred {
                if let DeferredDelivery::Payload { started, .. } = delivery {
                    *started = std::time::Instant::now();
                }
            }
            return;
        }
        let pending = std::mem::take(&mut active.deferred);
        for delivery in pending {
            match delivery {
                DeferredDelivery::Request { request, reply } => {
                    self.dispatch_script_request(run, request, reply, cx)
                }
                DeferredDelivery::Payload {
                    session,
                    bytes,
                    sensitive,
                    reply,
                    started,
                } => self.deliver_script_payload(run, session, bytes, sensitive, reply, started),
            }
        }
    }
}
