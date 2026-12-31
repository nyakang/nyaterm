//! Bounded stream matching. Successful waits consume through the match; timeouts consume nothing.

use nyaterm_core::automation::stream::{OutputStreamEvent, StreamEndReason, StreamId};
use regex::{Regex, RegexBuilder};

use crate::host::{AutomationError, ErrorKind};

pub const MAX_PATTERNS: usize = 32;
pub const MAX_PATTERN_BYTES: usize = 4096;
pub const MAX_CAPTURE_BYTES: usize = 64 * 1024;
pub const MAX_RECEIVE_BYTES: usize = 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub enum Pattern {
    Text(String),
    Regex(String),
}
impl std::fmt::Debug for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pattern(<redacted>)")
    }
}

#[derive(Clone)]
pub struct Patterns(Vec<CompiledPattern>);
#[derive(Clone)]
enum CompiledPattern {
    Text(String),
    Regex(Regex),
}

#[derive(Clone, PartialEq, Eq)]
pub struct MatchResult {
    pub index: usize,
    pub text: String,
    /// Capturing groups only, beginning at index zero; unmatched optional groups are empty.
    pub groups: Vec<String>,
}
impl std::fmt::Debug for MatchResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatchResult")
            .field("index", &self.index)
            .field("bytes", &self.text.len())
            .field("groups", &self.groups.len())
            .finish()
    }
}

impl Patterns {
    pub fn new(patterns: &[Pattern]) -> Result<Self, AutomationError> {
        validate_pattern_count(patterns.len())?;
        let mut compiled = Vec::new();
        for pattern in patterns {
            let source = match pattern {
                Pattern::Text(text) | Pattern::Regex(text) => text,
            };
            if source.is_empty() || source.len() > MAX_PATTERN_BYTES {
                return Err(AutomationError::new(
                    ErrorKind::Type,
                    "Expect pattern is empty or exceeds 4 KiB",
                ));
            }
            compiled.push(match pattern {
                Pattern::Text(text) => CompiledPattern::Text(text.clone()),
                Pattern::Regex(source) => {
                    let regex = RegexBuilder::new(source)
                        .size_limit(1024 * 1024)
                        .dfa_size_limit(1024 * 1024)
                        .build()
                        .map_err(|_| {
                            AutomationError::new(
                                ErrorKind::Type,
                                "Invalid or overly complex regular expression",
                            )
                        })?;
                    if regex.is_match("") {
                        return Err(AutomationError::new(
                            ErrorKind::Type,
                            "Regular expressions must not match empty text",
                        ));
                    }
                    CompiledPattern::Regex(regex)
                }
            });
        }
        Ok(Self(compiled))
    }
    pub(crate) fn combine(patterns: &[&Self]) -> Result<Self, AutomationError> {
        let count = patterns.iter().map(|patterns| patterns.0.len()).sum();
        validate_pattern_count(count)?;
        Ok(Self(
            patterns
                .iter()
                .flat_map(|patterns| patterns.0.iter().cloned())
                .collect(),
        ))
    }
    /// Return the byte position just after the first match without consuming later data.
    pub fn find(&self, text: &str) -> Result<Option<(usize, MatchResult)>, AutomationError> {
        let mut best: Option<(usize, usize, MatchResult)> = None;
        for (index, pattern) in self.0.iter().enumerate() {
            let found = match pattern {
                CompiledPattern::Text(pattern) => text
                    .find(pattern)
                    .map(|start| (start, start + pattern.len(), Vec::new())),
                CompiledPattern::Regex(regex) => {
                    if let Some(captures) = regex.captures(text) {
                        let whole = captures.get(0).expect("whole regex match");
                        if whole.is_empty() {
                            return Err(AutomationError::new(
                                ErrorKind::Type,
                                "Regular expression matched empty text",
                            ));
                        }
                        let mut groups = Vec::new();
                        let mut bytes = whole.len();
                        for group in captures.iter().skip(1) {
                            let value = group.map_or("", |group| group.as_str());
                            bytes = bytes.saturating_add(value.len());
                            if bytes > MAX_CAPTURE_BYTES {
                                return Err(AutomationError::new(
                                    ErrorKind::Limit,
                                    "Capture limit exceeded",
                                ));
                            }
                            groups.push(value.to_owned());
                        }
                        Some((whole.start(), whole.end(), groups))
                    } else {
                        None
                    }
                }
            };
            if let Some((start, end, groups)) = found {
                if end - start > MAX_CAPTURE_BYTES {
                    return Err(AutomationError::new(
                        ErrorKind::Limit,
                        "Match exceeds capture limit",
                    ));
                }
                if best
                    .as_ref()
                    .is_none_or(|(previous, _, _)| start < *previous)
                {
                    best = Some((
                        start,
                        end,
                        MatchResult {
                            index,
                            text: text[start..end].to_owned(),
                            groups,
                        },
                    ));
                }
            }
        }
        Ok(best.map(|(_, end, result)| (end, result)))
    }
}

