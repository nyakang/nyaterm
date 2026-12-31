use gpui::{Context, FontWeight, MouseButton, SharedString, div, prelude::*, px, rgb, rgba, svg};
use nyaterm_i18n::t;
use nyaterm_ui::NyaTooltip;
use nyaterm_ui::tab_close::NyaTabCloseButton;

use crate::features::NyaTermApp;
use crate::features::shell::session_tabs::SessionStripTabId;
use crate::features::shell::{SessionTabDragPreview, WorkspaceTabDragPayload};
use crate::models::WorkspaceTabId;

fn key() -> String {
    WorkspaceTabId::monitoring_key()
}

impl NyaTermApp {
    pub(in crate::features) fn monitoring_tab_is_open(&self) -> bool {
        self.workspace_tab_ids()
            .iter()
            .any(|tab| WorkspaceTabId::from_layout_key(tab).is_monitoring())
    }

    pub(in crate::features) fn open_monitoring_workspace_tab(&mut self, cx: &mut Context<Self>) {
        let key = key();
        if !self.monitoring_tab_is_open() {
            self.ensure_terminal_windows_root();
            if self.shell.terminal_window_tree().is_none() {
                self.shell
                    .ensure_terminal_windows_root(vec![key.clone()], Some(key.clone()));
            } else if let Some(mut tree) = self.shell.terminal_window_tree() {
                let after = self.active_workspace_tab();
                let group = after
                    .as_deref()
                    .and_then(|active| tree.leaf_for_tab(active))
                    .map(str::to_string)
                    .or_else(|| self.shell.workspace.focused_group.clone())
                    .or_else(|| tree.first_leaf_id());
                tree.ensure_tab(&key, group.as_deref());
                if let Some(after) = after.as_deref().filter(|active| tree.contains_tab(active))
                    && let Some(before) = tree.leaf_tab_ids_for_tab(after).and_then(|tabs| {
                        let index = tabs.iter().position(|tab| tab == after)?;
                        tabs.get(index + 1).cloned()
                    })
                {
                    tree.place_tab_before(&key, &before);
                }
                let _ = tree.set_active_tab(&key);
                self.shell.restore_terminal_window_tree(Some(tree));
            }
        }
        self.activate_workspace_tab(&key, cx);
    }

    pub(in crate::features) fn activate_monitoring_workspace_tab(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.session.clear_active_start_selection();
        self.shell.workspace.focused_group = self.shell.sync_terminal_windows_active_tab(&key());
        self.shell.set_pane_focus_mode(false);
        self.shell.navigation.selected_nav = crate::models::NavItem::Workspace;
        self.shell.request_session_tab_scroll_into_view();
        self.close_action_link_menu(cx);
        self.shell.set_status(t!("monitoring.title").to_string());
        cx.notify();
    }

    pub(in crate::features) fn remove_monitoring_workspace_tab(&mut self, cx: &mut Context<Self>) {
        let key = key();
        let Some(mut tree) = self.shell.terminal_window_tree() else {
            return;
        };
        if !tree.contains_tab(&key) {
            return;
        }
        let current = self.active_workspace_tab();
        let preferred = tree.leaf_tab_ids_for_tab(&key).and_then(|tabs| {
            let index = tabs.iter().position(|tab| tab == &key)?;
            tabs[..index]
                .iter()
                .rev()
                .chain(tabs[index + 1..].iter())
                .find(|tab| tab.as_str() != key)
                .cloned()
        });
        let next_tree = tree.remove_tab(&key);
        self.shell.restore_terminal_window_tree(next_tree);
        if current.as_deref() == Some(key.as_str()) {
            let next = preferred
                .or_else(|| {
                    self.shell
                        .workspace
                        .focused_group
                        .as_deref()
                        .and_then(|group| self.shell.terminal_group_tabs(group))
                        .and_then(|(_, active)| active)
                })
                .or_else(|| self.workspace_tab_ids().first().cloned());
            if let Some(next) = next {
                self.activate_workspace_tab(&next, cx);
            } else {
                self.shell.workspace.focused_group = None;
            }
        }
        self.persist_open_tabs();
        cx.notify();
    }

