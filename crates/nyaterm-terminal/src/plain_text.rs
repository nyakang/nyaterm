//! Bulk write path for plain ASCII output.
//!
//! The VT parser charges every byte for a trip through the escape state
//! machine, and every character for a `Handler::input` call even when the
//! session only streams printable ASCII. That is exactly the shape of `cat` on
//! a large log, so the parser ends up capping the terminal at roughly a tenth
//! of what the grid and the renderer can absorb.
//!
//! This module bypasses both costs for such runs: it tracks enough of the
//! parser state to know when the next byte is printed rather than interpreted,
//! writes the cells of a whole run directly, and leaves everything else to the
//! parser. The tracker mirrors `vte` 0.15's transition table, so any byte that
//! could change state still goes through the real parser.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{CharsetIndex, StandardCharset};

/// Flags that mark a cell as part of a wide glyph.
///
/// Overwriting those needs the neighbour cleanup `Term::input` performs, so a
/// run touching one is handed back to the parser instead.
const WIDE_CELL_FLAGS: Flags = Flags::WIDE_CHAR
    .union(Flags::WIDE_CHAR_SPACER)
    .union(Flags::LEADING_WIDE_CHAR_SPACER);

/// Byte position inside the VT parser's escape state machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ParserState {
    /// Printable bytes are drawn and only `ESC` leaves this state.
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    DcsPassthrough,
    DcsIgnore,
    OscString,
    SosPmApcString,
}

/// Tracks the parser state so a printable run is only written directly while
/// the parser would have printed its bytes.
///
/// Only the state machine's position matters here: parameters, intermediates
/// and the pending UTF-8 codepoint do not change whether the next printable
/// byte is drawn, and the parser keeps handling those bytes itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PlainTextStream {
    state: ParserState,
}

impl PlainTextStream {
    pub(crate) fn is_ground(&self) -> bool {
        self.state == ParserState::Ground
    }

    /// Track bytes that were handed to the parser, in the same order.
    pub(crate) fn advance(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.advance_byte(byte);
        }
    }

    pub(crate) fn advance_byte(&mut self, byte: u8) {
        use ParserState::*;
        self.state = match self.state {
            Ground => {
                if byte == 0x1B {
                    Escape
                } else {
                    // Ground executes C0/C1 controls without leaving the state,
                    // and printable bytes never do either.
                    Ground
                }
            }
            Escape => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => Escape,
                0x20..=0x2F => EscapeIntermediate,
                0x30..=0x4F => Ground,
                0x50 => DcsEntry,
                0x51..=0x57 => Ground,
                0x58 => SosPmApcString,
                0x59..=0x5A => Ground,
                0x5B => CsiEntry,
                0x5C => Ground,
                0x5D => OscString,
                0x5E..=0x5F => SosPmApcString,
                0x60..=0x7E => Ground,
                0x18 | 0x1A => Ground,
                _ => Escape,
            },
            EscapeIntermediate => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F | 0x20..=0x2F => EscapeIntermediate,
                0x30..=0x7E => Ground,
                0x7F => EscapeIntermediate,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => EscapeIntermediate,
            },
            CsiEntry => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => CsiEntry,
                0x20..=0x2F => CsiIntermediate,
                0x30..=0x3F => CsiParam,
                0x40..=0x7E => Ground,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => CsiEntry,
            },
            CsiParam => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => CsiParam,
                0x20..=0x2F => CsiIntermediate,
                0x30..=0x3B => CsiParam,
                0x3C..=0x3F => CsiIgnore,
                0x40..=0x7E => Ground,
                0x7F => CsiParam,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => CsiParam,
            },
            CsiIntermediate => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F | 0x20..=0x2F => CsiIntermediate,
                0x30..=0x3F => CsiIgnore,
                0x40..=0x7E => Ground,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => CsiIntermediate,
            },
            CsiIgnore => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F | 0x20..=0x3F => CsiIgnore,
                0x40..=0x7E => Ground,
                0x7F => CsiIgnore,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => CsiIgnore,
            },
            DcsEntry => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => DcsEntry,
                0x20..=0x2F => DcsIntermediate,
                0x30..=0x3F => DcsParam,
                0x40..=0x7E => DcsPassthrough,
                0x7F => DcsEntry,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => DcsEntry,
            },
            DcsParam => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F => DcsParam,
                0x20..=0x2F => DcsIntermediate,
                0x30..=0x3B => DcsParam,
                0x3C..=0x3F => DcsIgnore,
                0x40..=0x7E => DcsPassthrough,
                0x7F => DcsParam,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => DcsParam,
            },
            DcsIntermediate => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x1F | 0x20..=0x2F => DcsIntermediate,
                0x30..=0x3F => DcsIgnore,
                0x40..=0x7E => DcsPassthrough,
                0x7F => DcsIntermediate,
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => DcsIntermediate,
            },
            DcsPassthrough => match byte {
                0x00..=0x17 | 0x19 | 0x1C..=0x7E | 0x7F => DcsPassthrough,
                0x18 | 0x1A | 0x9C => Ground,
                0x1B => Escape,
                _ => DcsPassthrough,
            },
            DcsIgnore | SosPmApcString => match byte {
                0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => self.state,
            },
            OscString => match byte {
                0x07 | 0x18 | 0x1A => Ground,
                0x1B => Escape,
                _ => OscString,
            },
        };
    }
}