pub(crate) fn validate_pattern_count(count: usize) -> Result<(), AutomationError> {
    if count == 0 || count > MAX_PATTERNS {
        Err(AutomationError::new(
            ErrorKind::Limit,
            "Expect requires between 1 and 32 patterns",
        ))
    } else {
        Ok(())
    }
}

#[derive(Default)]
pub struct ReceiveBuffer {
    stream: Option<StreamId>,
    received: u64,
    consumed: u64,
    discard_watermark: u64,
    text: String,
    head: usize,
    ended: Option<AutomationError>,
}
impl ReceiveBuffer {
    pub fn retained_bytes(&self, event: &OutputStreamEvent) -> usize {
        match event {
            OutputStreamEvent::Data { start, text, .. } => text.len().saturating_sub(
                self.discard_watermark
                    .saturating_sub(*start)
                    .min(text.len() as u64) as usize,
            ),
            _ => 0,
        }
    }
    pub fn pending_bytes(&self) -> usize {
        self.text.len().saturating_sub(self.head)
    }
    pub fn received_cursor(&self) -> u64 {
        self.received
    }
    pub fn ready(&self) -> bool {
        self.stream.is_some()
    }
    pub fn error(&self) -> Option<AutomationError> {
        self.ended.clone()
    }
    pub fn fail(&mut self, error: AutomationError) {
        if self.ended.is_none() {
            self.ended = Some(error);
        }
    }
    pub fn feed(&mut self, event: OutputStreamEvent) -> Result<(), AutomationError> {
        if let Some(error) = &self.ended {
            return Err(error.clone());
        }
        let result = (|| match event {
            OutputStreamEvent::Ready { stream_id, cursor } => {
                if self.stream.is_some() {
                    Err(lost())
                } else {
                    self.stream = Some(stream_id);
                    self.received = cursor;
                    self.consumed = cursor;
                    Ok(())
                }
            }
            OutputStreamEvent::Data {
                stream_id,
                start,
                text,
            } => {
                if self.stream != Some(stream_id) || start != self.received {
                    Err(lost())
                } else {
                    let dropped = self
                        .discard_watermark
                        .saturating_sub(start)
                        .min(text.len() as u64) as usize;
                    if !text.is_char_boundary(dropped) {
                        return Err(lost());
                    }
                    if self.pending_bytes().saturating_add(text.len() - dropped) > MAX_RECEIVE_BYTES
                    {
                        return Err(AutomationError::new(
                            ErrorKind::Limit,
                            "Session receive buffer exceeded 1 MiB",
                        ));
                    }
                    self.received = self
                        .received
                        .checked_add(text.len() as u64)
                        .ok_or_else(lost)?;
                    self.consumed += dropped as u64;
                    self.text.push_str(&text[dropped..]);
                    Ok(())
                }
            }
            OutputStreamEvent::End { stream_id, reason } => {
                if self.stream != Some(stream_id) {
                    Err(lost())
                } else {
                    Err(match reason {
                        StreamEndReason::Closed
                        | StreamEndReason::Reconnected
                        | StreamEndReason::Detached => {
                            AutomationError::new(ErrorKind::Disconnected, "Terminal session ended")
                        }
                        StreamEndReason::Overflow => {
                            AutomationError::new(ErrorKind::Limit, "Terminal output queue overflow")
                        }
                        _ => lost(),
                    })
                }
            }
        })();
        if let Err(error) = &result {
            self.fail(error.clone());
        }
        result
    }
    pub fn expect(&mut self, patterns: &Patterns) -> Result<Option<MatchResult>, AutomationError> {
        if let Some(error) = &self.ended {
            return Err(error.clone());
        }
        let Some((end, result)) = patterns.find(&self.text[self.head..])? else {
            return Ok(None);
        };
        self.consume(end);
        Ok(Some(result))
    }
    /// The host's ordered parser barrier returns this cursor. Do not discard later output.
    pub fn discard_through(&mut self, cursor: u64) -> Result<bool, AutomationError> {
        if let Some(error) = &self.ended {
            return Err(error.clone());
        }
        self.discard_watermark = self.discard_watermark.max(cursor);
        if cursor <= self.consumed {
            return Ok(true);
        }
        let count =
            usize::try_from(cursor.min(self.received) - self.consumed).map_err(|_| lost())?;
        let pending = &self.text[self.head..];
        if count > pending.len() || !pending.is_char_boundary(count) {
            return Err(lost());
        }
        self.consume(count);
        Ok(self.received >= cursor)
    }
    fn consume(&mut self, bytes: usize) {
        debug_assert!(bytes <= self.pending_bytes());
        self.head += bytes;
        self.consumed += bytes as u64;
        if self.head == self.text.len() {
            self.text.clear();
            self.head = 0;
        } else if self.head >= 64 * 1024 && self.head.saturating_mul(2) >= self.text.len() {
            self.text.drain(..self.head);
            self.head = 0;
        }
    }
}
fn lost() -> AutomationError {
    AutomationError::new(ErrorKind::OutputLost, "Terminal output stream was lost")
}
