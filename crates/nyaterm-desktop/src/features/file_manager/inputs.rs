use super::pane::PaneId;
use super::workspace::FileManagerWorkspace;
use gpui::{App, AppContext as _, Context, Entity, Window};
use nyaterm_ui::{NyaInputEvent, NyaInputState};

pub(super) struct FileManagerPaneInputs {
    pub path: Entity<NyaInputState>,
    pub search: Entity<NyaInputState>,
}

impl FileManagerPaneInputs {
    pub(super) fn new(cx: &mut Context<FileManagerWorkspace>) -> Self {
        Self {
            path: cx.new(|cx| {
                NyaInputState::new(cx, "")
                    .submit_on_enter(true)
                    .track_position()
            }),
            search: cx.new(|cx| {
                NyaInputState::new(cx, "")
                    .placeholder(nyaterm_i18n::t!("fileExplorer.searchPlaceholder"))
            }),
        }
    }
}

impl FileManagerWorkspace {
    pub(super) fn install_input_subscriptions(&mut self, cx: &mut Context<Self>) {
        for pane in [PaneId::Left, PaneId::Right] {
            let path = self.inputs(pane).path.clone();
            self.input_subscriptions.push(cx.subscribe(
                &path,
                move |this, _, event, cx| match event {
                    NyaInputEvent::Changed(_) => {
                        if this.pane(pane).path_editing {
                            this.pane_mut(pane).completion.changed();
                            this.refresh_path_completion(pane, cx);
                        }
                    }
                    NyaInputEvent::Submitted(_) => this.submit_path_edit(pane, cx),
                    NyaInputEvent::Blurred(_) => {
                        this.pane_mut(pane).completion.hide();
                        cx.notify();
                    }
                },
            ));
            self.input_subscriptions.push(cx.subscribe(
                &path,
                move |this, _, event: &nyaterm_ui::NyaInputPositionChanged, cx| {
                    if !this.pane(pane).path_editing {
                        return;
                    }
                    if !event.0 {
                        this.pane_mut(pane).completion.hide();
                        this.pane_mut(pane).completion.suppressed = false;
                        cx.notify();
                    } else if !this.pane(pane).completion.suppressed {
                        this.refresh_path_completion(pane, cx);
                    }
                },
            ));
            let search = self.inputs(pane).search.clone();
            self.input_subscriptions
                .push(cx.subscribe(&search, move |this, _, event, cx| {
                    if let NyaInputEvent::Changed(value) = event {
                        let state = this.pane_mut(pane);
                        if state.search != *value {
                            state.search = value.clone();
                            state.clear_selection();
                            cx.notify();
                        }
                    }
                }));
        }
    }

    pub(super) fn inputs(&self, pane: PaneId) -> &FileManagerPaneInputs {
        &self.pane_inputs[if pane == PaneId::Left { 0 } else { 1 }]
    }

    pub(super) fn focused_input_pane(&self, window: &Window, cx: &App) -> Option<PaneId> {
        [PaneId::Left, PaneId::Right].into_iter().find(|&pane| {
            let state = self.pane(pane);
            let inputs = self.inputs(pane);
            [
                (state.path_editing, &inputs.path),
                (state.search_expanded, &inputs.search),
            ]
            .into_iter()
            .any(|(visible, input)| {
                visible
                    && input
                        .read(cx)
                        .component_focus_handle(cx)
                        .contains_focused(window, cx)
            })
        })
    }

    pub(super) fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A tab activation can arrive after a pointer has focused an input.
        // Preserve that field and its selection instead of routing typing to the list.
        if let Some(pane) = self.focused_input_pane(window, cx) {
            self.active = pane;
            return;
        }
        let focus = if self.active_pane().path_editing {
            self.inputs(self.active)
                .path
                .read(cx)
                .component_focus_handle(cx)
        } else {
            self.active_pane().focus.clone()
        };
        window.focus(&focus, cx);
    }

    /// Keep an open path editor on the keyboard.
    ///
    /// A session surface or a tab activation can move focus to the workspace or
    /// the pane right after the press that opened the editor. The editor would
    /// stay visible while typing fell through to the list, which turns any
    /// printable character into a search. Focus parked anywhere else (dialogs,
    /// other views) is left alone.
    pub(super) fn hold_path_editor_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active_pane().path_editing {
            return;
        }
        let field = self
            .inputs(self.active)
            .path
            .read(cx)
            .component_focus_handle(cx);
        let workspace = self.focus.clone();
        let pane = self.active_pane().focus.clone();
        if !field.contains_focused(window, cx)
            && (workspace.contains_focused(window, cx) || pane.contains_focused(window, cx))
        {
            window.focus(&field, cx);
        }
    }

    pub(super) fn begin_path_edit(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A new edit takes precedence over deferred focus restoration after navigation.
        self.focus_pending = false;
        self.active = pane;
        let anchor = self.pane(pane).path.clone();
        self.pane_mut(pane).completion.begin(anchor);
        let path = self.pane(pane).path.display_path.clone();
        // A pane that has not listed its directory yet has no path to edit.
        // Start the editor on the login directory instead of a blank field,
        // which would look like the click did nothing.
        let path = if path.is_empty() {
            self.pane(pane).home_dir.clone()
        } else {
            path
        };
        self.pane_mut(pane).path_menu = None;
        self.pane_mut(pane).path_editing = true;
        if self.pane(pane).home_dir.is_empty() {
            self.pane_mut(pane).home_dir_pending = true;
            let id = self.id.clone();
            let app = self.app.clone();
            let endpoint = self.pane(pane).endpoint.clone();
            let generation = self.pane(pane).generation;
            cx.defer(move |cx| {
                let _ = app.update(cx, |app, cx| {
                    app.resolve_file_manager_path_home(id, pane, endpoint, generation, cx)
                });
            });
        }
        self.inputs(pane).path.update(cx, |state, cx| {
            state.set_content_silent(&path, cx);
            state.select_all_with_cursor_at_end(window, cx);
        });
        // Keep the editor focused even if the surrounding session surface or a
        // tab activation applies a focus request after this press: the editor
        // is what `restore_focus` restores while it stays open.
        self.focus_pending = true;
        cx.notify();
    }

    pub(super) fn focus_search(
        &mut self,
        pane: PaneId,
        initial: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active = pane;
        self.pane_mut(pane).typeahead.clear();
        self.pane_mut(pane).path_editing = false;
        self.pane_mut(pane).completion.reset();
        self.pane_mut(pane).path_menu = None;
        self.pane_mut(pane).search_expanded = true;
        if let Some(text) = initial {
            self.pane_mut(pane).search = text.clone();
            self.pane_mut(pane).clear_selection();
            self.inputs(pane)
                .search
                .update(cx, |input, cx| input.set_content_silent(&text, cx));
        }
        self.inputs(pane)
            .search
            .update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
        cx.notify();
    }

    pub(super) fn clear_or_close_search(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane(pane).search.is_empty() {
            self.pane_mut(pane).search_expanded = false;
            self.focus_pane(pane, window, cx);
        } else {
            self.pane_mut(pane).search.clear();
            self.pane_mut(pane).clear_selection();
            self.inputs(pane)
                .search
                .update(cx, |input, cx| input.set_content_silent("", cx));
            self.focus_search(pane, None, window, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_pane(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        self.active = pane;
        // Moving focus into the pane leaves the path editor behind. Keeping it
        // open would render a field that no longer receives what the user types.
        self.pane_mut(pane).path_editing = false;
        window.focus(&self.pane(pane).focus, cx);
        cx.notify();
    }
}
