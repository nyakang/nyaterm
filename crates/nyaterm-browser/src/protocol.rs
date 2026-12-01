//! Wire protocol between NyaTerm and the browser helper process.
//!
//! The helper owns a webview and a native child window; the application owns
//! layout, focus policy and the connection record. They talk over the helper's
//! stdin/stdout with length-prefixed JSON frames: a four-byte big-endian payload
//! length followed by that many UTF-8 bytes.
//!
//! Two properties matter more than compactness here:
//!
//! - **A bad frame must not desynchronize the stream.** The length prefix is read
//!   before the payload, so a frame whose JSON is invalid (an unknown command
//!   from a newer peer, a truncated write that still fits the prefix) can be
//!   skipped without losing the next one. Callers therefore treat
//!   [`FrameError::Json`] as "skip this frame", not "the channel is broken".
//! - **Nothing but frames may reach stdout.** A stray `println!` in the helper
//!   corrupts the channel, so the helper is written to log to stderr only.

use std::io::{Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Bumped whenever a frame changes shape in a way an older peer cannot ignore.
pub const PROTOCOL_VERSION: u32 = 1;

/// Per-frame payload ceiling. Browser commands carry a URL, not pixels, so the
/// limit only has to be generous enough for long query strings.
pub const MAX_FRAME_BYTES: usize = 1 << 20;

/// Largest edge accepted for a viewport, in physical pixels.
pub const MAX_VIEWPORT_EDGE: i32 = 16_384;

/// A rectangle in the parent window's client coordinates, physical pixels.
///
/// Everything crossing the helper boundary is physical: GPUI works in logical
/// pixels, so the application multiplies by the scale factor before sending and
/// the helper never has to know about DPI-aware layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// A rectangle that cannot be displayed.
    pub const fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// Clamps a rectangle into the range a window system will accept.
    ///
    /// A layout bug or a wild scroll offset should cost a wrong rectangle, not a
    /// helper that refuses to resize or an `i32` overflow inside `SetWindowPos`.
    pub fn sanitized(self) -> Self {
        Self {
            x: self.x.clamp(-1_000_000, 1_000_000),
            y: self.y.clamp(-1_000_000, 1_000_000),
            width: self.width.clamp(0, MAX_VIEWPORT_EDGE),
            height: self.height.clamp(0, MAX_VIEWPORT_EDGE),
        }
    }
}

/// What the application asks the helper to do.
///
/// `Initialize` is always the first command and carries everything the helper
/// needs to create a view; later commands only mutate it. The parent window
/// handle travels in the helper's argv instead, because the helper needs it
/// before it can create a window at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum BrowserCommand {
    /// Create the webview, size it, and navigate to the first URL.
    Initialize {
        protocol: u32,
        url: String,
        rect: PhysicalRect,
        /// Device pixel ratio in thousandths (`1500` = 150%).
        scale_milli: u32,
    },
    /// Move or resize the viewport.
    SetBounds { rect: PhysicalRect },
    /// Show or hide the viewport without tearing the webview down.
    SetVisible { visible: bool },
    /// Release or rebuild rendering resources. Hidden views are suspended so a
    /// background tab stops animating and stops costing CPU.
    SetSuspended { suspended: bool },
    Navigate { url: String },
    Back,
    Forward,
    Reload,
    Stop,
    /// Page zoom, `1.0` being 100%.
    SetZoom { factor: f32 },
    /// Identity and secret used to answer HTTP authentication challenges
    /// (Basic, Digest, NTLM).
    ///
    /// Appliance consoles put a password prompt in front of the page, and
    /// WebView2's own challenge dialog is a separate window that a host this
    /// small cannot rely on showing. The application resolves the connection's
    /// credentials instead and sends them here. Empty strings clear them, which
    /// hands the challenge back to the webview's own dialog.
    SetCredentials { username: String, password: String },
    /// Highlight matches of `query`, stepping to the next one in `forward`
    /// order. An empty query clears the highlight instead.
    Find {
        query: String,
        forward: bool,
        match_case: bool,
    },
    /// Clears the search highlight without moving the scroll position.
    FindStop,
    /// Give the page keyboard focus.
    Focus,
    Ping { seq: u64 },
    /// Close the controller and exit. The application also drops the helper's
    /// stdin, which has the same effect when the command cannot be delivered.
    Shutdown,
}

