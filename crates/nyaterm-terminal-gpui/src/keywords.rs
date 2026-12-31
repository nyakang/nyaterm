use std::collections::{BTreeMap, HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use futures::FutureExt;
use nyaterm_core::regex_engine::{
    CompiledPattern, PatternMatch, RegexEnginePolicy, RegexLimits, RegexScan,
};
use nyaterm_core::{KeywordHighlightScope, ResolvedKeywordHighlightRule};
use nyaterm_terminal::{TerminalSnapshot, TerminalSnapshotRow, terminal_cell_col_for_byte_index};

use crate::element::{TerminalBufferMatch, TerminalSearchFlags};
use crate::keywords::matching::keyword_pattern_source;
use crate::semantic::{
    KeywordPaintRange, SemanticContext, SemanticHighlighter, extend_region, fallback_prompt,
};
use crate::types::{TerminalHighlightSpan, TerminalKeywordRange};

type KeywordMatch = (usize, usize, u32, Option<u32>);

pub(super) type CompiledKeywordRules = Vec<CompiledKeywordRule>;

#[derive(Debug)]
pub(super) struct CompiledKeywordRule {
    pub(super) pattern: CompiledPattern,
    pub(super) color: u32,
    pub(super) background: Option<u32>,
    pub(super) priority: usize,
}

#[cfg(test)]
impl CompiledKeywordRule {
    /// A rule that matches with the linear engine.
    ///
    /// The tests that do not care about the engine should not repeat the
    /// whole struct literal.
    pub(super) fn linear(pattern: &str, color: u32) -> Self {
        Self {
            pattern: CompiledPattern::compile_linear(pattern).expect("the pattern compiles"),
            color,
            background: None,
            priority: 0,
        }
    }
}

#[derive(Debug, Clone)]
struct CompiledLiteralKeywordRule {
    pattern: String,
    color: u32,
    /// The background of the rule this pattern belongs to.
    background: Option<u32>,
    priority: usize,
}

/// Every paint-affecting input to keyword compilation and result reuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TerminalKeywordHighlightConfig {
    pub line_roles: bool,
    pub ansi: [u32; 16],
    /// Which engines a user pattern may use. The policy belongs into the
    /// configuration because it decides which patterns compile at all, so a
    /// change of it has to invalidate the cached rows.
    pub engine_policy: RegexEnginePolicy,
}

impl Default for TerminalKeywordHighlightConfig {
    fn default() -> Self {
        Self {
            line_roles: true,
            ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
            engine_policy: RegexEnginePolicy::default(),
        }
    }
}

/// The compiled rules of one layer.
///
/// The layers never compete inside the matcher: a session rule and a global
/// rule are compiled separately so that every layer keeps its own
/// leftmost-longest scan. Which layer owns a piece of text is decided later,
/// when the layers are laid over each other.
#[derive(Debug, Default)]
pub(super) struct CompiledKeywordLayer {
    regex_rules: CompiledKeywordRules,
    literal_rules: Vec<CompiledLiteralKeywordRule>,
    literal_automaton: Option<AhoCorasick>,
    unicode_literal_rules: OnceLock<CompiledKeywordRules>,
}

impl CompiledKeywordLayer {
    fn is_empty(&self) -> bool {
        self.regex_rules.is_empty() && self.literal_rules.is_empty()
    }
}

/// The compiled rules of every user layer, one automaton per layer.
#[derive(Debug, Default)]
struct CompiledKeywordLayers {
    session: CompiledKeywordLayer,
    global: CompiledKeywordLayer,
}

pub struct TerminalKeywordHighlighter {
    config: TerminalKeywordHighlightConfig,
    rules_key: u64,
    session: CompiledKeywordLayer,
    global: CompiledKeywordLayer,
    semantic: SemanticHighlighter,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TerminalKeywordHighlightPrecomputeStats {
    pub match_duration_us: u64,
    pub range_build_duration_us: u64,
    pub known_rows: usize,
    pub range_count: usize,
    pub requested_rows: usize,
    pub reused_rows: usize,
    pub processed_bytes: usize,
    pub oversized_wrapped_groups: usize,
    pub degraded_rows: usize,
    pub regex_limits_hit: usize,
}

const MAX_KEYWORD_WRAPPED_GROUP_ROWS: usize = 512;
const MAX_KEYWORD_WRAPPED_GROUP_BYTES: usize = 256 * 1024;

#[cfg(test)]
thread_local! {
    static KEYWORD_GROUP_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn count_keyword_group_scans<T>(operation: impl FnOnce() -> T) -> (T, usize) {
    let before = KEYWORD_GROUP_SCANS.get();
    let result = operation();
    (result, KEYWORD_GROUP_SCANS.get() - before)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum TerminalKeywordRowReuseKey {
    Single { revision: u64, semantic_key: u64 },
    Wrapped { group_key: u64, row_offset: usize },
}

/// Immutable keyword data prepared away from GPUI's paint path.
pub struct TerminalKeywordHighlightSnapshot {
    rules_key: u64,
    cols: usize,
    cursor_row: usize,
    alternate_screen: bool,
    display_offset: usize,
    scrollback_len: usize,
    row_count: usize,
    records: BTreeMap<usize, TerminalKeywordRowRecord>,
    covered_ranges: Vec<Range<usize>>,
    source_buffer: Arc<[Arc<TerminalSnapshotRow>]>,
    projection: Option<Arc<nyaterm_terminal::display_rows::TerminalDisplayRows>>,
    rows_by_reuse_key: HashMap<TerminalKeywordRowReuseKey, Option<Arc<Vec<TerminalKeywordRange>>>>,
}

struct TerminalKeywordRowRecord {
    source: Arc<TerminalSnapshotRow>,
    reuse_key: Option<TerminalKeywordRowReuseKey>,
    ranges: Option<Arc<Vec<TerminalKeywordRange>>>,
}

impl std::fmt::Debug for TerminalKeywordHighlightSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TerminalKeywordHighlightSnapshot")
            .field("rules_key", &self.rules_key)
            .field("known_rows", &self.known_row_count())
            .field("range_count", &self.range_count())
            .finish_non_exhaustive()
    }
}

fn terminal_keyword_group_is_input(rows: &[Arc<TerminalSnapshotRow>]) -> bool {
    if rows.iter().any(|row| {
        matches!(
            row.shell_input,
            Some(nyaterm_terminal::ShellInputLineKind::Active)
        )
    }) {
        return true;
    }
    if rows.iter().any(|row| row.shell_input_columns.is_some()) {
        return true;
    }
    // `133;C` has been seen: the row is output that merely looks like a prompt.
    if rows.iter().any(|row| {
        matches!(
            row.shell_input,
            Some(nyaterm_terminal::ShellInputLineKind::Submitted)
        )
    }) {
        return false;
    }
    // No anchor on this row: either the shell never publishes them, or the row
    // simply has none. A prompt shape is then the only usable signal — without
    // it the row being typed stays plain white while its submitted copy above is
    // coloured. `Submitted` above already excluded finished output, so accepting
    // the prompt shape here cannot resurrect a stale command colour.
    if rows
        .iter()
        .any(|row| row.command_mark == Some(nyaterm_terminal::ShellCommandMark::Prompt))
    {
        return true;
    }
    if rows.iter().any(|row| row.shell_integration) {
        return false;
    }
    !rows[0].wrapped && {
        // Row text trims trailing blanks. Preserve the actual cells so an
        // empty "$ " prompt still publishes a known-empty input result.
        let line = rows[0]
            .cells
            .iter()
            .filter(|cell| cell.width != 0)
            .map(|cell| {
                if cell.text.is_empty() {
                    " "
                } else {
                    cell.text()
                }
            })
            .collect::<String>();
        fallback_prompt(&line).is_some()
    }
}

pub(super) enum TerminalKeywordHighlightLookup<'a> {
    Current(Option<&'a Arc<Vec<TerminalKeywordRange>>>),
    Reused(Option<&'a Arc<Vec<TerminalKeywordRange>>>),
    Stale(&'a [TerminalKeywordRange]),
}

impl<'a> TerminalKeywordHighlightLookup<'a> {
    pub(super) fn ranges(&self) -> Option<&'a [TerminalKeywordRange]> {
        match self {
            Self::Current(ranges) | Self::Reused(ranges) => ranges.map(|ranges| ranges.as_slice()),
            Self::Stale(ranges) => Some(ranges),
        }
    }

    pub(super) fn is_stale(&self) -> bool {
        matches!(self, Self::Stale(_))
    }

    pub(super) fn is_known_empty(&self) -> bool {
        self.ranges().is_none()
    }
}

impl TerminalKeywordHighlightSnapshot {
    pub fn rules_key(&self) -> u64 {
        self.rules_key
    }

    pub fn known_row_count(&self) -> usize {
        self.records.len()
    }

    pub fn range_count(&self) -> usize {
        self.records
            .values()
            .filter_map(|record| record.ranges.as_ref())
            .map(|ranges| ranges.len())
            .sum()
    }

    pub fn matches_snapshot(
        &self,
        snapshot: &TerminalSnapshot,
        _palette: nyaterm_ui::ThemePalette,
    ) -> bool {
        self.matches_snapshot_rows(snapshot, _palette, 0..snapshot.row_count())
    }

    pub fn matches_snapshot_rows(
        &self,
        snapshot: &TerminalSnapshot,
        palette: nyaterm_ui::ThemePalette,
        rows: Range<usize>,
    ) -> bool {
        self.matches_snapshot_rows_skipping(snapshot, palette, rows, None)
    }

    pub fn matches_snapshot_ranges(
        &self,
        snapshot: &TerminalSnapshot,
        palette: nyaterm_ui::ThemePalette,
        ranges: &[Range<usize>],
    ) -> bool {
        ranges
            .iter()
            .all(|range| self.matches_snapshot_rows(snapshot, palette, range.clone()))
    }

    /// Like [`Self::matches_snapshot_rows`], but ignores one row.
    ///
    /// Retained for callers that intentionally defer a row. Live input normally
    /// participates in the same snapshot and reuse identity as all other rows.
    pub fn matches_snapshot_rows_skipping(
        &self,
        snapshot: &TerminalSnapshot,
        _palette: nyaterm_ui::ThemePalette,
        rows: Range<usize>,
        skip: Option<usize>,
    ) -> bool {
        if self.display_offset != snapshot.display_offset
            || self.alternate_screen != snapshot.history.alternate_screen
        {
            return false;
        }
        let start = rows.start.min(snapshot.row_count());
        let end = rows.end.min(snapshot.row_count()).max(start);
        if self.cursor_row == snapshot.cursor.row {
            // A fully covered immutable frame needs no row hashing on the UI thread.
            // Partial ordinary frames still need the skip/revision checks below.
            let covered = self.same_frame(snapshot)
                && (start == end
                    || self
                        .covered_ranges
                        .iter()
                        .any(|range| range.start <= start && range.end >= end));
            if covered || snapshot.logical_lines.is_some() {
                return covered;
            }
        }
        let reuse_keys = terminal_keyword_row_reuse_keys_for_rows(snapshot, start..end);
        (start..end).all(|row| {
            if skip == Some(row) {
                return true;
            }
            self.has_row_at_with_reuse_key(
                row,
                snapshot,
                reuse_keys.get(row - start).copied().flatten(),
            )
        })
    }

    #[cfg(test)]
    pub(super) fn lookup(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalKeywordHighlightLookup<'_>> {
        let reuse_key = terminal_keyword_row_reuse_key(snapshot, row);
        self.lookup_with_reuse_key(row, snapshot, reuse_key)
    }

    pub(super) fn lookup_with_reuse_key(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
        reuse_key: Option<TerminalKeywordRowReuseKey>,
    ) -> Option<TerminalKeywordHighlightLookup<'_>> {
        snapshot.row(row)?;
        // Fold projections also use segment-based painting, which supplies no
        // per-row key. Recover the worker's key for the exact projected frame,
        // including ordinary wrapped snapshots without a logical-line index.
        let reuse_key = if snapshot.logical_lines.is_some() || snapshot.display_rows.is_some() {
            self.frame_row_reuse_key(row, snapshot).or(reuse_key)
        } else {
            reuse_key
        };
        if self.has_row_at_with_reuse_key(row, snapshot, reuse_key) {
            return Some(TerminalKeywordHighlightLookup::Current(
                self.records.get(&row)?.ranges.as_ref(),
            ));
        }
        let reuse_key = reuse_key?;
        self.rows_by_reuse_key
            .get(&reuse_key)
            .map(|ranges| TerminalKeywordHighlightLookup::Reused(ranges.as_ref()))
    }

    fn same_frame(&self, snapshot: &TerminalSnapshot) -> bool {
        self.cursor_row == snapshot.cursor.row
            && self.alternate_screen == snapshot.history.alternate_screen
            && Arc::ptr_eq(&self.source_buffer, &snapshot.row_data)
            && match (&self.projection, &snapshot.display_rows) {
                (Some(old), Some(new)) => {
                    Arc::ptr_eq(old, new)
                        && self.scrollback_len == snapshot.scrollback_len
                        && self.display_offset == snapshot.display_offset
                }
                (None, None) => true,
                _ => false,
            }
    }

    pub(super) fn frame_row_reuse_key(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalKeywordRowReuseKey> {
        self.same_frame(snapshot)
            .then(|| self.records.get(&row).and_then(|record| record.reuse_key))
            .flatten()
    }

    #[cfg(test)]
    pub(super) fn stale_lookup(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
    ) -> Option<TerminalKeywordHighlightLookup<'_>> {
        let reuse_key = terminal_keyword_row_reuse_key(snapshot, row);
        self.stale_lookup_with_reuse_key(row, snapshot, reuse_key)
    }

    pub(super) fn stale_lookup_with_reuse_key(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
        reuse_key: Option<TerminalKeywordRowReuseKey>,
    ) -> Option<TerminalKeywordHighlightLookup<'_>> {
        if self.display_offset != snapshot.display_offset || self.row_count != snapshot.row_count()
        {
            return None;
        }
        let snapshot_row = snapshot.row(row)?;
        if self.has_row_at_with_reuse_key(row, snapshot, reuse_key) {
            return Some(TerminalKeywordHighlightLookup::Current(
                self.records.get(&row)?.ranges.as_ref(),
            ));
        }
        let source = &self.records.get(&row)?.source;
        let (
            Some(TerminalKeywordRowReuseKey::Single {
                semantic_key: old_context,
                ..
            }),
            Some(TerminalKeywordRowReuseKey::Single {
                semantic_key: new_context,
                ..
            }),
        ) = (
            self.records.get(&row).and_then(|record| record.reuse_key),
            reuse_key,
        )
        else {
            return None;
        };
        // Only retain a same-column prefix on the same unwrapped line. A changed
        // logical line or viewport must not inherit another line's matches.
        if old_context != new_context
            || self.cols != snapshot.cols
            || self.scrollback_len != snapshot.scrollback_len
            || source.line_id.is_none()
            || source.line_id != snapshot_row.line_id
            || row_semantic_key(source) != row_semantic_key(snapshot_row)
            || source.wrapped
            || snapshot_row.wrapped
            || self
                .source_buffer
                .get(row + 1)
                .is_some_and(|row| row.wrapped)
            || snapshot.row(row + 1).is_some_and(|row| row.wrapped)
        {
            return None;
        }
        let ranges = self.records.get(&row)?.ranges.as_ref()?;
        let end_col = ranges.last()?.end_col;
        let unchanged_cols = source
            .cells
            .iter()
            .zip(snapshot_row.cells.iter())
            .take(end_col)
            .take_while(|(old, new)| old.text == new.text && old.width == new.width)
            .count();
        let retained = ranges.partition_point(|range| range.end_col <= unchanged_cols);
        (retained > 0).then(|| TerminalKeywordHighlightLookup::Stale(&ranges[..retained]))
    }

    /// Whether this snapshot already carries highlights for `row`.
    pub fn has_row(&self, row: usize, snapshot: &TerminalSnapshot) -> bool {
        let reuse_key = terminal_keyword_row_reuse_key(snapshot, row);
        self.has_row_at_with_reuse_key(row, snapshot, reuse_key)
    }

    fn has_row_at_with_reuse_key(
        &self,
        row: usize,
        snapshot: &TerminalSnapshot,
        reuse_key: Option<TerminalKeywordRowReuseKey>,
    ) -> bool {
        let Some(snapshot_row) = snapshot.row(row) else {
            return false;
        };
        self.records.get(&row).is_some_and(|record| {
            record.source.revision == snapshot_row.revision
                && record.source.wrapped == snapshot_row.wrapped
                && record.reuse_key == reuse_key
        })
    }
}

pub fn terminal_keyword_highlight_expanded_rows(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
) -> Range<usize> {
    let start = rows.start.min(snapshot.row_count());
    let end = rows.end.min(snapshot.row_count()).max(start);
    if start == end {
        return start..end;
    }
    if let Some(index) = snapshot.logical_lines.as_ref() {
        let source_start = snapshot
            .total_rows
            .saturating_sub(snapshot.display_offset)
            .saturating_sub(snapshot.row_count());
        return index
            .group(source_start + start)
            .start
            .saturating_sub(source_start)
            ..index
                .group(source_start + end - 1)
                .end
                .saturating_sub(source_start)
                .min(snapshot.row_count());
    }
    let first = terminal_keyword_wrapped_group_bounds(snapshot, start);
    let last = terminal_keyword_wrapped_group_bounds(snapshot, end.saturating_sub(1));
    first.start..last.end
}

