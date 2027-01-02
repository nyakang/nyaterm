//! The network tools side panel.
//!
//! One row per registered service, rendered from the registry's descriptor so a
//! new service does not need its own panel code. Reads runtime snapshots only;
//! every mutation goes through a listener. The panel never performs network or
//! filesystem IO while rendering.

use gpui::{
    AnyElement, App, ClickEvent, Context, IntoElement, StatefulInteractiveElement, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_core::assets::{AssetDisplayLabels, format_bytes as core_format_bytes};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::{NetworkToolKind, TransferDirection, TransferSnapshot};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaScrollable, NyaSwitch, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::networktools::common::ids;
use crate::features::view_widgets::mono_icon;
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
                let busy = self.networktools.is_busy(kind);
                let dot_color = if status_message.is_some() {
                    palette.danger
                } else if busy {
                    palette.warning
                } else if running {
                    palette.success
                } else {
                    palette.text_dimmed
                };
                let subtitle_color = if running {
                    palette.success
                } else {
                    palette.text_muted
                };
                let name = t!(kind.name_key()).to_string();
                let description = t!(kind.description_key()).to_string();
                let transfers = self.networktools.transfers(kind);
                div()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .py(px(6.))
                    .rounded(radius::CONTROL)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .hover(move |style| style.bg(rgb(palette.hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(leading_slot(
                                div()
                                    .size(px(STATUS_DOT_SIZE))
                                    .rounded_full()
                                    .bg(rgb(dot_color))
                                    .into_any_element(),
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .id(ids::panel_element(kind, "name"))
                                            .truncate()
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
                                            .truncate()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(subtitle_color))
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                NyaSwitch::new(ids::panel_element(kind, "toggle"))
                                    .checked(running)
                                    .disabled(busy)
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
                                    .disabled(busy)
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
                                .pl(px(LEADING_SLOT_WIDTH + 8.))
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.danger))
                                .child(message),
                        )
                    })
                    // Active transfers belong to this service's group and are
                    // omitted entirely when the list is empty.
                    .when(!transfers.is_empty(), |this| {
                        this.child(
                            div()
                                .pl(px(LEADING_SLOT_WIDTH + 8.))
                                .child(transfers_view(transfers, palette)),
                        )
                    })
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        // Tool rows: a whole-row click target that opens the tool's own window.
        // Tools have no start/stop switch and no settings, so they are not
        // service rows. The row inherits the panel background and only tints it
        // on hover. Adding another tool means adding one row here.
        let tool_rows = [
            tool_row(
                "panel-tool-ping",
                "icons/menu/broadcast.svg",
                t!("networktools.ping.panel.open").to_string(),
                t!("networktools.ping.panel.openDesc").to_string(),
                palette,
                cx.listener(move |this, _, _, cx| {
                    this.open_ping_window(cx);
                }),
            ),
            tool_row(
                "panel-tool-host-scan",
                "icons/menu/travel-explore.svg",
                t!("networktools.hostScan.panel.open").to_string(),
                t!("networktools.hostScan.panel.openDesc").to_string(),
                palette,
                cx.listener(move |this, _, _, cx| {
                    this.open_host_scan_window(cx);
                }),
            ),
            tool_row(
                "panel-tool-port-scan",
                "icons/ports.svg",
                t!("networktools.portScan.panel.open").to_string(),
                t!("networktools.portScan.panel.openDesc").to_string(),
                palette,
                cx.listener(move |this, _, _, cx| {
                    this.open_port_scan_window(cx);
                }),
            ),
        ];

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("networktools-panel-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(section_label(
                                t!("networktools.common.panel.servicesSection").to_string(),
                                palette,
                            ))
                            .children(rows)
                            .child(div().h(px(8.)))
                            .child(section_label(
                                t!("networktools.common.panel.toolsSection").to_string(),
                                palette,
                            ))
                            .children(tool_rows),
                    ),
            )
            .into_any_element()
    }
}

/// Width of the leading column shared by service status dots and tool icons,
/// so names in both groups start at the same x offset.
const LEADING_SLOT_WIDTH: f32 = 16.;
const STATUS_DOT_SIZE: f32 = 8.;
const TOOL_ICON_SIZE: f32 = 16.;

fn leading_slot(content: AnyElement) -> AnyElement {
    div()
        .flex_none()
        .w(px(LEADING_SLOT_WIDTH))
        .flex()
        .items_center()
        .justify_center()
        .child(content)
        .into_any_element()
}

fn section_label(label: String, palette: ThemePalette) -> AnyElement {
    div()
        .px_2()
        .pt_1()
        .pb(px(2.))
        .truncate()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(label)
        .into_any_element()
}

fn tool_row(
    id: &'static str,
    icon: &'static str,
    title: String,
    description: String,
    palette: ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .group(id)
        .w_full()
        .min_w_0()
        .px_2()
        .py(px(6.))
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .hover(move |style| style.bg(rgb(palette.hover)))
        .on_click(on_click)
        .child(leading_slot(
            mono_icon(icon, rgb(palette.text_muted).into(), TOOL_ICON_SIZE).into_any_element(),
        ))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(
            div()
                .flex_none()
                .opacity(0.)
                .group_hover(id, |style| style.opacity(1.))
                .child(mono_icon(
                    "icons/menu/external.svg",
                    rgb(palette.text_dimmed).into(),
                    14.,
                )),
        )
        .into_any_element()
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
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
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
        .max_h(gpui::rems(TRANSFER_LIST_MAX_HEIGHT / 16.))
        .overflow_y_scrollbar()
        .children(rows)
        .into_any_element()
}
