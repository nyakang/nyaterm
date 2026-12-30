use gpui::AnyElement;
pub use nyaterm_networktools_gpui::tables::host_scan::{
    HostScanRowActions, SCROLLBAR_TRACK_WIDTH, header_row, table_width,
};
use nyaterm_networktools_gpui::tables::host_scan::{HostScanRowView, ProbePortState};
use nyaterm_transport::tcp_probe::PortState;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::sizing::UiMetrics;

use crate::features::networktools::state::HostScanRow;

fn map_port_state(state: PortState) -> ProbePortState {
    match state {
        PortState::Open => ProbePortState::Open,
        PortState::Closed => ProbePortState::Closed,
        PortState::Filtered => ProbePortState::Filtered,
    }
}

pub fn host_scan_row(
    metrics: UiMetrics,
    index: usize,
    row: &HostScanRow,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    let lookup = |port: u16| row.port_state(port).map(map_port_state);
    let view = HostScanRowView {
        ip: row.ip,
        mac: row.mac.as_deref(),
        mac_pending: row.mac_pending,
        hostname: row.hostname.as_deref(),
        name_pending: row.name_pending,
        ports_pending: row.ports_pending,
        port_state: &lookup,
    };
    nyaterm_networktools_gpui::tables::host_scan::host_scan_row(
        metrics, index, &view, palette, actions,
    )
}