pub fn precompute_terminal_keyword_highlights(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    palette: nyaterm_ui::ThemePalette,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
) -> TerminalKeywordHighlightSnapshot {
    precompute_terminal_keyword_highlights_for_rows(
        snapshot,
        highlighter,
        palette,
        previous,
        0..snapshot.row_count(),
    )
}

pub fn precompute_terminal_keyword_highlights_for_rows(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    palette: nyaterm_ui::ThemePalette,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: Range<usize>,
) -> TerminalKeywordHighlightSnapshot {
    precompute_terminal_keyword_highlights_for_rows_with_stats(
        snapshot,
        highlighter,
        palette,
        previous,
        requested_rows,
    )
    .0
}

pub fn precompute_terminal_keyword_highlights_for_rows_with_stats(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    palette: nyaterm_ui::ThemePalette,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: Range<usize>,
) -> (
    TerminalKeywordHighlightSnapshot,
    TerminalKeywordHighlightPrecomputeStats,
) {
    precompute_terminal_keyword_highlights_for_rows_with_stats_and_cancel(
        snapshot,
        highlighter,
        palette,
        previous,
        requested_rows,
        || false,
    )
    .expect("non-cancelling keyword precompute")
}

pub fn precompute_terminal_keyword_highlights_for_rows_with_stats_and_cancel(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    palette: nyaterm_ui::ThemePalette,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: Range<usize>,
    cancelled: impl FnMut() -> bool,
) -> Option<(
    TerminalKeywordHighlightSnapshot,
    TerminalKeywordHighlightPrecomputeStats,
)> {
    let _ = palette;
    precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
        snapshot,
        highlighter,
        previous,
        &[requested_rows],
        cancelled,
    )
}

/// Prepare disjoint visible ranges in one worker and one bounded result.
pub fn precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: &[Range<usize>],
    cancelled: impl FnMut() -> bool,
) -> Option<(
    TerminalKeywordHighlightSnapshot,
    TerminalKeywordHighlightPrecomputeStats,
)> {
    precompute_keyword_rows(
        snapshot,
        highlighter,
        previous,
        requested_rows,
        cancelled,
        None,
    )
    .now_or_never()
    .expect("synchronous precompute never yields")
}

/// Give other background jobs a turn between logical lines without publishing
/// a partial snapshot or restarting the scan of already completed rows.
pub async fn precompute_terminal_keyword_highlights_cooperatively(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: &[Range<usize>],
    cancelled: impl FnMut() -> bool,
) -> Option<(
    TerminalKeywordHighlightSnapshot,
    TerminalKeywordHighlightPrecomputeStats,
)> {
    precompute_keyword_rows(
        snapshot,
        highlighter,
        previous,
        requested_rows,
        cancelled,
        Some(Duration::from_millis(4)),
    )
    .await
}

