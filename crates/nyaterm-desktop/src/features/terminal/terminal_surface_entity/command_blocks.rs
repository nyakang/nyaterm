use super::{TerminalSurface, terminal_surface_visible_rows_for_viewport};
use crate::features::NyaTermApp;
use crate::features::terminal::state::TerminalSearchMode;
use crate::models::terminal::command_blocks::{CommandBlockAction, TerminalCommandBlockState};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, SharedString, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_terminal::TerminalSnapshot;
use nyaterm_terminal_gpui::command_blocks::{COMMAND_RAIL_WIDTH, command_rail_row};
use nyaterm_ui::{NyaIconButton, NyaInputShell, NyaInputState, NyaTooltip};

impl NyaTermApp {
    pub(in crate::features) fn edit_terminal_command_block_note(
        &mut self,
        session_id: &str,
        id: nyaterm_terminal::command_blocks::CommandBlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminal.view.views.get(session_id) else {
            return;
        };
        let note = view.command_blocks.note(id);
        let title = if note.is_some() {
            nyaterm_i18n::t!("terminalCommandNoteEdit")
        } else {
            nyaterm_i18n::t!("terminalCommandNoteTitle")
        };
        let field = cx.new(|cx| {
            NyaInputState::new(cx, note.unwrap_or_default().to_owned()).max_chars(Some(256))
        });
        let render_field = field.clone();
        let submit_field = field.clone();
        let session_id = session_id.to_owned();
        self.open_form_dialog(
            (
                title.to_string(),
                440.,
                nyaterm_i18n::t!("common.save").to_string(),
                move |_, _, _| {
                    NyaInputShell::new("terminal-command-note", &render_field)
                        .height(px(32.))
                        .into_any_element()
                },
                move |app, _, cx| {
                    let Some(view) = app.terminal.view.views.get_mut(&session_id) else {
                        return true;
                    };
                    // The command may have left scrollback while the dialog was open.
                    if !view.frame_snapshot.as_ref().is_some_and(|snapshot| {
                        snapshot
                            .command_blocks
                            .binary_search_by_key(&id, |block| block.id)
                            .is_ok()
                    }) {
                        return true;
                    }
                    view.command_blocks
                        .set_note(id, &submit_field.read(cx).value(cx));
                    if let Some(snapshot) = view.frame_snapshot.clone() {
                        view.command_blocks.observe_block(id, &snapshot);
                    }
                    app.terminal.command_notes_panel.projection_fingerprint = 0;
                    if app.session.active_id() == Some(&session_id)
                        && app.terminal.search.open
                        && app.terminal.search.mode == TerminalSearchMode::Notes
                    {
                        app.refresh_terminal_search_state(cx);
                    } else {
                        app.notify_terminal_surface_only(Some(&session_id), cx);
                        cx.notify();
                    }
                    true
                },
                |_, _| {},
            ),
            window,
            cx,
        );
        window.defer(cx, move |window, cx| {
            field.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
        });
    }