/// Bits in [`BrowserEvent::AcceleratorKey`]'s `modifiers` field.
///
/// Numbers rather than a platform enum, for the same reason the failure names
/// are strings: both sides of the pipe have to agree without sharing a
/// platform type.
pub mod modifier {
    pub const CTRL: u32 = 1;
    pub const SHIFT: u32 = 2;
    pub const ALT: u32 = 4;
}

/// What the helper reports back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum BrowserEvent {
    /// The controller exists and the first URL is about to load.
    Ready {
        protocol: u32,
        runtime: String,
        scale_milli: u32,
    },
    /// The helper applied a rectangle; used to catch a view that never resized.
    BoundsApplied { rect: PhysicalRect },
    TitleChanged { title: String },
    UrlChanged { url: String },
    LoadingStarted { url: String },
    LoadingFinished {
        url: String,
        success: bool,
        error: Option<String>,
    },
    HistoryChanged { can_back: bool, can_forward: bool },
    /// The renderer died. The application shows a reload affordance instead of a
    /// blank rectangle.
    ProcessFailed { reason: String },
    Suspended { suspended: bool },
    /// Whether the last [`BrowserCommand::Find`] landed on a match. Sent per
    /// step, so the find bar can say "no matches" without asking the page.
    FindResult { found: bool },
    /// The server asked for a scheme a username and password cannot answer.
    ///
    /// `Negotiate` and `NTLM` need a challenge/response exchange against the
    /// domain, so a stored password is refused no matter how correct it is.
    /// Reporting the scheme is what lets the application say that, instead of
    /// telling the user to check a password that was never the problem.
    AuthScheme { scheme: String },
    /// A key the page does not own, forwarded so application shortcuts keep
    /// working while the page has focus.
    AcceleratorKey { key: u32, modifiers: u32 },
    Pong { seq: u64 },
    /// Periodic liveness signal. Silence longer than the watchdog window means
    /// the helper is wedged and gets killed.
    Heartbeat,
    /// The helper cannot continue; it exits after sending this.
    Fatal { code: String, message: String },
}

impl BrowserEvent {
    /// Whether the helper is expected to exit after this event.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::Fatal { .. })
    }

    /// Whether this event proves the helper is still responsive.
    pub fn is_liveness(&self) -> bool {
        !matches!(self, Self::Fatal { .. })
    }
}

/// Failure modes of framing, distinguished so callers can react differently.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The peer closed the channel between frames.
    #[error("the helper channel reached its end")]
    EndOfStream,
    #[error("a frame of {length} bytes exceeds the {MAX_FRAME_BYTES} byte limit")]
    TooLong { length: usize },
    #[error("helper channel i/o failed: {0}")]
    Io(#[from] std::io::Error),
    /// The frame arrived intact but its payload is unusable. The stream is still
    /// aligned, so the caller may skip it and keep reading.
    #[error("frame payload is not valid JSON for this command: {0}")]
    Json(#[from] serde_json::Error),
}

/// Serializes one value into a complete frame.
pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, FrameError> {
    let payload = serde_json::to_vec(value)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLong {
            length: payload.len(),
        });
    }
    let mut frame = Vec::with_capacity(payload.len() + 4);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Writes one frame and flushes it.
///
/// The flush matters: the helper is idle until the command arrives, and a
/// buffered write would leave it waiting for input that already exists.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, value: &T) -> Result<(), FrameError> {
    let frame = encode_frame(value)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

