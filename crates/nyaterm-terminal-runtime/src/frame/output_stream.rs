//! Continuous output observation with bounded, nonblocking delivery.
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::channel::{mpsc, oneshot};
use futures::{Future, Stream};
use nyaterm_core::automation::stream::{OutputStreamEvent, StreamEndReason, StreamId};

pub(super) const OUTPUT_STREAM_CHUNK_BYTES: usize = 8 * 1024;
const OUTPUT_STREAM_QUEUE_CHUNKS: usize = 128;

pub struct OutputStreamSubscription {
    /// Acknowledges installation after earlier frame commands. Existing sessions
    /// additionally need the transport bridge's source-queue boundary.
    pub ready: oneshot::Receiver<Result<u64, StreamEndReason>>,
    pub output: OutputStreamReceiver,
}

/// A terminal failure has a reserved channel, so a full data queue cannot hide it.
/// Ordinary closure drains preceding output; loss and invalidation end immediately.
pub struct OutputStreamReceiver {
    data: mpsc::Receiver<OutputStreamEvent>,
    terminal: Option<oneshot::Receiver<OutputStreamEvent>>,
    pending_terminal: Option<OutputStreamEvent>,
    stream_id: StreamId,
    finished: bool,
}

impl Stream for OutputStreamReceiver {
    type Item = OutputStreamEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.finished {
            return Poll::Ready(None);
        }
        if let Some(terminal) = &mut this.terminal
            && let Poll::Ready(result) = Pin::new(terminal).poll(cx)
        {
            this.terminal = None;
            this.pending_terminal = Some(result.unwrap_or(OutputStreamEvent::End {
                stream_id: this.stream_id,
                reason: StreamEndReason::Unavailable,
            }));
        }
        if matches!(
            this.pending_terminal,
            Some(OutputStreamEvent::End { reason, .. })
                if !matches!(reason, StreamEndReason::Closed | StreamEndReason::Detached)
        ) {
            this.finished = true;
            this.data.close();
            return Poll::Ready(this.pending_terminal.take());
        }
        match Pin::new(&mut this.data).poll_next(cx) {
            Poll::Ready(Some(event)) => Poll::Ready(Some(event)),
            Poll::Ready(None) if this.pending_terminal.is_some() => {
                this.finished = true;
                Poll::Ready(this.pending_terminal.take())
            }
            Poll::Ready(None) | Poll::Pending => Poll::Pending,
        }
    }
}

pub(super) struct OutputStreamProducer {
    pub(super) id: StreamId,
    cursor: u64,
    data: mpsc::Sender<OutputStreamEvent>,
    terminal: Option<oneshot::Sender<OutputStreamEvent>>,
    pending: String,
}

impl std::fmt::Debug for OutputStreamProducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputStreamProducer")
            .field("id", &self.id)
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

impl OutputStreamProducer {
    pub(super) fn channel(id: StreamId) -> (Self, OutputStreamReceiver) {
        let (data, receiver) = mpsc::channel(OUTPUT_STREAM_QUEUE_CHUNKS);
        let (terminal, terminal_receiver) = oneshot::channel();
        (
            Self {
                id,
                cursor: 0,
                data,
                terminal: Some(terminal),
                pending: String::new(),
            },
            OutputStreamReceiver {
                data: receiver,
                terminal: Some(terminal_receiver),
                pending_terminal: None,
                stream_id: id,
                finished: false,
            },
        )
    }

    pub(super) fn is_active(&self) -> bool {
        self.terminal.is_some() && !self.data.is_closed()
    }

    pub(super) fn cursor(&self) -> Option<u64> {
        self.is_active().then_some(self.cursor)
    }

    pub(super) fn ready(&mut self) -> Result<u64, StreamEndReason> {
        if self
            .data
            .try_send(OutputStreamEvent::Ready {
                stream_id: self.id,
                cursor: self.cursor,
            })
            .is_err()
        {
            self.end(StreamEndReason::Unavailable);
            return Err(StreamEndReason::Unavailable);
        }
        Ok(self.cursor)
    }

    /// `ObservedText` supplies one Unicode scalar or control character at a time.
    pub(super) fn push(&mut self, text: &str) {
        if self.terminal.is_none() {
            return;
        }
        if self.pending.len() + text.len() > OUTPUT_STREAM_CHUNK_BYTES {
            self.flush();
        }
        if self.terminal.is_some() {
            self.pending.push_str(text);
        }
    }

    pub(super) fn flush(&mut self) {
        if !self.is_active() {
            self.end(StreamEndReason::Unavailable);
            return;
        }
        if self.pending.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending);
        let Some(end) = self.cursor.checked_add(text.len() as u64) else {
            self.end(StreamEndReason::Overflow);
            return;
        };
        if let Err(error) = self.data.try_send(OutputStreamEvent::Data {
            stream_id: self.id,
            start: self.cursor,
            text,
        }) {
            self.end(if error.is_full() {
                StreamEndReason::Overflow
            } else {
                StreamEndReason::Unavailable
            });
        } else {
            self.cursor = end;
        }
    }

    pub(super) fn end(&mut self, reason: StreamEndReason) {
        self.pending.clear();
        if let Some(terminal) = self.terminal.take() {
            let _ = terminal.send(OutputStreamEvent::End {
                stream_id: self.id,
                reason,
            });
        }
        self.data.close_channel();
    }
}

impl Drop for OutputStreamProducer {
    fn drop(&mut self) {
        self.end(StreamEndReason::Unavailable);
    }
}

#[cfg(test)]
mod tests {
    use super::{OUTPUT_STREAM_CHUNK_BYTES, OutputStreamProducer};
    use nyaterm_core::automation::stream::StreamId;

    #[test]
    fn abandoned_receiver_cannot_accumulate_pending_output() {
        let (mut producer, receiver) = OutputStreamProducer::channel(StreamId(1));
        producer.ready().unwrap();
        drop(receiver);
        for _ in 0..OUTPUT_STREAM_CHUNK_BYTES {
            producer.push("中");
        }
        producer.flush();
        assert!(!producer.is_active());
        assert!(producer.pending.is_empty());
    }
}
