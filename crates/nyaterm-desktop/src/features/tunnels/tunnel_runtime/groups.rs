use gpui::{AppContext as _, Context, WeakEntity, Window};
use nyaterm_core::{ProxyGroup, TunnelGroup};
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_ui::dialog::async_form::AsyncForm;

use super::super::group_panel::NetworkGroupPanel;
use crate::features::NyaTermApp;
use crate::features::view_widgets::dialogs::FormSaveCompletion;
use crate::models::{NetworkGroupEditorState, NetworkTab};

enum GroupChange {
    Tunnels(Vec<TunnelGroup>),
    Proxies(Vec<ProxyGroup>),
}

impl NyaTermApp {
    pub(in crate::features) fn open_network_group_editor(
        &mut self,
        tab: NetworkTab,
        group_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = group_id.is_some();
        let name = match (tab, group_id.as_deref()) {
            (NetworkTab::Tunnels, Some(id)) => self
                .tunnel_state
                .tunnel_groups()
                .iter()
                .find(|group| group.id == id)
                .map(|group| group.name.clone()),
            (NetworkTab::Proxies, Some(id)) => self
                .tunnel_state
                .proxy_groups()
                .iter()
                .find(|group| group.id == id)
                .map(|group| group.name.clone()),
            (_, None) => Some(String::new()),
        };
        let Some(name) = name else {
            self.shell
                .set_status("network group is no longer available".to_string());
            cx.notify();
            return;
        };

        let palette = self.theme_palette();
        let metrics = self.effective_ui_metrics();
        let panel = cx.new(|cx| {
            NetworkGroupPanel::new(
                NetworkGroupEditorState {
                    tab,
                    id: group_id,
                    name,
                    error: None,
                },
                palette,
                metrics,
                cx,
            )
        });
        let origin = panel.downgrade();
        self.tunnel_state.group_panel = Some(origin.clone());
        self.shell
            .set_status("network group editor opened".to_string());
        cx.notify();
        let owner = cx.weak_entity();
        let cancel_owner = owner.clone();
        let cancel_origin = origin.clone();
        let dialog = AsyncForm {
            title: if editing {
                t!("network.renameGroup").to_string()
            } else {
                t!("network.newGroup").to_string()
            },
            width: 420.,
            action: t!("common.save").to_string(),
            cancel: t!("common.cancel").to_string(),
            content: panel.clone().into(),
        }
        .open(
            window,
            cx,
            move |completion, cx| {
                let Ok(Some(request)) = origin.update(cx, |panel, cx| panel.submission(cx)) else {
                    return false;
                };
                owner
                    .update(cx, |app, cx| {
                        if app.tunnel_state.group_panel.as_ref() != Some(&origin) {
                            return false;
                        }
                        app.save_network_group_editor(origin.clone(), request, completion, cx)
                    })
                    .unwrap_or(false)
            },
            move |cx| {
                let _ = cancel_owner.update(cx, |app, cx| {
                    if app.tunnel_state.group_panel.as_ref() == Some(&cancel_origin) {
                        app.tunnel_state.group_panel = None;
                        app.shell
                            .set_status("network group editor closed".to_string());
                        cx.notify();
                    }
                });
            },
        );
        panel.update(cx, |panel, _| panel.dialog = Some(dialog));
    }

