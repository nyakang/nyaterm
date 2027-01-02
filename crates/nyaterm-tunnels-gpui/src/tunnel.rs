use crate::{editor::controls::Controls, models::NetworkTunnelEditorField as Field};
use gpui::Entity;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaInputState, NyaNumberInputState, NyaSelectState, sizing::UiMetrics};
use std::borrow::Cow;
use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, Window, div, px, rgb, rgba,
    svg,
};
use nyaterm_core::{ConnectionType, Group, SavedConnection, TunnelConfig, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectOption, NyaSwitch, ThemePalette, status_pill};

use crate::common::{NetworkAction, NetworkItemMenuConfig, network_item_overflow_menu};
use crate::models::{
    NetworkTunnelEditorState, TunnelBatchProgressView, TunnelHealthStatus, TunnelRuntimeSnapshot,
    tunnel_endpoint, tunnel_is_supported, tunnel_name,
};

pub struct TunnelNetworkRow<'a> {
    pub tunnel: &'a TunnelConfig,
    pub connection_label: String,
    pub snapshot: Option<&'a TunnelRuntimeSnapshot>,
    pub pending: bool,
    pub mode_label: Cow<'static, str>,
    pub code_font_family: SharedString,
    pub menu: NetworkItemMenuConfig,
}

pub fn tunnel_network_row(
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
        code_font_family,
        menu,
    } = row;
    let palette = menu.palette;
    let supported = tunnel_is_supported(tunnel);
    let health = snapshot.map(|s| s.status);
    let is_open = matches!(
        health,
        Some(TunnelHealthStatus::Open | TunnelHealthStatus::Retrying)
    );
    let (status, color) = match health {
        _ if pending => (Cow::Borrowed("pending"), palette.warning),
        Some(TunnelHealthStatus::Retrying) => (t!("network.tunnelRetrying"), palette.warning),
        Some(TunnelHealthStatus::Error) => (t!("network.tunnelError"), palette.danger),
        Some(TunnelHealthStatus::Open) => (t!("network.tunnelOpen"), palette.success),
        None if supported => (t!("network.tunnelClosed"), palette.link),
        None => (Cow::Borrowed("porting"), palette.warning),
    };
    let bind = format_bind_endpoint(&tunnel.effective_bind_address());
    let listen = snapshot
        .filter(|_| is_open)
        .map(|info| format_bind_endpoint_with_port(&info.bind_host, info.listen_port))
        .unwrap_or_else(|| format!("{bind}:{}", tunnel.listen_port));
    let toggle = if pending {
        status_pill("…", rgb(palette.warning), rgb(palette.hover)).into_any_element()
    } else if is_open {
        network_switch_button(
            format!("network-tunnel-close-{}", tunnel.id),
            true,
            on_close,
        )
        .into_any_element()
    } else if supported {
        network_switch_button(format!("network-tunnel-open-{}", tunnel.id), false, on_open)
            .into_any_element()
    } else {
        status_pill("porting", rgb(palette.warning), rgb(palette.hover)).into_any_element()
    };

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
                        .font_family(code_font_family)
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

pub struct TunnelSectionFrameProps {
    pub palette: ThemePalette,
    pub id: String,
    pub label: String,
    pub item_count: usize,
    pub collapsed: bool,
    pub batch_progress: Option<TunnelBatchProgressView>,
    pub group_menu: Option<AnyElement>,
    pub rows: Vec<AnyElement>,
    pub on_toggle: NetworkAction,
}

pub fn render_tunnel_section_frame(props: TunnelSectionFrameProps) -> AnyElement {
    let palette = props.palette;
    let on_toggle = props.on_toggle;

    div()
        .id(SharedString::from(format!("tunnel-section-{}", props.id)))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .child(
            div()
                .id(SharedString::from(format!(
                    "tunnel-section-header-{}",
                    props.id
                )))
                .h(px(32.))
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(rgba((palette.hover << 8) | 0x8c))
                .cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            svg()
                                .size(px(16.))
                                .flex_none()
                                .path(if props.collapsed {
                                    "icons/fe/forward.svg"
                                } else {
                                    "icons/chevron-down.svg"
                                })
                                .text_color(rgb(palette.text_muted)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .child(truncate_preview(&props.label, 48)),
                        )
                        .child(
                            div()
                                .rounded_full()
                                .px_1()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .bg(rgba((palette.text_muted << 8) | 0x1f))
                                .child(props.item_count.to_string()),
                        ),
                )
                .when_some(props.batch_progress, |this, progress| {
                    this.child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!(
                                "network.batchProgress",
                                done = progress.done,
                                total = progress.total
                            )),
                    )
                })
                .when_some(props.group_menu, |this, menu| this.child(menu)),
        )
        .when(!props.collapsed, |this| {
            this.child(crate::common::section_rows(palette, props.rows))
        })
        .into_any_element()
}

