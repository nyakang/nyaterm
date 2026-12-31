//! Cancellable, chunked frame search jobs.

use super::frame_events::TerminalFrameSearchEvent;
use super::frame_worker::TerminalFrameSession;
use nyaterm_terminal::search::TerminalBufferMatch;
use nyaterm_terminal::{
    TerminalGridOccurrence, TerminalSearchDirection, TerminalSearchQuery, TerminalSearchRangeMode,
    terminal_cell_count,
};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TerminalFrameSearchKey {
    pub scope: Option<nyaterm_terminal::search::TerminalSearchSelection>,
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub limit: usize,
    pub request_generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalFrameSearchPurpose {
    Find,
    FindVisible {
        absolute_start: usize,
        absolute_end: usize,
    },
    SelectedOccurrenceVisible {
        absolute_start: usize,
        absolute_end: usize,
    },
    SelectedOccurrence,
}

#[derive(Clone, Debug)]
pub struct TerminalFrameSearchResult {
    pub key: TerminalFrameSearchKey,
    pub revision: u64,
    pub matches: Result<Arc<[TerminalBufferMatch]>, String>,
    pub occurrences: Arc<[Range<usize>]>,
    pub truncated: bool,
    /// Only matches entirely before this boundary survive later live-screen edits.
    history: Option<(nyaterm_terminal::TerminalHistoryState, usize)>,
    pub partial: bool,
    pub viewport_highlights: Option<Arc<[TerminalBufferMatch]>>,
    pub position_fingerprint: u64,
}

impl TerminalFrameSearchResult {
    pub fn new(
        key: TerminalFrameSearchKey,
        revision: u64,
        matches: Result<Vec<TerminalBufferMatch>, String>,
    ) -> Self {
        let position_fingerprint = matches
            .as_deref()
            .map(terminal_buffer_matches_position_fingerprint)
            .unwrap_or_default();
        Self {
            key,
            revision,
            matches: matches.map(Arc::from),
            occurrences: Arc::from([]),
            truncated: false,
            history: None,
            partial: false,
            viewport_highlights: None,
            position_fingerprint,
        }
    }

    pub fn retain_stable_history(
        &mut self,
        history: nyaterm_terminal::TerminalHistoryState,
        revision: u64,
    ) -> bool {
        if self.revision == revision {
            return true;
        }
        if revision < self.revision {
            return false;
        }
        let Some((previous, boundary)) = self.history else {
            return false;
        };
        let Some(change) = history.changes_since(previous) else {
            return false;
        };
        let Ok(matches) = &self.matches else {
            return false;
        };
        if change.evicted != 0 || matches.last().is_some_and(|m| m.line_index >= boundary) {
            let mut kept = Vec::new();
            let mut ranges = Vec::new();
            for range in self.occurrences.iter() {
                let segments = &matches[range.clone()];
                if segments[0].line_index < change.evicted
                    || segments[segments.len() - 1].line_index >= boundary
                {
                    continue;
                }
                let start = kept.len();
                kept.extend(segments.iter().cloned().map(|mut m| {
                    m.line_index -= change.evicted;
                    m
                }));
                ranges.push(start..kept.len());
            }
            self.position_fingerprint = terminal_buffer_matches_position_fingerprint(&kept);
            self.matches = Ok(kept.into());
            self.occurrences = ranges.into();
        }
        self.history = Some((history, boundary.saturating_sub(change.evicted)));
        self.revision = revision;
        self.partial = true;
        true
    }

    pub fn new_find(
        key: TerminalFrameSearchKey,
        revision: u64,
        occurrences: Result<Vec<TerminalGridOccurrence>, String>,
    ) -> Self {
        let mut truncated = false;
        let matches = occurrences.map(|mut occurrences| {
            truncated = occurrences.len() > key.limit;
            occurrences.truncate(key.limit);
            occurrences.sort_unstable_by_key(|hit| {
                let start = &hit.segments[0];
                (start.line_index, start.start_col)
            });
            let mut segments = Vec::new();
            let mut ranges = Vec::with_capacity(occurrences.len());
            for occurrence in occurrences {
                let start = segments.len();
                segments.extend(occurrence.segments.into_iter().map(|segment| {
                    TerminalBufferMatch {
                        line_index: segment.line_index,
                        start_col: segment.start_col,
                        end_col: segment.end_col,
                    }
                }));
                ranges.push(start..segments.len());
            }
            (segments, ranges)
        });
        match matches {
            Ok((segments, ranges)) => {
                let mut result = Self::new(key, revision, Ok(segments));
                result.occurrences = ranges.into();
                result.truncated = truncated;
                result
            }
            Err(error) => Self::new(key, revision, Err(error)),
        }
    }
}

pub fn terminal_buffer_matches_position_fingerprint(matches: &[TerminalBufferMatch]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    matches.len().hash(&mut hasher);
    for search_match in matches {
        search_match.line_index.hash(&mut hasher);
        search_match.start_col.hash(&mut hasher);
        search_match.end_col.hash(&mut hasher);
    }
    hasher.finish()
}

pub fn terminal_frame_search_result_is_current(
    result: &TerminalFrameSearchResult,
    key: &TerminalFrameSearchKey,
    revision: u64,
) -> bool {
    result.key == *key && result.revision == revision
}

pub(super) const SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS: usize = 256;

#[derive(Debug)]
pub(super) struct FindSearchJob {
    pub(super) session_id: String,
    pub(super) key: TerminalFrameSearchKey,
    pub(super) query: TerminalSearchQuery,
    pub(super) revision: u64,
    initial_history: nyaterm_terminal::TerminalHistoryState,
    first_line: nyaterm_terminal::TerminalLineId,
    anchor: usize,
    wrapped: bool,
    mutable_start: usize,
    pub(super) total_rows: usize,
    pub(super) next_absolute_row: usize,
    pub(super) occurrences: Vec<TerminalGridOccurrence>,
    pub(super) started_at: Instant,
}

impl FindSearchJob {
    #[cfg(test)]
    pub(super) fn new(
        session_id: String,
        key: TerminalFrameSearchKey,
        session: &TerminalFrameSession,
    ) -> Self {
        Self::from_anchor(session_id, key, session, 0)
    }

    pub(super) fn from_anchor(
        session_id: String,
        key: TerminalFrameSearchKey,
        session: &TerminalFrameSession,
        anchor: usize,
    ) -> Self {
        let mutable_start = session.screen.search_mutable_start();
        let query = TerminalSearchQuery {
            pattern: key.query.clone(),
            regex: key.regex,
            case_sensitive: key.case_sensitive,
            whole_word: key.whole_word,
            direction: TerminalSearchDirection::Forward,
            limit: key.limit.saturating_add(1),
        };
        Self {
            session_id,
            key,
            query,
            revision: session.revision,
            initial_history: session.screen.history_state(),
            first_line: session
                .screen
                .search_line_id(0)
                .expect("terminal has live rows"),
            anchor,
            wrapped: false,
            mutable_start,
            total_rows: session.screen.total_rows(),
            next_absolute_row: anchor.min(mutable_start),
            occurrences: Vec::new(),
            started_at: Instant::now(),
        }
    }

    fn evicted_rows(&self, session: &TerminalFrameSession) -> Option<usize> {
        let history = session.screen.history_state();
        history.scrolled_since(self.initial_history)?;
        let first = session.screen.search_line_id(0)?;
        usize::try_from(
            first
                .logical_line
                .checked_sub(self.first_line.logical_line)?,
        )
        .ok()
    }

    pub(super) fn event(
        self,
        occurrences: Result<Vec<TerminalGridOccurrence>, String>,
    ) -> TerminalFrameSearchEvent {
        TerminalFrameSearchEvent {
            session_id: self.session_id,
            purpose: TerminalFrameSearchPurpose::Find,
            result: TerminalFrameSearchResult::new_find(self.key, self.revision, occurrences),
            process_duration: self.started_at.elapsed(),
        }
    }

    pub(super) fn process_chunk(
        &mut self,
        session: &TerminalFrameSession,
    ) -> Result<bool, nyaterm_terminal::TerminalSearchError> {
        // Accumulate immutable logical lines in their original coordinates. The live
        // tail (including a soft wrap into history) is matched once at publication.
        let evicted = self.evicted_rows(session).unwrap_or_default();
        let stop = if self.wrapped {
            self.anchor.min(self.mutable_start)
        } else {
            self.mutable_start
        };
        let end = self
            .next_absolute_row
            .saturating_add(SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS)
            .min(stop);
        // StartsWithin assigns each hit to one chunk. Include the rest of the
        // final wrapped line now so later chunks don't scan it all over again.
        let end = if end < stop && end > evicted {
            (session.screen.search_chunk_end(end - evicted) + evicted).min(stop)
        } else {
            end
        };
        let mut found = session.screen.search_grid_occurrences_in_selection(
            &self.query,
            self.next_absolute_row.saturating_sub(evicted)..end.saturating_sub(evicted),
            TerminalSearchRangeMode::StartsWithin,
            self.key.scope,
        )?;
        for hit in &mut found {
            for segment in &mut hit.segments {
                segment.line_index += evicted;
            }
        }
        self.occurrences.extend(found);
        self.next_absolute_row = end;
        if end == stop
            && !self.wrapped
            && self.anchor.min(self.mutable_start) != 0
            && self.occurrences.len() <= self.key.limit
        {
            self.wrapped = true;
            self.next_absolute_row = 0;
            return Ok(false);
        }
        if end < stop && self.occurrences.len() <= self.key.limit {
            return Ok(false);
        }
        self.occurrences.retain_mut(|hit| {
            if hit.segments[0].line_index < evicted {
                return false;
            }
            for segment in &mut hit.segments {
                segment.line_index -= evicted;
            }
            true
        });
        let tail =
            self.mutable_start.saturating_sub(evicted)..self.total_rows.saturating_sub(evicted);
        let anchor = self.anchor.saturating_sub(evicted);
        let split = anchor.clamp(tail.start, tail.end);
        for range in [split..tail.end, tail.start..split] {
            self.occurrences
                .extend(session.screen.search_grid_occurrences_in_selection(
                    &self.query,
                    range,
                    TerminalSearchRangeMode::StartsWithin,
                    self.key.scope,
                )?);
        }
        self.occurrences.sort_unstable_by_key(|hit| {
            let start = &hit.segments[0];
            (start.line_index < anchor, start.line_index, start.start_col)
        });
        self.revision = session.revision;
        Ok(true)
    }
}

pub(super) fn process_next_find_search_chunk(
    jobs: &mut VecDeque<FindSearchJob>,
    sessions: &HashMap<String, TerminalFrameSession>,
) -> Option<TerminalFrameSearchEvent> {
    let mut job = jobs.pop_front()?;
    let Some(session) = sessions.get(&job.session_id) else {
        return Some(job.event(Err("search session was removed".to_string())));
    };
    if job.evicted_rows(session).is_none() {
        return Some(job.event(Err("terminal search coordinates changed".to_string())));
    }
    match job.process_chunk(session) {
        Ok(true) => {
            let occurrences = std::mem::take(&mut job.occurrences);
            let dirty =
                job.initial_history.scroll_count != session.screen.history_state().scroll_count;
            let mut event = job.event(Ok(occurrences));
            event.result.history = Some((
                session.screen.history_state(),
                session.screen.search_mutable_start(),
            ));
            event.result.partial = dirty;
            Some(event)
        }
        Ok(false) => {
            jobs.push_back(job);
            None
        }
        Err(error) => Some(job.event(Err(error.to_string()))),
    }
}

pub(super) fn cancel_find_search_job_for_session(
    jobs: &mut VecDeque<FindSearchJob>,
    session_id: &str,
) {
    jobs.retain(|job| job.session_id != session_id);
}

#[derive(Debug)]
pub(super) struct SelectedOccurrenceSearchJob {
    pub(super) session_id: String,
    pub(super) key: TerminalFrameSearchKey,
    pub(super) query: TerminalSearchQuery,
    pub(super) revision: u64,
    pub(super) total_rows: usize,
    pub(super) overlap_rows: usize,
    pub(super) next_absolute_row: usize,
    pub(super) matches: Vec<TerminalBufferMatch>,
    pub(super) started_at: Instant,
}

impl SelectedOccurrenceSearchJob {
    pub(super) fn new(
        session_id: String,
        key: TerminalFrameSearchKey,
        session: &TerminalFrameSession,
    ) -> Self {
        let cols = session.screen.cols().max(1);
        let query_cell_width = terminal_cell_count(&key.query);
        let overlap_rows = query_cell_width.saturating_add(cols.saturating_sub(1)) / cols + 1;
        let query = TerminalSearchQuery {
            pattern: key.query.clone(),
            regex: false,
            case_sensitive: true,
            whole_word: false,
            direction: TerminalSearchDirection::Forward,
            limit: key.limit,
        };
        Self {
            session_id,
            key,
            query,
            revision: session.revision,
            total_rows: session.screen.total_rows(),
            overlap_rows,
            next_absolute_row: 0,
            matches: Vec::new(),
            started_at: Instant::now(),
        }
    }

    pub(super) fn cancellation_event(self, message: &str) -> TerminalFrameSearchEvent {
        let result =
            TerminalFrameSearchResult::new(self.key, self.revision, Err(message.to_string()));
        TerminalFrameSearchEvent {
            session_id: self.session_id,
            purpose: TerminalFrameSearchPurpose::SelectedOccurrence,
            result,
            process_duration: self.started_at.elapsed(),
        }
    }

    pub(super) fn completion_event(mut self) -> TerminalFrameSearchEvent {
        self.matches.truncate(self.key.limit);
        let result = TerminalFrameSearchResult::new(self.key, self.revision, Ok(self.matches));
        TerminalFrameSearchEvent {
            session_id: self.session_id,
            purpose: TerminalFrameSearchPurpose::SelectedOccurrence,
            result,
            process_duration: self.started_at.elapsed(),
        }
    }

    pub(super) fn process_chunk(
        &mut self,
        session: &TerminalFrameSession,
    ) -> Result<bool, nyaterm_terminal::TerminalSearchError> {
        if self.next_absolute_row >= self.total_rows || self.matches.len() >= self.key.limit {
            return Ok(true);
        }
        let chunk_start = self.next_absolute_row;
        let chunk_end = chunk_start
            .saturating_add(SELECTED_OCCURRENCE_SEARCH_CHUNK_ROWS)
            .min(self.total_rows);
        let search_start = chunk_start.saturating_sub(self.overlap_rows);
        let chunk_matches = session
            .screen
            .search_grid_in_absolute_range(&self.query, search_start..chunk_end)?;
        // Each chunk is sorted and unique. Only its overlap can change prior
        // results, including a new segment starting on the previous page.
        let overlap = self
            .matches
            .partition_point(|hit| hit.line_index < search_start);
        for hit in chunk_matches {
            let segment = TerminalBufferMatch {
                line_index: hit.line_index,
                start_col: hit.start_col,
                end_col: hit.end_col,
            };
            if hit.line_index >= chunk_start {
                self.matches.push(segment);
            } else if let Err(index) = self.matches[overlap..]
                .binary_search_by_key(&(hit.line_index, hit.start_col, hit.end_col), |m| {
                    (m.line_index, m.start_col, m.end_col)
                })
            {
                self.matches.insert(overlap + index, segment);
            }
        }
        self.next_absolute_row = chunk_end;
        Ok(self.next_absolute_row >= self.total_rows || self.matches.len() >= self.key.limit)
    }
}

pub(super) fn process_next_selected_occurrence_search_chunk(
    jobs: &mut VecDeque<SelectedOccurrenceSearchJob>,
    sessions: &HashMap<String, TerminalFrameSession>,
) -> Option<TerminalFrameSearchEvent> {
    let mut job = jobs.pop_front()?;
    let Some(session) = sessions.get(&job.session_id) else {
        return Some(job.cancellation_event("selected occurrence session was removed"));
    };
    if session.revision != job.revision {
        return Some(
            job.cancellation_event("selected occurrence search was cancelled by terminal output"),
        );
    }
    match job.process_chunk(session) {
        Ok(true) => Some(job.completion_event()),
        Ok(false) => {
            jobs.push_back(job);
            None
        }
        Err(error) => Some(job.cancellation_event(&error.to_string())),
    }
}

pub(super) fn replace_selected_occurrence_search_job(
    jobs: &mut VecDeque<SelectedOccurrenceSearchJob>,
    job: SelectedOccurrenceSearchJob,
) -> Option<TerminalFrameSearchEvent> {
    let replaced = jobs
        .iter()
        .position(|pending| pending.session_id == job.session_id)
        .and_then(|index| jobs.remove(index));
    jobs.push_back(job);
    replaced.map(|stale| {
        stale.cancellation_event("selected occurrence search was replaced by a newer request")
    })
}

pub(super) fn cancel_selected_occurrence_search_job_for_session(
    jobs: &mut VecDeque<SelectedOccurrenceSearchJob>,
    session_id: &str,
    message: &str,
) -> Option<TerminalFrameSearchEvent> {
    jobs.iter()
        .position(|job| job.session_id == session_id)
        .and_then(|index| jobs.remove(index))
        .map(|job| job.cancellation_event(message))
}
