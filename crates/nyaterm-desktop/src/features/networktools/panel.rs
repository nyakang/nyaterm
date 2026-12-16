//! The network tools side panel.
//!
//! One row per registered service, rendered from the registry's descriptor so a
//! new service does not need its own panel code. Reads runtime snapshots only;
//! every mutation goes through a listener. The panel never performs network or
//! filesystem IO while rendering.

use gpui::{
    AnyElement, Context, IntoElement, StatefulInteractiveElement, div, prelude::*, px, rgb,
};
use nyaterm_core::assets::{AssetDisplayLabels, format_bytes as core_format_bytes};
use nyaterm_transport::networktools::{NetworkToolKind, TransferDirection, TransferSnapshot};
use nyaterm_ui::{NyaButton, NyaScrollable, NyaSwitch, NyaTooltip};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::ids;
use crate::theme::ThemePalette;

/// At most ten transfer rows stay visible before the group scrolls.
const TRANSFER_LIST_MAX_HEIGHT: f32 = 220.;

/// Thin wrapper around the shared core formatter so callers can keep the
/// plain `u64 -> String` shape the desktop panel uses.
pub(super) fn format_bytes(bytes: u64) -> String {
    core_format_bytes(Some(bytes), &AssetDisplayLabels::default())
}

impl NyaTermApp {
    pub(in crate::features) fn networktools_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_networktools_pump(cx);
        let palette = self.theme_palette();
        let rows = NetworkToolKind::ALL
            .iter()
            .map(|&kind| {
                let running = self.networktools.is_running(kind);
                let status = self.networktools.status(kind);
                let subtitle = if running {
                    t!(
                        "networktools.common.panel.listening",
                        addr = status.addr.map(|addr| addr.to_string()).unwrap_or_default()
                    )
                    .to_string()
                } else {
                    t!("networktools.common.panel.notRunning").to_string()
                };
                let toggle_tooltip = if running {
                    t!("networktools.common.panel.stop").to_string()
                } else {
                    t!("networktools.common.panel.start").to_string()
                };
                let status_message = self.networktools.status_message(kind).map(str::to_string);
                let name = t!(kind.name_key()).to_string();
                let description = t!(kind.description_key()).to_string();
                let transfers = self.networktools.transfers(kind);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id(ids::panel_element(kind, "name"))
                                            .text_sm()
                                            .text_color(rgb(palette.text))
                                            .tooltip(move |window, cx| {
                                                NyaTooltip::new(description.clone())
                                                    .build(window, cx)
                                            })
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                NyaSwitch::new(ids::panel_element(kind, "toggle"))
                                    .checked(running)
                                    .disabled(self.networktools.is_busy(kind))
                                    .tooltip(toggle_tooltip)
                                    .on_click(cx.listener(move |this, _: &bool, window, cx| {
                                        if !running && this.networktools.needs_share_directory(kind)
                                        {
                                            this.open_networktools_config(kind, window, cx);
                                        } else {
                                            this.toggle_networktools_service(kind, cx);
                                        }
                                    })),
                            )
                            .child(
                                NyaButton::new(ids::panel_element(kind, "configure"), "")
                                    .icon("icons/settings.svg")
                                    .disabled(self.networktools.is_busy(kind))
                                    .small()
                                    .compact()
                                    .tooltip(t!("networktools.common.panel.configure"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_networktools_config(kind, window, cx);
                                    })),
                            ),
                    )
                    .when_some(status_message, |this, message| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.danger))
                                .child(message),
                        )
                    })
                    // Active transfers belong to this service's group and are
                    // omitted entirely when the list is empty.
                    .when(!transfers.is_empty(), |this| {
                        this.child(transfers_view(transfers, palette))
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        // Tool rows: a whole-row click target that opens the tool's own window.
        // Tools have no start/stop switch and no settings, so they are not
        // service rows. The row inherits the panel background and only tints it
        // on hover. Adding another tool means adding one row here.
        let tool_rows = [
            div()
                .id("panel-tool-ping")
                .w_full()
                .min_w_0()
                .px_2()
                .py(px(6.))
                .rounded_md()
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap_1()
                .hover(move |style| style.bg(rgb(palette.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_ping_window(cx);
                }))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("networktools.ping.panel.open").to_string()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.ping.panel.openDesc").to_string()),
                )
                .into_any_element(),
            div()
                .id("panel-tool-host-scan")
                .w_full()
                .min_w_0()
                .px_2()
                .py(px(6.))
                .rounded_md()
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap_1()
                .hover(move |style| style.bg(rgb(palette.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_host_scan_window(cx);
                }))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("networktools.hostScan.panel.open").to_string()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.hostScan.panel.openDesc").to_string()),
                )
                .into_any_element(),
            div()
                .id("panel-tool-port-scan")
                .w_full()
                .min_w_0()
                .px_2()
                .py(px(6.))
                .rounded_md()
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap_1()
                .hover(move |style| style.bg(rgb(palette.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_port_scan_window(cx);
                }))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("networktools.portScan.panel.open").to_string()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.portScan.panel.openDesc").to_string()),
                )
                .into_any_element(),
        ];

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(rows)
                    .children(tool_rows),
            )
            .into_any_element()
    }
}

/// Live transfers for one service: direction, file, progress and peer, capped
/// so at most ten rows are visible before the group scrolls.
fn transfers_view(transfers: &[TransferSnapshot], palette: ThemePalette) -> AnyElement {
    let rows = transfers
        .iter()
        .map(|snapshot| {
            let marker = match snapshot.direction {
                TransferDirection::Download => "↓",
                TransferDirection::Upload => "↑",
            };
            let total = snapshot
                .total
                .map(format_bytes)
                .unwrap_or_else(|| "?".to_string());
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(div().flex_none().child(marker))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(snapshot.file.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(palette.text_muted))
                        .child(format!("{} / {total}", format_bytes(snapshot.done))),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(palette.text_dimmed))
                        .child(snapshot.remote.clone()),
                )
        })
        .collect::<Vec<_>>();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(TRANSFER_LIST_MAX_HEIGHT))
        .overflow_y_scrollbar()
        .children(rows)
        .into_any_element()
}
