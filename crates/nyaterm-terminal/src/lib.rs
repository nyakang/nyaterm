use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::Hash;
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Boundary, Column, Line, Point};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermDamage, TermMode};
use alacritty_terminal::vte::ansi;
use alacritty_terminal::vte::ansi::{Color, Handler as _, NamedColor, NamedPrivateMode, Rgb};
use alacritty_terminal::vte::{Params, Parser, Perform};

pub mod action_links;
pub mod agent_capture;
mod cell_string;
mod cells;
pub mod colors;
pub mod command_blocks;
pub mod command_navigation;
pub mod cwd;
pub mod display_rows;
pub mod editing;
mod encoding;
mod graphics;
mod kitty_payload;
mod line_numbers;
mod local_block;
pub mod local_mode;
pub mod local_progress;
pub mod logical_lines;
pub mod navigation;
pub mod observed_text;
pub mod output;
mod plain_text;
pub mod playback;
pub mod prediction;
pub mod protocol;
pub mod recording_sanitizer;
mod reflow_timestamps;
mod scroll_region;
pub mod search;
pub mod selection;
mod signature;
mod sixel;
pub mod snapshot_window;
mod synchronized_output;
pub use cell_string::CellText;
pub use cells::{
    TerminalTextCell, terminal_byte_index_for_cell_col, terminal_cell_col_for_byte_index,
    terminal_cell_count, terminal_char_cell_width, terminal_is_zero_width_mark,
    terminal_text_cell_slice, terminal_text_cells,
};
pub use encoding::SessionEncoding;

use colors::{TerminalColorPalette, indexed_color_rgb};

/// OSC 133 shell-integration mark attached to a terminal line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellCommandMark {
    /// Prompt / input region (`A` / `B`).
    Prompt,
    /// Command output start (`C`).
    Output,
    /// Command finished (`D`), with optional exit status from `D;code`.
    Finished {
        /// Exit status when the shell provided one (`OSC 133;D;code`).
        exit_code: Option<i32>,
    },
}

/// Ordered OSC lifecycle events; inferred prompt boundaries never emit these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellLifecycleEvent {
    Started,
    Finished { exit_code: Option<i32> },
    Lost,
}

/// Stable identity for a rendered logical line within a terminal coordinate epoch.
///
/// The logical coordinate remains stable while scrollback rotates, while the epoch
/// changes whenever the terminal discards/reflows presentation coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalLineId {
    pub epoch: u64,
    pub logical_line: i64,
}

/// Exact OSC 133 B input boundary within a coordinate epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellInputAnchor {
    pub line_id: TerminalLineId,
    pub col: usize,
}

/// Shell input classification for a snapshot row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellInputLineKind {
    /// Input whose output boundary has already been observed.
    Submitted,
    /// Input region still being edited by the shell.
    Active,
}

pub use graphics::{
    GraphicsEvent, GraphicsImageSnapshot, GraphicsIngress, GraphicsPlacement, GraphicsProtocol,
    GraphicsScreenKind, GraphicsSegment, GraphicsSegmentRef, GraphicsSourceRect, KittyDeleteMode,
    TerminalGraphicsState,
};

const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;

/// Cell style carried from Alacritty's terminal grid.
/// Colors retain their source channels; renderers resolve defaults and bold
/// before applying `reverse` exactly once. `None` denotes the channel default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellStyle {
    /// Foreground ANSI index 0..=15 when not using truecolor.
    pub fg: Option<u8>,
    /// Background ANSI index 0..=15 when not using truecolor.
    pub bg: Option<u8>,
    /// Truecolor foreground as 0xRRGGBB.
    pub fg_rgb: Option<u32>,
    /// Truecolor background as 0xRRGGBB.
    pub bg_rgb: Option<u32>,
    pub bold: bool,
    pub reverse: bool,
    pub underline: bool,
    pub strikeout: bool,
    pub italic: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan {
    pub text: String,
    pub style: CellStyle,
}

