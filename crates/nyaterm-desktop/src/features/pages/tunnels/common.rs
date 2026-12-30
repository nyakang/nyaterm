use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement as _};
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::common::render_network_group_editor;
pub(super) use nyaterm_tunnels_gpui::common::{NetworkItemMenuConfig, network_item_overflow_menu};
use nyaterm_ui::NyaMenuItem;

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::{NetworkGroupEditorState, NetworkTab};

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

pub(super) fn network_group_editor_content(
    app: &mut NyaTermApp,
    editor: NetworkGroupEditorState,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let name_input = app
        .text_input_field(
            "network.group-editor.name",
            t!("network.groupName"),
            &editor.name,
            TextInputSetup::default(),
            cx,
        )
        .into_any_element();
    render_network_group_editor(name_input, editor.error)
}
