use crate::models::SettingsTab;
use gpui::AnyElement;
use gpui::Context;
use gpui::InteractiveElement as _;
use gpui::IntoElement;
use gpui::ParentElement as _;
use gpui::Render;
use gpui::Styled as _;
use gpui::Window;
use gpui::canvas;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use gpui::rgb;
use nyaterm_ui::NyaSettingsLayout;
use nyaterm_ui::NyaSettingsNavGroup;
use nyaterm_ui::NyaSettingsNavItem;
use rust_i18n::t;

use super::{SettingsPanel, SettingsSnapshot};

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.paint_count += 1;
        }
        self.pane_height = f32::from(window.viewport_size().height);

        let Some(snapshot) = self.snapshot.clone() else {
            return div()
                .track_focus(&self.focus)
                .size_full()
                .into_any_element();
        };

        let panel = cx.weak_entity();
        let measurement = canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                let Some(panel) = panel.upgrade() else { return };
                if panel.read(cx).pane_width == width {
                    return;
                }
                cx.defer(move |cx| {
                    panel.update(cx, |panel, cx| {
                        if panel.pane_width != width {
                            panel.pane_width = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let root = div()
            .track_focus(&self.focus)
            .relative()
            .min_w_0()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            .child(measurement);
        if snapshot.settings.theme_designer.open {
            return root
                .child(self.theme_designer_section(cx))
                .into_any_element();
        }

        let chrome = snapshot.chrome;

        root.bg(chrome.surface)
            .child(self.settings_layout(&snapshot, cx))
            .child(self.settings_action_footer(&snapshot, cx))
            .into_any_element()
    }
}

impl SettingsPanel {
    fn settings_layout(
        &mut self,
        snapshot: &SettingsSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_item_id = settings_tab_nav_id(snapshot.active_tab);
        let active_label = t!(snapshot.active_tab.i18n_key());
        let scroll_handle = self
            .content_scroll_handles
            .entry(active_item_id.to_string())
            .or_default()
            .clone();
        self.search.page = snapshot.active_tab;
        self.search.page_scroll = scroll_handle.clone();
        let searching = self.search.active();
        let (active_item_id, active_label, content, scroll_handle) = if searching {
            (
                "settings-global-search-results",
                t!(
                    "settings.globalSearch.results",
                    count = self.search.result_count()
                ),
                self.global_search_results(cx),
                self.search.results_scroll.clone(),
            )
        } else {
            let content = self.settings_tab_content(snapshot, cx);
            (
                active_item_id,
                active_label,
                super::super::global_search::item("__page__", content, cx).into_any_element(),
                scroll_handle,
            )
        };
        let search_control = self.global_search_control(cx);
        let panel = cx.entity();
        let toggle_panel = panel.clone();
        let measured_panel = panel.downgrade();

        NyaSettingsLayout::new(
            "settings-layout",
            self.settings_nav_groups(snapshot),
            active_item_id,
            content,
        )
        .palette(snapshot.chrome.palette)
        .content_background(snapshot.chrome.transparent_bg)
        .active_title(active_label)
        .sidebar_title(t!("settings.title"))
        .search_control(search_control)
        .content_scroll_handle(scroll_handle)
        .viewport_width(self.pane_width)
        .content_max_width(settings_content_max_width(snapshot.active_tab))
        .on_content_width_changed(move |width, _, cx| {
            let _ = measured_panel.update(cx, |panel, cx| {
                if panel.content_width != width {
                    panel.content_width = width;
                    cx.notify();
                }
            });
        })
        .compact_breakpoint(640.)
        .wide_breakpoint(1024.)
        .on_select(move |item_id, _, cx| {
            if let Some(tab) = settings_tab_from_nav_id(item_id.as_ref()) {
                panel.update(cx, |panel, cx| {
                    panel.clear_global_search(cx);
                    panel.with_app(cx, |app, cx| {
                        if tab == SettingsTab::Appearance {
                            app.ensure_appearance_font_options(cx);
                        }
                        app.focus_settings_tab(tab, cx);
                        if tab == SettingsTab::AiAgents {
                            app.refresh_ai_agents(cx);
                        }
                    });
                });
            }
        })
        .on_toggle_group(move |group_id, _, cx| {
            toggle_panel.update(cx, |panel, cx| {
                panel.with_app(cx, |app, _| {
                    app.shell.toggle_settings_group(group_id.to_string());
                });
            });
        })
    }

    fn settings_nav_groups(&self, snapshot: &SettingsSnapshot) -> Vec<NyaSettingsNavGroup> {
        let palette = snapshot.chrome.palette;
        vec![
            NyaSettingsNavGroup::new(
                "workspace",
                t!("settings.groupWorkspace"),
                "icons/settings/dashboard.svg",
            )
            .accent(palette.link)
            .expanded(snapshot.group_is_expanded("workspace"))
            .items([
                settings_nav_item(SettingsTab::General),
                settings_nav_item(SettingsTab::Appearance),
                settings_nav_item(SettingsTab::Interaction),
                settings_nav_item(SettingsTab::Keybindings),
            ]),
            NyaSettingsNavGroup::new(
                "terminal_session",
                t!("settings.groupTerminalSession"),
                "icons/settings/terminal.svg",
            )
            .accent(palette.success)
            .expanded(snapshot.group_is_expanded("terminal_session"))
            .items([
                settings_nav_item(SettingsTab::TerminalGeneral),
                settings_nav_item(SettingsTab::Search),
                settings_nav_item(SettingsTab::Translation),
                settings_nav_item(SettingsTab::RemoteMonitoring),
            ]),
            NyaSettingsNavGroup::new("ai_group", t!("ai.title"), "icons/settings/ai.svg")
                .accent(0xbc8cff)
                .expanded(snapshot.group_is_expanded("ai_group"))
                .items([
                    settings_nav_item(SettingsTab::AiGeneral),
                    settings_nav_item(SettingsTab::AiModels),
                    settings_nav_item(SettingsTab::AiAgents),
                    settings_nav_item(SettingsTab::AiRules),
                ]),
            NyaSettingsNavGroup::standalone([
                settings_nav_item(SettingsTab::Transfer),
                settings_nav_item(SettingsTab::Security),
                settings_nav_item(SettingsTab::SyncBackup),
            ]),
        ]
    }

    pub(super) fn settings_tab_content(
        &mut self,
        snapshot: &SettingsSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match snapshot.active_tab {
            SettingsTab::General => self.general_settings_section(cx).into_any_element(),
            SettingsTab::Appearance => self.appearance_settings_section(cx).into_any_element(),
            SettingsTab::Interaction => self.interaction_settings_section(cx).into_any_element(),
            SettingsTab::Keybindings => self.keybindings_settings_section(cx).into_any_element(),
            SettingsTab::TerminalGeneral => self
                .terminal_general_settings_section(cx)
                .into_any_element(),
            SettingsTab::RemoteMonitoring => self
                .remote_monitoring_settings_section(cx)
                .into_any_element(),
            SettingsTab::Search => self.terminal_search_settings_section(cx).into_any_element(),
            SettingsTab::Translation => self.translation_settings_section(cx).into_any_element(),
            SettingsTab::AiGeneral => self.ai_settings_section(cx).into_any_element(),
            SettingsTab::AiModels => self.ai_models_settings_section(cx).into_any_element(),
            SettingsTab::AiRules => self.ai_rules_settings_section(cx).into_any_element(),
            SettingsTab::AiAgents => self.ai_agents_settings_section(cx).into_any_element(),
            SettingsTab::Transfer => self.transfer_settings_section(cx).into_any_element(),
            SettingsTab::Security => self.security_settings_section(cx).into_any_element(),
            SettingsTab::SyncBackup => self.cloud_sync_settings_section(cx).into_any_element(),
        }
    }

    fn settings_action_footer(
        &mut self,
        snapshot: &SettingsSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let dirty = snapshot.draft_dirty || snapshot.settings.theme_designer.dirty();
        let validation_error = snapshot.validation_error.clone();
        // Keep save actions reachable while the status below explains validation
        // errors. The runtime rejects invalid drafts and keeps settings open.
        let apply_disabled = !dirty;
        let status = validation_error.clone().unwrap_or_else(|| {
            if dirty {
                t!("settings.unappliedChanges").to_string()
            } else {
                String::new()
            }
        });
        let cancel_label = t!("common.cancel");
        let apply_label = t!("common.apply");
        let confirm_label = t!("common.confirm");

        let content = div()
            .debug_selector(|| "settings-footer-content".into())
            .min_h(px(48.))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .when(self.pane_width < 640. && !status.is_empty(), |this| {
                this.flex_col().items_stretch()
            })
            .py_2()
            .when(!status.is_empty(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "settings-footer-status".into())
                        .min_w_0()
                        .flex_1()
                        .text_size(px(12.))
                        .text_color(if validation_error.is_some() {
                            rgb(palette.warning)
                        } else {
                            rgb(palette.text_muted)
                        })
                        .child(status),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_wrap()
                    .justify_end()
                    .child(super::super::settings_button(
                        "settings-cancel",
                        cancel_label,
                        cx.listener(|panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| app.cancel_settings(cx));
                        }),
                    ))
                    .child(
                        div().debug_selector(|| "settings-apply".into()).child(
                            super::super::settings_button(
                                "settings-apply",
                                apply_label,
                                cx.listener(|panel, _, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        app.apply_settings_draft(false, cx);
                                    });
                                }),
                            )
                            .disabled(apply_disabled),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "settings-confirm".into()).child(
                            super::super::settings_button(
                                "settings-confirm",
                                confirm_label,
                                cx.listener(|panel, _, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        app.confirm_settings_draft(cx);
                                    });
                                }),
                            )
                            .variant(nyaterm_ui::NyaButtonVariant::Primary),
                        ),
                    ),
            );
        NyaSettingsLayout::aligned_footer(
            self.pane_width,
            settings_content_max_width(snapshot.active_tab),
            content,
        )
        .debug_selector(|| "settings-footer".into())
        .flex_none()
        .border_t_1()
        .border_color(gpui::rgba((palette.border << 8) | 0x66))
    }
}