/// Inclusive character range on a snapshot line with an OSC 8 URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperlinkSpan {
    pub start_col: usize,
    pub end_col: usize,
    pub uri: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerminalSearchDirection {
    Forward,
    Backward,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TerminalSearchQuery {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub direction: TerminalSearchDirection,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalGridMatch {
    /// Absolute row in scrollback + live screen coordinates.
    pub line_index: usize,
    /// Half-open terminal cell column range for this row.
    pub start_col: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalGridOccurrence {
    pub segments: Vec<TerminalGridMatch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalSearchRangeMode {
    StartsWithin,
    Intersects,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalSearchError {
    InvalidRegex(String),
}

impl std::fmt::Display for TerminalSearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRegex(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for TerminalSearchError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorSnapshot {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    pub visible: bool,
    /// Whether the active cursor style requests blinking (DECSCUSR / DECSET 12).
    pub blinking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderCell {
    pub text: CellText,
    pub style: CellStyle,
    pub width: u8,
    pub hyperlink: Option<Arc<str>>,
}

impl RenderCell {
    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    pub fn hyperlink_uri(&self) -> Option<&str> {
        self.hyperlink.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionSnapshot {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshotRow {
    /// Empty row discarded by a local clear, retaining its host coordinates.
    pub cleared: bool,
    /// Logical line number in retained history, rebased by a local clear.
    /// Soft-wrapped continuations share their first row's number.
    pub display_line_number: Option<usize>,
    /// Stable row coordinate with soft wraps removed; independent of retained history numbering.
    pub unwrapped_line_index: Option<i64>,
    pub line_id: Option<TerminalLineId>,
    pub revision: u64,
    pub cells: Box<[RenderCell]>,
    pub text: String,
    /// UTF-8 length of the cells before trimming, including blank columns but
    /// excluding wide spacers. Kept with immutable rows for bounded wrap scans.
    pub untrimmed_bytes: usize,
    pub styled_spans: Box<[StyledSpan]>,
    pub signature: u64,
    pub timestamp_ms: Option<u64>,
    /// This row continues the previous row's soft-wrapped logical line.
    pub wrapped: bool,
    /// This row soft-wraps into the next row, even outside the snapshot window.
    pub wraps_to_next: bool,
    pub hyperlinks: Box<[HyperlinkSpan]>,
    pub command_mark: Option<ShellCommandMark>,
    pub shell_input: Option<ShellInputLineKind>,
    /// Echo-confirmed fallback input background; never authorizes editing or execution.
    pub inferred_input: bool,
    /// Proven input region for highlighting; columns are half-open. While editing,
    /// only the OSC input anchor and its soft wraps qualify, since completion output
    /// can appear before OSC 133 C. Submitted regions retain their column bounds.
    pub shell_input_columns: Option<(usize, usize)>,
    /// Disables prompt guessing even when integration marks are outside the viewport.
    pub shell_integration: bool,
}

/// History coordinates are independent of stable `TerminalLineId` identities.
/// The scroll counter advances before history fills as well as during eviction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TerminalHistoryState {
    pub epoch: u64,
    pub scroll_count: u64,
    pub alternate_screen: bool,
    pub scrollback_len: usize,
    pub cols: usize,
    pub viewport_rows: usize,
}

/// A continuous history observation; retained absolute rows move by `evicted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalHistoryChange {
    pub scrolled: usize,
    pub grown: usize,
    pub evicted: usize,
}

impl TerminalHistoryState {
    pub fn changes_since(self, previous: Self) -> Option<TerminalHistoryChange> {
        let scrolled = self.scrolled_since(previous)?;
        let grown = self.scrollback_len.checked_sub(previous.scrollback_len)?;
        Some(TerminalHistoryChange {
            scrolled,
            grown,
            evicted: scrolled.checked_sub(grown)?,
        })
    }

    /// None denotes reset, reflow, screen switch, or a backwards observation.
    pub fn scrolled_since(self, previous: Self) -> Option<usize> {
        if self.epoch != previous.epoch
            || self.alternate_screen != previous.alternate_screen
            || self.cols != previous.cols
            || self.viewport_rows != previous.viewport_rows
            || self.scrollback_len < previous.scrollback_len
        {
            return None;
        }
        let scrolled = self.scroll_count.wrapping_sub(previous.scroll_count);
        if scrolled > i64::MAX as u64 {
            return None;
        }
        usize::try_from(scrolled).ok()
    }

    /// Absolute row keys survive growth, but cannot survive history eviction.
    pub fn preserves_coordinates_from(self, previous: Self) -> bool {
        self.scrolled_since(previous).is_some_and(|scrolled| {
            scrolled == self.scrollback_len.saturating_sub(previous.scrollback_len)
        })
    }

    pub fn reanchor_offset(self, previous: Self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        offset
            .saturating_add(self.scrolled_since(previous).unwrap_or(0))
            .min(self.scrollback_len)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshotMeta {
    pub command_blocks: Arc<[command_blocks::CommandBlock]>,
    pub display_rows: Option<Arc<display_rows::TerminalDisplayRows>>,
    pub history: TerminalHistoryState,
    pub cols: usize,
    pub viewport_rows: usize,
    pub cursor: CursorSnapshot,
    pub selection: Option<SelectionSnapshot>,
    pub scrollback_len: usize,
    pub total_rows: usize,
    pub display_offset: usize,
    pub file_context: Option<Arc<nyaterm_core::terminal::file_context::ShellFileContext>>,
    pub shell_input_anchor: Option<ShellInputAnchor>,
    pub command_navigation_target: Option<TerminalLineId>,
    pub command_navigation_revision: u64,
    pub shell_command_prompt: Option<TerminalLineId>,
    pub images: Vec<GraphicsImageSnapshot>,
    /// Pinned numbering origin the row `display_line_number`s were computed
    /// against. Snapshots with different bases must never be stitched together.
    pub line_number_base: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TerminalSnapshotBuildStats {
    pub reused_rows: usize,
    pub rebuilt_rows: usize,
    pub inspected_rows: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalDamageSummary {
    pub full: bool,
    pub history_changed: bool,
    pub lines: Box<[i32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    /// Speculative display only; text, history, selection and recording remain confirmed.
    pub prediction: Option<Arc<prediction::TerminalPrediction>>,
    pub command_blocks: Arc<[command_blocks::CommandBlock]>,
    pub display_rows: Option<Arc<display_rows::TerminalDisplayRows>>,
    pub history: TerminalHistoryState,
    pub cols: usize,
    pub viewport_rows: usize,
    pub row_data: Arc<[Arc<TerminalSnapshotRow>]>,
    /// Optional full-history logical-line index, committed with this frame.
    pub logical_lines: Option<Arc<logical_lines::TerminalLogicalLineIndex>>,
    pub cursor: CursorSnapshot,
    pub selection: Option<SelectionSnapshot>,
    /// Rows available above the live screen (scrollback).
    pub scrollback_len: usize,
    /// Total rows in scrollback + live screen.
    pub total_rows: usize,
    /// Alacritty display offset represented by this snapshot.
    pub display_offset: usize,
    pub file_context: Option<Arc<nyaterm_core::terminal::file_context::ShellFileContext>>,
    pub shell_input_anchor: Option<ShellInputAnchor>,
    pub command_navigation_target: Option<TerminalLineId>,
    pub command_navigation_revision: u64,
    pub shell_command_prompt: Option<TerminalLineId>,
    /// Inline graphics placements visible in this viewport (Kitty / iTerm2 / Sixel).
    pub images: Vec<GraphicsImageSnapshot>,
    /// Pinned numbering origin behind every row's `display_line_number`.
    pub line_number_base: Option<i64>,
}

impl TerminalSnapshot {
    /// The immutable, still-retained physical rows of a historical frame.
    /// This metadata-only range lets callers recover part of a late prefetch
    /// without copying cells or treating an old logical index as current.
    pub fn retained_history_row_range(
        &self,
        history: TerminalHistoryState,
    ) -> Option<std::ops::Range<usize>> {
        let change = history.changes_since(self.history)?;
        if self.logical_lines.is_some() || self.display_rows.is_some() {
            return None;
        }
        let end = self.total_rows.checked_sub(self.display_offset)?;
        let start = end.checked_sub(self.row_count())?;
        let retained_start = start.max(change.evicted);
        let retained_end = end.min(self.history.scrollback_len);
        (retained_start < retained_end)
            .then_some(retained_start - start..retained_end.saturating_sub(start))
    }

    /// Rebase a retained physical window without copying rows or their cells.
    /// Logical indexes belong to their source history and must be rebuilt by
    /// the worker. Output also forbids reusing mutable live rows.
    pub fn reanchored_history(&self, history: TerminalHistoryState) -> Option<Self> {
        let change = history.changes_since(self.history)?;
        if history == self.history {
            return Some(self.clone());
        }
        // Native selection text is tied to its source viewport and may be large.
        if self.logical_lines.is_some() || self.display_rows.is_some() || self.selection.is_some() {
            return None;
        }
        let end = self.total_rows.checked_sub(self.display_offset)?;
        let start = end.checked_sub(self.row_count())?;
        if start < change.evicted || (change.scrolled > 0 && end > self.history.scrollback_len) {
            return None;
        }
        let mut snapshot = self.clone();
        snapshot.history = history;
        snapshot.scrollback_len = history.scrollback_len;
        // Prefetched windows include newer rows in their synthetic total. Keep
        // that displacement so row_data retains the same absolute window.
        snapshot.total_rows = self.total_rows.checked_add(change.grown)?;
        snapshot.display_offset = self.display_offset.checked_add(change.scrolled)?;
        Some(snapshot)
    }

    /// Shared rows must describe the same content.
    ///
    /// History coordinates and absolute row keys do not move when output
    /// repaints the live viewport in place: a cleared screen followed by a new
    /// prompt keeps `scrollback_len`, `scroll_count` and `total_rows` intact.
    /// A cached snapshot can therefore still look current while its rows
    /// predate the latest output. Rows outside either window are not
    /// comparable; rows both snapshots carry must match.
    pub fn content_agrees_with(&self, live: &TerminalSnapshot) -> bool {
        if self.cols != live.cols {
            return false;
        }
        let Some((self_start, self_end)) = snapshot_window::terminal_snapshot_absolute_window(self)
        else {
            return true;
        };
        let Some((live_start, live_end)) = snapshot_window::terminal_snapshot_absolute_window(live)
        else {
            return true;
        };
        let start = self_start.max(live_start);
        let end = self_end.min(live_end);
        if start >= end {
            return true;
        }
        (start..end).all(|absolute| {
            match (
                self.row(absolute - self_start),
                live.row(absolute - live_start),
            ) {
                (Some(ours), Some(theirs)) => {
                    ours.revision == theirs.revision && ours.signature == theirs.signature
                }
                _ => false,
            }
        })
    }

    /// Presentation-only displacement; protocol and selection coordinates stay intact.
    pub fn leading_cleared_rows(&self, viewport_anchor_row: usize) -> usize {
        let count = self
            .rows()
            .iter()
            .skip(viewport_anchor_row)
            .take(self.viewport_rows.saturating_sub(1))
            .take_while(|row| row.cleared)
            .count();
        if self.cursor.visible {
            count.min(self.cursor.row.saturating_sub(viewport_anchor_row))
        } else {
            count
        }
    }

    pub fn from_rows(
        meta: TerminalSnapshotMeta,
        rows: impl Into<Arc<[Arc<TerminalSnapshotRow>]>>,
    ) -> Self {
        let row_data = rows.into();
        Self {
            prediction: None,
            history: meta.history,
            cols: meta.cols,
            viewport_rows: meta.viewport_rows,
            row_data,
            logical_lines: None,
            command_blocks: meta.command_blocks,
            display_rows: meta.display_rows,
            cursor: meta.cursor,
            selection: meta.selection,
            scrollback_len: meta.scrollback_len,
            total_rows: meta.total_rows,
            display_offset: meta.display_offset,
            file_context: meta.file_context,
            shell_input_anchor: meta.shell_input_anchor,
            command_navigation_target: meta.command_navigation_target,
            command_navigation_revision: meta.command_navigation_revision,
            shell_command_prompt: meta.shell_command_prompt,
            images: meta.images,
            line_number_base: meta.line_number_base,
        }
    }

    pub fn row_count(&self) -> usize {
        self.row_data.len()
    }

    pub fn rows(&self) -> &[Arc<TerminalSnapshotRow>] {
        &self.row_data
    }

    pub fn row(&self, row: usize) -> Option<&TerminalSnapshotRow> {
        self.row_data.get(row).map(Arc::as_ref)
    }

    pub fn cell(&self, row: usize, col: usize) -> Option<&RenderCell> {
        self.row(row)?.cells.get(col)
    }

    pub fn line(&self, row: usize) -> Option<&str> {
        self.row(row).map(|row| row.text.as_str())
    }

    /// Largest `display_line_number` retained by this snapshot, if any row
    /// carries one.
    ///
    /// Line numbers are preserved across reflow, local clears, and scrollback
    /// pruning via [`LineNumbers::retain_from`]. Their origin is tracked in
    /// grid coordinates rather than display order, so the maximum can exceed
    /// [`Self::total_rows`]. Width decisions for the gutter must use the
    /// actual largest number rather than a row-count-derived estimate.
    pub fn max_display_line_number(&self) -> Option<usize> {
        self.row_data
            .iter()
            .filter_map(|row| row.display_line_number)
            .max()
    }
}

/// Formats a host clipboard value into an OSC 52 protocol response.
pub type TerminalClipboardLoad = std::sync::Arc<dyn Fn(&str) -> String + Sync + Send + 'static>;

#[derive(Clone, Default)]
pub struct TerminalEffects {
    pub title: Option<String>,
    pub reset_title: bool,
    pub bell: bool,
    pub cwd: Option<String>,
    pub shell_command_started: bool,
    pub shell_command_finished: bool,
    pub shell_lifecycle: Vec<ShellLifecycleEvent>,
    pub pty_write: Vec<Vec<u8>>,
    /// OSC 52 clipboard store requests from the remote (decoded text).
    pub clipboard_store: Option<String>,
    /// OSC 52 clipboard load formatters; host supplies clipboard text.
    pub clipboard_loads: Vec<TerminalClipboardLoad>,
}

impl std::fmt::Debug for TerminalEffects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalEffects")
            .field("title", &self.title)
            .field("reset_title", &self.reset_title)
            .field("bell", &self.bell)
            .field("cwd", &self.cwd)
            .field("shell_command_started", &self.shell_command_started)
            .field("shell_command_finished", &self.shell_command_finished)
            .field("pty_write_count", &self.pty_write.len())
            .field("clipboard_store", &self.clipboard_store)
            .field("clipboard_load_count", &self.clipboard_loads.len())
            .finish()
    }
}

#[derive(Clone, Default)]
pub struct NyaTermEventProxy {
    events: Arc<Mutex<Vec<Event>>>,
}

impl NyaTermEventProxy {
    fn drain(&self) -> Vec<Event> {
        self.events
            .lock()
            .map(|mut events| events.drain(..).collect())
            .unwrap_or_default()
    }
}

impl EventListener for NyaTermEventProxy {
    fn send_event(&self, event: Event) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TermSize {
    cols: usize,
    rows: usize,
}

const TERMINAL_SNAPSHOT_ROW_CACHE_LIMIT: usize = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TerminalSnapshotRowCacheKey {
    cleared: bool,
    display_line_number: Option<usize>,
    unwrapped_line_index: Option<i64>,
    cols: usize,
    revision: u64,
    signature: u64,
    timestamp_ms: Option<u64>,
    wrapped: bool,
    wraps_to_next: bool,
    command_mark: Option<ShellCommandMark>,
    line_id: Option<TerminalLineId>,
    shell_input: Option<ShellInputLineKind>,
    inferred_input: bool,
    shell_input_columns: Option<(usize, usize)>,
    shell_integration: bool,
}

#[derive(Debug)]
struct TerminalSnapshotRowCacheEntry {
    row: Weak<TerminalSnapshotRow>,
    last_used: u64,
}

#[derive(Debug, Default)]
struct TerminalSnapshotRowCache {
    entries: HashMap<TerminalSnapshotRowCacheKey, TerminalSnapshotRowCacheEntry>,
    generation: u64,
}

impl TerminalSnapshotRowCache {
    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    fn prune(&mut self, window_rows: usize) {
        // A visible logical line may exceed the ordinary physical viewport
        // cache. Keep enough weak entries to reuse its source row Arcs across
        // frames instead of rebuilding the whole line on each appended cell.
        let limit = TERMINAL_SNAPSHOT_ROW_CACHE_LIMIT.max(window_rows.saturating_mul(2));
        if self.entries.len() <= limit {
            return;
        }
        self.entries.retain(|_, entry| entry.row.strong_count() > 0);
        if self.entries.len() <= limit {
            return;
        }
        let mut oldest = self
            .entries
            .iter()
            .map(|(key, entry)| (*key, entry.last_used))
            .collect::<Vec<_>>();
        oldest.sort_unstable_by_key(|(_, last_used)| *last_used);
        let remove = oldest.len().saturating_sub(limit);
        for (key, _) in oldest.into_iter().take(remove) {
            self.entries.remove(&key);
        }
    }
}

const TERMINAL_SEARCH_CACHE_LIMIT: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TerminalSearchCacheKey {
    pattern: String,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
}

#[derive(Debug, Default)]
struct TerminalSearchCache {
    entries: HashMap<TerminalSearchCacheKey, search::GridMatcher>,
}

impl TerminalSearchCache {
    fn regex_for(
        &mut self,
        key: TerminalSearchCacheKey,
    ) -> Result<&mut search::GridMatcher, TerminalSearchError> {
        if self.entries.len() >= TERMINAL_SEARCH_CACHE_LIMIT
            && !self.entries.contains_key(&key)
            && let Some(old_key) = self.entries.keys().next().cloned()
        {
            self.entries.remove(&old_key);
        }
        if !self.entries.contains_key(&key) {
            let pattern = terminal_search_regex_pattern(&key);
            let regex = search::GridMatcher::new(&pattern, key.regex)
                .map_err(TerminalSearchError::InvalidRegex)?;
            self.entries.insert(key.clone(), regex);
        }
        Ok(self
            .entries
            .get_mut(&key)
            .expect("search cache entry inserted or already present"))
    }
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Debug, Clone, Default)]
struct LineMetadata {
    cleared: bool,
    command_anchor: bool,
    timestamp_ms: Option<u64>,
    signature: Option<u64>,
    revision: Option<u64>,
    command_mark: Option<ShellCommandMark>,
    shell_input: bool,
    inferred_input: bool,
    input_start_col: Option<usize>,
    input_end_col: Option<usize>,
}

#[derive(Debug, Default)]
struct ScreenLineState {
    command_blocks: command_blocks::CommandBlocks,
    inference: Option<command_blocks::InferredCommand>,
    /// Logical first retained input row after a local clear.
    clear_line_origin: Option<i64>,
    line_numbers: line_numbers::LineNumbers,
    last_cursor_line: Option<i64>,
    /// Pinned hard-line number of this screen's cursor row, captured before a
    /// width reflow that ran while the screen was inactive. Re-anchors the
    /// numbering origin when the screen becomes active again.
    reflow_number_anchor: Option<usize>,
    command_navigation: command_navigation::CommandNavigationState,
    pending_command_prompt: Option<i64>,
    epoch: u64,
    logical_origin: i64,
    metadata: BTreeMap<i64, LineMetadata>,
    /// Append-only lane for rows stamped by a flood chunk.
    ///
    /// A flood (`cat` of a large log) rewrites every screen row dozens of times
    /// per second, and each of those rows is a *new* logical line, so a per-row
    /// `BTreeMap` insert dominated the whole advance path. Appending the same
    /// entries to a sorted deque keeps that hot path off the tree; the tree stays
    /// authoritative whenever it holds an entry for the same line.
    flood_metadata: VecDeque<(i64, LineMetadata)>,
    active_input_start: Option<i64>,
    input_anchor: Option<ShellInputAnchor>,
    active_input_end: Option<i64>,
    consumed_scroll_epoch: u64,
    consumed_generation: u64,
    consumed_discarded_wraps: u64,
    pending_scroll_rows: u64,
}

impl ScreenLineState {
    #[inline]
    fn logical_line(&self, line: Line) -> i64 {
        i64::from(line.0).saturating_add(self.logical_origin)
    }

    /// Metadata for one logical line, resolving flood lane entries.
    ///
    /// Revisions are allocated monotonically, so when a line is present in both
    /// stores the higher revision is the newer stamp and wins. Flood rows append
    /// to the lane without probing the tree, so a stale tree entry for the same
    /// logical line must never shadow the fresh lane entry.
    fn metadata_view(&self, logical_line: i64) -> Option<LineMetadata> {
        let tree = self.metadata.get(&logical_line);
        let lane = self
            .flood_metadata
            .binary_search_by_key(&logical_line, |(line, _)| *line)
            .ok()
            .map(|index| &self.flood_metadata[index].1);
        match (tree, lane) {
            (Some(tree), Some(lane)) => {
                let tree_revision = tree.revision.unwrap_or(0);
                let lane_revision = lane.revision.unwrap_or(0);
                Some(if lane_revision > tree_revision {
                    lane.clone()
                } else {
                    tree.clone()
                })
            }
            (Some(tree), None) => Some(tree.clone()),
            (None, Some(lane)) => Some(lane.clone()),
            (None, None) => None,
        }
    }

    #[inline]
    fn flood_metadata_len(&self) -> usize {
        self.flood_metadata.len()
    }

    #[inline]
    fn metadata_revision(metadata: &LineMetadata) -> u64 {
        metadata.revision.unwrap_or(0)
    }

    fn clear_metadata(&mut self) {
        self.metadata.clear();
        self.flood_metadata.clear();
    }

    /// Fold every flood lane entry into the metadata tree.
    fn drain_flood_metadata(&mut self) {
        if self.flood_metadata.is_empty() {
            return;
        }
        for (line, metadata) in std::mem::take(&mut self.flood_metadata) {
            let replace = self.metadata.get(&line).is_none_or(|current| {
                Self::metadata_revision(&metadata) > Self::metadata_revision(current)
            });
            if replace {
                self.metadata.insert(line, metadata);
            }
        }
    }

    /// Mutable metadata for one logical line, promoting a flood lane entry into
    /// the tree so later readers keep the values it already carried.
    fn metadata_entry(&mut self, logical_line: i64) -> &mut LineMetadata {
        let lane = self
            .flood_metadata
            .binary_search_by_key(&logical_line, |(line, _)| *line)
            .ok()
            .and_then(|index| self.flood_metadata.remove(index))
            .map(|(_, metadata)| metadata);
        if let Some(metadata) = lane {
            let replace = self.metadata.get(&logical_line).is_none_or(|current| {
                Self::metadata_revision(&metadata) > Self::metadata_revision(current)
            });
            if replace {
                self.metadata.insert(logical_line, metadata);
            }
        }
        self.metadata.entry(logical_line).or_default()
    }

    fn retain_physical_range(&mut self, topmost: Line, bottommost: Line) -> usize {
        let first = self.logical_line(topmost);
        let last = self.logical_line(bottommost);
        self.line_numbers.retain_from(first);
        self.command_blocks.retain(first, last);
        if self.inference.as_ref().is_some_and(|pending| {
            !(first..=last).contains(&pending.submission.anchor.logical_line)
        }) {
            // History trimming may happen without another output chunk to drive
            // inference; release its zeroizing submission buffer immediately.
            self.inference = None;
        }
        let before = self
            .metadata
            .len()
            .saturating_add(self.flood_metadata_len());
        let mut retained = self.metadata.split_off(&first);
        if let Some(after_last) = last.checked_add(1) {
            let _ = retained.split_off(&after_last);
        }
        self.metadata = retained;
        while self
            .flood_metadata
            .front()
            .is_some_and(|(line, _)| *line < first)
        {
            self.flood_metadata.pop_front();
        }
        let after_last = last.saturating_add(1);
        while self
            .flood_metadata
            .back()
            .is_some_and(|(line, _)| *line >= after_last)
        {
            self.flood_metadata.pop_back();
        }
        if self.input_anchor.is_some_and(|anchor| {
            anchor.line_id.logical_line < first || anchor.line_id.logical_line > last
        }) {
            self.input_anchor = None;
        }
        match (self.active_input_start, self.active_input_end) {
            (Some(start), Some(end)) if start <= end => {
                let retained_start = start.max(first);
                let retained_end = end.min(last);
                if retained_start <= retained_end {
                    self.active_input_start = Some(retained_start);
                    self.active_input_end = Some(retained_end);
                } else {
                    self.active_input_start = None;
                    self.input_anchor = None;
                    self.active_input_end = None;
                }
            }
            (None, None) => {}
            _ => {
                self.active_input_start = None;
                self.input_anchor = None;
                self.active_input_end = None;
            }
        }
        before.saturating_sub(
            self.metadata
                .len()
                .saturating_add(self.flood_metadata_len()),
        )
    }

    fn shell_input_kind(&self, logical_line: Option<i64>) -> Option<ShellInputLineKind> {
        let logical_line = logical_line?;
        if self
            .active_input_start
            .zip(self.active_input_end.or(self.active_input_start))
            .is_some_and(|(start, end)| logical_line >= start && logical_line <= end)
        {
            return Some(ShellInputLineKind::Active);
        }
        self.metadata_view(logical_line)
            .as_ref()
            .is_some_and(|metadata| metadata.shell_input)
            .then_some(ShellInputLineKind::Submitted)
    }
}

pub struct TerminalCore {
    pending_local_blocks: std::collections::VecDeque<String>,
    local_progress: local_progress::LocalProgressState,
    #[cfg(feature = "benchmark")]
    benchmark_counts: (u64, u64),
    parser: ansi::Processor,
    synchronized_output: synchronized_output::SynchronizedOutput,
    file_context_filter: nyaterm_core::terminal::file_context::filter::FileContextFilter,
    scroll_region_tracker: scroll_region::ScrollRegionTracker,
    term: Term<NyaTermEventProxy>,
    term_config: Config,
    color_palette: TerminalColorPalette,
    proxy: NyaTermEventProxy,
    sidecar: NyaTermSidecar,
    /// Parser position mirrored for the plain-text bulk write path.
    plain_stream: plain_text::PlainTextStream,
    /// Whether any cell of either grid may hold a wide glyph.
    ///
    /// The bulk path draws whole runs of ASCII without the per-cell wide-glyph
    /// check, which is only safe while no wide glyph exists anywhere: set once
    /// the parser is handed non-ASCII bytes, and never cleared (a stale `true`
    /// only costs the check, never correctness).
    grid_may_hold_wide_cells: bool,
    /// Set by a resize so the next stamp pass does not treat reflow as a flood.
    suppress_flood_stamp: bool,
    pending_effects: TerminalEffects,
    primary_lines: ScreenLineState,
    alternate_lines: ScreenLineState,
    consumed_reset_generation: u64,
    presentation_alternate: bool,
    next_line_revision: u64,
    snapshot_row_cache: Mutex<TerminalSnapshotRowCache>,
    search_cache: Mutex<TerminalSearchCache>,
    last_damage_summary: TerminalDamageSummary,
    collapsed_commands: std::collections::BTreeSet<command_blocks::CommandBlockId>,
    logical_line_snapshots: bool,
    logical_line_index: logical_lines::LogicalLineIndexCache,
    rows: usize,
    cols: usize,
    /// User-requested scrollback rows before applying the width-dependent
    /// memory budget. Keep this separate so narrowing a previously wide
    /// terminal can restore the requested history capacity.
    scrollback_requested_limit: usize,
    scrollback_limit: usize,
    /// Host cell pixel size used for CSI 14/16 size replies.
    cell_width_px: u16,
    cell_height_px: u16,
    graphics_ingress: GraphicsIngress,
    graphics: TerminalGraphicsState,
    /// Charset for session I/O (UTF-8 / GBK / …). Graphics stay on raw bytes.
    session_encoding: SessionEncoding,
    #[cfg(test)]
    last_signature_scan_count: usize,
    #[cfg(test)]
    inference_cells_visited: usize,
    #[cfg(test)]
    last_metadata_prune_count: usize,
    #[cfg(test)]
    last_shell_input_commit_count: usize,
}

pub type TerminalScreen = TerminalCore;

/// Stateful text decoder for session output consumers that need the same
/// charset/graphics boundary behavior as [`TerminalCore`] without mutating it.
#[derive(Debug)]
pub struct TerminalOutputDecoder {
    graphics_ingress: GraphicsIngress,
    session_encoding: SessionEncoding,
}

impl Default for TerminalOutputDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalOutputDecoder {
    pub fn new() -> Self {
        Self {
            graphics_ingress: GraphicsIngress::new(),
            session_encoding: SessionEncoding::default(),
        }
    }

    pub fn set_encoding(
        &mut self,
        label: &str,
    ) -> Result<(), nyaterm_core::character_encoding::EncodingError> {
        let next = SessionEncoding::from_label(label)?;
        if self.session_encoding.label() == next.label() {
            return Ok(());
        }
        self.session_encoding = next;
        self.graphics_ingress = GraphicsIngress::new();
        Ok(())
    }

    pub fn encoding_label(&self) -> &str {
        self.session_encoding.label()
    }

    pub fn reset_decoder(&mut self) {
        self.graphics_ingress = GraphicsIngress::new();
        self.session_encoding.reset_decoder();
    }

    /// Decode terminal-text segments to text, skipping graphics payloads.
    pub fn decode_output_text(&mut self, bytes: &[u8]) -> String {
        let mut out = String::new();
        self.graphics_ingress.advance_with(
            bytes,
            |data| out.push_str(&self.session_encoding.decode_output_text(data)),
            |_| {},
        );
        out
    }

    /// Decode terminal-text segments, keeping only the last `max_bytes` of text.
    ///
    /// The whole input still flows through the graphics ingress and the charset
    /// decoder, so their streaming state stays exact — only the *result* is
    /// capped. Callers that want a visible-output tail get to skip
    /// materialising a whole multi-hundred-kilobyte burst just to drain 7/8 of
    /// it back off again.
    pub fn decode_output_text_tail(&mut self, bytes: &[u8], max_bytes: usize) -> String {
        let mut out = String::new();
        self.graphics_ingress.advance_with(
            bytes,
            |data| {
                let decoded = self.session_encoding.decode_output_bytes(data);
                out.push_str(&String::from_utf8_lossy(utf8_tail_bytes(
                    &decoded, max_bytes,
                )));
                truncate_text_to_tail(&mut out, max_bytes);
            },
            |_| {},
        );
        out
    }

    /// Decode terminal-text segments to UTF-8 bytes, skipping graphics payloads.
    pub fn decode_output_chunk(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.decode_output_text(bytes).into_bytes()
    }
}

/// The last `max_bytes` of `text`, snapped forward to a character boundary.
fn utf8_tail_bytes(text: &[u8], max_bytes: usize) -> &[u8] {
    if text.len() <= max_bytes {
        return text;
    }
    let mut start = text.len() - max_bytes;
    // Continuation bytes are 0b10xx_xxxx: walk off the middle of a character.
    while start < text.len() && text[start] & 0xc0 == 0x80 {
        start += 1;
    }
    &text[start..]
}

/// Drop leading characters until `text` fits in `max_bytes`.
fn truncate_text_to_tail(text: &mut String, max_bytes: usize) {
    if text.len() <= max_bytes {
        return;
    }
    let min_start = text.len() - max_bytes;
    let cut = text
        .char_indices()
        .find_map(|(index, _)| (index >= min_start).then_some(index))
        .unwrap_or(text.len());
    text.drain(..cut);
}

impl Default for TerminalCore {
    fn default() -> Self {
        Self::new(DEFAULT_COLS, DEFAULT_ROWS)
    }
}

impl TerminalCore {
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: 5_000,
            kitty_keyboard: true,
            // Allow remote OSC 52 copy and paste; host applies size limits on store.
            osc52: alacritty_terminal::term::Osc52::CopyPaste,
            ..Config::default()
        };
        Self::new_with_config(cols, rows, config)
    }

    fn new_with_config(cols: u16, rows: u16, mut config: Config) -> Self {
        let cols = usize::from(cols).max(1);
        let rows = usize::from(rows).max(1);
        let scrollback_requested_limit = config.scrolling_history;
        let proxy = NyaTermEventProxy::default();
        let size = TermSize { cols, rows };
        let scrollback_limit =
            Self::scrollback_rows_for_budget_for_columns(cols, config.scrolling_history);
        config.scrolling_history = scrollback_limit;
        let mut term = Term::new(config.clone(), &size, proxy.clone());
        term.set_presentation_tracking(true);
        let primary_lines = ScreenLineState {
            epoch: term.primary_screen_generation(),
            consumed_scroll_epoch: term.primary_grid_scroll_epoch(),
            consumed_generation: term.primary_screen_generation(),
            ..ScreenLineState::default()
        };
        let alternate_lines = ScreenLineState {
            epoch: term.alternate_screen_generation(),
            consumed_scroll_epoch: term.alternate_grid_scroll_epoch(),
            consumed_generation: term.alternate_screen_generation(),
            ..ScreenLineState::default()
        };
        let consumed_reset_generation = term.reset_generation();
        Self {
            parser: ansi::Processor::new(),
            local_progress: Default::default(),
            pending_local_blocks: Default::default(),
            synchronized_output: Default::default(),
            file_context_filter: Default::default(),
            #[cfg(feature = "benchmark")]
            benchmark_counts: (0, 0),
            scroll_region_tracker: scroll_region::ScrollRegionTracker::new(rows),
            term,
            term_config: config,
            color_palette: TerminalColorPalette::default(),
            proxy,
            sidecar: NyaTermSidecar::default(),
            plain_stream: plain_text::PlainTextStream::default(),
            grid_may_hold_wide_cells: false,
            suppress_flood_stamp: false,
            pending_effects: TerminalEffects::default(),
            primary_lines,
            alternate_lines,
            consumed_reset_generation,
            presentation_alternate: false,
            next_line_revision: 1,
            snapshot_row_cache: Mutex::new(TerminalSnapshotRowCache::default()),
            search_cache: Mutex::new(TerminalSearchCache::default()),
            last_damage_summary: TerminalDamageSummary::default(),
            collapsed_commands: Default::default(),
            logical_line_snapshots: false,
            logical_line_index: logical_lines::LogicalLineIndexCache::default(),
            rows,
            cols,
            scrollback_requested_limit,
            scrollback_limit,
            cell_width_px: 9,
            cell_height_px: 18,
            graphics_ingress: GraphicsIngress::new(),
            graphics: TerminalGraphicsState::default(),
            session_encoding: SessionEncoding::default(),
            #[cfg(test)]
            last_signature_scan_count: 0,
            #[cfg(test)]
            inference_cells_visited: 0,
            #[cfg(test)]
            last_metadata_prune_count: 0,
            #[cfg(test)]
            last_shell_input_commit_count: 0,
        }
    }

    /// Set the host palette used when answering OSC 4/10/11/12 color queries.
    /// This leaves program-set OSC overrides and the terminal grid unchanged.
    pub fn set_color_palette(&mut self, palette: TerminalColorPalette) {
        self.color_palette = palette;
    }

    pub fn color_palette(&self) -> TerminalColorPalette {
        self.color_palette
    }

    /// Ignore parsed requests to enter the alternate screen, preserving the byte stream.
    /// Existing alternate-screen applications can still exit normally. This host
    /// policy survives terminal resets and does not itself change the active screen.
    pub fn set_ignore_alternate_screen(&mut self, enabled: bool) {
        self.term.set_ignore_alternate_screen(enabled);
    }

    pub fn ignores_alternate_screen(&self) -> bool {
        self.term.ignores_alternate_screen()
    }

    /// Enable richer frames without changing the protocol grid or VT modes.
    pub fn set_logical_line_snapshots(&mut self, enabled: bool) {
        if self.logical_line_snapshots == enabled {
            return;
        }
        self.logical_line_snapshots = enabled;
        self.logical_line_index = logical_lines::LogicalLineIndexCache::default();
        if enabled {
            self.refresh_logical_line_index();
        }
    }

    fn refresh_logical_line_index(&mut self) {
        if !self.logical_line_snapshots {
            return;
        }
        let history = self.history_state();
        let origin = self.active_line_state().logical_origin;
        let term = &self.term;
        let last_col = Column(self.cols - 1);
        self.logical_line_index
            .update(history, origin, &self.last_damage_summary.lines, |line| {
                let cell = &term.grid()[Line(line)][last_col];
                (
                    cell.flags.contains(Flags::WRAPLINE),
                    cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER),
                )
            });
    }

    fn command_block_display_supported(&self) -> bool {
        !self
            .term
            .mode()
            .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
            && self.scroll_region() == (0, self.rows.saturating_sub(1))
    }

    /// Coordinate-sensitive protocols and graphics retain the standard grid.
    pub fn logical_line_display_supported(&self) -> bool {
        !self.term.mode().intersects(
            TermMode::ALT_SCREEN
                | TermMode::MOUSE_MODE
                | TermMode::APP_CURSOR
                | TermMode::APP_KEYPAD
                | TermMode::KITTY_KEYBOARD_PROTOCOL,
        ) && self.scroll_region() == (0, self.rows.saturating_sub(1))
            && !self
                .graphics
                .has_placements_for_screen(self.active_graphics_screen())
    }

    pub fn set_cell_metrics(&mut self, cell_width_px: u16, cell_height_px: u16) {
        self.cell_width_px = cell_width_px.max(1);
        self.cell_height_px = cell_height_px.max(1);
    }

    pub fn cell_metrics(&self) -> (u16, u16) {
        (self.cell_width_px, self.cell_height_px)
    }

    pub fn focus_reporting(&self) -> bool {
        self.term.mode().contains(TermMode::FOCUS_IN_OUT)
    }

    /// CSI sequences for DECSET 1004 focus reporting.
    pub fn encode_focus_report(focused: bool) -> Vec<u8> {
        if focused {
            b"\x1b[I".to_vec()
        } else {
            b"\x1b[O".to_vec()
        }
    }

    fn resize_grid(&mut self, cols: u16, rows: u16) {
        let old_cols = self.cols;
        let old_rows = self.rows;
        let next_cols = usize::from(cols).max(1);
        let next_rows = usize::from(rows).max(1);
        if next_cols == old_cols && next_rows == old_rows {
            return;
        }
        self.finish_synchronized_output();
        // Reflow reads and rewrites metadata by logical line, so the flood lane
        // must be folded into the tree before coordinates move.
        self.primary_lines.drain_flood_metadata();
        self.alternate_lines.drain_flood_metadata();
        let cols_changed = old_cols != next_cols;
        // Growing the viewport moves retained rows *down* in Alacritty grid
        // coordinates (`grow_lines` pulls history rows into the taller view)
        // without advancing the scroll epoch, so logical identities must be
        // corrected below. Shrinking is already compensated by the epoch.
        let rows_added = next_rows.saturating_sub(old_rows);
        let timestamps = cols_changed
            .then(|| reflow_timestamps::capture(self.term.primary_grid(), &self.primary_lines));
        let command_anchors = if cols_changed {
            self.primary_lines
                .metadata
                .iter()
                .filter_map(|(line, metadata)| metadata.command_anchor.then_some(*line))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let navigation =
            cols_changed.then(|| std::mem::take(&mut self.primary_lines.command_navigation));
        let pending_prompt = self.primary_lines.pending_command_prompt;
        let blocks_before_reflow =
            cols_changed.then(|| std::mem::take(&mut self.primary_lines.command_blocks));
        let inference_before_reflow = cols_changed
            .then(|| self.primary_lines.inference.take())
            .flatten();
        // A width reflow rewrites grid coordinates arbitrarily and rebuilds the
        // numbering indices, so remember the cursor's pinned number to re-anchor
        // it afterwards. Row-only growth keeps logical identities instead (see
        // `rows_added` below) and needs no number anchor.
        let active_anchor = cols_changed
            .then(|| {
                self.active_line_state().line_numbers.pinned_number(
                    self.active_line_state()
                        .logical_line(self.term.grid().cursor.point.line),
                )
            })
            .flatten();
        if let Some(anchor) = active_anchor {
            self.active_line_state_mut().reflow_number_anchor = Some(anchor);
        }
        if self.cols != next_cols || self.rows != next_rows {
            self.primary_lines.input_anchor = None;
            self.alternate_lines.input_anchor = None;
        }
        self.cols = next_cols;
        self.rows = next_rows;
        let size = TermSize {
            cols: self.cols,
            rows: self.rows,
        };
        if cols_changed {
            // Both grids reflow, so the inactive screen's rows move too.
            // Remember its cursor's pinned number so its origin can be
            // re-anchored when that screen becomes active again. Keep an
            // existing anchor when the cursor is unknown or unnumbered.
            let inactive = if self.alternate_screen() {
                &mut self.primary_lines
            } else {
                &mut self.alternate_lines
            };
            if let Some(cursor) = inactive.last_cursor_line
                && let Some(anchor) = inactive.line_numbers.pinned_number(cursor)
            {
                inactive.reflow_number_anchor = Some(anchor);
            }
        }
        self.term.resize(size);
        if cols_changed {
            let limit = Self::scrollback_rows_for_budget_for_columns(
                self.cols,
                self.scrollback_requested_limit,
            );
            if limit != self.scrollback_limit {
                self.scrollback_limit = limit;
                self.term_config.scrolling_history = limit;
                self.term.set_options(self.term_config.clone());
                let _ = self.proxy.drain();
            }
        }
        // A reflow or row-count change moves rows and marks everything damaged,
        // which looks exactly like a flood chunk but must keep the timestamps
        // rows already carry.
        self.suppress_flood_stamp = true;
        if old_cols != self.cols || old_rows != self.rows {
            self.scroll_region_tracker.resize(self.rows);
        }
        self.sync_presentation_state();
        if rows_added > 0 {
            // Row-count growth shifts every retained row by `rows_added` grid
            // lines (and advances the scroll epoch by the rows that were not
            // pulled from history), while the scroll epoch stays put when
            // history covers the growth. Absorb that displacement into
            // `logical_origin` so logical identities (and therefore the wrap
            // index, metadata keys, and absolute gutter numbers) stay fixed.
            //
            // This must also run when the columns changed: the initial
            // viewport resize happens before any output exists, so there is
            // no pinned cursor anchor to re-anchor numbering. Without this
            // compensation the empty rows Alacritty creates and immediately
            // discards during `grow_lines` advanced the scroll epoch and made
            // a brand-new session start at `rows_added + 1` instead of 1.
            let shift = rows_added as i64;
            self.primary_lines.logical_origin -= shift;
            self.alternate_lines.logical_origin -= shift;
        }
        if self.cols != old_cols {
            self.primary_lines.clear_metadata();
            self.alternate_lines.clear_metadata();
            // Width reflow rewrites grid coordinates (reflow scrolling does
            // not advance the scroll epoch), so the wrap index and numbering
            // origin must be rebuilt from scratch. Numbering continuity is
            // restored from the pinned cursor anchor in
            // `initialize_line_numbers`; per-row captured display numbers only
            // rebuild `clear_line_origin` below.
            self.primary_lines.line_numbers = Default::default();
            self.alternate_lines.line_numbers = Default::default();
            self.primary_lines.clear_line_origin = None;
            self.alternate_lines.clear_line_origin = None;
            self.primary_lines.last_cursor_line = None;
            self.alternate_lines.last_cursor_line = None;
            self.primary_lines.command_navigation = Default::default();
            self.alternate_lines.command_navigation = Default::default();
            self.primary_lines.pending_command_prompt = None;
            self.alternate_lines.pending_command_prompt = None;
            self.primary_lines.active_input_start = None;
            self.primary_lines.input_anchor = None;
            self.primary_lines.active_input_end = None;
            self.alternate_lines.active_input_start = None;
            self.alternate_lines.input_anchor = None;
            self.alternate_lines.active_input_end = None;
            self.primary_lines.epoch = self.primary_lines.epoch.saturating_add(1);
            self.alternate_lines.epoch = self.alternate_lines.epoch.saturating_add(1);
            self.graphics.clear_screen(GraphicsScreenKind::Primary);
            self.graphics.clear_screen(GraphicsScreenKind::Alternate);
            self.clear_snapshot_row_cache();
            // The width reflow above rebuilt both numbering indices. Re-arm
            // the active screen's anchor for `initialize_line_numbers`, which
            // runs below or when this screen becomes active again.
            if let Some(anchor) = active_anchor {
                self.active_line_state_mut().reflow_number_anchor = Some(anchor);
            }
        }
        if let Some(timestamps) = timestamps {
            // Width reflow changes wrap positions throughout retained history.
            if !self.alternate_screen() {
                self.initialize_line_numbers();
            }
            let restored = reflow_timestamps::restore(self.term.primary_grid(), timestamps);
            let remap = |line: i64| {
                restored
                    .points
                    .get(&line)
                    .map(|line| self.primary_lines.logical_line(*line))
            };
            let mapped_anchors = command_anchors
                .into_iter()
                .filter_map(&remap)
                .collect::<Vec<_>>();
            let navigation = navigation.unwrap_or_default();
            let mapped_position = navigation.position.and_then(remap);
            let mapped_selection = navigation
                .selection
                .and_then(|(start, end)| Some((remap(start)?, remap(end)?)));
            let mapped_prompt = pending_prompt.and_then(remap);
            let mut blocks = blocks_before_reflow.unwrap_or_default();
            blocks.entries.retain_mut(|block| {
                let Some(start) = remap(block.start) else {
                    return false;
                };
                let output = block.output.and_then(remap);
                let end = block.end.and_then(|end| {
                    remap(end).or_else(|| {
                        let mut line = *restored.points.get(&(end - 1))?;
                        while line < self.term.primary_grid().bottommost_line()
                            && self.term.primary_grid()[line][Column(self.cols - 1)]
                                .flags
                                .contains(Flags::WRAPLINE)
                        {
                            line += 1;
                        }
                        Some(self.primary_lines.logical_line(line) + 1)
                    })
                });
                if block.output.is_some() && output.is_none()
                    || block.end.is_some() && end.is_none()
                {
                    return false;
                }
                block.start = start;
                block.output = output;
                block.end = end;
                true
            });
            let mapped_inference = inference_before_reflow.and_then(|mut pending| {
                pending.submission.anchor.logical_line =
                    remap(pending.submission.anchor.logical_line)?;
                pending.submission.anchor.epoch = self.primary_lines.epoch;
                pending.output = match pending.output {
                    Some(output) => Some(remap(output)?),
                    None => None,
                };
                pending.return_prompt = match pending.return_prompt {
                    Some(prompt) => Some(remap(prompt)?),
                    None => None,
                };
                pending.invalidate_cache();
                Some(pending)
            });
            self.primary_lines.command_blocks = blocks;
            self.primary_lines.inference = mapped_inference;
            self.primary_lines.command_navigation.revision = navigation.revision.wrapping_add(1);
            self.primary_lines.command_navigation.position = mapped_position;
            self.primary_lines.command_navigation.selection = mapped_selection;
            self.primary_lines.pending_command_prompt = mapped_prompt;
            for (line, metadata) in restored.rows {
                let signature = grid_line_signature(self.term.primary_grid(), line, self.cols);
                let revision = self.allocate_line_revision();
                let logical_line = self.primary_lines.logical_line(line);
                self.primary_lines.metadata.insert(
                    logical_line,
                    LineMetadata {
                        timestamp_ms: metadata.timestamp_ms,
                        cleared: metadata.cleared,
                        inferred_input: metadata.inferred_input,
                        signature: Some(signature),
                        revision: Some(revision),
                        ..LineMetadata::default()
                    },
                );
                if let Some(number) = metadata.display_line_number {
                    let origin = logical_line.saturating_sub(number.saturating_sub(1) as i64);
                    let state = &mut self.primary_lines;
                    state.clear_line_origin = Some(
                        state
                            .clear_line_origin
                            .map_or(origin, |old| old.min(origin)),
                    );
                }
            }
            for line in mapped_anchors {
                self.primary_lines
                    .metadata
                    .entry(line)
                    .or_default()
                    .command_anchor = true;
            }
        }
        self.stamp_changed_lines();
    }

    /// Upper bound on the memory the scrollback ring may keep resident.
    ///
    /// Every retained line costs one full grid row, so a line count alone lets a wide terminal
    /// pin gigabytes and keeps the ring growing (fresh buffer per line) through the whole flood.
    /// Bounding the bytes keeps retention bounded and lets the ring reach its reuse steady state
    /// early, which is worth more than twice the throughput on plain-text floods.
    pub(crate) const SCROLLBACK_MEMORY_BUDGET: usize = 256 * 1024 * 1024;

    /// Retained rows allowed by [`Self::SCROLLBACK_MEMORY_BUDGET`] for the current width.
    fn scrollback_rows_for_budget_for_columns(columns: usize, requested: usize) -> usize {
        let row_cost =
            columns.saturating_mul(std::mem::size_of::<alacritty_terminal::term::cell::Cell>());
        if row_cost == 0 {
            return requested;
        }

        let budget_rows = Self::SCROLLBACK_MEMORY_BUDGET / row_cost;
        requested.min(budget_rows)
    }

    fn scrollback_rows_for_budget(&self, requested: usize) -> usize {
        Self::scrollback_rows_for_budget_for_columns(self.term.columns(), requested)
    }

    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_requested_limit = limit;
        let limit = self.scrollback_rows_for_budget(limit);
        if self.scrollback_limit == limit {
            return;
        }
        self.drain_alacritty_events();
        self.scrollback_limit = limit;
        self.term_config.scrolling_history = limit;
        self.term.set_options(self.term_config.clone());
        // `set_options` re-emits the current title/reset-title as a config update
        // side effect; do not surface that as terminal output state.
        let _ = self.proxy.drain();
        self.sync_presentation_state();
        self.retain_active_presentation_range();
        self.refresh_logical_line_index();
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn scrollback_len(&self) -> usize {
        if self.alternate_screen() {
            0
        } else {
            self.term.grid().history_size().min(self.scrollback_limit)
        }
    }

    pub fn bracketed_paste(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn mouse_reporting(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub fn mouse_utf8(&self) -> bool {
        self.term.mode().contains(TermMode::UTF8_MOUSE)
    }

    pub fn mouse_sgr(&self) -> bool {
        self.term.mode().contains(TermMode::SGR_MOUSE)
    }

    pub fn mouse_drag_reporting(&self) -> bool {
        self.term
            .mode()
            .intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
    }

    pub fn mouse_motion_reporting(&self) -> bool {
        self.term.mode().contains(TermMode::MOUSE_MOTION)
    }

    /// DECCKM application cursor keys (DECSET 1).
    pub fn application_cursor_keys(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    /// DECKPAM application keypad (ESC =).
    pub fn application_keypad(&self) -> bool {
        self.term.mode().contains(TermMode::APP_KEYPAD)
    }

    /// Kitty keyboard protocol disambiguate mode (`CSI = 1 u` / stack modes).
    pub fn kitty_keyboard_disambiguate(&self) -> bool {
        self.term.mode().contains(TermMode::DISAMBIGUATE_ESC_CODES)
    }

    /// Kitty keyboard protocol event-type reporting (`CSI = 2 u` bit).
    pub fn kitty_keyboard_report_event_types(&self) -> bool {
        self.term.mode().contains(TermMode::REPORT_EVENT_TYPES)
    }

    /// Kitty keyboard protocol alternate-key reporting (`CSI = 4 u` bit).
    pub fn kitty_keyboard_report_alternate_keys(&self) -> bool {
        self.term.mode().contains(TermMode::REPORT_ALTERNATE_KEYS)
    }

    /// Kitty keyboard protocol "all keys as escape codes" mode (`CSI = 8 u` bit).
    pub fn kitty_keyboard_report_all_keys_as_esc(&self) -> bool {
        self.term.mode().contains(TermMode::REPORT_ALL_KEYS_AS_ESC)
    }

    /// Kitty keyboard protocol associated-text reporting (`CSI = 16 u` bit).
    pub fn kitty_keyboard_report_associated_text(&self) -> bool {
        self.term.mode().contains(TermMode::REPORT_ASSOCIATED_TEXT)
    }

    /// Alternate scroll: wheel sends cursor keys on the alt screen (DECSET 1007).
    pub fn alternate_scroll(&self) -> bool {
        self.term.mode().contains(TermMode::ALTERNATE_SCROLL)
    }

    /// Encode xterm alternate-screen wheel emulation for this terminal state.
    ///
    /// The payload is emitted only when the terminal is in the alternate screen,
    /// DECSET 1007 alternate-scroll is enabled, mouse reporting is off, and the
    /// wheel delta is nonzero. The caller may send this to the PTY/SSH as input.
    pub fn alternate_scroll_payload(&self, delta_lines: i32) -> Option<Vec<u8>> {
        if delta_lines == 0
            || !self.alternate_screen()
            || !self.alternate_scroll()
            || self.mouse_reporting()
        {
            return None;
        }
        let up = delta_lines > 0;
        let unit = alternate_scroll_key_bytes(up, self.application_cursor_keys());
        let steps = delta_lines.unsigned_abs().min(8) as usize;
        let mut payload = Vec::with_capacity(unit.len() * steps);
        for _ in 0..steps {
            payload.extend_from_slice(&unit);
        }
        Some(payload)
    }

    pub fn alternate_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Detects transitions even when one input chunk both enters and leaves the
    /// alternate screen. Continuous automation cannot treat that as plain text.
    pub fn alternate_screen_generation(&self) -> u64 {
        self.term.alternate_screen_generation()
    }

    pub fn scroll_region(&self) -> (usize, usize) {
        self.scroll_region_tracker.bounds()
    }

    pub fn origin_mode(&self) -> bool {
        self.term.mode().contains(TermMode::ORIGIN)
    }

    pub fn take_visual_bell(&mut self) -> bool {
        self.drain_alacritty_events();
        let pending = self.pending_effects.bell;
        self.pending_effects.bell = false;
        pending
    }

    pub fn window_title(&self) -> Option<&str> {
        self.sidecar.window_title.as_deref()
    }

    pub fn take_window_title(&mut self) -> Option<String> {
        self.drain_alacritty_events();
        self.pending_effects.title.take()
    }

    pub fn shell_integration_enabled(&self) -> bool {
        self.sidecar.shell_integration_enabled
    }

    pub fn command_running(&self) -> bool {
        self.sidecar.command_running
    }

    pub fn take_shell_command_edges(&mut self) -> (bool, bool) {
        let started = self.sidecar.pending_command_started;
        let finished = self.sidecar.pending_command_finished;
        self.sidecar.pending_command_started = false;
        self.sidecar.pending_command_finished = false;
        (started, finished)
    }

    pub fn cwd(&self) -> Option<&str> {
        self.sidecar.cwd.as_deref()
    }

    pub fn take_cwd(&mut self) -> Option<String> {
        self.sidecar.pending_cwd.take()
    }

    pub fn take_effects(&mut self) -> TerminalEffects {
        self.drain_alacritty_events();
        self.pending_effects
            .shell_lifecycle
            .append(&mut self.sidecar.pending_lifecycle);
        let effects = std::mem::take(&mut self.pending_effects);
        self.sidecar.pending_cwd = None;
        self.sidecar.pending_command_started = false;
        self.sidecar.pending_command_finished = false;
        effects
    }

    /// Reset stream parser state after an upstream byte discontinuity.
    ///
    /// This keeps a newly fed tail from being interpreted as the continuation of
    /// a skipped UTF-8/charset, ANSI, OSC, or graphics payload.
    pub fn reset_stream_state(&mut self) {
        self.cancel_command_inference();
        self.synchronized_output = Default::default();
        self.parser = ansi::Processor::new();
        self.scroll_region_tracker.reset_stream();
        self.graphics_ingress = GraphicsIngress::new();
        self.session_encoding.reset_decoder();
        self.sidecar.osc = None;
        self.sidecar.escaped = false;
        self.sidecar.clear_scrollback_parser = Parser::new();
    }

    /// Reset connection-local input protocols without clearing either screen or history.
    /// Byte discontinuities within a connection must only use `reset_stream_state`.
    pub fn reset_session_input_protocols(&mut self) {
        self.pending_local_blocks.clear();
        self.drain_alacritty_events();
        for mode in [
            NamedPrivateMode::CursorKeys,
            NamedPrivateMode::ReportMouseClicks,
            NamedPrivateMode::ReportCellMouseMotion,
            NamedPrivateMode::ReportAllMouseMotion,
            NamedPrivateMode::ReportFocusInOut,
            NamedPrivateMode::BracketedPaste,
            NamedPrivateMode::SgrMouse,
            NamedPrivateMode::Utf8Mouse,
        ] {
            self.term.unset_private_mode(ansi::PrivateMode::Named(mode));
        }
        self.term.unset_keypad_application_mode();
        self.term
            .set_private_mode(ansi::PrivateMode::Named(NamedPrivateMode::AlternateScroll));

        // The pinned Alacritty API clears both screens' Kitty mode stacks when
        // this option changes. Restore the option so the next TUI can negotiate
        // the protocol normally; clearing only the current flags leaves stacks
        // that can reactivate the old connection's modes on pop or screen swap.
        if self.term_config.kitty_keyboard {
            let mut config = self.term_config.clone();
            config.kitty_keyboard = false;
            self.term.set_options(config);
            self.term.set_options(self.term_config.clone());
        }
        // Config changes re-emit the old title; this is not new remote output.
        let _ = self.proxy.drain();
    }

    /// Reconnect-only repair: leave the alternate screen (DECSET 1049) and
    /// restore shell-default presentation modes when an interrupted stream
    /// dropped before a TUI/tmux could send its cleanup sequences.
    ///
    /// A clean tmux/TUI exit sends `CSI ? 1049 l`, resets `DECSTBM` scroll
    /// margins (`CSI r`), and restores cursor visibility (`CSI ? 25 h`), but a
    /// network drop loses those sequences. Without resetting them, the
    /// reconnect reset would keep the alternate-screen presentation (so the
    /// wheel sends cursor keys instead of scrolling local history) or leave
    /// restricted scroll margins and a hidden cursor on the primary shell. A
    /// re-attached remote sends its own `CSI ? 1049 h` and TUI modes again;
    /// normal program exits keep their existing stream handling.
    pub fn restore_primary_screen_after_reconnect(&mut self) {
        let was_alternate = self.alternate_screen();
        self.drain_alacritty_events();
        // Clear origin mode first so any cursor restoration below uses full-
        // screen coordinates rather than stale DECSTBM margins.
        self.term
            .unset_private_mode(ansi::PrivateMode::Named(NamedPrivateMode::Origin));
        if was_alternate {
            // Reset DECSTBM while still on the alternate grid so its implicit
            // `goto(0, 0)` does not disturb the primary screen's cursor.
            self.term.set_scrolling_region(1, None);
            self.term.unset_private_mode(ansi::PrivateMode::Named(
                NamedPrivateMode::SwapScreenAndSetRestoreCursor,
            ));
        } else if self.scroll_region_tracker.bounds() != (0, self.rows.saturating_sub(1)) {
            let cursor = self.term.grid().cursor.point;
            self.term.set_scrolling_region(1, None);
            self.term.goto(cursor.line.0, cursor.column.0);
        }
        self.scroll_region_tracker.reset_region();
        for mode in [NamedPrivateMode::ShowCursor, NamedPrivateMode::LineWrap] {
            self.term.set_private_mode(ansi::PrivateMode::Named(mode));
        }
        for mode in [ansi::NamedMode::Insert, ansi::NamedMode::LineFeedNewLine] {
            self.term.unset_mode(ansi::Mode::Named(mode));
        }
        if was_alternate {
            self.sync_presentation_state();
        }
        let _ = self.proxy.drain();
    }

    pub fn total_rows(&self) -> usize {
        self.scrollback_len() + self.rows
    }

    pub fn clear(&mut self) {
        let next_epoch = self
            .primary_lines
            .epoch
            .max(self.alternate_lines.epoch)
            .saturating_add(1);
        let cols = self.cols as u16;
        let rows = self.rows as u16;
        let mut config = self.term_config.clone();
        config.scrolling_history = self.scrollback_requested_limit;
        let session_encoding = self.session_encoding.clone();
        let cell_metrics = (self.cell_width_px, self.cell_height_px);
        let logical_line_snapshots = self.logical_line_snapshots;
        let color_palette = self.color_palette;
        *self = Self::new_with_config(cols, rows, config);
        self.primary_lines.epoch = next_epoch;
        self.alternate_lines.epoch = next_epoch;
        self.session_encoding = session_encoding;
        self.color_palette = color_palette;
        self.set_cell_metrics(cell_metrics.0, cell_metrics.1);
        self.set_logical_line_snapshots(logical_line_snapshots);
    }

    /// Discard history and completed output while retaining the editable input rows.
    pub fn clear_except_input(&mut self) {
        self.suspend_local_progress();
        self.cancel_command_inference();
        self.active_line_state_mut().drain_flood_metadata();
        self.active_line_state_mut().command_blocks = Default::default();
        self.collapsed_commands.clear();
        self.active_line_state_mut().command_navigation = Default::default();
        self.active_line_state_mut().pending_command_prompt = None;
        for metadata in self.active_line_state_mut().metadata.values_mut() {
            metadata.command_anchor = false;
            metadata.inferred_input = false;
        }
        let cursor = self.term.renderable_content().cursor.point;
        let cursor_row = cursor.line.0.clamp(0, self.rows.saturating_sub(1) as i32) as usize;
        let state = self.active_line_state();
        let mut start = state
            .active_input_start
            .map(|line| line.saturating_sub(state.logical_origin))
            .filter(|line| *line >= 0 && *line <= cursor_row as i64)
            .map_or(cursor_row, |line| line as usize);
        let end = state
            .active_input_end
            .map(|line| line.saturating_sub(state.logical_origin))
            .filter(|line| *line >= cursor_row as i64)
            .map_or(cursor_row, |line| (line as usize).min(self.rows - 1));
        if state.active_input_start.is_none() {
            while start > 0
                && self.term.grid()[Line(start as i32 - 1)][Column(self.cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE)
            {
                start -= 1;
            }
        }

        // Clear through the terminal handler without changing the shell's
        // saved cursor slot or its origin/scroll-region modes.
        self.clear_scrollback();
        let cursor = self.term.grid().cursor.clone();
        for row in 0..self.rows {
            if row < start || row > end {
                self.term.grid_mut().cursor.point.line = Line(row as i32);
                ansi::Handler::clear_line(&mut self.term, ansi::LineClearMode::All);
            }
        }
        self.term.grid_mut().cursor = cursor;
        // The host shell owns physical cursor coordinates (especially CMD/ConPTY).
        // Keep input at its original rows rather than relocating it behind the host.
        self.drain_alacritty_events();
        self.sync_presentation_state();
        let origin = self.active_line_state().logical_origin;
        self.graphics.clear_screen(self.active_graphics_screen());
        self.clear_snapshot_row_cache();
        self.stamp_changed_lines();
        // Retain the cleared signatures so subsequent damage scans do not turn
        // erased rows into fresh output. A host rewrite restores normal metadata.
        for row in 0..self.rows {
            if row < start || row > end {
                let line = origin.saturating_add(row as i64);
                let signature = line_signature(&self.term, Line(row as i32), self.cols);
                let revision = self.allocate_line_revision();
                self.active_line_state_mut().metadata.insert(
                    line,
                    LineMetadata {
                        cleared: true,
                        signature: Some(signature),
                        revision: Some(revision),
                        ..LineMetadata::default()
                    },
                );
            }
        }
        self.active_line_state_mut().clear_line_origin = Some(origin.saturating_add(start as i64));
        self.active_line_state_mut()
            .line_numbers
            .start_at(origin.saturating_add(start as i64));
        self.retain_active_presentation_range();
    }

    /// Set session charset used for output decode and input encode.
    /// No-op when the resolved label is unchanged so multi-byte decoder state
    /// survives across output chunks.
    pub fn set_encoding(
        &mut self,
        label: &str,
    ) -> Result<(), nyaterm_core::character_encoding::EncodingError> {
        let next = SessionEncoding::from_label(label)?;
        if self.session_encoding.label() == next.label() {
            return Ok(());
        }
        self.finish_synchronized_output();
        self.session_encoding = next;
        self.graphics_ingress = GraphicsIngress::new();
        Ok(())
    }

    pub fn encoding_label(&self) -> &str {
        self.session_encoding.label()
    }

    /// Encode UTF-8 / ASCII input bytes for the session wire charset.
    pub fn encode_outgoing(
        &self,
        utf8_or_ascii: &[u8],
    ) -> Result<Vec<u8>, nyaterm_core::character_encoding::EncodingError> {
        self.session_encoding.encode_outgoing(utf8_or_ascii)
    }

    pub fn encode_outgoing_str(
        &self,
        text: &str,
    ) -> Result<Vec<u8>, nyaterm_core::character_encoding::EncodingError> {
        self.session_encoding.encode_str(text)
    }

    /// Cumulative parser synchronization batches and signature rows visited.
    /// Available only for the opt-in throughput harness; disabled in normal builds.
    #[cfg(feature = "benchmark")]
    pub fn benchmark_counts(&self) -> (u64, u64) {
        self.benchmark_counts
    }

    pub fn advance(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.suspend_local_progress();
        }
        let mut graphics_ingress = std::mem::take(&mut self.graphics_ingress);
        let mut synchronized_output = std::mem::take(&mut self.synchronized_output);
        graphics_ingress.advance_segments(bytes, |segment| match segment {
            GraphicsSegmentRef::Terminal(data) => {
                // Graphics retain their original bytes; the frame coordinator
                // observes only decoded text and already parsed graphics events.
                let data = self.session_encoding.decode_output_bytes(data);
                synchronized_output.advance(GraphicsSegmentRef::Terminal(&data), |output| {
                    self.apply_synchronized_output(output);
                });
            }
            GraphicsSegmentRef::Event(event) => {
                synchronized_output.advance(GraphicsSegmentRef::Event(event), |output| {
                    self.apply_synchronized_output(output);
                });
            }
        });
        self.graphics_ingress = graphics_ingress;
        self.synchronized_output = synchronized_output;
    }

    fn apply_synchronized_output(&mut self, output: synchronized_output::Output<'_>) {
        match output {
            synchronized_output::Output::Finish => self.flush_synchronized_parser(),
            synchronized_output::Output::Segment(GraphicsSegmentRef::Terminal(data)) => {
                let boundaries = self.sidecar.advance(data);
                self.advance_terminal_data_with_boundaries(data, &boundaries);
            }
            synchronized_output::Output::Segment(GraphicsSegmentRef::Event(event)) => {
                // The coordinator releases a synchronized frame only at commit.
                // Flush VTE's preceding text now so placement uses the cursor at
                // this point in the frame, without exposing an unfinished frame.
                self.flush_synchronized_parser();
                if event == GraphicsEvent::ClearScrollback {
                    self.clear_scrollback();
                    return;
                }
                let point = self.term.grid().cursor.point;
                let screen = self.active_graphics_screen();
                let logical_origin = self.active_line_state().logical_origin;
                let result = self.graphics.handle_on_screen(
                    event,
                    screen,
                    logical_origin,
                    point.line.0,
                    point.column.0,
                    self.cols,
                    self.cell_width_px,
                    self.cell_height_px,
                );
                if let Some(motion) = result.cursor_motion {
                    let last_row = self.rows - 1;
                    // Logical image rows track full-screen scrolls. A partial
                    // scroll region keeps the usual bounded cursor motion.
                    let rows_before_scroll = (self.scroll_region() == (0, last_row))
                        .then(|| last_row.saturating_sub(point.line.0 as usize));
                    let ansi = motion.to_ansi(self.cols, rows_before_scroll);
                    self.sidecar.advance(&ansi);
                    self.advance_parser(&ansi);
                    self.sync_after_parser_advance();
                }
                self.pending_effects.pty_write.extend(result.pty_writes);
            }
        }
    }

    fn flush_synchronized_parser(&mut self) {
        if self.parser.sync_timeout().sync_timeout().is_some() {
            self.parser.stop_sync(&mut self.term);
            self.scroll_region_tracker.stop_sync();
            self.sync_after_parser_advance();
        }
    }

    fn finish_synchronized_output(&mut self) {
        let mut synchronized_output = std::mem::take(&mut self.synchronized_output);
        synchronized_output.finish(|output| self.apply_synchronized_output(output));
        self.synchronized_output = synchronized_output;
    }

    /// Advance already-decoded UTF-8 terminal text.
    ///
    /// This is for local status/log lines generated by nyaterm itself. Remote
    /// session bytes must use [`Self::advance`] so graphics protocols and the
    /// configured session charset are honored.
    pub fn advance_decoded_text(&mut self, text: &str) {
        if !text.is_empty() {
            self.suspend_local_progress();
        }
        let mut synchronized_output = std::mem::take(&mut self.synchronized_output);
        synchronized_output.advance(GraphicsSegmentRef::Terminal(text.as_bytes()), |output| {
            self.apply_synchronized_output(output);
        });
        self.synchronized_output = synchronized_output;
    }

    fn advance_terminal_data_with_boundaries(
        &mut self,
        data: &[u8],
        boundaries: &[StreamBoundary],
    ) {
        self.scroll_region_tracker.advance(data);
        let mut start = 0usize;
        for boundary in boundaries {
            let end = boundary.offset.min(data.len());
            if end > start {
                self.advance_parser_chunks(&data[start..end]);
            }
            match boundary.kind {
                StreamBoundaryKind::Shell(kind) => self.apply_shell_boundary(kind),
                StreamBoundaryKind::ScrollbackCleared => {
                    // VTE may still buffer the erase inside a synchronized frame.
                    self.flush_synchronized_parser();
                    self.rebase_after_scrollback_clear();
                }
            }
            start = end;
        }
        if start < data.len() {
            self.advance_parser_chunks(&data[start..]);
        }
    }

    /// Eviction counters retain wrap endings even when a batch exceeds history.
    /// Bound parser latency independently of the configured scrollback capacity.
    fn advance_parser_chunks(&mut self, data: &[u8]) {
        // The sidecar has already consumed private evidence in wire order.
        // Generic VTE logs unknown OSC payloads, so never pass it this metadata.
        let data = self.file_context_filter.filter(data);
        for part in data.chunks(16 * 1024) {
            self.advance_parser(part);
            self.sync_after_parser_advance();
        }
    }

    /// Feed parser input, drawing printable ASCII runs directly.
    ///
    /// A run is only drawn here while the parser would print its bytes, and it
    /// stops one byte short so the parser still handles that byte and keeps its
    /// own character bookkeeping (`REP` repeats the last printed character).
    fn advance_parser(&mut self, bytes: &[u8]) {
        /// Below this length the escape scan and the parser cost about the same.
        const PLAIN_RUN_MIN_BYTES: usize = 32;

        // A synchronized frame keeps the parser's own buffer, so it does not
        // consume bytes as they arrive. Skip the bulk path until it drains.
        if self.parser.sync_timeout().sync_timeout().is_some() {
            self.plain_stream.advance(bytes);
            self.parser.advance(&mut self.term, bytes);
            return;
        }

        let mut index = 0;
        while index < bytes.len() {
            let rest = &bytes[index..];
            if self.plain_stream.is_ground() {
                let plain = plain_text::plain_run_len(rest);
                if plain >= PLAIN_RUN_MIN_BYTES {
                    let body = plain - 1;
                    let consumed = plain_text::write_plain_ascii(
                        &mut self.term,
                        &rest[..body],
                        !self.grid_may_hold_wide_cells,
                    );
                    if consumed > 0 {
                        // Only printable bytes were drawn, so the parser
                        // position is unchanged.
                        index += consumed;
                        continue;
                    }
                }
            }

            // Hand the parser one segment: the bytes it has to interpret, plus
            // the tail character of the run just drawn (so `REP` keeps repeating
            // the right character) and the padding up to the next run worth
            // drawing. One call per line instead of two keeps the per-call cost
            // off the hot path.
            let mut probe = self.plain_stream;
            let mut end = 0;
            if probe.is_ground() {
                while end < rest.len() {
                    if plain_text::plain_run_len(&rest[end..]) >= PLAIN_RUN_MIN_BYTES {
                        break;
                    }
                    probe.advance_byte(rest[end]);
                    end += 1;
                }
            } else {
                while end < rest.len() {
                    probe.advance_byte(rest[end]);
                    end += 1;
                    if probe.is_ground() {
                        break;
                    }
                }
            }
            if end == 0 {
                // Nothing to interpret but the run itself: keep the parser's
                // view of the last printed character accurate.
                probe.advance_byte(rest[0]);
                end = 1;
            }
            self.plain_stream = probe;
            let segment = &rest[..end];
            if !self.grid_may_hold_wide_cells && segment.iter().any(|byte| *byte >= 0x80) {
                // Only the parser can put a wide glyph in a cell (the bulk path
                // draws ASCII), so non-ASCII input retires the unfused copy.
                self.grid_may_hold_wide_cells = true;
            }
            self.parser.advance(&mut self.term, segment);
            index += end;
        }
    }

    fn sync_after_parser_advance(&mut self) {
        self.drain_alacritty_events();
        self.sync_presentation_state();
        self.update_active_input_end();
        self.stamp_changed_lines();
        self.update_command_inference();
        if !self.pending_local_blocks.is_empty() {
            self.flush_local_blocks();
        }
    }

    fn update_active_input_end(&mut self) {
        let point = self.term.renderable_content().cursor.point;
        let logical_line = self.active_line_state().logical_line(point.line);
        let state = self.active_line_state_mut();
        if let Some(end) = state.active_input_end.as_mut() {
            // The cursor is authoritative while editing. This also shrinks the
            // active range after backspace/up-arrow instead of leaving stale rows.
            *end = logical_line;
        }
    }

    fn clear_scrollback(&mut self) {
        const CLEAR_SAVED_LINES: &[u8] = b"\x1b[3J";
        self.sidecar.advance(CLEAR_SAVED_LINES);
        self.advance_parser(CLEAR_SAVED_LINES);
        self.drain_alacritty_events();
        self.sync_presentation_state();
        self.rebase_after_scrollback_clear();
    }

    /// Number the first retained line as one, after pruning erased history.
    fn rebase_after_scrollback_clear(&mut self) {
        // Old wraps have already contributed to the discarded-wrap counter.
        // Counting them again here would shift the origin on the next scroll.
        self.retain_active_presentation_range();
        if self.alternate_screen() {
            return;
        }
        let state = self.active_line_state_mut();
        // Rows above a local clear's input are blank and stay unnumbered.
        let first = state
            .clear_line_origin
            .map_or(state.logical_origin, |origin| {
                origin.max(state.logical_origin)
            });
        state.line_numbers.start_at(first);
    }

    pub fn history_state(&self) -> TerminalHistoryState {
        history_state_from_term(&self.term, self.active_line_state())
    }

    pub fn snapshot(&self) -> TerminalSnapshot {
        self.viewport_snapshot(0)
    }

    pub fn viewport_snapshot(&self, offset: usize) -> TerminalSnapshot {
        self.viewport_snapshot_with_stats(offset).0
    }

    pub fn viewport_snapshot_with_stats(
        &self,
        offset: usize,
    ) -> (TerminalSnapshot, TerminalSnapshotBuildStats) {
        let max_offset = self.scrollback_len();
        let offset = offset.min(max_offset);
        if (self.logical_line_snapshots && self.logical_line_display_supported())
            || (!self.collapsed_commands.is_empty() && self.command_block_display_supported())
        {
            return self.viewport_snapshot_with_window_and_stats(offset, 0, 0);
        }
        let (mut snapshot, stats) = snapshot_from_term(
            &self.term,
            offset,
            self.active_line_state(),
            self.shell_integration_enabled(),
            &self.snapshot_row_cache,
        );
        snapshot.file_context = self.sidecar.file_context.clone();
        snapshot.images = self.graphics.viewport_images_for_screen(
            self.active_graphics_screen(),
            self.active_line_state().logical_origin,
            offset,
            snapshot.row_count(),
            snapshot.cols,
        );
        (snapshot, stats)
    }

    pub fn viewport_snapshot_with_window(
        &self,
        offset: usize,
        older_rows: usize,
        newer_rows: usize,
    ) -> TerminalSnapshot {
        self.viewport_snapshot_with_window_and_stats(offset, older_rows, newer_rows)
            .0
    }

    pub fn viewport_snapshot_with_window_and_stats(
        &self,
        offset: usize,
        older_rows: usize,
        newer_rows: usize,
    ) -> (TerminalSnapshot, TerminalSnapshotBuildStats) {
        let scrollback_len = self.scrollback_len();
        let offset = offset.min(scrollback_len);
        let mut older_rows = older_rows.min(scrollback_len.saturating_sub(offset));
        let mut newer_rows = newer_rows.min(offset);
        let logical_lines = (self.logical_line_snapshots && self.logical_line_display_supported())
            .then(|| self.logical_line_index.snapshot());
        if let Some(index) = logical_lines.as_ref() {
            let anchor = scrollback_len - offset;
            let logical_top = if offset == 0 {
                index.logical_rows().saturating_sub(self.rows)
            } else {
                index
                    .logical_row(anchor)
                    .min(index.logical_rows().saturating_sub(self.rows))
            };
            let start = index.physical_row(logical_top.saturating_sub(older_rows));
            let end = index
                .physical_row((logical_top + self.rows + newer_rows).min(index.logical_rows()));
            older_rows = older_rows.max(anchor.saturating_sub(start));
            newer_rows = newer_rows
                .max(end.saturating_sub(anchor + self.rows))
                .min(offset);
            // The original raw viewport is still present for protocol consumers.
            // Include whole groups at both edges for presentation and copying.
            let start = index.group(anchor.saturating_sub(older_rows)).start;
            let end = index
                .group((anchor + self.rows + newer_rows).saturating_sub(1))
                .end;
            older_rows = anchor.saturating_sub(start);
            newer_rows = end.saturating_sub(anchor + self.rows).min(offset);
        }
        let mut projected_blocks = None;
        let display_rows =
            if !self.collapsed_commands.is_empty() && self.command_block_display_supported() {
                let state = self.active_line_state();
                let cursor = state.logical_line(self.term.grid().cursor.point.line);
                let first = state.logical_line(self.term.topmost_line());
                let blocks = state.command_blocks.snapshot(
                    first,
                    cursor,
                    state.logical_line(self.term.bottommost_line()),
                );
                let index = display_rows::TerminalDisplayRows::new(
                    scrollback_len + self.rows,
                    logical_lines.clone(),
                    &blocks,
                    &self.collapsed_commands,
                    (cursor - first).max(0) as usize,
                );
                // The fold projection and annotation rail share one block snapshot.
                if !self.term.mode().contains(TermMode::VI) {
                    projected_blocks = Some(blocks);
                }
                let range = index.source_window(offset, self.rows);
                let anchor = scrollback_len - offset;
                older_rows = older_rows.max(anchor.saturating_sub(range.start));
                newer_rows = newer_rows
                    .max(range.end.saturating_sub(anchor + self.rows))
                    .min(offset);
                Some(Arc::new(index))
            } else {
                None
            };
        let (mut snapshot, stats) = snapshot_window_from_term(
            &self.term,
            TerminalSnapshotWindow {
                display_offset: offset,
                older_rows,
                newer_rows,
            },
            self.active_line_state(),
            self.shell_integration_enabled(),
            &self.snapshot_row_cache,
            projected_blocks,
        );
        snapshot.file_context = self.sidecar.file_context.clone();
        snapshot.logical_lines = logical_lines;
        snapshot.display_rows = display_rows;
        snapshot.images = self
            .graphics
            .viewport_images_for_screen(
                self.active_graphics_screen(),
                self.active_line_state().logical_origin,
                offset,
                self.rows,
                snapshot.cols,
            )
            .into_iter()
            .map(|mut image| {
                image.row = image.row.saturating_add(older_rows);
                image
            })
            .collect();
        (snapshot, stats)
    }

    pub fn lines(&self) -> Vec<String> {
        self.snapshot()
            .rows()
            .iter()
            .map(|row| row.text.clone())
            .collect()
    }

    pub fn styled_lines(&self) -> Vec<Vec<StyledSpan>> {
        self.snapshot()
            .rows()
            .iter()
            .map(|row| row.styled_spans.to_vec())
            .collect()
    }

    pub fn all_lines(&self) -> Vec<String> {
        let max = self.scrollback_len();
        if max == 0 {
            return self.lines();
        }
        let mut out = Vec::new();
        for offset in (0..=max).rev() {
            let snap = self.viewport_snapshot(offset);
            out.extend(snap.rows().iter().map(|row| row.text.clone()));
        }
        dedup_overlapping_viewports(out, self.rows)
    }

    /// Text and soft-wrap status for every row, oldest scrollback row first.
    pub fn all_text_rows(&self) -> Vec<(String, bool)> {
        let cols = self.term.columns();
        let topmost = self.term.topmost_line();
        let bottommost = self.term.bottommost_line();
        let mut rows = Vec::with_capacity(self.total_rows());
        for line_index in topmost.0..=bottommost.0 {
            let line = Line(line_index);
            let wrapped = cols > 0
                && line > topmost
                && self.term.grid()[Line(line_index - 1)][Column(cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE);
            let mut text = String::with_capacity(cols);
            for col in 0..cols {
                let cell = &self.term.grid()[line][Column(col)];
                let cell_text = cell_text(cell);
                if cell_text.is_empty() {
                    if render_cell_width(cell) != 0 {
                        text.push(' ');
                    }
                } else {
                    text.push_str(&cell_text);
                }
            }
            text.truncate(text.trim_end().len());
            rows.push((text, wrapped));
        }
        rows
    }

    /// Full buffer text, preserving hard breaks and joining soft-wrapped rows.
    pub fn all_text(&self) -> Option<String> {
        // Share selection extraction so select-all also retains spaces at a
        // soft boundary. Snapshot row text is intentionally trimmed for display.
        let selection = selection::TerminalSelection::from_range(
            selection::TerminalBufferCellPos::new(0, 0),
            selection::TerminalBufferCellPos::new(
                self.total_rows().saturating_sub(1),
                self.cols - 1,
            ),
        );
        let mut text = self.text_for_selection(selection).ok().flatten()?;
        text.truncate(text.trim_end_matches('\n').len());
        (!text.is_empty()).then_some(text)
    }

    pub fn search_grid(
        &self,
        query: &TerminalSearchQuery,
    ) -> Result<Vec<TerminalGridMatch>, TerminalSearchError> {
        self.search_grid_in_absolute_range(query, 0..self.total_rows())
    }

    /// Line identity for a retained absolute row on the current screen.
    pub fn search_line_id(&self, row: usize) -> Option<TerminalLineId> {
        if row >= self.total_rows() {
            return None;
        }
        let state = self.active_line_state();
        Some(TerminalLineId {
            epoch: state.epoch,
            logical_line: state.logical_origin + row as i64 - self.scrollback_len() as i64,
        })
    }

    /// Start of the first logical line that can be rewritten by live output.
    pub fn search_mutable_start(&self) -> usize {
        let first = self.term.line_search_left(Point::new(Line(0), Column(0)));
        self.scrollback_len()
            .saturating_add_signed(first.line.0 as isize)
    }

    /// Extend a nonempty search chunk to the end of its last logical line.
    /// The regex iterator already scans that whole line even for a partial range.
    pub fn search_chunk_end(&self, end: usize) -> usize {
        if end == 0 || end >= self.total_rows() {
            return end.min(self.total_rows());
        }
        let history = self.scrollback_len();
        let line = Line(
            ((end - 1) as i64 - history as i64).clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                as i32,
        );
        let last = self.term.line_search_right(Point::new(line, Column(0)));
        history.saturating_add_signed(last.line.0 as isize) + 1
    }

    pub fn search_grid_occurrences_in_absolute_range(
        &self,
        query: &TerminalSearchQuery,
        absolute_lines: Range<usize>,
        mode: TerminalSearchRangeMode,
    ) -> Result<Vec<TerminalGridOccurrence>, TerminalSearchError> {
        self.search_grid_occurrences_in_selection(query, absolute_lines, mode, None)
    }

    pub fn search_grid_occurrences_in_selection(
        &self,
        query: &TerminalSearchQuery,
        mut absolute_lines: Range<usize>,
        mode: TerminalSearchRangeMode,
        scope: Option<search::TerminalSearchSelection>,
    ) -> Result<Vec<TerminalGridOccurrence>, TerminalSearchError> {
        let selection = if let Some(scope) = scope {
            let Some(selection) = scope.resolve(self.history_state()) else {
                return Ok(Vec::new());
            };
            let (first, last) = selection.ordered();
            absolute_lines.start = absolute_lines.start.max(first.line);
            absolute_lines.end = absolute_lines.end.min(last.line.saturating_add(1));
            Some(selection)
        } else {
            None
        };
        if query.pattern.is_empty() || query.limit == 0 {
            return Ok(Vec::new());
        }
        let total_rows = self.total_rows();
        let absolute_start = absolute_lines.start.min(total_rows);
        let absolute_end = absolute_lines.end.min(total_rows);
        if absolute_start >= absolute_end {
            return Ok(Vec::new());
        }

        let key = TerminalSearchCacheKey {
            pattern: query.pattern.clone(),
            regex: query.regex,
            case_sensitive: query.case_sensitive,
            whole_word: query.whole_word,
        };
        let mut cache = self
            .search_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let regex = cache.regex_for(key)?;
        let history = i64::try_from(self.term.grid().history_size()).unwrap_or(i64::MAX);
        let absolute_line = |row: usize| {
            let line = i64::try_from(row)
                .unwrap_or(i64::MAX)
                .saturating_sub(history);
            Line(line.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
        };
        let first = Point::new(absolute_line(absolute_start), Column(0));
        let last = Point::new(
            absolute_line(absolute_end - 1),
            self.term.grid().last_column(),
        );
        let start = self.term.line_search_left(first);
        let end = self.term.line_search_right(last);
        let mut occurrences = Vec::new();
        search::visit_matches(&self.term, query, start, end, regex, |found| {
            if query.whole_word && !terminal_grid_match_is_whole_word(&self.term, &found) {
                return true;
            }
            let mut segments = Vec::new();
            push_terminal_grid_match_segments(
                &self.term,
                found,
                usize::MAX,
                TerminalSearchDirection::Forward,
                &mut segments,
            );
            let included = match mode {
                TerminalSearchRangeMode::StartsWithin => segments.first().is_some_and(|segment| {
                    (absolute_start..absolute_end).contains(&segment.line_index)
                }),
                TerminalSearchRangeMode::Intersects => segments
                    .iter()
                    .any(|segment| (absolute_start..absolute_end).contains(&segment.line_index)),
            };
            if included
                && selection.is_none_or(|selection| {
                    segments.iter().all(|segment| {
                        let Some((mut left, mut right)) =
                            selection.cols_for_absolute_line(segment.line_index)
                        else {
                            return false;
                        };
                        // A rectangular selection can touch a different wide cell on each row.
                        let row = &self.term.grid()[absolute_line(segment.line_index)];
                        if left > 0
                            && left < self.term.columns()
                            && row[Column(left)].flags.contains(Flags::WIDE_CHAR_SPACER)
                        {
                            left -= 1;
                        }
                        if right < self.term.columns()
                            && row[Column(right)].flags.contains(Flags::WIDE_CHAR_SPACER)
                        {
                            right += 1;
                        }
                        left <= segment.start_col && segment.end_col <= right
                    })
                })
            {
                occurrences.push(TerminalGridOccurrence { segments });
            }
            occurrences.len() < query.limit
        });
        if query.direction == TerminalSearchDirection::Backward {
            occurrences.reverse();
        }
        Ok(occurrences)
    }

    /// Search a half-open range of absolute scrollback + live-screen rows.
    ///
    /// This keeps visible-selection feedback bounded to one viewport while
    /// retaining Alacritty's wrapped-line, wide-cell and regex semantics.
    pub fn search_grid_in_absolute_range(
        &self,
        query: &TerminalSearchQuery,
        absolute_lines: Range<usize>,
    ) -> Result<Vec<TerminalGridMatch>, TerminalSearchError> {
        if query.pattern.is_empty() || query.limit == 0 {
            return Ok(Vec::new());
        }

        let total_rows = self.total_rows();
        let absolute_start = absolute_lines.start.min(total_rows);
        let absolute_end = absolute_lines.end.min(total_rows);
        if absolute_start >= absolute_end {
            return Ok(Vec::new());
        }

        let key = TerminalSearchCacheKey {
            pattern: query.pattern.clone(),
            regex: query.regex,
            case_sensitive: query.case_sensitive,
            whole_word: query.whole_word,
        };
        let mut cache = self
            .search_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let regex = cache.regex_for(key)?;
        let history = i64::try_from(self.term.grid().history_size()).unwrap_or(i64::MAX);
        let range_start_line = i64::try_from(absolute_start)
            .unwrap_or(i64::MAX)
            .saturating_sub(history);
        let range_end_line = i64::try_from(absolute_end.saturating_sub(1))
            .unwrap_or(i64::MAX)
            .saturating_sub(history);
        let topmost = self.term.topmost_line().max(Line(
            range_start_line.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        ));
        let bottommost = self.term.bottommost_line().min(Line(
            range_end_line.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        ));
        if bottommost < topmost {
            return Ok(Vec::new());
        }

        let start = Point::new(topmost, Column(0));
        let end = Point::new(bottommost, self.term.grid().last_column());
        let mut out = Vec::new();
        search::visit_matches(&self.term, query, start, end, regex, |found| {
            if query.whole_word && !terminal_grid_match_is_whole_word(&self.term, &found) {
                return true;
            }
            push_terminal_grid_match_segments(
                &self.term,
                found,
                query.limit,
                query.direction,
                &mut out,
            );
            out.len() < query.limit
        });
        out.sort_unstable_by_key(|m| (m.line_index, m.start_col, m.end_col));
        out.dedup_by_key(|m| (m.line_index, m.start_col, m.end_col));
        out.retain(|m| (absolute_start..absolute_end).contains(&m.line_index));
        if query.direction == TerminalSearchDirection::Backward {
            out.reverse();
        }
        out.truncate(query.limit);
        Ok(out)
    }

    pub fn viewport_absolute_range(&self, offset: usize) -> (usize, usize) {
        let total = self.total_rows();
        let max_offset = total.saturating_sub(self.rows);
        let offset = offset.min(max_offset);
        let end = total.saturating_sub(offset);
        let start = end.saturating_sub(self.rows);
        (start, end)
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    fn drain_alacritty_events(&mut self) {
        for event in self.proxy.drain() {
            match event {
                Event::Title(title) => {
                    let clipped: String = title.chars().take(120).collect();
                    self.sidecar.window_title = Some(clipped.clone());
                    self.pending_effects.title = Some(clipped);
                }
                Event::ResetTitle => {
                    self.sidecar.window_title = None;
                    self.pending_effects.reset_title = true;
                }
                Event::Bell => {
                    self.pending_effects.bell = true;
                }
                Event::PtyWrite(text) => {
                    self.pending_effects.pty_write.push(text.into_bytes());
                }
                Event::ClipboardStore(_kind, text) => {
                    // Cap remote clipboard payloads to avoid pathological OSC 52 stores.
                    const MAX_OSC52_CHARS: usize = 1_048_576;
                    let clipped: String = text.chars().take(MAX_OSC52_CHARS).collect();
                    self.pending_effects.clipboard_store = Some(clipped);
                }
                Event::ClipboardLoad(_kind, formatter) => {
                    self.pending_effects.clipboard_loads.push(formatter);
                }
                Event::ColorRequest(index, formatter) => {
                    let color = self.resolve_color_rgb(index);
                    let reply = formatter(color);
                    if !reply.is_empty() {
                        self.pending_effects.pty_write.push(reply.into_bytes());
                    }
                }
                Event::TextAreaSizeRequest(formatter) => {
                    let window_size = alacritty_terminal::event::WindowSize {
                        num_lines: self.rows as u16,
                        num_cols: self.cols as u16,
                        cell_width: self.cell_width_px,
                        cell_height: self.cell_height_px,
                    };
                    let reply = formatter(window_size);
                    if !reply.is_empty() {
                        self.pending_effects.pty_write.push(reply.into_bytes());
                    }
                }
                Event::CursorBlinkingChange
                | Event::MouseCursorDirty
                | Event::Wakeup
                | Event::Exit
                | Event::ChildExit(_) => {}
            }
        }
        if let Some(cwd) = self.sidecar.pending_cwd.clone() {
            self.pending_effects.cwd = Some(cwd);
        }
        if self.sidecar.pending_command_started {
            self.pending_effects.shell_command_started = true;
        }
        if self.sidecar.pending_command_finished {
            self.pending_effects.shell_command_finished = true;
        }
    }

    fn stamp_changed_lines(&mut self) {
        #[cfg(feature = "benchmark")]
        {
            self.benchmark_counts.0 += 1;
        }
        self.initialize_line_numbers();
        let cursor = self.term.grid().cursor.point.line;
        let state = self.active_line_state_mut();
        let cursor = state.logical_line(cursor);
        if state.clear_line_origin.is_some() {
            // Hard line breaks produce real blank output even when their cells
            // match the erased padding. Cursor coordinates stay host-owned.
            let first = state.last_cursor_line.unwrap_or(cursor).min(cursor);
            for (_, metadata) in state.metadata.range_mut(first..=cursor) {
                metadata.cleared = false;
            }
        }
        state.last_cursor_line = Some(cursor);
        let scrolled_rows = {
            let state = self.active_line_state_mut();
            std::mem::take(&mut state.pending_scroll_rows)
        };
        let now_ms = unix_time_ms();
        let cols = self.term.columns();
        let topmost = self.term.topmost_line();
        let bottommost = self.term.bottommost_line();
        let history_changed = scrolled_rows != 0;
        let mut damaged_lines = Vec::new();
        let full_damage = match self.term.damage() {
            TermDamage::Full => true,
            TermDamage::Partial(lines) => {
                damaged_lines.extend(lines.filter_map(|damage| i32::try_from(damage.line).ok()));
                false
            }
        };
        self.term.reset_damage();
        let changes = if self.alternate_screen() {
            self.term.take_alternate_grid_presentation_changes()
        } else {
            self.term.take_primary_grid_presentation_changes()
        }
        .expect("presentation tracking enabled");
        let range = if changes.full_scan {
            topmost.0..bottommost.0.saturating_add(1)
        } else {
            changes.rows.map_or(0..0, |rows| rows.start.0..rows.end.0)
        };
        // A full repaint that also scrolled replaced every row in range, so no
        // stored signature describes its row any more. Drop them per row
        // instead of rehashing: the next reader (a snapshot frame, or the first
        // quiet chunk) hashes the row once, when its content is final.
        let flood = full_damage
            && history_changed
            && !self.alternate_screen()
            && !std::mem::take(&mut self.suppress_flood_stamp)
            && scrolled_rows >= self.term.screen_lines() as u64;
        #[cfg(test)]
        {
            self.last_signature_scan_count = range.len();
        }
        if flood {
            // Fused per-row wrap indexing + stamping: a flood chunk rewrites every
            // row of the screen, so the screen/grid/line-state lookups are hoisted
            // out of the per-row loop.
            self.stamp_flood_range(range.start, range.end, now_ms, &mut damaged_lines);
        } else {
            for line_index in range {
                self.stamp_line_signature(line_index, cols, now_ms, topmost, bottommost);
                // Logical-line indexing must observe rewrites even when terminal
                // rendering damage omits rows moved into history by this batch.
                if self.logical_line_snapshots {
                    damaged_lines.push(line_index);
                }
            }
        }
        damaged_lines.sort_unstable();
        damaged_lines.dedup();
        self.last_damage_summary = TerminalDamageSummary {
            full: full_damage,
            history_changed,
            lines: damaged_lines.into_boxed_slice(),
        };
        self.discard_cleared_history();
        if history_changed {
            self.retain_active_presentation_range();
        }
        self.refresh_logical_line_index();
    }

    fn discard_cleared_history(&mut self) {
        if self.alternate_screen() || self.active_line_state().clear_line_origin.is_none() {
            return;
        }
        let history = self.term.grid().history_size();
        let state = self.active_line_state();
        let discarded = (self.term.topmost_line().0..0)
            .take_while(|line| {
                state
                    .metadata
                    .get(&state.logical_line(Line(*line)))
                    .is_some_and(|metadata| metadata.cleared)
            })
            .count();
        if discarded > 0 {
            // Shrink only the oldest history, never live rows or saved cursors.
            // Restore the configured capacity immediately so real output retains
            // the normal scrollback limit. Logical line IDs remain unchanged.
            self.term.grid_mut().update_history(history - discarded);
            self.term.grid_mut().update_history(self.scrollback_limit);
            self.last_damage_summary.history_changed = true;
            self.sync_presentation_state();
            self.retain_active_presentation_range();
        }
    }

    /// Metadata half of [`Self::stamp_line_signature`] for a whole flood chunk.
    ///
    /// Timestamps and revisions still have to advance for rows that will scroll
    /// into history, but hashing every cell of a row that is being replaced
    /// before anyone reads it is wasted work. Every row of the screen is
    /// rewritten by a flood chunk, so the screen, grid and line-state lookups are
    /// hoisted out of the per-row loop, and the entries are appended to
    /// [`ScreenLineState::flood_metadata`] instead of being searched for in the
    /// metadata tree.
    fn stamp_flood_range(
        &mut self,
        first: i32,
        last_exclusive: i32,
        now_ms: u64,
        damaged_lines: &mut Vec<i32>,
    ) {
        let topmost = self.term.topmost_line().0;
        let bottommost = self.term.bottommost_line().0;
        let start = first.max(topmost);
        let end = last_exclusive.min(bottommost.saturating_add(1));
        if start >= end {
            return;
        }
        let last_col = Column(self.term.columns() - 1);
        let log_snapshots = self.logical_line_snapshots;
        let alternate = self.alternate_screen();
        let state = if alternate {
            &mut self.alternate_lines
        } else {
            &mut self.primary_lines
        };
        let next_revision = &mut self.next_line_revision;
        let origin = state.logical_origin;
        let first_logical = i64::from(start).saturating_add(origin);
        if state
            .flood_metadata
            .back()
            .is_some_and(|(line, _)| *line >= first_logical)
        {
            // A range that overlaps or precedes the lane must be folded before
            // stamping. This keeps the lane sorted and prevents an older lane
            // entry from shadowing a newer tree update.
            state.drain_flood_metadata();
        }
        let grid = self.term.grid();
        for line_index in start..end {
            let line = Line(line_index);
            let logical_line = i64::from(line_index).saturating_add(origin);
            // Wrap flags drive line numbering and must keep up per row.
            let wraps = grid[line][last_col].flags.contains(Flags::WRAPLINE);
            state.line_numbers.update(logical_line, wraps);
            // Append to the flood lane instead of probing the tree: every row of a
            // flood chunk is a fresh logical line, so one insert per row was the
            // single largest cost in `advance`.
            let appends = state
                .flood_metadata
                .back()
                .is_none_or(|(line, _)| *line < logical_line);
            if appends {
                state.flood_metadata.push_back((
                    logical_line,
                    LineMetadata {
                        timestamp_ms: Some(now_ms),
                        revision: Some(*next_revision),
                        ..LineMetadata::default()
                    },
                ));
                *next_revision = next_revision.saturating_add(1).max(1);
            } else if let Some((_, metadata)) = state
                .flood_metadata
                .back_mut()
                .filter(|(line, _)| *line == logical_line)
            {
                // The same line re-stamped inside one flood: keep its first
                // timestamp, exactly like the tree path does.
                if metadata.timestamp_ms.is_none() || metadata.cleared {
                    metadata.cleared = false;
                    metadata.timestamp_ms = Some(now_ms);
                    metadata.revision = Some(*next_revision);
                    *next_revision = next_revision.saturating_add(1).max(1);
                }
                metadata.inferred_input = false;
                metadata.signature = None;
            } else {
                // Repeated or out-of-order line: keep the tree authoritative.
                let metadata = state.metadata.entry(logical_line).or_default();
                if metadata.timestamp_ms.is_none() || metadata.cleared {
                    metadata.cleared = false;
                    metadata.timestamp_ms = Some(now_ms);
                    metadata.revision = Some(*next_revision);
                    *next_revision = next_revision.saturating_add(1).max(1);
                }
                metadata.inferred_input = false;
                // Dropped on purpose: the next reader hashes the row once, when
                // its content has settled.
                metadata.signature = None;
            }
            if let Some(pending) = state.inference.as_mut() {
                pending.invalidate_line(logical_line);
            }
            if log_snapshots {
                damaged_lines.push(line_index);
            }
        }
    }

    fn stamp_line_signature(
        &mut self,
        line_index: i32,
        cols: usize,
        now_ms: u64,
        topmost: Line,
        bottommost: Line,
    ) {
        let line = Line(line_index);
        if line < topmost || line > bottommost {
            return;
        }
        #[cfg(feature = "benchmark")]
        {
            self.benchmark_counts.1 += 1;
        }
        self.index_line_wrap(line);
        let signature = line_signature(&self.term, line, cols);
        let logical_line = self.active_line_state().logical_line(line);
        let state = self.active_line_state();
        let erased_input = state.metadata.get(&logical_line).is_some_and(|metadata| {
            if !metadata.shell_input
                || metadata.signature == Some(signature)
                || state.shell_input_kind(Some(logical_line)) == Some(ShellInputLineKind::Active)
            {
                return false;
            }
            // Damage can erase input without replacing the logical row.
            // A surviving prompt or same-row output is not surviving input;
            // conversely, a partial erase must keep any remaining input.
            let start = metadata.input_start_col.unwrap_or(0).min(cols);
            let end = metadata.input_end_col.unwrap_or(cols).min(cols);
            (start..end).all(|col| cell_text_is_blank(&self.term.grid()[line][Column(col)]))
        });
        let should_revise = self
            .active_line_state()
            .metadata_view(logical_line)
            .is_none_or(|metadata| {
                metadata.signature != Some(signature)
                    || (!metadata.cleared && metadata.timestamp_ms.is_none())
            });
        let revision = should_revise.then(|| self.allocate_line_revision());
        let metadata = self.active_line_state_mut().metadata_entry(logical_line);
        if let Some(revision) = revision {
            metadata.cleared = false;
            metadata.timestamp_ms = Some(now_ms);
            metadata.revision = Some(revision);
        }
        let content_changed = metadata.signature != Some(signature);
        if content_changed {
            metadata.inferred_input = false;
        }
        metadata.signature = Some(signature);
        if erased_input {
            metadata.shell_input = false;
            metadata.input_start_col = None;
            metadata.input_end_col = None;
        }
        if content_changed && let Some(pending) = self.active_line_state_mut().inference.as_mut() {
            pending.invalidate_line(logical_line);
        }
        if erased_input {
            self.active_line_state_mut()
                .command_blocks
                .entries
                .retain(|block| block.start != logical_line);
        }
        if should_revise {
            let state = self.active_line_state_mut();
            if let Some(origin) = state.clear_line_origin.as_mut() {
                // Absolute host rewrites above the retained input are real output.
                if logical_line < *origin {
                    state.line_numbers.start_at(logical_line);
                }
                *origin = (*origin).min(logical_line);
            }
        }
    }

    fn index_line_wrap(&mut self, line: Line) {
        let wraps = self.term.grid()[line][Column(self.term.columns() - 1)]
            .flags
            .contains(Flags::WRAPLINE);
        let state = self.active_line_state_mut();
        let logical_line = state.logical_line(line);
        if state.line_numbers.update(logical_line, wraps)
            && let Some(pending) = state.inference.as_mut()
        {
            // Rendered signatures omit WRAPLINE; joining or splitting a hard
            // line must independently invalidate parsed prompt observations.
            pending.invalidate_line(logical_line);
            if let Some(metadata) = state.metadata.get_mut(&logical_line) {
                metadata.inferred_input = false;
            }
        }
    }

    fn initialize_line_numbers(&mut self) {
        if self.active_line_state().line_numbers.initialized {
            return;
        }
        // An inactive primary grid can reflow while the alternate screen is
        // visible. Rebuild its index once when it becomes active again by
        // scanning the retained grid a single time; rows arrive in ascending
        // logical order, so the wrap index can be appended directly instead
        // of binary-searched per row.
        let topmost = self.term.topmost_line();
        let bottommost = self.term.bottommost_line();
        let last_col = Column(self.term.columns() - 1);
        let origin = self.active_line_state().logical_origin;
        let mut wraps = Vec::new();
        for index in topmost.0..=bottommost.0 {
            if self.term.grid()[Line(index)][last_col]
                .flags
                .contains(Flags::WRAPLINE)
            {
                wraps.push(i64::from(index).saturating_add(origin));
            }
        }
        let cursor = self
            .active_line_state()
            .logical_line(self.term.grid().cursor.point.line);
        let state = self.active_line_state_mut();
        state.line_numbers.rebuild(wraps);
        // A reflow or row-count resize that moved grid coordinates captured
        // this screen's pinned cursor number beforehand. Re-anchor the origin
        // onto the cursor row so the whole retained window keeps its absolute
        // numbers. Only a screen that never had an anchor starts at the
        // session's first hard line.
        match state.reflow_number_anchor.take() {
            Some(anchor) => state.line_numbers.restore_number(cursor, anchor),
            None => state.line_numbers.ensure_origin(),
        }
        state.line_numbers.initialized = true;
    }

    fn allocate_line_revision(&mut self) -> u64 {
        let revision = self.next_line_revision;
        self.next_line_revision = self.next_line_revision.saturating_add(1).max(1);
        revision
    }

    fn active_line_state(&self) -> &ScreenLineState {
        if self.alternate_screen() {
            &self.alternate_lines
        } else {
            &self.primary_lines
        }
    }

    fn active_line_state_mut(&mut self) -> &mut ScreenLineState {
        if self.alternate_screen() {
            &mut self.alternate_lines
        } else {
            &mut self.primary_lines
        }
    }

    fn active_graphics_screen(&self) -> GraphicsScreenKind {
        if self.alternate_screen() {
            GraphicsScreenKind::Alternate
        } else {
            GraphicsScreenKind::Primary
        }
    }

    fn sync_presentation_state(&mut self) {
        let alternate = self.alternate_screen();
        if alternate != self.presentation_alternate {
            self.cancel_command_inference();
            self.primary_lines.input_anchor = None;
            self.alternate_lines.input_anchor = None;
            self.presentation_alternate = alternate;
        }
        let reset_generation = self.term.reset_generation();
        if reset_generation != self.consumed_reset_generation {
            self.primary_lines.inference = None;
            self.primary_lines.command_blocks = Default::default();
            self.alternate_lines.command_blocks = Default::default();
            self.collapsed_commands.clear();
            self.primary_lines.clear_metadata();
            self.alternate_lines.clear_metadata();
            self.primary_lines.line_numbers = Default::default();
            self.alternate_lines.line_numbers = Default::default();
            self.primary_lines.clear_line_origin = None;
            self.alternate_lines.clear_line_origin = None;
            self.primary_lines.last_cursor_line = None;
            self.alternate_lines.last_cursor_line = None;
            self.primary_lines.command_navigation = Default::default();
            self.alternate_lines.command_navigation = Default::default();
            self.primary_lines.pending_command_prompt = None;
            self.alternate_lines.pending_command_prompt = None;
            self.primary_lines.active_input_start = None;
            self.primary_lines.input_anchor = None;
            self.primary_lines.active_input_end = None;
            self.alternate_lines.active_input_start = None;
            self.alternate_lines.input_anchor = None;
            self.alternate_lines.active_input_end = None;
            self.primary_lines.logical_origin = 0;
            self.alternate_lines.logical_origin = 0;
            self.primary_lines.pending_scroll_rows = 0;
            self.alternate_lines.pending_scroll_rows = 0;
            self.graphics.clear();
            self.clear_snapshot_row_cache();
            self.consumed_reset_generation = reset_generation;
        }

        let primary_stats = self.term.primary_grid_presentation_stats().unwrap();
        let alternate_stats = self.term.alternate_grid_presentation_stats().unwrap();
        let primary_generation = self.term.primary_screen_generation();
        let alternate_generation = self.term.alternate_screen_generation();
        // Entering and leaving alternate screen can occur in one parser chunk.
        // Its generation records the transition even when the final mode agrees.
        if alternate_generation != self.alternate_lines.consumed_generation {
            self.cancel_command_inference();
            self.primary_lines.input_anchor = None;
        }
        Self::sync_screen_line_state(
            &mut self.primary_lines,
            primary_stats,
            primary_generation,
            GraphicsScreenKind::Primary,
            &mut self.graphics,
        );
        Self::sync_screen_line_state(
            &mut self.alternate_lines,
            alternate_stats,
            alternate_generation,
            GraphicsScreenKind::Alternate,
            &mut self.graphics,
        );
    }

    fn sync_screen_line_state(
        state: &mut ScreenLineState,
        stats: alacritty_terminal::grid::GridPresentationStats,
        generation: u64,
        screen: GraphicsScreenKind,
        graphics: &mut TerminalGraphicsState,
    ) {
        if generation != state.consumed_generation {
            state.clear_line_origin = None;
            state.last_cursor_line = None;
            state.reflow_number_anchor = None;
            state.clear_metadata();
            state.command_blocks = Default::default();
            state.inference = None;
            state.line_numbers = Default::default();
            state.command_navigation = Default::default();
            state.pending_command_prompt = None;
            state.logical_origin = 0;
            state.active_input_start = None;
            state.input_anchor = None;
            state.active_input_end = None;
            // Identity changes follow actual resets, independent of how many
            // generations were consumed in one parser batch.
            state.epoch = state
                .epoch
                .saturating_add(generation.wrapping_sub(state.consumed_generation));
            state.pending_scroll_rows = 0;
            state.consumed_generation = generation;
            state.consumed_scroll_epoch = stats.generation_scroll_epoch;
            state.consumed_discarded_wraps = 0;
            graphics.clear_screen(screen);
        }
        let delta = stats.scroll_epoch.wrapping_sub(state.consumed_scroll_epoch);
        state.line_numbers.add_discarded_wraps(
            stats
                .discarded_wraps
                .wrapping_sub(state.consumed_discarded_wraps),
        );
        state.consumed_discarded_wraps = stats.discarded_wraps;
        state.logical_origin = state
            .logical_origin
            .saturating_add(i64::try_from(delta).unwrap_or(i64::MAX));
        state.pending_scroll_rows = state.pending_scroll_rows.wrapping_add(delta);
        state.consumed_scroll_epoch = stats.scroll_epoch;
    }

    fn retain_active_presentation_range(&mut self) {
        let topmost = self.term.topmost_line();
        let bottommost = self.term.bottommost_line();
        let screen = self.active_graphics_screen();
        let (logical_topmost, logical_bottommost, _pruned) = {
            let state = self.active_line_state_mut();
            let logical_topmost = state.logical_line(topmost);
            let logical_bottommost = state.logical_line(bottommost);
            let pruned = state.retain_physical_range(topmost, bottommost);
            (logical_topmost, logical_bottommost, pruned)
        };
        self.graphics
            .retain_logical_line_range(screen, logical_topmost, logical_bottommost);
        #[cfg(test)]
        {
            self.last_metadata_prune_count = _pruned;
        }
    }

    fn clear_snapshot_row_cache(&self) {
        self.snapshot_row_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entries
            .clear();
    }

    fn apply_shell_boundary(&mut self, boundary: ShellBoundaryKind) {
        if self.alternate_screen() {
            return;
        }
        if !matches!(boundary, ShellBoundaryKind::InputStart) {
            self.supersede_command_inference();
        }
        let point = self.term.renderable_content().cursor.point;
        let logical_line = self.active_line_state().logical_line(point.line);
        {
            let state = self.active_line_state_mut();
            match boundary {
                ShellBoundaryKind::PromptStart => state.command_blocks.finish(logical_line),
                ShellBoundaryKind::InputStart => state.command_blocks.start(logical_line),
                ShellBoundaryKind::OutputStart => state
                    .command_blocks
                    .output(logical_line + i64::from(point.column.0 > 0)),
                ShellBoundaryKind::Finished { .. } => state
                    .command_blocks
                    .finish(logical_line + i64::from(point.column.0 > 0)),
            }
        }
        self.update_command_output_counts();
        let metadata = self
            .active_line_state_mut()
            .metadata
            .entry(logical_line)
            .or_default();
        match boundary {
            ShellBoundaryKind::PromptStart => {
                metadata.command_mark = Some(ShellCommandMark::Prompt);
                if let Some(start) = self.active_line_state().active_input_start {
                    let end = logical_line.saturating_sub(1);
                    self.commit_shell_input_range(start, end);
                }
                let state = self.active_line_state_mut();
                state.pending_command_prompt = Some(logical_line);
                state.active_input_start = None;
                state.input_anchor = None;
                state.active_input_end = None;
            }
            ShellBoundaryKind::InputStart => {
                metadata.command_mark = Some(ShellCommandMark::Prompt);
                metadata.input_start_col = Some(point.column.0);
                metadata.input_end_col = None;
                let state = self.active_line_state_mut();
                state.input_anchor = Some(ShellInputAnchor {
                    line_id: TerminalLineId {
                        epoch: state.epoch,
                        logical_line,
                    },
                    col: point.column.0,
                });
                state.active_input_start = Some(logical_line);
                state.active_input_end = Some(logical_line);
            }
            ShellBoundaryKind::OutputStart => {
                metadata.command_mark = Some(ShellCommandMark::Output);
                metadata.input_end_col = Some(point.column.0);
                let state = self.active_line_state_mut();
                if let Some(prompt) = state.pending_command_prompt.take() {
                    state.metadata_entry(prompt).command_anchor = true;
                }
                let start = self.active_line_state().active_input_start;
                let end = if point.column.0 == 0 {
                    logical_line.saturating_sub(1)
                } else {
                    logical_line
                };
                if let Some(start) = start {
                    self.commit_shell_input_range(start, end);
                }
                let state = self.active_line_state_mut();
                state.active_input_start = None;
                state.input_anchor = None;
                state.active_input_end = None;
            }
            ShellBoundaryKind::Finished { exit_code } => {
                metadata.command_mark = Some(ShellCommandMark::Finished { exit_code });
                // Some integrations omit C. D still confirms that the pending
                // prompt belonged to a completed command, rather than the next.
                let state = self.active_line_state_mut();
                if let Some(prompt) = state.pending_command_prompt.take() {
                    state.metadata_entry(prompt).command_anchor = true;
                }
                if let Some(start) = self.active_line_state().active_input_start {
                    let end = logical_line.saturating_sub(1);
                    self.commit_shell_input_range(start, end);
                    let state = self.active_line_state_mut();
                    state.active_input_start = None;
                    state.input_anchor = None;
                    state.active_input_end = None;
                }
            }
        }
    }

    fn update_command_output_counts(&mut self) {
        let state = self.active_line_state();
        let counts = state
            .command_blocks
            .entries
            .iter()
            .rev()
            .take(2)
            .filter_map(|block| {
                let start = block.output?;
                let end = block.end?;
                if block.output_lines != 0 || start >= end {
                    return None;
                }
                let mut first =
                    (start - state.logical_origin).max(i64::from(self.term.topmost_line().0));
                let last =
                    (end - state.logical_origin).min(i64::from(self.term.bottommost_line().0) + 1);
                // Preserve the complete hard line when input and output share it.
                while first < last
                    && first > i64::from(self.term.topmost_line().0)
                    && self.term.grid()[Line(first as i32 - 1)][Column(self.cols - 1)]
                        .flags
                        .contains(Flags::WRAPLINE)
                {
                    first += 1;
                }
                let count = (first..last)
                    .filter(|line| {
                        *line + 1 == last
                            || !self.term.grid()[Line(*line as i32)][Column(self.cols - 1)]
                                .flags
                                .contains(Flags::WRAPLINE)
                    })
                    .count();
                Some((block.id, first + state.logical_origin, count))
            })
            .collect::<Vec<_>>();
        for (id, output, count) in counts {
            if let Some(block) = self
                .active_line_state_mut()
                .command_blocks
                .entries
                .iter_mut()
                .rev()
                .take(2)
                .find(|block| block.id == id)
            {
                block.output = Some(output);
                block.output_lines = count;
            }
        }
    }

    pub fn set_collapsed_commands(
        &mut self,
        ids: std::collections::BTreeSet<command_blocks::CommandBlockId>,
    ) {
        self.collapsed_commands = ids;
    }

    fn commit_shell_input_range(&mut self, start: i64, end: i64) {
        let topmost = self.term.topmost_line();
        let bottommost = self.term.bottommost_line();
        let state = self.active_line_state();
        let retained_start = state.logical_line(topmost);
        let retained_end = state.logical_line(bottommost);
        let start = start.max(retained_start);
        let end = end.min(retained_end);
        if end < start {
            #[cfg(test)]
            {
                self.last_shell_input_commit_count = 0;
            }
            return;
        }
        #[cfg(test)]
        {
            self.last_shell_input_commit_count = usize::try_from(end - start)
                .unwrap_or(usize::MAX)
                .saturating_add(1);
        }
        let state = self.active_line_state_mut();
        for logical_line in start..=end {
            state.metadata_entry(logical_line).shell_input = true;
        }
    }
}

fn snapshot_from_term(
    term: &Term<NyaTermEventProxy>,
    requested_offset: usize,
    line_state: &ScreenLineState,
    shell_integration: bool,
    row_cache: &Mutex<TerminalSnapshotRowCache>,
) -> (TerminalSnapshot, TerminalSnapshotBuildStats) {
    snapshot_window_from_term(
        term,
        TerminalSnapshotWindow {
            display_offset: requested_offset,
            older_rows: 0,
            newer_rows: 0,
        },
        line_state,
        shell_integration,
        row_cache,
        None,
    )
}

fn active_input_soft_wrap_end(
    term: &Term<NyaTermEventProxy>,
    line_state: &ScreenLineState,
) -> Option<i64> {
    let anchor = line_state.input_anchor?;
    let end = line_state.active_input_end?;
    if anchor.line_id.epoch != line_state.epoch || end < anchor.line_id.logical_line {
        return None;
    }
    let physical = anchor
        .line_id
        .logical_line
        .checked_sub(line_state.logical_origin)?;
    let mut line = Line(i32::try_from(physical).ok()?);
    if line < term.topmost_line() || line > term.bottommost_line() || term.columns() == 0 {
        return None;
    }
    // OSC B..C describes an editing phase, which can also contain Readline's
    // completion pages. Hard newlines alone do not prove an editable continuation.
    // Scan the connected soft wraps once per snapshot, not once per snapshot row.
    let last_col = Column(term.columns() - 1);
    while line < term.bottommost_line()
        && line_state.logical_line(line) < end
        && term.grid()[line][last_col].flags.contains(Flags::WRAPLINE)
    {
        line = Line(line.0 + 1);
    }
    Some(line_state.logical_line(line))
}

#[derive(Clone, Copy)]
struct TerminalSnapshotWindow {
    display_offset: usize,
    older_rows: usize,
    newer_rows: usize,
}

fn snapshot_window_from_term(
    term: &Term<NyaTermEventProxy>,
    window: TerminalSnapshotWindow,
    line_state: &ScreenLineState,
    shell_integration: bool,
    row_cache: &Mutex<TerminalSnapshotRowCache>,
    projected_blocks: Option<Vec<command_blocks::CommandBlock>>,
) -> (TerminalSnapshot, TerminalSnapshotBuildStats) {
    let content = term.renderable_content();
    let cols = term.columns();
    let viewport_rows = term.screen_lines();
    let rows = window
        .older_rows
        .saturating_add(viewport_rows)
        .saturating_add(window.newer_rows);
    let display_offset = window.display_offset;
    let mut row_data = Vec::with_capacity(rows);
    let mut stats = TerminalSnapshotBuildStats::default();
    let mut row_cache = row_cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let topmost = term.topmost_line();
    let bottommost = term.bottommost_line();
    let active_input_highlight_end = active_input_soft_wrap_end(term, line_state);
    for row in 0..rows {
        let line = Line(row as i32 - window.display_offset as i32 - window.older_rows as i32);
        let line_in_grid = (line >= topmost && line <= bottommost).then_some(line);
        let metadata =
            line_in_grid.and_then(|line| line_state.metadata_view(line_state.logical_line(line)));
        let signature = line_in_grid
            .map(|line| {
                metadata
                    .as_ref()
                    .and_then(|metadata| metadata.signature)
                    .unwrap_or_else(|| line_signature(term, line, cols))
            })
            .unwrap_or(0);
        let timestamp_ms = metadata.as_ref().and_then(|metadata| metadata.timestamp_ms);
        let cleared = metadata.as_ref().is_some_and(|metadata| metadata.cleared);
        let command_mark = metadata.as_ref().and_then(|metadata| metadata.command_mark);
        let line_id = line_in_grid.map(|line| TerminalLineId {
            epoch: line_state.epoch,
            logical_line: line_state.logical_line(line),
        });
        let unwrapped_line_index =
            line_id.map(|id| line_state.line_numbers.stable_coordinate(id.logical_line));
        let display_line_number =
            line_id.and_then(|id| line_state.line_numbers.number(id.logical_line));
        let shell_input = line_state.shell_input_kind(line_id.map(|id| id.logical_line));
        let inferred_input = metadata
            .as_ref()
            .is_some_and(|metadata| metadata.inferred_input);
        let shell_input_columns = shell_input.and_then(|kind| {
            if kind == ShellInputLineKind::Active
                && !active_input_highlight_end
                    .zip(line_id)
                    .is_some_and(|(end, id)| id.logical_line <= end)
            {
                return None;
            }
            let start = metadata
                .as_ref()
                .and_then(|m| m.input_start_col)
                .unwrap_or(0)
                .min(cols);
            let end = metadata
                .as_ref()
                .and_then(|m| m.input_end_col)
                .unwrap_or(cols)
                .min(cols);
            Some((start, end.max(start)))
        });
        let revision = metadata
            .as_ref()
            .and_then(|metadata| metadata.revision)
            .unwrap_or(signature);
        let wrapped = line_in_grid.is_some_and(|line| {
            let previous_line = Line(line.0 - 1);
            cols > 0
                && previous_line >= topmost
                && term.grid()[previous_line][Column(cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE)
        });
        let wraps_to_next = line_in_grid.is_some_and(|line| {
            cols > 0
                && term.grid()[line][Column(cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE)
        });
        let key = TerminalSnapshotRowCacheKey {
            cleared,
            display_line_number,
            unwrapped_line_index,
            cols,
            revision,
            signature,
            timestamp_ms,
            wrapped,
            wraps_to_next,
            command_mark,
            line_id,
            shell_input,
            inferred_input,
            shell_input_columns,
            shell_integration,
        };
        let generation = row_cache.next_generation();
        let cached = row_cache.entries.get_mut(&key).and_then(|entry| {
            let row = entry.row.upgrade()?;
            entry.last_used = generation;
            Some(row)
        });
        let snapshot_row = if let Some(cached) = cached {
            stats.reused_rows = stats.reused_rows.saturating_add(1);
            cached
        } else {
            stats.rebuilt_rows = stats.rebuilt_rows.saturating_add(1);
            stats.inspected_rows = stats.inspected_rows.saturating_add(1);
            let rebuilt = Arc::new(snapshot_row_from_term(
                term,
                line_in_grid,
                cols,
                SnapshotRowMetadata {
                    cleared,
                    display_line_number,
                    unwrapped_line_index,
                    revision,
                    signature,
                    timestamp_ms,
                    wrapped,
                    wraps_to_next,
                    command_mark,
                    line_id,
                    shell_input,
                    inferred_input,
                    shell_input_columns,
                    shell_integration,
                },
            ));
            row_cache.entries.insert(
                key,
                TerminalSnapshotRowCacheEntry {
                    row: Arc::downgrade(&rebuilt),
                    last_used: generation,
                },
            );
            rebuilt
        };
        row_data.push(snapshot_row);
    }
    row_cache.prune(rows);
    drop(row_cache);

    let cursor_point = content.cursor.point;
    let cursor_row = if window.display_offset == 0 {
        usize::try_from(cursor_point.line.0 + window.older_rows as i32).unwrap_or(usize::MAX)
    } else {
        usize::MAX
    };
    let cursor_col = cursor_point.column.0;
    let cursor_shape = match content.cursor.shape {
        alacritty_terminal::vte::ansi::CursorShape::Hidden => CursorShape::Hidden,
        alacritty_terminal::vte::ansi::CursorShape::Underline => CursorShape::Underline,
        alacritty_terminal::vte::ansi::CursorShape::Beam => CursorShape::Beam,
        _ => CursorShape::Block,
    };
    let cursor_visible = cursor_shape != CursorShape::Hidden && cursor_row != usize::MAX;
    let cursor_blinking = term.cursor_style().blinking;
    let selection = None;
    let scrollback_len = if content.mode.contains(TermMode::ALT_SCREEN) {
        0
    } else {
        term.grid().history_size()
    };

    let cursor = CursorSnapshot {
        row: cursor_row,
        col: cursor_col,
        shape: cursor_shape,
        visible: cursor_visible,
        blinking: cursor_blinking,
    };
    let mut snapshot = TerminalSnapshot::from_rows(
        TerminalSnapshotMeta {
            command_blocks: Arc::from([]),
            display_rows: None,
            history: history_state_from_term(term, line_state),
            cols,
            viewport_rows,
            cursor,
            selection,
            scrollback_len,
            total_rows: scrollback_len
                .saturating_add(viewport_rows)
                .saturating_add(window.newer_rows),
            display_offset,
            file_context: None,
            shell_input_anchor: line_state.input_anchor,
            command_navigation_revision: line_state.command_navigation.revision,
            shell_command_prompt: line_state.pending_command_prompt.map(|logical_line| {
                TerminalLineId {
                    epoch: line_state.epoch,
                    logical_line,
                }
            }),
            command_navigation_target: line_state
                .command_navigation
                .position
                .and_then(|line| {
                    line_state
                        .metadata
                        .get(&line)
                        .filter(|metadata| metadata.command_anchor)
                        .map(|_| TerminalLineId {
                            epoch: line_state.epoch,
                            logical_line: line,
                        })
                })
                .filter(|_| !content.mode.contains(TermMode::ALT_SCREEN)),
            images: Vec::new(),
            line_number_base: line_state.line_numbers.base(),
        },
        row_data,
    );
    if !content.mode.contains(TermMode::ALT_SCREEN) {
        snapshot.command_blocks = projected_blocks
            .unwrap_or_else(|| {
                line_state.command_blocks.snapshot(
                    line_state.logical_line(term.topmost_line()),
                    line_state.logical_line(cursor_point.line),
                    line_state.logical_line(term.bottommost_line()),
                )
            })
            .into();
    }
    (snapshot, stats)
}

fn history_state_from_term(
    term: &Term<NyaTermEventProxy>,
    line_state: &ScreenLineState,
) -> TerminalHistoryState {
    let alternate_screen = term.mode().contains(TermMode::ALT_SCREEN);
    TerminalHistoryState {
        epoch: line_state.epoch,
        scroll_count: if alternate_screen {
            term.alternate_grid_scroll_epoch()
        } else {
            term.primary_grid_scroll_epoch()
        },
        alternate_screen,
        scrollback_len: if alternate_screen {
            0
        } else {
            term.grid().history_size()
        },
        cols: term.columns(),
        viewport_rows: term.screen_lines(),
    }
}

struct SnapshotRowMetadata {
    cleared: bool,
    display_line_number: Option<usize>,
    unwrapped_line_index: Option<i64>,
    revision: u64,
    signature: u64,
    timestamp_ms: Option<u64>,
    wrapped: bool,
    wraps_to_next: bool,
    command_mark: Option<ShellCommandMark>,
    line_id: Option<TerminalLineId>,
    shell_input: Option<ShellInputLineKind>,
    inferred_input: bool,
    shell_input_columns: Option<(usize, usize)>,
    shell_integration: bool,
}

fn snapshot_row_from_term(
    term: &Term<NyaTermEventProxy>,
    line: Option<Line>,
    cols: usize,
    metadata: SnapshotRowMetadata,
) -> TerminalSnapshotRow {
    let SnapshotRowMetadata {
        cleared,
        display_line_number,
        unwrapped_line_index,
        revision,
        signature,
        timestamp_ms,
        wrapped,
        wraps_to_next,
        command_mark,
        line_id,
        shell_input,
        inferred_input,
        shell_input_columns,
        shell_integration,
    } = metadata;
    let mut hyperlink_intern = HashMap::new();
    let mut cells = Vec::with_capacity(cols);
    if let Some(line) = line {
        let grid_row = &term.grid()[line];
        // Only exact default cells can be synthesized. Styled blanks, wrap
        // flags, links and wide spacers must go through normal conversion.
        let blank = Cell::default();
        let mut used = cols;
        while used > 0 && grid_row[Column(used - 1)] == blank {
            used -= 1;
        }
        cells.extend(grid_row.into_iter().take(used).map(|cell| {
            RenderCell {
                text: cell_text(cell),
                style: cell_style(cell),
                width: render_cell_width(cell),
                hyperlink: cell
                    .hyperlink()
                    .map(|link| intern_render_cell_hyperlink(&mut hyperlink_intern, link.uri())),
            }
        }));
    }
    let (text, styled_spans, untrimmed_bytes) = compress_render_row(&cells, cols);
    cells.resize_with(cols, || RenderCell {
        text: CellText::EMPTY,
        style: CellStyle::default(),
        width: 1,
        hyperlink: None,
    });
    let hyperlinks = if hyperlink_intern.is_empty() {
        Box::default()
    } else {
        compress_render_hyperlinks(&cells).into_boxed_slice()
    };
    TerminalSnapshotRow {
        cleared,
        display_line_number,
        unwrapped_line_index,
        line_id,
        revision,
        styled_spans: styled_spans.into_boxed_slice(),
        hyperlinks,
        cells: cells.into_boxed_slice(),
        text,
        untrimmed_bytes,
        signature,
        timestamp_ms,
        wrapped,
        wraps_to_next,
        command_mark,
        shell_input,
        inferred_input,
        shell_input_columns,
        shell_integration,
    }
}

fn line_signature(term: &Term<NyaTermEventProxy>, line: Line, cols: usize) -> u64 {
    grid_line_signature(term.grid(), line, cols)
}

fn grid_line_signature(
    grid: &alacritty_terminal::grid::Grid<Cell>,
    line: Line,
    cols: usize,
) -> u64 {
    let row = &grid[line];
    let mut significant = cols;
    while significant > 0 {
        let cell = &row[Column(significant - 1)];
        // `c == ' '` rejects almost every non-blank cell before any styling work.
        if cell.c != ' '
            || !signature::is_trivial_blank(
                cell_text_is_blank(cell),
                &cell_style(cell),
                render_cell_width(cell),
                cell.hyperlink().as_ref().map(|link| link.uri()),
            )
        {
            break;
        }
        significant -= 1;
    }
    let mut hasher = signature::RowHasher::new(significant);
    let mut style_key = None;
    let mut packed_style = signature::PackedCellStyle::new(&CellStyle::default());
    for col in 0..significant {
        let cell = &row[Column(col)];
        let key = (cell.fg, cell.bg, cell.flags);
        if style_key != Some(key) {
            style_key = Some(key);
            packed_style = signature::PackedCellStyle::new(&cell_style(cell));
        }
        let blank = cell_text_is_blank(cell);
        let extra = cell.zerowidth().unwrap_or(&[]).iter().copied();
        hasher.cell_with_style(
            (!blank).then_some(cell.c),
            extra,
            &packed_style,
            render_cell_width(cell),
            cell.hyperlink().as_ref().map(|link| link.uri()),
        );
    }
    hasher.finish()
}

fn terminal_search_regex_pattern(key: &TerminalSearchCacheKey) -> String {
    let pattern = if key.regex {
        key.pattern.clone()
    } else {
        regex::escape(&key.pattern)
    };
    if key.case_sensitive {
        format!("(?-i:{pattern})")
    } else {
        format!("(?i:{pattern})")
    }
}

fn push_terminal_grid_match_segments(
    term: &Term<NyaTermEventProxy>,
    found: alacritty_terminal::term::search::Match,
    limit: usize,
    direction: TerminalSearchDirection,
    out: &mut Vec<TerminalGridMatch>,
) {
    let (start, end) = terminal_ordered_match_points(found);
    let cols = term.columns();
    let history = term.grid().history_size();
    let mut lines = start.line.0..=end.line.0;
    while let Some(line_index) = match direction {
        TerminalSearchDirection::Forward => lines.next(),
        TerminalSearchDirection::Backward => lines.next_back(),
    } {
        if out.len() >= limit {
            break;
        }
        let line = Line(line_index);
        let start_col = if line == start.line {
            start.column.0
        } else {
            0
        };
        let end_col = if line == end.line {
            end.column.0.saturating_add(1).min(cols)
        } else {
            cols
        };
        if start_col >= end_col {
            continue;
        }
        let absolute = i64::try_from(history)
            .unwrap_or(i64::MAX)
            .saturating_add(i64::from(line.0));
        let Ok(line_index) = usize::try_from(absolute) else {
            continue;
        };
        out.push(TerminalGridMatch {
            line_index,
            start_col,
            end_col,
        });
    }
}

fn terminal_ordered_match_points(found: alacritty_terminal::term::search::Match) -> (Point, Point) {
    let start = *found.start();
    let end = *found.end();
    if start.line < end.line || (start.line == end.line && start.column <= end.column) {
        (start, end)
    } else {
        (end, start)
    }
}

fn terminal_grid_match_is_whole_word(
    term: &Term<NyaTermEventProxy>,
    found: &alacritty_terminal::term::search::Match,
) -> bool {
    let (start, end) = terminal_ordered_match_points(found.clone());
    let before = start.sub(term, Boundary::Grid, 1);
    let after = end.add(term, Boundary::Grid, 1);
    let before = (before != start)
        .then(|| terminal_word_char_at(term, before))
        .flatten();
    let after = (after != end)
        .then(|| terminal_word_char_at(term, after))
        .flatten();
    !before.is_some_and(terminal_search_is_word_char)
        && !after.is_some_and(terminal_search_is_word_char)
}

fn terminal_word_char_at(term: &Term<NyaTermEventProxy>, point: Point) -> Option<char> {
    if point.line < term.topmost_line() || point.line > term.bottommost_line() {
        return None;
    }
    let cell = &term.grid()[point.line][point.column];
    (!cell_text_is_blank(cell)).then_some(cell.c)
}

fn terminal_search_is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

#[cfg(test)]
fn render_row_signature(row: &[RenderCell]) -> u64 {
    let mut significant = row.len();
    while significant > 0 {
        let cell = &row[significant - 1];
        if !signature::is_trivial_blank(
            cell.text.is_empty(),
            &cell.style,
            cell.width,
            cell.hyperlink_uri(),
        ) {
            break;
        }
        significant -= 1;
    }
    let mut hasher = signature::RowHasher::new(significant);
    for cell in &row[..significant] {
        let mut chars = cell.text.chars();
        let base = chars.next();
        hasher.cell(base, chars, &cell.style, cell.width, cell.hyperlink_uri());
    }
    hasher.finish()
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn cell_text(cell: &Cell) -> CellText {
    if cell_text_is_blank(cell) {
        return CellText::EMPTY;
    }
    let Some(zerowidth) = cell.zerowidth().filter(|chars| !chars.is_empty()) else {
        return CellText::from_char(cell.c);
    };
    let mut text = cell.c.to_string();
    text.extend(zerowidth.iter().copied());
    CellText::from(text)
}

fn cell_text_is_blank(cell: &Cell) -> bool {
    cell.flags.contains(Flags::WIDE_CHAR_SPACER)
        || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
        || (cell.c == ' ' && cell.zerowidth().is_none_or(|chars| chars.is_empty()))
}

fn render_cell_width(cell: &Cell) -> u8 {
    if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
        || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
    {
        0
    } else if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    }
}

fn push_render_cell_text(output: &mut String, cell: &RenderCell) {
    match cell.text().as_bytes() {
        [] if cell.width == 0 => {}
        [] => output.push(' '),
        [byte] => output.push(char::from(*byte)),
        _ => output.push_str(cell.text()),
    }
}

fn intern_render_cell_hyperlink(intern: &mut HashMap<Arc<str>, Arc<str>>, uri: &str) -> Arc<str> {
    if let Some(existing) = intern.get(uri) {
        return Arc::clone(existing);
    }
    let uri: Arc<str> = Arc::from(uri);
    intern.insert(Arc::clone(&uri), Arc::clone(&uri));
    uri
}

fn cell_style(cell: &Cell) -> CellStyle {
    let flags = cell.flags;
    // Default colors map to `(None, None)`; skip the match for the common case.
    let (fg, bg) = if cell.fg == Color::Named(NamedColor::Foreground)
        && cell.bg == Color::Named(NamedColor::Background)
    {
        ((None, None), (None, None))
    } else {
        (color_to_style_fg(cell.fg), color_to_style_bg(cell.bg))
    };
    CellStyle {
        fg: fg.0,
        fg_rgb: fg.1,
        bg: bg.0,
        bg_rgb: bg.1,
        bold: flags.contains(Flags::BOLD),
        reverse: flags.contains(Flags::INVERSE),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strikeout: flags.contains(Flags::STRIKEOUT),
        italic: flags.contains(Flags::ITALIC),
        hidden: flags.contains(Flags::HIDDEN),
    }
}

fn color_to_style_fg(color: Color) -> (Option<u8>, Option<u32>) {
    color_to_style(color)
}

fn color_to_style_bg(color: Color) -> (Option<u8>, Option<u32>) {
    color_to_style(color)
}

fn color_to_style(color: Color) -> (Option<u8>, Option<u32>) {
    match color {
        Color::Named(named) => (named_color_index(named), None),
        Color::Indexed(index) if index <= 15 => (Some(index), None),
        Color::Indexed(index) => (None, Some(indexed_color_rgb(index))),
        Color::Spec(Rgb { r, g, b }) => (
            None,
            Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32),
        ),
    }
}

fn named_color_index(color: NamedColor) -> Option<u8> {
    match color {
        NamedColor::Black => Some(0),
        NamedColor::Red => Some(1),
        NamedColor::Green => Some(2),
        NamedColor::Yellow => Some(3),
        NamedColor::Blue => Some(4),
        NamedColor::Magenta => Some(5),
        NamedColor::Cyan => Some(6),
        NamedColor::White => Some(7),
        NamedColor::BrightBlack => Some(8),
        NamedColor::BrightRed => Some(9),
        NamedColor::BrightGreen => Some(10),
        NamedColor::BrightYellow => Some(11),
        NamedColor::BrightBlue => Some(12),
        NamedColor::BrightMagenta => Some(13),
        NamedColor::BrightCyan => Some(14),
        NamedColor::BrightWhite => Some(15),
        _ => None,
    }
}

impl TerminalCore {
    fn resolve_color_rgb(&self, index: usize) -> Rgb {
        if let Some(color) = self.term.colors()[index] {
            return color;
        }
        self.color_palette.resolve(index)
    }
}

fn compress_render_row(row: &[RenderCell], cols: usize) -> (String, Vec<StyledSpan>, usize) {
    let mut text = String::with_capacity(row.len());
    let mut spans = Vec::new();
    for run in row.chunk_by(|a, b| a.style == b.style) {
        let start = text.len();
        for cell in run {
            push_render_cell_text(&mut text, cell);
        }
        // Styled blanks must survive trimming of the searchable row text.
        spans.push(StyledSpan {
            text: text[start..].to_owned(),
            style: run[0].style,
        });
    }
    let padding = cols - row.len();
    let untrimmed_bytes = text.len() + padding;
    text.truncate(text.trim_end().len());
    if spans.is_empty() {
        spans.push(StyledSpan {
            text: String::new(),
            style: CellStyle::default(),
        });
    }
    while spans.last().is_some_and(|span| {
        span.text.trim_end().is_empty() && span.style == CellStyle::default() && spans.len() > 1
    }) {
        spans.pop();
    }
    // A default tail extends the last default span. After a styled span
    // such a tail would have been removed by the blank-run trimming above.
    if padding > 0
        && let Some(last) = spans.last_mut().filter(|s| s.style == CellStyle::default())
    {
        last.text.extend(std::iter::repeat_n(' ', padding));
    }
    (text, spans, untrimmed_bytes)
}

fn compress_render_hyperlinks(row: &[RenderCell]) -> Vec<HyperlinkSpan> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < row.len() {
        let Some(uri) = row[i].hyperlink.clone() else {
            i += 1;
            continue;
        };
        let start = i;
        let mut end = i;
        while end + 1 < row.len() && row[end + 1].hyperlink.as_deref() == Some(uri.as_ref()) {
            end += 1;
        }
        spans.push(HyperlinkSpan {
            start_col: start,
            end_col: end,
            uri: uri.to_string(),
        });
        i = end + 1;
    }
    spans
}

fn dedup_overlapping_viewports(lines: Vec<String>, rows: usize) -> Vec<String> {
    if rows == 0 || lines.len() <= rows {
        return lines;
    }
    let mut out = Vec::new();
    for chunk in lines.chunks(rows) {
        if out.is_empty() {
            out.extend_from_slice(chunk);
        } else if let Some(line) = chunk.first()
            && out.last() != Some(line)
        {
            out.push(line.clone());
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellBoundaryKind {
    PromptStart,
    InputStart,
    OutputStart,
    Finished { exit_code: Option<i32> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamBoundaryKind {
    Shell(ShellBoundaryKind),
    /// A VTE clear-saved-lines request erased the scrollback.
    ScrollbackCleared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StreamBoundary {
    offset: usize,
    kind: StreamBoundaryKind,
}

#[derive(Default)]
struct ScrollbackClearBoundary {
    cleared: bool,
}

impl Perform for ScrollbackClearBoundary {
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        // Match VTE's ClearMode::Saved dispatch, including leading zeroes,
        // extra parameters and executable control bytes within the CSI.
        self.cleared = !ignore
            && intermediates.is_empty()
            && action == 'J'
            && params.iter().next().is_some_and(|param| param[0] == 3);
    }

    fn terminated(&self) -> bool {
        self.cleared
    }
}

#[derive(Default)]
struct NyaTermSidecar {
    osc: Option<Vec<u8>>,
    escaped: bool,
    clear_scrollback_parser: Parser,
    file_context: Option<Arc<nyaterm_core::terminal::file_context::ShellFileContext>>,
    window_title: Option<String>,
    cwd: Option<String>,
    pending_cwd: Option<String>,
    shell_integration_enabled: bool,
    command_running: bool,
    pending_command_started: bool,
    pending_command_finished: bool,
    pending_lifecycle: Vec<ShellLifecycleEvent>,
}

impl NyaTermSidecar {
    fn record_lifecycle(&mut self, event: ShellLifecycleEvent) {
        if self.pending_lifecycle.len() < 1024 {
            self.pending_lifecycle.push(event);
        } else if self.pending_lifecycle.last() != Some(&ShellLifecycleEvent::Lost) {
            self.pending_lifecycle.push(ShellLifecycleEvent::Lost);
        }
    }
    fn advance(&mut self, bytes: &[u8]) -> Vec<StreamBoundary> {
        let mut boundaries = Vec::new();
        let mut consumed = 0;
        while consumed < bytes.len() {
            let mut boundary = ScrollbackClearBoundary::default();
            consumed += self
                .clear_scrollback_parser
                .advance_until_terminated(&mut boundary, &bytes[consumed..]);
            if boundary.cleared {
                boundaries.push(StreamBoundary {
                    offset: consumed,
                    kind: StreamBoundaryKind::ScrollbackCleared,
                });
            }
        }
        for (offset, &byte) in bytes.iter().enumerate() {
            if self.osc.is_some() {
                if byte == 0x07 || (self.escaped && byte == b'\\') {
                    self.escaped = false;
                    let payload = self.osc.take().unwrap();
                    if let Some(kind) = self.handle_osc(&payload) {
                        boundaries.push(StreamBoundary {
                            offset: offset + 1,
                            kind: StreamBoundaryKind::Shell(kind),
                        });
                    }
                } else if byte == 0x1b {
                    self.escaped = true;
                } else {
                    let buffer = self.osc.as_mut().unwrap();
                    if self.escaped {
                        buffer.push(0x1b);
                        self.escaped = false;
                    }
                    buffer.push(byte);
                    let limit = if buffer.starts_with(b"9;9;") {
                        cwd::MAX_DIRECTORY_PAYLOAD + 4
                    } else {
                        4096
                    };
                    if buffer.len() > limit {
                        self.osc = None;
                        self.file_context = None;
                    }
                }
            } else {
                if self.escaped && byte == b']' {
                    self.osc = Some(Vec::new());
                }
                if self.escaped && byte == b'c' {
                    self.file_context = None;
                }
                self.escaped = byte == 0x1b;
            }
        }
        // Shell and erase boundaries must reach the terminal in wire order.
        boundaries.sort_unstable_by_key(|boundary| boundary.offset);
        boundaries
    }

    fn handle_osc(&mut self, payload: &[u8]) -> Option<ShellBoundaryKind> {
        if let Some(payload) = payload.strip_prefix(b"9;9;") {
            if let Some(path) = cwd::parse_windows_directory(payload) {
                self.cwd = Some(path.clone());
                self.pending_cwd = Some(path);
            }
            return None;
        }
        let text = String::from_utf8_lossy(payload);
        if text.starts_with("7777;NyaTermFileContext;") {
            self.file_context =
                nyaterm_core::terminal::file_context::ShellFileContext::parse_osc(&text)
                    .map(Arc::new);
            return None;
        }
        let mut parts = text.split(';');
        let code = parts.next().unwrap_or("").trim();
        match code {
            "0" | "2" => {
                let title = parts.collect::<Vec<_>>().join(";").trim().to_string();
                if !title.is_empty() {
                    let clipped: String = title.chars().take(120).collect();
                    self.window_title = Some(clipped);
                }
            }
            "7" => {
                let payload = parts.collect::<Vec<_>>().join(";");
                if let Some(path) = parse_osc7_path(payload.trim()) {
                    self.cwd = Some(path.clone());
                    self.pending_cwd = Some(path);
                }
            }
            "133" => {
                let mark = parts
                    .next()
                    .and_then(|part| part.chars().next())
                    .unwrap_or('\0');
                let status = parts.next().and_then(|s| s.trim().parse::<i32>().ok());
                return self.handle_osc133_mark(mark, status);
            }
            _ if code.starts_with("133") => {
                let mark = code.chars().nth(3).unwrap_or('\0');
                let status = parts.next().and_then(|s| s.trim().parse::<i32>().ok());
                return self.handle_osc133_mark(mark, status);
            }
            "633" => {
                let mark = parts
                    .next()
                    .and_then(|part| part.chars().next())
                    .unwrap_or('\0');
                let status = parts.next().and_then(|s| s.trim().parse::<i32>().ok());
                return self.handle_osc133_mark(mark, status);
            }
            _ => {}
        }
        None
    }

    fn handle_osc133_mark(
        &mut self,
        mark: char,
        exit_code: Option<i32>,
    ) -> Option<ShellBoundaryKind> {
        match mark {
            'A' | 'B' => {
                if mark == 'A' {
                    self.file_context = None;
                }
                self.shell_integration_enabled = true;
                if mark == 'B' {
                    self.command_running = false;
                    Some(ShellBoundaryKind::InputStart)
                } else {
                    Some(ShellBoundaryKind::PromptStart)
                }
            }
            'C' => {
                self.file_context = None;
                self.shell_integration_enabled = true;
                self.command_running = true;
                self.pending_command_started = true;
                self.record_lifecycle(ShellLifecycleEvent::Started);
                Some(ShellBoundaryKind::OutputStart)
            }
            'D' => {
                self.shell_integration_enabled = true;
                self.command_running = false;
                self.pending_command_finished = true;
                self.record_lifecycle(ShellLifecycleEvent::Finished { exit_code });
                Some(ShellBoundaryKind::Finished { exit_code })
            }
            _ => None,
        }
    }
}

fn parse_osc7_path(payload: &str) -> Option<String> {
    let rest = payload.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let path = &rest[slash..];
    if path.is_empty() {
        None
    } else {
        Some(percent_decode_path(path))
    }
}

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn encode_mouse_report(
    screen: &TerminalScreen,
    button: u8,
    col: u16,
    row: u16,
    press: bool,
) -> Vec<u8> {
    encode_mouse_report_with_modifiers(screen, button, col, row, press, false, false, false, false)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_mouse_report_with_modifiers(
    screen: &TerminalScreen,
    button: u8,
    col: u16,
    row: u16,
    press: bool,
    motion: bool,
    shift: bool,
    alt: bool,
    ctrl: bool,
) -> Vec<u8> {
    if !screen.mouse_reporting() {
        return Vec::new();
    }
    let x = col.saturating_add(1);
    let y = row.saturating_add(1);
    // SGR (1006) keeps the real button on release and uses M/m as the press bit.
    // Legacy X10-style encodings always report button 3 for release.
    let mut code = if press || screen.mouse_sgr() {
        button
    } else {
        3
    };
    if motion {
        code = code.saturating_add(32);
    }
    if shift {
        code = code.saturating_add(4);
    }
    if alt {
        code = code.saturating_add(8);
    }
    if ctrl {
        code = code.saturating_add(16);
    }
    if screen.mouse_sgr() {
        let suffix = if press { 'M' } else { 'm' };
        format!("\x1b[<{code};{x};{y}{suffix}").into_bytes()
    } else {
        encode_legacy_mouse_report(code, col, row, screen.mouse_utf8())
    }
}

/// Encode X10 or DECSET 1005 coordinates independently of the session charset.
pub fn encode_legacy_mouse_report(code: u8, col: u16, row: u16, utf8: bool) -> Vec<u8> {
    if utf8 && (col >= 2015 || row >= 2015) {
        return Vec::new();
    }
    let mut bytes = vec![
        0x1b,
        b'[',
        b'M',
        32u16.saturating_add(u16::from(code)).min(255) as u8,
    ];
    for coordinate in [col, row] {
        let value = 33u16.saturating_add(coordinate);
        if utf8 {
            let mut buffer = [0; 4];
            bytes.extend_from_slice(
                char::from_u32(u32::from(value))
                    .unwrap()
                    .encode_utf8(&mut buffer)
                    .as_bytes(),
            );
        } else {
            bytes.push(value.min(255) as u8);
        }
    }
    bytes
}

/// Encode plain Up/Down for alternate-screen mouse wheel emulation.
pub fn alternate_scroll_key_bytes(up: bool, application_cursor: bool) -> Vec<u8> {
    match (up, application_cursor) {
        (true, true) => b"\x1bOA".to_vec(),
        (true, false) => b"\x1b[A".to_vec(),
        (false, true) => b"\x1bOB".to_vec(),
        (false, false) => b"\x1b[B".to_vec(),
    }
}

#[cfg(test)]
mod tests;
