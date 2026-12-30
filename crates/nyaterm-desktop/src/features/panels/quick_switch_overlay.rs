use std::sync::Arc;

use nyaterm_i18n::t;

use gpui::{
    AppContext as _, Context, Entity, FontWeight, IntoElement, Render, SharedString,
    StatefulInteractiveElement as _, Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{
    NyaCommand, NyaCommandItem, command_row_highlight_index, command_row_selection_wash,
};

use crate::features::NyaTermApp;
use crate::features::shell::quick_switch_runtime::quick_switch_search::QuickSwitchSearchIndex;
use crate::models::QuickSwitchItem;
use crate::widgets::status_pill;

#[derive(Clone, Copy)]
enum QuickSwitchBadge {
    None,
    Active,
    Saved,
}

struct QuickSwitchView {
    app: gpui::WeakEntity<NyaTermApp>,
    command: Entity<nyaterm_ui::NyaCommandState>,
    _observations: Vec<gpui::Subscription>,
    dirty: bool,
    connection_revision: Option<u64>,
    connections: Vec<QuickSwitchItem>,
    search_index: QuickSwitchSearchIndex,
    plugins: Vec<nyaterm_plugin_host::manager::Contribution>,
    session_key: Vec<String>,
    query: Option<String>,
    matches: Arc<[QuickSwitchItem]>,
    #[cfg(test)]
    searches: usize,
    #[cfg(test)]
    catalog_builds: usize,
}

impl NyaTermApp {
    pub(in crate::features) fn new_quick_switch_view(
        &self,
        command: Entity<nyaterm_ui::NyaCommandState>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyView {
        let app = cx.entity();
        let plugins = self.plugins.panel.clone();
        cx.new(|cx| QuickSwitchView {
            app: app.downgrade(),
            command,
            _observations: vec![
                cx.observe(&app, |this: &mut QuickSwitchView, _, cx| {
                    this.dirty = true;
                    cx.notify();
                }),
                cx.observe(&plugins, |this: &mut QuickSwitchView, _, cx| {
                    this.dirty = true;
                    cx.notify();
                }),
            ],
            dirty: true,
            connection_revision: None,
            connections: Vec::new(),
            search_index: QuickSwitchSearchIndex::default(),
            plugins: Vec::new(),
            session_key: Vec::new(),
            query: None,
            matches: Arc::from([]),
            #[cfg(test)]
            searches: 0,
            #[cfg(test)]
            catalog_builds: 0,
        })
        .into()
    }

    pub(in crate::features) fn quick_switch_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.quick_switch_state(cx)
            .view()
            .expect("open quick switch owns its view")
    }
}

impl Render for QuickSwitchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let palette = app.read(cx).theme_palette();
        let (viewport_w, viewport_h) = app.read(cx).shell.viewport_size();
        let (on_primary, primary_hover) =
            palette.button_colors(palette.primary, palette.primary_hover);
        let saved_badge_bg = app.read(cx).shell_surface_color(palette.hover);
        let background = app.read(cx).shell_surface_color(palette.bg);
        if self.dirty {
            let app = app.read(cx);
            let revision = app.connection_state.catalog_revisions().0;
            let connections_changed = self.connection_revision != Some(revision);
            if connections_changed {
                self.connections = app.quick_switch_connection_items();
                self.connection_revision = Some(revision);
                #[cfg(test)]
                {
                    self.catalog_builds += 1;
                }
            }
            let mut sessions = app.quick_switch_session_items();
            let session_key = sessions
                .iter()
                .flat_map(|item| {
                    let state = match item {
                        QuickSwitchItem::Session {
                            active, endpoint, ..
                        } => format!("{active}:{endpoint:?}"),
                        QuickSwitchItem::Pending { active, failed, .. } => {
                            format!("{active}:{failed}")
                        }
                        _ => String::new(),
                    };
                    [
                        item.id(),
                        item.title().to_string(),
                        item.subtitle().to_string(),
                        item.search_text(),
                        state,
                    ]
                })
                .collect::<Vec<_>>();
            let plugins = app.plugins.panel.read(cx).catalog(cx).contributions;
            if connections_changed || session_key != self.session_key || plugins != self.plugins {
                self.session_key = session_key;
                sessions.extend(self.connections.iter().cloned());
                self.search_index = QuickSwitchSearchIndex::new(sessions);
                self.plugins = plugins;
                self.query = None;
            }
            self.dirty = false;
        }
        let command_state = self.command.clone();
        let query = command_state.read(cx).query(cx).trim().to_lowercase();
        if self.query.as_deref() != Some(&query) {
            let mut items = self.search_index.search(&query);
            for contribution in &self.plugins {
                if query.is_empty()
                    || format!(
                        "{} {}",
                        contribution.action.name, contribution.action.description
                    )
                    .to_lowercase()
                    .contains(&query)
                {
                    items.push(QuickSwitchItem::Extension {
                        contribution: contribution.clone(),
                        title: contribution.action.name.clone(),
                        subtitle: contribution.plugin_id.clone(),
                    });
                }
            }
            self.matches = items.into();
            self.query = Some(query);
            #[cfg(test)]
            {
                self.searches += 1;
            }
        }
        let catalog_empty = self.search_index.is_empty() && self.plugins.is_empty();
        let items = self.matches.clone();
        // Enter opens this row. The command list's own highlight is the theme
        // accent, which is only a hover step away from the dialog surface.
        let highlight =
            command_row_highlight_index(command_state.read(cx).selected_index(cx), items.len());
        let command_items = items
            .iter()
            .enumerate()
            .map(|(row, item)| {
                let selected = highlight == Some(row);
                let title = item.title().to_string();
                let subtitle = item.subtitle().to_string();
                let search_text = item.search_text();
                let badge = match item {
                    QuickSwitchItem::Session { active: true, .. }
                    | QuickSwitchItem::Pending { active: true, .. } => QuickSwitchBadge::Active,
                    QuickSwitchItem::Connection { .. } => QuickSwitchBadge::Saved,
                    QuickSwitchItem::Session { .. }
                    | QuickSwitchItem::Pending { .. }
                    | QuickSwitchItem::Extension { .. } => QuickSwitchBadge::None,
                };
                let row_title = title.clone();
                NyaCommandItem::new()
                    .label(title)
                    .keywords([search_text])
                    .child(move |window, _| {
                        let badge = match badge {
                            QuickSwitchBadge::None => div().into_any_element(),
                            QuickSwitchBadge::Active => status_pill(
                                t!("sessionQuickSwitcher.active"),
                                rgb(palette.primary),
                                rgba((palette.primary << 8) | 0x1a),
                            )
                            .into_any_element(),
                            QuickSwitchBadge::Saved => status_pill(
                                t!("sessionQuickSwitcher.saved"),
                                rgb(palette.text_muted),
                                saved_badge_bg,
                            )
                            .into_any_element(),
                        };
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .when(selected, |this| {
                                this.child(command_row_selection_wash(palette.primary, window))
                            })
                            .child(
                                div()
                                    .min_h(px(36.))
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight(500.))
                                                    .text_color(rgb(palette.text))
                                                    .overflow_hidden()
                                                    .child(truncate_preview(&row_title, 54)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(palette.text_muted))
                                                    .overflow_hidden()
                                                    .child(truncate_preview(&subtitle, 78)),
                                            ),
                                    )
                                    .child(badge),
                            )
                    })
            })
            .collect::<Vec<_>>();
        let list_max_height = (viewport_h * 0.55).clamp(160., 384.);

        let query_owner = cx.weak_entity();
        let select_owner = cx.weak_entity();
        let confirm_owner = self.app.clone();
        let confirm_items = Arc::clone(&items);
        let cancel_owner = self.app.clone();
        let footer_owner = self.app.clone();
        let empty_message = if catalog_empty {
            t!("sessionQuickSwitcher.noSessions")
        } else {
            t!("sessionQuickSwitcher.noMatches")
        };

        let command = NyaCommand::new(&command_state)
            .items(command_items)
            .filterable(false)
            .bordered(false)
            .placeholder(t!("sessionQuickSwitcher.searchPlaceholder"))
            .max_h(px(list_max_height))
            .empty(move |_, _| {
                div()
                    .h(px(120.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(empty_message.clone())
            })
            .on_query(move |_, _, cx| {
                let _ = query_owner.update(cx, |_, cx| {
                    cx.notify();
                });
            })
            .on_select(move |_, _, cx| {
                // The wash is captured when this overlay renders. Arrow keys and
                // hover move the command selection without otherwise notifying
                // the shell, so rebuild once that selection has changed.
                let _ = select_owner.update(cx, |_, cx| {
                    cx.notify();
                });
            })
            .on_confirm(move |index, window, cx| {
                if index.section != 0 {
                    return;
                }
                let Some(item) = confirm_items.get(index.row).cloned() else {
                    return;
                };
                let _ = confirm_owner.update(cx, |this, cx| {
                    this.select_quick_switch_item(item, window, cx);
                });
            })
            .on_cancel(move |window, cx| {
                let _ = cancel_owner.update(cx, |this, cx| {
                    this.dismiss_quick_switch(window, cx);
                });
            })
            .consume_cancel(true)
            .footer(move |_, _| {
                let footer_owner = footer_owner.clone();
                div()
                    .min_h(px(40.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .bg(rgba(0x00000000))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(format!(
                                "Enter {} / Esc {}",
                                t!("sessionQuickSwitcher.open"),
                                t!("sessionQuickSwitcher.close")
                            )),
                    )
                    .child(
                        div()
                            .id("quick-switch-new-ssh")
                            .min_h(px(28.))
                            .flex_none()
                            .px_3()
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .bg(rgb(palette.primary))
                            .text_color(rgb(on_primary))
                            .text_xs()
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(primary_hover)))
                            .child(t!("sessionQuickSwitcher.newSsh"))
                            .on_click(move |_, window, cx| {
                                let _ = footer_owner.update(cx, |this, cx| {
                                    this.close_quick_switch(cx);
                                    this.open_connection_editor(None, None, true, window, cx);
                                });
                            }),
                    )
            });

        div()
            .id(SharedString::from("quick-switch-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(viewport_h * 0.18))
            .on_click(cx.listener(|this, _, window, cx| {
                let _ = this
                    .app
                    .update(cx, |app, cx| app.dismiss_quick_switch(window, cx));
            }))
            .child(
                div()
                    .id(SharedString::from("quick-switch-dialog"))
                    .w(px((viewport_w - 32.).clamp(1., 640.)))
                    .max_w_full()
                    .mx_4()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(background)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(command),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::QuickSwitchView;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::QuickSwitchItem;
    use gpui::{
        AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window, div,
        prelude::*, px,
    };
    use nyaterm_ui::{NyaCommandIndex, NyaCommandState};

    struct Host(Entity<QuickSwitchView>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(800.)).h(px(600.)).child(self.0.clone())
        }
    }

    #[test]
    fn quick_switch_selection_reuses_search_results_for_ten_thousand_candidates() {
        let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-quick-switch-cache");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let (host, ref mut vcx) = cx.add_window_view(|window, cx| {
            let command = cx.new(|cx| NyaCommandState::new(window, cx));
            let view = app.update(cx, |app, cx| app.new_quick_switch_view(command, cx));
            Host(view.downcast::<QuickSwitchView>().ok().unwrap())
        });
        let view = host.read_with(vcx, |host, _| host.0.clone());
        vcx.run_until_parked();
        view.update(vcx, |view, cx| {
            view.search_index = super::QuickSwitchSearchIndex::new(
                (0..10_000)
                    .map(|index| QuickSwitchItem::Session {
                        id: index.to_string(),
                        title: format!("node-{index}"),
                        subtitle: "SSH".into(),
                        active: false,
                        endpoint: None,
                    })
                    .collect(),
            );
            view.dirty = false;
            view.query = None;
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let before = view.read_with(vcx, |view, _| {
            (view.searches, view.catalog_builds, view.matches.clone())
        });
        for index in 0..20 {
            vcx.update(|window, cx| {
                let command = view.read(cx).command.clone();
                command.update(cx, |command, cx| {
                    command.set_selected_index(
                        Some(NyaCommandIndex {
                            section: 0,
                            row: index,
                        }),
                        window,
                        cx,
                    )
                });
                view.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear(cx);
            });
        }
        view.read_with(vcx, |view, _| {
            assert_eq!((view.searches, view.catalog_builds), (before.0, before.1));
            assert!(std::sync::Arc::ptr_eq(&view.matches, &before.2));
            assert_eq!(view.matches.len(), 50);
        });
        app.update(vcx, |app, cx| {
            app.session
                .set_custom_name("local".into(), "renamed-host".into());
            cx.notify();
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        view.read_with(vcx, |view, _| {
            assert!(
                view.matches
                    .iter()
                    .any(|item| item.title() == "renamed-host")
            );
            assert_eq!(view.searches, before.0 + 1);
            assert_eq!(view.catalog_builds, before.1);
        });
        vcx.update(|window, cx| {
            let command = view.read(cx).command.clone();
            command.update(cx, |command, cx| {
                command.set_query("no-such-host", window, cx)
            });
            view.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        view.read_with(vcx, |view, _| {
            assert!(view.matches.is_empty());
            assert_eq!(view.searches, before.0 + 2);
        });
    }
}
