use crate::app_shell::DesktopControllerGlobal;
use nyaterm_core::models::notes::editor_preferences::NotesEditorPreferences;
use nyaterm_notes_gpui::editor::{
    EditorAction, EditorActionHandler, MarkdownCommand, NoteToolbarView, NoteViewMode, SaveStatus,
    ToolbarLayout, markdown_edit,
};
use nyaterm_notes_gpui::formatting::{FormatState, FormattingState, formatting_state};
use nyaterm_ui::document_editor::{NyaDocumentEdit, NyaDocumentViewportChanged};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AppContext as _, Context, Entity, FocusHandle, IntoElement, Render, Subscription, Task,
    WeakEntity, Window, div, prelude::*, px, rgb,
};
use nyaterm_core::{NoteDocument, NotesSnapshot};
use nyaterm_i18n::t;
use nyaterm_store::{StoreDomain, store_request};
use nyaterm_ui::text::{NyaTextFormat, NyaTextState};
use nyaterm_ui::{
    NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaDocumentEditorEvent,
    NyaDocumentEditorState, NyaInput, NyaInputEvent, NyaInputShell, NyaInputState,
};

use crate::features::{
    NyaTermApp,
    notes::NotesCatalogEvent,
    view_widgets::{
        ChildWindowChrome, ChildWindowCloseHandler, child_window_header, child_window_root,
        focus_child_window_shell_if_idle,
    },
};

mod navigation;
mod navigation_view;
mod runbook;

use navigation::{NoteNavigationState, NoteSurface};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(800);

#[cfg(test)]
mod native_probe;
#[cfg(test)]
mod navigation_tests;
#[cfg(test)]
mod preview_tests;

fn editor_blocks_export(dirty: bool, saving: bool, refreshing: bool, status: SaveStatus) -> bool {
    dirty
        || saving
        || refreshing
        || matches!(
            status,
            SaveStatus::Conflict | SaveStatus::Deleted | SaveStatus::ExternalUpdate
        )
}

fn matches_export_revision(note_id: &str, revision: u64, snapshot: &NotesSnapshot) -> bool {
    snapshot
        .notes
        .iter()
        .any(|note| note.id == note_id && note.revision == revision)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalNoteAction {
    None,
    Reload,
    Conflict,
    Deleted,
}

fn external_note_action(
    dirty: bool,
    local_revision: u64,
    remote_revision: Option<u64>,
) -> ExternalNoteAction {
    match remote_revision {
        None => ExternalNoteAction::Deleted,
        Some(remote) if remote > local_revision && dirty => ExternalNoteAction::Conflict,
        Some(remote) if remote > local_revision => ExternalNoteAction::Reload,
        Some(_) => ExternalNoteAction::None,
    }
}

/// Why a note editor cannot close without a decision. Clean editors never
/// reach this; only local edits that cannot be written normally do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteCloseBlock {
    Deleted,
    Conflict,
    Failed,
}

fn event_revision_for_note(event: &NotesCatalogEvent, note_id: &str) -> Option<Option<u64>> {
    match event {
        NotesCatalogEvent::NoteUpserted { id, revision } if id == note_id => Some(Some(*revision)),
        NotesCatalogEvent::NodesDeleted { ids } if ids.iter().any(|id| id == note_id) => Some(None),
        NotesCatalogEvent::CatalogReplaced { revisions } => Some(revisions.get(note_id).copied()),
        _ => None,
    }
}

pub(super) struct NoteEditor {
    run: runbook::NoteRunState,
    toolbar_layout: ToolbarLayout,
    has_executable_code: bool,
    app: WeakEntity<NyaTermApp>,
    pub(super) note: NoteDocument,
    editor: Entity<NyaDocumentEditorState>,
    title: Entity<NyaInputState>,
    layout: NotesEditorPreferences,
    formatting_cache: Option<(u64, std::ops::Range<usize>, FormattingState)>,
    navigation: NoteNavigationState,
    _viewport_subscription: Subscription,
    markdown_preview: NyaTextState,
    _preview_subscription: Subscription,
    status: SaveStatus,
    pub(super) dirty: bool,
    saving: bool,
    save_again: bool,
    close_requested: bool,
    close_prompt_open: bool,
    batch_close: bool,
    close_approved: Option<u64>,
    edit_generation: u64,
    external_refresh_pending: bool,
    debounce: Option<Task<()>>,
    shell_focus: FocusHandle,
    chrome: ChildWindowChrome,
    pub(super) in_workspace: bool,
    pub(super) focus_requested: bool,
    target_observation: Option<Subscription>,
    _editor_subscription: Subscription,
    _title_subscription: Subscription,
    _app_subscription: Subscription,
}

impl NoteEditor {
    pub(super) fn shutdown(&mut self) {
        self.debounce = None;
        self.target_observation = None;
        self.save_again = false;
        self.close_requested = false;
        self.close_prompt_open = false;
        self.run.invalidate();
    }

