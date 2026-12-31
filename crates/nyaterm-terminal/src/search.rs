//! Grid matching and coordinates shared by terminal search workers and presentation.

use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::{Column, Direction, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use regex_syntax::hir::{Hir, HirKind};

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

#[derive(Debug)]
pub(super) struct GridMatcher {
    grid: RegexSearch,
    projected: Option<regex::Regex>,
}

impl GridMatcher {
    pub(super) fn new(pattern: &str, is_regex: bool) -> Result<Self, String> {
        // Always validate against Alacritty before considering a faster path.
        let grid = RegexSearch::new(pattern).map_err(|error| error.to_string())?;
        let projected = if is_regex && pattern.len() <= 512 {
            compile_token_regex(pattern)
        } else {
            None
        };
        Ok(Self { grid, projected })
    }
}

/// A fixed sequence followed by a greedy, nonempty character run has
/// unambiguous start/end semantics in both engines. In particular, exclude
/// anchors, empty matches, alternation and nested or lazy repetition.
fn compile_token_regex(pattern: &str) -> Option<regex::Regex> {
    let hir = regex_syntax::parse(pattern).ok()?;
    let parts = match hir.kind() {
        HirKind::Concat(parts) => parts.as_slice(),
        _ => std::slice::from_ref(&hir),
    };
    let (last, prefix) = parts.split_last()?;
    let HirKind::Repetition(repeat) = last.kind() else {
        return None;
    };
    let atom = |part: &Hir| matches!(part.kind(), HirKind::Literal(_) | HirKind::Class(_));
    if !prefix.iter().all(atom) || !repeat.greedy || repeat.min == 0 || !atom(&repeat.sub) {
        return None;
    }
    regex::RegexBuilder::new(pattern)
        .size_limit(256 * 1024)
        .build()
        .ok()
}

/// The caller owns filtering and limits.
/// On a line we cannot represent, restart Alacritty at its first physical row.
pub(crate) fn visit_matches(
    term: &Term<NyaTermEventProxy>,
    query: &TerminalSearchQuery,
    mut start: Point,
    end: Point,
    matcher: &mut GridMatcher,
    mut visit: impl FnMut(Match) -> bool,
) {
    if !query.pattern.is_empty() && start.column == Column(0) && end.column == term.last_column() {
        let fallback = if let Some(regex) = matcher.projected.as_ref() {
            visit_projected::<false>(term, query, Some(regex), start, end, &mut visit)
        } else if query.regex {
            Some(start)
        } else if query.pattern.is_ascii() {
            visit_projected::<true>(term, query, None, start, end, &mut visit)
        } else if query.case_sensitive
            || query
                .pattern
                .chars()
                .all(|c| c.is_ascii() || ('\u{4e00}'..='\u{9fff}').contains(&c))
        {
            // Basic Han needs no case folding. Leave other case-insensitive
            // Unicode patterns to the original matcher.
            visit_projected::<false>(term, query, None, start, end, &mut visit)
        } else {
            Some(start)
        };
        let Some(resume) = fallback else { return };
        start = resume;
    }
    for found in RegexIter::new(start, end, Direction::Right, term, &mut matcher.grid) {
        if !visit(found) {
            break;
        }
    }
}

/// Return the first unprocessed point, or None on completion or early stop.
fn visit_projected<const ASCII: bool>(
    term: &Term<NyaTermEventProxy>,
    query: &TerminalSearchQuery,
    regex: Option<&regex::Regex>,
    mut start: Point,
    end: Point,
    visit: &mut impl FnMut(Match) -> bool,
) -> Option<Point> {
    let folded;
    let case_sensitive = query.case_sensitive || regex.is_some();
    let needle = if case_sensitive {
        query.pattern.as_bytes()
    } else {
        folded = query.pattern.to_ascii_lowercase();
        folded.as_bytes()
    };
    let finder = regex.is_none().then(|| memchr::memmem::Finder::new(needle));
    let cols = term.columns();
    let mut bytes = Vec::with_capacity(cols);
    let mut ends = Vec::new();
    while start.line <= end.line {
        bytes.clear();
        ends.clear();
        let mut line = start.line;
        loop {
            let row = &term.grid()[line];
            let valid = project_row::<ASCII>(row, &mut bytes, &mut ends, case_sensitive);
            if !valid {
                return Some(start);
            }
            if line == end.line || !row[term.last_column()].flags.contains(Flags::WRAPLINE) {
                break;
            }
            // Bound scratch space and time to first result on a huge wrap.
            if bytes.len() >= 16 * 1024 {
                return Some(start);
            }
            line += 1;
        }
        // Alacritty skips wide spacers before checking for a hard
        // newline. Keep its boundary behavior when a wide glyph may
        // contribute to a Unicode match across that boundary.
        if !ASCII
            && line < end.line
            && term.grid()[line + 1i32][Column(0)]
                .flags
                .contains(Flags::WIDE_CHAR)
        {
            break;
        }
        if !case_sensitive {
            bytes.make_ascii_lowercase();
        }
        let boundary = |byte: usize| {
            if ASCII {
                byte
            } else {
                ends.partition_point(|&n| n <= byte)
            }
        };
        let point = |offset: usize| {
            if line == start.line {
                Point::new(line, Column(offset))
            } else {
                Point::new(start.line + (offset / cols) as i32, Column(offset % cols))
            }
        };
        let mut emit = |left, right| visit(point(boundary(left))..=point(boundary(right) - 1));
        let complete = if let Some(finder) = &finder {
            finder
                .find_iter(&bytes)
                .all(|offset| emit(offset, offset + needle.len()))
        } else {
            let text = std::str::from_utf8(&bytes).expect("Unicode projection is UTF-8");
            regex
                .expect("regex or literal")
                .find_iter(text)
                .all(|m| emit(m.start(), m.end()))
        };
        if !complete {
            return None;
        }
        if line == end.line {
            return None;
        }
        start.line = line + 1;
    }
    Some(start)
}

const WIDE_FLAGS: Flags = Flags::WIDE_CHAR
    .union(Flags::WIDE_CHAR_SPACER)
    .union(Flags::LEADING_WIDE_CHAR_SPACER);

/// ASCII searches use one byte per column (0xff cannot match any needle byte).
/// For UTF-8 keep the exclusive byte end of each grid column. A wide glyph
/// contributes two equal ends so both columns are included in a match.
fn project_row<const ASCII: bool>(
    row: &Row<Cell>,
    bytes: &mut Vec<u8>,
    ends: &mut Vec<usize>,
    case_sensitive: bool,
) -> bool {
    // Write directly into the row slice in the common one-byte case. This
    // avoids growing and checking a Vec for each individual grid column.
    if ASCII {
        let offset = bytes.len();
        bytes.resize(offset + row.len(), 0);
        let output = &mut bytes[offset..];
        let mut simple = true;
        for (cell, dst) in row.into_iter().zip(output.iter_mut()) {
            *dst = cell.c as u8;
            simple &= cell.c.is_ascii() & !cell.flags.intersects(WIDE_FLAGS);
        }
        if !simple {
            let mut cells = row.into_iter().zip(output);
            while let Some((cell, dst)) = cells.next() {
                if cell.c.is_ascii() && !cell.flags.intersects(WIDE_FLAGS) {
                    continue;
                }
                *dst = 0xff;
                if !valid_glyph(cell, case_sensitive, || {
                    cells.next().map(|(c, spacer)| {
                        *spacer = 0xff;
                        c
                    })
                }) {
                    return false;
                }
            }
        }
        return true;
    }
    let mut cells = row.into_iter();
    while let Some(cell) = cells.next() {
        // RegexIter reads cell.c, not attached zero-width marks.
        if cell.c.is_ascii() && !cell.flags.intersects(WIDE_FLAGS) {
            bytes.push(cell.c as u8);
            ends.push(bytes.len());
        } else if valid_glyph(cell, case_sensitive, || cells.next()) {
            bytes.extend_from_slice(cell.c.encode_utf8(&mut [0; 4]).as_bytes());
            ends.push(bytes.len());
            if cell.flags.contains(Flags::WIDE_CHAR) {
                ends.push(bytes.len());
            }
        } else {
            return false;
        }
    }
    true
}

fn valid_glyph<'a>(
    cell: &Cell,
    case_sensitive: bool,
    next: impl FnOnce() -> Option<&'a Cell>,
) -> bool {
    // Keep malformed pairs, wide glyphs split at the margin, and Unicode
    // equivalents of ASCII letters on the original grid walker.
    if cell.c.is_ascii()
        || cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        || (!case_sensitive && matches!(cell.c, '\u{212a}' | '\u{017f}'))
    {
        return false;
    }
    !cell.flags.contains(Flags::WIDE_CHAR)
        || next().is_some_and(|c| c.flags.intersection(WIDE_FLAGS) == Flags::WIDE_CHAR_SPACER)
}

#[cfg(test)]
mod tests {
    use super::compile_token_regex;

    #[test]
    fn only_nonempty_greedy_tokens_use_the_projected_matcher() {
        for source in [r"(?i:status=[0-9]+)", r"(?-i:\d+)", "a{1,3}", "[a-z]+"] {
            assert!(compile_token_regex(source).is_some(), "{source}");
        }
        for source in [
            "^a+", "a+$", "a*", "a+?", "(a+)", "a+|b+", r"\ba+", "(?:a+)+", "a+b+",
        ] {
            assert!(compile_token_regex(source).is_none(), "{source}");
        }
    }
}
