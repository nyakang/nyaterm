use std::borrow::Cow;

use gpui::{AnyElement, App, ClickEvent, IntoElement, Window};
use nyaterm_core::TunnelConfig;
use nyaterm_transport::{SshTunnelInfo, SshTunnelStatus};
use nyaterm_tunnels_gpui::{TunnelHealthStatus, TunnelRuntimeSnapshot};

use super::super::common::NetworkItemMenuConfig;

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
) -> AnyElement {
    let mapped_snapshot = row.snapshot.map(|(info, status)| TunnelRuntimeSnapshot {
        bind_host: info.bind_host.clone(),
        listen_port: info.listen_port,
        status: match status {
            SshTunnelStatus::Open => TunnelHealthStatus::Open,
            SshTunnelStatus::Retrying => TunnelHealthStatus::Retrying,
            SshTunnelStatus::Error => TunnelHealthStatus::Error,
        },
    });
    nyaterm_tunnels_gpui::tunnel::tunnel_network_row(
        nyaterm_tunnels_gpui::tunnel::TunnelNetworkRow {
            tunnel: row.tunnel,
            connection_label: row.connection_label,
            snapshot: mapped_snapshot.as_ref(),
            pending: row.pending,
            mode_label: row.mode_label,
            code_font_family: crate::features::shell::gpui_code_font_family().into(),
            menu: row.menu,
        },
        on_open,
        on_close,
        on_edit,
        on_delete,
    )
    .into_any_element()
}
