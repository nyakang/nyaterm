//! 5 档配色的 Ping 网格渲染组件。
//!
//! The grid is virtualised by row: a /16 sweep holds 65 534 targets, and only
//! the rows inside the viewport are built each frame.

use nyaterm_ui::visual::radius;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Font, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, canvas, div, px, rgb,
    uniform_list,
};
use nyaterm_i18n::t;
use nyaterm_ui::typography::{UI_CAPTION_LINE, UI_CAPTION_REMS};
use nyaterm_ui::{NyaContextMenu, NyaMenuItem, NyaScrollable, NyaTooltip, ThemePalette};

use crate::common::RowAction;

/// Pure sample projection of a single ping result.
#[derive(Clone, Debug)]
pub struct PingCellSample {
    pub success: bool,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

/// 5 档 cell 状态
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PingCellStatus {
    Pending,
    ReachableLow,
    ReachableMid,
    ReachableHigh,
    Unreachable,
}

impl PingCellStatus {
    pub fn from_sample(r: Option<&PingCellSample>) -> Self {
        match r {
            None => PingCellStatus::Pending,
            Some(res) if res.success => match res.latency_ms {
                Some(lat) if lat < 50 => PingCellStatus::ReachableLow,
                Some(lat) if lat < 200 => PingCellStatus::ReachableMid,
                Some(_) => PingCellStatus::ReachableHigh,
                None => PingCellStatus::Unreachable,
            },
            Some(_) => PingCellStatus::Unreachable,
        }
    }

    /// Cell colors derived from the theme palette. Returns `(background, border, text)`.
    pub fn cell_colors(self, palette: ThemePalette) -> (Hsla, Hsla, Hsla) {
        let (bg, border, text) = match self {
            PingCellStatus::Pending => palette.tinted_surface(palette.border, 0.0),
            PingCellStatus::ReachableLow => palette.tinted_surface(palette.success, 0.14),
            PingCellStatus::ReachableMid => palette.tinted_surface(palette.warning, 0.16),
            PingCellStatus::ReachableHigh => palette.tinted_surface(
                ThemePalette::blend_color(palette.warning, palette.danger, 0.6),
                0.18,
            ),
            PingCellStatus::Unreachable => palette.tinted_surface(palette.danger, 0.2),
        };
        (
            Hsla::from(rgb(bg)),
            Hsla::from(rgb(border)),
            Hsla::from(rgb(text)),
        )
    }
}

const CELL_PADDING_X: f32 = 12.0;
const CELL_PADDING_Y: f32 = 6.0;
const CELL_GAP: f32 = 4.0;
const GRID_PADDING: f32 = 12.0;
const CELL_SAMPLE_LABEL: &str = "255.255.255.255";

fn measure_cell_width(window: &Window, targets: &[String]) -> f32 {
    let longest = targets
        .iter()
        .map(String::as_str)
        .max_by_key(|label| label.len())
        .unwrap_or(CELL_SAMPLE_LABEL);

    let run = window.text_style().to_run(longest.len());
    let width = f32::from(
        window
            .text_system()
            .shape_line(
                longest.to_string().into(),
                UI_CAPTION_REMS.to_pixels(window.rem_size()),
                &[run],
                None,
            )
            .width,
    );

    width + CELL_PADDING_X
}

fn columns_for(width: f32, cell_width: f32) -> usize {
    let inner = width - GRID_PADDING * 2.0;
    (((inner + CELL_GAP) / (cell_width + CELL_GAP)).floor() as usize).max(1)
}

struct MeasuredLabel {
    targets: Arc<[String]>,
    rem_size: Pixels,
    font: Font,
    width: f32,
}

/// Layout the window keeps between frames.
pub struct PingGridState {
    scroll: UniformListScrollHandle,
    width: Rc<Cell<Option<f32>>>,
    label: Option<MeasuredLabel>,
}

impl Default for PingGridState {
    fn default() -> Self {
        Self::new()
    }
}

impl PingGridState {
    pub fn new() -> Self {
        Self {
            scroll: UniformListScrollHandle::new(),
            width: Rc::new(Cell::new(None)),
            label: None,
        }
    }

