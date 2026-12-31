use std::net::Ipv4Addr;

use gpui::AnyElement;

use nyaterm_networktools_gpui::tables::port_scan::PortScanRowView;
pub use nyaterm_networktools_gpui::tables::port_scan::{PortScanRowActions, header_row};

use nyaterm_ui::ThemePalette;
use nyaterm_ui::sizing::UiMetrics;

use crate::features::networktools::state::{PortScanRow, map_port_state};

pub fn port_scan_row(
    metrics: UiMetrics,
    index: usize,
    row: &PortScanRow,
    ip: Option<Ipv4Addr>,
    palette: ThemePalette,
    actions: &PortScanRowActions,
) -> AnyElement {
    let view = PortScanRowView {
        port: row.port,
        service: row.service,
        state: map_port_state(row.state),
    };
    nyaterm_networktools_gpui::tables::port_scan::port_scan_row(
        metrics, index, view, ip, palette, actions,
    )
}
