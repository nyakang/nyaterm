//! Local history search. The panel keeps only row indices and a weak view of
//! the session's entries, so hiding it never pins a deleted command.
use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use gpui::{Context, Render, SharedString, UniformListScrollHandle, Window};
use nyaterm_commands_gpui::history::{HistoryHandler, HistoryView, history_panel};
use nyaterm_core::completion::session_history::{CommandHistoryFilter, SessionHistoryEntry};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSearchInput, ThemePalette, sizing::UiMetrics};
use std::{rc::Rc, sync::Weak};

const SEARCH: &str = "command-history.search";

pub(in crate::features) struct HistorySnapshot {
    pub session: SharedString,
    pub entries: Weak<Vec<SessionHistoryEntry>>,
    pub filter: CommandHistoryFilter,
    pub palette: ThemePalette,
    pub metrics: UiMetrics,
    pub language: SharedString,
}

pub(in crate::features) struct CommandHistoryPanel {
    controls: LocalForm,
    snapshot: HistorySnapshot,
    query: String,
    matches: Rc<[usize]>,
    scroll: UniformListScrollHandle,
    handler: HistoryHandler,
}

impl CommandHistoryPanel {
    pub(in crate::features) fn new(
        snapshot: HistorySnapshot,
        handler: HistoryHandler,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = LocalForm::default();
        controls.input(
            SEARCH.into(),
            "",
            TextInputSetup::placeholder(t!("ai.historySearchPlaceholder")),
            |panel: &mut Self, query, cx| {
                panel.search(query, cx);
            },
            cx,
        );
        let mut panel = Self {
            controls,
            snapshot,
            query: String::new(),
            matches: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            handler,
        };
        panel.refresh_matches();
        panel
    }

    fn refresh_matches(&mut self) {
        self.matches = self
            .snapshot
            .entries
            .upgrade()
            .map(|entries| {
                self.snapshot
                    .filter
                    .matching_indices(&entries, &self.query)
                    .into()
            })
            .unwrap_or_default();
    }

    fn search(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.query == value {
            return;
        }
        value.clone_into(&mut self.query);
        self.refresh_matches();
        cx.notify();
    }

    pub(in crate::features) fn sync(&mut self, snapshot: HistorySnapshot, cx: &mut Context<Self>) {
        let changed = self.snapshot.session != snapshot.session
            || self.snapshot.filter != snapshot.filter
            || !self.snapshot.entries.ptr_eq(&snapshot.entries);
        if self.snapshot.language != snapshot.language {
            self.controls
                .field(SEARCH)
                .unwrap()
                .update(cx, |input, cx| {
                    input.set_placeholder(t!("ai.historySearchPlaceholder"), cx)
                });
        } else if !changed
            && self.snapshot.palette == snapshot.palette
            && self.snapshot.metrics == snapshot.metrics
        {
            return;
        }
        self.snapshot = snapshot;
        if changed {
            self.refresh_matches();
        }
        cx.notify();
    }
}

impl Render for CommandHistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let input = self.controls.field(SEARCH).expect("mounted search");
        let search =
            NyaSearchInput::new("command-history-search", &input).metrics(self.snapshot.metrics);
        history_panel(
            HistoryView {
                palette: self.snapshot.palette,
                filter: self.snapshot.filter,
                searching: !self.query.trim().is_empty(),
                session: self.snapshot.session.clone(),
                entries: self.snapshot.entries.clone(),
                matches: self.matches.clone(),
                scroll: self.scroll.clone(),
                action: self.handler.clone(),
            },
            search,
            cx.listener(move |panel, _, _, cx| {
                input.update(cx, |input, cx| input.set_content_silent("", cx));
                panel.search("", cx);
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::SEARCH;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    use nyaterm_ui::{NyaInputEvent, nya_root};
    use std::rc::Rc;

    #[test]
    fn command_history_search_draft_survives_session_selection_changes() {
        let dir = TestConfigDir::new("nyaterm-command-history-search-draft-test");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "first");
        let panel = app.update(&mut cx, |app, cx| {
            app.sync_component_theme(cx);
            let metadata = app.session.metadata("first").unwrap().clone();
            app.session.register_session_metadata("second", metadata);
            app.session.select_active_session("first");
            for index in 0..128 {
                app.session
                    .record_command_history("first", &format!("entry {index}"));
            }
            app.session.record_command_history("second", "Docker ps");
            app.command_history_panel(cx)
        });
        let content = panel.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(content, window, cx));
        cx.run_until_parked_with_frame();
        let (field, matches) = panel.read_with(cx, |panel, _| {
            assert_eq!(panel.matches.len(), 128);
            (panel.controls.field(SEARCH).unwrap(), panel.matches.clone())
        });
        let observation =
            cx.update(|_, cx| cx.observe(&app, |_, _| panic!("history search notified workspace")));
        app.update(cx, |app, cx| {
            assert_eq!(app.command_history_panel(cx), panel)
        });
        panel.read_with(cx, |panel, _| assert!(Rc::ptr_eq(&matches, &panel.matches)));
        field.update(cx, |field, cx| {
            field.set_content_silent("docker", cx);
            cx.emit(NyaInputEvent::Changed("docker".into()));
        });
        cx.run_until_parked_with_frame();
        panel.read_with(cx, |panel, _| assert!(panel.matches.is_empty()));
        drop(observation);
        app.update(cx, |app, cx| {
            app.session.select_active_session("second");
            assert_eq!(app.command_history_panel(cx), panel);
        });
        cx.run_until_parked_with_frame();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.query, "docker");
            assert_eq!(panel.controls.field(SEARCH).unwrap(), field);
            assert_eq!(&*panel.matches, &[0]);
        });
        let previous = panel.read_with(cx, |panel, _| panel.snapshot.entries.clone());
        app.update(cx, |app, _| {
            app.session.remove_command_from_all_history("Docker ps")
        });
        assert!(previous.upgrade().is_none());
        app.update(cx, |app, cx| {
            assert_eq!(app.command_history_panel(cx), panel)
        });
        panel.read_with(cx, |panel, _| assert!(panel.matches.is_empty()));
    }
}
