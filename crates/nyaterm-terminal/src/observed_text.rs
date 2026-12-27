//! Incremental visible text extraction for output observers, independent of snapshots.
use alacritty_terminal::vte::{Parser, Perform};

pub struct ObservedText {
    parser: Parser,
    /// Whether the parser is between sequences, so plain text can be handed
    /// through as a whole instead of being parsed character by character.
    /// A chunk carrying an escape byte may leave a sequence open, and the next
    /// chunk then has to go through the parser again to be sure.
    between_sequences: bool,
}

impl Default for ObservedText {
    fn default() -> Self {
        Self {
            parser: Parser::default(),
            between_sequences: true,
        }
    }
}

impl ObservedText {
    pub fn feed(&mut self, text: &str, mut output: impl FnMut(&str)) {
        struct Sink<'a, F>(&'a mut F);
        impl<F: FnMut(&str)> Perform for Sink<'_, F> {
            fn print(&mut self, c: char) {
                let mut bytes = [0; 4];
                self.0(c.encode_utf8(&mut bytes));
            }
            fn execute(&mut self, byte: u8) {
                match byte {
                    b'\r' => self.0("\r"),
                    b'\n' => self.0("\n"),
                    b'\t' => self.0("\t"),
                    _ => {}
                }
            }
        }
        let plain = is_plain_text(text);
        if plain && self.between_sequences {
            // Nothing in a plain chunk can move the parser: every byte is
            // printed as-is, so one callback replaces one per character.
            if !text.is_empty() {
                output(text);
            }
            return;
        }
        self.parser.advance(&mut Sink(&mut output), text.as_bytes());
        self.between_sequences = plain;
    }
}

/// Plain visible ASCII: no escape byte and no control byte that the sink would
/// drop or act on beyond the three it forwards.
///
/// Word-at-a-time so a multi-hundred-megabyte flood spends milliseconds here
/// instead of the per-byte iterator it used to walk.
fn is_plain_text(text: &str) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let bytes = text.as_bytes();
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes(chunk.try_into().expect("eight byte chunk"));
        // Any byte with the high bit set is non-ASCII.
        if word & HIGH != 0 {
            return false;
        }
        if has_byte_below(word, 0x20) || has_zero_byte(word ^ (ONES * 0x7f)) {
            for &byte in chunk {
                if !matches!(byte, 0x20..=0x7e | b'\t' | b'\n' | b'\r') {
                    return false;
                }
            }
        }
    }
    chunks
        .remainder()
        .iter()
        .all(|byte| matches!(byte, 0x20..=0x7e | b'\t' | b'\n' | b'\r'))
}

/// Whether any of the eight bytes in `word` is below `limit` (classic SWAR test).
#[inline]
fn has_byte_below(word: u64, limit: u8) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    word.wrapping_sub(ONES * u64::from(limit)) & !word & HIGH != 0
}

/// Whether any of the eight bytes in `word` is zero.
#[inline]
fn has_zero_byte(word: u64) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    word.wrapping_sub(ONES) & !word & HIGH != 0
}

#[cfg(test)]
mod tests {
    use super::ObservedText;

    #[test]
    fn split_control_sequences_hide_payloads_and_preserve_unicode_text() {
        let mut parser = ObservedText::default();
        let mut visible = String::new();
        for part in [
            "\x1b]0;hidden",
            " title\x1b",
            "\\\x1b[3",
            "1m中",
            "文\x1b[0m\r\nready",
        ] {
            parser.feed(part, |text| visible.push_str(text));
        }
        assert_eq!(visible, "中文\r\nready");
    }

    #[test]
    fn plain_text_reaches_the_observer_unchanged() {
        let mut parser = ObservedText::default();
        let mut visible = String::new();
        for part in ["one\r\n", "two\r\n", "three"] {
            parser.feed(part, |text| visible.push_str(text));
        }
        assert_eq!(visible, "one\r\ntwo\r\nthree");
    }
}
