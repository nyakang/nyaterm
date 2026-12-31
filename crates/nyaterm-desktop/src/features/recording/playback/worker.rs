//! The reader owns the source timeline. Seek by replaying the complete VT
//! prefix without painting intermediate screens. Never skip terminal bytes.
use futures::{SinkExt, channel::mpsc};
use nyaterm_recording::asciicast::{AsciicastReader, parse_resize};
use nyaterm_terminal::playback::PlaybackTextFilter;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(16);
const TICK: Duration = Duration::from_millis(250);
const MAX_BATCH: usize = 64 * 1024;

pub(super) enum Control {
    Pause(bool),
    Speed(f64),
    Skip,
}
pub(super) enum Frame {
    Batch {
        text: String,
        resize: Option<(u16, u16)>,
        paint: bool,
    },
    Progress(Duration),
    Graphics,
    End {
        at: Duration,
        error: Option<u64>,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Options {
    pub speed: f64,
    pub start: Duration,
    pub paused: bool,
}

struct Player {
    frames: mpsc::Sender<Frame>,
    commands: Receiver<Control>,
    clock: Options,
    last: Instant,
    last_progress: Instant,
    last_paint: Instant,
    pending: String,
    seeking: bool,
    dirty: bool,
    filter: PlaybackTextFilter,
}

impl Player {
    fn send(&mut self, frame: Frame) -> Option<()> {
        futures::executor::block_on(self.frames.send(frame)).ok()
    }

    fn advance(&mut self) {
        let now = Instant::now();
        if !self.clock.paused && !self.seeking {
            self.clock.start = self
                .clock
                .start
                .saturating_add(now.duration_since(self.last).mul_f64(self.clock.speed));
        }
        self.last = now;
    }

    fn flush(&mut self, resize: Option<(u16, u16)>, paint: bool) -> Option<()> {
        if !self.pending.is_empty() || resize.is_some() || (paint && self.dirty) {
            let text = std::mem::take(&mut self.pending);
            self.send(Frame::Batch {
                text,
                resize,
                paint,
            })?;
            self.dirty = !paint;
            if paint {
                self.last_paint = Instant::now();
            }
        }
        Some(())
    }

    fn wait(&mut self, target: Duration, limit: Option<Duration>) -> Option<()> {
        if self.seeking && target > self.clock.start {
            self.flush(None, true)?;
            self.seeking = false;
            self.last = Instant::now();
        }
        loop {
            self.advance();
            let command = match self.commands.try_recv() {
                Ok(c) => c,
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) if self.seeking => return Some(()),
                Err(TryRecvError::Empty) if self.clock.paused => {
                    self.flush(None, true)?;
                    self.send(Frame::Progress(self.clock.start.min(target)))?;
                    self.commands.recv().ok()?
                }
                Err(TryRecvError::Empty) => {
                    if let Some(limit) = limit {
                        self.clock.start = self.clock.start.max(target.saturating_sub(limit));
                    }
                    if self.last_progress.elapsed() >= TICK {
                        self.send(Frame::Progress(self.clock.start.min(target)))?;
                        self.last_progress = Instant::now();
                    }
                    if self.last_paint.elapsed() >= FRAME {
                        self.flush(None, true)?;
                    }
                    let remaining = target.saturating_sub(self.clock.start);
                    if remaining.is_zero() {
                        return Some(());
                    }
                    let wait = remaining
                        .min(Duration::from_secs(60))
                        .div_f64(self.clock.speed);
                    if wait > FRAME {
                        self.flush(None, true)?;
                    }
                    match self.commands.recv_timeout(wait.min(TICK)) {
                        Ok(c) => c,
                        Err(RecvTimeoutError::Disconnected) => return None,
                        Err(RecvTimeoutError::Timeout) => continue,
                    }
                }
            };
            self.advance();
            match command {
                Control::Pause(paused) => self.clock.paused = paused,
                Control::Speed(speed) => self.clock.speed = speed,
                Control::Skip => {
                    self.clock.start = self.clock.start.max(target);
                    if self.clock.paused {
                        self.seeking = true;
                    }
                }
            }
        }
    }

    fn output(&mut self, text: &str) -> Option<()> {
        let graphics = self.filter.saw_binary_graphics();
        let filtered = self.filter.push(text);
        if !graphics && self.filter.saw_binary_graphics() {
            self.send(Frame::Graphics)?;
        }
        let mut rest = filtered.as_str();
        while !rest.is_empty() {
            if self.pending.len() + rest.len() <= MAX_BATCH {
                self.pending.push_str(rest);
                break;
            }
            let mut end = MAX_BATCH - self.pending.len();
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            self.pending.push_str(&rest[..end]);
            rest = &rest[end..];
            self.flush(None, false)?;
        }
        Some(())
    }

    fn run(&mut self, mut reader: AsciicastReader, paths: &[PathBuf]) -> Option<()> {
        let mut at = Duration::ZERO;
        let mut offset = Duration::ZERO;
        let mut more = paths.iter().skip(1);
        let idle_limit = |reader: &AsciicastReader| {
            reader.header().extra["idle_time_limit"]
                .as_f64()
                .and_then(|s| Duration::try_from_secs_f64(s).ok())
        };
        let mut limit = idle_limit(&reader);
        let error = loop {
            let event = match reader.next_playback_event() {
                Ok(Some(event)) => event,
                Ok(None) => {
                    let Some(path) = more.next() else { break None };
                    let Ok(next) = AsciicastReader::open(path) else {
                        break Some(1);
                    };
                    offset = at;
                    reader = next;
                    limit = idle_limit(&reader);
                    let term = &reader.header().term;
                    self.flush(Some((term.cols, term.rows)), false)?;
                    continue;
                }
                Err(_) => break Some(reader.line_number()),
            };
            at = offset.saturating_add(event.at);
            self.wait(at, limit)?;
            match event.code.as_str() {
                "o" => self.output(&event.data)?,
                "r" => self.flush(
                    Some(parse_resize(&event.data).ok()?),
                    !self.seeking && self.last_paint.elapsed() >= FRAME,
                )?,
                _ => {}
            }
        };
        self.flush(None, true)?;
        self.send(Frame::End { at, error })
    }
}

pub(super) fn play(
    reader: AsciicastReader,
    paths: Arc<[PathBuf]>,
    commands: Receiver<Control>,
    frames: mpsc::Sender<Frame>,
    clock: Options,
) {
    let now = Instant::now();
    let mut player = Player {
        frames,
        commands,
        clock,
        last: now,
        last_progress: now,
        last_paint: now,
        pending: String::new(),
        seeking: clock.paused || !clock.start.is_zero(),
        dirty: false,
        filter: Default::default(),
    };
    player.run(reader, &paths);
}

#[cfg(test)]
mod tests {
    use super::{Frame, Options, play};
    use futures::{StreamExt, channel::mpsc};
    use nyaterm_recording::asciicast::AsciicastReader;
    use std::{io::Cursor, sync::mpsc::channel, time::Duration};

    #[test]
    fn coalesces_bursts_and_preserves_resize_order_and_error_line() {
        let source = String::from("{\"version\":3,\"term\":{\"cols\":80,\"rows\":24}}\n")
            + &"[0,\"o\",\"a\"]\n".repeat(1000)
            + "[0,\"r\",\"90x28\"]\n[0,\"i\",\"ignored\"]\n[0,\"o\",\"b\"]\nbad\n";
        let reader = AsciicastReader::from_reader(Cursor::new(source)).unwrap();
        let (_control, commands) = channel();
        let (tx, rx) = mpsc::channel(10);
        play(
            reader,
            Default::default(),
            commands,
            tx,
            Options {
                start: Duration::from_secs(1),
                speed: 1.,
                paused: true,
            },
        );
        let frames = futures::executor::block_on(rx.collect::<Vec<_>>());
        assert!(
            matches!(&frames[0],Frame::Batch{text,resize:Some((90,28)),..} if text.len()==1000)
        );
        assert!(matches!(&frames[1],Frame::Batch{text,..} if text=="b"));
        assert!(matches!(
            &frames[2],
            Frame::End {
                error: Some(1005),
                ..
            }
        ));
    }
}
