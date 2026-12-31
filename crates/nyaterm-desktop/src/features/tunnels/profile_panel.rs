//! The dialog owns the draft and every input subscription. Text edits stay here.
use crate::features::{
    local_form::LocalForm, selects::NO_SELECTION_VALUE, text_inputs::TextInputSetup,
};
use crate::theme::ThemePalette;
use gpui::{Context, EventEmitter, IntoElement as _, Render, Window};
use nyaterm_i18n::t;
use nyaterm_tunnels_gpui::{
    editor::ProfileDraft,
    models::{
        NetworkProxyEditorField as Proxy, NetworkTab, NetworkTunnelEditorField as Tunnel,
        proxy_protocol_label,
    },
    proxy::{ProxyEditorInputs, render_proxy_editor},
    tunnel::{TunnelEditorInputs, TunnelEditorProps, render_tunnel_editor},
};
use nyaterm_ui::{NyaDialogHandle, NyaNumberInputOptions, NyaSelectOption, sizing::UiMetrics};
use std::rc::Rc;

const TYPE: &str = "network-tunnel-editor-type";
const CONNECTION: &str = "network-tunnel-editor-connection";
const TUNNEL_GROUP: &str = "network-tunnel-editor-group";
const PROTOCOL: &str = "network-proxy-editor-protocol";
const PROXY_GROUP: &str = "network-proxy-editor-group";

pub(super) enum ProfileEvent {
    Connection(Option<String>),
    Group(NetworkTab, Option<String>),
    Status(String),
}

pub(super) struct NetworkProfilePanel {
    pub(super) draft: Option<ProfileDraft>,
    pub(super) controls: LocalForm,
    pub(super) dialog: Option<NyaDialogHandle>,
    palette: ThemePalette,
    metrics: UiMetrics,
}

impl EventEmitter<ProfileEvent> for NetworkProfilePanel {}

fn selected(options: &[NyaSelectOption], id: Option<&str>) -> String {
    id.filter(|id| options.iter().any(|option| option.value() == *id))
        .unwrap_or(NO_SELECTION_VALUE)
        .into()
}

