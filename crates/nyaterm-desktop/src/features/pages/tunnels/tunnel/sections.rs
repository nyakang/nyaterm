use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, px};
use nyaterm_core::TunnelGroup;
use nyaterm_i18n::t;
use nyaterm_transport::tunnel_batch::TunnelBatchAction;
use nyaterm_transport::{SshTunnelInfo, SshTunnelStatus};
use nyaterm_tunnels_gpui::models::TunnelBatchProgressView;
pub(in crate::features::pages::tunnels) use nyaterm_tunnels_gpui::tunnel::{
    TunnelSection, tunnel_sections,
};
use nyaterm_tunnels_gpui::tunnel::{TunnelSectionFrameProps, render_tunnel_section_frame};
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem};

use super::super::common::{NetworkItemMenuConfig, network_move_menu_items};
use super::row::{TunnelNetworkRow, tunnel_network_row};
use crate::features::{NyaTermApp, formatting::tunnel_name};
use crate::models::NetworkTab;

pub(in crate::features::pages::tunnels) fn tunnel_section(
    palette: crate::theme::ThemePalette,
    section: TunnelSection,
    tunnel_snapshots: &HashMap<String, (SshTunnelInfo, SshTunnelStatus)>,
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let item_count = section.tunnels.len();
    let section_key = format!("tunnel:{}", section.id);
    let collapsed = !app
        .connection_state
        .network_section_is_expanded(&section_key);
    let rows = section
        .tunnels
        .into_iter()
        .map(|tunnel| {
            let snapshot = tunnel_snapshots.get(&tunnel.id);
            let pending = app.tunnel_state.is_pending(&tunnel.id);
            let connection_label = tunnel
                .connection_id
                .as_deref()
                .and_then(|id| {
                    app.connection_state
                        .connections()
                        .iter()
                        .find(|connection| connection.id == id)
                        .map(|connection| connection.name.clone())
                })
                .unwrap_or_else(|| t!("network.connectionMissing").to_string());
            let mode_label = match tunnel.tunnel_type.as_str() {
                "remote" => t!("network.remoteTunnel"),
                "dynamic" => t!("network.dynamicTunnel"),
                _ => t!("network.localTunnel"),
            };
            let tunnel_for_open = tunnel.clone();
            let tunnel_id_for_close = tunnel.id.clone();
            let tunnel_id_for_edit = tunnel.id.clone();
            let tunnel_id_for_copy = tunnel.id.clone();
            let tunnel_id_for_delete = tunnel.id.clone();
            let tunnel_label_for_delete = tunnel_name(&tunnel);
            tunnel_network_row(
                TunnelNetworkRow {
                    tunnel: &tunnel,
                    connection_label,
                    snapshot,
                    pending,
                    mode_label,
                    menu: NetworkItemMenuConfig {
                        extra_actions: vec![
                            NyaMenuItem::action(t!("network.copyTunnel"))
                                .icon("icons/copy.svg")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.copy_network_tunnel(
                                        tunnel_id_for_copy.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        ],
                        palette,
                        id: format!("network-tunnel-actions-{}", tunnel.id),
                        more_label: t!("common.more"),
                        edit_label: t!("common.edit"),
                        move_label: t!("network.moveToGroup"),
                        delete_label: t!("common.delete"),
                        move_items: network_move_menu_items(
                            NetworkTab::Tunnels,
                            &tunnel.id,
                            tunnel.group_id.as_deref(),
                            app.tunnel_state
                                .tunnel_groups()
                                .iter()
                                .map(|group| (group.id.clone(), group.name.clone())),
                            cx,
                        ),
                    },
                },
                cx.listener(move |this, _, window, cx| {
                    this.start_tunnel_job(tunnel_for_open.clone(), window, cx);
                }),
                cx.listener(move |this, _, _, cx| {
                    this.close_tunnel_job(tunnel_id_for_close.clone(), cx);
                }),
                cx.listener(move |this, _, window, cx| {
                    this.open_network_tunnel_editor(Some(tunnel_id_for_edit.clone()), window, cx);
                }),
                cx.listener(move |this, _, window, cx| {
                    this.open_network_delete_confirm(
                        NetworkTab::Tunnels,
                        tunnel_id_for_delete.clone(),
                        tunnel_label_for_delete.clone(),
                        window,
                        cx,
                    );
                }),
            )
            .into_any_element()
        })
        .collect();

    let batch_progress = section.group.as_ref().and_then(|group| {
        app.tunnel_state
            .batch_progress(&group.id)
            .map(|progress| TunnelBatchProgressView {
                done: progress.done,
                total: progress.total,
            })
    });
    let group_menu = section
        .group
        .map(|group| tunnel_group_overflow_menu(group, cx).into_any_element());
    let section_id = section.id.clone();
    let toggle_app = cx.entity().downgrade();
    render_tunnel_section_frame(TunnelSectionFrameProps {
        palette,
        id: section.id,
        label: section.label,
        item_count,
        collapsed,
        batch_progress,
        group_menu,
        rows,
        on_toggle: Rc::new(move |_, cx| {
            let _ = toggle_app.update(cx, |this, cx| {
                this.toggle_network_section(NetworkTab::Tunnels, section_id.clone(), cx);
            });
        }),
    })
}

fn tunnel_group_overflow_menu(
    group: TunnelGroup,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let menu_app = cx.entity();
    NyaDropdownMenu::new(format!("tunnel-group-actions-{}", group.id))
        .icon("icons/session/more.svg")
        .icon_size(px(14.))
        .tooltip(t!("common.more"))
        .min_width(px(164.))
        .items_dynamic(move |_, cx| {
            menu_app.update(cx, |app, cx| {
                let item_count = app
                    .tunnel_state
                    .tunnels()
                    .iter()
                    .filter(|tunnel| tunnel.group_id.as_deref() == Some(group.id.as_str()))
                    .count();
                let running = app
                    .tunnel_state
                    .batch_progress(&group.id)
                    .map(|progress| progress.action);
                let start_group_id = group.id.clone();
                let stop_group_id = group.id.clone();
                let rename_id = group.id.clone();
                let delete_id = group.id.clone();
                let delete_label = group.name.clone();
                let mut items = Vec::new();
                if item_count > 0 {
                    items.extend([
                        NyaMenuItem::action(t!("network.startAll"))
                            .icon("icons/transfer/play.svg")
                            .disabled(running == Some(TunnelBatchAction::Start))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_tunnel_group(start_group_id.clone(), cx);
                            })),
                        NyaMenuItem::action(t!("network.stopAll"))
                            .icon("icons/transfer/stop.svg")
                            .disabled(running == Some(TunnelBatchAction::Stop))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.stop_tunnel_group(stop_group_id.clone(), cx);
                            })),
                        NyaMenuItem::separator(),
                    ]);
                }
                items.extend([
                    NyaMenuItem::action(t!("network.renameGroup"))
                        .icon("icons/net/edit.svg")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_network_group_editor(
                                NetworkTab::Tunnels,
                                Some(rename_id.clone()),
                                window,
                                cx,
                            );
                        })),
                    NyaMenuItem::separator(),
                    NyaMenuItem::action(t!("network.deleteGroup"))
                        .icon("icons/net/delete.svg")
                        .danger()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_network_group_delete_confirm(
                                NetworkTab::Tunnels,
                                delete_id.clone(),
                                delete_label.clone(),
                                item_count,
                                window,
                                cx,
                            );
                        })),
                ]);
                items
            })
        })
}
