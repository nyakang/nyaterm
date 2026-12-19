//! Port scan results table: fixed column widths, header row and row cells.
//!
//! The layout mirrors the host scan table (fixed header, virtualised body) but
//! has no horizontal scrolling: three narrow columns always fit the window.
//! There is no action column: like the host scan's protocol cells, the state
//! cell itself is the trigger for the ports that can become a session.

use crate::features::networktools::common::RowAction;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::rc::Rc;

use gpui::{
    AnyElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
    prelude::*, px, rgb, svg,
};
use nyaterm_connections_gpui::models::ConnectionKindTab;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::models::host_scan::connection_kind_for_host_scan_port;
use nyaterm_transport::tcp_probe::PortState;
use nyaterm_ui::{NyaTooltip, ThemePalette};
use rust_i18n::t;

use crate::features::networktools::host_scan::open_target::HostScanTarget;
use crate::features::networktools::state::PortScanRow;

use nyaterm_ui::sizing::UiMetrics;
pub const PORT_COLUMN_WIDTH: f32 = 90.;
pub const SERVICE_COLUMN_WIDTH: f32 = 160.;
pub const STATE_COLUMN_WIDTH: f32 = 110.;

/// Row interactions. The table stays free of window and session state: an open
/// cell only calls back into the app.
#[derive(Clone)]
pub struct PortScanRowActions {
    /// Opens the endpoint behind an open, recognised port: the saved connection
    /// when one already targets it, the prefilled editor otherwise.
    pub open_target: RowAction<HostScanTarget>,
    /// Saved connection name per endpoint, so a cell's tooltip can say "open
    /// <name>" instead of "create".
    pub existing: Rc<HashMap<(ConnectionBatchKind, Ipv4Addr, u16), String>>,
}

fn header_cell(label: impl Into<SharedString>, width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .truncate()
        .child(label.into())
        .into_any_element()
}

/// The sticky header row.
pub fn header_row(metrics: UiMetrics, palette: ThemePalette) -> AnyElement {
    div()
        .flex_none()
        .h(px(metrics.table_header_height()))
        .w_full()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(gpui::rgba(palette.hairline_border_rgba()))
        .bg(rgb(palette.section_header))
        .child(header_cell(
            t!("networktools.portScan.columns.port").to_string(),
            PORT_COLUMN_WIDTH,
            palette,
        ))
        .child(header_cell(
            t!("networktools.portScan.columns.service").to_string(),
            SERVICE_COLUMN_WIDTH,
            palette,
        ))
        .child(header_cell(
            t!("networktools.portScan.columns.state").to_string(),
            STATE_COLUMN_WIDTH,
            palette,
        ))
        .into_any_element()
}

fn text_cell(value: String, width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(rgb(palette.text))
        .truncate()
        .child(value)
        .into_any_element()
}

/// Placeholder for "we do not know", never an empty cell.
fn unknown_cell(width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(rgb(palette.text_dimmed))
        .child("—")
        .into_any_element()
}