impl NetworkProfilePanel {
    pub(super) fn new(
        draft: ProfileDraft,
        palette: ThemePalette,
        metrics: UiMetrics,
        groups: Vec<NyaSelectOption>,
        connections: Vec<NyaSelectOption>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = LocalForm::default();
        let tab = draft.tab();
        let port_options = NyaNumberInputOptions::default().range(1., 65535.);
        let (group_key, group_id) = match &draft {
            ProfileDraft::Tunnel(editor) => {
                for (field, seed, setup) in [
                    (
                        Tunnel::Name,
                        &editor.name,
                        TextInputSetup::placeholder(t!("network.tunnelNamePlaceholder")),
                    ),
                    (
                        Tunnel::BindAddress,
                        &editor.bind_address,
                        TextInputSetup::placeholder("127.0.0.1"),
                    ),
                    (
                        Tunnel::TargetHost,
                        &editor.target_host,
                        TextInputSetup::placeholder("127.0.0.1"),
                    ),
                ] {
                    controls.input(
                        field.id().into(),
                        seed,
                        setup,
                        move |panel: &mut Self, text, cx| panel.edit_tunnel(field, text, cx),
                        cx,
                    );
                }
                for (field, seed) in [
                    (Tunnel::ListenPort, &editor.listen_port),
                    (Tunnel::TargetPort, &editor.target_port),
                ] {
                    controls.number(
                        field.id().into(),
                        seed,
                        port_options.clone(),
                        move |panel: &mut Self, text, cx| panel.edit_tunnel(field, text, cx),
                        cx,
                    );
                }
                controls.select(
                    TYPE.into(),
                    vec![
                        NyaSelectOption::new("local", t!("network.localTunnel")),
                        NyaSelectOption::new("remote", t!("network.remoteTunnel")),
                        NyaSelectOption::new("dynamic", t!("network.dynamicTunnel")),
                    ],
                    Some(editor.tunnel_type.clone()),
                    false,
                    |panel: &mut Self, value, cx| {
                        if let Some(ProfileDraft::Tunnel(editor)) = &mut panel.draft {
                            editor.set_type(value);
                            cx.emit(ProfileEvent::Status(format!(
                                "tunnel type set to {}",
                                editor.tunnel_type
                            )));
                            cx.notify();
                        }
                    },
                    cx,
                );
                let id = selected(&connections, editor.connection_id.as_deref());
                let select = controls.select(
                    CONNECTION.into(),
                    connections,
                    Some(id),
                    false,
                    |_: &mut Self, value, cx| {
                        cx.emit(ProfileEvent::Connection(
                            (value != NO_SELECTION_VALUE).then(|| value.to_owned()),
                        ));
                    },
                    cx,
                );
                select.update(cx, |select, cx| {
                    select.set_searchable(true, cx);
                    select.set_search_placeholder(Some(t!("network.searchConnections")), cx);
                });
                (TUNNEL_GROUP, editor.group_id.as_deref())
            }
            ProfileDraft::Proxy(editor) => {
                let mut password = TextInputSetup::masked();
                if editor.existing_password.is_some() || editor.password_id.is_some() {
                    password.placeholder = t!("network.proxyPasswordKeep").into();
                }
                for (field, seed, setup) in [
                    (
                        Proxy::Name,
                        editor.name.as_str(),
                        TextInputSetup::placeholder(t!("network.proxyNamePlaceholder")),
                    ),
                    (
                        Proxy::Host,
                        &editor.host,
                        TextInputSetup::placeholder("127.0.0.1"),
                    ),
                    (
                        Proxy::Command,
                        &editor.command,
                        TextInputSetup::multi_line(t!("network.proxyCommandPlaceholder")),
                    ),
                    (
                        Proxy::Username,
                        &editor.username,
                        TextInputSetup::placeholder(t!("network.proxyUsernamePlaceholder")),
                    ),
                    (Proxy::Password, editor.password.expose_secret(), password),
                ] {
                    controls.input(
                        field.id().into(),
                        seed,
                        setup,
                        move |panel: &mut Self, text, cx| panel.edit_proxy(field, text, cx),
                        cx,
                    );
                }
                controls.number(
                    Proxy::Port.id().into(),
                    &editor.port,
                    port_options,
                    |panel: &mut Self, text, cx| panel.edit_proxy(Proxy::Port, text, cx),
                    cx,
                );
                let protocols = ["socks5", "http", "proxycommand"]
                    .into_iter()
                    .map(|protocol| NyaSelectOption::new(protocol, proxy_protocol_label(protocol)))
                    .collect();
                controls.select(
                    PROTOCOL.into(),
                    protocols,
                    Some(editor.protocol.clone()),
                    false,
                    |panel: &mut Self, value, cx| {
                        if let Some(ProfileDraft::Proxy(editor)) = &mut panel.draft {
                            editor.set_protocol(value);
                            if editor.is_proxy_command() {
                                panel.controls.hide_secrets(cx);
                            }
                            cx.emit(ProfileEvent::Status(format!(
                                "proxy protocol set to {}",
                                editor.protocol
                            )));
                            cx.notify();
                        }
                    },
                    cx,
                );
                (PROXY_GROUP, editor.group_id.as_deref())
            }
        };
        let id = selected(&groups, group_id);
        controls.select(
            group_key.into(),
            groups,
            Some(id),
            false,
            move |_: &mut Self, value, cx| {
                cx.emit(ProfileEvent::Group(
                    tab,
                    (value != NO_SELECTION_VALUE).then(|| value.to_owned()),
                ));
            },
            cx,
        );
        Self {
            draft: Some(draft),
            controls,
            dialog: None,
            palette,
            metrics,
        }
    }

    fn edit_tunnel(&mut self, field: Tunnel, text: &str, cx: &mut Context<Self>) {
        if let Some(ProfileDraft::Tunnel(editor)) = &mut self.draft
            && editor.edit(field, text)
        {
            cx.notify();
        }
    }

