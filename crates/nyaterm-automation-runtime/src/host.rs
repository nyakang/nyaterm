use std::sync::Arc;

use crate::syntax::SourceLocation;
use futures::{future::BoxFuture, stream::BoxStream};
use nyaterm_core::automation::{SecretRef, SessionHandle, stream::OutputStreamEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Compile,
    Type,
    Timeout,
    Cancelled,
    Disconnected,
    OutputLost,
    Limit,
    Host,
    Failed,
}

#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?}: {message}")]
pub struct AutomationError {
    pub kind: ErrorKind,
    /// A fixed diagnostic or explicit script message; never include received terminal data.
    pub message: String,
    pub line: usize,
    pub column: usize,
    /// The task that first located this error; propagation must retain it.
    pub task: Option<u64>,
}

impl std::fmt::Debug for AutomationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutomationError")
            .field("kind", &self.kind)
            .field("line", &self.line)
            .field("column", &self.column)
            .field("task", &self.task)
            .finish_non_exhaustive()
    }
}

impl AutomationError {
    pub(crate) fn located(mut self, task: u64, location: SourceLocation) -> Self {
        // A parent propagating a child's error cannot supply the child's missing location.
        let same_task = self.task.is_none_or(|origin| origin == task);
        self.task.get_or_insert(task);
        if same_task && self.line == 0 {
            self.line = location.line;
            self.column = location.column;
        }
        self
    }

    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            line: 0,
            column: 0,
            task: None,
        }
    }
    pub fn fatal(&self) -> bool {
        matches!(
            self.kind,
            ErrorKind::Cancelled
                | ErrorKind::Disconnected
                | ErrorKind::OutputLost
                | ErrorKind::Limit
        )
    }
}

#[derive(Clone)]
pub enum SendInput {
    Text(String),
    Secret(SecretRef),
}

impl std::fmt::Debug for SendInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SendInput(<redacted>)")
    }
}

#[derive(Debug, Clone)]
pub enum HostRequest {
    Connect {
        alias: String,
    },
    Attach {
        alias: String,
    },
    Send {
        session: SessionHandle,
        input: SendInput,
        enter: bool,
    },
    SendKey {
        session: SessionHandle,
        key: String,
    },
    Disconnect {
        session: SessionHandle,
    },
    Release {
        session: SessionHandle,
    },
    DiscardPending {
        session: SessionHandle,
    },
}

pub struct SessionConnection {
    pub handle: SessionHandle,
    /// Subscription must be established before the host returns the session.
    pub output: BoxStream<'static, OutputStreamEvent>,
}

pub enum HostResponse {
    Unit,
    Session(SessionConnection),
    Cursor(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    Paused,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone)]
pub enum RunEvent {
    Status(RunStatus),
    Location {
        task: u64,
        line: usize,
        column: usize,
    },
    Log {
        task: u64,
        location: SourceLocation,
        message: String,
        /// Runtime log-budget exhaustion, distinct from an identical user message.
        truncated: bool,
    },
    Session {
        task: u64,
        session: SessionHandle,
    },
    Task {
        task: u64,
        status: RunStatus,
    },
    Waiting {
        task: u64,
        session: Option<SessionHandle>,
    },
    Finished {
        error: Option<AutomationError>,
    },
}

impl std::fmt::Debug for RunEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(value) => f.debug_tuple("Status").field(value).finish(),
            Self::Location { task, line, column } => f
                .debug_struct("Location")
                .field("task", task)
                .field("line", line)
                .field("column", column)
                .finish(),
            Self::Log { task, .. } => f
                .debug_struct("Log")
                .field("task", task)
                .finish_non_exhaustive(),
            Self::Session { task, .. } => f
                .debug_struct("Session")
                .field("task", task)
                .finish_non_exhaustive(),
            Self::Task { task, status } => f
                .debug_struct("Task")
                .field("task", task)
                .field("status", status)
                .finish(),
            Self::Waiting { task, .. } => f
                .debug_struct("Waiting")
                .field("task", task)
                .finish_non_exhaustive(),
            Self::Finished { error } => f
                .debug_struct("Finished")
                .field("failed", &error.is_some())
                .finish(),
        }
    }
}

pub trait Host: Send + Sync + 'static {
    fn request(
        &self,
        request: HostRequest,
    ) -> BoxFuture<'static, Result<HostResponse, AutomationError>>;
    fn request_for(
        &self,
        _task: u64,
        _operation: u64,
        request: HostRequest,
    ) -> BoxFuture<'static, Result<HostResponse, AutomationError>> {
        self.request(request)
    }
    fn event(&self, event: RunEvent);
}

pub type SharedHost = Arc<dyn Host>;
