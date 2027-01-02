use nyaterm_ui::visual::radius;
use std::rc::Rc;
use std::time::Duration;

use super::{
    PendingJump,
    catalog::{SettingsItemId, fallback_chain},
};
use crate::features::NyaTermApp;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::SettingsTab;
use gpui::{
    AnyElement, App, Context, Focusable as _, IntoElement, RenderOnce, WeakEntity, Window, canvas,
    div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_settings_gpui::global_search::{
    GlobalSearchControlCallbacks, GlobalSearchResultsCallbacks, render_global_search_control,
    render_global_search_results,
};

/// Explicit IDs are independent of translations and never contain setting values.
pub(in crate::features::pages::settings) fn item(
    key: &'static str,
    content: impl IntoElement,
    cx: &mut Context<SettingsPanel>,
) -> gpui::Div {
    item_with_panel(key, content.into_any_element(), cx.weak_entity())
}

pub(in crate::features::pages::settings) fn item_with_panel(
    key: &'static str,
    content: AnyElement,
    panel: WeakEntity<SettingsPanel>,
) -> gpui::Div {
    div().min_w_0().w_full().child(SearchAnchor {
        key,
        content,
        panel,
    })
}

#[derive(IntoElement)]
struct SearchAnchor {
    key: &'static str,
    content: AnyElement,
    panel: WeakEntity<SettingsPanel>,
}

impl RenderOnce for SearchAnchor {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(panel) = self.panel.upgrade() else {
            return div().child(self.content);
        };
        let (id, palette, focus, highlighted, notice, pending) = {
            let panel = panel.read(cx);
            let id = SettingsItemId::new(panel.search.page, self.key);
            (
                id,
                panel.theme_palette(),
                panel.search.focus.get(&id).cloned(),
                panel.search.highlighted == Some(id),
                panel
                    .search
                    .notice
                    .as_ref()
                    .filter(|(target, _)| *target == id)
                    .map(|(_, label)| label.clone()),
                panel
                    .search
                    .pending
                    .as_ref()
                    .filter(|jump| jump.candidates.contains(&id))
                    .map(|jump| jump.generation),
            )
        };
        div()
            .min_w_0()
            .relative()
            .debug_selector(move || format!("settings-anchor-{:?}-{}", id.tab, id.key))
            .when_some(focus, |el, focus| el.track_focus(&focus))
            .when(highlighted, |el| {
                el.bg(rgb(palette.row_style().selected))
                    .rounded(radius::SMALL)
            })
            .when_some(notice, |el, label| {
                el.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .pb_2()
                        .child(t!("settings.globalSearch.revealHint", name = label)),
                )
            })
            .child(self.content)
            .when(highlighted, |el| {
                // An overlay stays visible on complex groups with opaque surfaces.
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(rgb(palette.primary))
                        .rounded(radius::SMALL),
                )
            })
            .when_some(pending, |el, generation| {
                el.child(
                    canvas(
                        move |bounds, window, cx| {
                            let panel = panel.downgrade();
                            window.defer(cx, move |window, cx| {
                                let _ = panel.update(cx, |panel, cx| {
                                    let offset = panel.search.page_scroll.offset();
                                    let Some(jump) = panel
                                        .search
                                        .pending
                                        .as_mut()
                                        .filter(|jump| jump.generation == generation)
                                    else {
                                        return;
                                    };
                                    jump.measured.insert(id, (bounds, offset));
                                    if jump.scheduled {
                                        return;
                                    }
                                    jump.scheduled = true;
                                    let owner = cx.weak_entity();
                                    // Every anchor queues its measurement during this frame.
                                    // A second defer runs after those measurements, without
                                    // waiting for another platform frame on an idle window.
                                    window.defer(cx, move |window, cx| {
                                        let _ = owner.update(cx, |panel, cx| {
                                            panel.finish_search_jump(generation, window, cx)
                                        });
                                    });
                                });
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

impl SettingsPanel {
    pub(in crate::features) fn clear_global_search(&mut self, cx: &mut Context<Self>) {
        if self.search.query.is_empty()
            && self.search.pending.is_none()
            && self.search.highlighted.is_none()
            && self.search.notice.is_none()
        {
            return;
        }
        self.search.set_query(String::new());
        self.search
            .input
            .update(cx, |input, cx| input.set_content_silent("", cx));
        cx.notify();
    }

    pub(in crate::features) fn focus_global_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search
            .input
            .update(cx, |input, cx| input.select_all(window, cx));
    }

    pub(in crate::features::pages::settings) fn global_search_control(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let clear_panel = cx.entity();
        let nav_panel = cx.entity();
        let enter_panel = cx.entity();
        let escape_panel = cx.entity();
        render_global_search_control(
            &self.search.input,
            !self.search.query.is_empty(),
            self.ui_metrics().form_control_height(),
            GlobalSearchControlCallbacks {
                on_clear: Rc::new(move |window, cx| {
                    clear_panel.update(cx, |panel, cx| {
                        panel.clear_global_search(cx);
                        panel.focus_global_search(window, cx);
                    });
                }),
                on_vertical_navigation: Rc::new(move |down, window, cx| {
                    nav_panel.update(cx, |panel, cx| {
                        let count = panel.search.results.len();
                        if count == 0 {
                            return;
                        }
                        panel.search.selected = if down {
                            (panel.search.selected + 1).min(count - 1)
                        } else {
                            panel.search.selected.saturating_sub(1)
                        };
                        panel.search.anchors[panel.search.selected].scroll_to(window, cx);
                        window.refresh();
                        cx.notify();
                    });
                }),
                on_plain_enter: Rc::new(move |window, cx| {
                    enter_panel.update(cx, |panel, cx| {
                        panel.open_global_search_result(panel.search.selected, window, cx)
                    });
                }),
                on_escape: Rc::new(move |window, cx| {
                    escape_panel.update(cx, |panel, cx| {
                        if !panel.search.query.is_empty() {
                            panel.clear_global_search(cx);
                        } else {
                            window.focus(&panel.focus_handle(cx), cx);
                        }
                    });
                }),
            },
        )
    }

    pub(in crate::features::pages::settings) fn global_search_results(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let clear_panel = cx.entity();
        let select_panel = cx.entity();
        render_global_search_results(
            self.theme_palette(),
            &self.search.entries,
            &self.search.results,
            &self.search.anchors,
            self.search.selected,
            GlobalSearchResultsCallbacks {
                on_clear: Rc::new(move |window, cx| {
                    clear_panel.update(cx, |panel, cx| {
                        panel.clear_global_search(cx);
                        panel.focus_global_search(window, cx);
                    });
                }),
                on_select: Rc::new(move |position, window, cx| {
                    select_panel.update(cx, |panel, cx| {
                        panel.open_global_search_result(position, window, cx)
                    });
                }),
            },
        )
    }

    pub(in crate::features) fn reveal_sync_section(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.clear_global_search(cx);
        self.jump_to_setting(
            SettingsItemId::new(SettingsTab::SyncBackup, key),
            t!(key).to_string(),
            cx,
        );
    }

    pub(in crate::features) fn reveal_action_layout(
        &mut self,
        surface: nyaterm_core::models::settings::action_layout::ActionSurface,
        cx: &mut Context<Self>,
    ) {
        self.clear_global_search(cx);
        self.action_layout_expanded = Some(surface);
        self.jump_to_setting(
            SettingsItemId::new(SettingsTab::Interaction, surface.settings_key()),
            t!(surface.settings_key()).to_string(),
            cx,
        );
    }

    fn jump_to_setting(&mut self, id: SettingsItemId, label: String, cx: &mut Context<Self>) {
        self.search.generation += 1;
        self.search
            .focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle());
        self.search.pending = Some(PendingJump {
            generation: self.search.generation,
            candidates: vec![id],
            measured: Default::default(),
            scheduled: false,
            label,
        });
        cx.notify();
    }

    fn open_global_search_result(
        &mut self,
        position: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .search
            .results
            .get(position)
            .and_then(|index| self.search.entries.get(*index))
            .cloned()
        else {
            return;
        };
        self.clear_global_search(cx);
        let candidates = fallback_chain(&entry);
        for id in &candidates {
            self.search
                .focus
                .entry(*id)
                .or_insert_with(|| cx.focus_handle());
        }
        self.search.pending = Some(PendingJump {
            generation: self.search.generation,
            candidates,
            measured: Default::default(),
            scheduled: false,
            label: entry.label,
        });
        if entry.id.tab == SettingsTab::Interaction {
            for surface in nyaterm_core::models::settings::action_layout::ActionSurface::ALL {
                if entry.id.key == surface.settings_key() {
                    self.action_layout_expanded = Some(surface);
                }
            }
        }
        if entry.id.tab == SettingsTab::General && entry.id.key == "settings.connectionTypes" {
            self.connection_types_collapsed = false;
        }
        self.with_app(cx, |app, cx| {
            if let Some(group) = entry.id.tab.expandable_group_id()
                && !app.shell.settings_group_is_expanded(group)
            {
                app.shell.toggle_settings_group(group.into());
            }
            if entry.id.tab == SettingsTab::Keybindings {
                app.settings.set_keybinding_search(String::new());
            }
            if entry.id.tab == SettingsTab::Appearance {
                app.ensure_appearance_font_options(cx);
            }
            app.focus_settings_tab_from_search(entry.id.tab, cx);
        });
        cx.notify();
    }

    fn finish_search_jump(&mut self, generation: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.generation != generation {
            return;
        }
        let Some(jump) = self.search.pending.take() else {
            return;
        };
        if !self.with_app(cx, |app, _| {
            app.active_workspace_tab().as_deref()
                == Some(crate::models::WorkspaceTabId::settings_key().as_str())
        }) {
            return;
        }
        let Some((id, (bounds, offset))) = jump
            .candidates
            .iter()
            .find_map(|id| jump.measured.get(id).map(|bounds| (*id, *bounds)))
        else {
            return;
        };
        let viewport = self.search.page_scroll.bounds();
        let y = offset.y + viewport.top() - bounds.top() + px(8.);
        self.search
            .page_scroll
            .set_offset(gpui::point(px(0.), y.min(px(0.))));
        self.search.highlighted = Some(id);
        if id != jump.candidates[0] {
            self.search.notice = Some((id, jump.label));
        }
        if let Some(focus) = self.search.focus.get(&id) {
            window.focus(focus, cx);
        }
        cx.notify();
        cx.spawn(async move |panel, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = panel.update(cx, |panel, cx| {
                if panel.search.generation == generation {
                    panel.search.highlighted = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl NyaTermApp {
    pub(in crate::features) fn try_focus_settings_search(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use nyaterm_ui::NyaDialogWindowExt as _;
        let key = &event.keystroke;
        let primary = if cfg!(target_os = "macos") {
            key.modifiers.platform && !key.modifiers.control
        } else {
            key.modifiers.control && !key.modifiers.platform
        };
        if key.key != "f"
            || !primary
            || key.modifiers.shift
            || key.modifiers.alt
            || self.active_workspace_tab().as_deref()
                != Some(crate::models::WorkspaceTabId::settings_key().as_str())
            || window.has_active_nya_dialog(cx)
            || self.settings.theme_designer().open
            || self.settings.keybinding_recording().is_some()
        {
            return false;
        }
        self.settings_panel
            .clone()
            .update(cx, |panel, cx| panel.focus_global_search(window, cx));
        true
    }
}
