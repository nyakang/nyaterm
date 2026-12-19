//! Telnet framing and option negotiation for the server side.
//!
//! The client-side codec in `telnet_codec` deliberately throws subnegotiation
//! payloads away, so a server that needs the NAWS window size and the TERM type
//! cannot reuse it. This decoder keeps the payload behind a bounded buffer and
//! reports it through [`Frame::Subnegotiation`].
//!
//! Only the options a shell needs are negotiated: NAWS and TTYPE from the
//! client, ECHO and SUPPRESS-GO-AHEAD from us. Everything else is refused, and
//! binary mode is never entered, so every output byte still needs IAC escaping.

use std::fmt;

pub(super) const IAC: u8 = 255;
pub(super) const SB: u8 = 250;
pub(super) const WILL: u8 = 251;
pub(super) const WONT: u8 = 252;
pub(super) const DO: u8 = 253;
pub(super) const DONT: u8 = 254;
pub(super) const SE: u8 = 240;

pub(super) const OPT_ECHO: u8 = 1;
pub(super) const OPT_SGA: u8 = 3;
pub(super) const OPT_TTYPE: u8 = 24;
pub(super) const OPT_NAWS: u8 = 31;

/// Subcommand of the TTYPE option that carries the terminal name.
pub(super) const TTYPE_IS: u8 = 0;

/// Longest subnegotiation payload kept; anything longer is dropped so a client
/// cannot grow server memory through one escape sequence.
const SUB_NEGOTIATION_LIMIT: usize = 256;

/// Longest accepted terminal name.
const TERM_LIMIT: usize = 64;

/// Smallest and largest window dimension accepted from NAWS. Zero means "not
/// reported" and out-of-range values come from broken clients.
const DIMENSION_LIMIT: u16 = 1000;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Frame {
    Data(Vec<u8>),
    Negotiation { command: u8, option: u8 },
    Subnegotiation { option: u8, payload: Vec<u8> },
}

enum State {
    Data,
    Iac,
    Negotiate(u8),
    SubnegotiationOption,
    Subnegotiation(u8),
    SubnegotiationIac(u8),
}

/// Incremental decoder. Feed it whatever arrived; it keeps the partial escape
/// sequence for the next chunk.
pub(super) struct Decoder {
    state: State,
    payload: Vec<u8>,
    overflow: bool,
    data: Vec<u8>,
}

impl Default for Decoder {
    fn default() -> Self {
        Self {
            state: State::Data,
            payload: Vec::new(),
            overflow: false,
            data: Vec::new(),
        }
    }
}

impl Decoder {
    pub(super) fn decode(&mut self, input: &[u8]) -> Vec<Frame> {
        let mut frames = Vec::new();
        for &byte in input {
            self.step(byte, &mut frames);
        }
        self.flush(&mut frames);
        frames
    }

    fn flush(&mut self, frames: &mut Vec<Frame>) {
        if !self.data.is_empty() {
            frames.push(Frame::Data(std::mem::take(&mut self.data)));
        }
    }

    fn step(&mut self, byte: u8, frames: &mut Vec<Frame>) {
        match self.state {
            State::Data => {
                if byte == IAC {
                    self.flush(frames);
                    self.state = State::Iac;
                } else {
                    self.data.push(byte);
                }
            }
            State::Iac => match byte {
                IAC => {
                    self.data.push(IAC);
                    self.state = State::Data;
                }
                WILL | WONT | DO | DONT => self.state = State::Negotiate(byte),
                SB => self.state = State::SubnegotiationOption,
                _ => self.state = State::Data,
            },
            State::Negotiate(command) => {
                frames.push(Frame::Negotiation {
                    command,
                    option: byte,
                });
                self.state = State::Data;
            }
            State::SubnegotiationOption => {
                self.payload.clear();
                self.overflow = false;
                self.state = State::Subnegotiation(byte);
            }
            State::Subnegotiation(option) => {
                if byte == IAC {
                    self.state = State::SubnegotiationIac(option);
                } else {
                    self.push_payload(byte);
                }
            }
            State::SubnegotiationIac(option) => match byte {
                SE => {
                    if self.overflow {
                        // A truncated payload cannot describe a window or a
                        // terminal, so it is dropped rather than guessed at.
                        self.payload.clear();
                        self.overflow = false;
                    } else {
                        frames.push(Frame::Subnegotiation {
                            option,
                            payload: std::mem::take(&mut self.payload),
                        });
                    }
                    self.state = State::Data;
                }
                IAC => {
                    self.push_payload(IAC);
                    self.state = State::Subnegotiation(option);
                }
                _ => self.state = State::Subnegotiation(option),
            },
        }
    }

    fn push_payload(&mut self, byte: u8) {
        if self.payload.len() >= SUB_NEGOTIATION_LIMIT {
            self.overflow = true;
            self.payload.clear();
            return;
        }
        if !self.overflow {
            self.payload.push(byte);
        }
    }
}

