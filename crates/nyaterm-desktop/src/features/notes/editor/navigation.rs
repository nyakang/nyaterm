//! Navigation geometry is a projection of the current source and visible preview.
use std::ops::Range;

use gpui::{Bounds, FocusHandle, Pixels, ScrollHandle};
use nyaterm_ui::markdown::navigation::NyaMarkdownLayout;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum NoteSurface {
    #[default]
    Source,
    Preview,
}

#[derive(Clone, Debug)]
pub(super) struct ScrollBlock {
    pub source_range: Range<usize>,
    pub source_top: f64,
    pub source_bottom: f64,
    pub preview_top: f64,
    pub preview_bottom: f64,
}

impl ScrollBlock {
    fn extent(&self, side: NoteSurface) -> (f64, f64) {
        match side {
            NoteSurface::Source => (self.source_top, self.source_bottom),
            NoteSurface::Preview => (self.preview_top, self.preview_bottom),
        }
    }
}

pub(super) fn other(side: NoteSurface) -> NoteSurface {
    match side {
        NoteSurface::Source => NoteSurface::Preview,
        NoteSurface::Preview => NoteSurface::Source,
    }
}

/// Prefer the most specific visible row/block, interpolating only inside that
/// block. Gaps use adjacent semantic boundaries rather than whole-page ratios.
pub(super) fn map_scroll(blocks: &[ScrollBlock], side: NoteSurface, y: f64) -> Option<f64> {
    if !y.is_finite() {
        return None;
    }
    let target = other(side);
    let containing = blocks
        .iter()
        .filter(|block| {
            let (start, end) = block.extent(side);
            start <= y && y < end && end > start
        })
        .min_by(|a, b| {
            let (a_start, a_end) = a.extent(side);
            let (b_start, b_end) = b.extent(side);
            (a_end - a_start).total_cmp(&(b_end - b_start))
        });
    if let Some(block) = containing {
        let (start, end) = block.extent(side);
        let (target_start, target_end) = block.extent(target);
        return Some(
            target_start
                + (target_end - target_start) * ((y - start) / (end - start)).clamp(0., 1.),
        );
    }
    let before = blocks
        .iter()
        .filter(|block| block.extent(side).1 <= y)
        .max_by(|a, b| a.extent(side).1.total_cmp(&b.extent(side).1));
    let after = blocks
        .iter()
        .filter(|block| block.extent(side).0 > y)
        .min_by(|a, b| a.extent(side).0.total_cmp(&b.extent(side).0));
    match (before, after) {
        (Some(before), Some(after)) => {
            let start = before.extent(side).1;
            let end = after.extent(side).0;
            let target_start = before.extent(target).1;
            let target_end = after.extent(target).0;
            Some(target_start + (target_end - target_start) * ((y - start) / (end - start).max(1.)))
        }
        (None, Some(after)) => Some((y / after.extent(side).0.max(1.)) * after.extent(target).0),
        (Some(before), None) => Some(before.extent(target).1 + y - before.extent(side).1),
        (None, None) => None,
    }
}

pub(super) fn effective_split_fraction(percent: u8, width: f32) -> f32 {
    let minimum = (220. / width.max(1.)).clamp(0.2, 0.5);
    (f32::from(percent.clamp(20, 80)) / 100.).clamp(minimum, 1. - minimum)
}

pub(super) struct NoteNavigationState {
    pub preview_scroll: ScrollHandle,
    pub outline_scroll: ScrollHandle,
    pub preview_layout: Option<NyaMarkdownLayout>,
    pub blocks: Vec<ScrollBlock>,
    pub source_layout_version: Option<u64>,
    pub driver: NoteSurface,
    pub last_source_y: Option<f64>,
    pub last_preview_y: Option<f64>,
    pub expected_source_y: Option<f64>,
    pub expected_preview_y: Option<f64>,
    pub epoch: u64,
    pub active_heading: Option<usize>,
    pub selected_heading: Option<usize>,
    pub pending_heading: Option<(String, usize)>,
    pub pending_focus: Option<NoteSurface>,
    pub root_bounds: Bounds<Pixels>,
    pub dragging_split: bool,
    pub pending_split_save: bool,
    pub splitter_focus: FocusHandle,
    pub outline_focus: FocusHandle,
}

impl NoteNavigationState {
    pub fn new(splitter_focus: FocusHandle, outline_focus: FocusHandle) -> Self {
        Self {
            preview_scroll: ScrollHandle::new(),
            outline_scroll: ScrollHandle::new(),
            preview_layout: None,
            blocks: Vec::new(),
            source_layout_version: None,
            driver: NoteSurface::Source,
            last_source_y: None,
            last_preview_y: None,
            expected_source_y: None,
            expected_preview_y: None,
            epoch: 0,
            active_heading: None,
            selected_heading: None,
            pending_heading: None,
            pending_focus: None,
            root_bounds: Bounds::default(),
            dragging_split: false,
            pending_split_save: false,
            splitter_focus,
            outline_focus,
        }
    }

    pub fn user_driver(&mut self, side: NoteSurface) {
        self.driver = side;
        self.epoch = self.epoch.wrapping_add(1);
        self.expected_source_y = None;
        self.expected_preview_y = None;
    }

    pub fn invalidate_document(&mut self) {
        self.preview_layout = None;
        self.blocks.clear();
        self.source_layout_version = None;
        self.active_heading = None;
        self.selected_heading = None;
        self.last_source_y = None;
        self.last_preview_y = None;
        self.pending_heading = None;
        self.expected_source_y = None;
        self.expected_preview_y = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteSurface, ScrollBlock, effective_split_fraction, map_scroll};

    #[test]
    fn synchronization_uses_local_block_geometry_and_gaps_in_both_directions() {
        let blocks = vec![
            ScrollBlock {
                source_range: 0..10,
                source_top: 0.,
                source_bottom: 40.,
                preview_top: 0.,
                preview_bottom: 100.,
            },
            ScrollBlock {
                source_range: 20..30,
                source_top: 60.,
                source_bottom: 80.,
                preview_top: 120.,
                preview_bottom: 140.,
            },
        ];
        assert_eq!(map_scroll(&blocks, NoteSurface::Source, 20.), Some(50.));
        assert_eq!(map_scroll(&blocks, NoteSurface::Preview, 50.), Some(20.));
        assert_eq!(map_scroll(&blocks, NoteSurface::Source, 50.), Some(110.));
        assert_eq!(map_scroll(&blocks, NoteSurface::Source, 75.), Some(135.));
    }

    #[test]
    fn nested_code_rows_win_over_the_outer_block() {
        let blocks = vec![
            ScrollBlock {
                source_range: 0..100,
                source_top: 0.,
                source_bottom: 100.,
                preview_top: 0.,
                preview_bottom: 300.,
            },
            ScrollBlock {
                source_range: 20..30,
                source_top: 20.,
                source_bottom: 40.,
                preview_top: 80.,
                preview_bottom: 100.,
            },
        ];
        assert_eq!(map_scroll(&blocks, NoteSurface::Source, 30.), Some(90.));
    }

    #[test]
    fn narrow_layout_clamps_display_without_changing_the_saved_preference() {
        assert_eq!(effective_split_fraction(20, 320.), 0.5);
        assert!((effective_split_fraction(20, 720.) - 220. / 720.).abs() < 0.001);
        assert_eq!(effective_split_fraction(20, 1400.), 0.2);
    }
}
