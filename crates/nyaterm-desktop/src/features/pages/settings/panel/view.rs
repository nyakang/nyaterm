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
use nyaterm_i18n::t;
use nyaterm_settings_gpui::navigation::{
    SETTINGS_CONTENT_MAX_WIDTH, settings_action_footer, settings_nav_groups,
    settings_tab_from_nav_id, settings_tab_nav_id,
};
use nyaterm_ui::NyaSettingsLayout;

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
            .child(self.settings_layout(&snapshot, self.quake_focus.is_focused(window), cx))
            .child(self.settings_action_footer(&snapshot, cx))
            .into_any_element()
    }
}

impl SettingsPanel {
    fn settings_layout(
        &mut self,
        snapshot: &SettingsSnapshot,
        recording_quake: bool,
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
            let content = self.settings_tab_content(snapshot, recording_quake, cx);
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
            settings_nav_groups(snapshot.chrome.palette, &snapshot.expanded_groups),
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
        .content_max_width(SETTINGS_CONTENT_MAX_WIDTH)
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

    pub(super) fn settings_tab_content(
        &mut self,
        snapshot: &SettingsSnapshot,
        recording_quake: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match snapshot.active_tab {
            SettingsTab::General => self
                .general_settings_section(recording_quake, cx)
                .into_any_element(),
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
        let dirty = snapshot.draft_dirty || snapshot.settings.theme_designer.dirty();
        settings_action_footer(
            self.pane_width,
            snapshot.chrome.palette,
            dirty,
            snapshot.validation_error.clone(),
            cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, cx| app.cancel_settings(cx));
            }),
            cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, cx| {
                    app.apply_settings_draft(false, cx);
                });
            }),
            cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, cx| {
                    app.confirm_settings_draft(cx);
                });
            }),
        )
    }
}
