use gpui::{Context, FontWeight, SharedString, div, prelude::*, px, rgb};
use nyaterm_ui::tab_close::NyaTabCloseButton;
use rust_i18n::t;

use crate::features::NyaTermApp;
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
                let group = self
                    .active_workspace_tab()
                    .as_deref()
                    .and_then(|active| tree.leaf_for_tab(active))
                    .map(str::to_string)
                    .or_else(|| tree.first_leaf_id());
                tree.ensure_tab(&key, group.as_deref());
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
        self.shell
            .restore_terminal_window_tree(tree.remove_tab(&key));
        if current.as_deref() == Some(key.as_str()) {
            if let Some(next) = self.workspace_tab_ids().first().cloned() {
                self.activate_workspace_tab(&next, cx);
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
        _index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let key = key();
        let selected = active == Some(key.as_str());
        let click_key = key.clone();
        let close_key = key.clone();
        let tab_group = SharedString::from("monitoring-tab-group");
        div()
            .id("monitoring-tab")
            .h(px(self.workspace_tab_height()))
            .min_w(px(128.))
            .px_3()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .border_r_1()
            .border_color(rgb(palette.border))
            .bg(if selected {
                rgb(palette.bg)
            } else {
                rgb(palette.surface)
            })
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| app.activate_workspace_tab(&click_key, cx)))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_muted))
                    .child(format!("{number}")),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .text_color(rgb(palette.text))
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