/// Length of the printable ASCII run that starts `bytes`.
pub(crate) fn plain_run_len(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .position(|byte| !matches!(byte, b' '..=b'~'))
        .unwrap_or(bytes.len())
}

/// Draw `run` directly, returning how many bytes were consumed.
///
/// Zero means the caller must hand the whole run to the parser: either the
/// terminal state needs the parser's own bookkeeping, or a wide glyph is in the
/// way. A short count leaves the remainder to the parser as well, which is how
/// the caller stays in charge of ordering.
///
/// `no_wide_cells` tells the copy that no cell of the grid can hold a wide
/// glyph, which retires the per-cell guard; the caller only passes it while the
/// grid is known to be ASCII-only.
pub(crate) fn write_plain_ascii<T: EventListener>(
    term: &mut Term<T>,
    run: &[u8],
    no_wide_cells: bool,
) -> usize {
    if run.is_empty() || term.mode().contains(TermMode::INSERT) {
        return 0;
    }
    if !charsets_are_ascii(term) {
        return 0;
    }

    let columns = term.columns();
    let last_column = columns.saturating_sub(1);
    // The template is per-cursor state, so a run shares one clone per cell
    // only for its colours; the hyperlink payload is shared by reference.
    let template = term.grid().cursor.template.clone();
    let fg = template.fg;
    let bg = template.bg;
    let flags = template.flags;
    let hyperlink = template.extra.clone();
    let mut consumed = 0;
    while consumed < run.len() {
        // A pending wrap is the parser's call to make: it also flags the line
        // and scrolls when the cursor sits at the bottom of the region. Hand
        // the rest back and let it take the one byte that wraps.
        if term.grid().cursor.input_needs_wrap {
            return consumed;
        }
        let line = term.grid().cursor.point.line;
        let column = term.grid().cursor.point.column.0.min(last_column);
        let take = (columns - column).min(run.len() - consumed);
        let range = Column(column)..Column(column + take);

        // The wide-cell check is fused into the copy: a cell that already holds
        // a wide glyph stops the run, and the parser clears the pair. Checking
        // it here instead of in a pass of its own keeps the run to one sweep
        // over the destination cells.
        let mut written = 0;
        if no_wide_cells {
            // Grid holds ASCII only, so no cell can be a wide glyph: the run
            // copy needs no per-cell guard at all.
            for (cell, &byte) in term.grid_mut()[line][range]
                .iter_mut()
                .zip(&run[consumed..])
            {
                cell.c = char::from(byte);
                cell.fg = fg;
                cell.bg = bg;
                cell.flags = flags;
                match &hyperlink {
                    Some(link) => cell.extra = Some(link.clone()),
                    None => cell.extra = None,
                }
                written += 1;
            }
        } else {
            for (cell, &byte) in term.grid_mut()[line][range]
                .iter_mut()
                .zip(&run[consumed..])
            {
                if cell.flags.intersects(WIDE_CELL_FLAGS) {
                    break;
                }
                cell.c = char::from(byte);
                cell.fg = fg;
                cell.bg = bg;
                cell.flags = flags;
                match &hyperlink {
                    Some(link) => cell.extra = Some(link.clone()),
                    None => cell.extra = None,
                }
                written += 1;
            }
        }
        if written == 0 {
            return consumed;
        }

        consumed += written;
        let cursor = &mut term.grid_mut().cursor;
        let next = column + written;
        if next < columns {
            cursor.point.column = Column(next);
            cursor.input_needs_wrap = false;
        } else {
            // The parser leaves the cursor on the filled cell and defers the
            // move to the next write, so mirror that.
            cursor.point.column = Column(last_column);
            cursor.input_needs_wrap = true;
        }
    }
    consumed
}

