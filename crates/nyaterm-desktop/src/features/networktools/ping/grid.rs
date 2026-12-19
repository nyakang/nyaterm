//! 5 档配色的 Ping 网格渲染组件。

use crate::features::networktools::common::RowAction;

use gpui::{
    Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px, rgb,
};
use nyaterm_transport::ping::PingResult;
use nyaterm_ui::{NyaContextMenu, NyaMenuItem, NyaScrollable, NyaTooltip, ThemePalette};
use rust_i18n::t;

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
    pub fn from_result(r: Option<&PingResult>) -> Self {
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

    /// Cell colors derived from the theme palette, so the grid follows light,
    /// dark and custom palettes instead of fixed hues.
    ///
    /// Every tier tints the shell surface toward a semantic token and takes its
    /// border from the same accent; the label color is re-checked against the
    /// resulting fill, so there is never light-on-light or dark-on-dark text.
    /// Returns `(background, border, text)`.
    pub fn cell_colors(self, palette: ThemePalette) -> (Hsla, Hsla, Hsla) {
        let (bg, border, text) = match self {
            // Neutral tier keeps the theme's own surface, border and text.
            PingCellStatus::Pending => palette.tinted_surface(palette.border, 0.0),
            PingCellStatus::ReachableLow => palette.tinted_surface(palette.success, 0.14),
            PingCellStatus::ReachableMid => palette.tinted_surface(palette.warning, 0.16),
            // Between warning and danger so slow and timed out stay distinct.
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

use nyaterm_ui::typography::{UI_CAPTION_LINE, UI_CAPTION_REMS};
/// Total horizontal padding around the measured label.
const CELL_PADDING_X: f32 = 12.0;
/// Just enough vertical padding to keep the border off the glyphs.
const CELL_PADDING_Y: f32 = 6.0;
const CELL_GAP: f32 = 4.0;
/// Measured when the sweep has no targets yet, so the grid keeps one stable size.
const CELL_SAMPLE_LABEL: &str = "255.255.255.255";

/// One width for every cell, derived from the longest label the grid will draw:
/// the shaped text width plus horizontal padding. The height is a fixed line box
/// plus vertical padding, so neither dimension follows the window size.
fn cell_width(window: &Window, targets: &[String]) -> f32 {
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

/// The cell's hover hint: only the measured RTT or the timeout outcome, never
/// the address (it is already the visible label).
fn cell_tooltip(result: Option<&PingResult>) -> Option<String> {
    let result = result?;
    if result.success
        && let Some(ms) = result.latency_ms
    {
        return Some(t!("networktools.ping.header.elapsed", ms = ms).to_string());
    }
    Some(t!("networktools.ping.grid.unreachable").to_string())
}

/// Actions offered on a reachable cell's context menu. Both hand the address to
/// the matching diagnostic tool, which owns its own window and scan.
#[derive(Clone)]
pub struct PingGridActions {
    pub network_scan: RowAction<String>,
    pub port_scan: RowAction<String>,
}

/// 渲染 Ping 网格，接受 owned 数据避免 lifetime 问题。
pub fn render_ping_grid(
    window: &Window,
    palette: ThemePalette,
    targets: Vec<String>,
    results: Vec<(String, PingResult)>,
    actions: &PingGridActions,
) -> impl IntoElement {
    let result_map: std::collections::HashMap<String, PingResult> = results.into_iter().collect();
    let cell_width = cell_width(window, &targets);
    let cell_height = UI_CAPTION_LINE.to_pixels(window.rem_size()) + px(CELL_PADDING_Y);
    let network_scan = actions.network_scan.clone();
    let port_scan = actions.port_scan.clone();

    let cells = targets
        .into_iter()
        .enumerate()
        .map(move |(idx, ip)| {
            let result = result_map.get(&ip);
            let status = PingCellStatus::from_result(result);
            let (bg, border, fg) = status.cell_colors(palette);
            let tooltip = cell_tooltip(result);

            let mut cell = div()
                .id(("ping-cell", idx))
                // Fixed size: grid cells never stretch or shrink with the window.
                .flex_none()
                .w(px(cell_width))
                .h(cell_height)
                .rounded(px(3.0))
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .text_size(UI_CAPTION_REMS)
                .line_height(UI_CAPTION_LINE)
                .flex()
                .items_center()
                .justify_center()
                .child(ip.clone());
            if let Some(tooltip) = tooltip {
                cell = cell
                    .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx));
            }

            // Only a host that answered is worth scanning; a pending or timed
            // out cell gets no menu rather than two dead entries.
            if !result.is_some_and(|result| result.success) {
                return cell.into_any_element();
            }
            let scan_ip = ip.clone();
            let scan_action = network_scan.clone();
            let ports_ip = ip;
            let ports_action = port_scan.clone();
            let items = vec![
                NyaMenuItem::action(t!("networktools.ping.menu.networkScan").to_string())
                    .on_click(move |_, _, cx| scan_action(scan_ip.clone(), cx)),
                NyaMenuItem::action(t!("networktools.ping.menu.portScan").to_string())
                    .on_click(move |_, _, cx| ports_action(ports_ip.clone(), cx)),
            ];
            NyaContextMenu::new(cell, items).into_any_element()
        })
        .collect::<Vec<_>>();

    // The page fills the available height and scrolls vertically once the fixed
    // cells wrap past it; the bar overlays the content, so no gutter is reserved.
    // Rows pack from the top with the fixed gap: a taller window leaves the
    // remaining space empty instead of stretching or distributing the lines.
    div()
        .w_full()
        .h_full()
        .flex()
        .flex_wrap()
        .content_start()
        .items_start()
        .justify_start()
        .gap(px(CELL_GAP))
        .p(px(12.0))
        .overflow_y_scrollbar()
        .children(cells)
}
