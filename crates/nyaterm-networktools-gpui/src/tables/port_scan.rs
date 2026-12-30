//! Port scan results table: fixed column widths, header row and row cells.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::rc::Rc;

use gpui::{
    AnyElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div,
    prelude::*, px, rgb, svg,
};
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::models::host_scan::connection_kind_for_host_scan_port;
use nyaterm_i18n::t;
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{NyaTooltip, ThemePalette};

use crate::common::RowAction;
use crate::tables::host_scan::{HostScanTarget, ProbePortState, batch_kind_label, row_background};

pub const PORT_COLUMN_WIDTH: f32 = 90.;
pub const SERVICE_COLUMN_WIDTH: f32 = 160.;
pub const STATE_COLUMN_WIDTH: f32 = 110.;

/// Immutable port scan row projection rendered by the table.
#[derive(Clone, Copy, Debug)]
pub struct PortScanRowView {
    pub port: u16,
    pub service: Option<&'static str>,
    pub state: ProbePortState,
}

/// Row interactions.
#[derive(Clone)]
pub struct PortScanRowActions {
    pub open_target: RowAction<HostScanTarget>,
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

fn state_cell(
    row: PortScanRowView,
    ip: Option<Ipv4Addr>,
    index: usize,
    palette: ThemePalette,
    actions: &PortScanRowActions,
) -> AnyElement {
    let label = match row.state {
        ProbePortState::Open => t!("networktools.portScan.stateLabel.open"),
        ProbePortState::Closed => t!("networktools.portScan.stateLabel.closed"),
        ProbePortState::Filtered => t!("networktools.portScan.stateLabel.filtered"),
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
        ProbePortState::Open => {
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
            let name = batch_kind_label(kind).to_string();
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
        ProbePortState::Closed => cell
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
        ProbePortState::Filtered => cell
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
    row: PortScanRowView,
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
        .bg(rgb(row_background(index, palette)))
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
    use nyaterm_core::models::host_scan::connection_kind_for_host_scan_port;

    use crate::tables::port_scan::{PORT_COLUMN_WIDTH, SERVICE_COLUMN_WIDTH, STATE_COLUMN_WIDTH};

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
        assert!(connection_kind_for_host_scan_port(22).is_some());
        assert!(connection_kind_for_host_scan_port(80).is_some());
        assert!(connection_kind_for_host_scan_port(8080).is_none());
    }
}
