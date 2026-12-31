use gpui::{Context, IntoElement, div, prelude::*, px};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaDropdownMenu, NyaMenuItem};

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
            .when_some(
                self.session
                    .active_id()
                    .and_then(|id| self.recording.status(id)),
                |this, status| {
                    use nyaterm_recording::recording::RecordingStatusState;
                    let palette = self.theme_palette();
                    let (label, color) = match status.state {
                        RecordingStatusState::Failed => (t!("recording.failed"), palette.warning),
                        RecordingStatusState::Degraded => {
                            (t!("recording.degraded"), palette.warning)
                        }
                        _ => (t!("recording.recording"), palette.danger),
                    };
                    let mut label = label.into_owned();
                    if status.include_input {
                        label.push_str(&format!(" · {}", t!("recording.inputPresent")));
                    }
                    this.child(
                        NyaButton::new("workspace-recording-status", "")
                            .icon("icons/record.svg")
                            .text_color(gpui::rgb(color))
                            .tooltip(label)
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
    }

    fn workspace_tools_menu_items(&self, cx: &mut Context<Self>) -> Vec<NyaMenuItem> {
        let mut tools = Vec::new();
        if self.workspace_focus_active() {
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
                tools.push(NyaMenuItem::action(label).icon(entry.icon_path()).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.activate_activity_entry(entry, window, cx);
                    }),
                ));
            }
            if !tools.is_empty() {
                tools.push(NyaMenuItem::separator());
            }
        }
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

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use nyaterm_core::models::workspace_layout::BaseLayoutMode;
    use nyaterm_i18n::t;
    use nyaterm_ui::NyaMenuItem;

    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn focus_restores_tool_entries_and_exiting_restores_the_compact_menu() {
        let root = TestConfigDir::new("nyaterm-workspace-tools-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let expected_menus =
            ["menu.file", "menu.view", "menu.terminal", "menu.help"].map(|key| t!(key).to_string());
        let mut focus_entries = None;

        for mode in [BaseLayoutMode::Standard, BaseLayoutMode::Compact] {
            app.update(&mut cx, |app, cx| {
                app.set_workspace_layout_mode(mode.clone(), cx);
                app.enter_workspace_focus(cx);
                let items = app.workspace_tools_menu_items(cx);
                let submenu_start = items.len() - expected_menus.len();
                assert!(submenu_start > 1);
                let entries = &items[..submenu_start - 1];
                assert!(entries.iter().all(|item| item.test_on_click().is_some()));
                let labels = entries
                    .iter()
                    .map(|item| item.test_label().to_string())
                    .collect::<Vec<_>>();
                if let Some(previous) = &focus_entries {
                    assert_eq!(&labels, previous);
                }
                focus_entries = Some(labels);
                assert!(items[submenu_start - 1].test_on_click().is_none());
                assert_eq!(
                    items[submenu_start..]
                        .iter()
                        .map(NyaMenuItem::test_label)
                        .collect::<Vec<_>>(),
                    expected_menus
                );

                app.toggle_workspace_focus(cx);
                assert!(!app.workspace_focus_active());
                assert_eq!(app.workspace_layout_mode(), mode);
                if mode == BaseLayoutMode::Compact {
                    let items = app.workspace_tools_menu_items(cx);
                    assert_eq!(
                        items
                            .iter()
                            .map(NyaMenuItem::test_label)
                            .collect::<Vec<_>>(),
                        expected_menus
                    );
                    assert!(items.iter().all(|item| item.children().is_some()));
                }
            });
        }
    }
}
