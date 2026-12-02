//! Snapshot identities and source-row windows for keyword highlighting.

use crate::geometry::terminal_snapshot_anchor_row_for_display_offset;
use crate::keywords::terminal_keyword_highlight_expanded_ranges;
use nyaterm_terminal::TerminalSnapshot;
use nyaterm_terminal::snapshot_window::terminal_snapshot_absolute_window;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalKeywordHighlightRequestKey {
    rules_key: u64,
    display_offset: usize,
    row_start: usize,
    row_end: usize,
    line_signatures_key: u64,
}

pub fn terminal_keyword_highlight_request_key(
    snapshot: &TerminalSnapshot,
    rules_key: u64,
    rows: Range<usize>,
) -> TerminalKeywordHighlightRequestKey {
    let ranges = terminal_keyword_highlight_expanded_ranges(snapshot, &[rows]);
    let rows =
        ranges.first().map_or(0, |range| range.start)..ranges.last().map_or(0, |range| range.end);
    let row_start = rows.start.min(snapshot.row_count());
    let row_end = rows.end.min(snapshot.row_count()).max(row_start);
    let mut hasher = DefaultHasher::new();
    ranges.hash(&mut hasher);
    snapshot.history.alternate_screen.hash(&mut hasher);
    if rows.contains(&snapshot.cursor.row) {
        snapshot.cursor.row.hash(&mut hasher);
    }
    if snapshot.logical_lines.is_some() || snapshot.display_rows.is_some() {
        // The worker owns the full source range. Frame identity is sufficient
        // here and keeps preparing a huge logical line off the UI thread.
        Arc::as_ptr(&snapshot.row_data)
            .cast::<()>()
            .hash(&mut hasher);
    } else {
        for row in ranges
            .iter()
            .flat_map(|range| &snapshot.rows()[range.clone()])
        {
            (
                row.signature,
                row.wrapped,
                row.command_mark,
                row.shell_input,
                row.shell_input_columns,
                row.shell_integration,
            )
                .hash(&mut hasher);
        }
    }
    TerminalKeywordHighlightRequestKey {
        rules_key,
        display_offset: snapshot.display_offset,
        row_start,
        row_end,
        line_signatures_key: hasher.finish(),
    }
}

pub fn terminal_keyword_highlight_visible_rows(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
    scrollback_len: usize,
) -> Range<usize> {
    if let Some(rows) =
        terminal_projected_highlight_rows(snapshot, display_offset, viewport_rows, 0)
    {
        return rows;
    }
    if let Some(rows) = terminal_logical_highlight_rows(snapshot, display_offset, viewport_rows, 0)
    {
        return rows;
    }
    let anchor = terminal_snapshot_anchor_row_for_display_offset(
        snapshot,
        display_offset,
        viewport_rows,
        scrollback_len,
    );
    let start = anchor.saturating_sub(1).min(snapshot.row_count());
    let end = anchor
        .saturating_add(viewport_rows.max(1))
        .saturating_add(1)
        .min(snapshot.row_count())
        .max(start);
    start..end
}

/// Highlight rows for a folded viewport. Painting walks the fold projection,
/// so the scheduled window must cover the source rows it actually paints; the
/// unfolded index misses the rows a collapse pulls into the viewport (#1259).
fn terminal_projected_highlight_rows(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
    prefetch_viewports: usize,
) -> Option<Range<usize>> {
    let projection = snapshot.display_rows.as_ref()?;
    let viewport_rows = viewport_rows.max(1);
    let extra_rows = viewport_rows.saturating_mul(prefetch_viewports);
    let top = projection.top(display_offset, viewport_rows);
    let start_display = top.saturating_sub(extra_rows);
    let end_display = (top + viewport_rows + extra_rows).min(projection.rows());
    let (source_start, _) = terminal_snapshot_absolute_window(snapshot)?;
    let start = projection
        .source_row(start_display)
        .saturating_sub(source_start)
        .min(snapshot.row_count());
    let end = projection
        .source_row(end_display)
        .saturating_sub(source_start)
        .min(snapshot.row_count())
        .max(start);
    Some(start..end)
}

pub fn terminal_keyword_highlight_prefetch_rows(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
    scrollback_len: usize,
    prefetch_viewports: usize,
) -> Range<usize> {
    if let Some(rows) = terminal_projected_highlight_rows(
        snapshot,
        display_offset,
        viewport_rows,
        prefetch_viewports,
    ) {
        return rows;
    }
    if let Some(rows) =
        terminal_logical_highlight_rows(snapshot, display_offset, viewport_rows, prefetch_viewports)
    {
        return rows;
    }
    let viewport_rows = viewport_rows.max(1);
    let anchor = terminal_snapshot_anchor_row_for_display_offset(
        snapshot,
        display_offset,
        viewport_rows,
        scrollback_len,
    );
    let extra_rows = viewport_rows.saturating_mul(prefetch_viewports);
    let start = anchor
        .saturating_sub(extra_rows)
        .saturating_sub(1)
        .min(snapshot.row_count());
    let end = anchor
        .saturating_add(viewport_rows)
        .saturating_add(extra_rows)
        .saturating_add(1)
        .min(snapshot.row_count())
        .max(start);
    start..end
}

fn terminal_logical_highlight_rows(
    snapshot: &TerminalSnapshot,
    offset: usize,
    viewport: usize,
    prefetch: usize,
) -> Option<Range<usize>> {
    let index = snapshot.logical_lines.as_ref()?;
    let max = index.logical_rows().saturating_sub(viewport);
    let top = if offset == 0 {
        max
    } else {
        index
            .logical_row(snapshot.history.scrollback_len.saturating_sub(offset))
            .min(max)
    };
    let source_start = snapshot
        .total_rows
        .saturating_sub(snapshot.display_offset)
        .saturating_sub(snapshot.row_count());
    let extra = viewport.saturating_mul(prefetch);
    let start = index
        .physical_row(top.saturating_sub(extra))
        .saturating_sub(source_start)
        .min(snapshot.row_count());
    let end = index
        .physical_row((top + viewport + extra).min(index.logical_rows()))
        .saturating_sub(source_start)
        .min(snapshot.row_count());
    Some(start..end.max(start))
}

#[cfg(test)]
mod tests;
