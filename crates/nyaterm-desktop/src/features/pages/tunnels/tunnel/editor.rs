use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, rgb};
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::tunnel::{
    TunnelEditorInputs, TunnelEditorProps, render_tunnel_editor, ssh_connection_select_options,
};
use nyaterm_ui::{NyaNumberInputOptions, NyaSelectOption};

use crate::features::{NyaTermApp, selects::NO_SELECTION_VALUE, text_inputs::TextInputSetup};
use crate::models::{NetworkTunnelEditorField, NetworkTunnelEditorState};

pub(in crate::features::pages::tunnels) fn network_tunnel_editor_content(
    palette: crate::theme::ThemePalette,
    editor: NetworkTunnelEditorState,
    app: &mut NyaTermApp,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let type_options = vec![
        NyaSelectOption::new("local", t!("network.localTunnel")),
        NyaSelectOption::new("remote", t!("network.remoteTunnel")),
        NyaSelectOption::new("dynamic", t!("network.dynamicTunnel")),
    ];
    let selected_type = match editor.tunnel_type.as_str() {
        "remote" => "remote",
        "dynamic" => "dynamic",
        _ => "local",
    }
    .to_string();
    let mut group_options = vec![NyaSelectOption::new(
        NO_SELECTION_VALUE,
        t!("network.ungrouped"),
    )];
    group_options.extend(
        app.tunnel_state
            .tunnel_groups()
            .iter()
            .map(|group| NyaSelectOption::new(group.id.clone(), group.name.clone())),
    );
    let selected_group = editor
        .group_id
        .clone()
        .filter(|id| group_options.iter().any(|option| option.value() == id))
        .unwrap_or_else(|| NO_SELECTION_VALUE.to_string());
    let mut connection_options = vec![NyaSelectOption::new(
        NO_SELECTION_VALUE,
        t!("network.connectionPickerPlaceholder"),
    )];
    connection_options.extend(ssh_connection_select_options(
        app.connection_state.connections(),
        app.connection_state.groups(),
    ));
    let selected_connection = editor
        .connection_id
        .clone()
        .filter(|id| connection_options.iter().any(|option| option.value() == id))
        .unwrap_or_else(|| NO_SELECTION_VALUE.to_string());

    let name_input = tunnel_editor_input(
        app,
        NetworkTunnelEditorField::Name,
        t!("network.tunnelName"),
        editor.name.clone(),
        TextInputSetup::placeholder(t!("network.tunnelNamePlaceholder")),
        cx,
    );
    let listen_port_input = tunnel_editor_input(
        app,
        NetworkTunnelEditorField::ListenPort,
        match editor.tunnel_type.as_str() {
            "remote" => t!("network.listenPortRemote"),
            "dynamic" => t!("network.listenPortDynamic"),
            _ => t!("network.listenPortLocal"),
        },
        editor.listen_port.clone(),
        TextInputSetup::default(),
        cx,
    );
    let bind_address_input = tunnel_editor_input(
        app,
        NetworkTunnelEditorField::BindAddress,
        t!("network.bindAddress"),
        editor.bind_address.clone(),
        TextInputSetup::placeholder("127.0.0.1"),
        cx,
    );
    let dynamic = editor.is_dynamic();
    let target_port_input = (!dynamic).then(|| {
        tunnel_editor_input(
            app,
            NetworkTunnelEditorField::TargetPort,
            match editor.tunnel_type.as_str() {
                "remote" => t!("network.targetPortRemote"),
                _ => t!("network.targetPortLocal"),
            },
            editor.target_port.clone(),
            TextInputSetup::default(),
            cx,
        )
    });
    let target_host_input = (!dynamic).then(|| {
        tunnel_editor_input(
            app,
            NetworkTunnelEditorField::TargetHost,
            match editor.tunnel_type.as_str() {
                "remote" => t!("network.targetHostRemote"),
                _ => t!("network.targetHostLocal"),
            },
            editor.target_host.clone(),
            TextInputSetup::placeholder("127.0.0.1"),
            cx,
        )
    });
    let type_selector = tunnel_editor_selector(
        app,
        palette,
        "network-tunnel-editor-type",
        t!("network.tunnelType"),
        type_options,
        selected_type,
        cx,
    )
    .into_any_element();
    let group_selector = tunnel_editor_selector(
        app,
        palette,
        "network-tunnel-editor-group",
        t!("network.group"),
        group_options,
        selected_group,
        cx,
    )
    .into_any_element();
    let connection_selector = tunnel_editor_selector_with_search(
        app,
        palette,
        "network-tunnel-editor-connection",
        t!("network.selectedConnection"),
        connection_options,
        selected_connection,
        Some(t!("network.searchConnections").into()),
        cx,
    )
    .into_any_element();

    let toggle_app = cx.entity().downgrade();
    render_tunnel_editor(TunnelEditorProps {
        palette,
        editor: &editor,
        code_font_family: crate::features::shell::gpui_code_font_family().into(),
        inputs: TunnelEditorInputs {
            name_input,
            type_selector,
            group_selector,
            connection_selector,
            bind_address_input,
            listen_port_input,
            target_port_input,
            target_host_input,
        },
        on_toggle_auto_open: Rc::new(move |_, cx| {
            let _ = toggle_app.update(cx, |this, cx| {
                this.toggle_network_tunnel_auto_open(cx);
            });
        }),
    })
}

