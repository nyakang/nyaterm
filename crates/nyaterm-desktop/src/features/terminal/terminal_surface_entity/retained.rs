//! Bounded retained terminal snapshots and row synthesis. The surface owns paint history.
use nyaterm_core::models::settings::TerminalWrapMode;
use nyaterm_terminal::snapshot_window::terminal_snapshot_absolute_window;
use nyaterm_terminal::{TerminalHistoryState, TerminalSnapshot};
use nyaterm_terminal_gpui::geometry::terminal_snapshot_covers_display_offset;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct RetainedSnapshotContext<'a> {
    pub(super) current: &'a Option<Arc<TerminalSnapshot>>,
    pub(super) history: TerminalHistoryState,
    pub(super) wrap_mode: TerminalWrapMode,
    pub(super) wrap_layout_pending: bool,
}

#[derive(Default)]
pub(super) struct RetainedSnapshotCache {
    pub(super) snapshots: Vec<Arc<TerminalSnapshot>>,
    pub(super) row_origin: usize,
    pub(super) rows: BTreeMap<usize, TerminalRetainedRow>,
    pub(super) estimated_bytes: usize,
}

pub(super) const TERMINAL_SURFACE_RETAINED_SNAPSHOT_LIMIT: usize = 12;
pub(super) const TERMINAL_SURFACE_RETAINED_ROW_LIMIT: usize = 4096;
pub(super) const TERMINAL_SURFACE_RETAINED_ROW_BYTE_LIMIT: usize = 32 * 1024 * 1024;
pub(super) const TERMINAL_SURFACE_SYNTHESIZED_WINDOW_MIN_EXTRA_ROWS: usize = 32;
pub(super) const TERMINAL_SURFACE_SYNTHESIZED_WINDOW_MAX_EXTRA_ROWS: usize = 192;

/// Estimate once when retaining a row; eviction never scans its cells.
#[derive(Clone)]
pub(super) struct TerminalRetainedRow {
    row: Arc<nyaterm_terminal::TerminalSnapshotRow>,
    estimated_bytes: usize,
}

impl std::ops::Deref for TerminalRetainedRow {
    type Target = Arc<nyaterm_terminal::TerminalSnapshotRow>;
    fn deref(&self) -> &Self::Target {
        &self.row
    }
}

