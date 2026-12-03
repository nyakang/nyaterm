//! Explicitly owned, bounded recording of accepted logical input.
use zeroize::{Zeroize, Zeroizing};

use super::{DEFAULT_TIMEOUT_MS, MAX_PROGRAM_BYTES, MAX_STEPS, MacroKey, MacroStep, MacroTextMode};

pub struct MacroRecorder {
    pub steps: Vec<MacroStep>,
    pub paused: bool,
    pub sensitive_next: bool,
    pub limited: bool,
    pending: Zeroizing<String>,
    bytes: usize,
    last_at: Option<u64>,
    command_finished: bool,
    sensitive_pending: bool,
    command_start: Option<(usize, usize)>,
    command_delay: Option<(usize, u64)>,
    input_at: Option<u64>,
    raw_boundary: bool,
    allow_confirmed: bool,
}

impl Default for MacroRecorder {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            paused: false,
            sensitive_next: false,
            limited: false,
            pending: Zeroizing::new(String::new()),
            bytes: 0,
            last_at: None,
            command_finished: false,
            sensitive_pending: false,
            command_start: None,
            command_delay: None,
            input_at: None,
            raw_boundary: false,
            allow_confirmed: true,
        }
    }
}

impl MacroRecorder {
    pub fn sensitive(&self) -> bool {
        self.sensitive_next || self.sensitive_pending
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.flush();
        self.paused = paused;
        self.allow_confirmed = false;
        self.last_at = None;
        self.command_start = None;
        self.command_delay = None;
        self.input_at = None;
        self.raw_boundary = false;
        self.command_finished = false;
    }
    pub fn command_finished(&mut self) {
        // A late completion while the next input is being edited belongs to the previous command.
        if self.command_start.is_none() && self.last_at.is_some() {
            self.command_finished = true;
        }
    }
    fn append(&mut self, step: MacroStep) {
        let size = step.value().to_string().len();
        if self.steps.len() >= MAX_STEPS
            || self.bytes.saturating_add(size) > MAX_PROGRAM_BYTES - 4096
        {
            self.limited = true;
            self.paused = true;
            self.pending.clear();
            return;
        }
        self.bytes += size;
        self.steps.push(step);
    }
    fn begin(&mut self, now: u64) {
        if self.command_start.is_some() {
            return;
        }
        if let Some(last) = self.last_at {
            if self.command_finished {
                self.append(MacroStep::WaitCommand {
                    timeout_ms: DEFAULT_TIMEOUT_MS,
                });
            } else if now > last {
                self.command_delay = Some((self.steps.len(), last));
                self.append(MacroStep::Delay {
                    milliseconds: now.saturating_sub(last).min(super::MAX_WAIT_MS),
                });
            }
        }
        self.command_finished = false;
        self.last_at = None;
        self.command_start = Some((self.steps.len(), self.bytes));
    }
    fn raw_delay(&mut self, now: u64) {
        if let Some(last) = self.input_at.filter(|last| now > *last) {
            self.append(MacroStep::Delay {
                milliseconds: now.saturating_sub(last).min(super::MAX_WAIT_MS),
            });
        }
    }