/// Expand soft lines, but never reconnect text across a folded output block.
pub fn terminal_keyword_highlight_expanded_ranges(
    snapshot: &TerminalSnapshot,
    requested: &[Range<usize>],
) -> Vec<Range<usize>> {
    let source_start = snapshot
        .total_rows
        .saturating_sub(snapshot.display_offset)
        .saturating_sub(snapshot.row_count());
    let visible = |range: Range<usize>| -> Vec<Range<usize>> {
        let start = range.start.min(snapshot.row_count());
        let end = range.end.min(snapshot.row_count()).max(start);
        if let Some(projection) = snapshot.display_rows.as_ref() {
            projection
                .visible_source_ranges(source_start + start..source_start + end)
                .map(|range| range.start - source_start..range.end - source_start)
                .collect()
        } else if start < end {
            std::iter::once(start..end).collect()
        } else {
            Vec::new()
        }
    };
    let mut ranges: Vec<Range<usize>> = requested
        .iter()
        .cloned()
        .flat_map(&visible)
        .flat_map(|range| visible(terminal_keyword_highlight_expanded_rows(snapshot, range)))
        .collect();
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut().filter(|last| last.end >= range.start) {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

async fn precompute_keyword_rows(
    snapshot: &TerminalSnapshot,
    highlighter: &TerminalKeywordHighlighter,
    previous: Option<&TerminalKeywordHighlightSnapshot>,
    requested_rows: &[Range<usize>],
    mut cancelled: impl FnMut() -> bool,
    time_slice: Option<Duration>,
) -> Option<(
    TerminalKeywordHighlightSnapshot,
    TerminalKeywordHighlightPrecomputeStats,
)> {
    let previous = previous.filter(|previous| previous.rules_key == highlighter.rules_key);
    let requested_rows = terminal_keyword_highlight_expanded_ranges(snapshot, requested_rows);
    let mut stats = TerminalKeywordHighlightPrecomputeStats {
        requested_rows: requested_rows.iter().map(Range::len).sum(),
        ..TerminalKeywordHighlightPrecomputeStats::default()
    };
    let mut records = BTreeMap::new();
    let mut started = Instant::now();
    for requested in &requested_rows {
        let mut row = requested.start;
        while row < requested.end {
            if !records.is_empty() && time_slice.is_some_and(|slice| started.elapsed() >= slice) {
                let mut yielded = false;
                futures::future::poll_fn(|cx| {
                    if yielded {
                        return std::task::Poll::Ready(());
                    }
                    yielded = true;
                    cx.waker().wake_by_ref();
                    std::task::Poll::Pending
                })
                .await;
                started = Instant::now();
            }
            if cancelled() {
                return None;
            }
            let group = terminal_keyword_wrapped_group_bounds(snapshot, row);
            let group_range = row..group.end.min(requested.end);
            let mut group_keys: smallvec::SmallVec<[_; 1]> =
                smallvec::smallvec![None; group_range.len()];
            fill_group_reuse_keys(snapshot, group, row, &mut group_keys);
            // An absent entry is a miss, while a present None is a cached
            // empty row. Look up each key once and reuse the whole group or
            // none of it. Keep the common one-row result inline.
            let reused = previous.and_then(|previous| {
                group_keys
                    .iter()
                    .map(|key| previous.rows_by_reuse_key.get(&(*key)?).cloned())
                    .collect::<Option<smallvec::SmallVec<[_; 1]>>>()
            });
            let group_rows = if let Some(reused) = reused {
                stats.reused_rows += reused.len();
                reused
            } else {
                let group_is_input = group_range.contains(&snapshot.cursor.row)
                    && terminal_keyword_group_is_input(&snapshot.rows()[group_range.clone()]);
                let mut scan = KeywordScan::new(&mut cancelled);
                let ranges = if group.oversized {
                    stats.oversized_wrapped_groups += 1;
                    stats.degraded_rows += group_range.len();
                    group_range
                        .clone()
                        .map(|row| {
                            terminal_keyword_ranges_for_wrapped_group(
                                snapshot,
                                row..row + 1,
                                highlighter,
                                Some(&mut stats),
                                true,
                                row == snapshot.cursor.row
                                    && terminal_keyword_group_is_input(
                                        &snapshot.rows()[row..row + 1],
                                    ),
                                &mut scan,
                            )
                            .map(|mut rows| rows.pop().unwrap_or_default())
                        })
                        .collect::<Option<Vec<_>>>()?
                } else {
                    terminal_keyword_ranges_for_wrapped_group(
                        snapshot,
                        group_range.clone(),
                        highlighter,
                        Some(&mut stats),
                        false,
                        group_is_input,
                        &mut scan,
                    )?
                };
                stats.regex_limits_hit += scan.limits_hit;
                ranges
                    .into_iter()
                    .map(|ranges| (!ranges.is_empty()).then(|| Arc::new(ranges)))
                    .collect()
            };
            for ((idx, reuse_key), ranges) in group_range.clone().zip(group_keys).zip(group_rows) {
                records.insert(
                    idx,
                    TerminalKeywordRowRecord {
                        source: snapshot.rows()[idx].clone(),
                        reuse_key,
                        ranges,
                    },
                );
            }
            row = group_range.end;
        }
    }
    let rows_by_reuse_key = records
        .values()
        .filter_map(|record| record.reuse_key.map(|key| (key, record.ranges.clone())))
        .collect();
    let snapshot = TerminalKeywordHighlightSnapshot {
        rules_key: highlighter.rules_key,
        cols: snapshot.cols,
        cursor_row: snapshot.cursor.row,
        alternate_screen: snapshot.history.alternate_screen,
        display_offset: snapshot.display_offset,
        scrollback_len: snapshot.scrollback_len,
        row_count: snapshot.row_count(),
        records,
        covered_ranges: requested_rows,
        source_buffer: snapshot.row_data.clone(),
        projection: snapshot.display_rows.clone(),
        rows_by_reuse_key,
    };
    stats.known_rows = snapshot.known_row_count();
    stats.range_count = snapshot.range_count();
    Some((snapshot, stats))
}

#[derive(Clone, Copy)]
struct TerminalKeywordWrappedGroup {
    start: usize,
    end: usize,
    oversized: bool,
}

#[derive(Clone, Copy)]
struct TerminalKeywordByteCell {
    row: usize,
    start_col: usize,
    end_col: usize,
    start_byte: usize,
    end_byte: usize,
}

fn terminal_keyword_wrapped_group_bounds(
    snapshot: &TerminalSnapshot,
    row: usize,
) -> TerminalKeywordWrappedGroup {
    #[cfg(test)]
    KEYWORD_GROUP_SCANS.set(KEYWORD_GROUP_SCANS.get() + 1);
    let source_start = snapshot
        .total_rows
        .saturating_sub(snapshot.display_offset)
        .saturating_sub(snapshot.row_count());
    let hidden = |row: usize| {
        snapshot
            .display_rows
            .as_ref()
            .is_some_and(|projection| projection.hidden(source_start + row))
    };
    let row = row.min(snapshot.row_count());
    let mut start = row;
    // The backward scan already counts the requested row. Extend this same
    // half-open range so the end always advances past a valid request.
    let mut end = row.saturating_add(1).min(snapshot.row_count());
    let row_bytes = |idx| snapshot.row(idx).map_or(0, |row| row.untrimmed_bytes);
    // Isolated rows never consume a wrap budget. This is the common path on
    // log output and must not walk every cell just to check a cached revision.
    if (start == 0 || !snapshot.row(start).is_some_and(|r| r.wrapped) || hidden(start - 1))
        && (!snapshot.row(end).is_some_and(|r| r.wrapped) || hidden(end))
    {
        return TerminalKeywordWrappedGroup {
            start,
            end,
            oversized: false,
        };
    }
    let initial_bytes = row_bytes(row);
    let mut bytes = initial_bytes;
    while start > 0
        && !hidden(start - 1)
        && snapshot.row(start).is_some_and(|row| row.wrapped)
        && end - start < MAX_KEYWORD_WRAPPED_GROUP_ROWS
        && bytes < MAX_KEYWORD_WRAPPED_GROUP_BYTES
    {
        let next_bytes = bytes.saturating_add(row_bytes(start - 1));
        if next_bytes > MAX_KEYWORD_WRAPPED_GROUP_BYTES {
            break;
        }
        start -= 1;
        bytes = next_bytes;
    }
    let truncated_before =
        start > 0 && !hidden(start - 1) && snapshot.row(start).is_some_and(|row| row.wrapped);
    if truncated_before {
        start = row;
        bytes = initial_bytes;
    }
    while end < snapshot.row_count()
        && !hidden(end)
        && snapshot.row(end).is_some_and(|row| row.wrapped)
        && end - start < MAX_KEYWORD_WRAPPED_GROUP_ROWS
        && bytes < MAX_KEYWORD_WRAPPED_GROUP_BYTES
    {
        let next_bytes = bytes.saturating_add(row_bytes(end));
        if next_bytes > MAX_KEYWORD_WRAPPED_GROUP_BYTES {
            break;
        }
        bytes = next_bytes;
        end += 1;
    }
    let truncated_after = end < snapshot.row_count()
        && !hidden(end)
        && snapshot.row(end).is_some_and(|row| row.wrapped);
    TerminalKeywordWrappedGroup {
        start,
        end,
        oversized: truncated_before || truncated_after,
    }
}

pub(super) fn terminal_keyword_row_reuse_key(
    snapshot: &TerminalSnapshot,
    row: usize,
) -> Option<TerminalKeywordRowReuseKey> {
    snapshot.row(row)?;
    let group = terminal_keyword_wrapped_group_bounds(snapshot, row);
    let mut key = None;
    fill_group_reuse_keys(snapshot, group, row, std::slice::from_mut(&mut key));
    key
}

#[cfg(test)]
pub(super) fn terminal_keyword_row_reuse_keys(
    snapshot: &TerminalSnapshot,
) -> Vec<Option<TerminalKeywordRowReuseKey>> {
    terminal_keyword_row_reuse_keys_for_rows(snapshot, 0..snapshot.row_count())
}

pub(super) fn terminal_keyword_row_reuse_keys_for_rows(
    snapshot: &TerminalSnapshot,
    requested: Range<usize>,
) -> Vec<Option<TerminalKeywordRowReuseKey>> {
    let start = requested.start.min(snapshot.row_count());
    let end = requested.end.min(snapshot.row_count()).max(start);
    let mut keys = vec![None; end - start];
    let mut row = start;
    while row < end {
        let group = terminal_keyword_wrapped_group_bounds(snapshot, row);
        let group_end = group.end.min(end);
        fill_group_reuse_keys(
            snapshot,
            group,
            row,
            &mut keys[row - start..group_end - start],
        );
        row = group_end;
    }
    keys
}

fn fill_group_reuse_keys(
    snapshot: &TerminalSnapshot,
    group: TerminalKeywordWrappedGroup,
    row: usize,
    keys: &mut [Option<TerminalKeywordRowReuseKey>],
) {
    let group_end = row + keys.len();
    if group.oversized || group.end == group.start.saturating_add(1) {
        for idx in row..group_end {
            keys[idx - row] = snapshot
                .row(idx)
                .map(|source| TerminalKeywordRowReuseKey::Single {
                    revision: source.revision,
                    semantic_key: keyword_row_context_key(
                        source,
                        idx == snapshot.cursor.row,
                        snapshot.history.alternate_screen,
                        group.oversized,
                    ),
                });
        }
    } else {
        let mut hasher = DefaultHasher::new();
        snapshot.history.alternate_screen.hash(&mut hasher);
        ((group.start..group.end).contains(&snapshot.cursor.row)
            && snapshot.rows()[group.start..group.end]
                .iter()
                .any(|row| keyword_row_needs_input_fallback(row)))
        .hash(&mut hasher);
        for source in &snapshot.rows()[group.start..group.end] {
            source.signature.hash(&mut hasher);
            source.revision.hash(&mut hasher);
            source.wrapped.hash(&mut hasher);
            row_semantic_key(source).hash(&mut hasher);
        }
        let group_key = hasher.finish();
        for idx in row..group_end {
            keys[idx - row] = Some(TerminalKeywordRowReuseKey::Wrapped {
                group_key,
                row_offset: idx - group.start,
            });
        }
    }
}

fn keyword_row_context_key(
    row: &TerminalSnapshotRow,
    cursor: bool,
    alternate_screen: bool,
    degraded: bool,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    alternate_screen.hash(&mut hasher);
    degraded.hash(&mut hasher);
    row.wrapped.hash(&mut hasher);
    row_semantic_key(row).hash(&mut hasher);
    (cursor && keyword_row_needs_input_fallback(row)).hash(&mut hasher);
    hasher.finish()
}

fn keyword_row_needs_input_fallback(row: &TerminalSnapshotRow) -> bool {
    row.shell_input_columns.is_none()
        && (row.command_mark == Some(nyaterm_terminal::ShellCommandMark::Prompt)
            || row.shell_input == Some(nyaterm_terminal::ShellInputLineKind::Active))
}

fn terminal_keyword_ranges_for_wrapped_group(
    snapshot: &TerminalSnapshot,
    rows: Range<usize>,
    highlighter: &TerminalKeywordHighlighter,
    mut stats: Option<&mut TerminalKeywordHighlightPrecomputeStats>,
    suppress_line_roles: bool,
    assume_input: bool,
    scan: &mut KeywordScan<'_>,
) -> Option<Vec<Vec<TerminalKeywordRange>>> {
    let range_build_started = Instant::now();
    let row_count = rows.end.saturating_sub(rows.start);
    let mut row_ranges = vec![Vec::new(); row_count];
    if row_count == 0
        || (highlighter.session.is_empty()
            && highlighter.global.is_empty()
            && highlighter.semantic.is_empty())
    {
        return Some(row_ranges);
    }

    let cell_count = snapshot.rows()[rows.clone()]
        .iter()
        .map(|row| row.cells.len())
        .sum();
    let mut line = String::with_capacity(cell_count);
    // Uniform single-byte groups need no per-cell mapping, even across wraps.
    let cols = snapshot.rows()[rows.start].cells.len();
    let direct = cols != 0
        && snapshot.rows()[rows.clone()]
            .iter()
            .all(|row| {
                // A full ASCII span contains neither multi-byte glyphs nor
                // combining marks. Missing spacers shorten the byte count.
                row.cells.len() == cols && row.untrimmed_bytes == cols
                    && (matches!(row.styled_spans.as_ref(), [span] if span.text.len() == cols && span.text.is_ascii())
                        || row.cells.iter().all(|c| c.width == 1 && c.text.len() <= 1))
            });
    let mut byte_cells = Vec::with_capacity(if direct { 0 } else { cell_count });
    let mut context = SemanticContext {
        suppress_line_roles,
        continuation: snapshot.row(rows.start).is_some_and(|row| row.wrapped),
        ..SemanticContext::default()
    };
    for row in rows.clone() {
        let Some(snapshot_row) = snapshot.row(row) else {
            continue;
        };
        context.integrated |= snapshot_row.shell_integration;
        // Unlike row.text, a full span retains tabs and trailing spaces. A
        // shorter span may have lost default blanks, so walk the cells then.
        if direct
            && snapshot_row.shell_input_columns.is_none()
            && snapshot_row.command_mark != Some(nyaterm_terminal::ShellCommandMark::Prompt)
            && let [span] = snapshot_row.styled_spans.as_ref()
            && span.text.len() == cols
        {
            line.push_str(&span.text);
            continue;
        }
        for (col, cell) in snapshot_row.cells.iter().enumerate() {
            if cell.width == 0 {
                continue;
            }
            let text = if cell.text.is_empty() {
                " "
            } else {
                cell.text()
            };
            let width = usize::from(cell.width).max(1);
            let start_col = col;
            let end_col = col.saturating_add(width);
            let start_byte = line.len();
            line.push_str(text);
            let end_byte = line.len();
            if snapshot_row.command_mark == Some(nyaterm_terminal::ShellCommandMark::Prompt)
                && snapshot_row.shell_input_columns.is_none()
            {
                extend_region(&mut context.prompt, start_byte, end_byte);
            }
            if let Some((start, end)) = snapshot_row.shell_input_columns {
                if col >= start && col < end {
                    extend_region(&mut context.input, start_byte, end_byte);
                }
                if col < start {
                    extend_region(&mut context.prompt, start_byte, end_byte);
                }
            }
            if !direct {
                byte_cells.push(TerminalKeywordByteCell {
                    row,
                    start_col,
                    end_col,
                    start_byte,
                    end_byte,
                });
            }
        }
    }
    // A group known to be the live input line, but with no input columns from
    // the shell, still has to colour its prompt and command: ask for the prompt
    // fallback explicitly instead of trusting the integration flag.
    context.output = snapshot.history.alternate_screen
        || (context.integrated
            && !assume_input
            && context.input.is_empty()
            && context.prompt.is_empty());
    if assume_input && context.input.is_empty() {
        context.input_anchor_missing = true;
    }
    let line_build_duration = range_build_started.elapsed();
    if let Some(stats) = stats.as_mut() {
        stats.processed_bytes = stats.processed_bytes.saturating_add(line.len());
    }
    if line.is_empty() {
        if let Some(stats) = stats.as_mut() {
            stats.range_build_duration_us = stats
                .range_build_duration_us
                .saturating_add(duration_micros_u64(line_build_duration));
        }
        return Some(row_ranges);
    }

    let match_started = Instant::now();
    let matches = scan_keyword_layers(&line, highlighter, &context, scan)?;
    let match_duration = match_started.elapsed();
    let range_map_started = Instant::now();
    for found in matches {
        if found.start >= found.end || found.end > line.len() {
            continue;
        }
        if direct {
            let mut start = found.start;
            while start < found.end {
                let index = start / cols;
                let offset = index * cols;
                let end = found.end.min(offset + cols);
                push_keyword_range(&mut row_ranges[index], start - offset, end - offset, &found);
                start = end;
            }
            continue;
        }
        let start_idx = byte_cells.partition_point(|cell| cell.end_byte <= found.start);
        for cell in byte_cells[start_idx..]
            .iter()
            .take_while(|cell| cell.start_byte < found.end)
        {
            let row_idx = cell.row.saturating_sub(rows.start);
            if let Some(ranges) = row_ranges.get_mut(row_idx) {
                push_keyword_range(ranges, cell.start_col, cell.end_col, &found);
            }
        }
    }
    if let Some(stats) = stats.as_mut() {
        stats.match_duration_us = stats
            .match_duration_us
            .saturating_add(duration_micros_u64(match_duration));
        stats.range_build_duration_us = stats
            .range_build_duration_us
            .saturating_add(duration_micros_u64(line_build_duration))
            .saturating_add(duration_micros_u64(range_map_started.elapsed()));
    }

    Some(row_ranges)
}

fn push_keyword_range(
    ranges: &mut Vec<TerminalKeywordRange>,
    start_col: usize,
    end_col: usize,
    found: &KeywordPaintRange,
) {
    if let Some(previous) = ranges.last_mut()
        && previous.color == found.color
        && previous.background == found.background
        && previous.user == found.user
        && previous.end_col >= start_col
    {
        previous.end_col = previous.end_col.max(end_col);
        return;
    }
    ranges.push(TerminalKeywordRange {
        start_col,
        end_col,
        color: found.color,
        background: found.background,
        user: found.user,
    });
}

fn duration_micros_u64(duration: Duration) -> u64 {
    duration.as_micros().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
fn keyword_matches_highlighter(
    line: &str,
    highlighter: &TerminalKeywordHighlighter,
) -> Vec<(usize, usize, u32)> {
    keyword_matches_with_context(line, highlighter, &SemanticContext::default())
        .into_iter()
        .map(|found| (found.start, found.end, found.color))
        .collect()
}

#[derive(Debug)]
struct ScanCancelled;

struct KeywordScan<'a> {
    cancelled: &'a mut dyn FnMut() -> bool,
    limits_hit: usize,
}

impl<'a> KeywordScan<'a> {
    fn new(cancelled: &'a mut dyn FnMut() -> bool) -> Self {
        Self {
            cancelled,
            limits_hit: 0,
        }
    }
}

#[cfg(test)]
fn keyword_matches_with_context(
    line: &str,
    highlighter: &TerminalKeywordHighlighter,
    context: &SemanticContext,
) -> Vec<KeywordPaintRange> {
    scan_keyword_layers(
        line,
        highlighter,
        context,
        &mut KeywordScan::new(&mut || false),
    )
    .unwrap()
}

fn scan_keyword_layers(
    line: &str,
    highlighter: &TerminalKeywordHighlighter,
    context: &SemanticContext,
    scan: &mut KeywordScan<'_>,
) -> Option<Vec<KeywordPaintRange>> {
    let session = keyword_layer_matches(line, &highlighter.session, scan)?;
    let global = keyword_layer_matches(line, &highlighter.global, scan)?;
    Some(
        highlighter
            .semantic
            .ranges_with_background(line, context, &session, &global),
    )
}

fn row_semantic_key(row: &TerminalSnapshotRow) -> u64 {
    let mut hasher = DefaultHasher::new();
    (
        row.command_mark,
        row.shell_input,
        row.shell_input_columns,
        row.shell_integration,
    )
        .hash(&mut hasher);
    hasher.finish()
}

/// Match one layer of the user rules against a line.
///
/// Every layer runs its own leftmost-longest scan, so a global pattern can
/// never hide a session pattern that starts at the same place. Which layer
/// wins a contested range is decided when the layers are laid over each other.
fn keyword_layer_matches(
    line: &str,
    layer: &CompiledKeywordLayer,
    scan: &mut KeywordScan<'_>,
) -> Option<Vec<KeywordMatch>> {
    if line.is_empty() || layer.is_empty() {
        return Some(Vec::new());
    }

    // ASCII literals can also match Unicode case-fold equivalents (K/K and
    // S/ſ). Other Unicode output (e.g. Chinese logs containing ASCII keywords)
    // still uses the automaton. Compile the fallback only on the first row
    // containing one of these equivalents, then reuse it with the layer.
    let unicode_rules = if layer.literal_rules.is_empty() || !line.contains(['K', 'ſ']) {
        &[][..]
    } else {
        layer
            .unicode_literal_rules
            .get_or_init(|| {
                layer
                    .literal_rules
                    .iter()
                    .filter(|rule| {
                        rule.pattern
                            .bytes()
                            .any(|byte| matches!(byte, b'k' | b'K' | b's' | b'S'))
                    })
                    .filter_map(|rule| {
                        CompiledPattern::compile_linear(&keyword_pattern_source(
                            &rule.pattern,
                            false,
                            false,
                            false,
                        ))
                        .ok()
                        .map(|pattern| CompiledKeywordRule {
                            pattern,
                            color: rule.color,
                            background: rule.background,
                            priority: rule.priority,
                        })
                    })
                    .collect()
            })
            .as_slice()
    };
    let regex_rules = || layer.regex_rules.iter().chain(unicode_rules);
    let mut regex_pending = regex_rules()
        .map(|rule| pending_regex_match(rule, line, 0, scan))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let next_literal = |cursor: usize| {
        layer
            .literal_automaton
            .as_ref()
            .and_then(|automaton| automaton.find(&line[cursor..]))
            .and_then(|found| {
                let rule = layer.literal_rules.get(found.pattern().as_usize())?;
                Some(PendingKeywordMatch {
                    start: cursor.saturating_add(found.start()),
                    end: cursor.saturating_add(found.end()),
                    color: rule.color,
                    background: rule.background,
                    priority: rule.priority,
                })
            })
    };
    // A regex match before the next literal leaves that candidate (including
    // an exhausted scan) valid. Only overlapping candidates need a new scan.
    let mut literal = next_literal(0);
    let mut matches = Vec::new();
    loop {
        let best = regex_pending
            .iter()
            .flatten()
            .copied()
            .chain(literal)
            .reduce(|current, candidate| {
                if keyword_match_is_better(candidate, current) {
                    candidate
                } else {
                    current
                }
            });
        let Some(best) = best else {
            break;
        };
        matches.push((best.start, best.end, best.color, best.background));
        let cursor = best.end;
        if cursor >= line.len() {
            break;
        }
        if literal.is_some_and(|candidate| candidate.start < cursor) {
            literal = next_literal(cursor);
        }
        for (rule, pending) in regex_rules().zip(&mut regex_pending) {
            if pending.is_some_and(|candidate| candidate.start < cursor) {
                *pending = pending_regex_match(rule, line, cursor, scan).ok()?;
            }
        }
    }
    Some(matches)
}

fn pending_regex_match(
    rule: &CompiledKeywordRule,
    line: &str,
    mut cursor: usize,
    scan: &mut KeywordScan<'_>,
) -> Result<Option<PendingKeywordMatch>, ScanCancelled> {
    while cursor < line.len() {
        // Even a zero-width rule can require many separate VM invocations.
        if rule.pattern.is_enhanced() && (scan.cancelled)() {
            return Err(ScanCancelled);
        }
        match rule.pattern.scan_from(line, cursor) {
            RegexScan::Match(range) if !range.is_empty() => {
                return Ok(Some(PendingKeywordMatch {
                    start: range.start,
                    end: range.end,
                    color: rule.color,
                    background: rule.background,
                    priority: rule.priority,
                }));
            }
            RegexScan::Match(range) => {
                cursor = next_char_boundary(line, range.start).unwrap_or(line.len());
            }
            RegexScan::NoMatch => break,
            RegexScan::Limit => {
                scan.limits_hit += 1;
                break;
            }
        }
    }
    Ok(None)
}

pub(super) fn keyword_matches_compiled(
    line: &str,
    compiled: &[CompiledKeywordRule],
) -> Vec<KeywordMatch> {
    let mut never_cancel = || false;
    let mut scan = KeywordScan::new(&mut never_cancel);
    let mut pending = compiled
        .iter()
        .map(|rule| pending_regex_match(rule, line, 0, &mut scan).unwrap())
        .collect::<Vec<_>>();
    let mut matches = Vec::new();
    let mut cursor = 0;

    loop {
        for (rule, candidate) in compiled.iter().zip(pending.iter_mut()) {
            if candidate.is_some_and(|candidate| candidate.start < cursor) {
                *candidate = pending_regex_match(rule, line, cursor, &mut scan).unwrap();
            }
        }

        let Some(best) = pending
            .iter()
            .flatten()
            .copied()
            .reduce(|current, candidate| {
                if keyword_match_is_better(candidate, current) {
                    candidate
                } else {
                    current
                }
            })
        else {
            break;
        };

        debug_assert!(best.start >= cursor);
        debug_assert!(best.end > best.start);
        matches.push((best.start, best.end, best.color, best.background));
        cursor = best.end;
        if cursor >= line.len() {
            break;
        }
    }

    matches
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingKeywordMatch {
    start: usize,
    end: usize,
    color: u32,
    /// The background of the rule that matched. The paint needs the background
    /// of the rule itself: two rules can share a text colour and then a
    /// colour keyed lookup hands the wrong background to one of them.
    background: Option<u32>,
    priority: usize,
}

fn keyword_match_is_better(candidate: PendingKeywordMatch, current: PendingKeywordMatch) -> bool {
    candidate.start < current.start
        || (candidate.start == current.start && candidate.end > current.end)
        || (candidate.start == current.start
            && candidate.end == current.end
            && candidate.priority < current.priority)
}

fn next_char_boundary(line: &str, start: usize) -> Option<usize> {
    if start >= line.len() {
        return None;
    }
    line[start..]
        .char_indices()
        .nth(1)
        .map(|(offset, _)| start + offset)
        .or(Some(line.len()))
}

pub fn compile_terminal_keyword_highlighter(
    rules: &[ResolvedKeywordHighlightRule],
    config: TerminalKeywordHighlightConfig,
) -> TerminalKeywordHighlighter {
    let layers = compile_keyword_rule_sets(rules, config.engine_policy);
    TerminalKeywordHighlighter {
        config,
        rules_key: terminal_keyword_highlight_config_key(rules, config),
        session: layers.session,
        global: layers.global,
        semantic: SemanticHighlighter::compile(rules, config),
    }
}

pub fn terminal_keyword_highlight_config_key(
    rules: &[ResolvedKeywordHighlightRule],
    config: TerminalKeywordHighlightConfig,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    terminal_keyword_rules_key(rules).hash(&mut hasher);
    config.hash(&mut hasher);
    hasher.finish()
}

impl TerminalKeywordHighlighter {
    pub fn config(&self) -> TerminalKeywordHighlightConfig {
        self.config
    }
}

pub fn terminal_keyword_rules_key(rules: &[ResolvedKeywordHighlightRule]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for rule in rules {
        rule.id.hash(&mut hasher);
        rule.patterns.hash(&mut hasher);
        rule.color.hash(&mut hasher);
        rule.background.hash(&mut hasher);
        rule.enabled.hash(&mut hasher);
        // The matching options change what the patterns match, so they belong
        // into the cache key.
        rule.case_sensitive.hash(&mut hasher);
        rule.whole_word.hash(&mut hasher);
        rule.use_regex.hash(&mut hasher);
        // The scope decides which layer owns a range, so a rule that changes
        // layer has to invalidate the cached rows.
        rule.scope.hash(&mut hasher);
    }
    hasher.finish()
}

/// Names are editor metadata; changing them must retain compiled matchers and
/// ready rows, including work already running against the previous projection.
pub fn terminal_keyword_rules_equal_for_paint(
    left: &[ResolvedKeywordHighlightRule],
    right: &[ResolvedKeywordHighlightRule],
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.id == right.id
                && left.patterns == right.patterns
                && left.color == right.color
                && left.background == right.background
                && left.enabled == right.enabled
                && left.case_sensitive == right.case_sensitive
                && left.whole_word == right.whole_word
                && left.use_regex == right.use_regex
                && left.scope == right.scope
        })
}

pub(super) fn keyword_highlight_spans_compiled(
    line: &str,
    compiled: &[CompiledKeywordRule],
) -> Vec<TerminalHighlightSpan> {
    if compiled.is_empty() || line.is_empty() {
        return vec![TerminalHighlightSpan {
            text: line.to_string(),
            color: None,
            bg: None,
            keyword: false,
            underline: false,
            strikeout: false,
            bold: false,
            italic: false,
            hidden: false,
        }];
    }

    let matches = keyword_matches_compiled(line, compiled);
    if matches.is_empty() {
        return vec![TerminalHighlightSpan {
            text: line.to_string(),
            color: None,
            bg: None,
            keyword: false,
            underline: false,
            strikeout: false,
            bold: false,
            italic: false,
            hidden: false,
        }];
    }

    let mut spans = Vec::new();
    let mut cursor = 0;
    for (start, end, color, background) in matches {
        if start > cursor {
            spans.push(TerminalHighlightSpan {
                text: line[cursor..start].to_string(),
                color: None,
                bg: None,
                keyword: false,
                underline: false,
                strikeout: false,
                bold: false,
                italic: false,
                hidden: false,
            });
        }
        spans.push(TerminalHighlightSpan {
            text: line[start..end].to_string(),
            color: Some(color),
            bg: background,
            keyword: true,
            underline: false,
            strikeout: false,
            bold: false,
            italic: false,
            hidden: false,
        });
        cursor = end;
    }

    if cursor < line.len() {
        spans.push(TerminalHighlightSpan {
            text: line[cursor..].to_string(),
            color: None,
            bg: None,
            keyword: false,
            underline: false,
            strikeout: false,
            bold: false,
            italic: false,
            hidden: false,
        });
    }
    spans
}
#[cfg(test)]
pub(super) fn compile_keyword_rules(
    rules: &[ResolvedKeywordHighlightRule],
    policy: RegexEnginePolicy,
) -> CompiledKeywordRules {
    compile_keyword_rules_with_filter(rules, |_| true, policy)
}

/// Compile the user rules of every layer separately.
///
/// Each layer gets its own automaton. A single leftmost-longest automaton
/// would let a longer global pattern shadow a session pattern that starts at
/// the same place, which is exactly the conflict the layers exist to resolve.
fn compile_keyword_rule_sets(
    rules: &[ResolvedKeywordHighlightRule],
    policy: RegexEnginePolicy,
) -> CompiledKeywordLayers {
    let mut session = Vec::new();
    let mut global = Vec::new();
    for rule in rules {
        match rule.scope {
            KeywordHighlightScope::Session => session.push(rule),
            KeywordHighlightScope::Global => global.push(rule),
            // The built-in rules are painted by the semantic pipeline, which is
            // the lowest layer by construction.
            KeywordHighlightScope::System => {}
        }
    }
    CompiledKeywordLayers {
        session: compile_keyword_layer(&session, policy),
        global: compile_keyword_layer(&global, policy),
    }
}

fn compile_keyword_layer(
    rules: &[&ResolvedKeywordHighlightRule],
    policy: RegexEnginePolicy,
) -> CompiledKeywordLayer {
    let mut regex_rules = Vec::new();
    let mut literal_rules = Vec::new();
    for (priority, rule) in rules
        .iter()
        .copied()
        // Only session and global rules reach a layer, so a rule carrying the
        // id of a built-in one is still the user's own rule: compile its
        // patterns here. The semantic highlighter then lets it shadow the
        // built-in entry with the same id instead of dropping the user's
        // colour.
        .filter(|rule| rule.enabled)
        .enumerate()
    {
        let color = parse_hex_rgb(&rule.color).unwrap_or(0x79c0ff);
        let background = rule.background.as_deref().and_then(parse_hex_rgb);
        let alts = rule
            .patterns
            .iter()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if alts.is_empty() {
            continue;
        }
        let mut regex_alts = Vec::new();
        for pattern in alts {
            let literal = (!rule.case_sensitive && !rule.whole_word)
                .then(|| literal_keyword_pattern(&pattern, rule.use_regex))
                .flatten()
                .filter(|literal| literal.is_ascii());
            if let Some(pattern) = literal {
                literal_rules.push(CompiledLiteralKeywordRule {
                    pattern,
                    color,
                    background,
                    priority,
                });
            } else {
                regex_alts.push(pattern);
            }
        }
        compile_keyword_regex_alternatives(
            regex_alts,
            color,
            background,
            priority,
            rule,
            policy,
            &mut regex_rules,
        );
    }
    literal_rules.sort_by(|left, right| {
        right
            .pattern
            .len()
            .cmp(&left.pattern.len())
            .then_with(|| left.priority.cmp(&right.priority))
    });
    let patterns = literal_rules
        .iter()
        .map(|rule| rule.pattern.as_str())
        .collect::<Vec<_>>();
    let literal_automaton = (!patterns.is_empty())
        .then(|| {
            AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .match_kind(MatchKind::LeftmostFirst)
                .build(patterns)
                .ok()
        })
        .flatten();
    CompiledKeywordLayer {
        regex_rules,
        literal_rules,
        literal_automaton,
        unicode_literal_rules: OnceLock::new(),
    }
}

#[cfg(test)]
fn compile_keyword_rules_with_filter(
    rules: &[ResolvedKeywordHighlightRule],
    include: impl Fn(&[String]) -> bool,
    policy: RegexEnginePolicy,
) -> CompiledKeywordRules {
    let mut compiled = Vec::new();
    for rule in rules.iter().filter(|rule| rule.enabled) {
        let color = parse_hex_rgb(&rule.color).unwrap_or(0x79c0ff);
        let background = rule.background.as_deref().and_then(parse_hex_rgb);
        let alts = rule
            .patterns
            .iter()
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if alts.is_empty() {
            continue;
        }
        if !include(&alts) {
            continue;
        }
        let priority = compiled.len();
        compile_keyword_regex_alternatives(
            alts,
            color,
            background,
            priority,
            rule,
            policy,
            &mut compiled,
        );
    }
    compiled
}

fn compile_keyword_regex_alternatives(
    alts: Vec<String>,
    color: u32,
    background: Option<u32>,
    priority: usize,
    rule: &ResolvedKeywordHighlightRule,
    policy: RegexEnginePolicy,
    out: &mut CompiledKeywordRules,
) {
    // Each line is an independent candidate in the leftmost/longest choice.
    // Joining with `|` would let an earlier short line hide a longer match.
    // Alternation written *within* one line retains normal regex semantics.
    for alt in alts {
        let source =
            keyword_pattern_source(&alt, rule.case_sensitive, rule.whole_word, rule.use_regex);
        match CompiledPattern::compile(&source, policy, RegexLimits::highlight()) {
            Ok(pattern) => out.push(CompiledKeywordRule {
                pattern,
                color,
                background,
                priority,
            }),
            Err(error) => {
                // Compiler diagnostics may repeat the user's expression. Keep
                // them in the editor and log only non-sensitive categories.
                tracing::debug!(
                    engine = ?error.engine,
                    needs_enhanced = error.needs_enhanced,
                    "keyword highlight pattern skipped"
                );
            }
        }
    }
}

fn literal_keyword_pattern(pattern: &str, use_regex: bool) -> Option<String> {
    if !use_regex {
        return Some(pattern.to_string());
    }
    let mut literal = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let escaped = chars.next()?;
            // Decode only punctuation emitted by regex::escape. Regex escapes
            // such as \b, \d, \xNN and flags must stay on the regex path.
            if !matches!(
                escaped,
                '\\' | '.'
                    | '+'
                    | '*'
                    | '?'
                    | '('
                    | ')'
                    | '|'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '^'
                    | '$'
                    | '#'
                    | '&'
                    | '-'
                    | '~'
            ) {
                return None;
            }
            literal.push(escaped);
        } else if matches!(
            ch,
            '.' | '^' | '$' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            return None;
        } else {
            literal.push(ch);
        }
    }
    Some(literal)
}

