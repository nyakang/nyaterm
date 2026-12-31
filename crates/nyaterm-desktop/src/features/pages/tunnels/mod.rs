use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, div, prelude::*};
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::page::{
    TunnelsPageAction, TunnelsPageProps, network_empty_state, render_tunnels_page,
};

use nyaterm_tunnels_gpui::sections::{proxy_sections, tunnel_sections};

use crate::models::NetworkTab;

use super::super::NyaTermApp;

mod common;
mod proxy;
mod tunnel;

use common::network_group_editor_content;
use proxy::{network_proxy_editor_content, proxy_section};
use tunnel::{network_tunnel_editor_content, tunnel_section};

impl NyaTermApp {
    pub(in crate::features) fn tunnels_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme_palette();
        let surface_bg = self.shell_transparent_color(palette.surface);
        let active_tab = self.connection_state.network_active_tab();
        let has_connections = !self.connection_state.connections().is_empty();

        let list_content = match active_tab {
            NetworkTab::Tunnels => {
                let sections = tunnel_sections(
                    self.tunnel_state.tunnels(),
                    self.tunnel_state.tunnel_groups(),
                    t!("network.ungrouped"),
                    |key| self.connection_state.network_section_is_expanded(key),
                );
                let tunnel_snapshots = if sections.iter().any(|section| !section.visible.is_empty())
                {
                    self.tunnel_state
                        .tunnel_snapshots()
                        .into_iter()
                        .map(|(info, status)| (info.id.clone(), (info, status)))
                        .collect::<HashMap<_, _>>()
                } else {
                    HashMap::new()
                };
                let mut tunnel_list = div().flex().flex_col().gap_2();
                if self.tunnel_state.tunnels().is_empty()
                    && self.tunnel_state.tunnel_groups().is_empty()
                {
                    let (title, description) = if !has_connections {
                        (
                            t!("network.noConnections").to_string(),
                            t!("network.noConnectionsHint").to_string(),
                        )
                    } else {
                        (
                            t!("network.noTunnels").to_string(),
                            t!("network.tunnelEmptyHint").to_string(),
                        )
                    };
                    tunnel_list = tunnel_list.child(network_empty_state(
                        palette,
                        "icons/network.svg",
                        title,
                        description,
                    ));
                } else {
                    for section in sections {
                        tunnel_list = tunnel_list.child(tunnel_section(
                            palette,
                            section,
                            &tunnel_snapshots,
                            self,
                            cx,
                        ));
                    }
                }
                tunnel_list.into_any_element()
            }
            NetworkTab::Proxies => {
                let proxy_sections = proxy_sections(
                    self.tunnel_state.proxies(),
                    self.tunnel_state.proxy_groups(),
                    t!("network.ungrouped"),
                    |key| self.connection_state.network_section_is_expanded(key),
                );
                let mut proxy_list = div().flex().flex_col().gap_2();
                if self.tunnel_state.proxies().is_empty()
                    && self.tunnel_state.proxy_groups().is_empty()
                {
                    proxy_list = proxy_list.child(network_empty_state(
                        palette,
                        "icons/network.svg",
                        t!("network.noProxyConfigs").to_string(),
                        t!("network.proxyEmptyHint").to_string(),
                    ));
                } else {
                    for section in proxy_sections {
                        proxy_list = proxy_list.child(proxy_section(palette, section, self, cx));
                    }
                }
                proxy_list.into_any_element()
            }
        };

        let app = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TunnelsPageAction, window: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| match action {
                    TunnelsPageAction::SelectTab(tab) => this.set_network_tab(tab, cx),
                    TunnelsPageAction::NewGroup(tab) => {
                        this.open_network_group_editor(tab, None, window, cx)
                    }
                    TunnelsPageAction::NewTunnel => {
                        this.open_network_tunnel_editor(None, window, cx)
                    }
                    TunnelsPageAction::NewProxy => this.open_network_proxy_editor(None, window, cx),
                });
            },
        );

        render_tunnels_page(TunnelsPageProps {
            palette,
            surface_bg,
            active_tab,
            has_connections,
            list_content,
            on_action,
        })
    }

    pub(in crate::features) fn network_group_editor_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(editor) = self.connection_state.active_network_group_editor() else {
            return div().into_any_element();
        };
        network_group_editor_content(self, editor, cx)
    }

    pub(in crate::features) fn network_tunnel_editor_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(editor) = self.connection_state.active_network_tunnel_editor() else {
            return div().into_any_element();
        };
        network_tunnel_editor_content(palette, editor, self, cx).into_any_element()
    }

    pub(in crate::features) fn network_proxy_editor_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(editor) = self.connection_state.active_network_proxy_editor() else {
            return div().into_any_element();
        };
        network_proxy_editor_content(palette, editor, self, cx).into_any_element()
    }
}
