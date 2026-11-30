//! Keep graphics and decoded terminal bytes in the same synchronized frame.

use alacritty_terminal::vte::{Params, Parser, Perform};

use crate::graphics::{GraphicsEvent, GraphicsSegment, GraphicsSegmentRef};

// Match VTE's synchronized text budget, including owned event/queue overhead.
const PENDING_LIMIT: usize = 2 * 1024 * 1024;

pub(crate) enum Output<'a> {
    Segment(GraphicsSegmentRef<'a>),
    Finish,
}

#[derive(Default)]
pub(crate) struct SynchronizedOutput {
    parser: Parser,
    active: bool,
    pending: Vec<GraphicsSegment>,
    pending_bytes: usize,
}

#[derive(Default)]
struct Boundary {
    enabled: Option<bool>,
}

impl Perform for Boundary {
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if !ignore
            && intermediates == b"?"
            && matches!(action, 'h' | 'l')
            && params.iter().any(|param| param[0] == 2026)
        {
            self.enabled = Some(action == 'h');
        }
    }

    fn terminated(&self) -> bool {
        self.enabled.is_some()
    }
}

impl SynchronizedOutput {
    pub(crate) fn advance(
        &mut self,
        segment: GraphicsSegmentRef<'_>,
        mut emit: impl FnMut(Output<'_>),
    ) {
        match segment {
            GraphicsSegmentRef::Terminal(data) => {
                // Bound copying even when a caller supplies an oversized slice.
                for mut bytes in data.chunks(16 * 1024) {
                    while !bytes.is_empty() {
                        let mut boundary = Boundary::default();
                        let consumed = self.parser.advance_until_terminated(&mut boundary, bytes);
                        self.push(GraphicsSegmentRef::Terminal(&bytes[..consumed]), &mut emit);
                        bytes = &bytes[consumed..];
                        match boundary.enabled {
                            Some(true) => self.active = true,
                            Some(false) => self.finish(&mut emit),
                            None => {}
                        }
                    }
                }
            }
            GraphicsSegmentRef::Event(event) => {
                self.push(GraphicsSegmentRef::Event(event), &mut emit);
            }
        }
    }

    fn push(&mut self, segment: GraphicsSegmentRef<'_>, emit: &mut impl FnMut(Output<'_>)) {
        let payload_bytes = match &segment {
            GraphicsSegmentRef::Terminal(bytes) => bytes.len(),
            GraphicsSegmentRef::Event(GraphicsEvent::Image { data, name, .. }) => data
                .len()
                .saturating_add(name.as_ref().map_or(0, String::len)),
            GraphicsSegmentRef::Event(_) => 0,
        };
        let cost = payload_bytes.saturating_add(size_of::<GraphicsSegment>());
        if self.active && self.pending_bytes.saturating_add(cost) > PENDING_LIMIT {
            // Release the incomplete frame in wire order, like VTE on overflow.
            // An individually large image is then handled by the graphics limits.
            self.finish(&mut *emit);
        }
        if self.active {
            self.pending.push(match segment {
                GraphicsSegmentRef::Terminal(bytes) => GraphicsSegment::Terminal(bytes.to_vec()),
                GraphicsSegmentRef::Event(event) => GraphicsSegment::Event(event),
            });
            self.pending_bytes += cost;
        } else {
            emit(Output::Segment(segment));
        }
    }

    pub(crate) fn finish(&mut self, mut emit: impl FnMut(Output<'_>)) {
        if !self.active {
            return;
        }
        self.active = false;
        self.pending_bytes = 0;
        for segment in self.pending.drain(..) {
            match segment {
                GraphicsSegment::Terminal(bytes) => {
                    emit(Output::Segment(GraphicsSegmentRef::Terminal(&bytes)));
                }
                GraphicsSegment::Event(event) => {
                    emit(Output::Segment(GraphicsSegmentRef::Event(event)));
                }
            }
        }
        emit(Output::Finish);
    }
}

#[cfg(test)]
mod tests;