pub(in crate::features::pages::tunnels) fn tunnel_editor_input(
    app: &mut NyaTermApp,
    field: NetworkTunnelEditorField,
    caption: impl Into<SharedString>,
    value: String,
    setup: TextInputSetup,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let caption: SharedString = caption.into();
    if matches!(
        field,
        NetworkTunnelEditorField::ListenPort | NetworkTunnelEditorField::TargetPort
    ) {
        let palette = app.theme_palette();
        return div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(caption),
            )
            .child(app.number_input_box(
                format!("network.tunnel-editor.{}", tunnel_editor_field_key(field)),
                &value,
                NyaNumberInputOptions::default().range(1.0, 65535.0),
                cx,
            ))
            .into_any_element();
    }

    app.text_input_field(
        format!("network.tunnel-editor.{}", tunnel_editor_field_key(field)),
        caption,
        &value,
        setup,
        cx,
    )
    .into_any_element()
}

pub(in crate::features::pages::tunnels) fn tunnel_editor_field_key(
    field: NetworkTunnelEditorField,
) -> &'static str {
    match field {
        NetworkTunnelEditorField::Name => "name",
        NetworkTunnelEditorField::BindAddress => "bind-address",
        NetworkTunnelEditorField::ListenPort => "listen-port",
        NetworkTunnelEditorField::TargetHost => "target-host",
        NetworkTunnelEditorField::TargetPort => "target-port",
    }
}

pub(in crate::features::pages::tunnels) fn tunnel_editor_selector<I>(
    app: &mut NyaTermApp,
    palette: crate::theme::ThemePalette,
    id: I,
    label: impl Into<SharedString>,
    options: Vec<NyaSelectOption>,
    selected_value: String,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement
where
    I: Into<String>,
{
    tunnel_editor_selector_with_search(app, palette, id, label, options, selected_value, None, cx)
}

#[allow(clippy::too_many_arguments)]
fn tunnel_editor_selector_with_search<I>(
    app: &mut NyaTermApp,
    palette: crate::theme::ThemePalette,
    id: I,
    label: impl Into<SharedString>,
    options: Vec<NyaSelectOption>,
    selected_value: String,
    search_placeholder: Option<SharedString>,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement
where
    I: Into<String>,
{
    let label: SharedString = label.into();
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(app.form_select_control_with_search(
            id.into(),
            options,
            Some(selected_value),
            false,
            search_placeholder,
            cx,
        ))
}