pub fn terminal_buffer_matches(
    output: &str,
    query: &str,
    flags: &TerminalSearchFlags,
    limit: usize,
    policy: RegexEnginePolicy,
) -> Result<Vec<TerminalBufferMatch>, String> {
    if query.trim().is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let mut matches = Vec::new();
    if flags.regex {
        let pattern = if flags.case_sensitive {
            query.to_string()
        } else {
            format!("(?i){query}")
        };
        // The search compiles the pattern like the highlight does, so a query
        // with look-around behaves the same in both places.
        let compiled = CompiledPattern::compile(&pattern, policy, RegexLimits::search())
            .map_err(|error| error.message)?;
        for (line_index, line) in output.lines().enumerate() {
            for found in compiled.find_iter(line) {
                let range = match found {
                    PatternMatch::Match(range) => range,
                    // The enhanced engine gave up on this line. The rest of
                    // the line stays unmatched.
                    PatternMatch::Limit => break,
                };
                if flags.whole_word && !is_whole_word_match(line, range.start, range.end) {
                    continue;
                }
                let start_col = terminal_cell_col_for_byte_index(line, range.start);
                let end_col = terminal_cell_col_for_byte_index(line, range.end);
                matches.push(TerminalBufferMatch {
                    line_index,
                    start_col,
                    end_col,
                });
                if matches.len() >= limit {
                    return Ok(matches);
                }
            }
        }
        return Ok(matches);
    }

    let needle = if flags.case_sensitive {
        query.to_string()
    } else {
        query.to_ascii_lowercase()
    };
    for (line_index, line) in output.lines().enumerate() {
        let haystack = if flags.case_sensitive {
            line.to_string()
        } else {
            line.to_ascii_lowercase()
        };
        let mut cursor = 0;
        while cursor <= haystack.len() {
            let Some(relative_start) = haystack[cursor..].find(&needle) else {
                break;
            };
            let start = cursor + relative_start;
            let end = start + needle.len();
            if !flags.whole_word || is_whole_word_match(line, start, end) {
                let start_col = terminal_cell_col_for_byte_index(line, start);
                let end_col = terminal_cell_col_for_byte_index(line, end);
                matches.push(TerminalBufferMatch {
                    line_index,
                    start_col,
                    end_col,
                });
                if matches.len() >= limit {
                    return Ok(matches);
                }
            }
            cursor = end.max(cursor + 1);
        }
    }
    Ok(matches)
}
pub(super) fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}
pub(super) fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}
pub(super) fn parse_hex_rgb(value: &str) -> Option<u32> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// The background the quick-pick palette pairs with a text colour.
///
/// The paint no longer derives a background from a colour: every rule
/// carries its own background from the rule set to the cell block. This
/// helper only documents the palette pairing that the quick rules bake
/// into their stored background.
#[cfg(test)]
pub(super) fn quick_highlight_background(text_color: u32) -> Option<u32> {
    nyaterm_core::KEYWORD_HIGHLIGHT_QUICK_COLORS
        .iter()
        .find_map(|(dark, light, background)| {
            if parse_hex_rgb(dark) == Some(text_color) || parse_hex_rgb(light) == Some(text_color) {
                parse_hex_rgb(background)
            } else {
                None
            }
        })
}