    fn save_network_group_editor(
        &mut self,
        origin: WeakEntity<NetworkGroupPanel>,
        (tab, group_id, name): (NetworkTab, Option<String>, String),
        completion: FormSaveCompletion,
        cx: &mut Context<Self>,
    ) -> bool {
        let (kind, change) = match tab {
            NetworkTab::Tunnels => (
                "tunnel",
                self.tunnel_state
                    .tunnel_groups_with_upsert(group_id.as_deref(), name.clone())
                    .map(GroupChange::Tunnels),
            ),
            NetworkTab::Proxies => (
                "proxy",
                self.tunnel_state
                    .proxy_groups_with_upsert(group_id.as_deref(), name.clone())
                    .map(GroupChange::Proxies),
            ),
        };
        let Some(change) = change else {
            let message = format!("{kind} group is no longer available");
            self.shell.set_status(message.clone());
            let _ = origin.update(cx, |panel, cx| panel.fail(message, cx));
            cx.notify();
            return false;
        };
        let reply = origin.clone();
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Tunnels, move |store| {
                match &change {
                    GroupChange::Tunnels(groups) => store.replace_tunnel_groups(groups)?,
                    GroupChange::Proxies(groups) => store.replace_proxy_groups(groups)?,
                }
                Ok(change)
            }),
            move |this, event, cx| {
                let saved = event.outcome.is_ok();
                let current = this.tunnel_state.group_panel.as_ref() == Some(&reply);
                match event.outcome {
                    Ok(change) => {
                        match change {
                            GroupChange::Tunnels(groups) => {
                                this.tunnel_state.commit_tunnel_groups(groups)
                            }
                            GroupChange::Proxies(groups) => {
                                this.tunnel_state.commit_proxy_groups(groups)
                            }
                        }
                        if current {
                            this.tunnel_state.group_panel = None;
                        }
                        this.shell
                            .set_status(format!("{kind} group '{name}' saved"));
                    }
                    Err(error) => {
                        let message = format!("failed to save {kind} group: {error}");
                        this.shell.set_status(message.clone());
                        if current {
                            let _ = reply.update(cx, |panel, cx| panel.fail(message, cx));
                        }
                    }
                }
                this.settings
                    .update_store_status(this.shell.status().to_string(), saved);
                completion(saved, cx);
                cx.notify();
            },
            cx,
        );
        if !submitted {
            let _ = origin.update(cx, |panel, cx| {
                panel.fail(self.shell.status().to_string(), cx)
            });
        }
        submitted
    }

    pub(in crate::features) fn open_network_group_delete_confirm(
        &mut self,
        tab: NetworkTab,
        id: String,
        label: String,
        item_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell
            .set_status("network group delete confirmation opened".to_string());
        let description = t!(
            "network.deleteGroupConfirm",
            name = label,
            count = item_count
        )
        .to_string();
        self.open_confirm_dialog(
            (
                t!("network.deleteGroup").to_string(),
                description,
                t!("common.delete").to_string(),
                true,
                move |app, _, cx| {
                    match tab {
                        NetworkTab::Tunnels => {
                            app.delete_tunnel_group(id.clone(), label.clone(), cx)
                        }
                        NetworkTab::Proxies => {
                            app.delete_proxy_group(id.clone(), label.clone(), cx)
                        }
                    }
                    true
                },
            ),
            window,
            cx,
        );
    }

    pub(in crate::features) fn delete_tunnel_group(
        &mut self,
        group_id: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        self.tunnel_state.cancel_group_batch(&group_id);
        let removal = self.tunnel_state.without_tunnel_group(&group_id);
        let groups = removal.groups().to_vec();
        let tunnels = removal.tunnels().to_vec();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Tunnels, move |store| {
                store.replace_tunnel_groups(&groups)?;
                store.replace_tunnels(&tunnels)
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok(()) => {
                        let deleted_tunnel_ids =
                            this.tunnel_state.commit_tunnel_group_removal(removal);
                        this.tunnel_state.cancel_group_batch(&group_id);
                        // Configuration is gone, so the forwards must go too.
                        // Close in the background; a tunnel still opening is
                        // closed by `apply_tunnel_event` once its open lands.
                        let close_failures = deleted_tunnel_ids
                            .iter()
                            .filter(|id| {
                                this.tunnel_state.is_open(id) && !this.tunnel_state.is_pending(id)
                            })
                            .cloned()
                            .collect::<Vec<_>>()
                            .into_iter()
                            .filter_map(|id| this.submit_tunnel_close(id).err())
                            .collect::<Vec<_>>();
                        if let Some(panel) = &this.tunnel_state.group_panel {
                            let _ = panel.update(cx, |panel, cx| {
                                panel.invalidate(NetworkTab::Tunnels, &group_id, cx)
                            });
                        }
                        this.connection_state.remove_network_group_references(
                            NetworkTab::Tunnels,
                            &group_id,
                            &deleted_tunnel_ids,
                        );
                        if close_failures.is_empty() {
                            this.shell
                                .set_status(format!("tunnel group '{label}' deleted"));
                        } else {
                            this.shell.set_status(format!(
                                "tunnel group '{label}' deleted; failed to close tunnels: {}",
                                close_failures.join("; ")
                            ));
                        }
                        this.settings
                            .update_store_status(this.shell.status().to_string(), true);
                    }
                    Err(error) => {
                        this.shell
                            .set_status(format!("failed to delete tunnel group: {error}"));
                        this.settings
                            .update_store_status(this.shell.status().to_string(), false);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn delete_proxy_group(
        &mut self,
        group_id: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        let removal = self.tunnel_state.without_proxy_group(&group_id);
        let groups = removal.groups().to_vec();
        let proxies = removal.proxies().to_vec();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Tunnels, move |store| {
                store.replace_proxy_groups(&groups)?;
                store.replace_proxies(&proxies)
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok(()) => {
                        let deleted_proxy_ids =
                            this.tunnel_state.commit_proxy_group_removal(removal);
                        if let Some(panel) = &this.tunnel_state.group_panel {
                            let _ = panel.update(cx, |panel, cx| {
                                panel.invalidate(NetworkTab::Proxies, &group_id, cx)
                            });
                        }
                        this.connection_state.remove_network_group_references(
                            NetworkTab::Proxies,
                            &group_id,
                            &deleted_proxy_ids,
                        );
                        this.shell
                            .set_status(format!("proxy group '{label}' deleted"));
                        this.settings
                            .update_store_status(this.shell.status().to_string(), true);
                    }
                    Err(error) => {
                        this.shell
                            .set_status(format!("failed to delete proxy group: {error}"));
                        this.settings
                            .update_store_status(this.shell.status().to_string(), false);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
}
