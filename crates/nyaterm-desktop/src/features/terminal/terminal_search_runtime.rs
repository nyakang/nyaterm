use crate::features::terminal::state::TerminalSearchMode;
use crate::features::terminal::state::{CommandNotePanelEntry, TerminalNoteMarkerHover};
use crate::features::terminal::terminal_surface::{
    TerminalOverviewMarker, TerminalOverviewMarkerKind,
};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::{
    RecordingWriteEvent, TerminalFrameSearchKey, TerminalFrameSearchPurpose,
    TerminalFrameSearchResult, TerminalSelection, terminal_frame_search_result_is_current,
};
use crate::terminal::TerminalBufferMatch;
use futures::StreamExt as _;
use gpui::{Context, KeyDownEvent, Window};
use nyaterm_i18n::t;
use nyaterm_terminal::command_blocks::CommandBlockId;
use nyaterm_terminal::search::TerminalSearchSelection;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum CommandBlockRevealPolicy {
    KeepFoldState,
    ExpandContainingFold,
}

#[derive(Clone, Debug, Default)]
pub(in crate::features) struct TerminalSelectedOccurrenceMatches {
    matches: Arc<[TerminalBufferMatch]>,
    selection: Option<TerminalSelection>,
    position_fingerprint: u64,
    revision: u64,
}

impl TerminalSelectedOccurrenceMatches {
    fn iter(&self) -> impl Iterator<Item = &TerminalBufferMatch> {
        self.matches
            .iter()
            .filter(|search_match| !selected_occurrence_is_original(search_match, self.selection))
    }

    pub(in crate::features) fn iter_in_absolute_range(
        &self,
        range: Range<usize>,
    ) -> impl Iterator<Item = &TerminalBufferMatch> {
        let start = self
            .matches
            .partition_point(|search_match| search_match.line_index < range.start);
        let end = self
            .matches
            .partition_point(|search_match| search_match.line_index < range.end);
        self.matches[start..end]
            .iter()
            .filter(|search_match| !selected_occurrence_is_original(search_match, self.selection))
    }

    fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}

pub(in crate::features) fn terminal_matches_in_absolute_range(
    matches: &[TerminalBufferMatch],
    range: Range<usize>,
) -> &[TerminalBufferMatch] {
    let start = matches.partition_point(|search_match| search_match.line_index < range.start);
    let end = matches.partition_point(|search_match| search_match.line_index < range.end);
    &matches[start..end]
}

pub(in crate::features) fn terminal_search_index_for_position(
    matches: &[TerminalBufferMatch],
    occurrences: &[Range<usize>],
    position: (usize, usize),
) -> usize {
    occurrences
        .partition_point(|range| {
            matches
                .get(range.start)
                .is_some_and(|m| (m.line_index, m.start_col) < position)
        })
        .min(occurrences.len().saturating_sub(1))
}

impl NyaTermApp {
    pub(in crate::features) fn toggle_terminal_command_notes_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.command_notes_panel.open {
            self.close_terminal_command_notes_panel(window, cx);
            return;
        }
        if !self.settings.summary().terminal_show_command_blocks {
            return;
        }
        let Some(session_id) = self.session.active_id_owned() else {
            self.shell
                .set_status(t!("terminalCtx.noCommandNotes").to_string());
            return;
        };
        let (alternate_screen, selected_block, note_count) = self
            .terminal
            .view
            .views
            .get(&session_id)
            .map(|view| {
                (
                    view.protocol_state.alternate_screen,
                    view.command_blocks.selected,
                    view.command_blocks.note_count(),
                )
            })
            .unwrap_or((false, None, 0));
        if alternate_screen {
            return;
        }
        if self.terminal.search.open {
            self.reset_terminal_search_state_only(&session_id);
        }
        self.terminal.command_notes_panel.open = true;
        self.terminal.command_notes_panel.session_id = Some(session_id);
        self.terminal.command_notes_panel.query.clear();
        self.terminal.command_notes_panel.selected_id = None;
        self.terminal.command_notes_panel.projection_fingerprint = 0;
        self.forget_text_inputs("terminal.command-notes.");
        let entries = self.terminal_command_notes_panel_entries();
        self.terminal.command_notes_panel.selected_id = selected_block
            .filter(|id| entries.iter().any(|entry| entry.anchor.id == *id))
            .or_else(|| entries.first().map(|entry| entry.anchor.id));
        if note_count > 0 {
            let search = self.text_input(
                "terminal.command-notes.search",
                "",
                TextInputSetup::placeholder(t!("terminalCommandNotes.searchPlaceholder")),
                cx,
            );
            window.defer(cx, move |window, cx| {
                search.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
            });
        } else {
            let focus = self
                .terminal
                .command_notes_panel
                .focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn reset_terminal_command_notes_panel_state(&mut self) {
        self.terminal.command_notes_panel.open = false;
        self.terminal.command_notes_panel.session_id = None;
        self.terminal.command_notes_panel.selected_id = None;
        self.terminal.command_notes_panel.query.clear();
        self.terminal.command_notes_panel.projection_fingerprint = 0;
        self.terminal.command_notes_panel.projection = Arc::from([]);
        self.forget_text_inputs("terminal.command-notes.");
    }

    fn reset_terminal_search_state_only(&mut self, session_id: &str) {
        self.terminal
            .view
            .frame_pipeline
            .cancel_find_search(session_id.to_owned());
        if let Some(view) = self.terminal.view.views.get_mut(session_id) {
            view.pending_search_key = None;
            view.pending_search_at = None;
            view.pending_search_visible = None;
        }
        self.terminal.search.open = false;
        self.terminal.search.mode = TerminalSearchMode::Buffer;
        self.terminal.search.note_pattern = Ok(None);
        self.terminal.search.scope = None;
        self.terminal.search.active_index = 0;
        self.forget_text_inputs("terminal.search.");
        self.terminal.search.refresh_task = None;
    }

    pub(in crate::features) fn close_terminal_command_notes_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_terminal_command_notes_panel_state();
        window.focus(&self.terminal.input.focus, cx);
        cx.notify();
    }

    pub(in crate::features) fn set_terminal_command_notes_query(
        &mut self,
        query: String,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.command_notes_panel.query != query {
            self.terminal.command_notes_panel.query = query;
            self.terminal.command_notes_panel.projection_fingerprint = 0;
            let entries = self.terminal_command_notes_panel_entries();
            self.terminal.command_notes_panel.selected_id =
                entries.first().map(|entry| entry.anchor.id);
            cx.notify();
        }
    }

    pub(in crate::features) fn apply_terminal_command_notes_query(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.set_terminal_command_notes_query(text, cx);
    }

    pub(in crate::features) fn terminal_command_notes_panel_entries(
        &mut self,
    ) -> Arc<[CommandNotePanelEntry]> {
        let Some(session_id) = self.session.active_id_owned() else {
            self.terminal.command_notes_panel.projection = Arc::from([]);
            return Arc::clone(&self.terminal.command_notes_panel.projection);
        };
        let query = self
            .terminal
            .command_notes_panel
            .query
            .trim()
            .to_lowercase();
        let (fingerprint, entries) = self
            .terminal
            .view
            .views
            .get(&session_id)
            .map(|view| {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                session_id.hash(&mut hasher);
                view.command_blocks
                    .note_panel_fingerprint()
                    .hash(&mut hasher);
                query.hash(&mut hasher);
                let fingerprint = hasher.finish();
                let entries = if fingerprint
                    == self.terminal.command_notes_panel.projection_fingerprint
                {
                    None
                } else {
                    Some(
                        view.command_blocks
                            .note_anchors()
                            .into_iter()
                            .filter_map(|anchor| {
                                let details = view.command_blocks.note_details(anchor.id).cloned().or_else(|| {
                                    view.frame_snapshot.as_ref().and_then(|snapshot| {
                                        let block = snapshot
                                            .command_blocks
                                            .binary_search_by_key(&anchor.id, |block| block.id)
                                            .ok()
                                            .map(|index| &snapshot.command_blocks[index])?;
                                        Some(crate::models::terminal::command_blocks::CommandNoteDetails {
                                            command_preview: crate::models::terminal::command_blocks::command_preview_from_snapshot(
                                                snapshot,
                                                block.rows.start,
                                            )
                                            .unwrap_or_default(),
                                            output_lines: block.output_lines,
                                            complete: block.complete,
                                        })
                                    })
                                });
                                if !query.is_empty() {
                                    let note_matches = anchor.note.to_lowercase().contains(&query);
                                    let cmd_matches = details.as_ref().is_some_and(|details| {
                                        details.command_preview.to_lowercase().contains(&query)
                                    });
                                    if !note_matches && !cmd_matches {
                                        return None;
                                    }
                                }
                                Some(CommandNotePanelEntry {
                                    details,
                                    collapsed: view.command_blocks.is_collapsed(anchor.id),
                                    anchor,
                                })
                            })
                            .collect::<Vec<_>>(),
                    )
                };
                (fingerprint, entries)
            })
            .unwrap_or((0, Some(Vec::new())));
        self.terminal.command_notes_panel.session_id = Some(session_id);
        if let Some(entries) = entries {
            self.terminal.command_notes_panel.projection = Arc::from(entries);
            self.terminal.command_notes_panel.projection_fingerprint = fingerprint;
            if self
                .terminal
                .command_notes_panel
                .selected_id
                .is_some_and(|id| {
                    !self
                        .terminal
                        .command_notes_panel
                        .projection
                        .iter()
                        .any(|entry| entry.anchor.id == id)
                })
            {
                self.terminal.command_notes_panel.selected_id = self
                    .terminal
                    .command_notes_panel
                    .projection
                    .first()
                    .map(|entry| entry.anchor.id);
            }
        }
        Arc::clone(&self.terminal.command_notes_panel.projection)
    }

