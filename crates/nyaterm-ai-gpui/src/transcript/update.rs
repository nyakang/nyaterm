use super::{rows::AiTranscriptRow, view::TranscriptView};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalRowKey {
    NativeRun(String),
    NativeApproval(String),
    AcpApproval(String),
}

/// Invalidations computed by the application from data that must stay with it.
#[derive(Default)]
pub struct TranscriptInvalidation {
    pub layout_changed: bool,
    pub introduction_changed: bool,
    pub external_changed: Vec<ExternalRowKey>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AiTranscriptUpdate {
    pub reset: bool,
    pub splice: Option<(Range<usize>, usize)>,
    pub remeasure_all: bool,
    pub remeasure: Vec<Range<usize>>,
}

impl AiTranscriptUpdate {
    pub fn between(
        previous: Option<&TranscriptView<'_>>,
        next: &TranscriptView<'_>,
        old_rows: &[AiTranscriptRow],
        rows: &[AiTranscriptRow],
        invalidation: &TranscriptInvalidation,
    ) -> Self {
        let Some(previous) = previous.filter(|previous| {
            previous.current_ai_session_id == next.current_ai_session_id
                && previous.owner_terminal_id == next.owner_terminal_id
                && previous.owner_connection_id == next.owner_connection_id
        }) else {
            return Self {
                reset: true,
                ..Self::default()
            };
        };
        let prefix = old_rows
            .iter()
            .zip(rows)
            .take_while(|(a, b)| a.same_item(b))
            .count();
        let suffix = old_rows[prefix..]
            .iter()
            .rev()
            .zip(rows[prefix..].iter().rev())
            .take_while(|(a, b)| a.same_item(b))
            .count();
        let old_end = old_rows.len() - suffix;
        let new_end = rows.len() - suffix;
        let mut update = Self {
            splice: (prefix != old_end || prefix != new_end)
                .then_some((prefix..old_end, new_end - prefix)),
            remeasure_all: invalidation.layout_changed,
            ..Self::default()
        };
        if !update.remeasure_all {
            for (old_index, new_index) in (0..prefix)
                .map(|index| (index, index))
                .chain((0..suffix).map(|index| (old_end + index, new_end + index)))
            {
                if old_rows[old_index].content_changed(
                    previous,
                    &rows[new_index],
                    next,
                    invalidation,
                ) {
                    update.remeasure.push(new_index..new_index + 1);
                }
            }
        }
        update
    }
}
