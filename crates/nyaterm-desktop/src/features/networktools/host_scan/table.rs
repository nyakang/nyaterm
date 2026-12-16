//! Host scan table: fixed column widths, header row and row cells.
//!
//! The table mirrors the workspace asset table: a fixed-width header that scrolls
//! with the body horizontally, a virtualised row list scrolling vertically, and
//! two separate scroll handles so neither axis steals the other's offset.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Hsla, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div, prelude::*, px, rgb, svg,
};
use nyaterm_connections_gpui::models::ConnectionKindTab;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::models::host_scan::host_scan_ports;
use nyaterm_transport::tcp_probe::PortState;
use nyaterm_ui::icons::connection_spinner;
use nyaterm_ui::{NyaTooltip, ThemePalette};
use rust_i18n::t;

use crate::features::networktools::host_scan::open_target::HostScanTarget;
use crate::features::networktools::state::HostScanRow;

pub const HEADER_HEIGHT: f32 = 30.;
pub const ROW_HEIGHT: f32 = 28.;
pub const IP_COLUMN_WIDTH: f32 = 120.;
pub const MAC_COLUMN_WIDTH: f32 = 140.;
pub const NAME_COLUMN_WIDTH: f32 = 200.;
pub const PROTOCOL_COLUMN_WIDTH: f32 = 56.;
pub const OTHER_PORTS_COLUMN_WIDTH: f32 = 110.;
pub const DEEP_SCAN_COLUMN_WIDTH: f32 = 96.;
/// Horizontal scrollbar gutter. The vertical bar owns this strip, so the
/// horizontal one is inset by it (two separately positioned bars cannot use the
/// upstream corner avoidance).
pub const SCROLLBAR_TRACK_WIDTH: f32 = 12.;

/// Total width of the fixed columns; the table never squeezes them.
pub fn table_width() -> f32 {
    IP_COLUMN_WIDTH
        + MAC_COLUMN_WIDTH
        + NAME_COLUMN_WIDTH
        + PROTOCOL_COLUMN_WIDTH * host_scan_ports().len() as f32
        + OTHER_PORTS_COLUMN_WIDTH
        + DEEP_SCAN_COLUMN_WIDTH
}

/// Header text for a protocol column.
///
/// HTTP and HTTPS are the same connection type but two columns, so the port
/// decides the label; everything else uses the editor's own type label, which is
/// why those headers are not translated.
pub fn protocol_column_label(port: u16, kind: ConnectionBatchKind) -> String {
    match port {
        80 => "HTTP".to_string(),
        443 => "HTTPS".to_string(),
        _ => ConnectionKindTab::from_batch_kind(kind).label().to_string(),
    }
}

/// Row interactions. Both are entity updates so the table stays free of window
/// and dialog state.
#[derive(Clone)]
pub struct HostScanRowActions {
    /// Opens the endpoint behind an open cell: the saved connection when one
    /// already targets it, the prefilled editor otherwise.
    pub add_connection: Rc<dyn Fn(HostScanTarget, &mut App)>,
    pub deep_scan: Rc<dyn Fn(Ipv4Addr, &mut App)>,
    /// Stops the deep scan running for this row. A full 65 535-port sweep can
    /// take minutes, so the progress cell doubles as its cancel button.
    pub cancel_deep_scan: Rc<dyn Fn(Ipv4Addr, &mut App)>,
    /// Saved connection name per scanned endpoint, so an open cell's tooltip can
    /// say "open <name>" instead of "create". Built by the window from the
    /// catalog with the same key the click compares.
    pub existing: Rc<HashMap<(ConnectionBatchKind, Ipv4Addr, u16), String>>,
}

