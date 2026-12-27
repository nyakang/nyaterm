//! Filter control strings before replaying untrusted UTF-8 recordings.
//! Keep only a short prefix while identifying commands. In particular, never
//! buffer, decode, or forward an image payload, even across event boundaries.

#[derive(Default)]
pub struct PlaybackTextFilter {
    state: State,
    prefix: String,
    graphics: bool,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Text,
    Escape,
    Osc,
    Dcs,
    Apc,
    Skip {
        escaped: bool,
        osc: bool,
    },
}

impl PlaybackTextFilter {
    pub fn saw_binary_graphics(&self) -> bool {
        self.graphics
    }

    pub fn push(&mut self, text: &str) -> String {
        let mut output = String::with_capacity(text.len());
        for c in text.chars() {
            self.state = match self.state {
                State::Text if c == '\x1b' => State::Escape,
                State::Text => {
                    output.push(c);
                    State::Text
                }
                State::Escape => match c {
                    ']' => State::Osc,
                    'P' => State::Dcs,
                    '_' => State::Apc,
                    '\x1b' => State::Escape,
                    _ => {
                        output.push('\x1b');
                        output.push(c);
                        State::Text
                    }
                },
                State::Osc => {
                    const BLOCK: [&str; 4] =
                        ["52;", "1337;File=", "1337;MultipartFile=", "1337;FilePart="];
                    self.prefix.push(c);
                    if BLOCK.contains(&self.prefix.as_str()) {
                        self.graphics |= self.prefix.starts_with("1337;");
                        self.prefix.clear();
                        State::Skip {
                            escaped: false,
                            osc: true,
                        }
                    } else if BLOCK.iter().any(|s| s.starts_with(&self.prefix)) {
                        State::Osc
                    } else {
                        output.push_str("\x1b]");
                        output.push_str(&self.prefix);
                        self.prefix.clear();
                        State::Text
                    }
                }
                State::Dcs if ('0'..='?').contains(&c) => State::Dcs,
                State::Dcs | State::Apc => {
                    self.graphics |=
                        matches!((self.state, c), (State::Dcs, 'q') | (State::Apc, 'G'));
                    State::Skip {
                        escaped: c == '\x1b',
                        osc: false,
                    }
                }
                State::Skip { escaped, osc } => {
                    if (escaped && c == '\\')
                        || (osc && c == '\x07')
                        || matches!(c, '\x18' | '\x1a' | '\u{9c}')
                    {
                        State::Text
                    } else {
                        State::Skip {
                            escaped: c == '\x1b',
                            osc,
                        }
                    }
                }
            };
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::PlaybackTextFilter;
    #[test]
    fn skips_images_and_clipboard_at_every_boundary_and_preserves_links() {
        for payload in [
            "\x1bP0;1;0qabc\x1b\\",
            "\x1b_Gabc\x1b\\",
            "\x1b]1337;File=x:abc\x07",
            "\x1b]52;c;abc\x1b\\",
        ] {
            let input = format!("a{payload}\x1b[31mb\x1b]8;;https://example.org\x1b\\c");
            for i in 0..=input.len() {
                let mut filter = PlaybackTextFilter::default();
                let text = filter.push(&input[..i]) + &filter.push(&input[i..]);
                assert_eq!(text, "a\x1b[31mb\x1b]8;;https://example.org\x1b\\c");
                assert_eq!(filter.saw_binary_graphics(), !payload.contains("]52;"));
            }
        }
    }
}
