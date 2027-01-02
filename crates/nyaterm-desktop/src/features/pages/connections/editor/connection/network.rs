use super::ConnectionEditorSectionContext;
use crate::features::NyaTermApp;
use crate::features::connections::ConnectionEditorToggle;
use crate::features::pages::connections::list::{editor_field, editor_row_list, editor_toggle_row};
use crate::models::{ConnectionEditorField, ConnectionEditorSelect, ConnectionKindTab};
use gpui::prelude::*;
use gpui::{Context, Div, IntoElement, Window, div};
use nyaterm_connections_gpui::network::{NetworkPage, RouteMode};
use nyaterm_core::models::network::routes::route_hops;
use nyaterm_i18n::t;
use nyaterm_ui::NyaSelect;

impl NyaTermApp {
    fn switch_network_route(
        &mut self,
        mode: RouteMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.editor_save_in_flight() {
            return;
        }
        self.connection_state.switch_editor_route(mode);
        // A hidden search query must not mask a restored selection.
        self.dismiss_connection_editor_menus(cx);
        self.connection_state
            .editor_section_focus()
            .focus(window, cx);
        cx.notify();
        let select = match mode {
            RouteMode::Direct => return,
            RouteMode::Proxy => ConnectionEditorSelect::Proxy,
            RouteMode::Jump => ConnectionEditorSelect::ProxyJump,
        };
        let token = self.connection_state.editor_token();
        let app = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                if app.connection_state.editor_token() == token
                    && app
                        .connection_state
                        .editor_section_focus()
                        .is_focused(window)
                    && app
                        .connection_state
                        .editor_draft_ref()
                        .is_some_and(|draft| {
                            draft.section == crate::models::ConnectionEditorSection::Network
                                && draft.route_mode() == mode
                        })
                {
                    app.focus_connection_editor_select(select, window, cx);
                }
            });
        });
    }

    pub(super) fn route_editor(
        &self,
        section: ConnectionEditorSectionContext<'_>,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let ConnectionEditorSectionContext {
            editor,
            fields,
            palette,
            ..
        } = section;
        let mode = editor.route_mode();
        let et = editor.kind == ConnectionKindTab::Et;
        let spice = editor.kind == ConnectionKindTab::Spice;
        let blocked = editor.kind == ConnectionKindTab::Rdp
            && (editor.uses_mstsc_rdp() || editor.uses_windows_rdp());
        let proxies = self.tunnel_state.proxies();
        let hops = route_hops(
            self.connection_state.connections(),
            proxies,
            editor.id.as_deref(),
            if mode == RouteMode::Proxy {
                editor.proxy_id.as_deref()
            } else {
                None
            },
            editor.proxy_jump_id.as_deref(),
        );
        let et_hops = et.then(|| route_hops(&[], proxies, None, editor.proxy_id.as_deref(), None));
        let mut select = |key, inline| {
            let entity = fields.select(key);
            let empty = if key == ConnectionEditorSelect::Proxy {
                t!("network.noProxyConfigs")
            } else {
                t!("network.routeNoJump")
            };
            entity.update(cx, |state, cx| {
                state.set_group_presentation(
                    inline,
                    width < self.effective_ui_metrics().scale_px(480.),
                    empty,
                    t!("savedConnections.noResults"),
                    cx,
                );
            });
            NyaSelect::new(&entity)
        };
        let catalog = match mode {
            _ if blocked => None,
            RouteMode::Direct => None,
            RouteMode::Proxy => Some(select(ConnectionEditorSelect::Proxy, true)),
            RouteMode::Jump => Some(select(ConnectionEditorSelect::ProxyJump, true)),
        };
        let et_proxy =
            (et && mode == RouteMode::Jump).then(|| select(ConnectionEditorSelect::Proxy, false));
        let spice_field = spice.then(|| {
            editor_field(
                palette,
                t!("spice.httpProxy"),
                ConnectionEditorField::SpiceProxy,
                fields,
                cx,
            )
            .into_any_element()
        });
        let target = if editor.defaults_mode || editor.name.trim().is_empty() {
            t!("network.targetHost").to_string()
        } else {
            editor.name.clone()
        };
        let page = NetworkPage {
            palette,
            mode,
            catalog,
            target,
            hops,
            et_hops,
            et_proxy,
            spice_field,
            spice_http: spice && !editor.spice.proxy.trim().is_empty(),
            incomplete: editor.route.incomplete(),
            ignored_proxy: !et && mode == RouteMode::Jump && editor.proxy_id.is_some(),
            blocked: blocked.then(|| {
                if editor.uses_mstsc_rdp() {
                    t!("dialog.rdpMstscRelayUnsupported")
                } else {
                    t!("dialog.rdpActiveXRelayUnsupported")
                }
                .into()
            }),
            kind: editor.kind,
            width,
            height,
        }
        .render(cx.listener(|this, mode: &RouteMode, window, cx| {
            this.switch_network_route(*mode, window, cx)
        }));
        if !editor.kind.is_ssh_backed() {
            return page;
        }
        let relay = editor_row_list(palette).child(editor_toggle_row(
            palette,
            "connection-editor-docker-relay",
            t!("settings.dockerRelay"),
            Some(t!("settings.dockerRelayServerDesc").into()),
            None,
            editor.docker_relay_enabled,
            editor.ssh_profile == nyaterm_core::SshProfile::Standard,
            cx.listener(|this, _, _, cx| {
                this.toggle_connection_editor_flag(ConnectionEditorToggle::DockerRelay, cx);
            }),
        ));
        div().flex().flex_col().gap_3().child(page).child(relay)
    }
}
