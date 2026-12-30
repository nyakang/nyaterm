use gpui::{
    Context, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, SharedString, div, prelude::*,
    px, rgb, rgba,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaIconButton, NyaInput, NyaTooltip};

use crate::features::terminal::state::TerminalSearchMode;
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

use super::{
    TERMINAL_SCROLLBAR_COLUMN_WIDTH, TERMINAL_SCROLLBAR_MIN_THUMB_HEIGHT,
    TERMINAL_SCROLLBAR_TRACK_PADDING_RIGHT, TERMINAL_SCROLLBAR_TRACK_PADDING_Y,
    TerminalScrollbarInput, terminal_overview_marker_buckets, terminal_overview_marker_canvas,
    terminal_overview_note_at_pointer, terminal_scroll_offset_from_pointer,
    terminal_scrollbar_grab_offset_for_pointer, terminal_scrollbar_metrics,
    terminal_scrollbar_thumb_element, terminal_scrollbar_track_bounds_tracker,
    terminal_scrollbar_track_color, track_height,
};

impl NyaTermApp {
    pub(in crate::features) fn terminal_scrollbar_element(
        &self,
        session_id: &str,
        is_active: bool,
        scroll_offset: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let max = self
            .terminal
            .view
            .views
            .get(session_id)
            .map(|view| view.scrollback_len_for_ui())
            .unwrap_or_else(|| {
                if session_id.is_empty() {
                    self.terminal.view.screen.scrollback_len()
                } else {
                    0
                }
            });
        let viewport_rows = self
            .terminal
            .view
            .views
            .get(session_id)
            .map(|view| {
                // viewport height equals live screen rows
                view.viewport_rows_for_ui()
            })
            .unwrap_or_else(|| self.active_terminal_page_rows().max(1));
        let show = max > 0;
        let drag_active = self
            .terminal
            .view
            .scrollbar_drag
            .as_ref()
            .is_some_and(|drag| drag.session_id.as_deref().unwrap_or("") == session_id);
        let track_bounds = self.terminal_scrollbar_track_bounds_for_session(
            (!session_id.is_empty()).then_some(session_id),
        );
        let track_height = track_bounds.map(track_height).unwrap_or(1.0);
        let metrics = terminal_scrollbar_metrics(TerminalScrollbarInput {
            viewport_rows,
            scrollback_rows: max,
            scroll_offset,
            track_height,
            min_thumb_height: TERMINAL_SCROLLBAR_MIN_THUMB_HEIGHT,
        });
        let track_id = format!("terminal-scrollbar-track-{session_id}");
        let thumb_id = format!("terminal-scrollbar-thumb-{session_id}");
        let (overview_markers, overview_total_rows) =
            self.terminal_overview_markers_for_session(session_id);
        let overview_track_height_px = track_height.max(0.0).round() as usize;
        let overview_marker_buckets = terminal_overview_marker_buckets(
            &overview_markers,
            overview_total_rows,
            overview_track_height_px,
        )
        .into();
        let note_markers = overview_markers.clone();
        let hover_note = self
            .terminal
            .note_navigation
            .hover
            .as_ref()
            .filter(|hover| hover.session_id == session_id)
            .and_then(|hover| {
                self.terminal
                    .view
                    .views
                    .get(session_id)
                    .and_then(|view| view.command_blocks.note(hover.id))
                    .map(str::to_owned)
            });

        div()
            .id(SharedString::from(format!(
                "terminal-scrollbar-{session_id}"
            )))
            .w(px(TERMINAL_SCROLLBAR_COLUMN_WIDTH))
            .flex_none()
            .h_full()
            .py(px(TERMINAL_SCROLLBAR_TRACK_PADDING_Y))
            .pr(px(TERMINAL_SCROLLBAR_TRACK_PADDING_RIGHT))
            .when(!show, |this| this.invisible())
            .child(
                div()
                    .id(SharedString::from(track_id))
                    .relative()
                    .size_full()
                    .border_l_1()
                    .border_color(rgb(palette.border))
                    .bg(rgba(terminal_scrollbar_track_color(palette)))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, {
                        let session_id = session_id.to_string();
                        let note_markers = note_markers.clone();
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            if !session_id.is_empty() {
                                this.activate_workspace_pane(session_id.clone(), cx);
                            }
                            let drag_session_id =
                                (!session_id.is_empty()).then_some(session_id.clone());
                            let Some(bounds) = this.terminal_scrollbar_track_bounds_for_session(
                                drag_session_id.as_deref(),
                            ) else {
                                return;
                            };
                            let max =
                                this.terminal_scroll_max_for_session(drag_session_id.as_deref());
                            let metrics = this.terminal_scrollbar_metrics_for_session(
                                drag_session_id.as_deref(),
                                bounds,
                            );
                            let local_y = f32::from(event.position.y - bounds.origin.y)
                                .max(0.0)
                                .round() as usize;
                            let in_thumb = local_y >= metrics.thumb_top.max(0.0).round() as usize
                                && local_y
                                    <= (metrics.thumb_top + metrics.thumb_height).max(0.0).round()
                                        as usize;
                            if !in_thumb
                                && let Some(marker) = terminal_overview_note_at_pointer(
                                    &note_markers,
                                    overview_total_rows,
                                    f32::from(bounds.size.height).round() as usize,
                                    local_y,
                                )
                                && let Some(id) = marker.command_block_id
                            {
                                this.jump_to_terminal_note(&session_id, id, cx);
                                cx.stop_propagation();
                                return;
                            }
                            let grab_offset_y = terminal_scrollbar_grab_offset_for_pointer(
                                f32::from(event.position.y),
                                f32::from(bounds.origin.y),
                                metrics,
                            );
                            this.begin_terminal_scrollbar_drag(
                                drag_session_id.clone(),
                                grab_offset_y,
                                cx,
                            );
                            let offset = terminal_scroll_offset_from_pointer(
                                f32::from(event.position.y),
                                f32::from(bounds.origin.y),
                                metrics,
                                grab_offset_y,
                                max,
                            );
                            let repaint_session_id = this
                                .set_terminal_scroll_offset_for_session_state_only(
                                    drag_session_id.as_deref(),
                                    offset,
                                );
                            if repaint_session_id.is_some() {
                                this.notify_terminal_scroll_after_state_change(
                                    repaint_session_id.as_deref(),
                                    cx,
                                );
                            }
                            cx.stop_propagation();
                        })
                    })
                    .on_mouse_move({
                        let session_id = session_id.to_string();
                        let note_markers = note_markers.clone();
                        cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                            let Some(bounds) = this.terminal_scrollbar_track_bounds_for_session(
                                (!session_id.is_empty()).then_some(session_id.as_str()),
                            ) else {
                                return;
                            };
                            let local_y = f32::from(event.position.y - bounds.origin.y)
                                .max(0.0)
                                .round() as usize;
                            let marker = terminal_overview_note_at_pointer(
                                &note_markers,
                                overview_total_rows,
                                f32::from(bounds.size.height).round() as usize,
                                local_y,
                            )
                            .and_then(|marker| marker.command_block_id)
                            .map(|id| (id, local_y));
                            this.set_terminal_note_marker_hover(&session_id, marker, cx);
                        })
                    })
                    .when_some(hover_note, |this, note| {
                        this.tooltip(move |window, cx| {
                            NyaTooltip::new(note.clone()).build(window, cx)
                        })
                    })
                    .child(terminal_scrollbar_track_bounds_tracker(
                        cx.entity(),
                        (!session_id.is_empty()).then_some(session_id.to_string()),
                    ))
                    .child(terminal_overview_marker_canvas(
                        overview_markers.into(),
                        overview_total_rows,
                        overview_track_height_px,
                        overview_marker_buckets,
                        palette,
                    ))
                    .when(show, |this| {
                        this.child(terminal_scrollbar_thumb_element(
                            SharedString::from(thumb_id),
                            metrics,
                            palette,
                            is_active,
                            drag_active,
                        ))
                    }),
            )
    }

    pub(in crate::features) fn terminal_search_bar(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let query = self.terminal.search.query.clone();
        let notes_mode = self.terminal.search.mode == TerminalSearchMode::Notes;
        let search_input = self.text_input(
            "terminal.search.query",
            &query,
            TextInputSetup::placeholder(if notes_mode {
                t!("terminalCtx.searchNotes")
            } else {
                t!("terminalCtx.find")
            }),
            cx,
        );
        let search_app = cx.entity();
        let search_focus = search_input.read(cx).focus_handle();
        let toggle_focus = search_focus.clone();
        let notes_focus = search_focus.clone();
        let scoped = self.terminal.search.scope.is_some();
        let search_focused = search_input.read(cx).has_focus();
        let (search_error, occurrence_count) = if notes_mode {
            let matches = self.terminal_note_search_matches();
            (matches.is_err(), matches.map_or(0, |ids| ids.len()))
        } else {
            (
                self.terminal_buffer_matches().is_err(),
                self.terminal_buffer_occurrence_ranges().len(),
            )
        };
        let buffer_search_complete = notes_mode || self.terminal_buffer_search_complete();
        let buffer_search_truncated = !notes_mode && self.terminal_buffer_search_truncated();
        let status = if search_error {
            t!("terminalCtx.findInvalidRegex").to_string()
        } else if query.is_empty() {
            String::new()
        } else if occurrence_count == 0 {
            if buffer_search_complete {
                t!("terminalCtx.findNoResults")
            } else {
                t!("terminalCtx.findSearching")
            }
            .to_string()
        } else {
            format!(
                "{}/{}{}",
                self.terminal.search.active_index.min(occurrence_count - 1) + 1,
                occurrence_count,
                if buffer_search_truncated {
                    "+"
                } else if !buffer_search_complete {
                    "…"
                } else {
                    ""
                }
            )
        };
        let disabled = search_error || occurrence_count == 0;
        div()
            .id(SharedString::from("terminal-search-bar"))
            .absolute()
            .top(px(4.))
            .right(px(4.))
            .w(px(448.))
            .max_w_full()
            .rounded_sm()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.surface))
            .shadow_lg()
            .px_2()
            .py_1()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_terminal_search_key_down(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id(SharedString::from("terminal-search-input"))
                    .h(px(24.))
                    .min_w_0()
                    .flex_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(if search_focused {
                        palette.primary
                    } else {
                        palette.border
                    }))
                    .bg(rgb(palette.input_surface()))
                    .pl_2()
                    .pr(px(2.))
                    .flex()
                    .items_center()
                    .cursor_text()
                    .text_xs()
                    .text_color(rgb(palette.text))
                    .on_click(move |_, window, cx| {
                        window.focus(&search_focus, cx);
                    })
                    .child(div().min_w_0().flex_1().h_full().child(
                        NyaInput::new(&search_input).on_enter(move |shift, _, cx| {
                            search_app.update(cx, |this, cx| {
                                this.navigate_terminal_search(if shift { -1 } else { 1 }, cx);
                            });
                        }),
                    ))
                    .child(
                        NyaButton::new("terminal-search-case", "Aa")
                            .compact()
                            .height(px(20.))
                            .variant(NyaButtonVariant::Ghost)
                            .selected(self.terminal.search.case_sensitive)
                            .tooltip(t!("terminalCtx.searchCaseSensitive"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.terminal.search.case_sensitive =
                                    !this.terminal.search.case_sensitive;
                                this.terminal.search.active_index = 0;
                                this.refresh_terminal_search_state(cx);
                            })),
                    )
                    .child(
                        NyaButton::new("terminal-search-word", "ab")
                            .compact()
                            .height(px(20.))
                            .variant(NyaButtonVariant::Ghost)
                            .selected(self.terminal.search.whole_word)
                            .tooltip(t!("terminalCtx.searchWholeWord"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.terminal.search.whole_word = !this.terminal.search.whole_word;
                                this.terminal.search.active_index = 0;
                                this.refresh_terminal_search_state(cx);
                            })),
                    )
                    .child(
                        NyaButton::new("terminal-search-regex", ".*")
                            .compact()
                            .height(px(20.))
                            .variant(NyaButtonVariant::Ghost)
                            .selected(self.terminal.search.regex)
                            .tooltip(t!("terminalCtx.searchRegex"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.terminal.search.regex = !this.terminal.search.regex;
                                this.terminal.search.active_index = 0;
                                this.refresh_terminal_search_state(cx);
                            })),
                    )
                    .child(
                        NyaIconButton::new("terminal-search-notes", "icons/notes.svg")
                            .size(px(20.))
                            .toggled(notes_mode)
                            .tooltip(if notes_mode {
                                t!("terminalCtx.searchTerminalOutput")
                            } else {
                                t!("terminalCtx.searchNotes")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_terminal_note_search(cx);
                                window.focus(&notes_focus, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(if search_error {
                        palette.danger
                    } else {
                        palette.text_muted
                    }))
                    .child(status),
            )
            .child(
                NyaIconButton::new("terminal-search-prev", "icons/chevron-up.svg")
                    .size(px(22.))
                    .disabled(disabled)
                    .tooltip(t!("terminalCtx.findPrevious"))
                    .on_click(cx.listener(|this, _, _, cx| this.navigate_terminal_search(-1, cx))),
            )
            .child(
                NyaIconButton::new("terminal-search-next", "icons/chevron-down.svg")
                    .size(px(22.))
                    .disabled(disabled)
                    .tooltip(t!("terminalCtx.findNext"))
                    .on_click(cx.listener(|this, _, _, cx| this.navigate_terminal_search(1, cx))),
            )
            .child(
                div()
                    .rounded_sm()
                    .border_1()
                    .border_color(if scoped {
                        rgb(palette.primary)
                    } else {
                        rgba(0)
                    })
                    .child(
                        NyaIconButton::new(
                            "terminal-search-selection",
                            "icons/find-in-selection.svg",
                        )
                        .size(px(22.))
                        .toggled(scoped)
                        .disabled(
                            notes_mode || (!scoped && self.available_search_selection().is_none()),
                        )
                        .tooltip(t!("terminalCtx.searchInSelection"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.toggle_terminal_search_selection(cx);
                                window.focus(&toggle_focus, cx);
                            },
                        )),
                    ),
            )
            .child(
                NyaIconButton::new("terminal-search-close", "icons/window/close.svg")
                    .size(px(22.))
                    .tooltip(t!("common.close"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_terminal_search(window, cx)),
                    ),
            )
    }
}
