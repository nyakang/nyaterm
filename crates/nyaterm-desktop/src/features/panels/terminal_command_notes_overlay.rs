use nyaterm_ui::visual::radius;
use std::sync::Arc;

use gpui::{
    Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, SharedString, div, prelude::*, px,
    rgb, rgba, svg, uniform_list,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaIconButton, NyaScrollable as _, NyaSearchInput, NyaTooltip};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

const COMMAND_NOTES_PANEL_WIDTH: f32 = 300.0;
const COMMAND_NOTES_PANEL_RIGHT_INSET: f32 = 22.0;
const COMMAND_NOTES_ROW_HEIGHT: f32 = 48.0;
const COMMAND_NOTES_MAX_VISIBLE_ROWS: usize = 5;
const COMMAND_NOTES_EMPTY_HEIGHT: f32 = 56.0;

const COMMAND_NOTES_LIST_PADDING_Y: f32 = 8.0;

impl NyaTermApp {
    pub(in crate::features) fn terminal_command_notes_overlay(
        &mut self,
        top_offset: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let query = self.terminal.command_notes_panel.query.clone();
        let total_note_count = self
            .session
            .active_id()
            .map_or(0, |id| self.terminal.session_command_note_count(id));
        let show_search = total_note_count > 0 || !query.is_empty();
        let search = show_search.then(|| {
            self.text_input(
                "terminal.command-notes.search",
                &query,
                TextInputSetup::placeholder(t!("terminalCommandNotes.searchPlaceholder")),
                cx,
            )
        });
        let entries = self.terminal_command_notes_panel_entries();
        let selected = self.terminal.command_notes_panel.selected_id;
        let row_count = entries.len();
        let app = cx.entity().downgrade();
        let row_entries = Arc::clone(&entries);
        let scroll = self.terminal.command_notes_panel.scroll.clone();
        let panel_focus = self
            .terminal
            .command_notes_panel
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let count_label = if query.trim().is_empty() || row_count == total_note_count {
            total_note_count.to_string()
        } else {
            format!("{row_count}/{total_note_count}")
        };

        let list_height = if row_count == 0 {
            COMMAND_NOTES_EMPTY_HEIGHT
        } else {
            (row_count.min(COMMAND_NOTES_MAX_VISIBLE_ROWS) as f32) * COMMAND_NOTES_ROW_HEIGHT
                + COMMAND_NOTES_LIST_PADDING_Y
        };

        let rows = uniform_list(
            "terminal-command-notes-rows",
            row_count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _cx| {
                let session_id = this
                    .terminal
                    .command_notes_panel
                    .session_id
                    .clone()
                    .unwrap_or_default();
                let code_font = crate::features::shell::gpui_code_font_family();
                let edit_tooltip = t!("terminalCommandNoteEdit").to_string();
                let delete_tooltip = t!("terminalCommandNotes.delete").to_string();
                let output_lines_label = t!("terminalCommandNotes.outputLines").to_string();

                range
                    .filter_map(|index| row_entries.get(index).map(|entry| (index, entry)))
                    .map(|(index, entry)| {
                        let id = entry.anchor.id;
                        let jump_app = app.clone();
                        let edit_app = app.clone();
                        let delete_app = app.clone();
                        let row_session_id = session_id.clone();
                        let edit_session_id = session_id.clone();
                        let delete_session_id = session_id.clone();
                        let is_selected = selected == Some(id);
                        let note = entry.anchor.note.clone();
                        let note_tooltip = note.clone();
                        let command = entry
                            .details
                            .as_ref()
                            .map(|details| details.command_preview.as_str())
                            .filter(|command| !command.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("#{}", entry.anchor.absolute_line + 1));
                        let output_lines = entry
                            .details
                            .as_ref()
                            .map_or(0, |details| details.output_lines);
                        let status_badge = if entry.collapsed {
                            Some((t!("terminalCommandNotes.collapsed"), palette.text_muted))
                        } else if entry
                            .details
                            .as_ref()
                            .is_some_and(|details| !details.complete)
                        {
                            Some((t!("terminalCommandNotes.running"), palette.primary))
                        } else {
                            None
                        };
                        let row_group =
                            SharedString::from(format!("terminal-command-note-group-{id:?}"));
                        let edit_tooltip = edit_tooltip.clone();
                        let delete_tooltip = delete_tooltip.clone();
                        let output_lines_label = output_lines_label.clone();

                        div()
                            .id(SharedString::from(format!(
                                "terminal-command-note-row-{id:?}"
                            )))
                            .debug_selector(move || {
                                format!("terminal-command-note-row-idx-{index}")
                            })
                            .group(row_group.clone())
                            .relative()
                            .w_full()
                            .h(px(COMMAND_NOTES_ROW_HEIGHT))
                            .pl(px(10.))
                            .pr_2()
                            .py(px(5.))
                            .rounded(radius::SMALL)
                            .bg(if is_selected {
                                rgb(palette.hover)
                            } else {
                                rgba(0x00000000)
                            })
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.hover)))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(2.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let jump_app = jump_app.clone();
                                let session_id = row_session_id.clone();
                                cx.defer(move |cx| {
                                    let _ = jump_app.update(cx, |this, cx| {
                                        this.select_terminal_command_note(id, cx);
                                        this.jump_to_terminal_note(&session_id, id, cx);
                                    });
                                });
                            })
                            .when(is_selected, |this| {
                                this.child(
                                    div()
                                        .absolute()
                                        .left(px(2.))
                                        .top(px(7.))
                                        .bottom(px(7.))
                                        .w(px(2.))
                                        .rounded_full()
                                        .bg(rgb(palette.primary)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "terminal-command-note-title-{id:?}"
                                            )))
                                            .min_w_0()
                                            .flex_1()
                                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(palette.text))
                                            .truncate()
                                            .tooltip(move |window, cx| {
                                                NyaTooltip::new(note_tooltip.clone())
                                                    .build(window, cx)
                                            })
                                            .child(note),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.))
                                            .opacity(if is_selected { 0.85 } else { 0.45 })
                                            .group_hover(row_group, |style| style.opacity(1.0))
                                            .child(
                                                NyaIconButton::new(
                                                    SharedString::from(format!(
                                                        "terminal-command-note-edit-{id:?}"
                                                    )),
                                                    "icons/edit.svg",
                                                )
                                                .size(px(20.))
                                                .icon_size(px(12.))
                                                .tooltip(edit_tooltip)
                                                .on_click(move |_, window, cx| {
                                                    cx.stop_propagation();
                                                    let edit_app = edit_app.clone();
                                                    let session_id = edit_session_id.clone();
                                                    let _ = edit_app.update(cx, |this, cx| {
                                                        this.edit_terminal_command_block_note(
                                                            &session_id,
                                                            id,
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                }),
                                            )
                                            .child(
                                                NyaIconButton::new(
                                                    SharedString::from(format!(
                                                        "terminal-command-note-delete-{id:?}"
                                                    )),
                                                    "icons/delete.svg",
                                                )
                                                .size(px(20.))
                                                .icon_size(px(12.))
                                                .tooltip(delete_tooltip)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    let delete_app = delete_app.clone();
                                                    let session_id = delete_session_id.clone();
                                                    let _ = delete_app.update(cx, |this, cx| {
                                                        this.delete_terminal_command_block_note(
                                                            &session_id,
                                                            id,
                                                            cx,
                                                        );
                                                    });
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .font_family(code_font)
                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                            .text_color(rgb(palette.text_dimmed))
                                            .truncate()
                                            .child(command),
                                    )
                                    .when(output_lines > 0, |this| {
                                        this.child(
                                            div()
                                                .flex_none()
                                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child(format!(
                                                    "{output_lines} {output_lines_label}"
                                                )),
                                        )
                                    })
                                    .when_some(status_badge, |this, (label, color)| {
                                        this.child(
                                            div()
                                                .flex_none()
                                                .px(px(4.))
                                                .py(px(1.))
                                                .rounded(radius::SMALL)
                                                .bg(rgb(palette.surface_elevated))
                                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                .text_color(rgb(color))
                                                .child(label),
                                        )
                                    }),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .size_full()
        .track_scroll(&scroll);

        let nav_app = cx.entity().downgrade();
        let enter_app = cx.entity().downgrade();
        let esc_app = cx.entity().downgrade();

        div()
            .id("terminal-command-notes-panel")
            .debug_selector(|| "terminal-command-notes-panel".into())
            .absolute()
            .top(px(top_offset))
            .right(px(COMMAND_NOTES_PANEL_RIGHT_INSET))
            .w(px(COMMAND_NOTES_PANEL_WIDTH))
            .max_w_full()
            .max_h_full()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.surface))
            .shadow_lg()
            .occlude()
            .track_focus(&panel_focus)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.close_terminal_command_notes_panel(window, cx);
                        cx.stop_propagation();
                    }
                    "up" => {
                        this.move_terminal_command_note_selection(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.move_terminal_command_note_selection(1, cx);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        this.activate_terminal_command_note_selection(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex_none()
                    .h(px(28.))
                    .px_2p5()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        svg()
                            .size(px(12.))
                            .flex_none()
                            .path("icons/notes.svg")
                            .text_color(rgb(palette.primary)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(t!("terminalCommandNotes.title")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(radius::SMALL)
                            .bg(rgb(palette.surface_elevated))
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(count_label),
                    )
                    .child(
                        NyaIconButton::new(
                            "terminal-command-notes-close",
                            "icons/window/close.svg",
                        )
                        .size(px(20.))
                        .icon_size(px(11.))
                        .tooltip(t!("common.close").to_string())
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_terminal_command_notes_panel(window, cx);
                        })),
                    ),
            )
            .when_some(search, |this, search| {
                this.child(
                    div()
                        .flex_none()
                        .px_2()
                        .py_1p5()
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(
                            NyaSearchInput::new("terminal-command-notes-search", &search)
                                .compact()
                                .on_vertical_navigation(move |down, _, cx| {
                                    let _ = nav_app.update(cx, |this, cx| {
                                        this.move_terminal_command_note_selection(
                                            if *down { 1 } else { -1 },
                                            cx,
                                        );
                                    });
                                })
                                .on_plain_enter(move |_, cx| {
                                    let _ = enter_app.update(cx, |this, cx| {
                                        this.activate_terminal_command_note_selection(cx);
                                    });
                                })
                                .on_escape(move |window, cx| {
                                    let _ = esc_app.update(cx, |this, cx| {
                                        this.close_terminal_command_notes_panel(window, cx);
                                    });
                                }),
                        ),
                )
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(list_height))
                    .min_h_0()
                    .p_1()
                    .overflow_hidden()
                    .when(row_count == 0, |this| {
                        this.flex()
                            .items_center()
                            .justify_center()
                            .px_3()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(if query.trim().is_empty() {
                                t!("terminalCommandNotes.empty")
                            } else {
                                t!("terminalCommandNotes.noMatches")
                            })
                    })
                    .when(row_count > 0, |this| {
                        this.child(rows).vertical_scrollbar(&scroll)
                    }),
            )
    }
}