    pub(in crate::features) fn delete_terminal_command_block_note(
        &mut self,
        session_id: &str,
        id: nyaterm_terminal::command_blocks::CommandBlockId,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return;
        };
        view.command_blocks.set_note(id, "");
        self.terminal.command_notes_panel.projection_fingerprint = 0;
        self.notify_terminal_surface_only(Some(session_id), cx);
        cx.notify();
    }

    /// Reconcile all sessions, including hidden tabs, for menu changes and settings reloads.
    pub(in crate::features) fn apply_terminal_command_blocks_setting(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let enabled = self.settings.summary().terminal_show_command_blocks;
        let mut expanded_sessions = Vec::new();
        if !enabled {
            self.terminal.command_notes_panel.open = false;
            self.terminal.command_notes_panel.selected_id = None;
            self.terminal.command_notes_panel.query.clear();
            self.terminal.command_notes_panel.projection_fingerprint = 0;
            self.terminal.command_notes_panel.projection = std::sync::Arc::from([]);
            for (session_id, view) in &mut self.terminal.view.views {
                if !view.command_blocks.expand_all() {
                    continue;
                }
                // Scroll offsets refer to source rows. Keep the visible source anchor
                // while removing folds, and preserve bottom-following at offset zero.
                let offset = view
                    .frame_snapshot
                    .as_ref()
                    .map_or(view.scroll_offset, |snapshot| {
                        if view.scroll_offset == 0 {
                            return 0;
                        }
                        let source = snapshot.display_rows.as_ref().map(|index| {
                            index.source_row(index.top(view.scroll_offset, snapshot.viewport_rows))
                        });
                        source.map_or(view.scroll_offset, |source| {
                            (snapshot.history.scrollback_len + snapshot.viewport_rows)
                                .saturating_sub(snapshot.viewport_rows)
                                .saturating_sub(source)
                        })
                    });
                view.clear_scrollback_query_caches();
                view.frame_action_links = None;
                if let Some(snapshot) = view.frame_snapshot.take() {
                    view.frame_snapshot = Some(
                        crate::models::terminal::command_blocks::expanded_command_snapshot(
                            snapshot,
                        ),
                    );
                }
                view.screen.set_collapsed_commands(Default::default());
                expanded_sessions.push((session_id.clone(), offset));
            }
        }
        for (session_id, offset) in expanded_sessions {
            self.terminal
                .view
                .frame_pipeline
                .set_collapsed_commands(session_id.clone(), Default::default());
            self.set_terminal_scroll_offset_for_session_state_only(Some(&session_id), offset);
            self.clear_terminal_scroll_residual_for_session(Some(&session_id));
            self.request_terminal_frame_snapshot_for_user_scroll(&session_id, offset);
        }
        self.clear_terminal_selection(cx);
        let sessions = self.terminal.view.views.keys().cloned().collect::<Vec<_>>();
        for session_id in sessions {
            self.notify_terminal_surface_only(Some(&session_id), cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn terminal_command_block_action(
        &mut self,
        session_id: &str,
        action: CommandBlockAction,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.summary().terminal_show_command_blocks {
            return;
        }
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return;
        };
        if view.protocol_state.alternate_screen || view.protocol_state.mouse_reporting {
            return;
        }
        let Some(snapshot) = view.frame_snapshot.as_ref() else {
            return;
        };
        let source_start = snapshot
            .total_rows
            .saturating_sub(snapshot.display_offset)
            .saturating_sub(snapshot.row_count());
        let cursor = source_start.saturating_add(snapshot.cursor.row);
        let old_index = nyaterm_terminal::display_rows::TerminalDisplayRows::new(
            snapshot.history.scrollback_len + snapshot.viewport_rows,
            snapshot.logical_lines.clone(),
            &snapshot.command_blocks,
            &view.command_blocks.collapsed,
            cursor,
        );
        let old_top = old_index.top(view.scroll_offset, snapshot.viewport_rows);
        let anchor = old_index.source_row(old_top);
        let changed = view
            .command_blocks
            .apply(action, &snapshot.command_blocks, cursor);
        if changed {
            let ids = view.command_blocks.collapsed.clone();
            let next_index = nyaterm_terminal::display_rows::TerminalDisplayRows::new(
                snapshot.history.scrollback_len + snapshot.viewport_rows,
                snapshot.logical_lines.clone(),
                &snapshot.command_blocks,
                &ids,
                cursor,
            );
            let new_top = next_index.display_row(anchor);
            let offset = next_index.physical_offset(
                next_index
                    .rows()
                    .saturating_sub(snapshot.viewport_rows)
                    .saturating_sub(new_top),
                snapshot.viewport_rows,
            );
            view.scroll_offset = offset;
            view.scrollback_snapshots.clear();
            view.scrollback_action_links.clear();
            view.pending_snapshot_offsets.clear();
            view.priority_pending_snapshot_offsets.clear();
            self.terminal
                .view
                .frame_pipeline
                .set_collapsed_commands(session_id.to_owned(), ids);
            self.clear_terminal_selection(cx);
            self.request_terminal_frame_snapshot_for_user_scroll(session_id, offset);
        }
        self.notify_terminal_surface_only(Some(session_id), cx);
    }
}

impl TerminalSurface {
    // Avoid cloning annotation text, previews and fold maps on unchanged frames.
    pub(in crate::features) fn command_block_update(
        &self,
        state: Option<&TerminalCommandBlockState>,
    ) -> Option<TerminalCommandBlockState> {
        let empty = TerminalCommandBlockState::default();
        let state = state.unwrap_or(&empty);
        (self.command_blocks != *state).then(|| state.clone())
    }

    pub(in crate::features) fn set_command_blocks(
        &mut self,
        state: TerminalCommandBlockState,
    ) -> bool {
        if self.command_blocks == state {
            return false;
        }
        if self.command_blocks.collapsed != state.collapsed {
            self.clear_retained_scroll_state();
        }
        self.command_blocks = state;
        true
    }

    pub(super) fn command_rail(
        &self,
        snapshot: &TerminalSnapshot,
        y_offset: f32,
        height: f32,
        rule_bottom: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rail = div()
            .absolute()
            .right_0()
            .top_0()
            .w(px(COMMAND_RAIL_WIDTH))
            .h_full()
            .child(
                div()
                    .absolute()
                    .left(px(8.0))
                    .top_0()
                    .w(px(1.0))
                    .h(px(rule_bottom.max(0.)))
                    .bg(gpui::rgba(self.palette.divider_border_rgba())),
            );
        if self.protocol_state.alternate_screen || self.protocol_state.mouse_reporting {
            return rail.into_any_element();
        }
        let source_start = snapshot
            .total_rows
            .saturating_sub(snapshot.display_offset)
            .saturating_sub(snapshot.row_count());
        let count = self
            .painted_unwrapped
            .as_ref()
            .map_or(snapshot.row_count(), |layout| layout.viewport_rows);
        for display in
            terminal_surface_visible_rows_for_viewport(self.viewport_rows, count, y_offset, height)
        {
            let source = self
                .painted_unwrapped
                .as_ref()
                .map_or(display, |layout| layout.first_source_row(display));
            let absolute = source_start + source;
            let index = snapshot
                .command_blocks
                .partition_point(|block| block.rows.start <= absolute);
            let Some(block) = index
                .checked_sub(1)
                .and_then(|i| snapshot.command_blocks.get(i))
                .filter(|block| block.rows.contains(&absolute))
            else {
                continue;
            };
            let head = absolute == block.rows.start;
            let summary = self
                .painted_unwrapped
                .as_ref()
                .is_some_and(|layout| layout.summary(display) == Some(block.id));
            let next_absolute = self
                .painted_unwrapped
                .as_ref()
                .map_or(absolute + 1, |layout| {
                    source_start + layout.first_source_row(display + 1)
                });
            let tail = block.complete && (summary || next_absolute >= block.rows.end);
            let color = if self.command_blocks.selected == Some(block.id) {
                self.palette.accent
            } else {
                self.palette.text_dimmed
            };
            let collapsed = self.command_blocks.collapsed.contains(&block.id);
            let cursor = source_start.saturating_add(snapshot.cursor.row);
            let enabled = block.can_collapse(cursor);
            let id = block.id;
            let session_id = self.session_id.clone();
            let app = self.app.clone();
            rail = rail.child(
                command_rail_row(
                    height,
                    head,
                    tail,
                    collapsed,
                    enabled,
                    color,
                    self.palette.terminal_bg,
                )
                .id(SharedString::from(format!("command-rail-{display}")))
                .absolute()
                .top(px(y_offset + display as f32 * height))
                .left_0()
                .when(!head || enabled, |element| element.cursor_pointer())
                .when_some(
                    if head {
                        self.command_blocks.note(id)
                    } else {
                        None
                    },
                    |element, note| {
                        let note = note.to_owned();
                        element.tooltip(move |window, cx| {
                            NyaTooltip::new(note.clone()).build(window, cx)
                        })
                    },
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(app) = app.as_ref().and_then(WeakEntity::upgrade) {
                        app.update(cx, |app, cx| {
                            app.terminal_command_block_action(
                                &session_id,
                                if enabled {
                                    CommandBlockAction::Toggle(id)
                                } else {
                                    CommandBlockAction::Select(id)
                                },
                                cx,
                            )
                        });
                    }
                }),
            );
        }
        let _ = cx;
        rail.into_any_element()
    }

    pub(super) fn command_summaries(
        &self,
        snapshot: &TerminalSnapshot,
        height: f32,
    ) -> Vec<AnyElement> {
        let Some(layout) = self.painted_unwrapped.as_ref() else {
            return Vec::new();
        };
        let mut summaries = Vec::new();
        for row in 0..layout.viewport_rows {
            let Some(id) = layout.summary(row) else {
                continue;
            };
            let Some(block) = snapshot
                .command_blocks
                .binary_search_by_key(&id, |block| block.id)
                .ok()
                .map(|index| &snapshot.command_blocks[index])
            else {
                continue;
            };
            let app = self.app.clone();
            let session_id = self.session_id.clone();
            let mut label =
                nyaterm_i18n::t!("terminalCommandOutputCollapsed", count = block.output_lines)
                    .to_string();
            if let Some(note) = self.command_blocks.note(id) {
                label.push_str(" · ");
                label.push_str(note);
            }
            let edit_app = app.clone();
            let edit_session_id = session_id.clone();
            summaries.push(
                div()
                    .id(SharedString::from(format!("command-summary-{row}")))
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(row as f32 * height))
                    .h(px(height))
                    .line_height(px(height))
                    .text_color(rgb(if self.command_blocks.selected == Some(id) {
                        self.palette.accent
                    } else {
                        self.palette.text_dimmed
                    }))
                    .flex()
                    .items_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id(SharedString::from(format!("command-note-{row}")))
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .cursor_pointer()
                            .when_some(self.command_blocks.note(id), |element, note| {
                                let note = note.to_owned();
                                element.tooltip(move |window, cx| {
                                    NyaTooltip::new(note.clone()).build(window, cx)
                                })
                            })
                            .child(label)
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                if let Some(app) = app.as_ref().and_then(WeakEntity::upgrade) {
                                    app.update(cx, |app, cx| {
                                        app.terminal_command_block_action(
                                            &session_id,
                                            CommandBlockAction::Toggle(id),
                                            cx,
                                        )
                                    });
                                }
                            }),
                    )
                    .child(
                        NyaIconButton::new(
                            SharedString::from(format!("command-note-edit-{row}")),
                            "icons/edit.svg",
                        )
                        .size(px(height.min(22.)))
                        .icon_size(px(height.min(14.)))
                        .tooltip(nyaterm_i18n::t!("terminalCommandNoteEdit").to_string())
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Some(app) = edit_app.as_ref().and_then(WeakEntity::upgrade) {
                                app.update(cx, |app, cx| {
                                    app.edit_terminal_command_block_note(
                                        &edit_session_id,
                                        id,
                                        window,
                                        cx,
                                    )
                                });
                            }
                        }),
                    )
                    .into_any_element(),
            );
        }
        summaries
    }
}

