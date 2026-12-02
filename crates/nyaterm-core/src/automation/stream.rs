//! Normalized UTF-8 output positions are monotonic byte offsets, never screen coordinates.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEndReason {
    Closed,
    Reconnected,
    Transferred,
    AlternateScreen,
    Overflow,
    Unavailable,
    OutputLost,
    Detached,
}

#[derive(Clone, PartialEq, Eq)]
pub enum OutputStreamEvent {
    Ready {
        stream_id: StreamId,
        cursor: u64,
    },
    Data {
        stream_id: StreamId,
        start: u64,
        text: String,
    },
    End {
        stream_id: StreamId,
        reason: StreamEndReason,
    },
}

impl std::fmt::Debug for OutputStreamEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ready { stream_id, cursor } => f
                .debug_struct("Ready")
                .field("stream_id", stream_id)
                .field("cursor", cursor)
                .finish(),
            Self::Data {
                stream_id,
                start,
                text,
            } => f
                .debug_struct("Data")
                .field("stream_id", stream_id)
                .field("start", start)
                .field("bytes", &text.len())
                .finish(),
            Self::End { stream_id, reason } => f
                .debug_struct("End")
                .field("stream_id", stream_id)
                .field("reason", reason)
                .finish(),
        }
    }
}
