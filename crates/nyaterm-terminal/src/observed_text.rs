//! Incremental visible text extraction for output observers, independent of snapshots.
use alacritty_terminal::vte::{Parser, Perform};

#[derive(Default)]
pub struct ObservedText {
    parser: Parser,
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
        self.parser.advance(&mut Sink(&mut output), text.as_bytes());
    }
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
}
