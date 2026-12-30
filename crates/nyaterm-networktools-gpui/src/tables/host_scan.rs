//! Host scan table: fixed column widths, header row and row cells.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::rc::Rc;

use gpui::{
    AnyElement, Hsla, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    div, prelude::*, px, rgb, svg,
};
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::models::host_scan::host_scan_ports;
use nyaterm_i18n::t;
use nyaterm_ui::icons::connection_spinner;
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{NyaTooltip, ThemePalette};

use crate::common::RowAction;

pub const IP_COLUMN_WIDTH: f32 = 120.;
pub const MAC_COLUMN_WIDTH: f32 = 140.;
pub const NAME_COLUMN_WIDTH: f32 = 200.;
pub const PROTOCOL_COLUMN_WIDTH: f32 = 56.;
pub const DEEP_SCAN_COLUMN_WIDTH: f32 = 96.;
/// Horizontal scrollbar gutter.
pub const SCROLLBAR_TRACK_WIDTH: f32 = 12.;

/// Pure TCP probe state presentation enum (mirrors transport's `PortState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbePortState {
    Open,
    Closed,
    Filtered,
}

/// Click target behind an open protocol/port cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostScanTarget {
    pub ip: Ipv4Addr,
    pub hostname: Option<String>,
    pub kind: ConnectionBatchKind,
    pub port: u16,
}

/// Immutable host row projection rendered by the table.
pub struct HostScanRowView<'a> {
    pub ip: Ipv4Addr,
    pub mac: Option<&'a str>,
    pub mac_pending: bool,
    pub hostname: Option<&'a str>,
    pub name_pending: bool,
    pub ports_pending: bool,
    pub port_state: &'a dyn Fn(u16) -> Option<ProbePortState>,
}

/// Total width of the fixed columns; the table never squeezes them.
pub fn table_width() -> f32 {
    IP_COLUMN_WIDTH
        + MAC_COLUMN_WIDTH
        + NAME_COLUMN_WIDTH
        + PROTOCOL_COLUMN_WIDTH * host_scan_ports().len() as f32
        + DEEP_SCAN_COLUMN_WIDTH
}

/// Pure display label for a connection batch kind.
pub fn batch_kind_label(kind: ConnectionBatchKind) -> &'static str {
    match kind {
        ConnectionBatchKind::Et => "ET",
        ConnectionBatchKind::Mosh => "Mosh",
        ConnectionBatchKind::Ssh => "SSH",
        ConnectionBatchKind::LocalTerminal => "Local",
        ConnectionBatchKind::Telnet => "Telnet",
        ConnectionBatchKind::Serial => "Serial",
        ConnectionBatchKind::Rdp => "RDP",
        ConnectionBatchKind::Vnc => "VNC",
        ConnectionBatchKind::Spice => "SPICE",
        ConnectionBatchKind::Adb => "ADB",
        ConnectionBatchKind::Ftp => "FTP",
        ConnectionBatchKind::Sftp => "SFTP",
        ConnectionBatchKind::Browser => "Browser",
    }
}

/// Header text for a protocol column.
pub fn protocol_column_label(port: u16, kind: ConnectionBatchKind) -> String {
    match port {
        80 => "HTTP".to_string(),
        443 => "HTTPS".to_string(),
        _ => batch_kind_label(kind).to_string(),
    }
}

/// Row interactions.
#[derive(Clone)]
pub struct HostScanRowActions {
    pub add_connection: RowAction<HostScanTarget>,
    pub open_port_scan: RowAction<Ipv4Addr>,
    pub existing: Rc<HashMap<(ConnectionBatchKind, Ipv4Addr, u16), String>>,
}

