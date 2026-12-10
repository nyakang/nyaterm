//! One retained editor per note; moving its host never reloads its document.
use gpui::{App, AppContext as _, Context, Entity, IntoElement, Window, div, prelude::*};
use nyaterm_core::{NoteDocument, NoteNodeKind};
use nyaterm_store::{StoreDomain, store_request};
use nyaterm_ui::{NyaButton, NyaDialogWindowExt, NyaWindowHandle, nya_root};
use rust_i18n::t;
use std::cell::Cell;
use std::rc::Rc;

use super::editor::{NoteCloseBlock, NoteEditor};
use crate::features::NyaTermApp;
use crate::features::view_widgets::{ChildWindowSpec, child_window_options};
use crate::models::{NavItem, WorkspaceTabId};

impl super::state::NotesFeatureState {
    pub(in crate::features) fn workspace_keys(&self) -> Vec<String> {
        self.editor_views
            .keys()
            .filter(|id| !self.editor_windows.contains_key(*id))
            .map(|id| WorkspaceTabId::Note(id.clone()).layout_key())
            .collect()
    }
}

impl NyaTermApp {
    pub(in crate::features) fn close_note_hosts_for_shutdown(&mut self, cx: &mut Context<Self>) {
        self.notes.shutting_down = true;
        for view in self.notes.editor_views.values() {
            view.update(cx, |editor, _| editor.shutdown());
        }
        self.notes.editor_views.clear();
        let handles: Vec<_> = self
            .notes
            .editor_windows
            .drain()
            .map(|(_, handle)| handle)
            .collect();
        cx.defer(move |cx| {
            for handle in handles {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        });
    }

    pub(in crate::features) fn open_note_editor(&mut self, id: String, cx: &mut Context<Self>) {
        self.open_note_host(id, false, cx);
    }

    pub(in crate::features) fn open_note_editor_as_window(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) {
        self.open_note_host(id, true, cx);
    }

    fn open_note_host(&mut self, id: String, detached: bool, cx: &mut Context<Self>) {
        if self.notes.shutting_down {
            return;
        }
        let app = cx.entity();
        if let Some(editor) = self.notes.editor_views.get(&id).cloned() {
            cx.defer(move |cx| mount_editor(app, editor, detached, cx));
            return;
        }
        if !self.notes.begin_editor_window(&id) {
            return;
        }
        let request_id = id.clone();
        self.submit_store_request(
            0,
            store_request(StoreDomain::Notes, move |store| store.get_note(&request_id)),
            move |app, event, cx| match event.outcome {
                Ok(Some(note)) => {
                    let app = cx.entity();
                    cx.defer(move |cx| create_editor(app, note, detached, cx));
                }
                outcome => {
                    app.notes.finish_editor_window(id, None);
                    if let Err(error) = outcome {
                        app.shell.set_status(error.to_string());
                    }
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(in crate::features) fn activate_note_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = WorkspaceTabId::Note(id.to_string()).layout_key();
        self.session.clear_active_start_selection();
        self.shell.workspace.focused_group = self.shell.sync_terminal_windows_active_tab(&key);
        self.shell.set_pane_focus_mode(false);
        self.shell.navigation.selected_nav = NavItem::Workspace;
        self.shell.request_session_tab_scroll_into_view();
        self.close_action_link_menu(cx);
        if let Some(editor) = self.notes.editor_views.get(id) {
            editor.update(cx, |editor, cx| {
                editor.focus_requested = true;
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(in crate::features) fn execute_note_edit_command(
        &self,
        id: &str,
        command: &crate::features::layout::title_bar::definition::TitleMenuCommand,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.notes.editor_views.get(id) {
            view.update(cx, |view, cx| {
                view.execute_edit_command(command, window, cx)
            });
        }
    }

    pub(in crate::features) fn focus_note_editor(
        &self,
        id: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.notes.editor_views.get(id) {
            view.update(cx, |view, cx| view.focus(window, cx));
        }
    }

    pub(in crate::features) fn note_tab_content(&self, id: &str) -> gpui::AnyElement {
        self.notes
            .editor_views
            .get(id)
            .map(|view| view.clone().into_any_element())
            .unwrap_or_else(|| div().into_any_element())
    }

    pub(in crate::features) fn note_tab_title(&self, id: &str, cx: &App) -> (String, bool) {
        self.notes
            .editor_views
            .get(id)
            .map(|view| {
                let editor = view.read(cx);
                (editor.note.title.clone(), editor.dirty)
            })
            .unwrap_or_else(|| (t!("panel.notes").to_string(), false))
    }

    pub(in crate::features) fn remove_note_editor(&mut self, id: &str, cx: &mut Context<Self>) {
        let handle = self.notes.take_editor_window(id);
        self.remove_note_layout(id, cx);
        if let Some(handle) = handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        cx.notify();
    }

    fn remove_note_layout(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = WorkspaceTabId::Note(id.to_string()).layout_key();
        let active = self.active_workspace_tab();
        if let Some(mut tree) = self.shell.terminal_window_tree() {
            self.shell
                .restore_terminal_window_tree(tree.remove_tab(&key));
        }
        if active.as_deref() == Some(&key) {
            if let Some(next) = self.workspace_tab_ids().first().cloned() {
                self.activate_workspace_tab(&next, cx);
            } else {
                self.shell.workspace.focused_group = None;
            }
        }
    }

    pub(super) fn rekey_note_editor(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        self.notes.rekey_editor_window(old, new.to_string());
        self.rekey_note_close_target(old, new);
        let old_key = WorkspaceTabId::Note(old.to_string()).layout_key();
        let new_key = WorkspaceTabId::Note(new.to_string()).layout_key();
        if let Some(mut tree) = self.shell.terminal_window_tree()
            && let Some(group) = tree.leaf_for_tab(&old_key).map(str::to_string)
        {
            tree.ensure_tab(&new_key, Some(&group));
            tree.place_tab_before(&new_key, &old_key);
            self.shell
                .restore_terminal_window_tree(tree.remove_tab(&old_key));
            self.activate_note_tab(new, cx);
        }
    }
}

fn create_editor(app: Entity<NyaTermApp>, note: NoteDocument, detached: bool, cx: &mut App) {
    if app.read(cx).notes.shutting_down {
        return;
    }
    let id = note.id.clone();
    let parent = app.read(cx).shell.main_window();
    let Some(parent) = parent else {
        app.update(cx, |app, _| app.notes.finish_editor_window(id, None));
        return;
    };
    let result = cx.update_window(parent.into(), |_, window, cx| {
        let spec = ChildWindowSpec::document(note.title.clone(), 1040., 760.).min_size(720., 480.);
        cx.new(|cx| NoteEditor::new(app.clone(), note, spec.chrome(), window, cx))
    });
    match result {
        Ok(editor) => {
            app.update(cx, |app, cx| {
                app.notes.register_editor_view(id.clone(), editor.clone());
                app.notes.finish_editor_window(id.clone(), None);
                cx.notify();
            });
            mount_editor(app, editor, detached, cx);
        }
        Err(error) => app.update(cx, |app, cx| {
            app.notes.finish_editor_window(id, None);
            app.shell.set_status(error.to_string());
            cx.notify();
        }),
    }
}

pub(super) fn mount_editor(
    app: Entity<NyaTermApp>,
    editor: Entity<NoteEditor>,
    detached: bool,
    cx: &mut App,
) {
    if app.read(cx).notes.shutting_down {
        return;
    }
    let id = editor.read(cx).note.id.clone();
    let old_handle = app.read(cx).notes.editor_window(&id);
    if detached {
        if let Some(handle) = old_handle {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        let spec = ChildWindowSpec::document(editor.read(cx).note.title.clone(), 1040., 760.)
            .min_size(720., 480.);
        let parent = app.read(cx).shell.main_window();
        let options = child_window_options(&spec, parent, cx);
        let view = editor.clone();
        let weak = editor.downgrade();
        let close_app = app.downgrade();
        let result: anyhow::Result<NyaWindowHandle> =
            cx.open_window_sync(options, move |window, cx| {
                if let Some(parent) = parent {
                    nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
                }
                window.on_window_should_close(cx, move |_, cx| {
                    let Some(view) = weak.upgrade() else {
                        return true;
                    };
                    // A host migration is not a document close.
                    if view.read(cx).in_workspace {
                        return true;
                    }
                    let id = view.read(cx).note.id.clone();
                    if !view.update(cx, |view, cx| view.request_close(cx)) {
                        return false;
                    }
                    let _ = close_app.update(cx, |app, cx| {
                        app.notes.remove_editor_window(&id);
                        cx.notify();
                    });
                    true
                });
                cx.new(|cx| nya_root(view, window, cx))
            });
        match result {
            Ok(handle) => {
                editor.update(cx, |view, cx| {
                    view.in_workspace = false;
                    view.focus_requested = true;
                    cx.notify();
                });
                app.update(cx, |app, cx| {
                    app.notes.finish_editor_window(id.clone(), Some(handle));
                    app.remove_note_layout(&id, cx);
                    cx.notify();
                });
            }
            Err(error) => {
                app.update(cx, |app, _| app.shell.set_status(error.to_string()));
                mount_editor(app, editor, false, cx);
            }
        }
    } else {
        editor.update(cx, |view, cx| {
            view.in_workspace = true;
            view.focus_requested = true;
            cx.notify();
        });
        app.update(cx, |app, cx| {
            app.notes.editor_windows.remove(&id);
            app.ensure_terminal_windows_root();
            let key = WorkspaceTabId::Note(id.clone()).layout_key();
            if let Some(mut tree) = app.shell.terminal_window_tree() {
                let group = app
                    .shell
                    .workspace
                    .focused_group
                    .clone()
                    .or_else(|| tree.first_leaf_id());
                tree.ensure_tab(&key, group.as_deref());
                app.shell.restore_terminal_window_tree(Some(tree));
            }
            app.activate_note_tab(&id, cx);
        });
        if let Some(handle) = old_handle {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}

impl super::state::NotesFeatureState {
    pub(in crate::features) fn has_unapproved_changes(&self, cx: &App) -> bool {
        self.editor_views
            .values()
            .any(|editor| editor.read(cx).needs_close_approval())
    }
    pub(in crate::features) fn needs_close_approval(&self, id: &str, cx: &App) -> bool {
        self.editor_views
            .get(id)
            .is_some_and(|editor| editor.read(cx).needs_close_approval())
    }
    pub(in crate::features) fn is_close_pending(&self, id: &str, cx: &App) -> bool {
        self.editor_views
            .get(id)
            .is_some_and(|editor| editor.read(cx).is_close_pending())
    }
    pub(in crate::features) fn all_editor_keys(&self) -> Vec<String> {
        self.editor_views
            .keys()
            .map(|id| WorkspaceTabId::Note(id.clone()).layout_key())
            .collect()
    }
    pub(in crate::features) fn reset_close_approvals(&self, cx: &mut Context<NyaTermApp>) {
        let views = self.editor_views.values().cloned().collect::<Vec<_>>();
        cx.defer(move |cx| {
            for view in views {
                view.update(cx, |editor, _| editor.reset_close_approval());
            }
        });
    }
}
impl NyaTermApp {
    pub(in crate::features) fn prepare_note_batch_close(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.notes.editor_views.get(id).cloned() {
            if let Some(handle) = self.notes.editor_window(id) {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                });
            } else {
                self.activate_note_tab(id, cx);
            }
            cx.defer(move |cx| {
                editor.update(cx, |editor, cx| editor.prepare_batch_close(cx));
            });
        }
    }

    /// Deletion success reconciliation: clean editors lose nothing by closing;
    /// editors with unsaved work stay readable and stop writing to a missing id.
    pub(in crate::features) fn reconcile_note_editors_after_delete(
        &mut self,
        ids: &[String],
        cx: &mut Context<Self>,
    ) {
        let mut removed = false;
        for id in ids {
            let Some(editor) = self.notes.editor_views.get(id).cloned() else {
                continue;
            };
            if editor.read(cx).has_unsaved_local_edits() {
                editor.update(cx, |editor, cx| editor.mark_document_deleted(cx));
            } else {
                self.remove_note_editor(id, cx);
                removed = true;
            }
        }
        if removed && self.shell.workspace.editor_close.is_some() {
            if let Some(close) = self.shell.workspace.editor_close.as_mut() {
                close.prompt_open = false;
            }
            let app = cx.entity();
            cx.defer(move |cx| {
                let _ = app.update(cx, |app, cx| app.continue_workspace_tabs_close(cx));
            });
        }
        cx.notify();
    }

    pub(in crate::features) fn note_copy_parent(
        &self,
        parent_id: Option<String>,
    ) -> Option<String> {
        parent_id.filter(|id| matches!(self.notes.node(id), Some((NoteNodeKind::Folder, _, _))))
    }

    pub(in crate::features) fn request_note_close_prompt(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.notes.editor_views.get(&id).cloned() else {
            // The editor disappeared before the deferred prompt ran. Release
            // any transaction that was waiting for it.
            if let Some(close) = self.shell.workspace.editor_close.as_mut() {
                close.prompt_open = false;
            }
            self.continue_workspace_tabs_close(cx);
            return;
        };
        let Some(parent) = self.shell.main_window() else {
            // Without a window there is nowhere to ask. Cancel rather than
            // leaving the close transaction occupied forever.
            editor.update(cx, |editor, cx| editor.cancel_close(cx));
            return;
        };
        let app = cx.entity();
        cx.defer(move |cx| {
            let _ = cx.update_window(parent.into(), |_, window, cx| {
                app.update(cx, |app, cx| app.open_note_close_prompt(id, window, cx))
            });
        });
    }

    fn open_note_close_prompt(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.notes.editor_views.get(&id).cloned() else {
            if let Some(close) = self.shell.workspace.editor_close.as_mut() {
                close.prompt_open = false;
            }
            self.continue_workspace_tabs_close(cx);
            return;
        };
        let Some(block) = editor.read(cx).close_block() else {
            editor.update(cx, |editor, cx| {
                editor.release_close_prompt();
                editor.handle_close_blocked(cx);
            });
            return;
        };
        let handled = Rc::new(Cell::new(false));
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let cancel_editor = editor.clone();
            let cancel_handled = handled.clone();
            let discard_editor = editor.clone();
            let discard_handled = handled.clone();
            let primary_editor = editor.clone();
            let primary_handled = handled.clone();
            let secondary_editor = editor.clone();
            let secondary_handled = handled.clone();
            let close_editor = editor.clone();
            let close_handled = handled.clone();

            let actions = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    NyaButton::new("note-close-cancel", t!("common.cancel").to_string()).on_click(
                        move |_, window, cx| {
                            cancel_handled.set(true);
                            window.close_nya_dialog(cx);
                            let _ = cancel_editor.update(cx, |editor, cx| {
                                editor.release_close_prompt();
                                editor.cancel_close(cx);
                            });
                        },
                    ),
                )
                .child(
                    NyaButton::new(
                        "note-close-discard",
                        t!("notes.discardAndClose").to_string(),
                    )
                    .on_click(move |_, window, cx| {
                        discard_handled.set(true);
                        window.close_nya_dialog(cx);
                        let _ = discard_editor.update(cx, |editor, cx| {
                            editor.release_close_prompt();
                            editor.discard_and_close(window, cx);
                        });
                    }),
                );

            let actions = match block {
                NoteCloseBlock::Deleted => actions.child(
                    NyaButton::new("note-close-save-copy", t!("notes.saveCopy").to_string())
                        .on_click(move |_, window, cx| {
                            primary_handled.set(true);
                            window.close_nya_dialog(cx);
                            let _ = primary_editor.update(cx, |editor, cx| {
                                editor.release_close_prompt();
                                editor.save_copy(cx);
                            });
                        }),
                ),
                NoteCloseBlock::Conflict => actions
                    .child(
                        NyaButton::new("note-close-overwrite", t!("notes.overwrite").to_string())
                            .on_click(move |_, window, cx| {
                                primary_handled.set(true);
                                window.close_nya_dialog(cx);
                                let _ = primary_editor.update(cx, |editor, cx| {
                                    editor.release_close_prompt();
                                    editor.save_now(true, cx);
                                });
                            }),
                    )
                    .child(
                        NyaButton::new("note-close-save-copy", t!("notes.saveCopy").to_string())
                            .on_click(move |_, window, cx| {
                                secondary_handled.set(true);
                                window.close_nya_dialog(cx);
                                let _ = secondary_editor.update(cx, |editor, cx| {
                                    editor.release_close_prompt();
                                    editor.save_copy(cx);
                                });
                            }),
                    ),
                NoteCloseBlock::Failed => actions.child(
                    NyaButton::new("note-close-retry", t!("notes.retry").to_string()).on_click(
                        move |_, window, cx| {
                            primary_handled.set(true);
                            window.close_nya_dialog(cx);
                            let _ = primary_editor.update(cx, |editor, cx| {
                                editor.release_close_prompt();
                                editor.save_now(false, cx);
                            });
                        },
                    ),
                ),
            };

            let (title, description) = match block {
                NoteCloseBlock::Deleted => {
                    (t!("notes.deletedStatus"), t!("notes.deletedDescription"))
                }
                NoteCloseBlock::Conflict => (
                    t!("notes.revisionConflict"),
                    t!("notes.revisionConflictDescription"),
                ),
                NoteCloseBlock::Failed => {
                    (t!("notes.saveFailed"), t!("notes.closeBlockedDescription"))
                }
            };

            dialog
                .title(title.to_string())
                .width(440.)
                .content(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(description.to_string())
                        .child(actions),
                )
                .on_close(move |_, _, cx| {
                    if !close_handled.get() {
                        let _ = close_editor.update(cx, |editor, cx| {
                            editor.release_close_prompt();
                            editor.cancel_close(cx);
                        });
                    }
                })
        });
    }
}