impl SettingsSnapshot {
    fn group_is_expanded(&self, group: &str) -> bool {
        self.expanded_groups
            .iter()
            .any(|expanded| expanded == group)
    }
}

fn settings_content_max_width(tab: SettingsTab) -> f32 {
    match tab {
        SettingsTab::Keybindings
        | SettingsTab::AiModels
        | SettingsTab::AiAgents
        | SettingsTab::SyncBackup => 1024.,
        _ => 760.,
    }
}

fn settings_nav_item(tab: SettingsTab) -> NyaSettingsNavItem {
    NyaSettingsNavItem::new(
        settings_tab_nav_id(tab),
        t!(tab.i18n_key()),
        tab.icon_path(),
    )
}

fn settings_tab_nav_id(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "settings-tab-general",
        SettingsTab::Appearance => "settings-tab-appearance",
        SettingsTab::Interaction => "settings-tab-interaction",
        SettingsTab::Keybindings => "settings-tab-keybindings",
        SettingsTab::TerminalGeneral => "settings-tab-terminal-general",
        SettingsTab::RemoteMonitoring => "settings-tab-remote-monitoring",
        SettingsTab::Search => "settings-tab-search",
        SettingsTab::Translation => "settings-tab-translation",
        SettingsTab::AiGeneral => "settings-tab-ai-general",
        SettingsTab::AiModels => "settings-tab-ai-models",
        SettingsTab::AiRules => "settings-tab-ai-rules",
        SettingsTab::AiAgents => "settings-tab-ai-agents",
        SettingsTab::Transfer => "settings-tab-transfer",
        SettingsTab::Security => "settings-tab-security",
        SettingsTab::SyncBackup => "settings-tab-sync-backup",
    }
}

fn settings_tab_from_nav_id(id: &str) -> Option<SettingsTab> {
    match id {
        "settings-tab-general" => Some(SettingsTab::General),
        "settings-tab-appearance" => Some(SettingsTab::Appearance),
        "settings-tab-interaction" => Some(SettingsTab::Interaction),
        "settings-tab-keybindings" => Some(SettingsTab::Keybindings),
        "settings-tab-terminal-general" => Some(SettingsTab::TerminalGeneral),
        "settings-tab-remote-monitoring" => Some(SettingsTab::RemoteMonitoring),
        "settings-tab-search" => Some(SettingsTab::Search),
        "settings-tab-translation" => Some(SettingsTab::Translation),
        "settings-tab-ai-general" => Some(SettingsTab::AiGeneral),
        "settings-tab-ai-models" => Some(SettingsTab::AiModels),
        "settings-tab-ai-rules" => Some(SettingsTab::AiRules),
        "settings-tab-ai-agents" => Some(SettingsTab::AiAgents),
        "settings-tab-transfer" => Some(SettingsTab::Transfer),
        "settings-tab-security" => Some(SettingsTab::Security),
        "settings-tab-sync-backup" => Some(SettingsTab::SyncBackup),
        _ => None,
    }
}