impl RetainedSnapshotCache {
    pub(super) fn clear(&mut self) {
        self.snapshots.clear();
        self.rows.clear();
        self.row_origin = 0;
        self.estimated_bytes = 0;
    }
    /// Apply a validated scroll transition without owning a second history clock.
    pub(super) fn advance_history(
        &mut self,
        previous: TerminalHistoryState,
        history: TerminalHistoryState,
    ) -> bool {
        let Some(change) = history.changes_since(previous) else {
            self.clear();
            return false;
        };
        let Some(origin) = self.row_origin.checked_add(change.evicted) else {
            self.clear();
            return false;
        };
        // Old live rows are mutable and cannot be promoted into immutable history.
        let live_start = self.row_origin.saturating_add(previous.scrollback_len);
        let live = self.rows.split_off(&live_start);
        for row in live.values() {
            self.estimated_bytes = self.estimated_bytes.saturating_sub(row.estimated_bytes);
        }
        self.row_origin = origin;
        while self
            .rows
            .first_key_value()
            .is_some_and(|(key, _)| *key < origin)
        {
            if let Some((_, row)) = self.rows.pop_first() {
                self.estimated_bytes = self.estimated_bytes.saturating_sub(row.estimated_bytes);
            }
        }
        self.snapshots = self
            .snapshots
            .drain(..)
            .filter_map(|snapshot| snapshot.reanchored_history(history).map(Arc::new))
            .collect();

        true
    }
    pub(super) fn remember_retained_snapshot(&mut self, snapshot: Arc<TerminalSnapshot>) {
        if snapshot.row_count() == 0 {
            return;
        }
        // Rich logical frames already share their source row Arcs. Retaining
        // and estimating every cell here would scan a long line on the UI
        // thread, even though physical-row synthesis cannot serve this mode.
        if snapshot.logical_lines.is_none() && snapshot.display_rows.is_none() {
            self.remember_retained_snapshot_rows(snapshot.as_ref());
        }
        self.snapshots.retain(|retained| {
            !(retained.display_offset == snapshot.display_offset
                && retained.total_rows == snapshot.total_rows
                && retained.row_count() == snapshot.row_count())
        });
        self.snapshots.push(snapshot);
        let excess = self
            .snapshots
            .len()
            .saturating_sub(TERMINAL_SURFACE_RETAINED_SNAPSHOT_LIMIT);
        if excess > 0 {
            self.snapshots.drain(0..excess);
        }
    }
    pub(super) fn remember_retained_snapshot_rows(&mut self, snapshot: &TerminalSnapshot) -> usize {
        self.remember_retained_snapshot_rows_with_limits(
            snapshot,
            TERMINAL_SURFACE_RETAINED_ROW_LIMIT,
            TERMINAL_SURFACE_RETAINED_ROW_BYTE_LIMIT,
        )
    }
    pub(super) fn remember_retained_snapshot_rows_with_limits(
        &mut self,
        snapshot: &TerminalSnapshot,
        max_rows: usize,
        max_bytes: usize,
    ) -> usize {
        let Some((window_start, _)) = terminal_snapshot_absolute_window(snapshot) else {
            return 0;
        };
        let window_start = window_start.saturating_add(self.row_origin);
        self.remember_retained_rows_with_limits(snapshot.rows(), window_start, max_rows, max_bytes)
    }
    pub(super) fn remember_retained_rows_with_limits(
        &mut self,
        rows: &[Arc<nyaterm_terminal::TerminalSnapshotRow>],
        window_start: usize,
        max_rows: usize,
        max_bytes: usize,
    ) -> usize {
        let window_end = window_start.saturating_add(rows.len());
        let mut refreshed_rows = 0usize;
        for (row, snapshot_row) in rows.iter().enumerate() {
            let Some(abs_row) = window_start.checked_add(row) else {
                continue;
            };
            if self.rows.get(&abs_row).is_some_and(|retained| {
                Arc::ptr_eq(retained, snapshot_row) || retained.as_ref() == snapshot_row.as_ref()
            }) {
                continue;
            }
            let estimated_bytes = terminal_snapshot_row_estimated_bytes(snapshot_row);
            if let Some(replaced) = self.rows.insert(
                abs_row,
                TerminalRetainedRow {
                    row: Arc::clone(snapshot_row),
                    estimated_bytes,
                },
            ) {
                self.estimated_bytes = self
                    .estimated_bytes
                    .saturating_sub(replaced.estimated_bytes);
            }
            self.estimated_bytes = self.estimated_bytes.saturating_add(estimated_bytes);
            refreshed_rows = refreshed_rows.saturating_add(1);
        }
        while self.rows.len() > max_rows || self.estimated_bytes > max_bytes {
            let Some(first_key) = self.rows.keys().next().copied() else {
                break;
            };
            let Some(last_key) = self.rows.keys().next_back().copied() else {
                break;
            };
            // Equal keys and equal distances both keep the oldest key, so a
            // single-entry cache still makes progress.
            let drop_key =
                if terminal_retained_row_window_distance(first_key, window_start, window_end)
                    >= terminal_retained_row_window_distance(last_key, window_start, window_end)
                {
                    first_key
                } else {
                    last_key
                };
            if let Some(removed) = self.rows.remove(&drop_key) {
                self.estimated_bytes = self.estimated_bytes.saturating_sub(removed.estimated_bytes);
            }
        }
        refreshed_rows
    }
    pub(super) fn retained_row(
        &self,
        row: usize,
    ) -> Option<&Arc<nyaterm_terminal::TerminalSnapshotRow>> {
        self.rows
            .get(&row.checked_add(self.row_origin)?)
            .map(|retained| &retained.row)
    }
    pub(super) fn retained_rows_cover_absolute_range(
        &self,
        desired_start: usize,
        desired_end: usize,
    ) -> bool {
        let Some(first_row) = self.retained_row(desired_start) else {
            return false;
        };
        let cols = first_row.cells.len();
        if cols == 0 {
            return false;
        }
        (desired_start..desired_end).all(|abs_row| {
            self.retained_row(abs_row)
                .is_some_and(|row| row.cells.len() == cols)
        })
    }
    pub(super) fn retained_rows_window_around(
        &self,
        desired_start: usize,
        desired_end: usize,
        real_total_rows: usize,
        extra_rows: usize,
    ) -> Option<(usize, usize)> {
        if !self.retained_rows_cover_absolute_range(desired_start, desired_end) {
            return None;
        }
        let cols = self.retained_row(desired_start)?.cells.len();
        let row_is_compatible = |absolute_row: usize| {
            self.retained_row(absolute_row)
                .is_some_and(|row| row.cells.len() == cols)
        };

        let mut window_start = desired_start;
        while desired_start.saturating_sub(window_start) < extra_rows && window_start > 0 {
            let previous = window_start - 1;
            if !row_is_compatible(previous) {
                break;
            }
            window_start = previous;
        }

        let mut window_end = desired_end;
        while window_end.saturating_sub(desired_end) < extra_rows
            && window_end < real_total_rows
            && row_is_compatible(window_end)
        {
            window_end = window_end.saturating_add(1);
        }
        Some((window_start, window_end))
    }
    pub(super) fn snapshot_has_current_coordinates(
        &self,
        context: RetainedSnapshotContext<'_>,
        snapshot: &TerminalSnapshot,
    ) -> bool {
        context.history == snapshot.history
            || (context.history.preserves_coordinates_from(snapshot.history)
                && snapshot.total_rows.saturating_sub(snapshot.display_offset)
                    <= snapshot.history.scrollback_len)
    }
    pub(super) fn snapshot_covering_display_offset(
        &self,
        context: RetainedSnapshotContext<'_>,
        display_offset: usize,
        viewport_rows: usize,
        scrollback_len: usize,
    ) -> Option<Arc<TerminalSnapshot>> {
        if context.wrap_layout_pending {
            return None;
        }
        context
            .current
            .as_ref()
            .filter(|snapshot| {
                self.snapshot_has_current_coordinates(context, snapshot)
                    && terminal_snapshot_covers_display_offset(
                        snapshot,
                        display_offset,
                        viewport_rows,
                        scrollback_len,
                    )
            })
            .cloned()
            .or_else(|| {
                self.snapshots
                    .iter()
                    .filter(|snapshot| {
                        self.snapshot_has_current_coordinates(context, snapshot)
                            && terminal_snapshot_covers_display_offset(
                                snapshot,
                                display_offset,
                                viewport_rows,
                                scrollback_len,
                            )
                    })
                    .min_by_key(|snapshot| snapshot.display_offset.abs_diff(display_offset))
                    .cloned()
            })
            .or_else(|| {
                self.synthesize_snapshot_covering_display_offset(
                    context,
                    display_offset,
                    viewport_rows,
                    scrollback_len,
                )
            })
    }
    pub(super) fn retained_snapshot_covering_display_offset(
        &self,
        context: RetainedSnapshotContext<'_>,
        display_offset: usize,
        viewport_rows: usize,
        scrollback_len: usize,
    ) -> Option<Arc<TerminalSnapshot>> {
        if context.wrap_layout_pending {
            return None;
        }
        context
            .current
            .as_ref()
            .filter(|snapshot| {
                self.snapshot_has_current_coordinates(context, snapshot)
                    && terminal_snapshot_covers_display_offset(
                        snapshot,
                        display_offset,
                        viewport_rows,
                        scrollback_len,
                    )
            })
            .cloned()
            .or_else(|| {
                self.snapshots
                    .iter()
                    .filter(|snapshot| {
                        self.snapshot_has_current_coordinates(context, snapshot)
                            && terminal_snapshot_covers_display_offset(
                                snapshot,
                                display_offset,
                                viewport_rows,
                                scrollback_len,
                            )
                    })
                    .min_by_key(|snapshot| snapshot.display_offset.abs_diff(display_offset))
                    .cloned()
            })
    }
    pub(super) fn can_synthesize_snapshot_covering_display_offset(
        &self,
        context: RetainedSnapshotContext<'_>,
        display_offset: usize,
        viewport_rows: usize,
        scrollback_len: usize,
    ) -> bool {
        if context.wrap_mode == nyaterm_core::models::settings::TerminalWrapMode::None
            || context
                .current
                .as_ref()
                .is_some_and(|snapshot| snapshot.display_rows.is_some())
        {
            return false;
        }
        let viewport_rows = viewport_rows.max(1);
        let real_total_rows = scrollback_len.saturating_add(viewport_rows);
        let desired_end = real_total_rows.saturating_sub(display_offset);
        let desired_start = desired_end.saturating_sub(viewport_rows);
        self.retained_rows_cover_absolute_range(desired_start, desired_end)
            || self.snapshot_sources_cover_absolute_range(context, desired_start, desired_end)
    }
    pub(super) fn snapshot_sources_cover_absolute_range(
        &self,
        context: RetainedSnapshotContext<'_>,
        desired_start: usize,
        desired_end: usize,
    ) -> bool {
        let source_cols = context
            .current
            .iter()
            .chain(self.snapshots.iter())
            .filter(|snapshot| self.snapshot_has_current_coordinates(context, snapshot))
            .filter(|snapshot| {
                terminal_snapshot_absolute_window(snapshot)
                    .is_some_and(|(start, end)| start < desired_end && desired_start < end)
            })
            .map(|snapshot| snapshot.cols)
            .find(|cols| *cols > 0);
        let Some(cols) = source_cols else {
            return false;
        };
        if context
            .current
            .iter()
            .chain(self.snapshots.iter())
            .filter(|snapshot| self.snapshot_has_current_coordinates(context, snapshot))
            .any(|snapshot| snapshot.cols > 0 && snapshot.cols != cols)
        {
            return false;
        }
        (desired_start..desired_end).all(|abs_row| {
            context
                .current
                .iter()
                .chain(self.snapshots.iter())
                .filter(|snapshot| self.snapshot_has_current_coordinates(context, snapshot))
                .any(|snapshot| {
                    terminal_snapshot_row_for_absolute_row(snapshot, abs_row).is_some_and(|row| {
                        snapshot
                            .row(row)
                            .is_some_and(|snapshot_row| snapshot_row.cells.len() == cols)
                    })
                })
        })
    }
    pub(super) fn synthesize_snapshot_covering_display_offset(
        &self,
        context: RetainedSnapshotContext<'_>,
        display_offset: usize,
        viewport_rows: usize,
        scrollback_len: usize,
    ) -> Option<Arc<TerminalSnapshot>> {
        // Physical-row cache synthesis can split a logical line. Reuse a complete
        // committed frame or request one from the worker instead.
        if context.wrap_mode == nyaterm_core::models::settings::TerminalWrapMode::None
            || context
                .current
                .as_ref()
                .is_some_and(|snapshot| snapshot.display_rows.is_some())
        {
            return None;
        }

        let viewport_rows = viewport_rows.max(1);
        let real_total_rows = scrollback_len.saturating_add(viewport_rows);
        let desired_end = real_total_rows.checked_sub(display_offset)?;
        let desired_start = desired_end.checked_sub(viewport_rows)?;
        let extra_rows = terminal_surface_synthesized_window_extra_rows(viewport_rows);
        let retained_window = self.retained_rows_window_around(
            desired_start,
            desired_end,
            real_total_rows,
            extra_rows,
        );
        if let Some((window_start, window_end)) = retained_window
            && let Some(snapshot) = self.synthesize_snapshot_from_retained_rows(
                context,
                viewport_rows,
                scrollback_len,
                window_start,
                window_end,
            )
        {
            return Some(snapshot);
        }
        let mut sources: Vec<&Arc<TerminalSnapshot>> = Vec::new();
        if let Some(snapshot) = context.current.as_ref()
            && self.snapshot_has_current_coordinates(context, snapshot)
        {
            sources.push(snapshot);
        }
        sources.extend(self.snapshots.iter());
        // Only rows numbered against the live origin may be stitched; a stale
        // snapshot from before a rebase would restart the gutter mid-window.
        let line_number_base = context
            .current
            .as_ref()
            .and_then(|snapshot| snapshot.line_number_base);
        sources.retain(|snapshot| snapshot.line_number_base == line_number_base);

        let cols = sources
            .iter()
            .filter(|snapshot| {
                terminal_snapshot_absolute_window(snapshot)
                    .is_some_and(|(start, end)| start < desired_end && desired_start < end)
            })
            .map(|snapshot| snapshot.cols)
            .find(|cols| *cols > 0)?;
        if sources
            .iter()
            .any(|snapshot| snapshot.cols > 0 && snapshot.cols != cols)
        {
            return None;
        }

        let mut rows = Vec::with_capacity(viewport_rows);

        for abs_row in desired_start..desired_end {
            let (snapshot, row) = sources
                .iter()
                .filter_map(|snapshot| {
                    terminal_snapshot_row_for_absolute_row(snapshot, abs_row)
                        .map(|row| (*snapshot, row))
                })
                .min_by_key(|(snapshot, _)| snapshot.display_offset.abs_diff(display_offset))?;
            rows.push(snapshot.rows().get(row)?.clone());
        }

        Some(Arc::new(TerminalSnapshot::from_rows(
            nyaterm_terminal::TerminalSnapshotMeta {
                command_blocks: context
                    .current
                    .as_ref()
                    .map(|s| s.command_blocks.clone())
                    .unwrap_or_default(),
                display_rows: context
                    .current
                    .as_ref()
                    .and_then(|s| s.display_rows.clone()),
                history: context.history,
                file_context: None,
                shell_input_anchor: None,
                command_navigation_target: None,
                command_navigation_revision: 0,
                shell_command_prompt: None,
                cols,
                viewport_rows,
                cursor: hidden_terminal_cursor_snapshot(),
                selection: None,
                scrollback_len,
                total_rows: real_total_rows,
                display_offset,
                images: Vec::new(),
                line_number_base,
            },
            rows,
        )))
    }
    pub(super) fn synthesize_snapshot_from_retained_rows(
        &self,
        context: RetainedSnapshotContext<'_>,
        viewport_rows: usize,
        scrollback_len: usize,
        window_start: usize,
        window_end: usize,
    ) -> Option<Arc<TerminalSnapshot>> {
        let first_row = self.retained_row(window_start)?;
        let cols = first_row.cells.len();
        let rows = window_end.checked_sub(window_start)?;
        if cols == 0 || rows < viewport_rows.max(1) {
            return None;
        }
        let real_total_rows = scrollback_len.saturating_add(viewport_rows);
        let display_offset = real_total_rows.checked_sub(window_end)?;
        let mut row_data = Vec::with_capacity(rows);

        for abs_row in window_start..window_end {
            let row = self.retained_row(abs_row)?;
            if row.cells.len() != cols {
                return None;
            }
            row_data.push(Arc::clone(row));
        }
        Some(Arc::new(TerminalSnapshot::from_rows(
            nyaterm_terminal::TerminalSnapshotMeta {
                command_blocks: context
                    .current
                    .as_ref()
                    .map(|s| s.command_blocks.clone())
                    .unwrap_or_default(),
                display_rows: context
                    .current
                    .as_ref()
                    .and_then(|s| s.display_rows.clone()),
                history: context.history,
                file_context: None,
                shell_input_anchor: None,
                command_navigation_target: None,
                command_navigation_revision: 0,
                shell_command_prompt: None,
                cols,
                viewport_rows,
                cursor: hidden_terminal_cursor_snapshot(),
                selection: None,
                scrollback_len,
                total_rows: real_total_rows,
                display_offset,
                images: Vec::new(),
                line_number_base: context
                    .current
                    .as_ref()
                    .and_then(|snapshot| snapshot.line_number_base),
            },
            row_data,
        )))
    }
}
/// Distance from an absolute row to the retained snapshot's row window.
///
/// Eviction must drop the rows farthest from the text the surface is about to
/// paint, not always the smallest absolute row. Scrolling upward inserts rows
/// below the previous window; dropping the smallest key would evict exactly the
/// rows being fetched and pin the cache to the bottom of the scrollback.
fn terminal_retained_row_window_distance(
    abs_row: usize,
    window_start: usize,
    window_end: usize,
) -> usize {
    let last_row = window_end.saturating_sub(1);
    if abs_row < window_start {
        window_start - abs_row
    } else {
        abs_row.saturating_sub(last_row)
    }
}
fn terminal_snapshot_row_estimated_bytes(row: &nyaterm_terminal::TerminalSnapshotRow) -> usize {
    let mut bytes = std::mem::size_of_val(row)
        .saturating_add(std::mem::size_of_val(row.cells.as_ref()))
        .saturating_add(std::mem::size_of_val(row.styled_spans.as_ref()))
        .saturating_add(std::mem::size_of_val(row.hyperlinks.as_ref()))
        .saturating_add(row.text.capacity());
    for cell in &row.cells {
        bytes = bytes.saturating_add(cell.text.len());
        if let Some(uri) = cell.hyperlink.as_deref() {
            bytes = bytes.saturating_add(uri.len());
        }
    }
    for span in &row.styled_spans {
        bytes = bytes.saturating_add(span.text.capacity());
    }
    for hyperlink in &row.hyperlinks {
        bytes = bytes.saturating_add(hyperlink.uri.capacity());
    }
    bytes
}
fn hidden_terminal_cursor_snapshot() -> nyaterm_terminal::CursorSnapshot {
    nyaterm_terminal::CursorSnapshot {
        row: usize::MAX,
        col: 0,
        shape: nyaterm_terminal::CursorShape::Hidden,
        visible: false,
        blinking: false,
    }
}
pub(super) fn terminal_surface_synthesized_window_extra_rows(viewport_rows: usize) -> usize {
    viewport_rows.max(1).saturating_mul(2).clamp(
        TERMINAL_SURFACE_SYNTHESIZED_WINDOW_MIN_EXTRA_ROWS,
        TERMINAL_SURFACE_SYNTHESIZED_WINDOW_MAX_EXTRA_ROWS,
    )
}
fn terminal_snapshot_row_for_absolute_row(
    snapshot: &TerminalSnapshot,
    absolute_row: usize,
) -> Option<usize> {
    let (start, end) = terminal_snapshot_absolute_window(snapshot)?;
    if absolute_row < start || absolute_row >= end {
        return None;
    }
    Some(absolute_row - start)
}

#[cfg(test)]
mod tests;