#[cfg(test)]
mod layer_tests;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nyaterm_core::{KeywordHighlightScope, ResolvedKeywordHighlightRule};
    use nyaterm_terminal::{
        TerminalScreen, TerminalSnapshot, terminal_char_cell_width, terminal_is_zero_width_mark,
    };

    use super::{
        CompiledKeywordRule, MAX_KEYWORD_WRAPPED_GROUP_BYTES, MAX_KEYWORD_WRAPPED_GROUP_ROWS,
        TerminalKeywordHighlightConfig, TerminalKeywordHighlightLookup,
        TerminalKeywordHighlightSnapshot, compile_keyword_rules,
        compile_terminal_keyword_highlighter, keyword_highlight_spans_compiled,
        keyword_matches_compiled, keyword_matches_highlighter, keyword_matches_with_context,
        parse_hex_rgb, precompute_terminal_keyword_highlights,
        precompute_terminal_keyword_highlights_for_rows,
        precompute_terminal_keyword_highlights_for_rows_with_stats, quick_highlight_background,
        terminal_buffer_matches, terminal_keyword_row_reuse_keys,
        terminal_keyword_row_reuse_keys_for_rows, terminal_keyword_rules_key,
        terminal_keyword_wrapped_group_bounds,
    };
    use crate::contrast::contrast_ratio;
    use crate::element::TerminalSearchFlags;
    use crate::semantic::SemanticContext;
    use crate::types::TerminalKeywordRange;
    use nyaterm_core::KEYWORD_HIGHLIGHT_QUICK_COLORS;
    use nyaterm_core::regex_engine::{RegexEnginePolicy, RegexScan};

    /// A rule in the given layer.
    fn scoped_rule(
        id: &str,
        scope: KeywordHighlightScope,
        patterns: &[&str],
        color: &str,
        background: Option<&str>,
    ) -> ResolvedKeywordHighlightRule {
        ResolvedKeywordHighlightRule {
            id: id.into(),
            name: id.into(),
            patterns: patterns
                .iter()
                .map(|pattern| (*pattern).to_string())
                .collect(),
            color: color.into(),
            background: background.map(Into::into),
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope,
        }
    }

    /// The matches of the highlighter on a line, with the background of the
    /// rule that produced them.
    fn layered_matches(
        line: &str,
        rules: &[ResolvedKeywordHighlightRule],
    ) -> Vec<(usize, usize, u32, Option<u32>)> {
        let highlighter =
            compile_terminal_keyword_highlighter(rules, TerminalKeywordHighlightConfig::default());
        keyword_matches_with_context(line, &highlighter, &SemanticContext::default())
            .into_iter()
            .map(|found| (found.start, found.end, found.color, found.background))
            .collect()
    }

    /// The golden case of the layer order: a session rule, a global rule and a
    /// built-in rule all cover the same line.
    ///
    /// The session rule wins on the bytes it covers, the global rule keeps the
    /// part in front of it and the built-in rule keeps the part behind both.
    #[test]
    fn layers_paint_every_byte_with_the_highest_layer_that_covers_it() {
        let rules = vec![
            scoped_rule(
                "session-rule",
                KeywordHighlightScope::Session,
                &["bar"],
                "#ff0000",
                None,
            ),
            scoped_rule(
                "global-rule",
                KeywordHighlightScope::Global,
                &["foo bar"],
                "#00ff00",
                None,
            ),
            // A built-in id reaches the semantic pipeline, which is the lowest
            // layer, so this rule plays the part of a system rule.
            scoped_rule(
                "builtin-string",
                KeywordHighlightScope::System,
                &["foo bar test"],
                "#0000ff",
                None,
            ),
        ];

        assert_eq!(
            layered_matches("foo bar test", &rules),
            vec![
                (0, 4, 0x00ff00, None),
                (4, 7, 0xff0000, None),
                (7, 12, 0x0000ff, None),
            ]
        );
    }

    /// A session rule cuts a longer global rule: the layer order decides, not
    /// the length of the match.
    #[test]
    fn a_session_rule_cuts_a_longer_global_rule() {
        let rules = vec![
            scoped_rule(
                "session-rule",
                KeywordHighlightScope::Session,
                &["bar"],
                "#ff0000",
                None,
            ),
            scoped_rule(
                "global-rule",
                KeywordHighlightScope::Global,
                &["foo bar"],
                "#00ff00",
                None,
            ),
        ];

        assert_eq!(
            layered_matches("foo bar", &rules),
            vec![(0, 4, 0x00ff00, None), (4, 7, 0xff0000, None)]
        );
    }

    /// A global rule cuts a built-in rule the same way.
    #[test]
    fn a_global_rule_cuts_a_builtin_rule() {
        let rules = vec![
            scoped_rule(
                "global-rule",
                KeywordHighlightScope::Global,
                &["foo"],
                "#00ff00",
                None,
            ),
            scoped_rule(
                "builtin-string",
                KeywordHighlightScope::System,
                &["foo bar"],
                "#0000ff",
                None,
            ),
        ];

        assert_eq!(
            layered_matches("foo bar", &rules),
            vec![(0, 3, 0x00ff00, None), (3, 7, 0x0000ff, None)]
        );
    }

    /// List order breaks ties between identical ranges in the same layer.
    #[test]
    fn identical_ranges_in_one_layer_keep_list_order() {
        let rules = vec![
            scoped_rule(
                "first",
                KeywordHighlightScope::Global,
                &["foo"],
                "#00ff00",
                None,
            ),
            scoped_rule(
                "second",
                KeywordHighlightScope::Global,
                &["foo"],
                "#0000ff",
                None,
            ),
        ];

        assert_eq!(layered_matches("foo", &rules), vec![(0, 3, 0x00ff00, None)]);
    }

    /// Every piece keeps the background of the rule it came from.
    #[test]
    fn a_cut_keeps_the_background_of_its_own_rule() {
        let rules = vec![
            scoped_rule(
                "session-rule",
                KeywordHighlightScope::Session,
                &["bar"],
                "#ff0000",
                Some("#101010"),
            ),
            scoped_rule(
                "global-rule",
                KeywordHighlightScope::Global,
                &["foo bar"],
                "#00ff00",
                Some("#202020"),
            ),
        ];

        assert_eq!(
            layered_matches("foo bar", &rules),
            vec![
                (0, 4, 0x00ff00, Some(0x202020)),
                (4, 7, 0xff0000, Some(0x101010)),
            ]
        );
    }

    /// The layer belongs into the cache key, otherwise a rule that changes its
    /// layer would keep painting the old rows.
    #[test]
    fn the_cache_key_covers_the_layer_of_a_rule() {
        let session = scoped_rule(
            "rule",
            KeywordHighlightScope::Session,
            &["foo"],
            "#00ff00",
            None,
        );
        let global = scoped_rule(
            "rule",
            KeywordHighlightScope::Global,
            &["foo"],
            "#00ff00",
            None,
        );

        assert_ne!(
            terminal_keyword_rules_key(std::slice::from_ref(&session)),
            terminal_keyword_rules_key(&[global])
        );
    }

    #[test]
    fn quick_highlight_pairs_use_dark_backgrounds_and_light_text() {
        for (dark, light, background) in KEYWORD_HIGHLIGHT_QUICK_COLORS {
            let background = parse_hex_rgb(background).expect("quick background");
            for text in [dark, light] {
                let text = parse_hex_rgb(text).expect("quick text color");
                assert!(
                    contrast_ratio(text, background) >= 5.5,
                    "{text:06x} on {background:06x} must stay highly legible"
                );
                assert_eq!(quick_highlight_background(text), Some(background));
            }
        }
    }

    #[test]
    fn explicit_rule_background_overrides_quick_highlight_background() {
        let compiled = compile_keyword_rules(
            &[ResolvedKeywordHighlightRule {
                id: "custom".into(),
                name: "Custom".into(),
                patterns: vec!["error".into()],
                color: "#fff0ee".into(),
                background: Some("#123456".into()),
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
                scope: KeywordHighlightScope::Global,
            }],
            RegexEnginePolicy::Auto,
        );
        let spans = keyword_highlight_spans_compiled("an error occurred", &compiled);
        let highlighted = spans
            .iter()
            .find(|span| span.keyword)
            .expect("keyword span");
        assert_eq!(highlighted.color, Some(0xfff0ee));
        assert_eq!(
            highlighted.bg,
            Some(0x123456),
            "explicit rule background wins over quick-highlight lookup"
        );

        let compiled_no_bg = compile_keyword_rules(
            &[ResolvedKeywordHighlightRule {
                id: "custom".into(),
                name: "Custom".into(),
                patterns: vec!["error".into()],
                color: "#fff0ee".into(),
                background: None,
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
                scope: KeywordHighlightScope::Global,
            }],
            RegexEnginePolicy::Auto,
        );
        let spans = keyword_highlight_spans_compiled("an error occurred", &compiled_no_bg);
        let highlighted = spans
            .iter()
            .find(|span| span.keyword)
            .expect("keyword span");
        assert_eq!(
            highlighted.bg, None,
            "a rule without a background stays transparent"
        );
    }

    fn set_snapshot_row(
        snapshot: &mut TerminalSnapshot,
        row: usize,
        text: impl Into<String>,
        signature: u64,
    ) {
        let text = text.into();
        let cells = test_render_cells(&text, snapshot.cols);
        let rows = Arc::make_mut(&mut snapshot.row_data);
        let row = Arc::make_mut(&mut rows[row]);
        row.text = text.clone();
        row.styled_spans = vec![nyaterm_terminal::StyledSpan {
            text,
            style: nyaterm_terminal::CellStyle::default(),
        }]
        .into_boxed_slice();
        row.cells = cells.into_boxed_slice();
        row.untrimmed_bytes = row
            .cells
            .iter()
            .filter(|c| c.width != 0)
            .map(|c| c.text.len().max(1))
            .sum();
        row.signature = signature;
        row.revision = signature;
    }

    fn set_snapshot_row_wrapped(
        snapshot: &mut TerminalSnapshot,
        row: usize,
        text: impl Into<String>,
        signature: u64,
        wrapped: bool,
    ) {
        set_snapshot_row(snapshot, row, text, signature);
        let rows = Arc::make_mut(&mut snapshot.row_data);
        Arc::make_mut(&mut rows[row]).wrapped = wrapped;
    }

    fn set_snapshot_row_hyperlink(
        snapshot: &mut TerminalSnapshot,
        row: usize,
        start_col: usize,
        end_col: usize,
        uri: &str,
    ) {
        let rows = Arc::make_mut(&mut snapshot.row_data);
        let row = Arc::make_mut(&mut rows[row]);
        row.hyperlinks = vec![nyaterm_terminal::HyperlinkSpan {
            start_col,
            end_col: end_col.saturating_sub(1),
            uri: uri.to_string(),
        }]
        .into_boxed_slice();
        for col in start_col..end_col.min(row.cells.len()) {
            row.cells[col].hyperlink = Some(Arc::from(uri));
        }
    }

    fn test_render_cells(text: &str, cols: usize) -> Vec<nyaterm_terminal::RenderCell> {
        let mut cells: Vec<nyaterm_terminal::RenderCell> = Vec::new();
        for ch in text.chars() {
            if terminal_is_zero_width_mark(ch)
                && let Some(previous) = cells.last_mut()
            {
                let mut text = previous.text.to_string();
                text.push(ch);
                previous.text = text.into();
                continue;
            }
            let width = terminal_char_cell_width(ch);
            cells.push(nyaterm_terminal::RenderCell {
                text: ch.to_string().into(),
                style: nyaterm_terminal::CellStyle::default(),
                width: width as u8,
                hyperlink: None,
            });
            for _ in 1..width {
                cells.push(nyaterm_terminal::RenderCell {
                    text: nyaterm_terminal::CellText::EMPTY,
                    style: nyaterm_terminal::CellStyle::default(),
                    width: 0,
                    hyperlink: None,
                });
            }
        }
        while cells.len() < cols {
            cells.push(nyaterm_terminal::RenderCell {
                text: nyaterm_terminal::CellText::EMPTY,
                style: nyaterm_terminal::CellStyle::default(),
                width: 1,
                hyperlink: None,
            });
        }
        cells.truncate(cols);
        cells
    }

    fn shifted_display_offset(snapshot: &TerminalSnapshot, amount: usize) -> TerminalSnapshot {
        let mut shifted = snapshot.clone();
        shifted.display_offset = shifted.display_offset.saturating_add(amount);
        shifted
    }

    /// The matches without their background, for the assertions that only
    /// care about the range and the colour.
    fn match_colors(matches: Vec<(usize, usize, u32, Option<u32>)>) -> Vec<(usize, usize, u32)> {
        matches
            .into_iter()
            .map(|(start, end, color, _)| (start, end, color))
            .collect()
    }

    fn keyword_matches_reference(
        line: &str,
        compiled: &[CompiledKeywordRule],
    ) -> Vec<(usize, usize, u32)> {
        let mut matches = Vec::new();
        let mut cursor = 0;
        while cursor < line.len() {
            let mut best: Option<(usize, usize, u32)> = None;
            for rule in compiled {
                if let RegexScan::Match(found) = rule.pattern.scan_from(line, cursor) {
                    let start = found.start;
                    let end = found.end;
                    if end <= start {
                        continue;
                    }
                    let replace = best
                        .map(|(best_start, best_end, _)| {
                            start < best_start || (start == best_start && end > best_end)
                        })
                        .unwrap_or(true);
                    if replace {
                        best = Some((start, end, rule.color));
                    }
                }
            }

            let Some((start, end, color)) = best else {
                break;
            };
            matches.push((start, end, color));
            cursor = end;
        }
        matches
    }

    fn compiled_rules(patterns: &[(&str, u32)]) -> Vec<CompiledKeywordRule> {
        patterns
            .iter()
            .enumerate()
            .map(|(priority, (pattern, color))| CompiledKeywordRule {
                priority,
                ..CompiledKeywordRule::linear(pattern, *color)
            })
            .collect()
    }

    #[test]
    fn keyword_highlights_keep_earliest_longest_and_rule_priority() {
        let compiled = compiled_rules(&[("ERR", 1), ("ERROR", 2), ("ERROR", 3)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("x ERROR ERR", &compiled)),
            vec![(2, 7, 2), (8, 11, 1)]
        );

        let spans = keyword_highlight_spans_compiled("x ERROR ERR", &compiled);

        assert_eq!(
            spans
                .iter()
                .map(|span| span.text.as_str())
                .collect::<Vec<_>>(),
            vec!["x ", "ERROR", " ", "ERR"]
        );
        assert_eq!(spans[1].color, Some(2));
        assert_eq!(spans[3].color, Some(1));
    }

    /// A rule whose pattern uses a look behind only matches the part behind
    /// the look behind, which the linear engine cannot express at all.
    #[test]
    fn a_rule_with_a_look_behind_highlights_only_the_matched_part() {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "after-error".to_string(),
            name: "After error".to_string(),
            patterns: vec!["(?<=ERROR )\\w+".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: true,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            TerminalKeywordHighlightConfig {
                engine_policy: RegexEnginePolicy::Auto,
                ..Default::default()
            },
        );

        assert_eq!(
            keyword_matches_highlighter("an ERROR here", &highlighter),
            vec![(9, 13, 0xff2244)],
            "only the word behind the look behind is highlighted"
        );
    }

    /// The linear only policy keeps the pattern out of the layer, so the
    /// rule stops highlighting instead of matching with another engine.
    #[test]
    fn the_linear_only_policy_drops_a_rule_that_needs_the_enhanced_engine() {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "after-error".to_string(),
            name: "After error".to_string(),
            patterns: vec!["(?<=ERROR )\\w+".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: true,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            TerminalKeywordHighlightConfig {
                engine_policy: RegexEnginePolicy::LinearOnly,
                ..Default::default()
            },
        );

        assert!(
            keyword_matches_highlighter("an ERROR here", &highlighter).is_empty(),
            "the pattern does not compile on the linear engine"
        );
    }

    #[test]
    fn keyword_matches_return_contiguous_matches_for_one_rule() {
        let compiled = compiled_rules(&[("ERROR", 0xff2244)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("ERROR ERROR ERROR", &compiled)),
            vec![(0, 5, 0xff2244), (6, 11, 0xff2244), (12, 17, 0xff2244)]
        );
    }

    #[test]
    fn keyword_matches_choose_longest_match_at_same_start() {
        let compiled = compiled_rules(&[("ERR", 1), ("ERROR", 2)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("ERROR", &compiled)),
            vec![(0, 5, 2)]
        );
    }

    #[test]
    fn keyword_matches_keep_first_rule_for_identical_range() {
        let compiled = compiled_rules(&[("ERROR", 1), ("ERROR", 2)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("ERROR", &compiled)),
            vec![(0, 5, 1)]
        );
    }

    /// A rule with the given matching options, ready for the paint path.
    fn rule_with_options(
        patterns: &[&str],
        case_sensitive: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> ResolvedKeywordHighlightRule {
        ResolvedKeywordHighlightRule {
            id: "r".into(),
            name: "r".into(),
            patterns: patterns.iter().map(|pattern| pattern.to_string()).collect(),
            color: "#ffffff".into(),
            background: None,
            enabled: true,
            case_sensitive,
            whole_word,
            use_regex,
            scope: KeywordHighlightScope::Global,
        }
    }

    /// The matches of a single rule on `line`.
    fn matches_of(rule: &ResolvedKeywordHighlightRule, line: &str) -> Vec<(usize, usize, u32)> {
        let highlighter = compile_terminal_keyword_highlighter(
            std::slice::from_ref(rule),
            TerminalKeywordHighlightConfig::default(),
        );
        keyword_matches_highlighter(line, &highlighter)
    }

    #[test]
    fn case_sensitive_option_narrows_the_match() {
        let insensitive = rule_with_options(&["ERROR"], false, false, true);
        assert_eq!(
            matches_of(&insensitive, "error"),
            vec![(0, 5, 0xffffff)],
            "the default match ignores the case"
        );

        let sensitive = rule_with_options(&["ERROR"], true, false, true);
        assert!(
            matches_of(&sensitive, "error").is_empty(),
            "a case sensitive rule ignores the other case"
        );
        assert_eq!(
            matches_of(&sensitive, "ERROR"),
            vec![(0, 5, 0xffffff)],
            "a case sensitive rule still matches its own case"
        );
    }

    #[test]
    fn case_folding_is_unicode_consistent_across_literal_and_regex_paths() {
        for (pattern, text) in [("Ä", "ä"), ("Σ", "ς"), ("K", "K"), ("S", "ſ")] {
            for use_regex in [false, true] {
                for whole_word in [false, true] {
                    let rule = rule_with_options(&[pattern], false, whole_word, use_regex);
                    assert_eq!(
                        matches_of(&rule, text),
                        vec![(0, text.len(), 0xffffff)],
                        "{pattern} / {text}"
                    );
                    let sensitive = rule_with_options(&[pattern], true, whole_word, use_regex);
                    assert!(matches_of(&sensitive, text).is_empty());
                }
            }
        }
        let mixed = rule_with_options(&["Ä", r"unrelated\d+", "ERROR"], false, false, true);
        assert_eq!(matches_of(&mixed, "ä"), vec![(0, 2, 0xffffff)]);
    }

    #[test]
    fn unicode_fallback_is_lazy_and_retains_literal_rule_priority() {
        let mut first = rule_with_options(&["S"], false, false, true);
        first.color = "#123456".into();
        let second = rule_with_options(&["(?i)ſ"], false, false, true);
        let highlighter =
            compile_terminal_keyword_highlighter(&[first, second], Default::default());
        assert_eq!(
            keyword_matches_highlighter("s", &highlighter),
            vec![(0, 1, 0x123456)]
        );
        assert!(highlighter.global.unicode_literal_rules.get().is_none());
        assert_eq!(
            keyword_matches_highlighter("中文s", &highlighter),
            vec![(6, 7, 0x123456)]
        );
        assert!(highlighter.global.unicode_literal_rules.get().is_none());
        assert_eq!(
            keyword_matches_highlighter("ſ", &highlighter),
            vec![(0, 2, 0x123456)]
        );
        assert_eq!(
            highlighter
                .global
                .unicode_literal_rules
                .get()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn unicode_fallback_keeps_session_priority_over_a_longer_global_match() {
        let session = ResolvedKeywordHighlightRule {
            id: "session".into(),
            scope: nyaterm_core::KeywordHighlightScope::Session,
            color: "#ff0000".into(),
            ..rule_with_options(&["K"], false, false, false)
        };
        let global = ResolvedKeywordHighlightRule {
            id: "global".into(),
            color: "#0000ff".into(),
            ..rule_with_options(&["preKpost"], false, false, false)
        };
        let highlighter =
            compile_terminal_keyword_highlighter(&[global, session], Default::default());
        assert_eq!(
            keyword_matches_highlighter("preKpost", &highlighter),
            vec![(0, 3, 0x0000ff), (3, 6, 0xff0000), (6, 10, 0x0000ff)]
        );
        assert!(highlighter.session.unicode_literal_rules.get().is_some());
    }

    #[test]
    fn enhanced_limit_keeps_other_rules_and_later_lines() {
        let rule = rule_with_options(&[r"(?:(?=a)a|aa)+$", "b"], true, false, true);
        let highlighter = compile_terminal_keyword_highlighter(&[rule], Default::default());
        let mut snapshot = TerminalScreen::new(65, 2).snapshot();
        set_snapshot_row(&mut snapshot, 0, format!("{}b", "a".repeat(64)), 1);
        set_snapshot_row(&mut snapshot, 1, "a".repeat(65), 2);
        let (result, stats) =
            super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                &snapshot,
                &highlighter,
                None,
                std::slice::from_ref(&(0..2)),
                || false,
            )
            .unwrap();
        assert_eq!(stats.regex_limits_hit, 1);
        assert_eq!(result.range_count(), 2);
    }

    #[test]
    fn cancellation_during_zero_width_scans_discards_the_whole_snapshot() {
        let rule = rule_with_options(&[r"(?=a)"], true, false, true);
        let highlighter = compile_terminal_keyword_highlighter(&[rule], Default::default());
        let mut snapshot = TerminalScreen::new(20, 2).snapshot();
        set_snapshot_row(&mut snapshot, 0, "a".repeat(20), 1);
        let mut checks = 0;
        let result = super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
            &snapshot,
            &highlighter,
            None,
            std::slice::from_ref(&(0..1)),
            || {
                checks += 1;
                checks == 4
            },
        );
        assert!(result.is_none());
        assert_eq!(checks, 4);
    }

    #[test]
    fn sliced_precompute_resumes_without_rescanning_completed_rows() {
        let rule = rule_with_options(&[r"a(?=b)"], true, false, true);
        let highlighter = compile_terminal_keyword_highlighter(&[rule], Default::default());
        let mut snapshot = TerminalScreen::new(20, 2).snapshot();
        set_snapshot_row(&mut snapshot, 0, "ab", 1);
        set_snapshot_row(&mut snapshot, 1, "abab", 2);
        let range = 0..2;
        let mut job = std::pin::pin!(super::precompute_keyword_rows(
            &snapshot,
            &highlighter,
            None,
            std::slice::from_ref(&range),
            || false,
            Some(std::time::Duration::ZERO)
        ));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(job.as_mut().poll(&mut cx).is_pending());
        let std::task::Poll::Ready(Some((result, stats))) = job.as_mut().poll(&mut cx) else {
            panic!("second slice should finish the remaining row");
        };
        assert_eq!(result.range_count(), 3);
        assert_eq!(stats.known_rows, 2);
    }

    #[test]
    fn pattern_lines_choose_longest_match_independently_of_line_order() {
        for (patterns, text, use_regex) in [
            ([r"10\.0\.0\.1", r"10\.0\.0\.10"], "10.0.0.10", true),
            (["10.0.0.1", "10.0.0.10"], "10.0.0.10", false),
            ([r"a{2}", r"a{4}"], "aaaa", true),
            (["ä", "äö"], "äö", true),
            (["aa", r"a{4}"], "aaaa", true),
        ] {
            for ordered in [patterns, [patterns[1], patterns[0]]] {
                let rule = rule_with_options(&ordered, false, false, use_regex);
                assert_eq!(
                    matches_of(&rule, text),
                    vec![(0, text.len(), 0xffffff)],
                    "{ordered:?}"
                );
            }
        }
        // Do not change alternation or lazy quantifiers authored on one line.
        let rule = rule_with_options(&["aa|aaaa"], false, false, true);
        let highlighter = compile_terminal_keyword_highlighter(&[rule], Default::default());
        assert_eq!(
            super::keyword_layer_matches(
                "aaaa",
                &highlighter.global,
                &mut super::KeywordScan::new(&mut || false)
            )
            .unwrap(),
            vec![(0, 2, 0xffffff, None), (2, 4, 0xffffff, None)]
        );
    }

    #[test]
    fn escaped_selections_use_the_automaton_without_changing_regex_escapes() {
        for text in [
            "10.0.0.10",
            "[ERROR]",
            r"C:\work\file",
            "a+b",
            "#&~-",
            "a b",
        ] {
            let escaped = regex::escape(text);
            let rule = rule_with_options(&[&escaped], false, false, true);
            let highlighter = compile_terminal_keyword_highlighter(&[rule], Default::default());
            assert!(highlighter.global.regex_rules.is_empty(), "{text}");
            assert_eq!(
                keyword_matches_highlighter(text, &highlighter),
                vec![(0, text.len(), 0xffffff)]
            );
        }
        for (pattern, text) in [
            (r"\d+", "123"),
            (r"\bERROR\b", "ERROR"),
            (r"\x41", "A"),
            ("(?-i)ERROR", "ERROR"),
        ] {
            let rule = rule_with_options(&[pattern], false, false, true);
            assert_eq!(matches_of(&rule, text), vec![(0, text.len(), 0xffffff)]);
        }
    }

    #[test]
    fn metadata_changes_preserve_paint_identity_but_visual_changes_do_not() {
        use super::terminal_keyword_rules_equal_for_paint;
        let base = rule_with_options(&["ERROR"], false, false, true);
        let mut renamed = base.clone();
        renamed.name = "renamed".into();
        assert!(terminal_keyword_rules_equal_for_paint(
            std::slice::from_ref(&base),
            std::slice::from_ref(&renamed)
        ));
        assert_eq!(
            terminal_keyword_rules_key(std::slice::from_ref(&base)),
            terminal_keyword_rules_key(&[renamed])
        );
        let variants = [
            ResolvedKeywordHighlightRule {
                id: "builtin-error".into(),
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                patterns: vec!["WARN".into()],
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                color: "#123456".into(),
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                background: Some("#123456".into()),
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                enabled: false,
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                case_sensitive: true,
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                whole_word: true,
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                use_regex: false,
                ..base.clone()
            },
            ResolvedKeywordHighlightRule {
                scope: nyaterm_core::KeywordHighlightScope::Session,
                ..base.clone()
            },
        ];
        for variant in variants {
            assert!(!terminal_keyword_rules_equal_for_paint(
                std::slice::from_ref(&base),
                std::slice::from_ref(&variant)
            ));
            assert_ne!(
                terminal_keyword_rules_key(std::slice::from_ref(&base)),
                terminal_keyword_rules_key(&[variant])
            );
        }
    }

    #[test]
    fn whole_word_option_requires_word_boundaries() {
        let partial = rule_with_options(&["err"], false, false, true);
        assert_eq!(
            matches_of(&partial, "an error"),
            vec![(3, 6, 0xffffff)],
            "without the option the pattern matches inside a word"
        );

        let whole = rule_with_options(&["err"], false, true, true);
        assert!(
            matches_of(&whole, "an error").is_empty(),
            "a whole word rule does not match inside a word"
        );
        assert_eq!(
            matches_of(&whole, "err!"),
            vec![(0, 3, 0xffffff)],
            "a whole word rule matches at a word boundary"
        );
    }

    #[test]
    fn literal_option_treats_metacharacters_as_text() {
        let regex_rule = rule_with_options(&["a.c"], false, false, true);
        assert_eq!(
            matches_of(&regex_rule, "abc"),
            vec![(0, 3, 0xffffff)],
            "a regular expression treats the dot as a wildcard"
        );

        let literal = rule_with_options(&["a.c"], false, false, false);
        assert!(
            matches_of(&literal, "abc").is_empty(),
            "a literal pattern does not treat the dot as a wildcard"
        );
        assert_eq!(
            matches_of(&literal, "a.c"),
            vec![(0, 3, 0xffffff)],
            "a literal pattern matches its own text"
        );
    }

    #[test]
    fn the_options_combine() {
        let rule = rule_with_options(&["err"], true, true, false);
        assert!(
            matches_of(&rule, "ERR").is_empty(),
            "a case sensitive whole word literal ignores the other case"
        );
        assert_eq!(
            matches_of(&rule, "err"),
            vec![(0, 3, 0xffffff)],
            "a case sensitive whole word literal matches its own case"
        );
    }

    #[test]
    fn the_options_change_the_cache_key() {
        let base = rule_with_options(&["ERROR"], false, false, true);
        let sensitive = rule_with_options(&["ERROR"], true, false, true);
        let whole = rule_with_options(&["ERROR"], false, true, true);
        let literal = rule_with_options(&["ERROR"], false, false, false);
        let keys = [
            terminal_keyword_rules_key(&[base]),
            terminal_keyword_rules_key(&[sensitive]),
            terminal_keyword_rules_key(&[whole]),
            terminal_keyword_rules_key(&[literal]),
        ];
        for (index, key) in keys.iter().enumerate() {
            for other in keys.iter().skip(index + 1) {
                assert_ne!(key, other, "the matching options must change the cache key");
            }
        }
    }

    #[test]
    fn keyword_matches_refresh_overlapped_candidate_after_cursor_moves() {
        let compiled = compiled_rules(&[("XXa12", 1), ("a.*?b", 2)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("XXa12a3b", &compiled)),
            vec![(0, 5, 1), (5, 8, 2)]
        );
    }

    #[test]
    fn keyword_matches_preserve_unicode_byte_boundaries() {
        let line = "前ERROR后";
        let compiled = compiled_rules(&[("ERROR", 0xff2244)]);
        let matches = match_colors(keyword_matches_compiled(line, &compiled));

        assert_eq!(matches, vec![(3, 8, 0xff2244)]);
        for (start, end, _) in matches {
            assert_eq!(&line[start..end], "ERROR");
        }
    }

    #[test]
    fn keyword_matches_skip_zero_length_rules_without_losing_later_matches() {
        let compiled = compiled_rules(&[("^", 1), (r"\b", 2), ("a*", 3), ("ERROR", 4)]);

        assert_eq!(
            match_colors(keyword_matches_compiled("b ERROR", &compiled)),
            vec![(2, 7, 4)]
        );
    }

    #[test]
    fn keyword_highlight_spans_follow_compiled_matches() {
        let line = "pre ERROR mid WARN end";
        let compiled = compiled_rules(&[("ERROR", 0xff2244), ("WARN", 0xffcc00)]);
        let matches = match_colors(keyword_matches_compiled(line, &compiled));
        let spans = keyword_highlight_spans_compiled(line, &compiled);

        assert_eq!(matches, vec![(4, 9, 0xff2244), (14, 18, 0xffcc00)]);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.text.as_str(), span.color, span.keyword))
                .collect::<Vec<_>>(),
            vec![
                ("pre ", None, false),
                ("ERROR", Some(0xff2244), true),
                (" mid ", None, false),
                ("WARN", Some(0xffcc00), true),
                (" end", None, false),
            ]
        );
    }

    #[test]
    fn keyword_matches_match_reference_for_non_empty_regexes() {
        let cases = vec![
            ("plain text", vec![("ERROR", 1)]),
            ("ERROR ERROR", vec![("ERROR", 1)]),
            ("abc ERROR xyz WARN", vec![("WARN", 1), ("ERROR", 2)]),
            ("ERROR", vec![("ERR", 1), ("ERROR", 2)]),
            ("ERROR", vec![("ERROR", 1), ("ERROR", 2)]),
            ("abcdef", vec![("abcde", 1), ("cdef", 2), ("def", 3)]),
            ("界ERROR后 WARN", vec![("ERROR", 1), ("WARN", 2)]),
        ];

        for (line, patterns) in cases {
            let compiled = patterns
                .into_iter()
                .enumerate()
                .map(|(priority, (pattern, color))| CompiledKeywordRule {
                    priority,
                    ..CompiledKeywordRule::linear(pattern, color)
                })
                .collect::<Vec<_>>();

            assert_eq!(
                match_colors(keyword_matches_compiled(line, &compiled)),
                keyword_matches_reference(line, &compiled),
                "line: {line}"
            );
        }
    }

    #[test]
    fn regex_hits_keep_future_literals_and_refresh_overlapped_literals() {
        let rules = [
            scoped_rule(
                "literal",
                KeywordHighlightScope::Global,
                &["abc", "bc"],
                "#111111",
                None,
            ),
            scoped_rule(
                "regex",
                KeywordHighlightScope::Global,
                &["[0-9]a?"],
                "#222222",
                None,
            ),
        ];
        let highlighter = compile_terminal_keyword_highlighter(&rules, Default::default());
        assert_eq!(
            keyword_matches_highlighter("123abc abc4", &highlighter),
            vec![
                (0, 4, 0x222222),
                (4, 6, 0x111111),
                (7, 10, 0x111111),
                (10, 11, 0x222222)
            ]
        );
    }

    #[test]
    fn keyword_highlighter_literal_automaton_preserves_priority_and_longest_match() {
        let rules = vec![
            ResolvedKeywordHighlightRule {
                id: "short".to_string(),
                name: "Short".to_string(),
                patterns: vec!["ERR".to_string()],
                color: "#111111".to_string(),
                background: None,
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
                scope: KeywordHighlightScope::Global,
            },
            ResolvedKeywordHighlightRule {
                id: "long".to_string(),
                name: "Long".to_string(),
                patterns: vec!["ERROR".to_string()],
                color: "#222222".to_string(),
                background: None,
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
                scope: KeywordHighlightScope::Global,
            },
            ResolvedKeywordHighlightRule {
                id: "regex".to_string(),
                name: "Regex".to_string(),
                patterns: vec![r"WARN\d+".to_string()],
                color: "#333333".to_string(),
                background: None,
                enabled: true,
                case_sensitive: false,
                whole_word: false,
                use_regex: true,
                scope: KeywordHighlightScope::Global,
            },
        ];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );

        assert_eq!(
            keyword_matches_highlighter("error WARN42 ERR", &highlighter),
            vec![(0, 5, 0x222222), (6, 12, 0x333333), (13, 16, 0x111111)]
        );
    }

    #[test]
    fn compile_keyword_rules_skips_invalid_patterns_without_dropping_rule() {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "mixed".to_string(),
            name: "Mixed".to_string(),
            patterns: vec!["ERROR".to_string(), "(".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let compiled = compile_keyword_rules(&rules, RegexEnginePolicy::Auto);

        assert_eq!(compiled.len(), 1);
        assert_eq!(
            match_colors(keyword_matches_compiled("prefix ERROR suffix", &compiled)),
            vec![(7, 12, 0xff2244)]
        );
    }

    #[test]
    #[ignore]
    fn keyword_highlight_benchmark() {
        let rules = nyaterm_core::get_builtin_keyword_rules(true);
        let compiled = compile_keyword_rules(&rules, RegexEnginePolicy::Auto);
        let cases = [
            (
                "no-match",
                benchmark_lines("plain alphabet segment with calm filler ", 200, 200),
            ),
            (
                "sparse",
                benchmark_lines("prefix INFO user=42 ok=true trailing text ", 200, 200),
            ),
            (
                "dense",
                benchmark_lines(
                    "2026-08-01 22:30:01 ERROR user=123 status=500 retry=3 duration=15ms a+b=c ",
                    200,
                    200,
                ),
            ),
            (
                "unicode",
                benchmark_lines(
                    "错误 ERROR 用户=张三 状态=500 界面=a\u{301} 🚀 duration=15ms ",
                    200,
                    200,
                ),
            ),
            (
                "dense-short-token",
                benchmark_lines("E W I 1 2 3 + - = / E W I 4 5 6 ", 200, 200),
            ),
        ];
        let iterations = 10usize;
        println!(
            "case,rows,rules,ranges,iterations,old_match_us,new_match_us,new_span_us,span_count,text_run_count"
        );
        for (case, lines) in cases {
            let mut warmup = 0usize;
            for line in &lines {
                warmup = warmup.saturating_add(keyword_matches_compiled(line, &compiled).len());
            }
            std::hint::black_box(warmup);

            let old_started = std::time::Instant::now();
            let mut old_ranges = 0usize;
            for _ in 0..iterations {
                for line in &lines {
                    old_ranges =
                        old_ranges.saturating_add(keyword_matches_reference(line, &compiled).len());
                }
            }
            let old_duration = old_started.elapsed();

            let new_started = std::time::Instant::now();
            let mut new_ranges = 0usize;
            for _ in 0..iterations {
                for line in &lines {
                    new_ranges =
                        new_ranges.saturating_add(keyword_matches_compiled(line, &compiled).len());
                }
            }
            let new_duration = new_started.elapsed();

            let span_started = std::time::Instant::now();
            let mut span_count = 0usize;
            for _ in 0..iterations {
                for line in &lines {
                    span_count = span_count
                        .saturating_add(keyword_highlight_spans_compiled(line, &compiled).len());
                }
            }
            let span_duration = span_started.elapsed();

            let divisor = iterations.max(1) as u128;
            println!(
                "{case},{},{},{},{iterations},{},{},{},{},{}",
                lines.len(),
                compiled.len(),
                new_ranges / iterations.max(1),
                old_duration.as_micros() / divisor,
                new_duration.as_micros() / divisor,
                span_duration.as_micros() / divisor,
                span_count / iterations.max(1),
                span_count / iterations.max(1),
            );
            std::hint::black_box(old_ranges);
        }
    }

    fn benchmark_lines(seed: &str, rows: usize, cols: usize) -> Vec<String> {
        (0..rows)
            .map(|idx| {
                let mut line = format!("{idx:04} {seed}");
                while line.len() < cols {
                    line.push_str(seed);
                }
                while line.len() > cols {
                    line.pop();
                }
                line
            })
            .collect()
    }

    #[test]
    fn precomputed_keyword_snapshot_checks_row_revisions() {
        let mut snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut snapshot, 0, "prefix ERROR suffix", 41);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let highlights =
            precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);

        assert!(
            highlights
                .lookup(0, &snapshot)
                .and_then(|row| row.ranges())
                .is_some()
        );
        let mut changed_revision = snapshot.clone();
        {
            let rows = Arc::make_mut(&mut changed_revision.row_data);
            Arc::make_mut(&mut rows[0]).revision = 42;
        }
        assert!(highlights.lookup(0, &changed_revision).is_none());
        assert!(matches!(
            highlights.lookup(0, &snapshot),
            Some(TerminalKeywordHighlightLookup::Current(_))
        ));
        assert!(
            highlights
                .stale_lookup(0, &snapshot)
                .and_then(|row| row.ranges())
                .is_some()
        );
        assert!(matches!(
            highlights.stale_lookup(0, &changed_revision),
            Some(TerminalKeywordHighlightLookup::Stale(_))
        ));
        assert!(highlights.stale_lookup(usize::MAX, &snapshot).is_none());
        assert!(
            highlights
                .stale_lookup(0, &shifted_display_offset(&snapshot, 1))
                .is_none()
        );
        let (matches, scans) =
            super::count_keyword_group_scans(|| highlights.matches_snapshot(&snapshot, palette));
        assert!(matches);
        assert_eq!(scans, 0);
        assert!(!highlights.matches_snapshot(&changed_revision, palette));
        let mut shifted_snapshot = snapshot.clone();
        shifted_snapshot.display_offset = shifted_snapshot.display_offset.saturating_add(1);
        assert!(!highlights.matches_snapshot(&shifted_snapshot, palette));
        assert!(highlights.matches_snapshot(&snapshot, nyaterm_ui::theme_palette("github-light"),));
        assert!(
            highlights
                .records
                .range(1..)
                .all(|(_, record)| record.ranges.is_none())
        );
    }

    #[test]
    fn stale_keyword_prefix_stays_highlighted_during_continuous_shell_echo() {
        let mut screen = TerminalScreen::new(40, 3);
        screen.advance(b"# ps -ef");
        let original = screen.snapshot();
        let highlights = command_highlights(&original);
        let original_ranges = highlights.lookup(0, &original).unwrap().ranges().unwrap();

        for echo in [" e", "f", "e", "\x08 \x08"] {
            screen.advance(echo.as_bytes());
            let snapshot = screen.snapshot();
            assert!(highlights.lookup(0, &snapshot).is_none());
            let lookup = highlights.stale_lookup(0, &snapshot).unwrap();
            assert!(lookup.is_stale());
            assert_eq!(lookup.ranges().unwrap(), original_ranges);
            // A provisional result must never satisfy the scheduler's freshness check.
            assert!(!highlights.matches_snapshot_rows(
                &snapshot,
                nyaterm_ui::theme_palette("github-dark"),
                0..1,
            ));
        }
    }

    fn command_highlights(snapshot: &TerminalSnapshot) -> TerminalKeywordHighlightSnapshot {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "options".into(),
            name: "Options".into(),
            patterns: vec!["-[a-z]+".into()],
            color: "#ff2244".into(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        precompute_terminal_keyword_highlights(
            snapshot,
            &compile_terminal_keyword_highlighter(
                &rules,
                crate::keywords::TerminalKeywordHighlightConfig {
                    line_roles: true,
                    ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                    ..Default::default()
                },
            ),
            nyaterm_ui::theme_palette("github-dark"),
            None,
        )
    }

    #[test]
    fn stale_keyword_prefix_rejects_edits_before_or_inside_the_match() {
        let mut original = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut original, 0, "# ps -ef tail", 41);
        let highlights = command_highlights(&original);
        for text in [
            "# ps x-ef tail",
            "# ps-ef tail",
            "# ps -ex tail",
            "# ps -e tail",
        ] {
            let mut changed = original.clone();
            set_snapshot_row(&mut changed, 0, text, 42);
            assert!(highlights.stale_lookup(0, &changed).is_none(), "{text}");
        }
    }

    #[test]
    fn stale_keyword_prefix_retains_only_complete_unchanged_matches() {
        let mut original = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut original, 0, "# ps -ef tail -aux", 41);
        let highlights = command_highlights(&original);
        let ranges = highlights.lookup(0, &original).unwrap().ranges().unwrap();
        assert_eq!(ranges.len(), 2);
        let mut changed = original.clone();
        set_snapshot_row(&mut changed, 0, "# ps -ef tail -ax", 42);
        assert_eq!(
            highlights
                .stale_lookup(0, &changed)
                .unwrap()
                .ranges()
                .unwrap(),
            &ranges[..1],
        );
    }

    #[test]
    fn stale_keyword_prefix_rejects_viewport_resize_scroll_and_line_replacement() {
        let mut original = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut original, 0, "# ps -ef", 41);
        let highlights = command_highlights(&original);
        let mut changed = original.clone();
        set_snapshot_row(&mut changed, 0, "# ps -ef e", 42);

        let mut resized = changed.clone();
        resized.cols += 1;
        assert!(highlights.stale_lookup(0, &resized).is_none());
        let mut scrolled = changed.clone();
        scrolled.scrollback_len += 1;
        assert!(highlights.stale_lookup(0, &scrolled).is_none());
        assert!(
            highlights
                .stale_lookup(0, &shifted_display_offset(&changed, 1))
                .is_none()
        );
        let mut fewer_rows = changed.clone();
        fewer_rows.row_data = fewer_rows.rows()[..1].to_vec().into();
        assert!(highlights.stale_lookup(0, &fewer_rows).is_none());
        let rows = Arc::make_mut(&mut changed.row_data);
        assert!(rows[0].line_id.is_some());
        Arc::make_mut(&mut rows[0]).line_id = None;
        assert!(highlights.stale_lookup(0, &changed).is_none());

        let rows = Arc::make_mut(&mut original.row_data);
        Arc::make_mut(&mut rows[0]).line_id = None;
        let without_line_id = command_highlights(&original);
        assert!(without_line_id.stale_lookup(0, &changed).is_none());
    }

    #[test]
    fn stale_keyword_prefix_rejects_new_and_existing_soft_wraps() {
        for cols in [6, 9] {
            let mut screen = TerminalScreen::new(cols, 4);
            screen.advance(b"# ps -ef");
            let original = screen.snapshot();
            let highlights = command_highlights(&original);
            screen.advance(b" e");
            let changed = screen.snapshot();
            assert!(changed.row(1).unwrap().wrapped);
            for row in 0..2 {
                assert!(
                    highlights.stale_lookup(row, &changed).is_none(),
                    "{cols}, {row}"
                );
            }
        }
    }

    #[test]
    fn stale_keyword_prefix_checks_wide_and_combining_cell_geometry() {
        for text in ["\u{754c} -ef", "e\u{301} -ef"] {
            let mut original = TerminalScreen::default().snapshot();
            set_snapshot_row(&mut original, 0, text, 41);
            let highlights = command_highlights(&original);
            let mut changed = original.clone();
            set_snapshot_row(&mut changed, 0, format!("{text} e"), 42);
            assert!(highlights.stale_lookup(0, &changed).is_some());
            let rows = Arc::make_mut(&mut changed.row_data);
            let width = rows[0].cells[0].width;
            Arc::make_mut(&mut rows[0]).cells[0].width = if width == 1 { 2 } else { 1 };
            assert!(highlights.stale_lookup(0, &changed).is_none());
            set_snapshot_row(&mut changed, 0, format!("{text} e"), 42);
            let rows = Arc::make_mut(&mut changed.row_data);
            Arc::make_mut(&mut rows[0]).cells[0].text = "e".into();
            assert!(highlights.stale_lookup(0, &changed).is_none());
        }
    }

    #[test]
    fn stale_keyword_prefix_does_not_treat_an_empty_old_result_as_current() {
        let mut original = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut original, 0, "# ps", 41);
        let highlights = command_highlights(&original);
        let mut changed = original.clone();
        set_snapshot_row(&mut changed, 0, "# ps -ef", 42);
        assert!(highlights.stale_lookup(0, &changed).is_none());
        assert!(
            command_highlights(&changed)
                .lookup(0, &changed)
                .unwrap()
                .ranges()
                .is_some()
        );
    }

    #[test]
    fn partial_keyword_windows_inside_long_wrapped_lines_match_full_scan() {
        for count in [MAX_KEYWORD_WRAPPED_GROUP_ROWS, 610] {
            let mut screen = TerminalScreen::new(4, count as u16);
            screen.advance("a".repeat(count * 4).as_bytes());
            let snapshot = screen.snapshot();
            let full = terminal_keyword_row_reuse_keys(&snapshot);
            // Check progress before calling the batch loop, which would stall at row 256.
            for row in 0..count {
                let group = terminal_keyword_wrapped_group_bounds(&snapshot, row);
                assert!((group.start..group.end).contains(&row), "row {row}");
                assert_eq!(group.oversized, count > MAX_KEYWORD_WRAPPED_GROUP_ROWS);
            }
            for (start, len) in [(256, 67), (268, 77), (339, 67), (511, 67), (512, 77)] {
                let range = start..(start + len).min(count);
                assert_eq!(
                    terminal_keyword_row_reuse_keys_for_rows(&snapshot, range.clone()),
                    full[range]
                );
            }
        }
    }

    #[test]
    fn wrapped_keyword_byte_budget_counts_each_row_once_in_either_direction() {
        let mut screen = TerminalScreen::new(4, 4);
        screen.advance(b"abcdefghijklmnop");
        let mut snapshot = screen.snapshot();
        for extra in [0, 1] {
            let rows = Arc::make_mut(&mut snapshot.row_data);
            let first = Arc::make_mut(&mut rows[0]);
            first.cells[0].text = "a"
                .repeat(MAX_KEYWORD_WRAPPED_GROUP_BYTES - 15 + extra)
                .into();
            first.untrimmed_bytes = first.cells[0].text.len() + 3;
            let full = terminal_keyword_row_reuse_keys(&snapshot);
            for row in 0..4 {
                let group = terminal_keyword_wrapped_group_bounds(&snapshot, row);
                assert!((group.start..group.end).contains(&row));
                assert_eq!(group.oversized, extra == 1);
                assert_eq!(
                    terminal_keyword_row_reuse_keys_for_rows(&snapshot, row..4),
                    full[row..]
                );
            }
        }
    }

    #[test]
    fn oversized_wrapped_group_degrades_to_individual_rows() {
        let row_count = MAX_KEYWORD_WRAPPED_GROUP_ROWS + 2;
        let mut screen = TerminalScreen::new(4, row_count as u16);
        screen.advance("a".repeat(row_count * 4).as_bytes());
        let snapshot = screen.snapshot();
        assert!(snapshot.rows().iter().skip(1).all(|row| row.wrapped));
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "cross-row".to_string(),
            name: "Cross row".to_string(),
            patterns: vec!["aa".to_string()],
            color: "#ff0000".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );

        let (highlights, stats) = precompute_terminal_keyword_highlights_for_rows_with_stats(
            &snapshot,
            &highlighter,
            nyaterm_ui::theme_palette("github-dark"),
            None,
            0..snapshot.row_count(),
        );

        assert!(stats.oversized_wrapped_groups > 0);
        assert!(stats.degraded_rows > 0);
        assert!(stats.processed_bytes > 0);
        assert_eq!(highlights.known_row_count(), snapshot.row_count());
        assert!(
            terminal_keyword_row_reuse_keys(&snapshot)
                .iter()
                .all(Option::is_some)
        );
    }

    #[test]
    fn precomputed_keyword_snapshot_highlights_hyperlinked_cells() {
        let mut snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut snapshot, 0, "ERROR ERROR", 7);
        set_snapshot_row_hyperlink(&mut snapshot, 0, 6, 11, "https://example.com");
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "errors".to_string(),
            name: "Errors".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let highlights =
            precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
        let ranges = highlights
            .lookup(0, &snapshot)
            .and_then(|row| row.ranges())
            .expect("first ERROR should be highlighted");

        assert_eq!(
            ranges,
            &[
                TerminalKeywordRange {
                    start_col: 0,
                    end_col: 5,
                    color: 0xff2244,
                    background: None,
                    user: true,
                },
                TerminalKeywordRange {
                    start_col: 6,
                    end_col: 11,
                    color: 0xff2244,
                    background: None,
                    user: true,
                }
            ]
        );
    }

    #[test]
    fn precomputed_keyword_snapshot_keeps_motd_version_and_hyperlink_url() {
        let mut snapshot = TerminalScreen::default().snapshot();
        let line = "Ubuntu 24.04.4 https://help.ubuntu.com";
        set_snapshot_row(&mut snapshot, 0, line, 7);
        set_snapshot_row_hyperlink(
            &mut snapshot,
            0,
            "Ubuntu 24.04.4 ".len(),
            line.len(),
            "https://help.ubuntu.com",
        );
        let rules = nyaterm_core::get_builtin_keyword_rules(true);

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let highlights =
            precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
        let ranges = highlights
            .lookup(0, &snapshot)
            .and_then(|row| row.ranges())
            .expect("version should still be highlighted");

        assert_eq!(
            ranges,
            &[
                TerminalKeywordRange {
                    start_col: "Ubuntu ".len(),
                    end_col: "Ubuntu 24.04.4".len(),
                    color: 0xff9e64,
                    background: None,
                    // A built-in rule, so it must not repaint program colours.
                    user: false,
                },
                TerminalKeywordRange {
                    start_col: "Ubuntu 24.04.4 ".len(),
                    end_col: line.len(),
                    color: 0x8be9fd,
                    background: None,
                    user: false,
                }
            ]
        );
    }

    #[test]
    fn precomputed_keyword_snapshot_marks_empty_rows_as_known() {
        let mut snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut snapshot, 0, "plain text", 41);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let highlights = precompute_terminal_keyword_highlights(
            &snapshot,
            &highlighter,
            nyaterm_ui::theme_palette("github-dark"),
            None,
        );

        let lookup = highlights.lookup(0, &snapshot).expect("row lookup");
        assert!(lookup.is_known_empty());
        assert!(lookup.ranges().is_none());
    }

    #[test]
    fn partial_keyword_snapshot_keeps_only_requested_rows() {
        let mut snapshot = TerminalScreen::default().snapshot();
        for (row, signature) in [(0, 41), (1, 42)] {
            set_snapshot_row(&mut snapshot, row, format!("row {row} ERROR"), signature);
        }
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");

        let first = precompute_terminal_keyword_highlights_for_rows(
            &snapshot,
            &highlighter,
            palette,
            None,
            0..1,
        );
        assert!(first.lookup(0, &snapshot).is_some());
        assert!(first.lookup(1, &snapshot).is_none());
        assert!(first.matches_snapshot_rows(&snapshot, palette, 0..1));
        assert!(!first.matches_snapshot(&snapshot, palette));

        let second = precompute_terminal_keyword_highlights_for_rows(
            &snapshot,
            &highlighter,
            palette,
            Some(&first),
            1..2,
        );
        assert!(second.lookup(0, &snapshot).is_none());
        assert!(second.lookup(1, &snapshot).is_some());
        assert!(second.matches_snapshot_rows(&snapshot, palette, 1..2));
        assert!(!second.matches_snapshot_rows(&snapshot, palette, 0..2));
    }

    #[test]
    fn precomputed_keyword_stats_count_reused_rows_and_ranges() {
        let mut snapshot = TerminalScreen::default().snapshot();
        for (row, signature) in [(0, 41), (1, 42)] {
            set_snapshot_row(&mut snapshot, row, format!("row {row} ERROR"), signature);
        }
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");

        let (first, first_stats) = precompute_terminal_keyword_highlights_for_rows_with_stats(
            &snapshot,
            &highlighter,
            palette,
            None,
            0..1,
        );
        assert_eq!(first_stats.requested_rows, 1);
        assert_eq!(first_stats.known_rows, 1);
        assert_eq!(first_stats.range_count, 1);
        assert_eq!(first_stats.reused_rows, 0);

        let (_second, second_stats) = precompute_terminal_keyword_highlights_for_rows_with_stats(
            &snapshot,
            &highlighter,
            palette,
            Some(&first),
            0..2,
        );
        assert_eq!(second_stats.requested_rows, 2);
        assert_eq!(second_stats.known_rows, 2);
        assert_eq!(second_stats.range_count, 2);
        assert_eq!(second_stats.reused_rows, 1);
    }

    #[test]
    fn precomputed_keyword_snapshot_reuses_matching_rows_after_scroll() {
        let mut snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut snapshot, 0, "prefix ERROR suffix", 41);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let highlights = precompute_terminal_keyword_highlights(
            &snapshot,
            &highlighter,
            nyaterm_ui::theme_palette("github-dark"),
            None,
        );

        assert!(
            highlights
                .lookup(0, &snapshot)
                .and_then(|row| row.ranges())
                .is_some()
        );
        let mut scrolled_snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut scrolled_snapshot, 3, "prefix ERROR suffix", 41);
        assert!(
            highlights
                .lookup(3, &scrolled_snapshot)
                .and_then(|row| row.ranges())
                .is_some()
        );
    }

    #[test]
    fn precomputed_keyword_snapshot_reuses_previous_rows_by_revision() {
        let mut first_snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut first_snapshot, 0, "prefix ERROR suffix", 41);
        let mut second_snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut second_snapshot, 5, "prefix ERROR suffix", 41);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let first_highlights =
            precompute_terminal_keyword_highlights(&first_snapshot, &highlighter, palette, None);
        let first_ranges = first_highlights.records[&0]
            .ranges
            .as_ref()
            .expect("first ranges");

        let second_highlights = precompute_terminal_keyword_highlights(
            &second_snapshot,
            &highlighter,
            palette,
            Some(&first_highlights),
        );
        let second_ranges = second_highlights.records[&5]
            .ranges
            .as_ref()
            .expect("second ranges");

        assert!(Arc::ptr_eq(first_ranges, second_ranges));
    }

    #[test]
    fn keyword_matching_follows_alacritty_soft_wraps_but_stops_at_hard_line_breaks() {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".into(),
            name: "Error".into(),
            patterns: vec!["ERROR".into()],
            color: "#ff2244".into(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        for (input, expected_cells) in [("ERROR", 5), ("ERR\r\nOR", 0)] {
            let mut screen = TerminalScreen::new(3, 4);
            screen.advance(input.as_bytes());
            let snapshot = screen.snapshot();
            let highlights =
                precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
            let highlighted_cells: usize = highlights
                .records
                .values()
                .filter_map(|record| record.ranges.as_ref())
                .flat_map(|ranges| ranges.iter())
                .map(|range| range.end_col - range.start_col)
                .sum();
            assert_eq!(highlighted_cells, expected_cells, "{input:?}");
        }
    }

    #[test]
    fn keyword_matching_survives_terminal_width_reflow() {
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".into(),
            name: "Error".into(),
            patterns: vec!["ERROR".into()],
            color: "#ff2244".into(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let mut screen = TerminalScreen::new(12, 4);
        screen.advance(b"ERROR");
        let mut previous = None;
        for columns in [12, 3, 8] {
            screen.resize(columns, 4);
            // Narrowing may move the start of the logical line into scrollback.
            let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
            let highlights = precompute_terminal_keyword_highlights(
                &snapshot,
                &highlighter,
                palette,
                previous.as_ref(),
            );
            let highlighted_cells: usize = highlights
                .records
                .values()
                .filter_map(|record| record.ranges.as_ref())
                .flat_map(|ranges| ranges.iter())
                .map(|range| range.end_col - range.start_col)
                .sum();
            assert_eq!(
                highlighted_cells,
                5,
                "columns={columns}, rows={:?}",
                snapshot
                    .rows()
                    .iter()
                    .map(|row| (&row.text, row.wrapped))
                    .collect::<Vec<_>>()
            );
            previous = Some(highlights);
        }
    }

    #[test]
    fn precomputed_keyword_snapshot_matches_across_wrapped_rows() {
        let screen = TerminalScreen::new(3, 4);
        let mut snapshot = screen.snapshot();
        set_snapshot_row_wrapped(&mut snapshot, 0, "ERR", 41, false);
        set_snapshot_row_wrapped(&mut snapshot, 1, "OR", 42, true);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let highlights = precompute_terminal_keyword_highlights(
            &snapshot,
            &highlighter,
            nyaterm_ui::theme_palette("github-dark"),
            None,
        );

        let first = highlights
            .lookup(0, &snapshot)
            .and_then(|row| row.ranges())
            .expect("first wrapped row ranges");
        let second = highlights
            .lookup(1, &snapshot)
            .and_then(|row| row.ranges())
            .expect("second wrapped row ranges");

        assert_eq!(
            first,
            &[TerminalKeywordRange {
                start_col: 0,
                end_col: 3,
                color: 0xff2244,
                background: None,
                user: true,
            }]
        );
        assert_eq!(
            second,
            &[TerminalKeywordRange {
                start_col: 0,
                end_col: 2,
                color: 0xff2244,
                background: None,
                user: true,
            }]
        );
    }

    #[test]
    fn wrapped_row_reuse_keys_share_group_key_with_row_offsets() {
        let screen = TerminalScreen::new(3, 4);
        let mut snapshot = screen.snapshot();
        set_snapshot_row_wrapped(&mut snapshot, 0, "ERR", 41, false);
        set_snapshot_row_wrapped(&mut snapshot, 1, "OR ", 42, true);
        set_snapshot_row_wrapped(&mut snapshot, 2, "END", 43, true);

        let keys = terminal_keyword_row_reuse_keys(&snapshot);

        assert_eq!(keys.len(), snapshot.row_count());
        let Some(super::TerminalKeywordRowReuseKey::Wrapped {
            group_key: first_group,
            row_offset: 0,
        }) = keys[0]
        else {
            panic!("first row should be wrapped group key");
        };
        assert_eq!(
            keys[1],
            Some(super::TerminalKeywordRowReuseKey::Wrapped {
                group_key: first_group,
                row_offset: 1,
            })
        );
        assert_eq!(
            keys[2],
            Some(super::TerminalKeywordRowReuseKey::Wrapped {
                group_key: first_group,
                row_offset: 2,
            })
        );
    }

    #[test]
    fn precomputed_keyword_snapshot_maps_wide_and_attached_marks_to_cells() {
        let mut snapshot = TerminalScreen::default().snapshot();
        set_snapshot_row(&mut snapshot, 0, "界ERROR", 41);
        set_snapshot_row(&mut snapshot, 1, "e\u{301}ERROR", 42);
        set_snapshot_row(&mut snapshot, 2, "a\u{fe0f}ERROR", 43);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let highlights = precompute_terminal_keyword_highlights(
            &snapshot,
            &highlighter,
            nyaterm_ui::theme_palette("github-dark"),
            None,
        );

        let wide = highlights
            .lookup(0, &snapshot)
            .and_then(|row| row.ranges())
            .expect("wide row ranges");
        let combining = highlights
            .lookup(1, &snapshot)
            .and_then(|row| row.ranges())
            .expect("combining row ranges");
        let variation = highlights
            .lookup(2, &snapshot)
            .and_then(|row| row.ranges())
            .expect("variation row ranges");

        assert_eq!(wide[0].start_col, 2);
        assert_eq!(wide[0].end_col, 7);
        assert_eq!(combining[0].start_col, 1);
        assert_eq!(combining[0].end_col, 6);
        assert_eq!(variation[0].start_col, 1);
        assert_eq!(variation[0].end_col, 6);
    }

    #[test]
    fn wrapped_keyword_snapshot_does_not_reuse_plain_row_context() {
        let mut wrapped = TerminalScreen::new(3, 4).snapshot();
        set_snapshot_row_wrapped(&mut wrapped, 0, "ERR", 41, false);
        set_snapshot_row_wrapped(&mut wrapped, 1, "OR", 42, true);
        let mut plain = TerminalScreen::new(3, 4).snapshot();
        set_snapshot_row_wrapped(&mut plain, 0, "ERR", 41, false);
        set_snapshot_row_wrapped(&mut plain, 1, "OR", 42, false);
        let rules = vec![ResolvedKeywordHighlightRule {
            id: "error".to_string(),
            name: "Error".to_string(),
            patterns: vec!["ERROR".to_string()],
            color: "#ff2244".to_string(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];

        let highlighter = compile_terminal_keyword_highlighter(
            &rules,
            crate::keywords::TerminalKeywordHighlightConfig {
                line_roles: true,
                ansi: nyaterm_ui::theme_palette("github-dark").terminal_ansi,
                ..Default::default()
            },
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let wrapped_highlights =
            precompute_terminal_keyword_highlights(&wrapped, &highlighter, palette, None);

        assert!(wrapped_highlights.lookup(0, &plain).is_none());

        let plain_highlights = precompute_terminal_keyword_highlights(
            &plain,
            &highlighter,
            palette,
            Some(&wrapped_highlights),
        );
        assert!(
            plain_highlights
                .lookup(0, &plain)
                .expect("plain row known")
                .ranges()
                .is_none()
        );
    }

    #[test]
    fn terminal_buffer_matches_count_combining_marks_with_previous_cell() {
        let flags = TerminalSearchFlags {
            case_sensitive: true,
            regex: false,
            whole_word: false,
        };

        let matches =
            terminal_buffer_matches("e\u{301}x", "x", &flags, 10, RegexEnginePolicy::Auto).unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start_col, 1);
        assert_eq!(matches[0].end_col, 2);
    }

    #[test]
    fn terminal_buffer_matches_count_wide_chars_as_two_cells() {
        let flags = TerminalSearchFlags {
            case_sensitive: true,
            regex: false,
            whole_word: false,
        };

        let matches =
            terminal_buffer_matches("界x", "x", &flags, 10, RegexEnginePolicy::Auto).unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start_col, 2);
        assert_eq!(matches[0].end_col, 3);
    }

    #[test]
    fn regex_terminal_buffer_matches_count_combining_marks_with_previous_cell() {
        let flags = TerminalSearchFlags {
            case_sensitive: true,
            regex: true,
            whole_word: false,
        };

        let matches =
            terminal_buffer_matches("e\u{301}x", "x", &flags, 10, RegexEnginePolicy::Auto).unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start_col, 1);
        assert_eq!(matches[0].end_col, 2);
    }

    #[test]
    fn regex_terminal_buffer_matches_count_wide_chars_as_two_cells() {
        let flags = TerminalSearchFlags {
            case_sensitive: true,
            regex: true,
            whole_word: false,
        };

        let matches =
            terminal_buffer_matches("界x", "x", &flags, 10, RegexEnginePolicy::Auto).unwrap();

        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].start_col, 2);
        assert_eq!(matches[0].end_col, 3);
    }
}

