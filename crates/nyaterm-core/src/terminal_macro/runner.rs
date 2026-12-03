//! Deterministic execution policy. Callers authorize and acknowledge every write.
use std::collections::BTreeMap;

use super::{MacroError, MacroStep, MacroTextMode, TerminalMacro, substitute};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseReason {
    User,
    Timeout,
    ExitStatus(i32),
    InputLost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunAction {
    Arm { step: usize, condition: MacroStep },
    Send(MacroStep),
    Idle,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitResult {
    Matched,
    CommandFinished(Option<i32>),
    Lost,
}

pub struct MacroRunner {
    steps: Vec<MacroStep>,
    cursor: usize,
    armed: Option<usize>,
    results: BTreeMap<usize, WaitResult>,
    deadline: Option<u64>,
    paused_at: Option<u64>,
    pub pause_reason: Option<PauseReason>,
    stopped: bool,
}

impl MacroRunner {
    pub fn new(
        document: &TerminalMacro,
        variables: &BTreeMap<String, String>,
    ) -> Result<Self, MacroError> {
        let mut steps = document.program()?;
        let mut expanded_bytes = 0usize;
        for step in &mut steps {
            match step {
                MacroStep::SendText {
                    text,
                    text_mode: MacroTextMode::Template,
                    ..
                }
                | MacroStep::PasteText {
                    text,
                    text_mode: MacroTextMode::Template,
                }
                | MacroStep::WaitText {
                    text,
                    text_mode: MacroTextMode::Template,
                    ..
                } => *text = substitute(text, variables)?,
                _ => {}
            }
            step.validate()?;
            expanded_bytes = expanded_bytes.saturating_add(step.value().to_string().len());
            if expanded_bytes > super::MAX_PROGRAM_BYTES {
                return Err(MacroError::Limit);
            }
        }
        Ok(Self {
            steps,
            cursor: 0,
            armed: None,
            results: BTreeMap::new(),
            deadline: None,
            paused_at: None,
            pause_reason: None,
            stopped: false,
        })
    }
    /// Interactive replies finish a command that started before its input prompt.
    pub fn wait_follows_input(&self, step: usize) -> bool {
        step.checked_sub(1)
            .and_then(|index| self.steps.get(index))
            .is_some_and(|step| matches!(step, MacroStep::RequestInput { .. }))
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn len(&self) -> usize {
        self.steps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    pub fn done(&self) -> bool {
        self.stopped || self.cursor == self.steps.len()
    }
    pub fn stopped(&self) -> bool {
        self.stopped
    }
    pub fn stop(&mut self) {
        self.stopped = true;
        self.results.clear();
    }
    pub fn pause(&mut self, now: u64, reason: PauseReason) {
        if self.paused_at.is_none() {
            self.paused_at = Some(now);
        }
        self.pause_reason = Some(reason);
    }
    pub fn resume(&mut self, now: u64) {
        // A nonzero exit is already complete; continuing must not wait for it twice.
        if matches!(self.pause_reason, Some(PauseReason::ExitStatus(_))) {
            self.advance();
        }
        if let Some(paused) = self.paused_at.take() {
            if let Some(deadline) = &mut self.deadline {
                *deadline = deadline.saturating_add(now.saturating_sub(paused));
            }
            if matches!(
                self.pause_reason,
                Some(PauseReason::Timeout | PauseReason::ExitStatus(_))
            ) {
                self.deadline = None;
            }
        }
        self.pause_reason = None;
    }
    pub fn skip_wait(&mut self, now: u64) {
        if matches!(
            self.steps.get(self.cursor),
            Some(
                MacroStep::WaitText { .. }
                    | MacroStep::WaitCommand { .. }
                    | MacroStep::Delay { .. }
            )
        ) {
            self.advance();
            self.resume(now);
        }
    }
    pub fn armed(&mut self, step: usize) {
        self.armed = Some(step);
    }
    pub fn observe(&mut self, step: usize, result: WaitResult) {
        if self.armed == Some(step) && !self.done() {
            self.results.entry(step).or_insert(result);
        }
    }
    /// Only call after successful queue acceptance. Backpressure must not advance.
    pub fn sent(&mut self) {
        if matches!(
            self.steps.get(self.cursor),
            Some(
                MacroStep::SendText { .. }
                    | MacroStep::PasteText { .. }
                    | MacroStep::SendKey { .. }
                    | MacroStep::RequestInput { .. }
            )
        ) {
            self.advance();
        }
    }
    fn advance(&mut self) {
        self.cursor += 1;
        self.deadline = None;
        if self.armed.is_some_and(|index| index < self.cursor) {
            self.armed = None;
        }
    }
    pub fn poll(&mut self, now: u64) -> RunAction {
        if self.done() {
            return RunAction::Finished;
        }
        if self.pause_reason.is_some() {
            return RunAction::Idle;
        }
        loop {
            let Some(step) = self.steps.get(self.cursor).cloned() else {
                return RunAction::Finished;
            };
            match &step {
                MacroStep::SendText { .. }
                | MacroStep::PasteText { .. }
                | MacroStep::SendKey { .. }
                | MacroStep::RequestInput { .. } => {
                    if let Some(
                        condition @ (MacroStep::WaitText { .. } | MacroStep::WaitCommand { .. }),
                    ) = self.steps.get(self.cursor + 1)
                        && self.armed != Some(self.cursor + 1)
                    {
                        return RunAction::Arm {
                            step: self.cursor + 1,
                            condition: condition.clone(),
                        };
                    }
                    return RunAction::Send(step);
                }
                MacroStep::WaitText { timeout_ms, .. } | MacroStep::WaitCommand { timeout_ms } => {
                    if self.armed != Some(self.cursor) {
                        return RunAction::Arm {
                            step: self.cursor,
                            condition: step,
                        };
                    }
                    if let Some(result) = self.results.remove(&self.cursor) {
                        match result {
                            WaitResult::CommandFinished(Some(code)) if code != 0 => {
                                self.pause(now, PauseReason::ExitStatus(code));
                                return RunAction::Idle;
                            }
                            WaitResult::Lost => {
                                self.stop();
                                return RunAction::Finished;
                            }
                            _ => {
                                self.advance();
                                continue;
                            }
                        }
                    }
                    let deadline = *self.deadline.get_or_insert(now.saturating_add(*timeout_ms));
                    if now >= deadline {
                        self.pause(now, PauseReason::Timeout);
                    }
                    return RunAction::Idle;
                }
                MacroStep::Delay { milliseconds } => {
                    let deadline = *self
                        .deadline
                        .get_or_insert(now.saturating_add(*milliseconds));
                    if now < deadline {
                        return RunAction::Idle;
                    }
                    self.advance();
                }
            }
        }
    }
}

/// Bounded incremental literal matching. A screen snapshot is never a match source.
pub struct TextMatcher {
    pattern: Vec<u8>,
    prefix: Vec<usize>,
    matched: usize,
}

impl TextMatcher {
    pub fn new(pattern: &str) -> Self {
        let pattern = pattern.as_bytes().to_vec();
        let mut prefix = vec![0; pattern.len()];
        for i in 1..pattern.len() {
            let mut j = prefix[i - 1];
            while j > 0 && pattern[i] != pattern[j] {
                j = prefix[j - 1];
            }
            if pattern[i] == pattern[j] {
                j += 1;
            }
            prefix[i] = j;
        }
        Self {
            pattern,
            prefix,
            matched: 0,
        }
    }
    pub fn push(&mut self, bytes: &[u8]) -> bool {
        if self.pattern.is_empty() {
            return false;
        }
        let mut found = false;
        for byte in bytes {
            while self.matched > 0 && *byte != self.pattern[self.matched] {
                self.matched = self.prefix[self.matched - 1];
            }
            if *byte == self.pattern[self.matched] {
                self.matched += 1;
            }
            if self.matched == self.pattern.len() {
                found = true;
                self.matched = self.prefix[self.matched - 1];
            }
        }
        found
    }
}
