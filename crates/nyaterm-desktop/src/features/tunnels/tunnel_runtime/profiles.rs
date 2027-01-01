use gpui::{AppContext as _, Context, WeakEntity, Window};
use nyaterm_core::{ConnectionType, ProxyConfig, SavedConnection, TunnelConfig};
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_tunnels_gpui::{
    NetworkProxyEditorState, NetworkTab, NetworkTunnelEditorState, editor::ProfileDraft,
    tunnel::ssh_connection_select_options,
};
use nyaterm_ui::{
    NyaSelectOption,
    dialog::async_form::{AsyncForm, FormSaveCompletion},
};

use super::super::{
    TunnelFeatureState,
    profile_panel::{NetworkProfilePanel, ProfileEvent},
};
use crate::features::{NyaTermApp, selects::NO_SELECTION_VALUE};

fn has_ssh(connections: &[SavedConnection], id: &str) -> bool {
    connections.iter().any(|connection| {
        connection.id == id && matches!(connection.config, ConnectionType::Ssh { .. })
    })
}

enum ProfileChange {
    Tunnels(Vec<TunnelConfig>),
    Proxies(Vec<ProxyConfig>),
}

impl TunnelFeatureState {
    fn profile_change(
        &self,
        draft: &ProfileDraft,
        connections: &[SavedConnection],
    ) -> Result<(String, ProfileChange), &'static str> {
        match draft {
            ProfileDraft::Tunnel(editor) => {
                if editor.id.as_deref().is_some_and(|id| !self.has_tunnel(id)) {
                    return Err("tunnel profile is no longer available");
                }
                let tunnel = editor.validated(
                    |id| has_ssh(connections, id),
                    |id| self.has_tunnel_group(id),
                )?;
                Ok((
                    format!("tunnel '{}' saved", tunnel.name),
                    ProfileChange::Tunnels(self.tunnels_with_upsert(tunnel)),
                ))
            }
            ProfileDraft::Proxy(editor) => {
                if editor
                    .id
                    .as_deref()
                    .is_some_and(|id| !self.proxies().iter().any(|p| p.id == id))
                {
                    return Err("proxy profile is no longer available");
                }
                let proxy = editor.validated(|id| self.has_proxy_group(id))?;
                Ok((
                    format!("proxy '{}' saved", proxy.name),
                    ProfileChange::Proxies(self.proxies_with_upsert(proxy)),
                ))
            }
        }
    }
}
impl NyaTermApp {
    pub(in crate::features) fn set_network_tab(&mut self, tab: NetworkTab, cx: &mut Context<Self>) {
        self.tunnel_state.page.tab = tab;
        self.shell
            .set_status(format!("network tab set to {}", tab.label()));
        cx.notify();
    }

    pub(in crate::features) fn toggle_network_section(
        &mut self,
        tab: NetworkTab,
        section_id: String,
        cx: &mut Context<Self>,
    ) {
        let key = tab.section_key(&section_id);
        if self.tunnel_state.page.toggle_section(key) {
            self.shell
                .set_status(format!("expanded {} group", tab.label()));
        } else {
            self.shell
                .set_status(format!("collapsed {} group", tab.label()));
        }
        cx.notify();
    }

    pub(in crate::features) fn open_network_tunnel_editor(
        &mut self,
        tunnel_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = tunnel_id.is_some();
        let tunnel = match tunnel_id.as_deref() {
            Some(id) => self
                .tunnel_state
                .tunnels()
                .iter()
                .find(|tunnel| tunnel.id == id)
                .cloned(),
            None => Some(TunnelConfig::default()),
        };
        let Some(tunnel) = tunnel else {
            self.shell
                .set_status("tunnel profile is no longer available".to_string());
            cx.notify();
            return;
        };

        self.open_profile_dialog(
            ProfileDraft::Tunnel(NetworkTunnelEditorState::from_tunnel(tunnel, tunnel_id)),
            if editing {
                t!("network.editTunnel").to_string()
            } else {
                t!("network.newTunnel").to_string()
            },
            window,
            cx,
        );
    }