#[cfg(test)]
mod configuration_tests {
    use super::{
        TerminalKeywordHighlightConfig, compile_terminal_keyword_highlighter,
        precompute_terminal_keyword_highlights,
        precompute_terminal_keyword_highlights_for_rows_with_stats, terminal_keyword_row_reuse_key,
    };
    use nyaterm_core::KeywordHighlightScope;
    use nyaterm_core::keyword_highlight_presets::get_builtin_keyword_rules;
    use nyaterm_terminal::{ShellCommandMark, TerminalScreen};
    use std::sync::Arc;

    #[test]
    fn alternate_screen_context_invalidates_identical_row_buffers() {
        let mut screen = TerminalScreen::new(40, 4);
        screen.advance(b"$ echo ERROR");
        let snapshot = screen.snapshot();
        // Isolate context from row revisions: a shared row buffer must still
        // acquire output semantics when the screen switches.
        let mut alternate = snapshot.clone();
        alternate.history.alternate_screen = true;
        let highlighter = compile_terminal_keyword_highlighter(
            &get_builtin_keyword_rules(true),
            TerminalKeywordHighlightConfig::default(),
        );
        let palette = nyaterm_ui::theme_palette("github-dark");
        let previous =
            precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
        assert!(!previous.matches_snapshot(&alternate, palette));
        let reused = precompute_terminal_keyword_highlights(
            &alternate,
            &highlighter,
            palette,
            Some(&previous),
        );
        let cold = precompute_terminal_keyword_highlights(&alternate, &highlighter, palette, None);
        for row in 0..alternate.row_count() {
            assert_eq!(
                reused
                    .lookup(row, &alternate)
                    .and_then(|value| value.ranges()),
                cold.lookup(row, &alternate)
                    .and_then(|value| value.ranges())
            );
        }
    }