/// Escape application output so a shell byte that happens to be `0xFF` is not
/// read as the start of a command. Line endings pass through untouched.
pub(super) fn escape(data: &[u8]) -> Vec<u8> {
    if !data.contains(&IAC) {
        return data.to_vec();
    }
    let mut escaped = Vec::with_capacity(data.len() + 8);
    for &byte in data {
        escaped.push(byte);
        if byte == IAC {
            escaped.push(IAC);
        }
    }
    escaped
}

/// Turn Telnet line endings into the single CR an interactive shell expects.
///
/// Clients send CR NUL or CR LF for Enter. Both must become one CR, otherwise a
/// strict shell reads two line endings as an empty command. A bare LF and a NUL
/// that does not follow a CR keep their meaning; the latter is dropped because
/// it is padding. The state survives chunk boundaries.
#[derive(Default)]
pub(super) struct InputNormalizer {
    after_cr: bool,
}

impl InputNormalizer {
    pub(super) fn normalize(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &byte in input {
            if self.after_cr {
                self.after_cr = false;
                match byte {
                    0 => continue,
                    b'\n' => continue,
                    _ => {}
                }
            }
            match byte {
                b'\r' => {
                    out.push(b'\r');
                    self.after_cr = true;
                }
                0 => continue,
                _ => out.push(byte),
            }
        }
        out
    }
}

/// The options this server has negotiated for one connection.
pub(super) struct Options {
    naws_active: bool,
    ttype_active: bool,
    echo_offered: bool,
    sga_offered: bool,
    cols: u16,
    rows: u16,
    term: Option<String>,
    default_term: String,
}

impl Options {
    pub(super) fn new(default_term: &str, cols: u16, rows: u16) -> Self {
        Self {
            naws_active: false,
            ttype_active: false,
            echo_offered: false,
            sga_offered: false,
            cols,
            rows,
            term: None,
            default_term: default_term.to_string(),
        }
    }

    /// What the server asks for as soon as a client connects.
    pub(super) fn initial(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        // Window size and terminal type come from the client.
        out.extend_from_slice(&[IAC, DO, OPT_NAWS]);
        out.extend_from_slice(&[IAC, DO, OPT_TTYPE]);
        // We echo, because the login prompt reads the password its own way, and
        // we keep the connection char-at-a-time.
        out.extend_from_slice(&[IAC, WILL, OPT_ECHO]);
        out.extend_from_slice(&[IAC, WILL, OPT_SGA]);
        out
    }

    pub(super) fn cols(&self) -> u16 {
        self.cols
    }

    pub(super) fn rows(&self) -> u16 {
        self.rows
    }

    pub(super) fn term(&self) -> &str {
        self.term.as_deref().unwrap_or(&self.default_term)
    }