/// Reads one frame, or reports a clean end of stream.
///
/// A payload that does not decode yields [`FrameError::Json`] *after* the
/// payload has been consumed, so a caller that treats it as skippable stays in
/// sync with a peer that speaks a newer protocol.
pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> Result<T, FrameError> {
    let mut header = [0u8; 4];
    if !read_header(reader, &mut header)? {
        return Err(FrameError::EndOfStream);
    }
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        // An empty or absurd frame cannot be skipped safely: the stream is out
        // of alignment for good, so the channel has to be torn down.
        return Err(FrameError::TooLong { length });
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

/// Fills the four-byte header, distinguishing "closed before a frame" from a
/// truncated header in the middle of one.
fn read_header<R: Read>(reader: &mut R, header: &mut [u8; 4]) -> Result<bool, FrameError> {
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => {
                return Err(FrameError::Io(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "helper channel closed inside a frame header",
                )));
            }
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(FrameError::Io(error)),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{
        BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, PROTOCOL_VERSION, PhysicalRect,
        encode_frame, read_frame, write_frame,
    };

    fn round_trip(command: BrowserCommand) -> BrowserCommand {
        let mut buffer = Vec::new();
        write_frame(&mut buffer, &command).expect("encode");
        read_frame(&mut Cursor::new(buffer)).expect("decode")
    }

    #[test]
    fn every_command_survives_a_round_trip() {
        let rect = PhysicalRect::new(12, -4, 800, 600);
        for command in [
            BrowserCommand::Initialize {
                protocol: PROTOCOL_VERSION,
                url: "https://example.com/a?b=1".to_string(),
                rect,
                scale_milli: 1250,
            },
            BrowserCommand::SetBounds { rect },
            BrowserCommand::SetVisible { visible: false },
            BrowserCommand::SetSuspended { suspended: true },
            BrowserCommand::Navigate {
                url: "http://127.0.0.1:8080/".to_string(),
            },
            BrowserCommand::Back,
            BrowserCommand::Forward,
            BrowserCommand::Reload,
            BrowserCommand::Stop,
            BrowserCommand::SetZoom { factor: 1.25 },
            BrowserCommand::SetCredentials {
                username: "admin".to_string(),
                password: "s3cret".to_string(),
            },
            BrowserCommand::Focus,
            BrowserCommand::Ping { seq: 7 },
            BrowserCommand::Shutdown,
        ] {
            assert_eq!(round_trip(command.clone()), command);
        }
    }

    #[test]
    fn events_carry_their_tag_across_the_wire() {
        let event = BrowserEvent::LoadingFinished {
            url: "https://example.com/".to_string(),
            success: false,
            error: Some("net::ERR_NAME_NOT_RESOLVED".to_string()),
        };
        let mut buffer = Vec::new();
        write_frame(&mut buffer, &event).expect("encode");
        assert!(
            std::str::from_utf8(&buffer[4..])
                .expect("json")
                .contains("\"event\":\"loading_finished\""),
            "the tag is what a newer peer matches on"
        );
        assert_eq!(
            read_frame::<_, BrowserEvent>(&mut Cursor::new(buffer)).expect("decode"),
            event
        );
    }

    #[test]
    fn an_empty_stream_is_a_clean_shutdown() {
        let mut cursor = Cursor::new(Vec::new());
        assert!(matches!(
            read_frame::<_, BrowserCommand>(&mut cursor),
            Err(FrameError::EndOfStream)
        ));
    }

    #[test]
    fn a_truncated_payload_is_an_io_error_not_a_skip() {
        let mut frame = encode_frame(&BrowserCommand::Back).expect("encode");
        frame.truncate(frame.len() - 1);
        assert!(matches!(
            read_frame::<_, BrowserCommand>(&mut Cursor::new(frame)),
            Err(FrameError::Io(_))
        ));
    }

    #[test]
    fn an_unknown_command_is_skippable_and_the_next_frame_still_parses() {
        let mut buffer = Vec::new();
        let mut unknown = Vec::new();
        write_frame(
            &mut unknown,
            &serde_json::json!({ "command": "set_headers", "values": ["a"] }),
        )
        .expect("encode");
        buffer.extend_from_slice(&unknown);
        write_frame(&mut buffer, &BrowserCommand::Ping { seq: 2 }).expect("encode");

        let mut cursor = Cursor::new(buffer);
        assert!(matches!(
            read_frame::<_, BrowserCommand>(&mut cursor),
            Err(FrameError::Json(_))
        ));
        assert_eq!(
            read_frame::<_, BrowserCommand>(&mut cursor).expect("second frame"),
            BrowserCommand::Ping { seq: 2 }
        );
    }

    #[test]
    fn an_oversized_frame_is_rejected_before_allocating() {
        let header = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes();
        let mut buffer = header.to_vec();
        buffer.extend_from_slice(b"{}");
        match read_frame::<_, BrowserCommand>(&mut Cursor::new(buffer)) {
            Err(FrameError::TooLong { length }) => assert_eq!(length, MAX_FRAME_BYTES + 1),
            other => panic!("expected a size rejection, got {other:?}"),
        }
    }

    #[test]
    fn rectangles_are_clamped_before_they_reach_a_window_call() {
        let rect = PhysicalRect::new(i32::MAX, -9_000_000, 90_000, 0).sanitized();
        assert_eq!(rect.x, 1_000_000);
        assert_eq!(rect.y, -1_000_000);
        assert_eq!(rect.width, 16_384);
        assert!(rect.is_empty());
    }
}