pub struct TunnelEditorInputs {
    pub metrics: UiMetrics,
    pub name_input: Entity<NyaInputState>,
    pub type_selector: Entity<NyaSelectState>,
    pub group_selector: Entity<NyaSelectState>,
    pub connection_selector: Entity<NyaSelectState>,
    pub bind_address_input: Entity<NyaInputState>,
    pub listen_port_input: Entity<NyaNumberInputState>,
    pub target_port_input: Entity<NyaNumberInputState>,
    pub target_host_input: Entity<NyaInputState>,
}

pub struct TunnelEditorProps<'a> {
    pub palette: ThemePalette,
    pub editor: &'a NetworkTunnelEditorState,
    pub code_font_family: SharedString,
    pub inputs: TunnelEditorInputs,
    pub on_toggle_auto_open: NetworkAction,
}

pub fn render_tunnel_editor(props: TunnelEditorProps<'_>) -> AnyElement {
    let palette = props.palette;
    let editor = props.editor;
    let inputs = props.inputs;
    let preview = tunnel_editor_preview(editor);
    let on_toggle_auto = props.on_toggle_auto_open;

    let controls = Controls(palette, inputs.metrics);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(div().min_w(px(220.)).flex_1().child(controls.input(
                    Field::Name.id(),
                    t!("network.tunnelName"),
                    &inputs.name_input,
                )))
                .child(div().w(px(132.)).flex_none().child(controls.select(
                    "network-tunnel-editor-type",
                    t!("network.tunnelType"),
                    &inputs.type_selector,
                )))
                .child(div().w(px(132.)).flex_none().child(controls.select(
                    "network-tunnel-editor-group",
                    t!("network.group"),
                    &inputs.group_selector,
                ))),
        )
        .child(controls.select(
            "network-tunnel-editor-connection",
            t!("network.selectedConnection"),
            &inputs.connection_selector,
        ))
        .child(
            nyaterm_ui::presentation::forms::section(palette)
                .child(controls.input(
                    Field::BindAddress.id(),
                    t!("network.bindAddress"),
                    &inputs.bind_address_input,
                ))
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap_2()
                        .child(controls.port(
                            Field::ListenPort.id(),
                            match editor.tunnel_type.as_str() {
                                "remote" => t!("network.listenPortRemote"),
                                "dynamic" => t!("network.listenPortDynamic"),
                                _ => t!("network.listenPortLocal"),
                            },
                            &inputs.listen_port_input,
                        ))
                        .when(!editor.is_dynamic(), |this| {
                            this.child(controls.port(
                                Field::TargetPort.id(),
                                if editor.tunnel_type == "remote" {
                                    t!("network.targetPortRemote")
                                } else {
                                    t!("network.targetPortLocal")
                                },
                                &inputs.target_port_input,
                            ))
                        }),
                )
                .when(editor.is_copy, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("network.copyTunnelPortHint")),
                    )
                })
                .when(!editor.is_dynamic(), |this| {
                    this.child(controls.input(
                        Field::TargetHost.id(),
                        if editor.tunnel_type == "remote" {
                            t!("network.targetHostRemote")
                        } else {
                            t!("network.targetHostLocal")
                        },
                        &inputs.target_host_input,
                    ))
                }),
        )
        .child(tunnel_editor_option(
            palette,
            "network-tunnel-editor-auto",
            t!("network.autoOpen"),
            "",
            editor.auto_open,
            move |_, window, cx| on_toggle_auto(window, cx),
        ))
        .child(
            div()
                .rounded(radius::SMALL)
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.input))
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("network.tunnelPreview")),
                )
                .child(
                    div()
                        .font_family(props.code_font_family)
                        .text_xs()
                        .text_color(rgb(palette.text))
                        .child(preview),
                ),
        )
        .when_some(editor.error.clone(), |this, error| {
            this.child(nyaterm_ui::presentation::forms::validation_message(
                palette, error,
            ))
        })
        .into_any_element()
}

pub fn ssh_connection_select_options(
    connections: &[SavedConnection],
    groups: &[Group],
) -> Vec<NyaSelectOption> {
    connections
        .iter()
        .filter_map(|connection| {
            let ConnectionType::Ssh {
                host,
                port,
                username,
                ..
            } = &connection.config
            else {
                return None;
            };
            let group_path = connection
                .group_id
                .as_deref()
                .and_then(|id| connection_group_path_label(groups, id))
                .unwrap_or_default();
            let host_port = format!("{host}:{port}");
            let subtitle = [group_path.as_str(), host_port.as_str(), username.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let search_text = [
                connection.name.as_str(),
                host.as_str(),
                username.as_str(),
                group_path.as_str(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
            Some(
                NyaSelectOption::new(connection.id.clone(), connection.name.clone())
                    .search_text(search_text)
                    .subtitle(subtitle),
            )
        })
        .collect()
}

fn connection_group_path_label(groups: &[Group], group_id: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut next = Some(group_id);
    let mut seen = HashSet::new();
    while let Some(id) = next {
        if !seen.insert(id.to_string()) {
            break;
        }
        let group = groups.iter().find(|group| group.id == id)?;
        parts.push(group.name.clone());
        next = group.parent_id.as_deref();
    }
    parts.reverse();
    Some(parts.join(" / "))
}

pub fn tunnel_editor_option(
    palette: ThemePalette,
    id: impl Into<String>,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let detail: SharedString = detail.into();
    div()
        .id(SharedString::from(id.into()))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(if active {
            rgb(palette.link)
        } else {
            rgb(palette.border)
        })
        .bg(if active {
            rgb(palette.row_style().selected)
        } else {
            rgb(palette.bg)
        })
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1()
        .cursor_pointer()
        .hover(move |this| this.bg(rgb(palette.row_style().hover_for(active))))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(600.))
                .text_color(if active {
                    rgb(palette.link)
                } else {
                    rgb(palette.text)
                })
                .child(title),
        )
        .when(!detail.is_empty(), |this| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(detail),
            )
        })
        .on_click(on_click)
}