    pub fn text(&mut self, now: u64, text: &str, sensitive: bool, confirmed_line: Option<&str>) {
        if self.paused || self.limited || text.is_empty() {
            return;
        }
        self.begin(now);
        if self.raw_boundary {
            self.raw_delay(now);
            self.raw_boundary = false;
        }
        self.input_at = Some(now);
        if sensitive || self.sensitive_next || self.sensitive_pending {
            self.pending.zeroize();
            if let Some((index, bytes)) = self.command_start {
                self.steps.truncate(index);
                self.bytes = bytes;
            }
            self.sensitive_pending = true;
            if text.contains(['\r', '\n']) {
                self.submit(now, true);
            }
            return;
        }
        if text == "\r" || text == "\n" || text == "\r\n" {
            if let Some(line) = confirmed_line
                .filter(|line| self.allow_confirmed && line.len() <= MAX_PROGRAM_BYTES - 4096)
            {
                if let Some((index, bytes)) = self.command_start {
                    self.steps.truncate(index);
                    self.bytes = bytes;
                }
                self.pending.clear();
                if line.contains(['\r', '\n']) {
                    self.append(MacroStep::PasteText {
                        text_mode: MacroTextMode::Literal,
                        text: line.into(),
                    });
                } else {
                    self.pending.push_str(line);
                }
            }
            self.submit(now, true);
        } else if text == "\x7f" || text == "\x08" {
            self.pending.pop();
        } else {
            if self
                .pending
                .len()
                .saturating_add(text.len())
                .saturating_add(self.bytes)
                > MAX_PROGRAM_BYTES - 4096
            {
                self.limited = true;
                self.paused = true;
                self.pending.clear();
                return;
            }
            // Preserve a pasted block as one operation, including its line endings.
            if text.contains(['\r', '\n']) {
                self.flush();
                self.append(MacroStep::SendText {
                    text_mode: MacroTextMode::Literal,
                    text: text.into(),
                    enter: false,
                });
                self.last_at = Some(now);
                self.command_start = None;
                self.command_delay = None;
                self.input_at = None;
                self.raw_boundary = false;
                self.allow_confirmed = false;
            } else {
                self.pending.push_str(text);
            }
        }
    }
    pub fn paste(&mut self, now: u64, text: &str, sensitive: bool) {
        if self.paused || self.limited || text.is_empty() {
            return;
        }
        if sensitive || self.sensitive_next || self.sensitive_pending {
            // A paste's newline is buffer content, not proof of a submitted secret.
            self.text(now, "<input>", true, None);
            return;
        }
        self.begin(now);
        if !self.pending.is_empty() {
            let text = std::mem::take(&mut *self.pending);
            self.append(MacroStep::SendText {
                text_mode: MacroTextMode::Literal,
                text,
                enter: false,
            });
        }
        self.raw_delay(now);
        self.append(MacroStep::PasteText {
            text_mode: MacroTextMode::Literal,
            text: text.into(),
        });
        self.input_at = Some(now);
        self.raw_boundary = true;
    }

    pub fn key(&mut self, now: u64, key: MacroKey, sensitive: bool) {
        if key == MacroKey::Enter {
            self.text(now, "\r", sensitive, None);
            return;
        }
        if self.paused || self.limited {
            return;
        }
        self.begin(now);
        if sensitive || self.sensitive_next || self.sensitive_pending {
            self.pending.zeroize();
            if let Some((index, bytes)) = self.command_start {
                self.steps.truncate(index);
                self.bytes = bytes;
            }
            self.sensitive_pending = true;
            return;
        }
        if !self.pending.is_empty() {
            let text = std::mem::take(&mut *self.pending);
            self.append(MacroStep::SendText {
                text_mode: MacroTextMode::Literal,
                text,
                enter: false,
            });
        }
        self.raw_delay(now);
        self.append(MacroStep::SendKey { key });
        self.input_at = Some(now);
        self.raw_boundary = true;
    }
    fn submit(&mut self, now: u64, enter: bool) {
        // Collapsed command text is sent at submission time, including the time spent editing it.
        if self
            .command_start
            .is_some_and(|(index, _)| index == self.steps.len())
            && let Some((index, last)) = self.command_delay
            && let Some(MacroStep::Delay { milliseconds }) = self.steps.get_mut(index)
        {
            *milliseconds = now.saturating_sub(last).min(super::MAX_WAIT_MS);
        }
        if self.sensitive_pending {
            self.append(MacroStep::RequestInput {
                prompt: "Input".into(),
                sensitive: true,
                enter,
            });
            self.sensitive_pending = false;
            self.sensitive_next = false;
        } else {
            let text = std::mem::take(&mut *self.pending);
            self.append(MacroStep::SendText {
                text_mode: MacroTextMode::Literal,
                text,
                enter,
            });
        }
        self.allow_confirmed = true;
        self.last_at = Some(now);
        self.command_start = None;
        self.command_delay = None;
        self.input_at = None;
        self.raw_boundary = false;
    }
    pub fn flush(&mut self) {
        if self.sensitive_pending || !self.pending.is_empty() {
            self.submit(self.last_at.unwrap_or(0), false);
        }
    }
    pub fn finish(mut self) -> Vec<MacroStep> {
        self.flush();
        if self.command_finished {
            self.append(MacroStep::WaitCommand {
                timeout_ms: DEFAULT_TIMEOUT_MS,
            });
        }
        self.steps
    }
}
