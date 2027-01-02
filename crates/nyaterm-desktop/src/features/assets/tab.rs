use gpui::{Context, FontWeight, MouseButton, SharedString, div, prelude::*, px, rgb, rgba, svg};
use nyaterm_i18n::t;
use nyaterm_ui::NyaTooltip;
use nyaterm_ui::tab_close::NyaTabCloseButton;

use crate::features::NyaTermApp;
use crate::features::shell::session_tabs::SessionStripTabId;
use crate::features::shell::{SessionTabDragPreview, WorkspaceTabDragPayload};
use crate::models::WorkspaceTabId;

fn key() -> String {
    WorkspaceTabId::assets_key()
}

impl NyaTermApp {
    pub(in crate::features) fn assets_tab_is_open(&self) -> bool {
        self.workspace_tab_ids()
            .iter()
            .any(|tab| WorkspaceTabId::from_layout_key(tab).is_assets())
    }

    pub(in crate::features) fn open_assets_workspace_tab(&mut self, cx: &mut Context<Self>) {
        let key = key();
        if !self.assets_tab_is_open() {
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

    pub(in crate::features) fn activate_assets_workspace_tab(&mut self, cx: &mut Context<Self>) {
        self.session.clear_active_start_selection();
        self.shell.workspace.focused_group = self.shell.sync_terminal_windows_active_tab(&key());
        self.shell.set_pane_focus_mode(false);
        self.shell.navigation.selected_nav = crate::models::NavItem::Workspace;
        self.shell.request_session_tab_scroll_into_view();
        self.close_action_link_menu(cx);
        self.shell.set_status(t!("assets.title").to_string());
        cx.notify();
    }

    pub(in crate::features) fn remove_assets_workspace_tab(&mut self, cx: &mut Context<Self>) {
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

    pub(in crate::features) fn asset_workspace_tab_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.asset_workspace_content(false, cx)
    }

    pub(in crate::features) fn assets_strip_tab(
        &mut self,
        index: usize,
        number: usize,
        active: Option<&str>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let key = key();
        let selected = active == Some(key.as_str());
        let tab_group = SharedString::from("assets-tab-group");
        let hover_bg = self.shell_surface_color(palette.hover);
        let click_key = key.clone();
        let drop_key = key.clone();
        let close_key = key.clone();
        let title = t!("assets.title").to_string();
        let payload = WorkspaceTabDragPayload {
            source_workspace_id: self.workspace_id,
            root_tab_id: key.clone(),
            source_revision: self.workspace_revision,
            tab_id: SessionStripTabId::Workspace(WorkspaceTabId::Assets),
            order_index: index,
            source_group_id: self.shell.terminal_group_for_tab(&key),
            display_name: title.clone(),
            kind_icon: super::ASSETS_TAB_ICON,
            preview_background: palette.surface,
            preview_border: palette.border,
            preview_text: palette.text,
            preview_text_muted: palette.text_muted,
            preview_accent: palette.primary,
        };
        let app = cx.weak_entity();
        let drag_app = app.clone();
        let tab = div()
            .id("assets-tab")
            .debug_selector(|| "assets-tab".into())
            .group(tab_group.clone())
            .min_w(px(118.))
            .max_w(px(236.))
            .flex_none()
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .relative();
        let tab = self
            .style_workspace_strip_tab(
                tab,
                index,
                selected,
                self.shell_surface_color(palette.bg),
                rgba(0x00000000),
            )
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
            .when(selected && !self.workspace_modern_chrome(), |this| {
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
                            .path(super::ASSETS_TAB_ICON)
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
                    .font_weight(if self.workspace_modern_chrome() && selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if selected {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(t!("assets.title")),
            )
            .child(
                NyaTabCloseButton::new("assets-tab-close", tab_group, palette, t!("common.close"))
                    .active(selected)
                    .modern(self.workspace_modern_chrome())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.request_workspace_tabs_close(vec![close_key.clone()], None, cx);
                    })),
            );
        tab.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::WorkspaceTabId;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn opening_assets_adds_a_transient_tab_without_touching_the_session() {
        let root = TestConfigDir::new("nyaterm-assets-tab-open");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let key = WorkspaceTabId::assets_key();

        cx.update_entity(&app, |app, cx| {
            app.open_assets_workspace_tab(cx);

            assert!(app.session.has_session("local"));
            assert!(app.workspace_tab_ids().iter().any(|tab| tab == &key));
            assert_eq!(app.active_workspace_tab().as_deref(), Some(key.as_str()));
            assert_eq!(app.serialize_open_tabs().len(), 1);
        });
    }

    #[test]
    fn closing_assets_returns_to_the_previous_tab() {
        let root = TestConfigDir::new("nyaterm-assets-tab-close");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");

        cx.update_entity(&app, |app, cx| {
            app.open_assets_workspace_tab(cx);
            app.remove_assets_workspace_tab(cx);

            assert!(!app.assets_tab_is_open());
            assert_eq!(app.active_workspace_tab().as_deref(), Some("local"));
            assert!(app.session.has_session("local"));
        });
    }
}
