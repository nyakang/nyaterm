use gpui::{
    Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, SharedString, Window, div,
    prelude::*, px, rgb, uniform_list,
};
use rust_i18n::t;

use nyaterm_ui::{NyaIconButton, NyaSearchInput};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

impl NyaTermApp {
    pub(in crate::features) fn terminal_command_notes_overlay(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let query = self.terminal.command_notes_panel.query.clone();
        let search = self.text_input(
            "terminal.command-notes.search",
            &query,
            TextInputSetup::placeholder(t!("terminalCommandNotes.searchPlaceholder")),
            cx,
        );
        let entries = self.terminal_command_notes_panel_entries().to_vec();
        let selected = self.terminal.command_notes_panel.selected_id;
        let row_count = entries.len();
        let app = cx.entity().downgrade();
        let row_entries = entries.clone();
        let scroll = self.terminal.command_notes_panel.scroll.clone();
        let rows = uniform_list(
            "terminal-command-notes-rows",
            row_count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _cx| {
                range
                    .filter_map(|index| row_entries.get(index).cloned())
                    .map(|entry| {
                        let id = entry.anchor.id;
                        let session_id = this
                            .terminal
                            .command_notes_panel
                            .session_id
                            .clone()
                            .unwrap_or_default();
                        let jump_app = app.clone();
                        let edit_app = app.clone();
                        let delete_app = app.clone();
                        let row_session_id = session_id.clone();
                        let edit_session_id = session_id.clone();
                        let delete_session_id = session_id.clone();
                        let is_selected = selected == Some(id);
                        let note = entry.anchor.note.clone();
                        let command = entry
                            .details
                            .as_ref()
                            .map(|details| details.command_preview.clone())
                            .filter(|command| !command.is_empty())
                            .unwrap_or_else(|| format!("line {}", entry.anchor.absolute_line + 1));
                        let output_lines = entry
                            .details
                            .as_ref()
                            .map(|details| details.output_lines)
                            .unwrap_or_default();
                        let status = if entry.collapsed {
                            t!("terminalCommandNotes.collapsed")
                        } else if entry
                            .details
                            .as_ref()
                            .is_some_and(|details| !details.complete)
                        {
                            t!("terminalCommandNotes.running")
                        } else {
                            t!("terminalCommandNotes.expanded")
                        };
                        div()
                            .id(SharedString::from(format!(
                                "terminal-command-note-row-{}",
                                format!("{id:?}")
                            )))
                            .w_full()
                            .min_h(px(60.))
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if is_selected {
                                palette.primary
                            } else {
                                palette.border
                            }))
                            .bg(rgb(if is_selected {
                                palette.hover
                            } else {
                                palette.surface_elevated
                            }))
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(palette.hover)))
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
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(palette.text))
                                            .truncate()
                                            .child(note),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(status),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .font_family(
                                                crate::features::shell::gpui_code_font_family(),
                                            )
                                            .text_xs()
                                            .text_color(rgb(palette.text_dimmed))
                                            .truncate()
                                            .child(command),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(format!(
                                                "{} · {}",
                                                output_lines,
                                                t!("terminalCommandNotes.outputLines")
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .flex()
                                    .justify_end()
                                    .gap_1()
                                    .child(
                                        NyaIconButton::new(
                                            SharedString::from(format!(
                                                "terminal-command-note-edit-{}",
                                                format!("{id:?}")
                                            )),
                                            "icons/edit.svg",
                                        )
                                        .size(px(22.))
                                        .icon_size(px(13.))
                                        .tooltip(t!("terminalCommandNoteEdit").to_string())
                                        .on_click(
                                            move |_, window, cx| {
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
                                            },
                                        ),
                                    )
                                    .child(
                                        NyaIconButton::new(
                                            SharedString::from(format!(
                                                "terminal-command-note-delete-{}",
                                                format!("{id:?}")
                                            )),
                                            "icons/delete.svg",
                                        )
                                        .size(px(22.))
                                        .icon_size(px(13.))
                                        .tooltip(t!("terminalCommandNotes.delete").to_string())
                                        .on_click(
                                            move |_, _, cx| {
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
                                            },
                                        ),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
        .track_scroll(&scroll);

        div()
            .id("terminal-command-notes-panel")
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .w(px(420.))
            .max_w_full()
            .h_auto()
            .max_h(px(520.))
            .rounded_lg()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text))
                            .child(t!("terminalCommandNotes.title")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(row_count.to_string()),
                    )
                    .child(
                        NyaIconButton::new(
                            "terminal-command-notes-close",
                            "icons/window/close.svg",
                        )
                        .size(px(22.))
                        .icon_size(px(13.))
                        .tooltip(t!("common.close").to_string())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_terminal_command_notes_panel(window, cx);
                        })),
                    ),
            )
            .child(div().flex_none().px_3().py_2().child(NyaSearchInput::new(
                "terminal-command-notes-search",
                &search,
            )))
            .child(
                div()
                    .flex_1()
                    .min_h(px(80.))
                    .min_w_0()
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .when(row_count == 0, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px_4()
                                .text_sm()
                                .text_color(rgb(palette.text_muted))
                                .child(if query.trim().is_empty() {
                                    t!("terminalCommandNotes.empty")
                                } else {
                                    t!("terminalCommandNotes.noMatches")
                                }),
                        )
                    })
                    .when(row_count > 0, |this| this.child(rows)),
            )
    }
}
