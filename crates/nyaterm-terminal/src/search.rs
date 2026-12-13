//! Coordinates shared by terminal search workers and presentation.

#[derive(Debug, Clone)]
pub struct TerminalBufferMatch {
    pub line_index: usize,
    /// Half-open character column range on the matched line.
    pub start_col: usize,
    pub end_col: usize,
}

use crate::TerminalHistoryState;
use crate::selection::{TerminalBufferCellPos, TerminalSelection};

/// Absolute cell boundaries and their original history coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalSearchSelection {
    selection: TerminalSelection,
    history: TerminalHistoryState,
}

impl TerminalSearchSelection {
    pub fn capture(
        mut selection: TerminalSelection,
        history: TerminalHistoryState,
    ) -> Option<Self> {
        if selection.all_buffer {
            // Freeze Select All so subsequent output cannot extend the scope.
            selection = TerminalSelection::from_range(
                TerminalBufferCellPos::new(0, 0),
                TerminalBufferCellPos::new(
                    history
                        .scrollback_len
                        .saturating_add(history.viewport_rows)
                        .checked_sub(1)?,
                    history.cols.checked_sub(1)?,
                ),
            );
        }
        (!selection.is_empty()).then_some(Self { selection, history })
    }

    pub fn resolve(self, current: TerminalHistoryState) -> Option<TerminalSelection> {
        self.selection.reanchored_history(self.history, current)
    }
}