/// Port state, drawn with the same tick/cross/dash language as the host scan
/// so a port answer means the same thing in both tools.
///
/// An open port that maps to a connection type is the row's trigger, exactly
/// like the host scan's protocol cells: clicking it opens the saved connection
/// or the prefilled editor, and the tooltip says which of the two it will do.
/// The icon is `flex_none` because a long label in a fixed-width cell would
/// otherwise shrink it to zero, which gpui reports as a zero-size render.
fn state_cell(
    row: &PortScanRow,
    ip: Option<Ipv4Addr>,
    index: usize,
    palette: ThemePalette,
    actions: &PortScanRowActions,
) -> AnyElement {
    let label = match row.state {
        PortState::Open => t!("networktools.portScan.stateLabel.open"),
        PortState::Closed => t!("networktools.portScan.stateLabel.closed"),
        PortState::Filtered => t!("networktools.portScan.stateLabel.filtered"),
    };
    let cell = div()
        .id(("port-scan-state", index))
        .flex_none()
        .h_full()
        .w(gpui::rems(STATE_COLUMN_WIDTH / 16.))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS);
    match row.state {
        PortState::Open => {
            let cell = cell
                .text_color(rgb(palette.success))
                .child(
                    svg()
                        .flex_none()
                        .size(px(12.))
                        .path("icons/check.svg")
                        .text_color(rgb(palette.success)),
                )
                .child(div().min_w_0().truncate().child(label.to_string()));
            let (Some(kind), Some(ip)) = (connection_kind_for_host_scan_port(row.port), ip) else {
                return cell.into_any_element();
            };
            let name = ConnectionKindTab::from_batch_kind(kind).label().to_string();
            let tooltip = match actions.existing.get(&(kind, ip, row.port)) {
                Some(existing) => t!(
                    "networktools.hostScan.openExisting",
                    name = existing.as_str()
                ),
                None => t!("networktools.hostScan.addConnection", protocol = name),
            }
            .to_string();
            let target = HostScanTarget {
                ip,
                hostname: None,
                kind,
                port: row.port,
            };
            let actions = actions.clone();
            cell.cursor_pointer()
                .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
                .on_click(move |_, _, cx| {
                    (actions.open_target)(target.clone(), cx);
                })
                .into_any_element()
        }
        PortState::Closed => cell
            .text_color(rgb(palette.text_dimmed))
            .child(
                svg()
                    .flex_none()
                    .size(px(10.))
                    .path("icons/close.svg")
                    .text_color(rgb(palette.text_dimmed)),
            )
            .child(div().min_w_0().truncate().child(label.to_string()))
            .into_any_element(),
        PortState::Filtered => cell
            .text_color(rgb(palette.text_dimmed))
            .child(div().flex_none().child("—"))
            .child(div().min_w_0().truncate().child(label.to_string()))
            .into_any_element(),
    }
}

/// One result row.
pub fn port_scan_row(
    metrics: UiMetrics,
    index: usize,
    row: &PortScanRow,
    ip: Option<Ipv4Addr>,
    palette: ThemePalette,
    actions: &PortScanRowActions,
) -> AnyElement {
    div()
        .id(("port-scan-row", index))
        .flex()
        .items_center()
        .h(px(metrics.table_row_height()))
        .w_full()
        .border_b_1()
        .border_color(gpui::rgba(palette.hairline_border_rgba()))
        .bg(rgb(
            crate::features::networktools::host_scan::table::row_background(index, palette),
        ))
        .hover(move |style| style.bg(rgb(palette.hover)))
        .child(text_cell(row.port.to_string(), PORT_COLUMN_WIDTH, palette))
        .child(match row.service {
            Some(service) => text_cell(service.to_string(), SERVICE_COLUMN_WIDTH, palette),
            None => unknown_cell(SERVICE_COLUMN_WIDTH, palette),
        })
        .child(state_cell(row, ip, index, palette, actions))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{PORT_COLUMN_WIDTH, SERVICE_COLUMN_WIDTH, STATE_COLUMN_WIDTH};
    use nyaterm_core::models::host_scan::connection_kind_for_host_scan_port;

    #[test]
    fn the_columns_are_fixed_width_and_fit_the_default_window() {
        let total = PORT_COLUMN_WIDTH + SERVICE_COLUMN_WIDTH + STATE_COLUMN_WIDTH;
        assert!(
            total <= 720.,
            "the table must fit the minimum window width without horizontal scrolling"
        );
    }

    #[test]
    fn only_ports_the_scan_knows_become_connections() {
        // The state cell reuses the host scan's port-to-type rule instead of a
        // second copy; a port outside it must never offer a session.
        assert!(connection_kind_for_host_scan_port(22).is_some());
        assert!(connection_kind_for_host_scan_port(80).is_some());
        assert!(connection_kind_for_host_scan_port(8080).is_none());
    }
}