/// Alternating row fill.
///
/// The stripe is mixed from the shell background toward the theme's own text
/// color, so it always clears a visible step: on a dark shell the row lightens,
/// on a light shell it darkens. A fixed `surface` token cannot do that because
/// several themes point it at the background color. The hover fill uses the
/// palette's hover token, which stays a stronger step than the stripe in both
/// appearances.
pub fn row_background(index: usize, palette: ThemePalette) -> u32 {
    if index % 2 == 0 {
        return palette.bg;
    }
    let weight = if palette.is_dark() { 0.04 } else { 0.03 };
    ThemePalette::blend_color(palette.bg, palette.text, weight)
}

fn header_cell(label: impl Into<SharedString>, width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .flex_none()
        .h_full()
        .w(px(width))
        .px_2()
        .flex()
        .items_center()
        .text_size(px(11.))
        .text_color(rgb(palette.text_muted))
        .truncate()
        .child(label.into())
        .into_any_element()
}

/// The sticky header row.
pub fn header_row(palette: ThemePalette) -> AnyElement {
    let mut row = div()
        .flex_none()
        .h(px(HEADER_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(palette.border))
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
        t!("networktools.hostScan.columns.otherPorts").to_string(),
        OTHER_PORTS_COLUMN_WIDTH,
        palette,
    ))
    .child(header_cell(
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
        .w(px(width))
        .px_2()
        .flex()
        .items_center()
        .text_size(px(11.))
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
        .w(px(width))
        .px_2()
        .flex()
        .items_center()
        .text_size(px(11.))
        .text_color(rgb(palette.text))
        .truncate()
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(value)
        .into_any_element()
}

/// Placeholder for "we do not know", never an empty cell.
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
        .w(px(width))
        .px_2()
        .flex()
        .items_center()
        .text_size(px(11.))
        .text_color(rgb(palette.text_dimmed))
        .child("—");
    match tooltip {
        Some(tooltip) => cell
            .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
            .into_any_element(),
        None => cell.into_any_element(),
    }
}

/// Tooltip for an open cell: the saved connection it reopens, or the create
/// action when this address has no connection of this type on this port yet.
/// The cell and the click share the same lookup, so the hint can never promise
/// something else than it does.
fn open_cell_tooltip(
    row: &HostScanRow,
    kind: ConnectionBatchKind,
    port: u16,
    actions: &HostScanRowActions,
) -> String {
    match actions.existing.get(&(kind, row.ip, port)) {
        Some(name) => t!("networktools.hostScan.openExisting", name = name.as_str()).to_string(),
        None => t!(
            "networktools.hostScan.addConnection",
            protocol = protocol_column_label(port, kind)
        )
        .to_string(),
    }
}