    #[test]
    fn changing_roles_or_palette_prevents_snapshot_reuse() {
        let palette = nyaterm_ui::theme_palette("github-dark");
        let rules = get_builtin_keyword_rules(true);
        let mut screen = TerminalScreen::new(80, 2);
        screen.advance(b"-rw-r--r-- 1 root root 123 Oct 30 10:00 a.txt");
        let snapshot = screen.snapshot();
        let config = TerminalKeywordHighlightConfig::default();
        let initial = compile_terminal_keyword_highlighter(&rules, config);
        let previous = precompute_terminal_keyword_highlights(&snapshot, &initial, palette, None);
        for next_config in [
            TerminalKeywordHighlightConfig {
                line_roles: false,
                ..config
            },
            TerminalKeywordHighlightConfig {
                ansi: [0x123456; 16],
                ..config
            },
        ] {
            let highlighter = compile_terminal_keyword_highlighter(&rules, next_config);
            let (result, stats) = precompute_terminal_keyword_highlights_for_rows_with_stats(
                &snapshot,
                &highlighter,
                palette,
                Some(&previous),
                0..snapshot.row_count(),
            );
            assert_ne!(previous.rules_key(), result.rules_key());
            assert_eq!(stats.reused_rows, 0);
        }
    }

    #[test]
    fn cursor_changes_only_invalidate_rows_that_need_input_fallback() {
        let mut screen = TerminalScreen::new(40, 4);
        screen.advance(b"ERROR output\r\n$ echo hello");
        for integrated in [false, true] {
            let mut snapshot = screen.snapshot();
            let mut rows = snapshot.rows().to_vec();
            let prompt = Arc::make_mut(&mut rows[1]);
            prompt.shell_integration = integrated;
            prompt.command_mark = integrated.then_some(ShellCommandMark::Prompt);
            prompt.shell_input =
                (!integrated).then_some(nyaterm_terminal::ShellInputLineKind::Active);
            prompt.shell_input_columns = None;
            snapshot.row_data = rows.into();
            let mut moved = snapshot.clone();
            moved.cursor.row = 2;
            assert_eq!(
                terminal_keyword_row_reuse_key(&snapshot, 0),
                terminal_keyword_row_reuse_key(&moved, 0)
            );
            assert_ne!(
                terminal_keyword_row_reuse_key(&snapshot, 1),
                terminal_keyword_row_reuse_key(&moved, 1)
            );
            assert_eq!(
                terminal_keyword_row_reuse_key(&snapshot, 2),
                terminal_keyword_row_reuse_key(&moved, 2)
            );
            let highlighter = compile_terminal_keyword_highlighter(
                &get_builtin_keyword_rules(true),
                TerminalKeywordHighlightConfig::default(),
            );
            let palette = nyaterm_ui::theme_palette("github-dark");
            let previous =
                precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
            let reused = precompute_terminal_keyword_highlights(
                &moved,
                &highlighter,
                palette,
                Some(&previous),
            );
            let cold = precompute_terminal_keyword_highlights(&moved, &highlighter, palette, None);
            for row in 0..moved.row_count() {
                assert_eq!(
                    reused
                        .lookup(row, &moved)
                        .and_then(|lookup| lookup.ranges()),
                    cold.lookup(row, &moved).and_then(|lookup| lookup.ranges())
                );
            }
        }
    }