    pub(in crate::features) fn select_terminal_command_note(
        &mut self,
        id: CommandBlockId,
        cx: &mut Context<Self>,
    ) {
        self.terminal.command_notes_panel.selected_id = Some(id);
        cx.notify();
    }

    pub(in crate::features) fn move_terminal_command_note_selection(
        &mut self,
        direction: isize,
        cx: &mut Context<Self>,
    ) {
        let entries = self.terminal_command_notes_panel_entries();
        if entries.is_empty() {
            return;
        }
        let current = self
            .terminal
            .command_notes_panel
            .selected_id
            .and_then(|id| entries.iter().position(|entry| entry.anchor.id == id));
        let next = match current {
            Some(index) => {
                let count = entries.len() as isize;
                ((index as isize + direction).rem_euclid(count)) as usize
            }
            None if direction < 0 => entries.len() - 1,
            None => 0,
        };
        self.terminal.command_notes_panel.selected_id = Some(entries[next].anchor.id);
        self.terminal
            .command_notes_panel
            .scroll
            .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(in crate::features) fn activate_terminal_command_note_selection(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let entries = self.terminal_command_notes_panel_entries();
        let Some(id) = self
            .terminal
            .command_notes_panel
            .selected_id
            .or_else(|| entries.first().map(|entry| entry.anchor.id))
        else {
            return;
        };
        self.terminal.command_notes_panel.selected_id = Some(id);
        let Some(session_id) = self.terminal.command_notes_panel.session_id.clone() else {
            return;
        };
        let app = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = app.update(cx, |this, cx| {
                this.jump_to_terminal_note(&session_id, id, cx);
            });
        });
    }

    pub(in crate::features) fn open_terminal_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.command_notes_panel.open {
            self.reset_terminal_command_notes_panel_state();
        }
        self.terminal.menus.actions_open = false;
        self.terminal.search.open = true;
        self.terminal.search.active_index = 0;
        if let Some(selected) = self
            .selected_terminal_text()
            .filter(|text| !text.is_empty() && !text.contains(['\n', '\r']))
        {
            self.terminal.search.query = selected;
        }
        self.forget_text_inputs("terminal.search.");
        let query = self.terminal.search.query.clone();
        let field = self.text_input(
            "terminal.search.query",
            &query,
            TextInputSetup::placeholder(t!("terminalCtx.find")),
            cx,
        );
        self.refresh_terminal_search_state(cx);
        field.update(cx, |field, cx| {
            field.select_all_with_cursor_at_end(window, cx)
        });
    }

    pub(in crate::features) fn switch_terminal_find_pane(
        &mut self,
        previous: Option<&str>,
        next: &str,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.command_notes_panel.open
            || !self.terminal.command_notes_panel.query.is_empty()
            || self.terminal.command_notes_panel.session_id.as_deref() != Some(next)
        {
            self.reset_terminal_command_notes_panel_state();
        }
        self.terminal.search.scope = None;
        let query = std::mem::take(&mut self.terminal.search.query);
        if let Some(previous) = previous {
            if !query.is_empty() {
                self.terminal
                    .search
                    .inactive_queries
                    .insert(previous.to_owned(), query);
            }
            self.terminal
                .view
                .frame_pipeline
                .cancel_find_search(previous.to_owned());
        }
        self.terminal.search.query = self
            .terminal
            .search
            .inactive_queries
            .remove(next)
            .unwrap_or_default();
        self.terminal.search.active_index = 0;
        if self.terminal.search.open {
            self.forget_text_inputs("terminal.search.");
            self.refresh_terminal_search_state(cx);
        }
    }
    pub(in crate::features) fn close_terminal_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session_id) = self.session.active_id_owned() {
            self.terminal
                .view
                .frame_pipeline
                .cancel_find_search(session_id.clone());
            if let Some(view) = self.terminal.view.views.get_mut(&session_id) {
                view.pending_search_key = None;
                view.pending_search_at = None;
                view.pending_search_visible = None;
            }
        }
        self.terminal.search.open = false;
        self.terminal.search.mode = TerminalSearchMode::Buffer;
        self.terminal.search.note_pattern = Ok(None);
        self.terminal.search.scope = None;
        self.terminal.search.active_index = 0;
        self.forget_text_inputs("terminal.search.");
        self.terminal.search.refresh_task = None;
        window.focus(&self.terminal.input.focus, cx);
        self.notify_active_terminal_surface(cx);
        cx.notify();
    }

    pub(super) fn available_search_selection(&self) -> Option<TerminalSearchSelection> {
        let id = self.session.active_id()?;
        let state = &self.terminal.selection;
        if state.session_id.as_deref() != Some(id) {
            return None;
        }
        let history = self.terminal.view.views.get(id)?.history_state();
        let scope = TerminalSearchSelection::capture(
            state.selection?,
            state.source_history.unwrap_or(history),
        )?;
        scope.resolve(history)?;
        Some(scope)
    }

    pub(super) fn toggle_terminal_search_selection(&mut self, cx: &mut Context<Self>) {
        if self.terminal.search.scope.is_none() {
            let Some(scope) = self.available_search_selection() else {
                return;
            };
            self.terminal.search.scope = self.session.active_id_owned().map(|id| (id, scope));
        } else {
            self.terminal.search.scope = None;
        }
        self.terminal.search.active_index = 0;
        self.refresh_terminal_search_state(cx);
    }

    pub(in crate::features) fn refresh_terminal_search_state(&mut self, cx: &mut Context<Self>) {
        self.terminal.search.generation = self.terminal.search.generation.wrapping_add(1);
        if self.terminal.search.mode == TerminalSearchMode::Notes {
            let search = &mut self.terminal.search;
            search.initial_anchor = None;
            search.refresh_task = None;
            search.note_pattern = nyaterm_core::document_edit::SearchOptions {
                case_sensitive: search.case_sensitive,
                whole_word: search.whole_word,
                regex: search.regex,
            }
            .compile(&search.query)
            .map_err(|_| ());
            if let Some(session_id) = self.session.active_id_owned() {
                self.terminal
                    .view
                    .frame_pipeline
                    .cancel_find_search(session_id);
            }
            if let Ok(matches) = self.terminal_note_search_matches() {
                self.terminal.search.active_index = self
                    .terminal
                    .search
                    .active_index
                    .min(matches.len().saturating_sub(1));
                if let Some(&id) = matches.get(self.terminal.search.active_index)
                    && let Some(session_id) = self.session.active_id_owned()
                {
                    self.reveal_terminal_note_block_for_session(&session_id, id, cx);
                }
            }
            self.notify_active_terminal_surface(cx);
            cx.notify();
            return;
        }
        self.terminal.search.initial_anchor = self.session.active_id().and_then(|id| {
            if let Some((_, scope)) = self.terminal.search.scope.as_ref() {
                let history = self.terminal.view.views.get(id)?.history_state();
                let start = scope.resolve(history)?.ordered().0;
                return Some((start.line, start.col));
            }
            if self.terminal.selection.session_id.as_deref() == Some(id)
                && let Some(selection) = self.terminal.selection.selection
            {
                let a = selection.anchor.position;
                let b = selection.head.position;
                return Some((a.line, a.col).min((b.line, b.col)));
            }
            let view = self.terminal.view.views.get(id)?;
            Some((
                view.total_rows_for_ui()
                    .saturating_sub(view.scroll_offset)
                    .saturating_sub(view.viewport_rows_for_ui()),
                0,
            ))
        });
        self.terminal.search.full_search_ready_at = Instant::now() + Duration::from_millis(100);
        if self.terminal_search_key().is_none()
            && let Some(session_id) = self.session.active_id_owned()
        {
            self.terminal
                .view
                .frame_pipeline
                .cancel_find_search(session_id);
        }
        self.request_active_terminal_search();
        self.terminal.search.refresh_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let _ = this.update(cx, |this, cx| {
                let _ = this.request_active_terminal_buffer_search();
                cx.notify();
            });
        }));
        self.notify_active_terminal_surface(cx);
        cx.notify();
    }

    pub(in crate::features) fn apply_terminal_search_query(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.terminal.search.query = text;
        self.terminal.search.active_index = 0;
        self.refresh_terminal_search_state(cx);
    }

    pub(in crate::features) fn terminal_search_key(&self) -> Option<TerminalFrameSearchKey> {
        if self.terminal.search.mode == TerminalSearchMode::Notes {
            return None;
        }
        let query = self.terminal.search.query.as_str();
        if query.is_empty() {
            return None;
        }
        let scope = match &self.terminal.search.scope {
            Some((id, scope)) if self.session.active_id()? == id => Some(*scope),
            Some(_) => return None,
            None => None,
        };
        Some(TerminalFrameSearchKey {
            scope,
            query: query.to_string(),
            case_sensitive: self.terminal.search.case_sensitive,
            regex: self.terminal.search.regex,
            whole_word: self.terminal.search.whole_word,
            limit: 1000,
            request_generation: self.terminal.search.generation,
        })
    }

    pub(super) fn terminal_note_search_matches(&self) -> Result<Vec<CommandBlockId>, ()> {
        let Some(pattern) = self.terminal.search.note_pattern.as_ref().map_err(|_| ())? else {
            return Ok(Vec::new());
        };
        let Some(view) = self
            .session
            .active_id()
            .and_then(|id| self.terminal.view.views.get(id))
        else {
            return Ok(Vec::new());
        };
        if view.protocol_state.alternate_screen {
            return Ok(Vec::new());
        }
        Ok(view.command_blocks.matching_notes(pattern).collect())
    }

    pub(super) fn toggle_terminal_note_search(&mut self, cx: &mut Context<Self>) {
        let search = &mut self.terminal.search;
        search.mode = match search.mode {
            TerminalSearchMode::Buffer => TerminalSearchMode::Notes,
            TerminalSearchMode::Notes => TerminalSearchMode::Buffer,
        };
        search.scope = None;
        search.note_pattern = Ok(None);
        search.active_index = 0;
        let placeholder = if search.mode == TerminalSearchMode::Notes {
            t!("terminalCtx.searchNotes")
        } else {
            t!("terminalCtx.find")
        };
        if let Some(input) = self.existing_text_input("terminal.search.query") {
            input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        }
        self.refresh_terminal_search_state(cx);
    }

    pub(in crate::features) fn request_active_terminal_buffer_search(&mut self) -> bool {
        if !self.terminal.search.open {
            return false;
        }
        let Some(session_id) = self.session.active_id_owned() else {
            return false;
        };
        let Some(key) = self.terminal_search_key() else {
            return false;
        };
        let Some(view) = self.terminal.view.views.get(&session_id) else {
            return false;
        };
        let total = view.total_rows_for_ui();
        let end = total.saturating_sub(view.scroll_offset);
        let start = end.saturating_sub(view.viewport_rows_for_ui());
        let mut requested = self.request_terminal_frame_search(
            &session_id,
            TerminalFrameSearchPurpose::FindVisible {
                absolute_start: start,
                absolute_end: end,
            },
            key.clone(),
        );
        let ready = Instant::now() >= self.terminal.search.full_search_ready_at;
        if ready {
            requested |= self.request_terminal_frame_search(
                &session_id,
                TerminalFrameSearchPurpose::Find,
                key,
            );
        }
        requested
    }

    pub(in crate::features) fn request_active_terminal_search(&mut self) {
        let _ = self.request_active_terminal_buffer_search();
    }

    fn terminal_buffer_search_result(&self) -> Option<&TerminalFrameSearchResult> {
        let key = self.terminal_search_key()?;
        let view = self
            .session
            .active_id()
            .and_then(|session_id| self.terminal.view.views.get(session_id))?;
        view.search_result
            .as_ref()
            .filter(|result| {
                terminal_frame_search_result_is_current(result, &key, view.screen_revision)
            })
            .or_else(|| {
                view.search_visible_result.as_ref().filter(|result| {
                    let end = view.total_rows_for_ui().saturating_sub(view.scroll_offset);
                    let start = end.saturating_sub(view.viewport_rows_for_ui());
                    terminal_frame_search_result_is_current(result, &key, view.screen_revision)
                        && view.search_visible_range == Some((start, end))
                })
            })
    }

    /// Visible highlights include every match in this viewport, independently of the navigation cap.
    pub(in crate::features) fn terminal_find_highlights(&self) -> Arc<[TerminalBufferMatch]> {
        let Some(key) = self.terminal_search_key() else {
            return Arc::from([]);
        };
        if let Some(view) = self
            .session
            .active_id()
            .and_then(|id| self.terminal.view.views.get(id))
            && let Some(result) = view.search_visible_result.as_ref()
        {
            let end = view.total_rows_for_ui().saturating_sub(view.scroll_offset);
            if view.search_visible_range
                == Some((end.saturating_sub(view.viewport_rows_for_ui()), end))
                && terminal_frame_search_result_is_current(result, &key, view.screen_revision)
            {
                return result
                    .viewport_highlights
                    .clone()
                    .or_else(|| result.matches.as_ref().ok().cloned())
                    .unwrap_or_default();
            }
        }
        self.terminal_buffer_matches().unwrap_or_default()
    }

    pub(in crate::features) fn terminal_buffer_matches(
        &self,
    ) -> Result<Arc<[TerminalBufferMatch]>, String> {
        self.terminal_buffer_search_result()
            .map(|result| result.matches.clone())
            .unwrap_or_else(|| Ok(Arc::from([])))
    }

    pub(in crate::features) fn terminal_buffer_occurrence_ranges(&self) -> Arc<[Range<usize>]> {
        self.terminal_buffer_search_result()
            .map(|result| result.occurrences.clone())
            .unwrap_or_else(|| Arc::from([]))
    }

    pub(in crate::features) fn terminal_buffer_search_complete(&self) -> bool {
        let Some(key) = self.terminal_search_key() else {
            return true;
        };
        self.session
            .active_id()
            .and_then(|session_id| self.terminal.view.views.get(session_id))
            .is_some_and(|view| {
                view.search_result.as_ref().is_some_and(|result| {
                    !result.partial
                        && terminal_frame_search_result_is_current(
                            result,
                            &key,
                            view.screen_revision,
                        )
                })
            })
    }

    pub(in crate::features) fn terminal_buffer_search_needs_wake(&self) -> bool {
        self.terminal.search.open
            && self.terminal_search_key().is_some()
            && self
                .session
                .active_id()
                .is_some_and(|session_id| self.terminal.view.views.contains_key(session_id))
            && !self.terminal_buffer_search_complete()
    }

    pub(in crate::features) fn terminal_buffer_search_truncated(&self) -> bool {
        self.terminal_buffer_search_result()
            .is_some_and(|result| result.truncated)
    }

    pub(in crate::features) fn terminal_selected_occurrence_matches_for_session(
        &self,
        session_id: &str,
    ) -> Result<TerminalSelectedOccurrenceMatches, String> {
        let Some(query) = self
            .terminal
            .selection
            .selected_occurrence
            .query
            .as_ref()
            .filter(|_| {
                self.terminal
                    .selection
                    .selected_occurrence
                    .session_id
                    .as_deref()
                    == Some(session_id)
            })
        else {
            return Ok(TerminalSelectedOccurrenceMatches::default());
        };
        let Some(view) = self.terminal.view.views.get(session_id) else {
            return Ok(TerminalSelectedOccurrenceMatches::default());
        };
        let key = TerminalFrameSearchKey {
            scope: None,
            query: query.clone(),
            case_sensitive: true,
            regex: false,
            whole_word: false,
            limit: 2000,
            request_generation: self.terminal.selection.selected_occurrence.generation,
        };
        let selection = self
            .terminal
            .selection
            .selection
            .filter(|_| self.terminal.selection.session_id.as_deref() == Some(session_id));
        current_selected_occurrence_matches(view, &key, selection)
    }

    pub(in crate::features) fn terminal_overview_markers_for_session(
        &self,
        session_id: &str,
    ) -> (Vec<TerminalOverviewMarker>, usize) {
        let selected_matches = self
            .terminal_selected_occurrence_matches_for_session(session_id)
            .unwrap_or_default();
        self.terminal_overview_markers_for_session_with_selected_matches(
            session_id,
            &selected_matches,
        )
    }

    pub(in crate::features) fn terminal_overview_markers_for_session_with_selected_matches(
        &self,
        session_id: &str,
        selected_matches: &TerminalSelectedOccurrenceMatches,
    ) -> (Vec<TerminalOverviewMarker>, usize) {
        let total_rows = self
            .terminal
            .view
            .views
            .get(session_id)
            .map(|view| view.total_rows_for_ui())
            .unwrap_or_else(|| self.terminal.view.screen.total_rows())
            .max(1);
        let mut markers = Vec::with_capacity(selected_matches.matches.len());
        markers.extend(
            selected_matches
                .iter()
                .map(|search_match| TerminalOverviewMarker {
                    absolute_line: search_match.line_index,
                    kind: TerminalOverviewMarkerKind::SelectedOccurrence,
                    command_block_id: None,
                }),
        );
        if self.settings.summary().terminal_show_command_blocks
            && let Some(view) = self.terminal.view.views.get(session_id)
        {
            let source_total_rows = view
                .frame_snapshot
                .as_ref()
                .map_or(total_rows, |snapshot| snapshot.total_rows);
            let focused_id = (self.terminal.note_navigation.session_id.as_deref()
                == Some(session_id))
            .then(|| {
                self.terminal
                    .note_navigation
                    .anchors
                    .get(self.terminal.note_navigation.focused_index)
                    .map(|anchor| anchor.id)
            })
            .flatten();
            markers.extend(
                view.command_blocks
                    .note_anchors()
                    .into_iter()
                    .filter_map(|anchor| {
                        (anchor.absolute_line < source_total_rows).then_some(
                            TerminalOverviewMarker {
                                absolute_line: anchor.absolute_line,
                                kind: if focused_id == Some(anchor.id) {
                                    TerminalOverviewMarkerKind::FocusedCommandNote
                                } else {
                                    TerminalOverviewMarkerKind::CommandNote
                                },
                                command_block_id: Some(anchor.id),
                            },
                        )
                    }),
            );
        }
        if self.session.active_id() == Some(session_id)
            && self.terminal.search.open
            && let Ok(matches) = self.terminal_buffer_matches()
        {
            let occurrences = self.terminal_buffer_occurrence_ranges();
            let active_index = self
                .terminal
                .search
                .active_index
                .min(occurrences.len().saturating_sub(1));
            let active_range = occurrences.get(active_index).cloned();
            for (index, m) in matches.iter().enumerate() {
                markers.push(TerminalOverviewMarker {
                    absolute_line: m.line_index,
                    kind: if active_range
                        .as_ref()
                        .is_some_and(|range| range.contains(&index))
                    {
                        TerminalOverviewMarkerKind::ActiveSearchMatch
                    } else {
                        TerminalOverviewMarkerKind::SearchMatch
                    },
                    command_block_id: None,
                });
            }
        }
        (markers, total_rows)
    }

    pub(in crate::features) fn terminal_overview_marker_key_for_session_with_selected_matches(
        &self,
        session_id: &str,
        selected_matches: &TerminalSelectedOccurrenceMatches,
    ) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        session_id.hash(&mut hasher);
        self.terminal
            .selection
            .selected_occurrence
            .generation
            .hash(&mut hasher);
        self.terminal
            .selection
            .selected_occurrence
            .session_id
            .as_deref()
            .hash(&mut hasher);
        self.terminal
            .selection
            .selected_occurrence
            .query
            .as_deref()
            .hash(&mut hasher);
        self.terminal.search.active_index.hash(&mut hasher);
        self.terminal.search.open.hash(&mut hasher);
        selected_matches.position_fingerprint.hash(&mut hasher);
        selected_matches.revision.hash(&mut hasher);
        selected_matches.selection.hash(&mut hasher);
        self.settings
            .summary()
            .terminal_show_command_blocks
            .hash(&mut hasher);
        self.terminal.note_navigation.session_id.hash(&mut hasher);
        self.terminal
            .note_navigation
            .focused_index
            .hash(&mut hasher);
        if let Some(view) = self.terminal.view.views.get(session_id) {
            view.command_blocks
                .note_anchor_fingerprint()
                .hash(&mut hasher);
        }
        let mut has_markers = !selected_matches.is_empty();
        if let Some(view) = self.terminal.view.views.get(session_id) {
            let active_buffer_search =
                self.session.active_id() == Some(session_id) && self.terminal.search.open;
            active_buffer_search.hash(&mut hasher);
            if active_buffer_search {
                let search_key = self.terminal_search_key();
                search_key.hash(&mut hasher);
                let search_result = search_key.as_ref().and_then(|key| {
                    let complete = view.search_result.as_ref().filter(|result| {
                        terminal_frame_search_result_is_current(result, key, view.screen_revision)
                    });
                    complete.or_else(|| {
                        let end = view.total_rows_for_ui().saturating_sub(view.scroll_offset);
                        let start = end.saturating_sub(view.viewport_rows_for_ui());
                        (start, end).hash(&mut hasher);
                        view.search_visible_result.as_ref().filter(|result| {
                            terminal_frame_search_result_is_current(
                                result,
                                key,
                                view.screen_revision,
                            ) && view.search_visible_range == Some((start, end))
                        })
                    })
                });
                let search_is_current = search_result.is_some();
                search_is_current.hash(&mut hasher);
                if let Some(result) = search_result {
                    result.key.hash(&mut hasher);
                    result.revision.hash(&mut hasher);
                    result.position_fingerprint.hash(&mut hasher);
                    let non_empty = result
                        .matches
                        .as_ref()
                        .is_ok_and(|matches| !matches.is_empty());
                    non_empty.hash(&mut hasher);
                    has_markers |= non_empty;
                }
            }
            if has_markers {
                view.total_rows_for_ui().hash(&mut hasher);
            } else {
                0usize.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    pub(in crate::features) fn terminal_search_hit_visible(&self, line: usize) -> bool {
        let Some(view) = self
            .session
            .active_id()
            .and_then(|id| self.terminal.view.views.get(id))
        else {
            return false;
        };
        let rows = view.viewport_rows_for_ui();
        if let Some(snapshot) = &view.frame_snapshot {
            if let Some(index) = &snapshot.display_rows {
                let top = index.top(view.scroll_offset, rows);
                return !index.hidden(line) && (top..top + rows).contains(&index.display_row(line));
            }
            if let Some(index) = &snapshot.logical_lines {
                let (offset, max) = index.scroll_metrics(view.scroll_offset, rows);
                let top = max.saturating_sub(offset);
                return (top..top + rows).contains(&index.logical_row(line));
            }
        }
        let bottom = view.total_rows_for_ui().saturating_sub(view.scroll_offset);
        (bottom.saturating_sub(rows)..bottom).contains(&line)
    }

    /// Ensure the absolute buffer line is visible by adjusting scroll_offset.
    pub(in crate::features) fn reveal_terminal_absolute_line(
        &mut self,
        abs_line: usize,
        cx: &mut Context<Self>,
    ) {
        self.reveal_terminal_absolute_line_with_policy(
            abs_line,
            CommandBlockRevealPolicy::ExpandContainingFold,
            cx,
        );
    }

    pub(in crate::features) fn reveal_terminal_absolute_line_with_policy(
        &mut self,
        abs_line: usize,
        policy: CommandBlockRevealPolicy,
        cx: &mut Context<Self>,
    ) {
        if let Some(session_id) = self.session.active_id_owned() {
            let hidden = (policy == CommandBlockRevealPolicy::ExpandContainingFold)
                .then(|| {
                    self.terminal.view.views.get(&session_id).and_then(|view| {
                        let snapshot = view.frame_snapshot.as_ref()?;
                        let blocks = &snapshot.command_blocks;
                        let i = blocks.partition_point(|block| block.rows.start <= abs_line);
                        let block = blocks.get(i.checked_sub(1)?)?;
                        (block.output.contains(&abs_line)
                            && view.command_blocks.collapsed.contains(&block.id))
                        .then_some(block.id)
                    })
                })
                .flatten();
            if let Some(id) = hidden {
                self.terminal_command_block_action(
                    &session_id,
                    crate::models::terminal::command_blocks::CommandBlockAction::Toggle(id),
                    cx,
                );
            }
            let target_offset = if let Some(view) = self.terminal.view.views.get_mut(&session_id) {
                let updated_display_rows =
                    if hidden.is_some() && !view.command_blocks.collapsed.is_empty() {
                        view.frame_snapshot.as_ref().map(|snapshot| {
                            let source_start =
                                crate::models::terminal::command_blocks::snapshot_source_start(
                                    snapshot,
                                );
                            let cursor = source_start.saturating_add(snapshot.cursor.row);
                            nyaterm_terminal::display_rows::TerminalDisplayRows::new(
                                snapshot.history.scrollback_len + snapshot.viewport_rows,
                                snapshot.logical_lines.clone(),
                                &snapshot.command_blocks,
                                &view.command_blocks.collapsed,
                                cursor,
                            )
                        })
                    } else {
                        None
                    };
                let use_snapshot_display_rows = hidden.is_none();
                let offset = terminal_scroll_offset_for_absolute_line(
                    view.frame_snapshot.as_deref(),
                    updated_display_rows.as_ref(),
                    use_snapshot_display_rows,
                    view.total_rows_for_ui(),
                    view.viewport_rows_for_ui(),
                    view.scrollback_len_for_ui(),
                    abs_line,
                );
                let needs_snapshot = offset > 0 && !view.scrollback_snapshots.contains_key(&offset);
                view.scroll_offset = offset;
                self.clear_terminal_scroll_residual_for_session(Some(&session_id));
                needs_snapshot.then_some(offset)
            } else {
                None
            };
            if let Some(offset) = target_offset {
                self.request_terminal_frame_snapshot_for_user_scroll(&session_id, offset);
            }
            self.notify_terminal_scroll_after_state_change(Some(session_id.as_str()), cx);
        } else {
            let total = self.terminal.view.screen.total_rows().max(1);
            let rows = self
                .terminal_snapshot_for_session(None, 0)
                .row_count()
                .max(1);
            let max_start = total.saturating_sub(rows);
            let start = abs_line.min(max_start);
            let offset = total.saturating_sub(start + rows);
            self.terminal.view.scroll_offset =
                offset.min(self.terminal.view.screen.scrollback_len());
            self.clear_terminal_scroll_residual_for_session(None);
            cx.notify();
        }
    }

    /// Deliver recording-writer replies as they arrive.
    pub(in crate::features) fn start_recording_event_drain(&mut self, cx: &mut Context<Self>) {
        let Some(mut rx) = self.recording.take_event_receiver() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.next().await {
                if this
                    .update(cx, |this, cx| {
                        if this.apply_recording_write_event(event) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Apply one writer reply, reporting whether the UI needs a repaint.
    pub(in crate::features) fn apply_recording_write_event(
        &mut self,
        event: RecordingWriteEvent,
    ) -> bool {
        match event {
            RecordingWriteEvent::Status(status) => {
                let state = status.state;
                let previous_state = self
                    .recording
                    .status(&status.session_id)
                    .map(|status| status.state);
                let last_error = status.last_error.clone();
                self.recording.apply_status(status);
                match state {
                    nyaterm_recording::recording::RecordingStatusState::Degraded
                        if previous_state != Some(state) =>
                    {
                        self.shell.set_status(format!(
                            "{}: {}",
                            t!("recording.degraded"),
                            last_error.unwrap_or_else(|| t!("recording.degraded").to_string())
                        ));
                    }
                    nyaterm_recording::recording::RecordingStatusState::Failed
                        if previous_state != Some(state) =>
                    {
                        self.shell.set_status(format!(
                            "{}: {}",
                            t!("recording.failed"),
                            last_error.unwrap_or_else(|| t!("recording.failed").to_string())
                        ));
                    }
                    nyaterm_recording::recording::RecordingStatusState::Starting
                    | nyaterm_recording::recording::RecordingStatusState::Recording
                    | nyaterm_recording::recording::RecordingStatusState::Stopping
                    | nyaterm_recording::recording::RecordingStatusState::Degraded
                    | nyaterm_recording::recording::RecordingStatusState::Failed => {}
                }
                true
            }
            RecordingWriteEvent::PendingStatus { .. } => false,
            RecordingWriteEvent::ShutdownError(error) => {
                self.shell
                    .set_status(format!("{}: {error}", t!("recording.failed")));
                true
            }
            RecordingWriteEvent::StatusRemoved { session_id } => {
                self.recording.remove_status(&session_id);
                self.recording.mark_library_dirty();
                true
            }
        }
    }

    pub(in crate::features) fn navigate_terminal_search(
        &mut self,
        direction: isize,
        cx: &mut Context<Self>,
    ) {
        self.terminal.search.initial_anchor = None;
        let note_matches = (self.terminal.search.mode == TerminalSearchMode::Notes)
            .then(|| self.terminal_note_search_matches().unwrap_or_default());
        let count = note_matches
            .as_ref()
            .map_or_else(|| self.terminal_buffer_occurrence_ranges().len(), Vec::len);
        if count == 0 {
            self.terminal.search.active_index = 0;
            self.notify_active_terminal_surface(cx);
            cx.notify();
            return;
        }
        let index = terminal_search_next_index(self.terminal.search.active_index, direction, count);
        self.terminal.search.active_index = index;
        if let Some(notes) = note_matches {
            if let Some(session_id) = self.session.active_id_owned() {
                self.reveal_terminal_note_block_for_session(&session_id, notes[index], cx);
            }
        } else if let Ok(matches) = self.terminal_buffer_matches()
            && let Some(range) = self.terminal_buffer_occurrence_ranges().get(index)
            && let Some(m) = matches.get(range.start)
        {
            self.reveal_terminal_absolute_line(m.line_index, cx);
        }
        self.shell.set_status(
            t!(
                "terminalCtx.searchMatchStatus",
                current = self.terminal.search.active_index + 1,
                total = count
            )
            .to_string(),
        );
        self.notify_active_terminal_surface(cx);
        cx.notify();
    }

    pub(in crate::features) fn reveal_terminal_note_block_for_session(
        &mut self,
        session_id: &str,
        id: CommandBlockId,
        cx: &mut Context<Self>,
    ) {
        let line = {
            let Some(view) = self.terminal.view.views.get_mut(session_id) else {
                return;
            };
            let line = view
                .frame_snapshot
                .as_ref()
                .and_then(|snapshot| {
                    snapshot
                        .command_blocks
                        .binary_search_by_key(&id, |block| block.id)
                        .ok()
                        .map(|index| snapshot.command_blocks[index].rows.start)
                })
                .or_else(|| view.command_blocks.known_start(id));
            let Some(line) = line else {
                return;
            };
            view.command_blocks.selected = Some(id);
            line
        };
        if self.session.active_id() == Some(session_id) {
            self.reveal_terminal_absolute_line_with_policy(
                line,
                CommandBlockRevealPolicy::KeepFoldState,
                cx,
            );
        } else if let Some(view) = self.terminal.view.views.get_mut(session_id) {
            let offset = terminal_scroll_offset_for_absolute_line(
                view.frame_snapshot.as_deref(),
                None,
                true,
                view.total_rows_for_ui(),
                view.viewport_rows_for_ui(),
                view.scrollback_len_for_ui(),
                line,
            );
            let needs_snapshot = offset > 0 && !view.scrollback_snapshots.contains_key(&offset);
            view.scroll_offset = offset;
            self.clear_terminal_scroll_residual_for_session(Some(session_id));
            if needs_snapshot {
                self.request_terminal_frame_snapshot_for_user_scroll(session_id, offset);
            }
            self.notify_terminal_scroll_after_state_change(Some(session_id), cx);
        }
    }

    pub(in crate::features) fn jump_to_terminal_note(
        &mut self,
        session_id: &str,
        id: CommandBlockId,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminal.view.views.get(session_id) else {
            return;
        };
        if view.command_blocks.note(id).is_none() {
            return;
        }
        self.reveal_terminal_note_block_for_session(session_id, id, cx);
        self.notify_terminal_surface_only(Some(session_id), cx);
    }

    pub(in crate::features) fn set_terminal_note_marker_hover(
        &mut self,
        session_id: &str,
        marker: Option<(CommandBlockId, usize)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let next = marker.and_then(|(id, y_px)| {
            self.terminal
                .view
                .views
                .get(session_id)
                .and_then(|view| view.command_blocks.note(id))
                .map(|_| TerminalNoteMarkerHover {
                    session_id: session_id.to_owned(),
                    id,
                    y_px,
                })
        });
        if self.terminal.note_navigation.hover != next {
            self.terminal.note_navigation.hover = next;
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(in crate::features) fn focus_terminal_command_notes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session_id) = self.session.active_id_owned() else {
            return false;
        };
        let anchors = self
            .terminal
            .view
            .views
            .get(&session_id)
            .map(|view| view.command_blocks.note_anchors())
            .unwrap_or_default();
        if anchors.is_empty() {
            self.shell
                .set_status(t!("terminalCtx.noCommandNotes").to_string());
            cx.notify();
            return false;
        }
        self.terminal.note_navigation.session_id = Some(session_id);
        self.terminal.note_navigation.anchors = anchors;
        self.terminal.note_navigation.focused_index = 0;
        window.focus(&self.terminal.input.focus, cx);
        self.notify_active_terminal_surface(cx);
        cx.notify();
        true
    }

    pub(in crate::features) fn handle_terminal_command_note_keystroke(
        &mut self,
        keystroke: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session_id) = self.terminal.note_navigation.session_id.clone() else {
            return false;
        };
        if self.session.active_id() != Some(session_id.as_str()) {
            self.terminal.note_navigation = Default::default();
            return false;
        }
        let key = keystroke.key.as_str();
        if keystroke.modifiers.control
            || keystroke.modifiers.alt
            || keystroke.modifiers.platform
            || keystroke.modifiers.function
        {
            return false;
        }
        match key {
            "escape" => {
                self.terminal.note_navigation = Default::default();
                self.notify_active_terminal_surface(cx);
                cx.notify();
            }
            "up" | "down" => {
                let count = self.terminal.note_navigation.anchors.len();
                if count == 0 {
                    self.terminal.note_navigation = Default::default();
                } else if key == "up" {
                    self.terminal.note_navigation.focused_index =
                        (self.terminal.note_navigation.focused_index + count - 1) % count;
                } else {
                    self.terminal.note_navigation.focused_index =
                        (self.terminal.note_navigation.focused_index + 1) % count;
                }
                self.notify_active_terminal_surface(cx);
                cx.notify();
            }
            "enter" => {
                if let Some(anchor) = self
                    .terminal
                    .note_navigation
                    .anchors
                    .get(self.terminal.note_navigation.focused_index)
                    .cloned()
                {
                    self.jump_to_terminal_note(&session_id, anchor.id, cx);
                }
            }
            _ => return false,
        }
        true
    }

    pub(in crate::features) fn handle_terminal_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return false;
        }

        match keystroke.key.as_str() {
            "escape" => self.close_terminal_search(window, cx),
            "enter" => {
                if keystroke.modifiers.shift {
                    self.navigate_terminal_search(-1, cx);
                } else {
                    self.navigate_terminal_search(1, cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// Apply an edit from the active sessions filter box.
    pub(in crate::features) fn apply_active_sessions_search(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.session.set_active_search_draft(text);
        cx.notify();
    }
}

pub(in crate::features) fn terminal_scroll_offset_for_absolute_line(
    snapshot: Option<&nyaterm_terminal::TerminalSnapshot>,
    display_rows_override: Option<&nyaterm_terminal::display_rows::TerminalDisplayRows>,
    use_snapshot_display_rows: bool,
    total_rows: usize,
    viewport_rows: usize,
    scrollback_len: usize,
    abs_line: usize,
) -> usize {
    let display_rows = display_rows_override.or_else(|| {
        use_snapshot_display_rows
            .then(|| snapshot.and_then(|snapshot| snapshot.display_rows.as_deref()))
            .flatten()
    });
    if let Some(index) = display_rows {
        let max_top = index.rows().saturating_sub(viewport_rows);
        let target_top = index.display_row(abs_line).min(max_top);
        let display_offset = max_top.saturating_sub(target_top);
        return index
            .physical_offset(display_offset, viewport_rows)
            .min(scrollback_len);
    }
    if let Some(index) = snapshot.and_then(|snapshot| snapshot.logical_lines.as_deref()) {
        let max_top = index.logical_rows().saturating_sub(viewport_rows);
        let target_top = index.logical_row(abs_line).min(max_top);
        let logical_offset = max_top.saturating_sub(target_top);
        return index
            .physical_offset_for_logical_offset(logical_offset, viewport_rows)
            .min(scrollback_len);
    }
    let max_start = total_rows.saturating_sub(viewport_rows);
    let start = abs_line.min(max_start);
    max_start.saturating_sub(start).min(scrollback_len)
}

fn terminal_search_next_index(current: usize, direction: isize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let candidate = current.min(count - 1) as isize + direction;
    candidate.rem_euclid(count as isize) as usize
}

fn selected_occurrence_is_original(
    search_match: &TerminalBufferMatch,
    selection: Option<TerminalSelection>,
) -> bool {
    selection.is_some_and(|selection| {
        selection
            .cols_for_absolute_line(search_match.line_index)
            .is_some_and(|(start, end)| {
                search_match.start_col >= start && search_match.end_col <= end
            })
    })
}

fn current_selected_occurrence_matches(
    view: &crate::models::TerminalViewState,
    key: &TerminalFrameSearchKey,
    selection: Option<TerminalSelection>,
) -> Result<TerminalSelectedOccurrenceMatches, String> {
    let selection = selection.map(|selection| {
        view.frame_snapshot
            .iter()
            .chain(view.scrollback_snapshots.values())
            .find_map(|snapshot| selection.expanded_for_snapshot(snapshot))
            .unwrap_or(selection)
    });
    // The visible result provides immediate feedback. Once the full-buffer
    // result arrives it is authoritative for both decorations and the ruler.
    let result = view
        .selected_occurrence_result
        .as_ref()
        .filter(|result| terminal_frame_search_result_is_current(result, key, view.screen_revision))
        .or_else(|| {
            view.selected_occurrence_visible_result
                .as_ref()
                .filter(|result| {
                    terminal_frame_search_result_is_current(result, key, view.screen_revision)
                })
        });
    result
        .map(|result| {
            result
                .matches
                .clone()
                .map(|matches| TerminalSelectedOccurrenceMatches {
                    matches,
                    selection,
                    position_fingerprint: result.position_fingerprint,
                    revision: result.revision,
                })
        })
        .unwrap_or_else(|| Ok(TerminalSelectedOccurrenceMatches::default()))
}

#[cfg(test)]
mod tests {
    use super::{
        TerminalSelectedOccurrenceMatches, current_selected_occurrence_matches,
        terminal_matches_in_absolute_range, terminal_search_index_for_position,
        terminal_search_next_index,
    };
    use crate::features::terminal::terminal_surface::{
        TerminalDecorationSources, TerminalOverviewMarker, TerminalOverviewMarkerKind,
        build_terminal_line_decorations, terminal_snapshot_absolute_range,
    };
    use crate::models::{
        TerminalBufferCellPos, TerminalFrameSearchKey, TerminalFrameSearchResult,
        TerminalSelection, TerminalViewState,
    };
    use crate::terminal::TerminalBufferMatch;
    use std::collections::HashMap;

    #[gpui::test]
    fn note_search_navigates_retained_commands_without_expanding_them(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use nyaterm_terminal::TerminalScreen;
        use std::sync::Arc;

        let dir = TestConfigDir::new("nyaterm-command-note-search");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, dir.path(), "s1");
        app.update(cx, |app, cx| {
            let mut screen = TerminalScreen::new(80, 6);
            let command = b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07";
            screen.advance(command);
            screen.advance(b"\r\n\r\n\r\n\r\n\r\n\r\n");
            screen.advance(command);
            screen.advance(b"$ ");
            let blocks = screen.snapshot().command_blocks;
            let (first, second) = (blocks[0].id, blocks[1].id);
            screen.set_collapsed_commands([first, second].into());
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.frame_snapshot = Some(Arc::new(screen.viewport_snapshot(0)));
            view.command_blocks
                .observe_snapshot(view.frame_snapshot.as_ref().unwrap());
            view.command_blocks.collapsed = [first, second].into();
            view.command_blocks.set_note(second, "Release 2");
            view.command_blocks.set_note(first, "release release 1");
            let max = view.scrollback_len_for_ui();
            assert!(max > 0);
            app.terminal.search.open = true;
            app.terminal.search.query = "release".into();
            app.toggle_terminal_note_search(cx);
            assert!(app.terminal_search_key().is_none());
            assert_eq!(app.terminal_note_search_matches().unwrap(), [first, second]);
            let view = &app.terminal.view.views["s1"];
            assert_eq!(view.command_blocks.selected, Some(first));
            assert!(view.scroll_offset <= max);
            app.navigate_terminal_search(1, cx);
            let view = &app.terminal.view.views["s1"];
            assert_eq!(view.command_blocks.selected, Some(second));
            assert_eq!(view.scroll_offset, 0);
            assert_eq!(view.command_blocks.collapsed.len(), 2);
            app.navigate_terminal_search(-1, cx);
            let view = &app.terminal.view.views["s1"];
            assert_eq!(view.command_blocks.selected, Some(first));
            assert!(view.scroll_offset <= max);

            app.terminal.search.whole_word = true;
            app.terminal.search.case_sensitive = true;
            app.apply_terminal_search_query("Release".into(), cx);
            assert_eq!(app.terminal_note_search_matches().unwrap(), [second]);
            app.apply_terminal_search_query("Rele".into(), cx);
            assert!(app.terminal_note_search_matches().unwrap().is_empty());
            app.terminal.search.regex = true;
            app.apply_terminal_search_query("[".into(), cx);
            assert!(app.terminal_note_search_matches().is_err());
            app.apply_terminal_search_query("release.*1".into(), cx);
            assert_eq!(app.terminal_note_search_matches().unwrap(), [first]);
            app.toggle_terminal_note_search(cx);
            assert_eq!(app.terminal_search_key().unwrap().query, "release.*1");
        });
    }

    #[gpui::test]
    fn jump_to_terminal_note_scrolls_to_exact_block_with_scrollback_folds_and_no_wrap(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use nyaterm_terminal::TerminalScreen;
        use std::sync::Arc;

        for no_wrap in [false, true] {
            let dir = TestConfigDir::new(if no_wrap {
                "nyaterm-note-jump-nowrap"
            } else {
                "nyaterm-note-jump-wrap"
            });
            let _cleanup = TestAppCleanup::new(cx);
            cx.update(nyaterm_ui::init_components);
            let app = app_with_visible_local_session(cx, dir.path(), "s1");
            app.update(cx, |app, cx| {
                let mut screen = TerminalScreen::new(20, 6);
                screen.set_logical_line_snapshots(no_wrap);
                screen.advance(&b"intro line\r\n".repeat(8));
                screen.advance(
                    b"$ \x1b]133;B\x07cmd1\r\n\x1b]133;C\x07out1a\r\nout1b\r\nout1c\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
                );
                screen.advance(&b"middle filler line\r\n".repeat(12));
                screen.advance(
                    b"$ \x1b]133;B\x07cmd2\r\n\x1b]133;C\x07out2a\r\nout2b\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
                );
                screen.advance(&b"tail output line\r\n".repeat(10));
                screen.advance(b"$ ");
                let all_blocks = screen.snapshot().command_blocks;
                let (first, second) = (all_blocks[0].id, all_blocks[1].id);
                let (first_start, second_start) = (all_blocks[0].rows.start, all_blocks[1].rows.start);
                screen.set_collapsed_commands([first, second].into());
                let snapshot = Arc::new(screen.viewport_snapshot(0));

                let view = app.terminal.view.views.get_mut("s1").unwrap();
                view.screen = screen;
                view.frame_snapshot = Some(snapshot.clone());
                view.command_blocks.collapsed = [first, second].into();
                view.command_blocks.set_note(first, "first note");
                view.command_blocks.set_note(second, "second note");
                view.command_blocks.sync_snapshot(&snapshot);
                view.scroll_offset = 0;

                app.jump_to_terminal_note("s1", first, cx);
                let view = &app.terminal.view.views["s1"];
                assert!(
                    view.scroll_offset > 0,
                    "no_wrap={no_wrap}: jumping to early note must not stay at bottom"
                );
                let index = snapshot.display_rows.as_ref().unwrap();
                assert_eq!(
                    index.top(view.scroll_offset, snapshot.viewport_rows),
                    index.display_row(first_start),
                    "no_wrap={no_wrap}: viewport top must align to first block display row"
                );

                app.jump_to_terminal_note("s1", second, cx);
                let view = &app.terminal.view.views["s1"];
                assert!(
                    view.scroll_offset > 0,
                    "no_wrap={no_wrap}: jumping to middle note must not jump to bottom"
                );
                assert_eq!(
                    index.top(view.scroll_offset, snapshot.viewport_rows),
                    index.display_row(second_start),
                    "no_wrap={no_wrap}: viewport top must align to second block display row"
                );
                assert_eq!(view.command_blocks.collapsed.len(), 2);
            });
        }
    }

    #[gpui::test]
    fn command_notes_panel_renders_inside_terminal_occludes_events_and_jumps_accurately(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        use gpui::{
            AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
            MouseButton, ParentElement as _, Render, ScrollDelta, ScrollEvent, ScrollSource,
            StatefulInteractiveElement as _, Styled as _, TouchPhase, Window, div, point, px,
        };
        use nyaterm_terminal::TerminalScreen;

        use crate::features::NyaTermApp;
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};

        struct PanelHost {
            app: Entity<NyaTermApp>,
            background_clicks: Arc<AtomicUsize>,
            background_scrolls: Arc<AtomicUsize>,
        }

        impl Render for PanelHost {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let clicks = self.background_clicks.clone();
                let scrolls = self.background_scrolls.clone();
                let canvas = self.app.update(cx, |app, cx| {
                    app.terminal_canvas_for("s1".into(), cx).into_any_element()
                });
                div()
                    .id("command-notes-test-host")
                    .size_full()
                    .flex()
                    .on_click(move |_, _, _| {
                        clicks.fetch_add(1, Ordering::SeqCst);
                    })
                    .on_scroll(move |_, _, _| {
                        scrolls.fetch_add(1, Ordering::SeqCst);
                    })
                    .child(canvas)
            }
        }

        let dir = TestConfigDir::new("nyaterm-command-notes-panel-ui");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, dir.path(), "s1");

        let (first_id, expected_first_offset) = app.update(cx, |app, _| {
            let mut screen = TerminalScreen::new(80, 12);
            screen.advance(
                b"$ \x1b]133;B\x07docker ps -a\r\n\x1b]133;C\x07row1\r\nrow2\r\nrow3\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
            );
            let first_snapshot = screen.viewport_snapshot(0);
            let first_id = first_snapshot.command_blocks[0].id;
            screen.advance(&b"filler output\r\n".repeat(90));
            screen.advance(
                b"$ \x1b]133;B\x07uname -a\r\n\x1b]133;C\x07Linux\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
            );
            let blocks = screen.snapshot().command_blocks;
            let second_id = blocks[1].id;
            screen.set_collapsed_commands([first_id].into());
            let current = Arc::new(screen.viewport_snapshot(0));

            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen = screen;
            view.command_blocks.collapsed = [first_id].into();
            view.command_blocks.set_note(first_id, "first docker note");
            view.command_blocks.observe_block(first_id, &first_snapshot);
            view.command_blocks.set_note(second_id, "second uname note");
            view.command_blocks.observe_block(second_id, &current);
            view.command_blocks.sync_snapshot(&current);
            view.frame_snapshot = Some(current.clone());
            view.scroll_offset = 0;
            view.grid_resize_pending = false;

            (first_id, current.command_blocks[0].rows.start)
        });

        let background_clicks = Arc::new(AtomicUsize::new(0));
        let background_scrolls = Arc::new(AtomicUsize::new(0));
        let (_, ref mut vcx) = cx.add_window_view({
            let app = app.clone();
            let background_clicks = background_clicks.clone();
            let background_scrolls = background_scrolls.clone();
            move |window, cx| {
                let host = cx.new(|_| PanelHost {
                    app,
                    background_clicks,
                    background_scrolls,
                });
                nyaterm_ui::nya_root(host, window, cx)
            }
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });

        let trigger_bounds = vcx
            .debug_bounds("terminal-command-notes-trigger")
            .expect("trigger pill should render when notes exist");
        let canvas_bounds = vcx
            .debug_bounds("terminal-canvas-s1")
            .expect("terminal canvas should render");
        assert!(canvas_bounds.contains(&trigger_bounds.center()));

        vcx.simulate_click(trigger_bounds.center(), Modifiers::none());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });

        let panel_bounds = vcx
            .debug_bounds("terminal-command-notes-panel")
            .expect("command notes panel should open inside terminal");
        assert!(f32::from(panel_bounds.size.width) <= 302.0);
        assert!(f32::from(panel_bounds.size.height) < 220.0);
        assert!(
            panel_bounds.left() >= canvas_bounds.left()
                && panel_bounds.right() <= canvas_bounds.right()
                && panel_bounds.top() >= canvas_bounds.top(),
            "panel {panel_bounds:?} must stay inside terminal canvas {canvas_bounds:?}"
        );

        // Pointer and scroll events over the panel header must not bleed through.
        let header_point = point(panel_bounds.left() + px(40.), panel_bounds.top() + px(14.));
        vcx.simulate_mouse_move(header_point, None, Modifiers::none());
        vcx.simulate_click(header_point, Modifiers::none());
        vcx.simulate_mouse_down(header_point, MouseButton::Right, Modifiers::none());
        vcx.simulate_mouse_up(header_point, MouseButton::Right, Modifiers::none());
        vcx.simulate_event(ScrollEvent {
            position: header_point,
            delta: ScrollDelta::Lines(point(0., 3.)),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        vcx.run_until_parked();

        assert_eq!(background_clicks.load(Ordering::SeqCst), 0);
        assert_eq!(background_scrolls.load(Ordering::SeqCst), 0);
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert!(app.terminal.selection.selection.is_none());
            assert_eq!(app.terminal.view.views["s1"].scroll_offset, 0);
        });

        // Verify entries contain preserved command preview, then click row 0 directly.
        let expected_offset = vcx.update(|_, cx| {
            app.update(cx, |app, _| {
                let entries = app.terminal_command_notes_panel_entries();
                assert_eq!(entries.len(), 2);
                assert!(
                    entries[0]
                        .details
                        .as_ref()
                        .is_some_and(|d| d.command_preview.contains("docker ps -a")),
                    "expected preserved command preview, got {:?}",
                    entries[0].details
                );
                let view = &app.terminal.view.views["s1"];
                let expected = super::terminal_scroll_offset_for_absolute_line(
                    view.frame_snapshot.as_deref(),
                    None,
                    true,
                    view.total_rows_for_ui(),
                    view.viewport_rows_for_ui(),
                    view.scrollback_len_for_ui(),
                    expected_first_offset,
                );
                assert!(
                    expected > 0,
                    "first block must be in scrollback after layout"
                );
                expected
            })
        });
        let row0_bounds = vcx
            .debug_bounds("terminal-command-note-row-idx-0")
            .expect("first note row should be rendered");
        vcx.simulate_click(
            point(row0_bounds.left() + px(24.), row0_bounds.center().y),
            Modifiers::none(),
        );
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let view = &app.read(cx).terminal.view.views["s1"];
            assert_eq!(view.command_blocks.selected, Some(first_id));
            assert_eq!(view.scroll_offset, expected_offset);
        });

        // Escape closes the panel and restores terminal input focus.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let app = app.read(cx);
            assert!(!app.terminal.command_notes_panel.open);
            assert!(app.terminal.input_focus().is_focused(window));
        });
    }

    #[test]
    fn terminal_search_keyboard_navigates_without_restarting_and_restores_focus() {
        use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
        use gpui::{
            AppContext as _, InteractiveElement as _, IntoElement, ParentElement as _, Render,
            Styled as _,
        };
        struct FindWindow(gpui::Entity<NyaTermApp>);
        impl Render for FindWindow {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                self.0.update(cx, |app, cx| {
                    let root = gpui::div()
                        .size_full()
                        .track_focus(app.terminal.input_focus());
                    if app.terminal.search.open {
                        root.child(app.terminal_search_bar(cx))
                    } else {
                        root
                    }
                })
            }
        }
        let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-terminal-find-focus");
        let mut cx = gpui::TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
        let (_, ref mut window) = cx.add_window_view(|window, cx| {
            let content = cx.new(|_| FindWindow(app.clone()));
            nyaterm_ui::nya_root(content, window, cx)
        });
        window.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.terminal.search.query = "old".into();
                app.open_terminal_search(window, cx);
            })
        });
        window.simulate_keystrokes("n");
        window.update(|_, cx| assert_eq!(app.read(cx).terminal.search.query, "n"));
        let (key, search_focus) = window.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.terminal.search.refresh_task = None;
                let key = app.terminal_search_key().unwrap();
                let view = app.terminal.view.views.get_mut("s1").unwrap();
                let mut result = TerminalFrameSearchResult::new(
                    key.clone(),
                    view.screen_revision,
                    Ok((0..3)
                        .map(|index| TerminalBufferMatch {
                            line_index: 0,
                            start_col: index * 2,
                            end_col: index * 2 + 1,
                        })
                        .collect()),
                );
                result.occurrences = vec![0..1, 1..2, 2..3].into();
                view.search_result = Some(result);
                let field = app.text_input("terminal.search.query", "n", Default::default(), cx);
                cx.notify();
                (key, field.read(cx).component_focus_handle(cx))
            })
        });
        for (keystroke, expected_index) in [
            ("enter", 1),
            ("enter", 2),
            ("enter", 0),
            ("shift-enter", 2),
            ("shift-enter", 1),
        ] {
            window.simulate_keystrokes(keystroke);
            window.update(|window, cx| {
                let app = app.read(cx);
                assert_eq!(
                    app.terminal.search.active_index, expected_index,
                    "{keystroke}"
                );
                assert_eq!(app.terminal_search_key().as_ref(), Some(&key));
                assert!(search_focus.is_focused(window));
            });
        }
        window.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.toggle_terminal_search_selection(cx);
                assert!(app.terminal.search.scope.is_none());
                app.terminal.selection.session_id = Some("s1".into());
                app.terminal.selection.selection = Some(TerminalSelection::from_range(
                    TerminalBufferCellPos::new(0, 2),
                    TerminalBufferCellPos::new(0, 4),
                ));
                app.toggle_terminal_search_selection(cx);
                let locked = app.terminal_search_key().unwrap().scope.unwrap();
                app.terminal.selection.selection = None;
                assert_eq!(app.terminal_search_key().unwrap().scope, Some(locked));
                app.toggle_terminal_search_selection(cx);
                assert!(app.terminal.search.scope.is_none());
            });
        });
        window.simulate_keystrokes("tab");
        window.update(|_, cx| assert!(app.read(cx).terminal.search.open));
        window.simulate_keystrokes("escape");
        window.update(|window, cx| {
            assert!(!app.read(cx).terminal.search.open);
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
    }

    #[test]
    fn search_navigation_always_wraps_in_both_directions() {
        assert_eq!(terminal_search_next_index(2, 1, 3), 0);
        assert_eq!(terminal_search_next_index(0, -1, 3), 2);
        assert_eq!(terminal_search_next_index(1, 1, 3), 2);
        assert_eq!(terminal_search_next_index(8, -1, 3), 1);
        assert_eq!(terminal_search_next_index(0, 1, 1), 0);
        assert_eq!(terminal_search_next_index(0, -1, 1), 0);
        assert_eq!(terminal_search_next_index(0, 1, 0), 0);
    }

    #[test]
    fn full_search_preserves_visible_active_match_position() {
        let matches = vec![
            TerminalBufferMatch {
                line_index: 1,
                start_col: 0,
                end_col: 3,
            },
            TerminalBufferMatch {
                line_index: 5,
                start_col: 3,
                end_col: 5,
            },
            TerminalBufferMatch {
                line_index: 6,
                start_col: 0,
                end_col: 2,
            },
            TerminalBufferMatch {
                line_index: 9,
                start_col: 0,
                end_col: 3,
            },
        ];
        let occurrences = vec![0..1, 1..3, 3..4];
        assert_eq!(
            terminal_search_index_for_position(&matches, &occurrences, (5, 3)),
            1
        );
        assert_eq!(
            terminal_search_index_for_position(&matches, &occurrences, (7, 0)),
            2
        );
    }

    #[test]
    fn selected_occurrence_filter_excludes_the_original_selection_only() {
        let selection = TerminalSelection::from_range(
            TerminalBufferCellPos::new(4, 2),
            TerminalBufferCellPos::new(4, 8),
        );
        let matches = vec![
            TerminalBufferMatch {
                line_index: 4,
                start_col: 2,
                end_col: 9,
            },
            TerminalBufferMatch {
                line_index: 4,
                start_col: 20,
                end_col: 27,
            },
            TerminalBufferMatch {
                line_index: 5,
                start_col: 2,
                end_col: 9,
            },
        ];

        let filtered = TerminalSelectedOccurrenceMatches {
            matches: matches.into(),
            selection: Some(selection),
            position_fingerprint: 0,
            revision: 0,
        }
        .iter()
        .cloned()
        .collect::<Vec<_>>();
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].line_index, 4);
        assert_eq!(filtered[1].line_index, 5);
    }

    #[test]
    fn selected_occurrence_promotes_visible_result_to_full_buffer_result() {
        let key = TerminalFrameSearchKey {
            scope: None,
            query: "address".to_string(),
            case_sensitive: true,
            regex: false,
            whole_word: false,
            limit: 2000,
            request_generation: 3,
        };
        let mut view = TerminalViewState::new();
        view.screen_revision = 7;
        view.selected_occurrence_visible_result = Some(TerminalFrameSearchResult::new(
            key.clone(),
            7,
            Ok(vec![TerminalBufferMatch {
                line_index: 2,
                start_col: 5,
                end_col: 12,
            }]),
        ));

        assert_eq!(
            current_selected_occurrence_matches(&view, &key, None)
                .unwrap()
                .iter()
                .count(),
            1
        );

        view.selected_occurrence_result = Some(TerminalFrameSearchResult::new(
            key.clone(),
            7,
            Ok((0..3)
                .map(|line_index| TerminalBufferMatch {
                    line_index,
                    start_col: 5,
                    end_col: 12,
                })
                .collect()),
        ));

        let full = current_selected_occurrence_matches(&view, &key, None).unwrap();
        assert_eq!(full.iter().count(), 3);
        assert!(std::sync::Arc::ptr_eq(
            &full.matches,
            view.selected_occurrence_result
                .as_ref()
                .unwrap()
                .matches
                .as_ref()
                .unwrap()
        ));
    }

    #[test]
    fn absolute_range_slice_uses_sorted_match_boundaries() {
        let matches = (0..100)
            .map(|line_index| TerminalBufferMatch {
                line_index,
                start_col: 1,
                end_col: 3,
            })
            .collect::<Vec<_>>();

        let visible = terminal_matches_in_absolute_range(&matches, 40..44);

        assert_eq!(
            visible
                .iter()
                .map(|search_match| search_match.line_index)
                .collect::<Vec<_>>(),
            vec![40, 41, 42, 43]
        );
    }

    #[test]
    fn selected_address_pipeline_builds_two_backgrounds_and_two_markers() {
        use nyaterm_terminal::{TerminalSearchDirection, TerminalSearchQuery};

        let mut screen = nyaterm_terminal::TerminalScreen::new(40, 3);
        screen.advance(b"IPv4 address for br0\r\nIPv6 address for br0\r\nIPv6 address for br1");
        let snapshot = screen.viewport_snapshot(0);
        let (absolute_start, _) = terminal_snapshot_absolute_range(&snapshot);
        let matches = screen
            .search_grid(&TerminalSearchQuery {
                pattern: "address".to_string(),
                regex: false,
                case_sensitive: true,
                whole_word: false,
                direction: TerminalSearchDirection::Forward,
                limit: 2000,
            })
            .unwrap()
            .into_iter()
            .map(|item| TerminalBufferMatch {
                line_index: item.line_index,
                start_col: item.start_col,
                end_col: item.end_col,
            })
            .collect::<Vec<_>>();
        let selection = TerminalSelection::from_range(
            TerminalBufferCellPos::new(absolute_start + 2, 5),
            TerminalBufferCellPos::new(absolute_start + 2, 11),
        );
        let filtered = TerminalSelectedOccurrenceMatches {
            matches: matches.into(),
            selection: Some(selection),
            position_fingerprint: 0,
            revision: 0,
        }
        .iter()
        .cloned()
        .collect::<Vec<_>>();
        let ranges = filtered.iter().fold(HashMap::new(), |mut ranges, item| {
            ranges
                .entry(item.line_index - absolute_start)
                .or_insert_with(Vec::new)
                .push((item.start_col, item.end_col));
            ranges
        });
        let decorations = build_terminal_line_decorations(
            &snapshot,
            &TerminalDecorationSources {
                selected_occurrence_ranges_by_line: &ranges,
                search_ranges_by_line: &HashMap::new(),
                active_search_ranges_by_line: &HashMap::new(),
                frame_action_links: &[],
                include_action_links: false,
                include_hyperlinks: false,
            },
        );
        let markers = filtered
            .iter()
            .map(|item| TerminalOverviewMarker {
                absolute_line: item.line_index,
                kind: TerminalOverviewMarkerKind::SelectedOccurrence,
                command_block_id: None,
            })
            .collect::<Vec<_>>();

        assert_eq!(filtered.len(), 2);
        assert_eq!(decorations[0].selected_occurrence_ranges, vec![(5, 12)]);
        assert_eq!(decorations[1].selected_occurrence_ranges, vec![(5, 12)]);
        assert!(decorations[2].selected_occurrence_ranges.is_empty());
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].absolute_line, absolute_start);
        assert_eq!(markers[1].absolute_line, absolute_start + 1);
    }

    #[test]
    fn terminal_search_condition_toggles_sit_inside_input_with_uniform_spacing_and_preserve_focus()
    {
        use crate::features::{
            NyaTermApp, terminal::state::TerminalSearchMode,
            test_support::app_with_visible_local_session,
        };
        use gpui::{
            AppContext as _, AssetSource as _, InteractiveElement as _, IntoElement,
            ParentElement as _, Render, Styled as _,
        };

        let assets = crate::test_support::ProbeAssets::new();
        for icon in [
            "icons/case-sensitive.svg",
            "icons/whole-word.svg",
            "icons/regex.svg",
            "icons/notes.svg",
            "icons/find-in-selection.svg",
        ] {
            assert!(
                assets.load(icon).unwrap().is_some(),
                "{icon} must resolve for the terminal search bar"
            );
        }

        struct FindWindow(gpui::Entity<NyaTermApp>);
        impl Render for FindWindow {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                self.0.update(cx, |app, cx| {
                    let root = gpui::div()
                        .size_full()
                        .track_focus(app.terminal.input_focus());
                    if app.terminal.search.open {
                        root.child(app.terminal_search_bar(cx))
                    } else {
                        root
                    }
                })
            }
        }

        let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-terminal-find-toggles");
        let mut cx = gpui::TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
        let (_, ref mut window) = cx.add_window_view(|window, cx| {
            let content = cx.new(|_| FindWindow(app.clone()));
            nyaterm_ui::nya_root(content, window, cx)
        });
        let search_focus = window.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.terminal.selection.session_id = Some("s1".into());
                app.terminal.selection.selection = Some(TerminalSelection::from_range(
                    TerminalBufferCellPos::new(0, 1),
                    TerminalBufferCellPos::new(0, 4),
                ));
                app.open_terminal_search(window, cx);
                app.text_input("terminal.search.query", "", Default::default(), cx)
                    .read(cx)
                    .component_focus_handle(cx)
            })
        });
        window.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let input_bounds = window
            .debug_bounds("terminal-search-input")
            .expect("terminal search input must render");
        let case_bounds = window
            .debug_bounds("terminal-search-case")
            .expect("case toggle must render");
        let word_bounds = window
            .debug_bounds("terminal-search-word")
            .expect("word toggle must render");
        let regex_bounds = window
            .debug_bounds("terminal-search-regex")
            .expect("regex toggle must render");
        let notes_bounds = window
            .debug_bounds("terminal-search-notes")
            .expect("notes toggle must render");
        let selection_bounds = window
            .debug_bounds("terminal-search-selection")
            .expect("selection toggle must render");

        for (name, bounds) in [
            ("case", case_bounds),
            ("word", word_bounds),
            ("regex", regex_bounds),
            ("notes", notes_bounds),
        ] {
            assert!(
                bounds.origin.x >= input_bounds.origin.x
                    && bounds.right() <= input_bounds.right()
                    && bounds.origin.y > input_bounds.origin.y
                    && bounds.bottom() < input_bounds.bottom(),
                "{name} toggle must sit cleanly inside the search input with vertical breathing room"
            );
            assert_eq!(
                bounds.size, case_bounds.size,
                "{name} toggle must share uniform square sizing"
            );
        }
        assert_eq!(selection_bounds.size, case_bounds.size);
        assert!(word_bounds.origin.x > case_bounds.right());
        assert!(regex_bounds.origin.x > word_bounds.right());
        assert!(notes_bounds.origin.x > regex_bounds.right());

        for (selector, check) in [
            (
                "terminal-search-case",
                Box::new(|app: &NyaTermApp| app.terminal.search.case_sensitive)
                    as Box<dyn Fn(&NyaTermApp) -> bool>,
            ),
            (
                "terminal-search-word",
                Box::new(|app: &NyaTermApp| app.terminal.search.whole_word),
            ),
            (
                "terminal-search-regex",
                Box::new(|app: &NyaTermApp| app.terminal.search.regex),
            ),
            (
                "terminal-search-selection",
                Box::new(|app: &NyaTermApp| app.terminal.search.scope.is_some()),
            ),
            (
                "terminal-search-notes",
                Box::new(|app: &NyaTermApp| app.terminal.search.mode == TerminalSearchMode::Notes),
            ),
        ] {
            let bounds = window.debug_bounds(selector).unwrap();
            window.simulate_click(bounds.center(), gpui::Modifiers::default());
            window.update(|window, cx| {
                let _ = window.draw(cx);
                assert!(
                    check(app.read(cx)),
                    "clicking {selector} must enable its search condition"
                );
                assert!(
                    search_focus.is_focused(window),
                    "clicking {selector} must keep focus in the search input"
                );
            });
        }
    }
}
