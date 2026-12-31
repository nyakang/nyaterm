use std::{cell::RefCell, rc::Rc};

use gpui::{Context, InteractiveElement, ParentElement, Styled, Window, div, px};
use nyaterm_core::plugins::extension::{Grant, Scope};
use nyaterm_i18n::t;
use nyaterm_plugin_host::{manager::CatalogSnapshot, service::PluginOperation};
use nyaterm_ui::{NyaCheckbox, NyaDialogFooter, NyaDialogWindowExt, NyaScrollable};

use super::{PluginPanel, capability_label};
use crate::features::plugins::management::ManagementAction;

impl PluginPanel {
    pub(super) fn prompt_if_foreground(
        &mut self,
        snapshot: &CatalogSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some((id, (_, task))) = snapshot
            .approval_origins
            .iter()
            .find(|(_, (panel, _))| *panel == cx.entity_id().as_u64())
        else {
            return;
        };
        let Some(plugin) = snapshot.plugins.iter().find(|p| p.id == *id) else {
            return;
        };
        let (id, revision) = (id.clone(), plugin.revision);
        let prompt = (id.clone(), revision, *task);
        if self.last_prompt.as_ref() == Some(&prompt) {
            return;
        }
        self.last_prompt = Some(prompt);
        let panel = cx.weak_entity();
        let app = self.app.clone();
        cx.defer(move |cx| {
            let Some(app) = app.upgrade() else { return };
            let Some(window) = app.read(cx).shell.main_window() else {
                return;
            };
            let tab = crate::models::WorkspaceTabId::Plugin(
                nyaterm_core::plugins::management::PluginKey::Wasm(id.clone()),
            )
            .layout_key();
            if app.read(cx).active_workspace_tab().as_ref() != Some(&tab)
                || app.read(cx).security.screen_locked()
                || cx
                    .active_window()
                    .is_none_or(|w| w.window_id() != window.window_id())
            {
                return;
            }
            let _ = window.update(cx, |_, window, cx| {
                let _ = panel.update(cx, |p, cx| p.review_permissions(id, revision, window, cx));
            });
        });
    }

    pub(super) fn review_permissions(
        &self,
        id: String,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let process = self.process.clone();
        if window.has_active_nya_dialog(cx)
            || process
                .read(cx)
                .approvals
                .get(&id)
                .is_some_and(|d| d.is_active())
        {
            return;
        }
        let app = self.app.clone();
        let key = id.clone();
        let selected = Rc::new(RefCell::new(Vec::<Grant>::new()));
        let handle = window.open_tracked_nya_dialog(cx, move |dialog, _, cx| {
            let snapshot = &process.read(cx).snapshot;
            let Some(manifest) = snapshot
                .plugins
                .iter()
                .find(|p| p.id == id && p.revision == revision)
                .and_then(|p| p.manifest.as_ref())
            else {
                return dialog.content(t!("plugins.actionChanged").to_string());
            };
            let Some(requests) = snapshot.permission_requests.get(&id) else {
                return dialog.content(t!("plugins.actionChanged").to_string());
            };
            selected.borrow_mut().retain(|g| requests.contains(g));
            let mut list = div()
                .id("plugin-grants")
                .flex()
                .flex_col()
                .gap_3()
                .max_h(px(320.));
            for (index, grant) in requests.iter().enumerate() {
                let capability = serde_json::to_value(grant.capability).unwrap();
                let label = capability_label(capability.as_str().unwrap());
                let scope = match &grant.scope {
                    Scope::Plugin => id.clone(),
                    Scope::Connection { id } => app
                        .upgrade()
                        .and_then(|app| {
                            let app = app.read(cx);
                            app.connection_state
                                .connection_by_id(id)
                                .map(|c| c.name.clone())
                                .or_else(|| {
                                    app.session.session_info(id).map(|info| info.name.clone())
                                })
                        })
                        .map_or_else(|| id.clone(), |name| format!("{name} · {id}")),
                    Scope::Origin { origin } => origin.clone(),
                    Scope::Directory { path } | Scope::Executable { path } => path.clone(),
                };
                let selection = selected.clone();
                let grant = grant.clone();
                let checked = selection.borrow().contains(&grant);
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            NyaCheckbox::new(format!("plugin-scope-{index}"))
                                .label(label)
                                .checked(checked)
                                .on_click(move |value, window, _| {
                                    let mut selected = selection.borrow_mut();
                                    selected.retain(|g| g != &grant);
                                    if *value {
                                        selected.push(grant.clone());
                                    }
                                    window.refresh();
                                }),
                        )
                        .child(div().pl_5().text_sm().whitespace_normal().child(scope)),
                );
            }
            let content = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(format!("{} ({})", manifest.name, id))
                .child(format!(
                    "{} · {}",
                    t!("plugins.publisher"),
                    manifest.publisher
                ))
                .child(list.overflow_y_scrollbar())
                .child(t!("plugins.grantHint").to_string());
            let (process, id, requests) = (process.clone(), id.clone(), requests.clone());
            let submit = Rc::new(move |grants: Vec<Grant>, cx: &mut gpui::App| {
                process.update(cx, |p, cx| {
                    if p.job_busy(&id) || p.job_busy("\0global") {
                        return false;
                    }
                    p.manage(
                        ManagementAction::Wasm(PluginOperation::AuthorizeBatch {
                            id: id.clone(),
                            expected_revision: revision,
                            grants,
                            reviewed: requests.clone(),
                        }),
                        cx,
                    );
                    true
                })
            });
            let cancel = submit.clone();
            let selection = selected.clone();
            dialog
                .title(t!("plugins.reviewPermissions").to_string())
                .width(490.)
                .content(content)
                .confirm(
                    NyaDialogFooter::new(t!("common.cancel"), t!("plugins.grantSelected"))
                        .action_disabled(selected.borrow().is_empty()),
                )
                .on_ok(move |_, _, cx| {
                    let grants = selection.borrow().clone();
                    if grants.is_empty() {
                        return false;
                    }
                    submit(grants, cx)
                })
                .on_cancel(move |_, _, cx| cancel(Vec::new(), cx))
        });
        self.process.update(cx, |p, _| {
            p.approvals.retain(|_, h| h.is_active());
            p.approvals.insert(key, handle);
        });
    }
}
