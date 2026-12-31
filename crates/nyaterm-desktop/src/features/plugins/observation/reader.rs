//! The background reader owns all output bytes. A match advances the returned
//! cursor only through its end, even when the same frame contains more text.
use std::time::Instant;

use futures::{FutureExt, StreamExt, channel::mpsc};
use gpui::BackgroundExecutor;
use nyaterm_automation_runtime::expect::{MAX_RECEIVE_BYTES, Pattern, Patterns};
use nyaterm_core::{
    automation::stream::{OutputStreamEvent, StreamEndReason, StreamId},
    plugins::extension::{
        TaskEvent, TerminalCursor, TerminalPattern, TerminalReadResult, TerminalReadStatus,
    },
};
use nyaterm_plugin_host::tasks::MAX_TASK_BYTES;
use nyaterm_terminal_runtime::frame::OutputStreamSubscription;

use super::{Read, Response, failure};

struct Query {
    cursor: TerminalCursor,
    limit: usize,
    pattern: Option<Patterns>,
    deadline: Instant,
}

impl Query {
    fn new(read: Read) -> Result<Self, &'static str> {
        let pattern = match read.pattern {
            None => None,
            Some(pattern) => {
                let p = match pattern {
                    TerminalPattern::Text(text) => Pattern::Text(text),
                    TerminalPattern::Regex(regex) => Pattern::Regex(regex),
                };
                Some(Patterns::new(&[p]).map_err(|_| "InvalidPattern")?)
            }
        };
        Ok(Self {
            cursor: read.cursor,
            limit: read.limit,
            pattern,
            deadline: read.deadline,
        })
    }
}

#[derive(Default)]
struct Buffer {
    start: u64,
    text: String,
}

impl Buffer {
    fn push(&mut self, start: u64, text: &str) -> Result<(), &'static str> {
        if self.start.checked_add(self.text.len() as u64) != Some(start) {
            return Err("OutputLost");
        }
        self.text.push_str(text);
        if self.text.len() > MAX_RECEIVE_BYTES {
            let cut = self
                .text
                .ceil_char_boundary(self.text.len() - MAX_RECEIVE_BYTES);
            self.text.drain(..cut);
            self.start += cut as u64;
        }
        Ok(())
    }

    fn read(
        &self,
        query: &Query,
        now: Instant,
    ) -> Result<Option<TerminalReadResult>, &'static str> {
        let mut cursor = query.cursor.clone();
        if cursor.offset < self.start {
            cursor.offset = self.start;
            return Ok(Some(TerminalReadResult {
                text: String::new(),
                cursor,
                matched: None,
                groups: vec![],
                truncated: true,
                status: TerminalReadStatus::OutputLost,
            }));
        }
        let from = usize::try_from(cursor.offset - self.start).map_err(|_| "InvalidCursor")?;
        let text = self.text.get(from..).ok_or("InvalidCursor")?;
        let mut end = text.floor_char_boundary(query.limit.min(text.len()));
        let mut matched = None;
        let mut groups = vec![];
        let mut truncated = end < text.len();
        let mut status = TerminalReadStatus::Read;
        if let Some(pattern) = &query.pattern {
            if let Some((through, result)) = pattern.find(text).map_err(|_| "MatchLimit")?
                && through <= end
            {
                end = through;
                matched = Some(result.text);
                groups = result.groups;
                truncated = false;
                status = TerminalReadStatus::Matched;
            } else if truncated || end == query.limit {
                truncated = true;
            } else if now >= query.deadline {
                status = TerminalReadStatus::TimedOut;
            } else {
                return Ok(None);
            }
        }
        if status != TerminalReadStatus::TimedOut {
            cursor.offset += end as u64;
        }
        Ok(Some(TerminalReadResult {
            cursor,
            text: text[..end].to_owned(),
            matched,
            groups,
            truncated,
            status,
        }))
    }
}

fn encode(mut result: TerminalReadResult) -> TaskEvent {
    let bytes = serde_json::to_vec(&result).expect("serializable read result");
    if bytes.len() > MAX_TASK_BYTES {
        // JSON escaping can expand even a valid byte-limited read. Return a
        // complete UTF-8 prefix with an explicit continuation, never a false match.
        let cut = result.text.floor_char_boundary(MAX_TASK_BYTES / 8);
        if result.status != TerminalReadStatus::TimedOut {
            result.cursor.offset -= (result.text.len() - cut) as u64;
            result.status = TerminalReadStatus::Read;
        }
        result.text.truncate(cut);
        result.truncated = true;
        result.matched = None;
        result.groups.clear();
        return TaskEvent::Completed {
            bytes: serde_json::to_vec(&result).unwrap(),
            exit_code: None,
        };
    }
    TaskEvent::Completed {
        bytes,
        exit_code: None,
    }
}

fn end_code(reason: StreamEndReason) -> &'static str {
    match reason {
        StreamEndReason::OutputLost | StreamEndReason::Overflow => "OutputLost",
        StreamEndReason::Transferred => "Transferred",
        StreamEndReason::AlternateScreen => "AlternateScreen",
        StreamEndReason::Unavailable => "SessionBusy",
        _ => "Disconnected",
    }
}

