//! Local progress is terminal presentation, never remote input or parser input.
use alacritty_terminal::index::Column;
use alacritty_terminal::vte::ansi::{Handler, LineClearMode};

use crate::{TerminalCore, terminal_char_cell_width};

#[cfg(test)]
mod tests;

/// An immutable projection; the caller retains ownership of the actual task.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalProgressFrame {
    pub title: String,
    pub amount: String,
    pub ratio: Option<f64>,
    pub elapsed_secs: u64,
    pub speed: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LocalProgressCommand {
    Begin { id: u64, frame: LocalProgressFrame },
    Update { id: u64, frame: LocalProgressFrame },
    Finish { id: u64, frame: LocalProgressFrame },
}

#[derive(Default)]
pub(super) struct LocalProgressState {
    last_id: u64,
    active: Option<ActiveProgress>,
}

struct ActiveProgress {
    id: u64,
    frame: LocalProgressFrame,
    on_line: bool,
}

fn safe_text(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            safe.extend(ch.escape_default());
        } else {
            safe.push(ch);
        }
    }
    safe
}

fn width(text: &str) -> usize {
    text.chars().map(terminal_char_cell_width).sum()
}

fn fit(text: &str, cols: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|ch| {
            used += terminal_char_cell_width(*ch);
            used <= cols
        })
        .collect()
}

fn progress_line(frame: &LocalProgressFrame, cols: usize) -> String {
    let amount = safe_text(&frame.amount);
    let ratio = frame
        .ratio
        .filter(|ratio| ratio.is_finite())
        .map(|r| r.clamp(0., 1.));
    let prefix = ratio.map_or_else(|| amount.clone(), |ratio| format!("{:3.0}%", ratio * 100.));
    let status = safe_text(&frame.status);
    let time = format!(
        "{:02}:{:02}:{:02}",
        frame.elapsed_secs / 3600,
        frame.elapsed_secs / 60 % 60,
        frame.elapsed_secs % 60
    );
    let speed = safe_text(&frame.speed);
    let mut tail = format!(" {time} {speed}");
    if !status.is_empty() {
        tail = format!(" {status}{tail}");
    }
    // Keep at least six cells for a useful bar, dropping secondary fields first.
    if width(&prefix) + width(&tail) + 9 > cols {
        tail = if status.is_empty() {
            format!(" {time}")
        } else {
            format!(" {status} {time}")
        };
    }
    if width(&prefix) + width(&tail) + 9 > cols {
        tail = if status.is_empty() {
            String::new()
        } else {
            format!(" {status}")
        };
    }
    let bar_width = cols
        .saturating_sub(width(&prefix) + width(&tail) + 3)
        .min(30);
    let bar = if let Some(ratio) = ratio.filter(|_| bar_width >= 6) {
        let filled = (ratio * bar_width as f64).floor() as usize;
        format!(
            " [{}{}]",
            "=".repeat(filled),
            " ".repeat(bar_width - filled)
        )
    } else {
        String::new()
    };
    fit(&format!("{prefix}{bar}{tail}"), cols)
}

impl TerminalCore {
    /// Returns false for updates from a finished or superseded task.
    pub fn apply_local_progress(&mut self, command: LocalProgressCommand) -> bool {
        let (id, frame, begin, finish) = match command {
            LocalProgressCommand::Begin { id, frame } => (id, frame, true, false),
            LocalProgressCommand::Update { id, frame } => (id, frame, false, false),
            LocalProgressCommand::Finish { id, frame } => (id, frame, false, true),
        };
        if begin {
            if id <= self.local_progress.last_id {
                return false;
            }
            self.suspend_local_progress();
            self.local_progress.last_id = id;
            self.local_progress.active = None;
            self.local_progress_new_line_if_needed();
            let title = fit(&safe_text(&frame.title), self.cols.saturating_sub(1));
            self.write_local_progress_text(&title);
            self.local_progress_new_line();
        } else if !self
            .local_progress
            .active
            .as_ref()
            .is_some_and(|active| active.id == id)
        {
            return false;
        } else if !self.local_progress.active.as_ref().unwrap().on_line {
            self.local_progress_new_line_if_needed();
        }
        self.erase_local_progress_line();
        self.write_local_progress_text(&progress_line(&frame, self.cols.saturating_sub(1)));
        if finish {
            self.local_progress_new_line();
            self.local_progress.active = None;
        } else {
            self.local_progress.active = Some(ActiveProgress {
                id,
                frame,
                on_line: true,
            });
        }
        self.sync_local_progress();
        true
    }

    /// End the editable line before unrelated output can move the host cursor.
    pub fn suspend_local_progress(&mut self) {
        if let Some(active) = self.local_progress.active.as_mut()
            && active.on_line
        {
            active.on_line = false;
            self.local_progress_new_line();
            self.sync_local_progress();
        }
    }

    /// A reconnect retires the old display token even before new bytes arrive.
    pub fn retire_local_progress(&mut self) {
        self.suspend_local_progress();
        self.local_progress.active = None;
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.cols == usize::from(cols).max(1) && self.rows == usize::from(rows).max(1) {
            return;
        }
        let active = self.local_progress.active.take();
        if active.as_ref().is_some_and(|active| active.on_line) {
            // Clear before reflow: a previously wide progress row must not wrap
            // into history and leave stale fragments behind.
            self.erase_local_progress_line();
        }
        self.resize_grid(cols, rows);
        if let Some(active) = &active
            && active.on_line
        {
            self.write_local_progress_text(&progress_line(
                &active.frame,
                self.cols.saturating_sub(1),
            ));
            self.sync_local_progress();
        }
        self.local_progress.active = active;
    }

    fn local_progress_new_line_if_needed(&mut self) {
        let cursor = &self.term.grid().cursor;
        let occupied = (0..self.cols).any(|col| {
            let cell = &self.term.grid()[cursor.point.line][Column(col)];
            cell.c != ' ' || cell.zerowidth().is_some_and(|chars| !chars.is_empty())
        });
        if cursor.point.column.0 != 0 || cursor.input_needs_wrap || occupied {
            self.local_progress_new_line();
        }
    }

    fn local_progress_new_line(&mut self) {
        self.term.carriage_return();
        self.term.linefeed();
    }

    fn erase_local_progress_line(&mut self) {
        let template = std::mem::take(&mut self.term.grid_mut().cursor.template);
        self.term.carriage_return();
        self.term.clear_line(LineClearMode::All);
        self.term.grid_mut().cursor.template = template;
    }

    fn write_local_progress_text(&mut self, text: &str) {
        let template = std::mem::take(&mut self.term.grid_mut().cursor.template);
        let charsets = std::mem::take(&mut self.term.grid_mut().cursor.charsets);
        for ch in text.chars() {
            self.term.input(ch);
        }
        self.term.grid_mut().cursor.charsets = charsets;
        self.term.grid_mut().cursor.template = template;
    }

    fn sync_local_progress(&mut self) {
        // No stream parser, prompt inference, recording, or protocol effects.
        self.sync_presentation_state();
        self.stamp_changed_lines();
    }
}