#[cfg(test)]
mod tests {
    use crate::features::NyaTermApp;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TerminalFrameEvent;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{
        AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
        Styled, TestAppContext, Window, div, point, px,
    };
    use std::collections::VecDeque;

    struct Host {
        app: Entity<NyaTermApp>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let canvas = self.app.update(cx, |app, cx| {
                app.terminal_canvas_for("s1".into(), cx).into_any_element()
            });
            div().size_full().flex().child(canvas)
        }
    }

    #[gpui::test]
    fn command_blocks_button_consumes_click_and_search_reveals_hidden_output(
        cx: &mut TestAppContext,
    ) {
        assert_command_rail_click(cx, 2, 0, false);
    }

    #[gpui::test]
    fn command_rail_middle_collapses_output_with_header_above_viewport(cx: &mut TestAppContext) {
        assert_command_rail_click(cx, 100, 90, false);
    }

    #[gpui::test]
    fn command_rail_tail_collapses_output_with_header_above_viewport(cx: &mut TestAppContext) {
        assert_command_rail_click(cx, 100, 100, false);
    }

    #[gpui::test]
    fn unwrapped_command_rail_middle_collapses_output_with_header_above_viewport(
        cx: &mut TestAppContext,
    ) {
        assert_command_rail_click(cx, 100, 90, true);
    }

    #[gpui::test]
    fn unwrapped_command_rail_tail_collapses_output_with_header_above_viewport(
        cx: &mut TestAppContext,
    ) {
        assert_command_rail_click(cx, 100, 100, true);
    }

    fn assert_command_rail_click(
        cx: &mut TestAppContext,
        output_lines: usize,
        clicked_source: usize,
        no_wrap: bool,
    ) {
        use nyaterm_core::models::settings::TerminalWrapMode;

        let scroll_offset = if clicked_source > 0 && clicked_source < output_lines {
            5
        } else {
            0
        };
        let dir = TestConfigDir::new("nyaterm-command-block-click");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, dir.path(), "s1");
        let id = app.update(cx, |app, _| {
            let text = format!(
                "$ \x1b]133;B\x07run\r\n\x1b]133;C\x07{}\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07",
                "output\r\n".repeat(output_lines),
            );
            app.terminal.seed_session_view("s1".into(), text.clone(), "UTF-8");
            let pipeline = &app.terminal.view.frame_pipeline;
            pipeline.set_logical_line_snapshots(no_wrap);
            pipeline.seed_session("s1", text, "UTF-8", 1000);
            // Keep the synthetic viewport inside the test window before its first resize.
            pipeline.resize_session("s1", 80, 8);
            pipeline.request_snapshot("s1", scroll_offset, false, Default::default());
            pipeline.flush_for_test();
            let mut events = VecDeque::new();
            pipeline.drain_events_into(&mut events, usize::MAX);
            let snapshot = events.into_iter().filter_map(|event| match event {
                TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot), _ => None,
            }).next_back().unwrap();
            let id = snapshot.command_blocks[0].id;
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.resize(80, 8);
            if scroll_offset > 0 {
                view.scrollback_snapshots.insert(scroll_offset, snapshot.clone());
            }
            view.frame_snapshot = Some(snapshot);
            view.scroll_offset = scroll_offset;
            view.render_degraded = false;
            view.output_burst_bytes = 0;
            let mut settings = app.settings.summary().clone();
            settings.terminal_show_line_numbers = false;
            settings.terminal_show_timestamps = false;
            settings.terminal_wrap_mode = if no_wrap {
                TerminalWrapMode::None
            } else {
                TerminalWrapMode::Character
            };
            app.settings.replace_summary(settings);
            id
        });
        let (_, ref mut vcx) = cx.add_window_view({
            let app = app.clone();
            move |window, cx| {
                let host = cx.new(|_| Host { app });
                nyaterm_ui::nya_root(host, window, cx)
            }
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let position = vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let geometry = app
                    .terminal_hit_test_geometry_for_session(Some("s1"), cx)
                    .unwrap();
                let snapshot = &geometry.snapshot;
                let source_start =
                    snapshot.total_rows - snapshot.display_offset - snapshot.row_count();
                if output_lines > 2 {
                    assert!(source_start + geometry.viewport_anchor_row > 0);
                }
                let source = clicked_source - source_start;
                let display = geometry.unwrapped.as_ref().map_or(source, |layout| {
                    layout.display_position(source, 0).unwrap().0
                });
                let y = geometry.visual_y_offset + geometry.cell_h * (display as f32 + 0.5);
                assert!(
                    y >= 0.0 && y < f32::from(geometry.bounds.size.height),
                    "rail click at {y} must fit viewport height {}",
                    f32::from(geometry.bounds.size.height),
                );
                point(
                    geometry.bounds.left() - px(11.0),
                    geometry.bounds.top() + px(y),
                )
            })
        });
        vcx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let view = &app.terminal.view.views["s1"];
                assert_eq!(view.command_blocks.selected, Some(id));
                assert!(view.command_blocks.collapsed.contains(&id));
                assert!(app.terminal.selection.selection.is_none());
                app.terminal.view.frame_pipeline.flush_for_test();
                let mut events = VecDeque::new();
                app.terminal
                    .view
                    .frame_pipeline
                    .drain_events_into(&mut events, usize::MAX);
                let folded = events
                    .into_iter()
                    .filter_map(|event| match event {
                        TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot),
                        _ => None,
                    })
                    .next_back()
                    .expect("folded snapshot after rail click");
                let index = folded.display_rows.as_ref().unwrap();
                assert_eq!(index.summary(1), Some(id));
                let top = index.top(
                    app.terminal.view.views["s1"].scroll_offset,
                    folded.viewport_rows,
                );
                assert!(
                    (top..top + folded.viewport_rows).contains(&1),
                    "folded summary stays visible"
                );
                app.reveal_terminal_absolute_line(1, cx);
                assert!(
                    !app.terminal.view.views["s1"]
                        .command_blocks
                        .collapsed
                        .contains(&id)
                );
            })
        });
    }

    #[gpui::test]
    fn command_rail_disable_expands_hidden_sessions_and_rejects_new_folds(cx: &mut TestAppContext) {
        use crate::models::terminal::command_blocks::CommandBlockAction;
        let dir = TestConfigDir::new("nyaterm-command-rail-disable");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, dir.path(), "s1");
        app.update(cx, |app, cx| {
            let text = "$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07";
            for session in ["s1", "background"] {
                app.terminal.seed_session_view(session.into(), text.into(), "UTF-8");
                let pipeline = &app.terminal.view.frame_pipeline;
                pipeline.seed_session(session, text, "UTF-8", 1000);
                pipeline.request_snapshot(session, 0, false, Default::default());
                pipeline.flush_for_test();
                let mut events = VecDeque::new();
                pipeline.drain_events_into(&mut events, usize::MAX);
                let snapshot = events.into_iter().filter_map(|event| match event {
                    TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot), _ => None,
                }).next_back().unwrap();
                let id = snapshot.command_blocks[0].id;
                let view = app.terminal.view.views.get_mut(session).unwrap();
                assert!(view.command_blocks.apply(CommandBlockAction::Toggle(id), &snapshot.command_blocks, snapshot.cursor.row));
                pipeline.set_collapsed_commands(session.into(), view.command_blocks.collapsed.clone());
                pipeline.request_snapshot(session, 0, false, Default::default());
                pipeline.flush_for_test();
                let mut events = VecDeque::new();
                pipeline.drain_events_into(&mut events, usize::MAX);
                let folded = events.into_iter().filter_map(|event| match event {
                    TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot), _ => None,
                }).next_back().unwrap();
                assert!(folded.display_rows.as_ref().unwrap().has_folds());
                view.frame_snapshot = Some(folded);
            }
            // Settings reload must take the same path as the display-menu toggle.
            let mut settings = app.settings.summary().clone();
            settings.terminal_show_command_blocks = false;
            app.apply_gpui_settings(settings, cx);
            assert_eq!(app.terminal_gutter_width_px_for_session(Some("s1")), 0.0);
            for session in ["s1", "background"] {
                let view = &app.terminal.view.views[session];
                assert!(view.command_blocks.collapsed.is_empty());
                assert!(view.frame_snapshot.as_ref().unwrap().display_rows.is_none());
                let id = view.frame_snapshot.as_ref().unwrap().command_blocks[0].id;
                app.terminal_command_block_action(session, CommandBlockAction::Toggle(id), cx);
                assert!(app.terminal.view.views[session].command_blocks.collapsed.is_empty());
                app.terminal.view.frame_pipeline.request_snapshot(session, 0, false, Default::default());
            }
            app.terminal.view.frame_pipeline.flush_for_test();
            let mut events = VecDeque::new();
            app.terminal.view.frame_pipeline.drain_events_into(&mut events, usize::MAX);
            let snapshots = events.into_iter().filter_map(|event| match event {
                TerminalFrameEvent::Snapshot(frame) => Some(frame), _ => None,
            }).collect::<Vec<_>>();
            for session in ["s1", "background"] {
                assert!(snapshots.iter().any(|frame| frame.session_id == session && frame.snapshot.display_rows.is_none()));
            }
            let mut settings = app.settings.summary().clone();
            settings.terminal_show_command_blocks = true;
            app.apply_gpui_settings(settings, cx);
            assert_eq!(app.terminal_gutter_width_px_for_session(Some("s1")), 19.0);
            assert!(app.terminal.view.views.values().all(|view| view.command_blocks.collapsed.is_empty()));
        });
    }

    #[gpui::test]
    fn collapsed_command_blocks_keep_popup_anchor_on_the_prompt(cx: &mut TestAppContext) {
        // The suggestion and credential popups anchor on the cursor cell, which
        // must be reported in folded display rows: collapsing a block above the
        // prompt hides its output rows and moves the prompt up on screen (#1259).
        let dir = TestConfigDir::new("nyaterm-fold-popup-anchor");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, dir.path(), "s1");
        let id = app.update(cx, |app, _| {
            let text = "$ \x1b]133;B\x07echo one\r\n\x1b]133;C\x07out1a\r\nout1b\r\n\x1b]133;D;0\x07\
                \x1b]133;A\x07$ \x1b]133;B\x07echo two\r\n\x1b]133;C\x07out2a\r\nout2b\r\n\x1b]133;D;0\x07\
                \x1b]133;A\x07$ \x1b]133;B\x07";
            app.terminal.seed_session_view("s1".into(), text.into(), "UTF-8");
            let pipeline = &app.terminal.view.frame_pipeline;
            pipeline.seed_session("s1", text, "UTF-8", 1000);
            pipeline.request_snapshot("s1", 0, false, Default::default());
            pipeline.flush_for_test();
            let mut events = VecDeque::new();
            pipeline.drain_events_into(&mut events, usize::MAX);
            let snapshot = events
                .into_iter()
                .filter_map(|event| match event {
                    TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot),
                    _ => None,
                })
                .next_back()
                .unwrap();
            let id = snapshot.command_blocks[0].id;
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.frame_snapshot = Some(snapshot);
            id
        });
        app.update(cx, |app, cx| {
            app.terminal_command_block_action(
                "s1",
                crate::models::terminal::command_blocks::CommandBlockAction::Toggle(id),
                cx,
            );
        });
        app.update(cx, |app, _| {
            let pipeline = &app.terminal.view.frame_pipeline;
            pipeline.flush_for_test();
            let mut events = VecDeque::new();
            pipeline.drain_events_into(&mut events, usize::MAX);
            let snapshot = events
                .into_iter()
                .filter_map(|event| match event {
                    TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot),
                    _ => None,
                })
                .next_back()
                .expect("folded snapshot after toggle");
            assert!(snapshot.display_rows.is_some());
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.frame_snapshot = Some(snapshot);
        });
        app.update(cx, |app, _| {
            // Seven source rows seed the prompt at source row 6; collapsing the
            // first block folds its two output rows into one summary row, so the
            // prompt sits on folded display row 5 with the viewport at the top.
            assert_eq!(app.active_terminal_cursor_cell(), (5, 2));
        });
    }
}