/// A cell whose value is still being looked up.
///
/// The spinner exists so "not answered yet" never looks like "there is nothing":
/// the dash is a result, this is the absence of one.
fn pending_cell(id: (&'static str, usize), width: f32, palette: ThemePalette) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .h_full()
        .w(px(width))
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

/// One protocol cell: a clickable tick when the port is open, a cross when it
/// answered with RST, a dash when nothing came back.
fn protocol_cell(
    row: &HostScanRow,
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
    match row.port_state(port) {
        Some(PortState::Open) => {
            let target = HostScanTarget {
                ip: row.ip,
                hostname: row.hostname.clone(),
                kind,
                port,
            };
            let actions = actions.clone();
            let tooltip = open_cell_tooltip(row, kind, port, &actions);
            div()
                .id(cell_id)
                .flex_none()
                .h_full()
                .w(px(PROTOCOL_COLUMN_WIDTH))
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
        Some(PortState::Closed) => div()
            .id(cell_id)
            .flex_none()
            .h_full()
            .w(px(PROTOCOL_COLUMN_WIDTH))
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
            .w(px(PROTOCOL_COLUMN_WIDTH))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .text_color(rgb(palette.text_dimmed))
            .tooltip(|window, cx| {
                NyaTooltip::new(t!("networktools.hostScan.cell.filtered").to_string())
                    .build(window, cx)
            })
            .child("—")
            .into_any_element(),
    }
}

/// The "other ports" cell: unknown before a deep scan, then the discovered
/// count with the ports themselves in the tooltip.
fn other_ports_cell(row: &HostScanRow, index: usize, palette: ThemePalette) -> AnyElement {
    match row.other_ports.as_ref() {
        Some(ports) if !ports.is_empty() => {
            let tooltip = ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            div()
                .id(("host-scan-other", index))
                .flex_none()
                .h_full()
                .w(px(OTHER_PORTS_COLUMN_WIDTH))
                .px_2()
                .flex()
                .items_center()
                .text_size(px(11.))
                .text_color(rgb(palette.text))
                .truncate()
                .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
                .child(ports.len().to_string())
                .into_any_element()
        }
        Some(_) => text_cell("0".to_string(), OTHER_PORTS_COLUMN_WIDTH, palette),
        None => unknown_cell(
            ("host-scan-other", index),
            OTHER_PORTS_COLUMN_WIDTH,
            palette,
            None,
        ),
    }
}

/// The deep scan cell: idle trigger, live progress, or the finished state.
fn deep_scan_cell(
    row: &HostScanRow,
    index: usize,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    if let Some((probed, total)) = row.deep_progress {
        let ip = row.ip;
        let actions = actions.clone();
        return div()
            .id(("host-scan-deep", index))
            .flex_none()
            .h_full()
            .w(px(DEEP_SCAN_COLUMN_WIDTH))
            .px_2()
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(11.))
            .text_color(rgb(palette.text_muted))
            .tooltip(|window, cx| {
                NyaTooltip::new(t!("networktools.hostScan.deepScan.cancel").to_string())
                    .build(window, cx)
            })
            .on_click(move |_, _, cx| {
                (actions.cancel_deep_scan)(ip, cx);
            })
            .child(format!("{probed}/{total}"))
            .into_any_element();
    }
    let label = if row.other_ports.is_some() {
        t!("networktools.hostScan.deepScan.done")
    } else {
        t!("networktools.hostScan.deepScan.start")
    };
    let ip = row.ip;
    let actions = actions.clone();
    div()
        .id(("host-scan-deep", index))
        .flex_none()
        .h_full()
        .w(px(DEEP_SCAN_COLUMN_WIDTH))
        .px_2()
        .flex()
        .items_center()
        .cursor_pointer()
        .text_size(px(11.))
        .text_color(rgb(palette.link))
        .on_click(move |_, _, cx| {
            (actions.deep_scan)(ip, cx);
        })
        .child(label.to_string())
        .into_any_element()
}

/// One host row.
pub fn host_scan_row(
    index: usize,
    row: &HostScanRow,
    palette: ThemePalette,
    actions: &HostScanRowActions,
) -> AnyElement {
    // The row owns the stripe and the hover fill so the pointer anywhere on the
    // row highlights all of it, not just the cell under the cursor.
    let mut cells = div()
        .id(("host-scan-row", index))
        .flex()
        .items_center()
        .h(px(ROW_HEIGHT))
        .w_full()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg(rgb(row_background(index, palette)))
        .hover(move |style| style.bg(rgb(palette.hover)))
        .child(text_cell(row.ip.to_string(), IP_COLUMN_WIDTH, palette))
        .child(if row.mac_pending {
            pending_cell(("host-scan-mac", index), MAC_COLUMN_WIDTH, palette)
        } else {
            match row.mac.clone() {
                // The tooltip spells out the next-hop semantics: a gateway MAC is
                // otherwise easy to mistake for a wrong result.
                Some(mac) => text_cell_with_tooltip(
                    ("host-scan-mac", index),
                    mac,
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
            match row.hostname.clone() {
                Some(name) => text_cell(name, NAME_COLUMN_WIDTH, palette),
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
        .child(other_ports_cell(row, index, palette))
        .child(deep_scan_cell(row, index, palette, actions))
        .into_any_element()
}