pub(super) async fn run(
    stream: StreamId,
    subscription: OutputStreamSubscription,
    mut reads: mpsc::Receiver<Read>,
    responses: mpsc::UnboundedSender<Response>,
    executor: BackgroundExecutor,
) -> Result<(), &'static str> {
    let offset = subscription
        .ready
        .await
        .map_err(|_| "Disconnected")?
        .map_err(end_code)?;
    let mut output = subscription.output;
    match output.next().await {
        Some(OutputStreamEvent::Ready { stream_id, cursor })
            if stream_id == stream && cursor == offset => {}
        Some(OutputStreamEvent::End { reason, .. }) => return Err(end_code(reason)),
        _ => return Err("OutputLost"),
    }
    let mut buffer = Buffer {
        start: offset,
        ..Default::default()
    };
    let mut query: Option<Query> = None;
    let _ = responses.unbounded_send(Response::Ready(offset));
    loop {
        let until = query.as_ref().map(|q| q.deadline);
        let timeout = async {
            if let Some(deadline) = until {
                executor
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
            } else {
                futures::future::pending::<()>().await;
            }
        }
        .fuse();
        futures::pin_mut!(timeout);
        let mut request = None;
        futures::select! {
            event = output.next().fuse() => match event {
                Some(OutputStreamEvent::Data { stream_id, start, text }) if stream_id == stream => {
                    buffer.push(start, &text)?;
                }
                Some(OutputStreamEvent::End { reason, .. }) => return Err(end_code(reason)),
                _ => return Err("OutputLost"),
            },
            read = reads.next().fuse() => {
                let Some(read) = read else { return Ok(()) };
                request = Some(read);
            },
            _ = timeout => {}
        }
        if let Some(read) = request {
            match Query::new(read) {
                Ok(q) => query = Some(q),
                Err(code) => {
                    let _ = responses.unbounded_send(Response::Result(failure(code)));
                    continue;
                }
            }
        }
        if let Some(q) = &query {
            let result = match buffer.read(q, Instant::now()) {
                Ok(None) => continue,
                Ok(Some(result)) => encode(result),
                Err(code) => failure(code),
            };
            query = None;
            if responses.unbounded_send(Response::Result(result)).is_err() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Buffer, Query, Read};
    use nyaterm_automation_runtime::expect::MAX_RECEIVE_BYTES;
    use nyaterm_core::plugins::extension::{TerminalCursor, TerminalPattern, TerminalReadStatus};
    use std::time::{Duration, Instant};

    fn query(offset: u64, pattern: Option<TerminalPattern>) -> Query {
        Query::new(Read {
            cursor: TerminalCursor {
                observer_id: "test".into(),
                offset,
            },
            pattern,
            limit: MAX_RECEIVE_BYTES,
            deadline: Instant::now() + Duration::from_secs(5),
        })
        .unwrap()
    }

    #[test]
    fn cross_frame_prompt_preserves_following_unicode_and_large_history() {
        let mut buffer = Buffer::default();
        let prefix = format!("{}\n路由器", "interface\n".repeat(15_000));
        buffer.push(0, &prefix).unwrap();
        let wait = query(0, Some(TerminalPattern::Regex("(路由器)#".into())));
        assert!(buffer.read(&wait, Instant::now()).unwrap().is_none());
        buffer.push(prefix.len() as u64, "#尾部").unwrap();
        let result = buffer.read(&wait, Instant::now()).unwrap().unwrap();
        assert_eq!(result.status, TerminalReadStatus::Matched);
        assert_eq!(result.groups, ["路由器"]);
        assert_eq!(result.text, format!("{prefix}#"));
        assert!(!result.truncated);
        let next = query(result.cursor.offset, None);
        assert_eq!(
            buffer.read(&next, Instant::now()).unwrap().unwrap().text,
            "尾部"
        );
    }

    #[test]
    fn timeout_retains_cursor_and_limits_never_split_utf8_or_fake_a_prompt() {
        let mut buffer = Buffer::default();
        buffer.push(0, "a雪雪").unwrap();
        let mut wait = query(1, Some(TerminalPattern::Text("#".into())));
        let result = buffer.read(&wait, wait.deadline).unwrap().unwrap();
        assert_eq!(result.status, TerminalReadStatus::TimedOut);
        assert_eq!(result.cursor.offset, 1);
        buffer.push(7, "#").unwrap();
        wait.limit = 4;
        let short = buffer.read(&wait, Instant::now()).unwrap().unwrap();
        assert!(short.truncated && short.matched.is_none());
        assert_eq!(short.text, "雪");
        assert_eq!(short.cursor.offset, 4);
        assert!(buffer.read(&query(2, None), Instant::now()).is_err());
        assert!(buffer.read(&query(99, None), Instant::now()).is_err());
    }

    #[test]
    fn escaped_output_with_envelope_is_bounded_and_resumable() {
        use nyaterm_core::plugins::extension::{TaskEvent, TerminalReadResult};
        let mut buffer = Buffer::default();
        buffer.push(0, &"\n".repeat(MAX_RECEIVE_BYTES)).unwrap();
        let result = buffer
            .read(&query(0, None), Instant::now())
            .unwrap()
            .unwrap();
        let TaskEvent::Completed { bytes, .. } = super::encode(result) else {
            panic!("expected readable prefix")
        };
        assert!(bytes.len() <= MAX_RECEIVE_BYTES);
        let result: TerminalReadResult = serde_json::from_slice(&bytes).unwrap();
        assert!(result.truncated);
        assert_eq!(result.cursor.offset, result.text.len() as u64);
    }

    #[test]
    fn detects_obsolete_cursor_and_stream_gaps() {
        let mut buffer = Buffer::default();
        buffer.push(0, "雪").unwrap();
        buffer.push(3, &"x".repeat(MAX_RECEIVE_BYTES - 1)).unwrap();
        let lost = buffer
            .read(&query(0, None), Instant::now())
            .unwrap()
            .unwrap();
        assert!(lost.truncated && lost.text.is_empty());
        assert_eq!(lost.status, TerminalReadStatus::OutputLost);
        assert_eq!(lost.cursor.offset, 3);
        assert!(buffer.push(2, "gap").is_err());
    }
}
