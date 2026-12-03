use gpui::{Context, IntoElement, div, prelude::*, px};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;
use nyaterm_ui::{NyaButton, NyaDropdownMenu, NyaMenuItem};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::models::{ActivityBarEntry, TitleMenu};

impl NyaTermApp {
    pub(super) fn workspace_tools_controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = self.effective_ui_metrics();
        let focus = self.workspace_focus_active();
        let show_tools = focus || self.workspace_layout_mode() == BaseLayoutMode::Compact;
        div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(metrics.gap()))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(show_tools, |this| {
                this.child(
                    div()
                        .flex()
                        .debug_selector(|| "workspace-tools-control".into())
                        .child(
                            NyaDropdownMenu::new("workspace-tools-menu")
                                .icon("icons/menu/menu.svg")
                                .tooltip(t!("workspaceLayout.tools"))
                                .items(self.workspace_tools_menu_items(cx)),
                        ),
                )
            })
            .when(self.sync_input.input_selection_active(), |this| {
                this.child(
                    NyaButton::new("workspace-broadcast-status", "")
                        .icon("icons/session/sync-input.svg")
                        .tooltip(t!("syncGroup.broadcastActive"))
                        .metrics(metrics)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_sync_groups(window, cx)),
                        ),
                )
            })
            .when(
                self.session
                    .active_id()
                    .is_some_and(|id| self.recording.is_recording(id)),
                |this| {
                    this.child(
                        NyaButton::new("workspace-recording-status", "")
                            .icon("icons/record.svg")
                            .tooltip(t!("recording.panelTitle"))
                            .metrics(metrics)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.activate_activity_entry(
                                    ActivityBarEntry::Recording,
                                    window,
                                    cx,
                                )
                            })),
                    )
                },
            )
            .when(focus, |this| {
                this.child(
                    NyaButton::new("exit-workspace-focus", "")
                        .icon("icons/window/restore.svg")
                        .tooltip(t!("workspaceLayout.exitFocus"))
                        .metrics(metrics)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_workspace_focus(cx);
                            this.focus_active_workspace_surface(window, cx);
                        })),
                )
            })
    }

    fn workspace_tools_menu_items(&self, cx: &mut Context<Self>) -> Vec<NyaMenuItem> {
        let mut tools = Vec::new();
        let mut entries = std::collections::HashSet::new();
        let layout = self.shell.activity_bar_layout();
        let ids = layout
            .left_top
            .iter()
            .chain(&layout.right_top)
            .chain(&layout.left_bottom)
            .chain(&layout.right_bottom)
            .cloned()
            .collect::<Vec<_>>();
        for id in ids {
            if !entries.insert(id.clone()) {
                continue;
            }
            let Some(entry) = ActivityBarEntry::from_persistence_id(&id) else {
                continue;
            };
            let label = entry
                .i18n_key()
                .map(|key| t!(key).to_string())
                .unwrap_or_else(|| entry.label().into());
            tools.push(
                NyaMenuItem::action(label)
                    .icon(entry.icon_path())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_activity_entry(entry, window, cx);
                    })),
            );
        }
        tools.push(NyaMenuItem::separator());
        for menu in [
            TitleMenu::File,
            TitleMenu::View,
            TitleMenu::Terminal,
            TitleMenu::Help,
        ] {
            let label = match menu {
                TitleMenu::File => t!("menu.file"),
                TitleMenu::View => t!("menu.view"),
                TitleMenu::Terminal => t!("menu.terminal"),
                TitleMenu::Help => t!("menu.help"),
            };
            tools.push(NyaMenuItem::submenu(label, self.title_menu_items(menu, cx)));
        }
        tools
    }

    pub(super) fn workspace_layout_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "workspace-layout-control".into())
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                NyaDropdownMenu::new("workspace-layout-menu")
                    .icon("icons/menu/panels-top-left.svg")
                    .tooltip(t!("workspaceLayout.title"))
                    .items(self.workspace_layout_menu_items(cx))
                    .open(self.shell.workspace_layout_menu_open())
                    .on_open_change(cx.listener(|this, open, _, cx| {
                        this.shell.set_workspace_layout_menu_open(*open);
                        cx.notify();
                    })),
            )
    }
}
