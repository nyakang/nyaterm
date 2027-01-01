use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::proxy::{ProxySectionFrameProps, render_proxy_section_frame};
use nyaterm_tunnels_gpui::sections::ProxySection;

use super::super::common::{NetworkItemMenuConfig, network_item_overflow_menu};
use super::rows::proxy_network_row;
use crate::features::NyaTermApp;
use crate::models::NetworkTab;

pub(in crate::features::pages::tunnels) fn proxy_section(
    palette: crate::theme::ThemePalette,
    section: ProxySection<'_>,
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let item_count = section.item_count;
    let collapsed = section.collapsed;
    let rows = section
        .visible
        .into_iter()
        .map(|proxy| proxy_network_row(proxy, app, cx))
        .collect();
    let group_menu = section.group.map(|group| {
        let rename_id = group.id.clone();
        let delete_id = group.id.clone();
        let delete_label = group.name.clone();
        network_item_overflow_menu(
            NetworkItemMenuConfig {
                extra_actions: Vec::new(),
                palette,
                id: format!("proxy-group-actions-{}", group.id),
                more_label: t!("common.more"),
                edit_label: t!("network.renameGroup"),
                move_label: t!("network.moveToGroup"),
                delete_label: t!("common.delete"),
                move_items: Vec::new(),
            },
            cx.listener(move |this, _, window, cx| {
                this.open_network_group_editor(
                    NetworkTab::Proxies,
                    Some(rename_id.clone()),
                    window,
                    cx,
                );
            }),
            cx.listener(move |this, _, window, cx| {
                this.open_network_group_delete_confirm(
                    NetworkTab::Proxies,
                    delete_id.clone(),
                    delete_label.clone(),
                    item_count,
                    window,
                    cx,
                );
            }),
        )
        .into_any_element()
    });
    let section_id = section.id.clone();
    let toggle_app = cx.entity().downgrade();
    render_proxy_section_frame(ProxySectionFrameProps {
        palette,
        id: section.id,
        label: section.label,
        item_count,
        collapsed,
        group_menu,
        rows,
        on_toggle: Rc::new(move |_, cx| {
            let _ = toggle_app.update(cx, |this, cx| {
                this.toggle_network_section(NetworkTab::Proxies, section_id.clone(), cx);
            });
        }),
    })
}