/// Alternating row fill.
pub fn row_background(index: usize, palette: ThemePalette) -> u32 {
    if index.is_multiple_of(2) {
        return palette.bg;
    }
    let weight = if palette.is_dark() { 0.04 } else { 0.03 };
    ThemePalette::blend_color(palette.bg, palette.text, weight)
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
    let mut row = div()
        .flex_none()
        .h(px(metrics.table_header_height()))
        .w_full()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(gpui::rgba(palette.hairline_border_rgba()))
        .bg(rgb(palette.section_header))
        .child(header_cell(
            t!("networktools.hostScan.columns.ip").to_string(),
            IP_COLUMN_WIDTH,
            palette,
        ))
        .child(header_cell(
            t!("networktools.hostScan.columns.mac").to_string(),
            MAC_COLUMN_WIDTH,
            palette,
        ))
        .child(header_cell(
            t!("networktools.hostScan.columns.name").to_string(),
            NAME_COLUMN_WIDTH,
            palette,
        ));
    for (port, kind) in host_scan_ports() {
        row = row.child(header_cell(
            protocol_column_label(*port, *kind),
            PROTOCOL_COLUMN_WIDTH,
            palette,
        ));
    }
    row.child(header_cell(
        t!("networktools.hostScan.columns.deepScan").to_string(),
        DEEP_SCAN_COLUMN_WIDTH,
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

fn text_cell_with_tooltip(
    id: (&'static str, usize),
    value: String,
    width: f32,
    palette: ThemePalette,
    tooltip: String,
) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(rgb(palette.text))
        .truncate()
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(value)
        .into_any_element()
}

fn unknown_cell(
    id: (&'static str, usize),
    width: f32,
    palette: ThemePalette,
    tooltip: Option<String>,
) -> AnyElement {
    let cell = div()
        .id(id)
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(rgb(palette.text_dimmed))
        .child("—");
    match tooltip {
        Some(tooltip) => cell
            .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
            .into_any_element(),
        None => cell.into_any_element(),
    }
}

fn open_cell_tooltip(
    ip: Ipv4Addr,
    kind: ConnectionBatchKind,
    port: u16,
    actions: &HostScanRowActions,
) -> String {
    match actions.existing.get(&(kind, ip, port)) {
        Some(name) => t!("networktools.hostScan.openExisting", name = name.as_str()).to_string(),
        None => t!(
            "networktools.hostScan.addConnection",
            protocol = protocol_column_label(port, kind)
        )
        .to_string(),
    }
}

fn pending_cell(id: (&'static str, usize), width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .h_full()
        .w(gpui::rems(width / 16.))
        .px_2()
        .flex()
        .items_center()
        .tooltip(|window, cx| {
            NyaTooltip::new(t!("networktools.hostScan.cell.pending").to_string()).build(window, cx)
        })
        .child(connection_spinner(
            SharedString::from(format!("host-scan-pending-{}-{}", id.0, id.1)),
            Hsla::from(rgb(palette.text_muted)),
            10.0,
        ))
        .into_any_element()
}

fn protocol_cell(
    row: &HostScanRowView<'_>,
    index: usize,
    column: usize,
    port: u16,
    kind: ConnectionBatchKind,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    let cell_id = ("host-scan-cell", index * 32 + column);
    if row.ports_pending {
        return pending_cell(cell_id, PROTOCOL_COLUMN_WIDTH, palette);
    }
    match (row.port_state)(port) {
        Some(ProbePortState::Open) => {
            let target = HostScanTarget {
                ip: row.ip,
                hostname: row.hostname.map(str::to_string),
                kind,
                port,
            };
            let actions = actions.clone();
            let tooltip = open_cell_tooltip(row.ip, kind, port, &actions);
            div()
                .id(cell_id)
                .flex_none()
                .h_full()
                .w(gpui::rems(PROTOCOL_COLUMN_WIDTH / 16.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
                .on_click(move |_, _, cx| {
                    (actions.add_connection)(target.clone(), cx);
                })
                .child(
                    svg()
                        .size(px(12.))
                        .path("icons/check.svg")
                        .text_color(rgb(palette.success)),
                )
                .into_any_element()
        }
        Some(ProbePortState::Closed) => div()
            .id(cell_id)
            .flex_none()
            .h_full()
            .w(gpui::rems(PROTOCOL_COLUMN_WIDTH / 16.))
            .flex()
            .items_center()
            .justify_center()
            .tooltip(|window, cx| {
                NyaTooltip::new(t!("networktools.hostScan.cell.closed").to_string())
                    .build(window, cx)
            })
            .child(
                svg()
                    .size(px(10.))
                    .path("icons/close.svg")
                    .text_color(rgb(palette.text_dimmed)),
            )
            .into_any_element(),
        _ => div()
            .id(cell_id)
            .flex_none()
            .h_full()
            .w(gpui::rems(PROTOCOL_COLUMN_WIDTH / 16.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .text_color(rgb(palette.text_dimmed))
            .tooltip(|window, cx| {
                NyaTooltip::new(t!("networktools.hostScan.cell.filtered").to_string())
                    .build(window, cx)
            })
            .child("—")
            .into_any_element(),
    }
}

fn deep_scan_cell(
    ip: Ipv4Addr,
    index: usize,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    let actions = actions.clone();
    div()
        .id(("host-scan-deep", index))
        .flex_none()
        .h_full()
        .w(gpui::rems(DEEP_SCAN_COLUMN_WIDTH / 16.))
        .px_2()
        .flex()
        .items_center()
        .cursor_pointer()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(rgb(palette.link))
        .on_click(move |_, _, cx| {
            (actions.open_port_scan)(ip, cx);
        })
        .child(t!("networktools.hostScan.deepScan.open").to_string())
        .into_any_element()
}

/// One host row.
pub fn host_scan_row(
    metrics: UiMetrics,
    index: usize,
    row: &HostScanRowView<'_>,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    let mut cells = div()
        .id(("host-scan-row", index))
        .flex()
        .items_center()
        .h(px(metrics.table_row_height()))
        .w_full()
        .border_b_1()
        .border_color(gpui::rgba(palette.hairline_border_rgba()))
        .bg(rgb(row_background(index, palette)))
        .hover(move |style| style.bg(rgb(palette.hover)))
        .child(text_cell(row.ip.to_string(), IP_COLUMN_WIDTH, palette))
        .child(if row.mac_pending {
            pending_cell(("host-scan-mac", index), MAC_COLUMN_WIDTH, palette)
        } else {
            match row.mac {
                Some(mac) => text_cell_with_tooltip(
                    ("host-scan-mac", index),
                    mac.to_string(),
                    MAC_COLUMN_WIDTH,
                    palette,
                    t!("networktools.hostScan.mac.hint").to_string(),
                ),
                None => unknown_cell(
                    ("host-scan-mac", index),
                    MAC_COLUMN_WIDTH,
                    palette,
                    Some(t!("networktools.hostScan.mac.unresolved").to_string()),
                ),
            }
        })
        .child(if row.name_pending {
            pending_cell(("host-scan-name", index), NAME_COLUMN_WIDTH, palette)
        } else {
            match row.hostname {
                Some(name) => text_cell(name.to_string(), NAME_COLUMN_WIDTH, palette),
                None => unknown_cell(
                    ("host-scan-name", index),
                    NAME_COLUMN_WIDTH,
                    palette,
                    Some(t!("networktools.hostScan.name.unresolved").to_string()),
                ),
            }
        });

    for (position, (port, kind)) in host_scan_ports().iter().enumerate() {
        cells = cells.child(protocol_cell(
            row, index, position, *port, *kind, palette, actions,
        ));
    }

    cells
        .child(deep_scan_cell(row.ip, index, palette, actions))
        .into_any_element()
}