    fn cell_width(&mut self, window: &Window, targets: &Arc<[String]>) -> f32 {
        let rem_size = window.rem_size();
        let font = window.text_style().font();
        if let Some(label) = self.label.as_ref()
            && Arc::ptr_eq(&label.targets, targets)
            && label.rem_size == rem_size
            && label.font == font
        {
            return label.width;
        }
        let width = measure_cell_width(window, targets);
        self.label = Some(MeasuredLabel {
            targets: Arc::clone(targets),
            rem_size,
            font,
            width,
        });
        width
    }
}

fn cell_tooltip(result: Option<&PingCellSample>) -> Option<String> {
    let result = result?;
    if result.success
        && let Some(ms) = result.latency_ms
    {
        return Some(t!("networktools.ping.header.elapsed", ms = ms).to_string());
    }
    if let Some(reason) = result.error.as_deref() {
        return Some(t!("networktools.ping.grid.error", reason = reason).to_string());
    }
    Some(t!("networktools.ping.grid.unreachable").to_string())
}

/// Actions offered on a reachable cell's context menu.
#[derive(Clone)]
pub struct PingGridActions {
    pub network_scan: RowAction<String>,
    pub port_scan: RowAction<String>,
}

pub type PingSampleLookup = Rc<dyn Fn(&App, &str) -> Option<PingCellSample>>;

fn ping_cell(
    index: usize,
    ip: &str,
    result: Option<&PingCellSample>,
    (cell_width, cell_height): (f32, Pixels),
    palette: ThemePalette,
    actions: &PingGridActions,
) -> AnyElement {
    let status = PingCellStatus::from_sample(result);
    let (bg, border, fg) = status.cell_colors(palette);

    let mut cell = div()
        .id(("ping-cell", index))
        .flex_none()
        .w(px(cell_width))
        .h(cell_height)
        .rounded(radius::XS)
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(UI_CAPTION_REMS)
        .line_height(UI_CAPTION_LINE)
        .flex()
        .items_center()
        .justify_center()
        .child(ip.to_string());
    if let Some(tooltip) = cell_tooltip(result) {
        cell = cell.tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx));
    }

    if !result.is_some_and(|result| result.success) {
        return cell.into_any_element();
    }
    let scan_ip = ip.to_string();
    let scan_action = actions.network_scan.clone();
    let ports_ip = ip.to_string();
    let ports_action = actions.port_scan.clone();
    let items = vec![
        NyaMenuItem::action(t!("networktools.ping.menu.networkScan").to_string())
            .on_click(move |_, _, cx| scan_action(scan_ip.clone(), cx)),
        NyaMenuItem::action(t!("networktools.ping.menu.portScan").to_string())
            .on_click(move |_, _, cx| ports_action(ports_ip.clone(), cx)),
    ];
    NyaContextMenu::new(cell, items).into_any_element()
}

/// Render the grid for `targets` using a caller-supplied sample lookup callback.
pub fn render_ping_grid(
    state: &mut PingGridState,
    lookup: PingSampleLookup,
    targets: Arc<[String]>,
    palette: ThemePalette,
    actions: &PingGridActions,
    window: &Window,
) -> impl IntoElement {
    let cell_width = state.cell_width(window, &targets);
    let cell_height = UI_CAPTION_LINE.to_pixels(window.rem_size()) + px(CELL_PADDING_Y);
    let width = state
        .width
        .get()
        .unwrap_or_else(|| f32::from(window.viewport_size().width));
    let columns = columns_for(width, cell_width);
    let row_count = targets.len().div_ceil(columns);

    let tracked_width = Rc::clone(&state.width);
    let width_probe = canvas(
        move |bounds, window, _cx| {
            let width = f32::from(bounds.size.width);
            tracked_width.set(Some(width));
            if columns_for(width, cell_width) != columns {
                window.request_animation_frame();
            }
        },
        |_bounds, _state, _window, _cx| {},
    )
    .absolute()
    .inset_0()
    .size_full();

    let actions = actions.clone();
    let list = uniform_list(
        "ping-grid-rows",
        row_count,
        move |range: std::ops::Range<usize>, _window, cx| {
            range
                .map(|row| {
                    let start = row * columns;
                    let end = (start + columns).min(targets.len());
                    div()
                        .w_full()
                        .h(cell_height + px(CELL_GAP))
                        .flex()
                        .items_start()
                        .justify_start()
                        .gap(px(CELL_GAP))
                        .children(targets[start..end].iter().enumerate().map(|(offset, ip)| {
                            let sample = lookup(cx, ip);
                            ping_cell(
                                start + offset,
                                ip,
                                sample.as_ref(),
                                (cell_width, cell_height),
                                palette,
                                &actions,
                            )
                        }))
                })
                .collect::<Vec<_>>()
        },
    )
    .w_full()
    .flex_1()
    .min_h_0()
    .track_scroll(&state.scroll);

    div()
        .id("ping-grid")
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .p(px(GRID_PADDING))
        .child(width_probe)
        .child(list)
        .vertical_scrollbar(&state.scroll)
}

#[cfg(test)]
mod tests {
    use crate::tables::ping_grid::columns_for;

    #[test]
    fn columns_fill_the_padded_width_and_never_drop_to_zero() {
        assert_eq!(columns_for(424.0, 100.0), 3);
        assert_eq!(columns_for(436.0, 100.0), 4);
        assert_eq!(columns_for(124.0, 100.0), 1);
        assert_eq!(
            columns_for(10.0, 100.0),
            1,
            "a narrow window keeps one column"
        );
    }
}