    fn folded_output_snapshot(
        hidden_rows: usize,
        logical: bool,
    ) -> (nyaterm_terminal::TerminalSnapshot, std::time::Duration) {
        let mut screen = TerminalScreen::new(24, 8);
        screen.set_scrollback_limit(hidden_rows + 100);
        screen.set_logical_line_snapshots(logical);
        screen.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07run\r\n\x1b]133;C\x07");
        screen.advance("hidden ERROR\r\n".repeat(hidden_rows).as_bytes());
        screen.advance(b"\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07ERROR");
        let id = screen.snapshot().command_blocks[0].id;
        screen.set_collapsed_commands([id].into());
        let started = std::time::Instant::now();
        let snapshot = screen.viewport_snapshot_with_window(0, hidden_rows + 10, 0);
        (snapshot, started.elapsed())
    }

    #[test]
    fn folded_paint_lookup_retains_highlights_without_a_caller_row_key() {
        let rules = [nyaterm_core::ResolvedKeywordHighlightRule {
            id: "error".into(),
            name: "error".into(),
            patterns: vec!["ERROR".into()],
            color: "#ff2244".into(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(&rules, Default::default());
        let palette = nyaterm_ui::theme_palette("github-dark");
        for logical in [false, true] {
            let mut screen = TerminalScreen::new(40, 12);
            screen.set_logical_line_snapshots(logical);
            screen.advance(b"visible ERROR\r\n\x1b]133;A\x07$ \x1b]133;B\x07run\r\n\x1b]133;C\x07hidden ERROR\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
            let id = screen.snapshot().command_blocks[0].id;
            screen.set_collapsed_commands([id].into());
            let snapshot = screen.snapshot();
            assert!(snapshot.display_rows.is_some());
            let row = snapshot
                .rows()
                .iter()
                .position(|row| row.text.contains("visible ERROR"))
                .unwrap();
            let result =
                precompute_terminal_keyword_highlights(&snapshot, &highlighter, palette, None);
            // Segment-based painting omits the caller key in both wrap modes.
            let lookup = result
                .lookup_with_reuse_key(row, &snapshot, None)
                .expect("folded paint must find the precomputed row");
            assert!(lookup.ranges().is_some(), "logical={logical}");
        }
    }

    #[test]
    fn folded_highlight_work_and_storage_do_not_scale_with_hidden_output() {
        let rules = [nyaterm_core::ResolvedKeywordHighlightRule {
            id: "error".into(),
            name: "error".into(),
            patterns: vec!["ERROR".into()],
            color: "#ff2244".into(),
            background: None,
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
            scope: KeywordHighlightScope::Global,
        }];
        let highlighter = compile_terminal_keyword_highlighter(&rules, Default::default());
        for logical in [false, true] {
            let mut baseline = None;
            for hidden in [1_000, 100_000] {
                let (snapshot, build_elapsed) = folded_output_snapshot(hidden, logical);
                let ranges = super::terminal_keyword_highlight_expanded_ranges(
                    &snapshot,
                    std::slice::from_ref(&(0..snapshot.row_count())),
                );
                let mut visited_groups = 0;
                let started = std::time::Instant::now();
                let (result, stats) =
                    super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                        &snapshot,
                        &highlighter,
                        None,
                        &ranges,
                        || {
                            visited_groups += 1;
                            false
                        },
                    )
                    .unwrap();
                eprintln!(
                    "folded logical={logical} hidden={hidden} snapshot={build_elapsed:?} highlight={:?} rows={} bytes={}",
                    started.elapsed(),
                    stats.known_rows,
                    stats.processed_bytes
                );
                assert!(result.has_row(snapshot.cursor.row, &snapshot));
                assert!(
                    result
                        .lookup(snapshot.cursor.row, &snapshot)
                        .unwrap()
                        .ranges()
                        .is_some()
                );
                assert!(stats.known_rows < 10);
                let work = (
                    visited_groups,
                    stats.processed_bytes,
                    stats.requested_rows,
                    result.records.len(),
                    result.rows_by_reuse_key.len(),
                );
                if let Some(baseline) = baseline {
                    assert_eq!(work, baseline);
                }
                baseline = Some(work);
                assert!(result.matches_snapshot_ranges(
                    &snapshot,
                    nyaterm_ui::theme_palette("github-dark"),
                    &ranges
                ));
                let (_, reused) =
                    super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                        &snapshot,
                        &highlighter,
                        Some(&result),
                        &ranges,
                        || false,
                    )
                    .unwrap();
                assert_eq!(reused.reused_rows, stats.known_rows);
                assert_eq!(reused.processed_bytes, 0);
                assert!(
                    super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                        &snapshot,
                        &highlighter,
                        None,
                        &ranges,
                        || true,
                    )
                    .is_none()
                );
            }
        }
    }

    #[test]
    fn sparse_highlights_drop_unrequested_records_and_keep_known_empty_rows() {
        let snapshot = TerminalScreen::new(20, 24).snapshot();
        let highlighter = compile_terminal_keyword_highlighter(&[], Default::default());
        let (first, _) =
            super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                &snapshot,
                &highlighter,
                None,
                &[0..1, 20..21],
                || false,
            )
            .unwrap();
        assert_eq!(first.known_row_count(), 2);
        assert!(first.has_row(0, &snapshot));
        assert!(!first.has_row(1, &snapshot));
        let (second, _) =
            super::precompute_terminal_keyword_highlights_for_ranges_with_stats_and_cancel(
                &snapshot,
                &highlighter,
                Some(&first),
                std::slice::from_ref(&(20..21)),
                || false,
            )
            .unwrap();
        assert_eq!(second.known_row_count(), 1);
        assert!(!second.has_row(0, &snapshot));
        assert!(second.lookup(20, &snapshot).unwrap().is_known_empty());
    }
}
pub mod draft;
mod matching;
pub mod validation;

pub mod window;