    pub(in crate::features) fn monitoring_workspace_tab_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.monitoring.render(self, cx, false)
    }

    pub(in crate::features) fn monitoring_empty_workspace_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.monitoring.render(self, cx, true)
    }

    pub(in crate::features) fn monitoring_strip_tab(
        &mut self,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let key = key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from("monitoring-tab-group");
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let drop_key = key.clone();
        let close_key = key.clone();
        let title = t!("monitoring.title").to_string();
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision,
            tab_id: SessionStripTabId::Workspace(WorkspaceTabId::Monitoring),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: title.clone(),
            kind_icon: "icons/resources.svg",
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.primary,
        };
        let app = cx.weak_entity();
        let drag_app = app;
        div()
            .id("monitoring-tab")
            .debug_selector(|| "monitoring-tab".into())
            .group(tab_group.clone())
            .h(px(self.workspace_tab_height()))
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative()
            .border_r_1()
            .border_color(rgba(palette.hairline_border_rgba()))
            .when(
                !selected && !self.workspace_title_tabs_integrated(),
                |this| this.border_b_1(),
            )
            .bg(if selected {
                self.shell_surface_color(palette.bg)
            } else {
                rgba(0x00000000)
            })
            .cursor_default()
            .hover(move |this| this.bg(hover_bg))
            .tooltip(move |window, cx| NyaTooltip::new(title.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.request_workspace_tabs_close(vec![key.clone()], None, cx);
                }),
            )
            .on_drag(payload, move |payload, position, window, cx| {
                let _ = drag_app.update(cx, |app, cx| {
                    app.begin_session_tab_drag(payload, position, window, cx)
                });
                cx.new(|_| SessionTabDragPreview::new(payload.clone(), position))
            })
            .on_drop(
                cx.listener(move |app, payload: &WorkspaceTabDragPayload, _, cx| {
                    let group = app.shell.terminal_group_for_tab(&drop_key);
                    if payload.tab_id.is_start()
                        && (payload.source_workspace_id != app.workspace_id
                            || payload.source_group_id != group)
                    {
                        app.clear_session_tab_drag(cx);
                        return;
                    }
                    app.accept_session_tab_drop(payload, cx);
                    if app.commit_session_tab_preview(payload, &group, cx) {
                        return;
                    }
                    if payload.source_workspace_id == app.workspace_id {
                        app.reorder_session_relative(
                            payload.tab_id.layout_key(),
                            drop_key.clone(),
                            false,
                            cx,
                        );
                    }
                }),
            )
            .when(selected, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(palette.primary)),
                )
            })
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/resources.svg")
                            .size(px(14.))
                            .text_color(rgb(palette.text_muted)),
                    ),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(number.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(160.))
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(t!("monitoring.title")),
            )
            .child(
                NyaTabCloseButton::new(
                    "monitoring-tab-close",
                    tab_group,
                    palette,
                    t!("common.close"),
                )
                .active(selected)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};
    use nyaterm_core::{
        MonitoringDashboard, MonitoringDashboardLayout, MonitoringDashboardTarget,
        MonitoringDashboardsDocument,
    };

    use crate::features::monitoring::{MonitoringSample, sample_key};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::WorkspaceTabId;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn opening_and_closing_monitoring_tab_preserves_neighbor_session() {
        let root = TestConfigDir::new("nyaterm-monitoring-tab-lifecycle");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let key = WorkspaceTabId::monitoring_key();

        cx.update_entity(&app, |app, cx| {
            app.open_monitoring_workspace_tab(cx);
            assert!(app.monitoring_tab_is_open());
            assert_eq!(app.active_workspace_tab().as_deref(), Some(key.as_str()));

            app.remove_monitoring_workspace_tab(cx);
            assert!(!app.monitoring_tab_is_open());
            assert_eq!(app.active_workspace_tab().as_deref(), Some("local"));
            assert!(app.session.has_session("local"));
        });
    }

    #[test]
    fn direct_layout_switch_updates_layout_without_clearing_sample_history() {
        let root = TestConfigDir::new("nyaterm-monitoring-direct-layout-switch");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");

        cx.update_entity(&app, |app, cx| {
            let document = MonitoringDashboardsDocument {
                dashboards: vec![MonitoringDashboard {
                    id: "dash-1".into(),
                    name: "Prod".into(),
                    layout: MonitoringDashboardLayout::List,
                    targets: vec![MonitoringDashboardTarget::new("host-1", "Host 1")],
                    ..Default::default()
                }],
                ..Default::default()
            };
            app.monitoring.replace_document(document, cx);

            let key = sample_key("dash-1", "host-1");
            app.monitoring.histories.insert(
                key.clone(),
                vec![MonitoringSample {
                    cpu: Some(33.5),
                    memory: Some(61.2),
                    disk: Some(45.0),
                    gpu: None,
                    npu: None,
                    rx: 2048.,
                    tx: 1024.,
                    updated_at_ms: 1000,
                    error: None,
                }]
                .into(),
            );

            app.set_monitoring_dashboard_layout(MonitoringDashboardLayout::Cards, cx);

            let selected = app
                .monitoring
                .selected_with_runtime_targets()
                .expect("selected dashboard");
            assert_eq!(selected.layout, MonitoringDashboardLayout::Cards);
            assert_eq!(
                app.monitoring.histories.get(&key).map(|v| v.len()),
                Some(1),
                "switching between list and cards must not wipe collected samples"
            );
        });
    }
}
