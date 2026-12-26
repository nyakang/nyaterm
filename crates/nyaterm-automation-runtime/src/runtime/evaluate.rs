use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use futures::{FutureExt, future::BoxFuture};
use nyaterm_core::automation::{SecretRef, SessionHandle};

use super::{
    RunControl, Shared,
    session::{Session, SessionPermit, State},
    value::{Allocation, Value, type_error},
};
use crate::expect::{Pattern, Patterns};
use crate::host::{
    AutomationError, ErrorKind, HostRequest, HostResponse, RunEvent, RunStatus, SendInput,
};
use crate::syntax::{Binary, Block, Expr, ExprKind, SourceLocation, StatementKind, Unary};

pub(super) struct Task {
    id: u64,
    shared: Arc<Shared>,
    local: RunControl,
    scopes: Vec<BTreeMap<String, Value>>,
    scope_memory: Vec<Vec<Allocation>>,
    sessions: BTreeMap<SessionHandle, Session>,
    children: BTreeMap<u64, Child>,
    location: SourceLocation,
    last_report: Option<Instant>,
}
struct Child {
    control: RunControl,
    join: tokio::task::JoinHandle<Result<Value, AutomationError>>,
}
enum Flow {
    Next,
    Break,
    Continue,
    Return(Value),
}
impl Task {
    pub fn new(
        id: u64,
        shared: Arc<Shared>,
        local: RunControl,
        captured: BTreeMap<String, Value>,
    ) -> Result<Self, AutomationError> {
        let allocations = captured
            .keys()
            .map(|name| {
                shared
                    .memory
                    .allocate(name.len() + std::mem::size_of::<Value>() + 64)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            id,
            shared,
            local,
            scopes: vec![captured],
            scope_memory: vec![allocations],
            sessions: BTreeMap::new(),
            children: BTreeMap::new(),
            location: SourceLocation { line: 1, column: 1 },
            last_report: None,
        })
    }

