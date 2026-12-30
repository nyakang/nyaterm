use gpui::{AnyElement, Context};
use nyaterm_core::ProxyConfig;
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::proxy::render_proxy_row;

use super::super::common::{NetworkItemMenuConfig, network_move_menu_items};
use crate::features::NyaTermApp;
use crate::models::NetworkTab;

pub(in crate::features::pages::tunnels) fn proxy_network_row(
    proxy: &ProxyConfig,
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let proxy_id_for_edit = proxy.id.clone();
    let proxy_id_for_delete = proxy.id.clone();
    let proxy_label_for_delete = proxy.name.clone();
    render_proxy_row(
        proxy,
        crate::features::shell::gpui_code_font_family().into(),
        NetworkItemMenuConfig {
            extra_actions: Vec::new(),
            palette,
            id: format!("proxy-actions-{}", proxy.id),
            more_label: t!("common.more"),
            edit_label: t!("common.edit"),
            move_label: t!("network.moveToGroup"),
            delete_label: t!("common.delete"),
            move_items: network_move_menu_items(
                NetworkTab::Proxies,
                &proxy.id,
                proxy.group_id.as_deref(),
                app.tunnel_state
                    .proxy_groups()
                    .iter()
                    .map(|group| (group.id.clone(), group.name.clone())),
                cx,
            ),
        },
        cx.listener(move |this, _, window, cx| {
            this.open_network_proxy_editor(Some(proxy_id_for_edit.clone()), window, cx);
        }),
        cx.listener(move |this, _, window, cx| {
            this.open_network_delete_confirm(
                NetworkTab::Proxies,
                proxy_id_for_delete.clone(),
                proxy_label_for_delete.clone(),
                window,
                cx,
            );
        }),
    )
}
