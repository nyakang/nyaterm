use super::{
    PendingJump,
    catalog::{DEFINITIONS, SettingsItemId},
};
use crate::features::NyaTermApp;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::SettingsTab;
use gpui::{
    AnyElement, App, Context, Focusable as _, IntoElement, RenderOnce, WeakEntity, Window, canvas,
    div, prelude::*, px, rgb, rgba,
};
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaSearchInput};
use rust_i18n::t;
use std::time::Duration;

/// Explicit IDs are independent of translations and never contain setting values.
pub(in crate::features::pages::settings) fn item(
    key: &'static str,
    content: impl IntoElement,
    cx: &mut Context<SettingsPanel>,
) -> gpui::Div {
    div().min_w_0().w_full().child(SearchAnchor {
        key,
        content: content.into_any_element(),
        panel: cx.weak_entity(),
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
                el.bg(rgba((palette.primary << 8) | 0x22)).rounded(px(4.))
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
                        .rounded(px(4.)),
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
        let enter_panel = cx.entity();
        let escape_panel = cx.entity();
        let clear = NyaButton::new("settings-search-clear", "×")
            .variant(NyaButtonVariant::Ghost)
            .tooltip(t!("settings.globalSearch.clear"))
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.clear_global_search(cx);
                panel.focus_global_search(window, cx);
            }));
        div()
            .w_full()
            .min_w_0()
            .h(px(self.ui_metrics().form_control_height()))
            .debug_selector(|| "settings-global-search-control".into())
            .child(
                NyaSearchInput::new("settings-global-search", &self.search.input)
                    .when(!self.search.query.is_empty(), |input| input.trailing(clear))
                    .on_vertical_navigation(cx.listener(|panel, down: &bool, window, cx| {
                        let count = panel.search.results.len();
                        if count == 0 {
                            return;
                        }
                        panel.search.selected = if *down {
                            (panel.search.selected + 1).min(count - 1)
                        } else {
                            panel.search.selected.saturating_sub(1)
                        };
                        panel.search.anchors[panel.search.selected].scroll_to(window, cx);
                        window.refresh();
                        cx.notify();
                    }))
                    .on_plain_enter(move |window, cx| {
                        enter_panel.update(cx, |panel, cx| {
                            panel.open_global_search_result(panel.search.selected, window, cx)
                        })
                    })
                    .on_escape(move |window, cx| {
                        escape_panel.update(cx, |panel, cx| {
                            if !panel.search.query.is_empty() {
                                panel.clear_global_search(cx);
                            } else {
                                window.focus(&panel.focus_handle(cx), cx);
                            }
                        })
                    }),
            )
    }

    pub(in crate::features::pages::settings) fn global_search_results(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let mut rows = div().min_w_0().flex().flex_col();
        if self.search.results.is_empty() {
            return rows
                .child(
                    div()
                        .py_6()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("settings.globalSearch.empty")),
                )
                .child(
                    NyaButton::new(
                        "settings-search-empty-clear",
                        t!("settings.globalSearch.clear"),
                    )
                    .on_click(cx.listener(|panel, _, window, cx| {
                        panel.clear_global_search(cx);
                        panel.focus_global_search(window, cx);
                    })),
                )
                .into_any_element();
        }
        for (position, &index) in self.search.results.iter().enumerate() {
            let entry = &self.search.entries[index];
            rows = rows.child(
                div()
                    .id(("settings-search-result", position))
                    .min_w_0()
                    .px_3()
                    .py_3()
                    .anchor_scroll(Some(self.search.anchors[position].clone()))
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .cursor_pointer()
                    .when(position == self.search.selected, |row| {
                        row.bg(rgba((palette.primary << 8) | 0x18))
                    })
                    .hover(|row| row.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.open_global_search_result(position, window, cx)
                    }))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(entry.path.clone()),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .text_color(rgb(palette.text))
                            .child(entry.label.clone()),
                    )
                    .when(!entry.description.is_empty(), |row| {
                        row.child(
                            div()
                                .mt_1()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(entry.description.clone()),
                        )
                    }),
            );
        }
        rows.into_any_element()
    }

    pub(in crate::features) fn reveal_action_layout(
        &mut self,
        surface: nyaterm_core::models::settings::action_layout::ActionSurface,
        cx: &mut Context<Self>,
    ) {
        self.clear_global_search(cx);
        self.action_layout_expanded = Some(surface);
        self.search.generation += 1;
        let id = SettingsItemId::new(SettingsTab::Interaction, surface.settings_key());
        self.search
            .focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle());
        self.search.pending = Some(PendingJump {
            generation: self.search.generation,
            candidates: vec![id],
            measured: Default::default(),
            scheduled: false,
            label: t!(surface.settings_key()).to_string(),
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
        let mut candidates = vec![entry.target];
        let mut parent = entry.fallback;
        while !candidates.contains(&parent) {
            candidates.push(parent);
            if parent.key == "__page__" {
                break;
            }
            parent = SettingsItemId::new(
                parent.tab,
                DEFINITIONS
                    .iter()
                    .find(|def| def.tab == parent.tab && def.key == parent.key)
                    .map_or("__page__", |def| def.parent),
            );
        }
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