pub fn tunnel_editor_preview(editor: &NetworkTunnelEditorState) -> String {
    let bind_host = format_bind_endpoint(&editor.bind_address);
    let listen_port = editor.listen_port.trim();
    let listen_port = if listen_port.is_empty() {
        "?"
    } else {
        listen_port
    };
    if editor.is_dynamic() {
        return format!("SOCKS {bind_host}:{listen_port}");
    }

    let target_host = editor.target_host.trim();
    let target_host = if target_host.is_empty() {
        "?"
    } else {
        target_host
    };
    let target_port = editor.target_port.trim();
    let target_port = if target_port.is_empty() {
        "?"
    } else {
        target_port
    };
    if editor.tunnel_type == "remote" {
        format!("remote {bind_host}:{listen_port} -> {target_host}:{target_port}")
    } else {
        format!("local {bind_host}:{listen_port} -> {target_host}:{target_port}")
    }
}

fn format_bind_endpoint(address: &str) -> String {
    if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]")
    } else {
        address.to_string()
    }
}

fn format_bind_endpoint_with_port(address: &str, port: u16) -> String {
    let address = format_bind_endpoint(address);
    format!("{address}:{port}")
}

fn network_switch_button(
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

#[cfg(test)]
mod tests {
    use nyaterm_core::{ConnectionType, Group, SavedConnection};
    use nyaterm_ui::NyaSelectOption;

    use crate::models::NetworkTunnelEditorState;
    use crate::tunnel::{ssh_connection_select_options, tunnel_editor_preview};

    fn connection(id: &str, name: &str) -> SavedConnection {
        SavedConnection {
            id: id.into(),
            name: name.into(),
            config: ConnectionType::LocalTerminal {
                shell_path: String::new(),
                shell_args: String::new(),
                working_dir: None,
                ai_execution_profile: Default::default(),
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: None,
            description: None,
            tags: Vec::new(),
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            network: None,
            post_login: None,
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
            extensions: Default::default(),
        }
    }

    #[test]
    fn ssh_connection_options_index_name_host_user_and_group_path() {
        let groups = vec![
            Group {
                id: "parent".to_string(),
                name: "Branch A".to_string(),
                parent_id: None,
                tree_order: None,
                sort_order: 0,
                created_at_ms: None,
                updated_at_ms: None,
            },
            Group {
                id: "child".to_string(),
                name: "Prod".to_string(),
                parent_id: Some("parent".to_string()),
                tree_order: None,
                sort_order: 1,
                created_at_ms: None,
                updated_at_ms: None,
            },
        ];
        let connections = vec![
            SavedConnection {
                id: "ssh-1".to_string(),
                name: "Jump Gateway".to_string(),
                group_id: Some("child".to_string()),
                config: ConnectionType::Ssh {
                    host: "10.0.1.10".to_string(),
                    port: 2222,
                    username: "devops".to_string(),
                    backspace_mode: String::new(),
                    ai_execution_profile: Default::default(),
                    x11_forwarding: false,
                    auth_agent_endpoint: None,
                    auth_agent_policy: Default::default(),
                    agent_forwarding_config: None,
                    legacy_agent_forwarding: None,
                    encoding: String::new(),
                    dynamic_tab_title: false,
                },
                ..connection("ssh-1", "Jump Gateway")
            },
            connection("local-1", "Local Shell"),
        ];

        assert_eq!(
            ssh_connection_select_options(&connections, &groups),
            vec![
                NyaSelectOption::new("ssh-1", "Jump Gateway")
                    .search_text("Jump Gateway 10.0.1.10 devops Branch A / Prod")
                    .subtitle("Branch A / Prod · 10.0.1.10:2222 · devops"),
            ]
        );
    }

    #[test]
    fn tunnel_preview_brackets_ipv6_listener_addresses() {
        let editor = NetworkTunnelEditorState {
            bind_address: "2001:db8::20".to_string(),
            listen_port: "8080".to_string(),
            target_host: "127.0.0.1".to_string(),
            target_port: "80".to_string(),
            ..NetworkTunnelEditorState::from_tunnel(nyaterm_core::TunnelConfig::default(), None)
        };
        assert_eq!(
            tunnel_editor_preview(&editor),
            "local [2001:db8::20]:8080 -> 127.0.0.1:80"
        );
    }
}