    fn edit_proxy(&mut self, field: Proxy, text: &str, cx: &mut Context<Self>) {
        if let Some(ProfileDraft::Proxy(editor)) = &mut self.draft
            && editor.edit(field, text)
        {
            cx.notify();
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.draft.is_some()
            && self
                .dialog
                .as_ref()
                .is_some_and(|dialog| dialog.is_active())
    }

    pub(super) fn set_target(
        &mut self,
        connection: bool,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let key = if connection {
            let ProfileDraft::Tunnel(editor) = draft else {
                return;
            };
            editor.set_connection(id.clone());
            CONNECTION
        } else {
            draft.set_group(id.clone());
            match draft.tab() {
                NetworkTab::Tunnels => TUNNEL_GROUP,
                NetworkTab::Proxies => PROXY_GROUP,
            }
        };
        if let Some(select) = self.controls.selects.field(&key.into()) {
            select.update(cx, |select, cx| {
                select.set_selected_value(Some(id.unwrap_or_else(|| NO_SELECTION_VALUE.into())), cx)
            });
        }
        cx.notify();
    }

    pub(super) fn sync_appearance(
        &mut self,
        palette: ThemePalette,
        metrics: UiMetrics,
        cx: &mut Context<Self>,
    ) {
        if self.palette != palette || self.metrics != metrics {
            self.palette = palette;
            self.metrics = metrics;
            cx.notify();
        }
    }

    pub(super) fn fail(&mut self, error: String, cx: &mut Context<Self>) {
        if self.is_active()
            && let Some(draft) = &mut self.draft
        {
            draft.set_error(Some(error));
            cx.notify();
        }
    }

    pub(super) fn invalidate(&mut self, tab: NetworkTab, ids: &[String], cx: &mut Context<Self>) {
        if ProfileDraft::invalidate(&mut self.draft, tab, ids) {
            self.controls.discard(cx);
            cx.notify();
        }
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.draft.take();
        self.controls.discard(cx);
        cx.notify();
    }
}

impl Render for NetworkProfilePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let input = |id| self.controls.field(id).expect("mounted profile input");
        let port = |id| self.controls.number_field(id).expect("mounted port input");
        let select = |id: &'static str| {
            self.controls
                .selects
                .field(&id.into())
                .expect("mounted profile selector")
        };
        match &self.draft {
            None => gpui::div().into_any_element(),
            Some(ProfileDraft::Tunnel(editor)) => {
                let panel = cx.weak_entity();
                render_tunnel_editor(TunnelEditorProps {
                    palette: self.palette,
                    editor,
                    code_font_family: crate::features::shell::gpui_code_font_family().into(),
                    inputs: TunnelEditorInputs {
                        metrics: self.metrics,
                        name_input: input(Tunnel::Name.id()),
                        type_selector: select(TYPE),
                        group_selector: select(TUNNEL_GROUP),
                        connection_selector: select(CONNECTION),
                        bind_address_input: input(Tunnel::BindAddress.id()),
                        listen_port_input: port(Tunnel::ListenPort.id()),
                        target_port_input: port(Tunnel::TargetPort.id()),
                        target_host_input: input(Tunnel::TargetHost.id()),
                    },
                    on_toggle_auto_open: Rc::new(move |_, cx| {
                        let _ = panel.update(cx, |panel, cx| {
                            if let Some(ProfileDraft::Tunnel(editor)) = &mut panel.draft {
                                editor.toggle_auto_open();
                                let action = if editor.auto_open {
                                    "enabled"
                                } else {
                                    "disabled"
                                };
                                cx.emit(ProfileEvent::Status(format!("tunnel auto-open {action}")));
                                cx.notify();
                            }
                        });
                    }),
                })
            }
            Some(ProfileDraft::Proxy(editor)) => render_proxy_editor(
                self.palette,
                editor,
                ProxyEditorInputs {
                    metrics: self.metrics,
                    protocol_selector: select(PROTOCOL),
                    name_input: input(Proxy::Name.id()),
                    group_selector: select(PROXY_GROUP),
                    command_input: input(Proxy::Command.id()),
                    host_input: input(Proxy::Host.id()),
                    port_input: port(Proxy::Port.id()),
                    username_input: input(Proxy::Username.id()),
                    password_input: input(Proxy::Password.id()),
                },
            ),
        }
    }
}
