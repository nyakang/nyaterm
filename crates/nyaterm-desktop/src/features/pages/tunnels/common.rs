use std::rc::Rc;

use gpui::Context;
pub(super) use nyaterm_tunnels_gpui::common::{NetworkItemMenuConfig, network_item_overflow_menu};
use nyaterm_ui::NyaMenuItem;

use crate::features::NyaTermApp;
use crate::models::NetworkTab;

pub(super) fn network_move_menu_items(
    tab: NetworkTab,
    item_id: &str,
    current_group_id: Option<&str>,
    groups: impl IntoIterator<Item = (String, String)>,
    cx: &mut Context<NyaTermApp>,
) -> Vec<NyaMenuItem> {
    let app = cx.entity().downgrade();
    let item_id = item_id.to_string();
    let on_move = Rc::new(
        move |group_id: Option<String>, _: &mut gpui::Window, cx: &mut gpui::App| {
            let _ = app.update(cx, |this, cx| match tab {
                NetworkTab::Tunnels => {
                    this.move_tunnel_to_group(item_id.clone(), group_id, cx);
                }
                NetworkTab::Proxies => {
                    this.move_proxy_to_group(item_id.clone(), group_id, cx);
                }
            });
        },
    );
    nyaterm_tunnels_gpui::common::network_move_menu_items(current_group_id, groups, on_move)
}
