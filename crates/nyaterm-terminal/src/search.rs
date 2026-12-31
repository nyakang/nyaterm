//! Grid matching and coordinates shared by terminal search workers and presentation.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

use crate::selection::{TerminalBufferCellPos, TerminalSelection};
use crate::{NyaTermEventProxy, TerminalHistoryState, TerminalSearchQuery};

#[derive(Debug, Clone)]
pub struct TerminalBufferMatch {
    pub line_index: usize,
    /// Half-open character column range on the matched line.
    pub start_col: usize,
    pub end_col: usize,
}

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

/// Iterate hard ASCII rows without running both directions of the grid DFA
/// for every literal hit. On a complex row, hand the entire remaining range
/// back to Alacritty, so we never split soft wraps or reinterpret wide cells.
/// The caller still compiles the original regex and owns filtering and limits.
pub(crate) fn visit_matches(
    term: &Term<NyaTermEventProxy>,
    query: &TerminalSearchQuery,
    mut start: Point,
    end: Point,
    regex: &mut RegexSearch,
    mut visit: impl FnMut(Match) -> bool,
) {
    if !query.regex
        && query.pattern.is_ascii()
        && !query.pattern.is_empty()
        && start.column == Column(0)
        && end.column == term.last_column()
    {
        let folded;
        let needle = if query.case_sensitive {
            query.pattern.as_bytes()
        } else {
            folded = query.pattern.to_ascii_lowercase();
            folded.as_bytes()
        };
        let finder = memchr::memmem::Finder::new(needle);
        let mut bytes = Vec::with_capacity(term.columns());
        let complex = Flags::WIDE_CHAR
            | Flags::WIDE_CHAR_SPACER
            | Flags::LEADING_WIDE_CHAR_SPACER
            | Flags::WRAPLINE;
        'rows: while start.line <= end.line {
            bytes.clear();
            for cell in &term.grid()[start.line] {
                if !cell.c.is_ascii() || cell.flags.intersects(complex) {
                    break 'rows;
                }
                // RegexIter reads cell.c, not the attached zero-width marks.
                bytes.push(cell.c as u8);
            }
            if !query.case_sensitive {
                bytes.make_ascii_lowercase();
            }
            for col in finder.find_iter(&bytes) {
                let first = Point::new(start.line, Column(col));
                let last = Point::new(start.line, Column(col + needle.len() - 1));
                if !visit(first..=last) {
                    return;
                }
            }
            if start.line == end.line {
                return;
            }
            start.line += 1;
        }
    }
    for found in RegexIter::new(start, end, Direction::Right, term, regex) {
        if !visit(found) {
            break;
        }
    }
}