    pub(in crate::features) fn copy_network_tunnel(
        &mut self,
        tunnel_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tunnel) = self.tunnel_state.tunnel(&tunnel_id).cloned() else {
            self.shell
                .set_status("tunnel profile is no longer available".to_string());
            cx.notify();
            return;
        };
        self.open_profile_dialog(
            ProfileDraft::Tunnel(NetworkTunnelEditorState::for_copy(tunnel)),
            t!("network.copyTunnel").to_string(),
            window,
            cx,
        );
    }

    pub(in crate::features) fn open_network_proxy_editor(
        &mut self,
        proxy_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = proxy_id.is_some();
        let proxy = match proxy_id.as_deref() {
            Some(id) => self
                .tunnel_state
                .proxies()
                .iter()
                .find(|proxy| proxy.id == id)
                .cloned(),
            None => Some(ProxyConfig::default()),
        };
        let Some(proxy) = proxy else {
            self.shell
                .set_status("proxy profile is no longer available".to_string());
            cx.notify();
            return;
        };

        self.open_profile_dialog(
            ProfileDraft::Proxy(NetworkProxyEditorState::from_proxy(proxy, proxy_id)),
            if editing {
                t!("network.editProxy").to_string()
            } else {
                t!("network.newProxy").to_string()
            },
            window,
            cx,
        );
    }

    fn open_profile_dialog(
        &mut self,
        draft: ProfileDraft,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = draft.tab();
        let mut groups = vec![NyaSelectOption::new(
            NO_SELECTION_VALUE,
            t!("network.ungrouped"),
        )];
        let mut connections = Vec::new();
        let (kind, width) = match tab {
            NetworkTab::Tunnels => {
                groups.extend(
                    self.tunnel_state
                        .tunnel_groups()
                        .iter()
                        .map(|g| NyaSelectOption::new(g.id.clone(), g.name.clone())),
                );
                connections.push(NyaSelectOption::new(
                    NO_SELECTION_VALUE,
                    t!("network.connectionPickerPlaceholder"),
                ));
                connections.extend(ssh_connection_select_options(
                    self.connection_state.connections(),
                    self.connection_state.groups(),
                ));
                ("tunnel", 640.)
            }
            NetworkTab::Proxies => {
                groups.extend(
                    self.tunnel_state
                        .proxy_groups()
                        .iter()
                        .map(|g| NyaSelectOption::new(g.id.clone(), g.name.clone())),
                );
                ("proxy", 520.)
            }
        };
        let palette = self.theme_palette();
        let metrics = self.effective_ui_metrics();
        let panel =
            cx.new(|cx| NetworkProfilePanel::new(draft, palette, metrics, groups, connections, cx));
        let origin = panel.downgrade();
        self.tunnel_state.page.tab = tab;
        self.tunnel_state.profile_panel = Some(origin.clone());
        cx.subscribe(&panel, |app, panel, event, cx| {
            if app.tunnel_state.profile_panel.as_ref() != Some(&panel.downgrade())
                || !panel.read(cx).is_active()
            {
                return;
            }
            let status = match event {
                ProfileEvent::Connection(id) => {
                    let valid = id
                        .as_ref()
                        .filter(|id| has_ssh(app.connection_state.connections(), id))
                        .cloned();
                    panel.update(cx, |panel, cx| panel.set_target(true, valid, cx));
                    "tunnel SSH connection changed".to_owned()
                }
                ProfileEvent::Group(tab, id) => {
                    let valid = id
                        .as_ref()
                        .filter(|id| match tab {
                            NetworkTab::Tunnels => app.tunnel_state.has_tunnel_group(id),
                            NetworkTab::Proxies => app.tunnel_state.has_proxy_group(id),
                        })
                        .cloned();
                    panel.update(cx, |panel, cx| panel.set_target(false, valid, cx));
                    match tab {
                        NetworkTab::Tunnels => "tunnel group changed",
                        NetworkTab::Proxies => "proxy group changed",
                    }
                    .to_owned()
                }
                ProfileEvent::Status(message) => message.clone(),
            };
            app.shell.set_status(status);
            cx.notify();
        })
        .detach();
        self.shell.set_status(format!("{kind} editor opened"));
        cx.notify();
        let owner = cx.weak_entity();
        let cancel_owner = owner.clone();
        let cancel_origin = origin.clone();
        let dialog = AsyncForm {
            title,
            width,
            action: t!("common.save").to_string(),
            cancel: t!("common.cancel").to_string(),
            content: panel.clone().into(),
        }
        .open(
            window,
            cx,
            move |completion, cx| {
                owner
                    .update(cx, |app, cx| {
                        app.save_network_profile(origin.clone(), completion, cx)
                    })
                    .unwrap_or(false)
            },
            move |cx| {
                let _ = cancel_origin.update(cx, NetworkProfilePanel::close);
                let _ = cancel_owner.update(cx, |app, cx| {
                    if app.tunnel_state.profile_panel.as_ref() == Some(&cancel_origin) {
                        app.tunnel_state.profile_panel = None;
                        app.shell.set_status(format!("{kind} editor closed"));
                        cx.notify();
                    }
                });
            },
        );
        panel.update(cx, |panel, _| panel.dialog = Some(dialog));
    }

    pub(super) fn save_network_profile(
        &mut self,
        origin: WeakEntity<NetworkProfilePanel>,
        completion: FormSaveCompletion,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tunnel_state.profile_panel.as_ref() != Some(&origin) {
            return false;
        }
        let Some(panel) = origin.upgrade() else {
            return false;
        };
        let active = panel.read(cx);
        if !active.is_active() {
            return false;
        }
        let Some(draft) = active.draft.as_ref() else {
            return false;
        };
        let kind = match draft.tab() {
            NetworkTab::Tunnels => "tunnel",
            NetworkTab::Proxies => "proxy",
        };
        let (status, change) = match self
            .tunnel_state
            .profile_change(draft, self.connection_state.connections())
        {
            Ok(change) => change,
            Err(error) => {
                panel.update(cx, |panel, cx| panel.fail(error.into(), cx));
                self.shell.set_status(error);
                cx.notify();
                return false;
            }
        };
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Tunnels, move |store| {
                match &change {
                    ProfileChange::Tunnels(items) => store.replace_tunnels(items)?,
                    ProfileChange::Proxies(items) => store.replace_proxies(items)?,
                }
                Ok(change)
            }),
            move |app, event, cx| {
                let saved = event.outcome.is_ok();
                let current = app.tunnel_state.profile_panel.as_ref() == Some(&origin);
                match event.outcome {
                    Ok(change) => {
                        match change {
                            ProfileChange::Tunnels(items) => app.tunnel_state.commit_tunnels(items),
                            ProfileChange::Proxies(items) => app.tunnel_state.commit_proxies(items),
                        }
                        if current {
                            app.tunnel_state.profile_panel = None;
                            let _ = origin.update(cx, NetworkProfilePanel::close);
                        }
                        app.shell.set_status(status);
                    }
                    Err(error) => {
                        let message = format!("failed to save {kind}: {error}");
                        app.shell.set_status(message.clone());
                        if current {
                            let _ = origin.update(cx, |panel, cx| panel.fail(message, cx));
                        }
                    }
                }
                app.settings
                    .update_store_status(app.shell.status().to_string(), saved);
                completion(saved, cx);
                cx.notify();
            },
            cx,
        );
        if !submitted {
            panel.update(cx, |panel, cx| {
                panel.fail(self.shell.status().to_string(), cx)
            });
        }
        submitted
    }
}