    pub(super) fn execute_edit_command(
        &mut self,
        command: &crate::features::layout::title_bar::definition::TitleMenuCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::layout::title_bar::definition::TitleMenuCommand;
        if self.layout.mode == NoteViewMode::Preview
            || (self.layout.mode == NoteViewMode::Split
                && self.navigation.driver == NoteSurface::Preview)
        {
            match command {
                TitleMenuCommand::TerminalCopy => {
                    let text = self.markdown_preview.selected_text(cx);
                    if !text.is_empty() {
                        cx.write_clipboard(
                            gpui::ClipboardKind::Standard,
                            gpui::ClipboardItem::new_string(text),
                        );
                    }
                    return;
                }
                TitleMenuCommand::TerminalSelectAll => {
                    self.markdown_preview.select_all(cx);
                    return;
                }
                _ => self.layout.mode = NoteViewMode::Split,
            }
        }
        self.navigation.driver = NoteSurface::Source;
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
        match command {
            TitleMenuCommand::TerminalCopy => {
                window.dispatch_action(Box::new(nyaterm_ui::NyaCopy), cx)
            }
            TitleMenuCommand::TerminalPaste => {
                window.dispatch_action(Box::new(nyaterm_ui::NyaPaste), cx)
            }
            TitleMenuCommand::TerminalSelectAll => {
                window.dispatch_action(Box::new(nyaterm_ui::NyaSelectAll), cx)
            }
            TitleMenuCommand::TerminalFind => self
                .editor
                .update(cx, |editor, cx| editor.open_search(false, cx)),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.mode == NoteViewMode::Preview
            || (self.layout.mode == NoteViewMode::Split
                && self.navigation.driver == NoteSurface::Preview)
        {
            self.markdown_preview.focus(window, cx);
        } else {
            self.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    pub(super) fn blocks_export(&self) -> bool {
        editor_blocks_export(
            self.dirty,
            self.saving,
            self.external_refresh_pending,
            self.status,
        )
    }

    pub(super) fn matches_export_snapshot(&self, snapshot: &NotesSnapshot) -> bool {
        matches_export_revision(&self.note.id, self.note.revision, snapshot)
    }

    pub(super) fn new(
        app: Entity<NyaTermApp>,
        note: NoteDocument,
        chrome: ChildWindowChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let layout = cx
            .try_global::<DesktopControllerGlobal>()
            .map(|global| global.0.read(cx).notes_editor_preferences())
            .unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut state =
                NyaDocumentEditorState::new_source(window, cx, note.markdown.clone(), "markdown");
            state.track_viewport_changes(true, cx);
            state
        });
        let viewport_subscription =
            cx.subscribe(&editor, |this, _, _: &NyaDocumentViewportChanged, cx| {
                this.observe_navigation(cx);
            });
        let markdown_preview = NyaTextState::new(NyaTextFormat::Markdown, &note.markdown, cx);
        markdown_preview.enable_markdown_navigation(cx);
        let preview_subscription = markdown_preview.observe_layout(cx, |this, cx| {
            this.observe_navigation(cx);
            cx.notify();
        });
        let title = cx.new(|cx| NyaInputState::new(cx, note.title.clone()).max_chars(Some(120)));
        let editor_subscription = cx.subscribe(
            &editor,
            |this, _, event: &NyaDocumentEditorEvent, cx| match event {
                NyaDocumentEditorEvent::Changed(value) => {
                    this.note.markdown = value.to_string();
                    this.sync_markdown_preview(cx);
                    this.mark_dirty(cx);
                }
                NyaDocumentEditorEvent::Blurred(value) => {
                    let changed = !value.eq(&this.note.markdown.as_str());
                    this.note.markdown = value.to_string();
                    this.sync_markdown_preview(cx);
                    if changed {
                        this.mark_dirty_without_debounce();
                    }
                    if this.dirty {
                        this.save_now(false, cx);
                    }
                }
                NyaDocumentEditorEvent::Updated => cx.notify(),
            },
        );
        let title_subscription =
            cx.subscribe(&title, |this, _, event: &NyaInputEvent, cx| match event {
                NyaInputEvent::Changed(value) => {
                    if this.in_workspace && this.dirty && this.note.title != *value {
                        this.notify_workspace(cx);
                    }
                    this.note.title = value.clone();
                    this.mark_dirty(cx);
                }
                NyaInputEvent::Blurred(value) | NyaInputEvent::Submitted(value) => {
                    let changed = this.note.title != *value;
                    this.note.title = value.clone();
                    if changed {
                        this.mark_dirty_without_debounce();
                    }
                    if this.dirty {
                        this.save_now(false, cx);
                    }
                }
            });
        let app_subscription = cx.subscribe(&app, |this, _, event: &NotesCatalogEvent, cx| {
            if this.external_refresh_pending || this.saving {
                return;
            }
            let Some(remote_revision) = event_revision_for_note(event, &this.note.id) else {
                return;
            };
            match external_note_action(this.dirty, this.note.revision, remote_revision) {
                ExternalNoteAction::Reload => this.reload(cx),
                ExternalNoteAction::Conflict => {
                    this.status = SaveStatus::Conflict;
                    cx.notify();
                }
                ExternalNoteAction::Deleted => this.mark_document_deleted(cx),
                ExternalNoteAction::None => {}
            }
        });
        let mut view = Self {
            app: app.downgrade(),
            run: Default::default(),
            toolbar_layout: ToolbarLayout::default(),
            has_executable_code: nyaterm_notes_gpui::runbook::has_executable_code(&note.markdown),
            in_workspace: false,
            focus_requested: true,
            target_observation: None,
            note,
            editor,
            title,
            layout,
            formatting_cache: None,
            navigation: {
                let mut navigation = NoteNavigationState::new(cx.focus_handle(), cx.focus_handle());
                if layout.mode == NoteViewMode::Preview {
                    navigation.driver = NoteSurface::Preview;
                }
                navigation
            },
            _viewport_subscription: viewport_subscription,
            markdown_preview,
            _preview_subscription: preview_subscription,
            status: SaveStatus::Saved,
            dirty: false,
            saving: false,
            save_again: false,
            close_requested: false,
            close_prompt_open: false,
            batch_close: false,
            close_approved: None,
            edit_generation: 0,
            external_refresh_pending: false,
            debounce: None,
            shell_focus: cx.focus_handle(),
            chrome,
            _editor_subscription: editor_subscription,
            _title_subscription: title_subscription,
            _app_subscription: app_subscription,
        };
        view.sync_target_observation(cx);
        view
    }

    // Terminal availability, input mode and shell dialect can change independently
    // of the note catalog. Only runbooks need to track these workspace changes.
    fn sync_target_observation(&mut self, cx: &mut Context<Self>) {
        if !self.has_executable_code && !self.run.needs_terminal_context() {
            self.target_observation = None;
        } else if self.target_observation.is_none()
            && let Some(app) = self.app.upgrade()
        {
            self.target_observation = Some(cx.observe(&app, |_, _, cx| cx.notify()));
        }
    }

    fn sync_markdown_preview(&mut self, cx: &mut Context<Self>) {
        if !self.markdown_preview.matches_source(&self.note.markdown) {
            self.has_executable_code =
                nyaterm_notes_gpui::runbook::has_executable_code(&self.note.markdown);
            self.sync_target_observation(cx);
            self.navigation.invalidate_document();
            self.markdown_preview.set_text(&self.note.markdown, cx);
        }
    }

    fn mark_dirty_without_debounce(&mut self) {
        // A missing document cannot be written. Keeping the editor read-only
        // prevents edits; this guard also blocks any stray blur/IME event from
        // starting an autosave loop against a deleted note id.
        if self.status == SaveStatus::Deleted {
            return;
        }
        self.run.invalidate();
        self.close_approved = None;
        self.dirty = true;
        self.status = SaveStatus::Unsaved;
        self.edit_generation = self.edit_generation.wrapping_add(1);
        if self.saving {
            self.save_again = true;
        }
    }

    fn notify_workspace(&self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |_, cx| cx.notify());
        });
    }

    fn mark_dirty(&mut self, cx: &mut Context<Self>) {
        if self.status == SaveStatus::Deleted {
            return;
        }
        // After the first edit, typing in the body changes neither the tab
        // label nor the close guard unless a prior close was approved.
        if !self.dirty || self.close_approved.is_some() {
            self.notify_workspace(cx);
        }
        self.mark_dirty_without_debounce();
        let generation = self.edit_generation;
        self.debounce = Some(cx.spawn(async move |this: WeakEntity<Self>, cx| {
            cx.background_executor().timer(AUTOSAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.edit_generation == generation {
                    this.save_now(false, cx);
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn save_now(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.batch_close && self.close_approved == Some(self.edit_generation) {
            return;
        }
        self.debounce = None;
        if self.saving {
            self.save_again = true;
            return;
        }
        if !self.dirty && !force {
            if self.close_requested {
                self.finish_close(cx);
            }
            return;
        }
        if self.status == SaveStatus::Deleted && !force {
            // The backing note is gone; retrying would only fail again. Route
            // the pending close through the same convergence entry as other
            // terminal save states.
            if self.close_requested {
                self.handle_close_blocked(cx);
            }
            return;
        }
        self.saving = true;
        self.status = SaveStatus::Saving;
        let generation = self.edit_generation;
        let note = self.note.clone();
        let editor = cx.weak_entity();
        let _ = self.app.update(cx, move |app, cx| {
            app.save_note_document(
                note,
                force,
                move |_, result, cx| {
                    let _ = editor.update(cx, |editor, cx| {
                        editor.saving = false;
                        let mut save_again = false;
                        let mut close_blocked = false;
                        match result {
                            Ok(saved) => {
                                let current_title = editor.note.title.clone();
                                let current_markdown = editor.note.markdown.clone();
                                editor.note = saved;
                                if editor.edit_generation == generation {
                                    editor.dirty = false;
                                    editor.status = SaveStatus::Saved;
                                    if editor.close_requested {
                                        editor.finish_close(cx);
                                        return;
                                    }
                                } else {
                                    editor.note.title = current_title;
                                    editor.note.markdown = current_markdown;
                                    editor.dirty = true;
                                    editor.status = SaveStatus::Unsaved;
                                    editor.save_again = true;
                                }
                            }
                            Err(error) if error.contains("Revision conflict") => {
                                editor.status = SaveStatus::Conflict;
                                editor.dirty = true;
                                close_blocked = true;
                            }
                            Err(error) if error.contains("does not exist") => {
                                editor.status = SaveStatus::Deleted;
                                editor.dirty = true;
                                editor.debounce = None;
                                editor.apply_deleted_read_only(cx);
                                close_blocked = true;
                            }
                            Err(_) => {
                                editor.status = SaveStatus::Failed;
                                editor.dirty = true;
                                close_blocked = true;
                            }
                        }
                        editor.sync_markdown_preview(cx);
                        if close_blocked && editor.close_requested {
                            editor.save_again = false;
                            let view = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ =
                                    view.update(cx, |editor, cx| editor.handle_close_blocked(cx));
                            });
                        }
                        if editor.save_again
                            && !matches!(editor.status, SaveStatus::Conflict | SaveStatus::Deleted)
                        {
                            editor.save_again = false;
                            save_again = true;
                        }
                        if save_again {
                            let editor = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ = editor.update(cx, |editor, cx| editor.save_now(false, cx));
                            });
                        }
                        cx.notify();
                    });
                },
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dirty && !self.saving {
            return true;
        }
        self.close_requested = true;
        self.save_now(false, cx);
        false
    }

    /// Close protection only concerns data that would be lost. Export gating
    /// also covers transient snapshot states and must not be reused here.
    pub(super) fn has_unsaved_local_edits(&self) -> bool {
        self.dirty || self.saving
    }

    pub(super) fn needs_close_approval(&self) -> bool {
        self.has_unsaved_local_edits() && self.close_approved != Some(self.edit_generation)
    }

    pub(super) fn is_close_pending(&self) -> bool {
        self.saving || self.close_requested || self.close_prompt_open
    }

    pub(super) fn release_close_prompt(&mut self) {
        self.close_prompt_open = false;
    }

    /// Terminal states that need the user's decision before local edits can be
    /// discarded. `Deleted` is only blocking while there are unsaved edits.
    pub(super) fn close_block(&self) -> Option<NoteCloseBlock> {
        if !self.has_unsaved_local_edits() {
            return None;
        }
        match self.status {
            SaveStatus::Deleted => Some(NoteCloseBlock::Deleted),
            SaveStatus::Conflict => Some(NoteCloseBlock::Conflict),
            SaveStatus::Failed => Some(NoteCloseBlock::Failed),
            _ => None,
        }
    }

    pub(super) fn reset_close_approval(&mut self) {
        self.close_approved = None;
        self.batch_close = false;
        self.close_requested = false;
        self.close_prompt_open = false;
    }

    pub(super) fn prepare_batch_close(&mut self, cx: &mut Context<Self>) {
        self.batch_close = true;
        self.close_requested = true;
        if !self.has_unsaved_local_edits() {
            self.finish_close(cx);
            return;
        }
        if self.close_block().is_some() {
            self.request_close_prompt(cx);
        } else if self.status == SaveStatus::ExternalUpdate {
            // The reload callback re-enters this convergence path when it
            // finishes, so a pending refresh never leaves the batch close
            // suspended without a continuation.
            if !self.external_refresh_pending {
                self.reload(cx);
            }
        } else {
            self.save_now(false, cx);
        }
        cx.notify();
    }

    pub(super) fn handle_close_blocked(&mut self, cx: &mut Context<Self>) {
        if !self.close_requested {
            return;
        }
        if !self.has_unsaved_local_edits() {
            self.finish_close(cx);
            return;
        }
        self.request_close_prompt(cx);
    }

    fn request_close_prompt(&mut self, cx: &mut Context<Self>) {
        if self.close_prompt_open {
            return;
        }
        self.close_prompt_open = true;
        let id = self.note.id.clone();
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.request_note_close_prompt(id, cx));
        });
    }

    /// Deletion reconciliation: keep unsaved work readable, stop autosave and
    /// let an in-flight close prompt the user instead of silently hanging.
    pub(super) fn mark_document_deleted(&mut self, cx: &mut Context<Self>) {
        self.debounce = None;
        self.save_again = false;
        self.status = SaveStatus::Deleted;
        self.apply_deleted_read_only(cx);
        if self.close_requested {
            self.handle_close_blocked(cx);
        }
        cx.notify();
    }

    fn apply_deleted_read_only(&mut self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_read_only(true, cx));
        self.title
            .update(cx, |title, cx| title.set_disabled(true, cx));
    }

    fn restore_document_editing(&mut self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.set_read_only(false, cx));
        self.title
            .update(cx, |title, cx| title.set_disabled(false, cx));
    }

    fn finish_close(&mut self, cx: &mut Context<Self>) {
        self.close_prompt_open = false;
        if self.batch_close {
            self.close_approved = Some(self.edit_generation);
            self.close_requested = false;
            let app = self.app.clone();
            cx.defer(move |cx| {
                let _ = app.update(cx, |app, cx| app.resume_note_batch_close(cx));
            });
            return;
        }
        let id = self.note.id.clone();
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.remove_note_editor(&id, cx));
        });
    }

    pub(super) fn discard_and_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.debounce = None;
        self.save_again = false;
        self.close_prompt_open = false;
        self.finish_close(cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.external_refresh_pending {
            return;
        }
        self.external_refresh_pending = true;
        self.status = SaveStatus::ExternalUpdate;
        let editor = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = editor.update(cx, |editor, cx| editor.submit_reload(cx));
        });
        cx.notify();
    }

    fn submit_reload(&mut self, cx: &mut Context<Self>) {
        let id = self.note.id.clone();
        let editor_window = cx.weak_entity();
        let _ = self.app.update(cx, |app, cx| {
            app.submit_store_request(
                0,
                store_request(StoreDomain::Notes, move |store| store.get_note(&id)),
                move |_, event, cx| {
                    let _ = editor_window.update(cx, |editor, cx| {
                        let mut close_blocked = false;
                        match event.outcome {
                            Ok(Some(note)) => {
                                editor.external_refresh_pending = false;
                                editor.run.invalidate();
                                editor.edit_generation = editor.edit_generation.wrapping_add(1);
                                editor.note = note.clone();
                                editor.sync_markdown_preview(cx);
                                editor.dirty = false;
                                editor.status = SaveStatus::Saved;
                                editor.restore_document_editing(cx);
                                editor.title.update(cx, |title, cx| {
                                    title.set_content_silent(&note.title, cx)
                                });
                                editor.editor.update(cx, |surface, cx| {
                                    surface.set_content(&note.markdown, cx);
                                });
                                if editor.close_requested {
                                    editor.finish_close(cx);
                                    return;
                                }
                            }
                            Ok(None) => {
                                editor.external_refresh_pending = false;
                                editor.status = SaveStatus::Deleted;
                                editor.apply_deleted_read_only(cx);
                                close_blocked = true;
                            }
                            Err(_) => {
                                editor.external_refresh_pending = false;
                                editor.status = SaveStatus::Failed;
                                close_blocked = true;
                            }
                        }
                        if close_blocked && editor.close_requested {
                            let view = cx.weak_entity();
                            cx.defer(move |cx| {
                                let _ =
                                    view.update(cx, |editor, cx| editor.handle_close_blocked(cx));
                            });
                        }
                        cx.notify();
                    });
                },
                cx,
            );
        });
    }

    pub(super) fn save_copy(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.debounce = None;
        let generation = self.edit_generation;
        let old_id = self.note.id.clone();
        let parent_id = self.note.parent_id.clone();
        let title = format!("{} ({})", self.note.title, t!("notes.conflictCopySuffix"));
        let markdown = self.note.markdown.clone();
        let editor_window = cx.weak_entity();
        self.status = SaveStatus::Saving;
        let _ = self.app.update(cx, |app, cx| {
            // A folder deletion can remove the old parent too. Saving the copy
            // at the root keeps the recovery path available.
            let parent_id = app.note_copy_parent(parent_id);
            app.submit_store_request(
                0,
                nyaterm_store::store_mutation(StoreDomain::Notes, move |store| {
                    store.create_note(parent_id, Some(title), Some(markdown))
                }),
                move |app, event, cx| match event.outcome {
                    Ok(note) => {
                        let id = note.id.clone();
                        let revision = note.revision;
                        app.notes
                            .upsert_note(nyaterm_core::NoteSummary::from(&note));
                        app.rekey_note_editor(&old_id, &note.id, cx);
                        let _ = editor_window.update(cx, |editor, cx| {
                            editor.saving = false;
                            editor.run.invalidate();
                            let latest = (editor.note.title.clone(), editor.note.markdown.clone());
                            editor.note = note.clone();
                            editor.close_prompt_open = false;
                            editor.restore_document_editing(cx);
                            if editor.edit_generation != generation {
                                editor.note.title = latest.0;
                                editor.note.markdown = latest.1;
                                editor.dirty = true;
                                editor.status = SaveStatus::Unsaved;
                                let view = cx.weak_entity();
                                cx.defer(move |cx| {
                                    let _ =
                                        view.update(cx, |editor, cx| editor.save_now(false, cx));
                                });
                                editor.sync_markdown_preview(cx);
                                cx.notify();
                                return;
                            }
                            editor.edit_generation = editor.edit_generation.wrapping_add(1);
                            editor.sync_markdown_preview(cx);
                            editor.dirty = false;
                            editor.status = SaveStatus::Saved;
                            editor
                                .title
                                .update(cx, |title, cx| title.set_content_silent(&note.title, cx));
                            if editor.close_requested {
                                editor.finish_close(cx);
                                return;
                            }
                            cx.notify();
                        });
                        cx.emit(NotesCatalogEvent::NoteUpserted { id, revision });
                    }
                    Err(_) => {
                        let _ = editor_window.update(cx, |editor, cx| {
                            editor.saving = false;
                            editor.dirty = true;
                            editor.status = SaveStatus::Failed;
                            if editor.close_requested {
                                let view = cx.weak_entity();
                                cx.defer(move |cx| {
                                    let _ = view
                                        .update(cx, |editor, cx| editor.handle_close_blocked(cx));
                                });
                            }
                            cx.notify();
                        });
                    }
                },
                cx,
            );
        });
    }

    pub(super) fn cancel_close(&mut self, cx: &mut Context<Self>) {
        self.close_requested = false;
        self.close_prompt_open = false;
        if self.batch_close {
            let app = self.app.clone();
            cx.defer(move |cx| {
                let _ = app.update(cx, |app, cx| app.cancel_workspace_tabs_close(cx));
            });
        }
        cx.notify();
    }

    fn apply_command(
        &mut self,
        command: MarkdownCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = self.editor.read(cx).value(cx);
        let selection = self.editor.read(cx).selected_range(cx);
        if self.layout.mode == NoteViewMode::Preview || self.editor.read(cx).is_composing(cx) {
            return;
        }
        let Some(syntax) = self.markdown_preview.markdown_syntax(cx) else {
            return;
        };
        let reversed = self.editor.read(cx).selection_reversed(cx);
        if let Ok(edit) = markdown_edit(&content, &syntax, selection, reversed, command) {
            self.editor.update(cx, |editor, cx| {
                if editor.apply_edit_transaction(edit, window, cx).is_ok() {
                    editor.focus(window, cx);
                }
            });
        }
    }

    fn open_link_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.mode == NoteViewMode::Preview || self.editor.read(cx).is_composing(cx) {
            return;
        }
        let content = self.editor.read(cx).value(cx);
        let selection = self.editor.read(cx).selected_range(cx);
        let Some(syntax) = self.markdown_preview.markdown_syntax(cx) else {
            return;
        };
        if formatting_state(&content, &syntax, selection.clone()).state(MarkdownCommand::Bold)
            == FormatState::Unavailable
        {
            return;
        }
        let start = content.floor_char_boundary(selection.start.min(content.len()));
        let end = content.ceil_char_boundary(selection.end.min(content.len()));
        let label_seed = if start == end {
            t!("notes.linkTextPlaceholder").to_string()
        } else {
            content[start..end].to_string()
        };
        let label = cx.new(|cx| NyaInputState::new(cx, label_seed.clone()));
        let url = cx.new(|cx| {
            NyaInputState::new(cx, "https://").placeholder(t!("notes.linkUrlPlaceholder"))
        });
        let editor = self.editor.clone();
        let original_content = content.clone();
        let original_range = start..end;
        let original_reversed = self.editor.read(cx).selection_reversed(cx);
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let confirm_label = label.clone();
            let confirm_url = url.clone();
            let confirm_editor = editor.clone();
            let original_content = original_content.clone();
            let original_range = original_range.clone();
            NyaConfirmDialog::new(
                dialog
                    .title(t!("notes.linkDialogTitle").to_string())
                    .width(420.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("common.confirm").to_string(),
                ),
            )
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .h(px(34.))
                            .child(NyaInputShell::new("note-link-label", &label)),
                    )
                    .child(
                        div()
                            .h(px(34.))
                            .child(NyaInputShell::new("note-link-url", &url)),
                    ),
            )
            .on_confirm(move |_, window, cx| {
                let label = confirm_label.read(cx).value(cx);
                let url = confirm_url.read(cx).value(cx);
                if label.trim().is_empty() || url.trim().is_empty() {
                    return false;
                }
                if confirm_editor.read(cx).value(cx) != original_content
                    || confirm_editor.read(cx).selected_range(cx) != original_range
                    || confirm_editor.read(cx).is_composing(cx)
                {
                    return false;
                }
                let escaped_label = label
                    .trim()
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                let destination = url
                    .trim()
                    .replace(' ', "%20")
                    .replace('<', "%3C")
                    .replace('>', "%3E")
                    .replace(['\n', '\r'], "");
                let replacement = format!("[{escaped_label}](<{destination}>)");
                let selected_after = start + 1..start + 1 + escaped_label.len();
                confirm_editor.update(cx, |editor, cx| {
                    editor
                        .apply_edit_transaction(
                            NyaDocumentEdit {
                                replace_range: original_range.clone(),
                                replacement,
                                selected_after,
                                reversed: original_reversed,
                            },
                            window,
                            cx,
                        )
                        .is_ok()
                })
            })
            .on_cancel(|_, _, _| true)
            .into_dialog()
        });
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let palette = app.read(cx).theme_palette();
        let metrics = app.read(cx).effective_ui_metrics();
        let title = format!("{}{}", if self.dirty { "* " } else { "" }, self.note.title);
        if !self.in_workspace {
            window.set_window_title(&title);
            focus_child_window_shell_if_idle(&self.shell_focus, window, cx);
        }
        if self.focus_requested {
            self.focus_requested = false;
            self.focus(window, cx);
        }
        if let Some(surface) = self.navigation.pending_focus.take() {
            match surface {
                NoteSurface::Source => self
                    .editor
                    .update(cx, |editor, cx| editor.focus(window, cx)),
                NoteSurface::Preview => self.markdown_preview.focus(window, cx),
            }
        }
        let close = cx.weak_entity();
        let on_close: ChildWindowCloseHandler = Rc::new(move |_window, cx| {
            let should_close = close
                .update(cx, |editor, cx| editor.request_close(cx))
                .unwrap_or(true);
            if should_close {
                let _ = close.update(cx, |editor, cx| editor.finish_close(cx));
            }
        });
        let header_close = on_close.clone();
        let editor = self.editor.clone();
        let markdown = self.markdown_preview.clone();
        let mode = self.layout.mode;
        let run_view = self.runbook_view(cx);
        let run_handler = self.runbook_handler(cx);
        let run_controls = (run_view.pending.is_some() || run_view.feedback.is_some()).then(|| {
            nyaterm_notes_gpui::runbook::controls(&run_view, run_handler.clone(), palette)
        });
        let target_selector = self.has_executable_code.then(|| {
            nyaterm_notes_gpui::runbook::target_selector(
                &run_view,
                run_handler.clone(),
                palette,
                self.toolbar_layout == ToolbarLayout::Narrow,
            )
        });
        let actions =
            nyaterm_notes_gpui::runbook::code_presentation(run_view, run_handler, palette);
        let body = self.render_note_body(palette, Some(actions), cx);
        let owner = cx.weak_entity();
        let handler: EditorActionHandler = Rc::new(move |action, window, cx| {
            let _ = owner.update(cx, |this, cx| match action {
                EditorAction::Format(command) => this.apply_command(command, window, cx),
                EditorAction::Link => this.open_link_dialog(window, cx),
                EditorAction::Undo => this.editor.update(cx, |editor, cx| editor.undo(window, cx)),
                EditorAction::Redo => this.editor.update(cx, |editor, cx| editor.redo(window, cx)),
                EditorAction::Mode(mode) => this.set_view_mode(mode, cx),
                EditorAction::ToggleOutline => this.toggle_outline(window, cx),
                EditorAction::ToggleSyncScroll => this.toggle_sync_scroll(cx),
                EditorAction::ResetSplit => this.reset_split(cx),
                EditorAction::Reload => this.reload(cx),
                EditorAction::SaveCopy => this.save_copy(cx),
                EditorAction::Save(overwrite) => this.save_now(overwrite, cx),
                EditorAction::CancelClose => this.cancel_close(cx),
                EditorAction::DiscardAndClose => this.discard_and_close(window, cx),
            });
        });
        let source = editor.read(cx);
        let formatting = if source.is_composing(cx) {
            FormattingState::default()
        } else {
            markdown
                .markdown_syntax(cx)
                .map(|syntax| {
                    let selection = source.selected_range(cx);
                    if let Some((token, range, state)) = &self.formatting_cache
                        && *token == syntax.token
                        && *range == selection
                    {
                        return state.clone();
                    }
                    let state = formatting_state(&self.note.markdown, &syntax, selection.clone());
                    self.formatting_cache = Some((syntax.token, selection, state.clone()));
                    state
                })
                .unwrap_or_default()
        };
        let toolbar = nyaterm_notes_gpui::editor::toolbar_with_metrics(
            &NoteToolbarView {
                mode,
                layout: self.toolbar_layout,
                can_undo: source.can_undo(cx),
                can_redo: source.can_redo(cx),
                formatting,
                outline_visible: self.layout.outline_visible,
                sync_scroll: self.layout.sync_scroll,
            },
            palette,
            metrics,
            handler.clone(),
        );
        let toolbar = self.wrap_outline_popup(toolbar, palette, cx);
        let conflict = matches!(
            self.status,
            SaveStatus::Conflict | SaveStatus::Deleted | SaveStatus::Failed
        );
        let root = if self.in_workspace {
            div().size_full().min_h_0().min_w_0().flex().flex_col()
        } else {
            child_window_root(&self.shell_focus, false, on_close)
        };
        let measured = cx.weak_entity();
        root.relative()
            .child(
                gpui::canvas(
                    move |bounds, _, cx| {
                        let layout = ToolbarLayout::for_width(f32::from(bounds.size.width));
                        let measured = measured.clone();
                        cx.defer(move |cx| {
                            let _ = measured.update(cx, |editor, cx| {
                                if editor.toolbar_layout != layout
                                    || editor.navigation.root_bounds != bounds
                                {
                                    editor.toolbar_layout = layout;
                                    editor.navigation.root_bounds = bounds;
                                    cx.notify();
                                }
                                editor.observe_navigation(cx);
                            });
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let modifiers = event.keystroke.modifiers;
                if event.keystroke.key.eq_ignore_ascii_case("s")
                    && (modifiers.platform || modifiers.control)
                {
                    this.save_now(false, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                this.resize_note_split(event.position.x, cx)
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                if event.button == gpui::MouseButton::Left {
                    this.finish_note_split(cx);
                }
            }))
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_note_split(cx)),
            )
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .when(!self.in_workspace, |root| {
                root.child(child_window_header(
                    palette,
                    title,
                    Some("icons/notes.svg"),
                    self.chrome,
                    window,
                    cx,
                    move |_, window, cx| header_close(window, cx),
                ))
            })
            .child(
                div()
                    .debug_selector(|| "note-editor-toolbar".into())
                    .h(px(metrics
                        .choose(42., 36.)
                        .max(metrics.form_control_height() + 8.)))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap(px(if self.toolbar_layout == ToolbarLayout::Narrow {
                        4.
                    } else {
                        8.
                    }))
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .w(px(match self.toolbar_layout {
                                ToolbarLayout::Wide => 220.,
                                ToolbarLayout::Compact => 140.,
                                ToolbarLayout::Narrow => 96.,
                            }))
                            .min_w(px(64.))
                            .h(px(30.))
                            .child(NyaInput::new(&self.title)),
                    )
                    .child(div().flex_shrink_0().child(toolbar))
                    .child(div().flex_1().min_w_0())
                    .children(target_selector)
                    .child(nyaterm_notes_gpui::editor::save_status(
                        self.status,
                        palette,
                        self.toolbar_layout != ToolbarLayout::Wide,
                    )),
            )
            .when(conflict, |root| {
                root.child(nyaterm_notes_gpui::editor::conflict_bar(
                    self.status,
                    self.close_requested,
                    palette,
                    handler,
                ))
            })
            .children(run_controls)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        AUTOSAVE_DELAY, ExternalNoteAction, NotesCatalogEvent, SaveStatus, editor_blocks_export,
        event_revision_for_note, external_note_action, matches_export_revision,
    };

    #[test]
    fn unsaved_saving_conflicted_or_refreshing_editors_block_export() {
        assert!(!editor_blocks_export(
            false,
            false,
            false,
            SaveStatus::Saved
        ));
        assert!(editor_blocks_export(
            true,
            false,
            false,
            SaveStatus::Unsaved
        ));
        assert!(editor_blocks_export(false, true, false, SaveStatus::Saving));
        assert!(editor_blocks_export(false, false, true, SaveStatus::Saved));
        for status in [
            SaveStatus::Conflict,
            SaveStatus::Deleted,
            SaveStatus::ExternalUpdate,
        ] {
            assert!(editor_blocks_export(false, false, false, status));
        }
    }

    #[test]
    fn a_save_completed_after_snapshot_read_cannot_export_the_older_revision() {
        let snapshot: nyaterm_core::NotesSnapshot = serde_json::from_value(serde_json::json!({
            "notes": [{ "id": "n", "parent_id": null, "title": "N", "markdown": "saved",
                "sort_order": 0, "revision": 7, "created_at_ms": 0, "updated_at_ms": 0 }]
        }))
        .expect("snapshot");
        assert!(matches_export_revision("n", 7, &snapshot));
        assert!(!matches_export_revision("n", 8, &snapshot));
        assert!(!matches_export_revision("missing", 7, &snapshot));
    }

    #[test]
    fn autosave_delay_and_external_update_policy_match_notes_contract() {
        assert_eq!(AUTOSAVE_DELAY, Duration::from_millis(800));
        assert_eq!(
            external_note_action(false, 2, Some(3)),
            ExternalNoteAction::Reload
        );
        assert_eq!(
            external_note_action(true, 2, Some(3)),
            ExternalNoteAction::Conflict
        );
        assert_eq!(
            external_note_action(true, 2, None),
            ExternalNoteAction::Deleted
        );
        assert_eq!(
            external_note_action(false, 3, Some(3)),
            ExternalNoteAction::None
        );
    }

    #[test]
    fn catalog_events_target_only_the_matching_editor() {
        assert_eq!(
            event_revision_for_note(
                &NotesCatalogEvent::NoteUpserted {
                    id: "note-1".to_string(),
                    revision: 4,
                },
                "note-1",
            ),
            Some(Some(4))
        );
        assert_eq!(
            event_revision_for_note(
                &NotesCatalogEvent::NoteUpserted {
                    id: "note-2".to_string(),
                    revision: 4,
                },
                "note-1",
            ),
            None
        );
        assert_eq!(
            event_revision_for_note(
                &NotesCatalogEvent::NodesDeleted {
                    ids: vec!["folder-1".to_string(), "note-1".to_string()],
                },
                "note-1",
            ),
            Some(None)
        );
        assert_eq!(
            event_revision_for_note(
                &NotesCatalogEvent::CatalogReplaced {
                    revisions: std::collections::HashMap::from([("note-2".to_string(), 9)]),
                },
                "note-1",
            ),
            Some(None)
        );
    }
}
