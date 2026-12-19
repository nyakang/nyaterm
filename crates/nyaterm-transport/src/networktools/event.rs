//! Events and log records produced by the built-in network tools.
//!
//! The transport crate only produces these values; the desktop owns their
//! presentation, persistence and i18n. Lifecycle events use a bounded channel
//! with backpressure; progress is coalesced in transfer snapshots instead.
//! Producers never call back into GPUI.

use std::net::SocketAddr;

use serde::Serialize;

use super::registry::NetworkToolKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferDirection {
    /// The client reads a file from us (RRQ).
    Download,
    /// The client writes a file to us (WRQ).
    Upload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferOutcome {
    Completed { bytes: u64 },
    Failed { message: String },
}

/// One completed HTTP request, as shown in the service's request log.
///
/// `path` never contains the query string, so credentials or tokens passed as
/// query parameters cannot reach the log or the diagnostics sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestLog {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub bytes: u64,
    pub duration_ms: u64,
    pub remote: String,
}

#[derive(Debug, Clone)]
pub enum NetworkToolEvent {
    Started {
        kind: NetworkToolKind,
        generation: u64,
        addr: SocketAddr,
    },
    Stopped {
        kind: NetworkToolKind,
        generation: u64,
    },
    TransferStarted {
        kind: NetworkToolKind,
        generation: u64,
        id: u64,
        direction: TransferDirection,
        file: String,
        total: Option<u64>,
        remote: String,
    },
    TransferFinished {
        kind: NetworkToolKind,
        generation: u64,
        id: u64,
        direction: TransferDirection,
        file: String,
        remote: String,
        outcome: TransferOutcome,
    },
    /// One finished HTTP request. Streamed file bodies also report their byte
    /// count here so the log can show throughput per request.
    Request {
        kind: NetworkToolKind,
        generation: u64,
        request: RequestLog,
    },
    Failed {
        kind: NetworkToolKind,
        generation: u64,
        message: String,
    },
    /// The SSH listener's host key fingerprint, so clients can be asked to
    /// verify it against something the user has actually seen.
    HostKey {
        kind: NetworkToolKind,
        generation: u64,
        fingerprint: String,
    },
}

impl NetworkToolEvent {
    pub fn service(&self) -> (NetworkToolKind, u64) {
        match self {
            Self::Started {
                kind, generation, ..
            }
            | Self::Stopped { kind, generation }
            | Self::TransferStarted {
                kind, generation, ..
            }
            | Self::TransferFinished {
                kind, generation, ..
            }
            | Self::Request {
                kind, generation, ..
            }
            | Self::Failed {
                kind, generation, ..
            }
            | Self::HostKey {
                kind, generation, ..
            } => (*kind, *generation),
        }
    }
}
