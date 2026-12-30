//! Resolve snapshot-clipped line selections on the authoritative frame worker.

use gpui::Context;
use nyaterm_terminal::TerminalHistoryState;
use nyaterm_terminal::selection::TerminalSelection;
use nyaterm_terminal_runtime::frame::TerminalSelectionTextError;

use crate::features::NyaTermApp;
use crate::features::terminal::state::TerminalSelectionTextStatus;

impl NyaTermApp {
    pub(in crate::features) fn resolve_terminal_logical_line_selection(
        &mut self,
        session_id: String,
        absolute_row: usize,
        provisional: TerminalSelection,
        history: TerminalHistoryState,
        cx: &mut Context<Self>,
    ) {
        self.terminal.selection.text.key = Some((session_id.clone(), provisional));
        self.terminal.selection.text.status = TerminalSelectionTextStatus::ResolvingLine;
        let generation = self.terminal.selection.text.generation;
        let response = self
            .terminal
            .view
            .frame_pipeline
            .request_logical_line_selection(session_id.clone(), absolute_row, history);
        self.terminal.selection.text.task = Some(cx.spawn(async move |this, cx| {
            let mut result = Some(
                response
                    .await
                    .unwrap_or(Err(TerminalSelectionTextError::WorkerUnavailable)),
            );
            loop {
                let complete = this
                    .update(cx, |this, cx| {
                        if this.terminal.selection.text.generation != generation
                            || this.terminal.selection.session_id.as_deref()
                                != Some(session_id.as_str())
                        {
                            return true;
                        }
                        let Some(current) = this
                            .terminal
                            .view
                            .views
                            .get(&session_id)
                            .map(|view| view.history_state())
                        else {
                            this.terminal.selection.text.task = None;
                            this.terminal.selection.text.status =
                                TerminalSelectionTextStatus::Failed(
                                    TerminalSelectionTextError::MissingSession,
                                );
                            this.terminal.selection.text.pending_copy = None;
                            return true;
                        };
                        if let Some(Ok(frame)) = result.as_ref()
                            && current.changes_since(frame.history).is_none()
                            && frame.history.changes_since(current).is_some()
                        {
                            if let Some(view) = this.terminal.view.views.get_mut(&session_id)
                                && view.pending_snapshot_offsets.insert(0)
                            {
                                this.terminal.view.frame_pipeline.request_anchored_snapshot(
                                    session_id.clone(),
                                    0,
                                    current,
                                    false,
                                    this.settings
                                        .summary()
                                        .terminal_action_links_matchers
                                        .clone(),
                                    true,
                                );
                            }
                            this.drain_terminal_frame_events_for_input_wake(cx);
                            return false;
                        }
                        let expected = provisional.reanchored_history(history, current);
                        if expected.is_none() || this.terminal.selection.selection != expected {
                            result = Some(Err(TerminalSelectionTextError::StaleHistory));
                        }
                        let selection = result
                            .take()
                            .expect("line response committed once")
                            .and_then(|frame| {
                                frame
                                    .selection
                                    .reanchored_history(frame.history, current)
                                    .ok_or(TerminalSelectionTextError::StaleHistory)
                            });
                        this.terminal.selection.text.task = None;
                        match selection {
                            Ok(selection) => {
                                this.terminal.selection.selection = Some(selection);
                                this.terminal.selection.source_history = Some(current);
                                this.terminal.selection.text.invalidate_preserving_copy();
                                this.ensure_terminal_selection_text(cx);
                            }
                            Err(error) => {
                                this.terminal.selection.text.status =
                                    TerminalSelectionTextStatus::Failed(error);
                                if let Some(feedback) =
                                    this.terminal.selection.text.pending_copy.take()
                                {
                                    this.copy_terminal_selection_with_feedback(feedback, cx);
                                }
                            }
                        }
                        this.notify_terminal_selection_visual_only(&session_id, cx);
                        this.schedule_terminal_selected_occurrence_search(cx);
                        cx.notify();
                        true
                    })
                    .unwrap_or(true);
                if complete {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
            }
        }));
    }
}