    fn push_scope(&mut self, values: BTreeMap<String, Value>) -> Result<(), AutomationError> {
        let allocations = values
            .keys()
            .map(|name| {
                self.shared
                    .memory
                    .allocate(name.len() + std::mem::size_of::<Value>() + 64)
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.scopes.push(values);
        self.scope_memory.push(allocations);
        Ok(())
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.scope_memory.pop();
    }

    fn declare(&mut self, name: String, value: Value) -> Result<(), AutomationError> {
        let allocation = self
            .shared
            .memory
            .allocate(name.len() + std::mem::size_of::<Value>() + 64)?;
        self.scope_memory
            .last_mut()
            .expect("active scope")
            .push(allocation);
        self.scopes
            .last_mut()
            .expect("active scope")
            .insert(name, value);
        Ok(())
    }
    pub fn execute<'a>(
        &'a mut self,
        block: &'a Block,
    ) -> BoxFuture<'a, Result<Value, AutomationError>> {
        async move {
            self.shared.host.event(RunEvent::Task {
                task: self.id,
                status: RunStatus::Running,
            });
            let mut result = self.block(block).await.and_then(|flow| match flow {
                Flow::Return(value) if value.handles() => Err(type_error()),
                Flow::Return(value) => Ok(value),
                _ => Ok(Value::Unit),
            });
            if result.is_err() {
                for child in self.children.values() {
                    child.control.cancel();
                }
            }
            let ids: Vec<_> = self.children.keys().copied().collect();
            for id in ids {
                let _ = self.join_child(id).await;
            }
            if result.is_ok()
                && let Err(error) = self.cancelled()
            {
                result = Err(error);
            }
            let mut sessions = std::mem::take(&mut self.sessions);
            let mut releases = Vec::new();
            for session in sessions.values_mut() {
                session.state.closing.store(true, Ordering::Release);
                session.pump.abort();
                let _ = (&mut session.pump).await;
                self.shared
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&session.handle);
                let operation = self.shared.next_operation.fetch_add(1, Ordering::Relaxed);
                releases.push(self.shared.host.request_for(
                    self.id,
                    operation,
                    HostRequest::Release {
                        session: session.handle.clone(),
                    },
                ));
            }
            let _ =
                tokio::time::timeout(Duration::from_secs(2), futures::future::join_all(releases))
                    .await;
            drop(sessions);
            if result.is_ok()
                && let Err(error) = self.cancelled()
            {
                result = Err(error);
            }
            let result = result.map_err(|error| self.positioned(error));
            let status = match &result {
                Ok(_) => RunStatus::Succeeded,
                Err(error) if error.kind == ErrorKind::Cancelled => RunStatus::Cancelled,
                _ => RunStatus::Failed,
            };
            self.shared.host.event(RunEvent::Task {
                task: self.id,
                status,
            });
            result
        }
        .boxed()
    }
    fn positioned(&self, error: AutomationError) -> AutomationError {
        error.located(self.id, self.location)
    }
    async fn checkpoint(&mut self) -> Result<(), AutomationError> {
        let instructions = self.shared.instructions.fetch_add(1, Ordering::AcqRel);
        if instructions >= self.shared.options.max_instructions {
            return Err(self.positioned(AutomationError::new(
                ErrorKind::Limit,
                "Instruction budget exhausted",
            )));
        }
        if instructions.is_multiple_of(256) {
            tokio::task::yield_now().await;
        }
        self.active().await
    }
    fn cancelled(&self) -> Result<(), AutomationError> {
        if let Some(error) = self.shared.failure() {
            return Err(self.positioned(error));
        }
        if self.local.is_cancelled() || self.shared.control.is_cancelled() {
            return Err(self.positioned(AutomationError::new(
                ErrorKind::Cancelled,
                "Automation cancelled",
            )));
        }
        Ok(())
    }
    async fn active(&mut self) -> Result<(), AutomationError> {
        let mut reported = false;
        loop {
            let root = self.shared.control.state.notify.notified();
            let local = self.local.state.notify.notified();
            let failed = self.shared.changed.notified();
            self.cancelled()?;
            if !self.shared.control.is_paused() {
                if reported && self.id == 0 {
                    self.shared.host.event(RunEvent::Status(RunStatus::Running));
                }
                return Ok(());
            }
            if !reported {
                if self.id == 0 {
                    self.shared.host.event(RunEvent::Status(RunStatus::Paused));
                }
                reported = true;
            }
            tokio::select! {_=root=>{},_=local=>{},_=failed=>{}}
        }
    }
    fn report(&mut self) {
        if self
            .last_report
            .is_none_or(|reported| reported.elapsed() >= Duration::from_millis(50))
        {
            self.shared.host.event(RunEvent::Location {
                task: self.id,
                line: self.location.line,
                column: self.location.column,
            });
            self.last_report = Some(Instant::now());
        }
    }
    async fn host(&mut self, request: HostRequest) -> Result<HostResponse, AutomationError> {
        self.active().await?;
        self.report();
        let operation = self.shared.next_operation.fetch_add(1, Ordering::Relaxed);
        let mut future = self.shared.host.request_for(self.id, operation, request);
        loop {
            let root = self.shared.control.state.notify.notified();
            let local = self.local.state.notify.notified();
            let failed = self.shared.changed.notified();
            self.cancelled()?;
            tokio::select! {result=&mut future=>return result.map_err(|error|self.positioned(error)),_=root=>{},_=local=>{},_=failed=>{}}
        }
    }
    async fn tick(&mut self, output: Option<&Arc<State>>) -> Result<(), AutomationError> {
        self.cancelled()?;
        let root = self.shared.control.state.notify.notified();
        let local = self.local.state.notify.notified();
        let failed = self.shared.changed.notified();
        if let Some(output) = output {
            tokio::select! {_=root=>{},_=local=>{},_=failed=>{},_=output.changed.notified()=>{},_=tokio::time::sleep(Duration::from_millis(25))=>{}}
        } else {
            tokio::select! {_=root=>{},_=local=>{},_=failed=>{},_=tokio::time::sleep(Duration::from_millis(25))=>{}}
        }
        Ok(())
    }
    fn get(&self, name: &str) -> Result<Value, AutomationError> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
            .ok_or_else(type_error)
    }
    fn assign(&mut self, name: &str, value: Value) -> Result<(), AutomationError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(current) = scope.get_mut(name) {
                *current = value;
                return Ok(());
            }
        }
        Err(type_error())
    }
    fn block<'a>(&'a mut self, block: &'a Block) -> BoxFuture<'a, Result<Flow, AutomationError>> {
        async move {
            self.push_scope(BTreeMap::new())?;
            let existing: BTreeSet<_> = self.children.keys().copied().collect();
            let mut result = Ok(Flow::Next);
            for statement in block {
                self.location = statement.location;
                if let Err(error) = self.checkpoint().await {
                    result = Err(error);
                    break;
                }
                self.report();
                let next = async {
                    match &statement.kind {
                        StatementKind::Let(name, expr) => {
                            let value = self.expr(expr).await?;
                            self.declare(name.clone(), value)?;
                            Ok(Flow::Next)
                        }
                        StatementKind::Assign(name, expr) => {
                            let value = self.expr(expr).await?;
                            self.assign(name, value)?;
                            Ok(Flow::Next)
                        }
                        StatementKind::Expression(expr) => {
                            self.expr(expr).await?;
                            Ok(Flow::Next)
                        }
                        StatementKind::If(condition, body, alternative) => {
                            if self.expr(condition).await?.boolean()? {
                                self.block(body).await
                            } else {
                                self.block(alternative).await
                            }
                        }
                        StatementKind::While(condition, body) => {
                            loop {
                                if !self.expr(condition).await?.boolean()? {
                                    break;
                                }
                                match self.block(body).await? {
                                    Flow::Break => break,
                                    Flow::Return(value) => return Ok(Flow::Return(value)),
                                    _ => {}
                                }
                            }
                            Ok(Flow::Next)
                        }
                        StatementKind::For(name, values, body) => {
                            let values = self.expr(values).await?;
                            let Value::List(list) = values else {
                                return Err(type_error());
                            };
                            for value in &list.values {
                                self.push_scope(BTreeMap::from([(name.clone(), value.clone())]))?;
                                let flow = self.block(body).await;
                                self.pop_scope();
                                match flow? {
                                    Flow::Break => break,
                                    Flow::Return(value) => return Ok(Flow::Return(value)),
                                    _ => {}
                                }
                            }
                            Ok(Flow::Next)
                        }
                        StatementKind::Break => Ok(Flow::Break),
                        StatementKind::Continue => Ok(Flow::Continue),
                        StatementKind::Return(expr) => Ok(Flow::Return(if let Some(expr) = expr {
                            self.expr(expr).await?
                        } else {
                            Value::Unit
                        })),
                        StatementKind::Try(body, name, handler) => match self.block(body).await {
                            Err(error) if !error.fatal() => {
                                self.push_scope(BTreeMap::from([(
                                    name.clone(),
                                    Value::error(error, &self.shared.memory)?,
                                )]))?;
                                let result = self.block(handler).await;
                                self.pop_scope();
                                result
                            }
                            other => other,
                        },
                    }
                }
                .await;
                match next {
                    Ok(Flow::Next) => {}
                    other => {
                        result = other;
                        break;
                    }
                }
            }
            let children: Vec<_> = self
                .children
                .keys()
                .filter(|id| !existing.contains(id))
                .copied()
                .collect();
            if result.is_err() {
                for id in &children {
                    if let Some(child) = self.children.get(id) {
                        child.control.cancel();
                    }
                }
            }
            for id in children {
                if let Err(error) = self.join_child(id).await {
                    if result.is_ok() {
                        result = Err(error);
                    }
                    for child in self.children.values() {
                        child.control.cancel();
                    }
                }
            }
            self.pop_scope();
            result.map_err(|error| self.positioned(error))
        }
        .boxed()
    }
    fn expr<'a>(&'a mut self, expr: &'a Expr) -> BoxFuture<'a, Result<Value, AutomationError>> {
        async move {
            self.location = expr.location;
            self.checkpoint().await?;
            let result = match &expr.kind {
                ExprKind::String(value) => Value::string(value.clone(), &self.shared.memory),
                ExprKind::Integer(value) => Ok(Value::Integer(*value)),
                ExprKind::Bool(value) => Ok(Value::Bool(*value)),
                ExprKind::Variable(name) => self.get(name),
                ExprKind::List(values) => {
                    let mut output = Vec::new();
                    for value in values {
                        output.push(self.expr(value).await?);
                    }
                    Value::list(output, &self.shared.memory)
                }
                ExprKind::Unary(operation, value) => {
                    let value = self.expr(value).await?;
                    match operation {
                        Unary::Not => Ok(Value::Bool(!value.boolean()?)),
                        Unary::Negate => Ok(Value::Integer(
                            value.integer()?.checked_neg().ok_or_else(arithmetic)?,
                        )),
                    }
                }
                ExprKind::Binary(left, operation, right) => {
                    let left = self.expr(left).await?;
                    match operation {
                        Binary::And if !left.boolean()? => Ok(Value::Bool(false)),
                        Binary::Or if left.boolean()? => Ok(Value::Bool(true)),
                        _ => {
                            let right = self.expr(right).await?;
                            self.binary(left, *operation, right)
                        }
                    }
                }
                ExprKind::Field(base, field) => {
                    let base = self.expr(base).await?;
                    match (base, field.as_str()) {
                        (Value::Match(value), "index") => {
                            Ok(Value::Integer(value.result.index as i64))
                        }
                        (Value::Match(value), "text") => {
                            Value::string(value.result.text.clone(), &self.shared.memory)
                        }
                        (Value::Match(value), "groups") => {
                            let groups = value
                                .result
                                .groups
                                .iter()
                                .map(|group| Value::string(group.clone(), &self.shared.memory))
                                .collect::<Result<Vec<_>, _>>()?;
                            Value::list(groups, &self.shared.memory)
                        }
                        (Value::Error(error), "kind") => {
                            Value::string(format!("{:?}", error.error.kind), &self.shared.memory)
                        }
                        (Value::Error(error), "message") => {
                            Value::string(error.error.message.clone(), &self.shared.memory)
                        }
                        _ => Err(type_error()),
                    }
                }
                ExprKind::Index(base, index) => {
                    let base = self.expr(base).await?;
                    let index = self.expr(index).await?.integer()?;
                    let Value::List(values) = base else {
                        return Err(type_error());
                    };
                    usize::try_from(index)
                        .ok()
                        .and_then(|index| values.values.get(index).cloned())
                        .ok_or_else(|| {
                            AutomationError::new(ErrorKind::Type, "List index is out of bounds")
                        })
                }
                ExprKind::Call(name, args, compiled) => {
                    let mut values = Vec::new();
                    for argument in args {
                        values.push(self.expr(argument).await?);
                    }
                    self.location = expr.location;
                    self.call(name, values, compiled.clone()).await
                }
                ExprKind::Spawn(body) => self.spawn(body.clone()),
            };
            result.map_err(|error| self.positioned(error))
        }
        .boxed()
    }
    fn binary(
        &self,
        left: Value,
        operation: Binary,
        right: Value,
    ) -> Result<Value, AutomationError> {
        match operation {
            Binary::Equal => Ok(Value::Bool(left.equal(&right)?)),
            Binary::NotEqual => Ok(Value::Bool(!left.equal(&right)?)),
            Binary::And => Ok(Value::Bool(left.boolean()? && right.boolean()?)),
            Binary::Or => Ok(Value::Bool(left.boolean()? || right.boolean()?)),
            Binary::Add if matches!(left, Value::String(_)) => {
                let left = left.text()?;
                let right = right.text()?;
                if left.len().saturating_add(right.len()) > self.shared.options.max_value_bytes {
                    return Err(AutomationError::new(
                        ErrorKind::Limit,
                        "String size limit exceeded",
                    ));
                }
                Value::string(format!("{left}{right}"), &self.shared.memory)
            }
            Binary::Less => Ok(Value::Bool(left.integer()? < right.integer()?)),
            Binary::LessEqual => Ok(Value::Bool(left.integer()? <= right.integer()?)),
            Binary::Greater => Ok(Value::Bool(left.integer()? > right.integer()?)),
            Binary::GreaterEqual => Ok(Value::Bool(left.integer()? >= right.integer()?)),
            _ => {
                let left = left.integer()?;
                let right = right.integer()?;
                let value = match operation {
                    Binary::Add => left.checked_add(right),
                    Binary::Subtract => left.checked_sub(right),
                    Binary::Multiply => left.checked_mul(right),
                    Binary::Divide => left.checked_div(right),
                    Binary::Remainder => left.checked_rem(right),
                    _ => None,
                }
                .ok_or_else(arithmetic)?;
                Ok(Value::Integer(value))
            }
        }
    }
    fn spawn(&mut self, body: Block) -> Result<Value, AutomationError> {
        self.shared
            .tasks
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < self.shared.options.max_tasks).then_some(count + 1)
            })
            .map_err(|_| {
                AutomationError::new(ErrorKind::Limit, "Concurrent task limit exceeded")
            })?;
        let mut captured = BTreeMap::new();
        for scope in &self.scopes {
            for (name, value) in scope {
                if !value.handles() {
                    captured.insert(name.clone(), value.clone());
                }
            }
        }
        let id = self.shared.next_task.fetch_add(1, Ordering::Relaxed);
        let control = RunControl::default();
        let child_control = control.clone();
        let shared = self.shared.clone();
        let origin = self.location;
        let join = tokio::spawn(async move {
            let result = match Task::new(id, shared.clone(), child_control, captured) {
                Ok(mut task) => task.execute(&body).await,
                Err(error) => Err(error.located(id, origin)),
            };
            shared.tasks.fetch_sub(1, Ordering::AcqRel);
            if let Err(error) = &result
                && error.kind != ErrorKind::Cancelled
            {
                shared.fail(error.clone());
            }
            result
        });
        self.children.insert(id, Child { control, join });
        Ok(Value::Task(id))
    }
    async fn join_child(&mut self, id: u64) -> Result<Value, AutomationError> {
        let Some(mut child) = self.children.remove(&id) else {
            return Err(AutomationError::new(
                ErrorKind::Type,
                "Task has already been joined or is not owned by this scope",
            ));
        };
        loop {
            if self.cancelled().is_err() {
                child.control.cancel();
            }
            tokio::select! {result=&mut child.join=>{return match result{Ok(Err(error))if error.kind==ErrorKind::Cancelled&&child.control.is_cancelled()=>Ok(Value::Unit),Ok(result)=>result,Err(_)=>Err(AutomationError::new(ErrorKind::Failed,"Child task failed"))};},_=self.shared.control.state.notify.notified()=>{},_=self.local.state.notify.notified()=>{},_=self.shared.changed.notified()=>{}}
        }
    }
    fn session(&self, handle: &SessionHandle) -> Result<Arc<State>, AutomationError> {
        self.sessions
            .get(handle)
            .map(|session| session.state.clone())
            .ok_or_else(|| {
                AutomationError::new(ErrorKind::Disconnected, "Session is not owned by this task")
            })
    }
    async fn call(
        &mut self,
        name: &str,
        args: Vec<Value>,
        compiled: Option<Arc<Patterns>>,
    ) -> Result<Value, AutomationError> {
        match name {
            "connect" | "attach" => {
                let permit = SessionPermit::reserve(self.shared.clone())?;
                let alias = args[0].text()?.to_owned();
                let response = self
                    .host(if name == "connect" {
                        HostRequest::Connect { alias }
                    } else {
                        HostRequest::Attach { alias }
                    })
                    .await?;
                let HostResponse::Session(connection) = response else {
                    return Err(host_reply());
                };
                let handle = connection.handle.clone();
                {
                    let mut owners = self
                        .shared
                        .sessions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if owners.contains_key(&handle) {
                        return Err(AutomationError::new(
                            ErrorKind::Host,
                            "Session is already owned by another task",
                        ));
                    }
                    owners.insert(handle.clone(), self.id);
                }
                let session = Session::start(
                    connection,
                    self.shared.clone(),
                    permit,
                    self.id,
                    self.location,
                );
                let state = session.state.clone();
                self.sessions.insert(handle.clone(), session);
                while !state.ready() {
                    if let Some(error) = state.error() {
                        return Err(error);
                    }
                    self.tick(Some(&state)).await?;
                }
                self.shared.host.event(RunEvent::Session {
                    task: self.id,
                    session: handle.clone(),
                });
                Ok(Value::Session(handle))
            }
            "send" | "sendln" => {
                let session = args[0].session()?;
                let state = self.session(&session)?;
                if let Some(error) = state.error() {
                    return Err(error);
                }
                let input = match &args[1] {
                    Value::String(text) => SendInput::Text(text.value.clone()),
                    Value::Secret(secret) => SendInput::Secret((**secret).clone()),
                    _ => return Err(type_error()),
                };
                expect_unit(
                    self.host(HostRequest::Send {
                        session,
                        input,
                        enter: name == "sendln",
                    })
                    .await?,
                )?;
                Ok(Value::Unit)
            }
            "send_key" => {
                let session = args[0].session()?;
                let state = self.session(&session)?;
                if let Some(error) = state.error() {
                    return Err(error);
                }
                let key = args[1].text()?.to_owned();
                crate::builtins::terminal_key(&key)?;
                expect_unit(self.host(HostRequest::SendKey { session, key }).await?)?;
                Ok(Value::Unit)
            }
            "disconnect" => {
                let session = args[0].session()?;
                let state = self.session(&session)?;
                state.closing.store(true, Ordering::Release);
                expect_unit(
                    self.host(HostRequest::Disconnect {
                        session: session.clone(),
                    })
                    .await?,
                )?;
                if let Some(session) = self.sessions.remove(&session) {
                    session.pump.abort();
                    let _ = session.pump.await;
                    self.shared
                        .sessions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&session.handle);
                }
                Ok(Value::Unit)
            }
            "discard_pending" => {
                let session = args[0].session()?;
                let state = self.session(&session)?;
                let HostResponse::Cursor(cursor) =
                    self.host(HostRequest::DiscardPending { session }).await?
                else {
                    return Err(host_reply());
                };
                while !state.discard(cursor)? {
                    self.tick(Some(&state)).await?;
                }
                Ok(Value::Unit)
            }
            "wait" | "wait_regex" | "wait_any" => {
                let session = args[0].session()?;
                let state = self.session(&session)?;
                let patterns = if name == "wait_any" {
                    let Value::List(list) = &args[1] else {
                        return Err(type_error());
                    };
                    let values = list
                        .values
                        .iter()
                        .map(|value| {
                            if let Value::Pattern(pattern) = value {
                                Ok(pattern.compiled.as_ref())
                            } else {
                                Err(type_error())
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    if let Some(compiled) = compiled.as_ref() {
                        (**compiled).clone()
                    } else {
                        Patterns::combine(&values)?
                    }
                } else {
                    match compiled {
                        Some(compiled) => (*compiled).clone(),
                        None => {
                            let pattern = if name == "wait" {
                                Pattern::Text(args[1].text()?.to_owned())
                            } else {
                                Pattern::Regex(args[1].text()?.to_owned())
                            };
                            Patterns::new(std::slice::from_ref(&pattern))?
                        }
                    }
                };
                let timeout = if args.len() == 3 {
                    duration(&args[2])?
                } else {
                    Duration::from_secs(30)
                };
                let deadline = self.shared.control.elapsed() + timeout;
                self.last_report = None;
                self.report();
                self.shared.host.event(RunEvent::Waiting {
                    task: self.id,
                    session: Some(session),
                });
                let mut checked_cursor = None;
                loop {
                    self.active().await?;
                    if let Some(error) = state.error() {
                        return Err(error);
                    }
                    let cursor = state.received_cursor();
                    if checked_cursor != Some(cursor) {
                        checked_cursor = Some(cursor);
                        if let Some(result) = state.matched(&patterns)? {
                            return Value::matched(result, &self.shared.memory);
                        }
                    }
                    if self.shared.control.elapsed() >= deadline {
                        return Err(AutomationError::new(ErrorKind::Timeout, "Wait timed out"));
                    }
                    self.tick(Some(&state)).await?;
                }
            }
            "text" | "regex" => {
                let text = args[0].text()?.to_owned();
                let pattern = if name == "text" {
                    Pattern::Text(text)
                } else {
                    Pattern::Regex(text)
                };
                let compiled = match compiled {
                    Some(compiled) => compiled,
                    None => Arc::new(Patterns::new(std::slice::from_ref(&pattern))?),
                };
                Value::pattern_with_compiled(pattern, compiled, &self.shared.memory)
            }
            "secret" => Ok(Value::Secret(Arc::new(SecretRef {
                alias: args[0].text()?.to_owned(),
            }))),
            "sleep" => {
                let deadline = self.shared.control.elapsed() + duration(&args[0])?;
                self.last_report = None;
                self.report();
                self.shared.host.event(RunEvent::Waiting {
                    task: self.id,
                    session: None,
                });
                loop {
                    self.active().await?;
                    if self.shared.control.elapsed() >= deadline {
                        break;
                    }
                    self.tick(None).await?;
                }
                Ok(Value::Unit)
            }
            "log" => {
                let text = args[0].text()?;
                if self.shared.log_truncated.load(Ordering::Acquire) {
                    return Ok(Value::Unit);
                }
                let entries = self.shared.log_entries.fetch_add(1, Ordering::AcqRel);
                let bytes = self
                    .shared
                    .log_bytes
                    .fetch_add(text.len(), Ordering::AcqRel);
                if entries >= self.shared.options.max_log_entries.saturating_sub(1)
                    || bytes.saturating_add(text.len())
                        > self.shared.options.max_log_bytes.saturating_sub(32)
                {
                    if !self.shared.log_truncated.swap(true, Ordering::AcqRel) {
                        self.shared.host.event(RunEvent::Log {
                            task: self.id,
                            location: self.location,
                            message: "Script log truncated".into(),
                            truncated: true,
                        });
                    }
                    return Ok(Value::Unit);
                }
                self.shared.host.event(RunEvent::Log {
                    task: self.id,
                    location: self.location,
                    message: text.to_owned(),
                    truncated: false,
                });
                Ok(Value::Unit)
            }
            "fail" => Err(AutomationError::new(
                ErrorKind::Failed,
                args[0].text()?.to_owned(),
            )),
            "join" => self.join_child(args[0].task()?).await,
            "cancel" => {
                let id = args[0].task()?;
                let child = self.children.get(&id).ok_or_else(type_error)?;
                child.control.cancel();
                Ok(Value::Unit)
            }
            _ => Err(type_error()),
        }
    }
}
fn duration(value: &Value) -> Result<Duration, AutomationError> {
    crate::builtins::duration(value.integer()?)
}
fn arithmetic() -> AutomationError {
    AutomationError::new(ErrorKind::Type, "Integer overflow or division by zero")
}
fn host_reply() -> AutomationError {
    AutomationError::new(ErrorKind::Host, "Host returned an unexpected response")
}
fn expect_unit(response: HostResponse) -> Result<(), AutomationError> {
    if matches!(response, HostResponse::Unit) {
        Ok(())
    } else {
        Err(host_reply())
    }
}