    /// Reply to one `WILL`/`WONT`/`DO`/`DONT`. An empty reply means the option
    /// was already settled in that direction and answering again would loop.
    pub(super) fn negotiate(&mut self, command: u8, option: u8) -> Vec<u8> {
        match (command, option) {
            (WILL, OPT_NAWS) => {
                self.naws_active = true;
                vec![IAC, DO, option]
            }
            (WILL, OPT_TTYPE) => {
                self.ttype_active = true;
                vec![IAC, DO, option]
            }
            (WILL, _) => vec![IAC, DONT, option],
            (WONT, OPT_NAWS) => {
                self.naws_active = false;
                Vec::new()
            }
            (WONT, OPT_TTYPE) => {
                self.ttype_active = false;
                Vec::new()
            }
            (WONT, _) => Vec::new(),
            (DO, OPT_ECHO) => {
                self.echo_offered = true;
                vec![IAC, WILL, option]
            }
            (DO, OPT_SGA) => {
                self.sga_offered = true;
                vec![IAC, WILL, option]
            }
            (DO, _) => vec![IAC, WONT, option],
            (DONT, OPT_ECHO) => {
                let reply = self.echo_offered;
                self.echo_offered = false;
                if reply {
                    vec![IAC, WONT, option]
                } else {
                    Vec::new()
                }
            }
            (DONT, OPT_SGA) => {
                let reply = self.sga_offered;
                self.sga_offered = false;
                if reply {
                    vec![IAC, WONT, option]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Absorb a subnegotiation payload. Returns true when it changed the window
    /// size, which the caller forwards to the live pseudo terminal.
    pub(super) fn subnegotiate(&mut self, option: u8, payload: &[u8]) -> bool {
        match option {
            OPT_NAWS => {
                if payload.len() < 4 || !self.naws_active {
                    return false;
                }
                let cols = u16::from_be_bytes([payload[0], payload[1]]);
                let rows = u16::from_be_bytes([payload[2], payload[3]]);
                let cols = clamp_dimension(cols);
                let rows = clamp_dimension(rows);
                let (Some(cols), Some(rows)) = (cols, rows) else {
                    return false;
                };
                if cols == self.cols && rows == self.rows {
                    return false;
                }
                self.cols = cols;
                self.rows = rows;
                true
            }
            OPT_TTYPE => {
                if payload.first() != Some(&TTYPE_IS) || !self.ttype_active {
                    return false;
                }
                let name: Vec<u8> = payload[1..]
                    .iter()
                    .copied()
                    .take_while(|byte| (0x20..=0x7e).contains(byte))
                    .collect();
                let name = String::from_utf8_lossy(&name).trim().to_string();
                if name.is_empty() || name.len() > TERM_LIMIT {
                    return false;
                }
                self.term = Some(name);
                false
            }
            _ => false,
        }
    }
}

fn clamp_dimension(value: u16) -> Option<u16> {
    if value == 0 {
        return None;
    }
    Some(value.min(DIMENSION_LIMIT))
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DO, DONT, Decoder, Frame, IAC, InputNormalizer, Options, SB, SE, TTYPE_IS, WILL, WONT,
        escape,
    };

    fn data(frames: &[Frame]) -> Vec<u8> {
        let mut out = Vec::new();
        for frame in frames {
            if let Frame::Data(bytes) = frame {
                out.extend_from_slice(bytes);
            }
        }
        out
    }

    #[test]
    fn a_command_split_across_chunks_is_kept_until_it_is_complete() {
        let mut decoder = Decoder::default();
        // Data before the partial escape is delivered, the escape itself waits.
        assert_eq!(data(&decoder.decode(b"ab\xff")), b"ab");
        let frames = decoder.decode(&[WILL, 31]);
        assert!(frames.iter().all(|frame| !matches!(frame, Frame::Data(_))));
        assert_eq!(
            frames.last(),
            Some(&Frame::Negotiation {
                command: WILL,
                option: 31
            })
        );
    }

    #[test]
    fn an_escaped_iac_becomes_one_data_byte() {
        let mut decoder = Decoder::default();
        let frames = decoder.decode(&[IAC, IAC, b'x']);
        assert_eq!(data(&frames), vec![IAC, b'x']);
    }

    #[test]
    fn naws_payload_is_reported_after_both_iac_bytes_are_unescaped() {
        let mut decoder = Decoder::default();
        let mut frames = decoder.decode(&[IAC, SB, 31, 0, 80, 0, 24, IAC, SE]);
        assert_eq!(
            frames.pop(),
            Some(Frame::Subnegotiation {
                option: 31,
                payload: vec![0, 80, 0, 24]
            })
        );
    }

    #[test]
    fn an_oversized_subnegotiation_is_dropped_instead_of_growing_memory() {
        let mut decoder = Decoder::default();
        let mut input = vec![IAC, SB, 24];
        input.extend(std::iter::repeat_n(b'A', 300));
        input.extend_from_slice(&[IAC, SE]);
        let frames = decoder.decode(&input);
        assert!(
            !frames
                .iter()
                .any(|frame| matches!(frame, Frame::Subnegotiation { .. }))
        );
    }

    #[test]
    fn output_escaping_reserves_iac_and_keeps_line_endings() {
        assert_eq!(escape(b"a\r\n"), b"a\r\n".to_vec());
        assert_eq!(escape(&[0xff, b'\r']), vec![0xff, 0xff, b'\r']);
    }

    #[test]
    fn line_endings_collapse_to_one_cr_across_chunk_boundaries() {
        let mut normalizer = InputNormalizer::default();
        assert_eq!(normalizer.normalize(b"ls\r"), b"ls\r".to_vec());
        assert_eq!(normalizer.normalize(b"\n"), Vec::<u8>::new());
        assert_eq!(normalizer.normalize(b"\n"), b"\n".to_vec());
        assert_eq!(normalizer.normalize(b"\r\0"), b"\r".to_vec());
        assert_eq!(normalizer.normalize(b"a\0b"), b"ab".to_vec());
    }

    #[test]
    fn window_and_terminal_negotiation_updates_the_session() {
        let mut options = Options::new("xterm-256color", 80, 24);
        let reply = options.negotiate(WILL, 31);
        assert_eq!(reply, vec![IAC, DO, 31]);
        assert!(options.subnegotiate(31, &[0, 120, 0, 40]));
        assert_eq!((options.cols(), options.rows()), (120, 40));
        assert!(!options.subnegotiate(31, &[0, 120, 0, 40]));

        let reply = options.negotiate(WILL, 24);
        assert_eq!(reply, vec![IAC, DO, 24]);
        options.subnegotiate(24, &[TTYPE_IS, b'x', b't', b'e', b'r', b'm']);
        assert_eq!(options.term(), "xterm");

        // A size the client never agreed to send is ignored.
        let mut options = Options::new("xterm-256color", 80, 24);
        assert!(!options.subnegotiate(31, &[0, 10, 0, 10]));
        assert_eq!((options.cols(), options.rows()), (80, 24));

        // Unsupported options are refused without looping.
        assert_eq!(options.negotiate(WILL, 99), vec![IAC, DONT, 99]);
        assert!(options.negotiate(WONT, 99).is_empty());
        assert_eq!(options.negotiate(DO, 99), vec![IAC, WONT, 99]);
        assert!(options.negotiate(DONT, 99).is_empty());
    }
}
