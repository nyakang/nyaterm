use crate::features::NyaTermApp;
use crate::features::shell::quick_switch_runtime::quick_switch_search::QuickSwitchSearchIndex;
use crate::models::QuickSwitchItem;
use gpui::{AppContext as _, Context, Entity, IntoElement, Render, Window, div};
use std::sync::Arc;

use nyaterm_workspace_gpui::quick_switch::{
    Overlay, QuickSwitchAction, QuickSwitchBadge, QuickSwitchRow,
};
struct QuickSwitchView {
    app: gpui::WeakEntity<NyaTermApp>,
    command: Entity<nyaterm_ui::NyaCommandState>,
    _observations: Vec<gpui::Subscription>,
    dirty: bool,
    connection_revision: Option<u64>,
    connections: Vec<QuickSwitchItem>,
    search_index: QuickSwitchSearchIndex,
    plugins: Arc<nyaterm_plugin_host::manager::CatalogSnapshot>,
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
            plugins: Arc::default(),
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
            let plugins = app.plugins.panel.read(cx).catalog(cx);
            if !Arc::ptr_eq(&plugins, &self.plugins) {
                if plugins.contributions != self.plugins.contributions {
                    self.query = None;
                }
                self.plugins = plugins;
            }
            if connections_changed || session_key != self.session_key {
                self.session_key = session_key;
                sessions.extend(self.connections.iter().cloned());
                self.search_index = QuickSwitchSearchIndex::new(sessions);
                self.query = None;
            }
            self.dirty = false;
        }
        let command_state = self.command.clone();
        let query = command_state.read(cx).query(cx).trim().to_lowercase();
        if self.query.as_deref() != Some(&query) {
            let mut items = self.search_index.search(&query);
            for contribution in &self.plugins.contributions {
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
        let catalog_empty = self.search_index.is_empty() && self.plugins.contributions.is_empty();
        let items = self.matches.clone();
        let rows = items.iter().map(|item| {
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
            QuickSwitchRow {
                title,
                subtitle,
                badge,
                search_text,
            }
        });
        let owner = cx.weak_entity();
        let confirm_items = items.clone();
        let app = self.app.clone();
        Overlay {
            palette,
            viewport: (viewport_w, viewport_h),
            background,
            saved_badge_bg,
            catalog_empty,
        }
        .render(command_state, rows, cx, move |action, window, cx| {
            if matches!(action, QuickSwitchAction::Refresh) {
                let _ = owner.update(cx, |_, cx| cx.notify());
                return;
            }
            let _ = app.update(cx, |this, cx| match action {
                QuickSwitchAction::Confirm(index) => {
                    if let Some(item) = confirm_items.get(index).cloned() {
                        this.select_quick_switch_item(item, window, cx);
                    }
                }
                QuickSwitchAction::Cancel => this.dismiss_quick_switch(window, cx),
                QuickSwitchAction::NewSsh => {
                    this.close_quick_switch(cx);
                    this.open_connection_editor(None, None, true, window, cx);
                }
                QuickSwitchAction::Refresh => {}
            });
        })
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
