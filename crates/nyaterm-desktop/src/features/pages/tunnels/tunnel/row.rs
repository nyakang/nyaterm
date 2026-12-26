use rust_i18n::t;
use std::borrow::Cow;

use gpui::prelude::*;
use gpui::{App, ClickEvent, FontWeight, IntoElement, Window, div, px, rgb};

use super::super::common::{NetworkItemMenuConfig, network_item_overflow_menu};
use crate::features::{
    formatting::tunnel_endpoint, formatting::tunnel_mode, formatting::tunnel_name,
};
use crate::widgets::status_pill;
use nyaterm_core::{TunnelConfig, truncate_preview};
use nyaterm_transport::{SshTunnelInfo, SshTunnelStatus};
use nyaterm_ui::NyaSwitch;

pub(in crate::features::pages::tunnels) struct TunnelNetworkRow<'a> {
    pub tunnel: &'a TunnelConfig,
    pub connection_label: String,
    pub snapshot: Option<&'a (SshTunnelInfo, SshTunnelStatus)>,
    pub pending: bool,
    pub mode_label: Cow<'static, str>,
    pub menu: NetworkItemMenuConfig,
}

pub(in crate::features::pages::tunnels) fn tunnel_network_row(
    row: TunnelNetworkRow<'_>,
    on_open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_edit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_delete: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let TunnelNetworkRow {
        tunnel,
        connection_label,
        snapshot,
        pending,
        mode_label,
        menu,
    } = row;
    let palette = menu.palette;
    let supported = tunnel_mode(tunnel).is_some();
    let health = snapshot.map(|(_, status)| *status);
    let is_open = matches!(
        health,
        Some(SshTunnelStatus::Open | SshTunnelStatus::Retrying)
    );
    let (status, color) = match health {
        _ if pending => (Cow::Borrowed("pending"), palette.warning),
        Some(SshTunnelStatus::Retrying) => (t!("network.tunnelRetrying"), palette.warning),
        Some(SshTunnelStatus::Error) => (t!("network.tunnelError"), palette.danger),
        Some(SshTunnelStatus::Open) => (t!("network.tunnelOpen"), palette.success),
        None if supported => (t!("network.tunnelClosed"), palette.link),
        None => (Cow::Borrowed("porting"), palette.warning),
    };
    let bind = format_bind_endpoint(&tunnel.effective_bind_address());
    let listen = snapshot
        .filter(|_| is_open)
        .map(|(info, _)| format_bind_endpoint_with_port(&info.bind_host, info.listen_port))
        .unwrap_or_else(|| format!("{bind}:{}", tunnel.listen_port));
    // Tauri TunnelRow: 3-line left stack, StatusBadge, Switch, overflow actions.
    let toggle = if pending {
        status_pill("…", rgb(palette.warning), rgb(palette.hover)).into_any_element()
    } else if is_open {
        network_switch_button(
            palette,
            format!("network-tunnel-close-{}", tunnel.id),
            true,
            on_close,
        )
        .into_any_element()
    } else if supported {
        network_switch_button(
            palette,
            format!("network-tunnel-open-{}", tunnel.id),
            false,
            on_open,
        )
        .into_any_element()
    } else {
        status_pill("porting", rgb(palette.warning), rgb(palette.hover)).into_any_element()
    };

    // Tauri: px-3 py-2.5; side-panel density uses slightly tighter mono stack.
    div()
        .px_3()
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .hover(|this| this.bg(rgb(palette.hover)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_0()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .truncate()
                                .child(truncate_preview(&tunnel_name(tunnel), 52)),
                        )
                        .child(div().flex_none().child(status_pill(
                            status,
                            rgb(color),
                            rgb(palette.hover),
                        )))
                        .when(tunnel.auto_open, |this| {
                            this.child(
                                div()
                                    .flex_none()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.success))
                                    .child("auto"),
                            )
                        }),
                )
                .child(
                    div()
                        .mt(px(1.))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .truncate()
                        .child(format!(
                            "{} · {}",
                            truncate_preview(&connection_label, 44),
                            mode_label
                        )),
                )
                .child(
                    div()
                        .mt(px(1.))
                        .font_family(crate::features::shell::gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .truncate()
                        .child(truncate_preview(&tunnel_endpoint(tunnel, &listen), 88)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(toggle)
                .child(network_item_overflow_menu(menu, on_edit, on_delete)),
        )
}

fn format_bind_endpoint(address: &str) -> String {
    if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]")
    } else {
        address.to_string()
    }
}

fn format_bind_endpoint_with_port(address: &str, port: u16) -> String {
    let address = if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]")
    } else {
        address.to_string()
    };
    format!("{address}:{port}")
}

fn network_switch_button(
    _palette: crate::theme::ThemePalette,
    id: impl Into<String>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    NyaSwitch::new(id.into())
        .checked(on)
        .on_click(move |_, window, cx| {
            on_click(&ClickEvent::default(), window, cx);
        })
}