/// Whether every configured charset maps ASCII to itself.
///
/// The active set is not exposed, so this checks all four: with all of them
/// ASCII the mapping is the identity whichever one is selected. Sessions that
/// designate a line-drawing set keep using the parser.
fn charsets_are_ascii<T>(term: &Term<T>) -> bool {
    let charsets = &term.grid().cursor.charsets;
    [
        CharsetIndex::G0,
        CharsetIndex::G1,
        CharsetIndex::G2,
        CharsetIndex::G3,
    ]
    .into_iter()
    .all(|index| charsets[index] == StandardCharset::Ascii)
}

#[cfg(test)]
mod tests {
    use super::{PlainTextStream, plain_run_len};

    #[test]
    fn plain_run_stops_at_the_first_byte_the_parser_interprets() {
        assert_eq!(plain_run_len(b"hello"), 5);
        assert_eq!(plain_run_len(b"hello\nworld"), 5);
        assert_eq!(plain_run_len(b"\x1b[31mred"), 0);
        assert_eq!(plain_run_len(br"tab	inside"), 3);
        assert_eq!(plain_run_len("中".as_bytes()), 0);
        assert_eq!(plain_run_len(b""), 0);
    }

    #[test]
    fn printable_bytes_never_leave_ground() {
        let mut stream = PlainTextStream::default();
        stream.advance(b"log line 1\nlog line 2\r\n\t~");
        assert!(stream.is_ground());
    }

    #[test]
    fn escape_sequences_round_trip_back_to_ground() {
        let mut stream = PlainTextStream::default();
        stream.advance(b"\x1b[1;32mX");
        assert!(stream.is_ground());
        stream.advance(b"\x1b]0;title\x07after");
        assert!(stream.is_ground());
        stream.advance(b"\x1bP1;2qpayload\x1b\\after");
        assert!(stream.is_ground());
    }

    #[test]
    fn unfinished_sequences_keep_the_bulk_path_away() {
        let mut stream = PlainTextStream::default();
        stream.advance(b"\x1b[");
        assert!(!stream.is_ground());
        stream.advance(b"38;5;1");
        assert!(!stream.is_ground());
        stream.advance(b"m");
        assert!(stream.is_ground());

        let mut osc = PlainTextStream::default();
        osc.advance(b"\x1b]2;window");
        assert!(!osc.is_ground());
        osc.advance(b"\x07");
        assert!(osc.is_ground());
    }

    #[test]
    fn cancel_bytes_return_to_ground_from_any_state() {
        for sequence in [
            &b"\x1bPq"[..],
            &b"\x1b[12;"[..],
            &b"\x1b]8;;http"[..],
            &b"\x1b "[..],
        ] {
            let mut stream = PlainTextStream::default();
            stream.advance(sequence);
            assert!(!stream.is_ground(), "{sequence:?} should leave ground");
            stream.advance(b"\x18");
            assert!(stream.is_ground(), "{sequence:?} should cancel to ground");
        }
    }
}
