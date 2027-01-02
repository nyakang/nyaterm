use super::super::TerminalScrollVisualState;
use super::super::view_io::terminal_visual_display_offset;
use super::effects::terminal_effects_need_chrome_update;
use super::event_batch::{
    pending_terminal_frame_output_events, pop_terminal_frame_events_for_apply,
    terminal_frame_deferred_events_can_apply,
};
use super::requests::{
    terminal_scroll_enrichment_should_request, terminal_snapshot_frame_covers_scroll_target,
};
use crate::features::NyaTermApp;
use crate::features::terminal::terminal_search_runtime::terminal_search_index_for_position;
use crate::features::terminal::terminal_surface_entity::terminal_surface_paint_count;
use crate::models::{
    TerminalFrameEvent, TerminalFrameOutputEvent, TerminalFrameParts, TerminalFrameSearchEvent,
    TerminalFrameSearchKey, TerminalFrameSearchPurpose, TerminalFrameSnapshotEvent,
    TerminalFrameSnapshotPurpose, TerminalPresentation, TerminalViewState, TerminalWindowNode,
    TerminalWorkPolicy, WorkspacePaneNode, terminal_action_link_matcher_key,
    terminal_geometry_diagnostics_enabled, terminal_snapshot_matches_grid_geometry,
};
use gpui::Context;
use std::collections::HashMap;
use std::time::{Duration, Instant};

impl NyaTermApp {
    #[cfg(test)]
    pub(in crate::features) fn flush_terminal_frames_for_test(&mut self, cx: &mut Context<Self>) {
        self.terminal.view.frame_pipeline.flush_for_test();
        while self.terminal.view.frame_pipeline.queued_event_count() > 0
            || !self.terminal.view.pending_frame_events.is_empty()
        {
            self.drain_terminal_frame_events(cx);
        }
    }
    pub(in crate::features) fn drain_terminal_frame_events(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drain_terminal_frame_events_with_budget(
            cx,
            TERMINAL_FRAME_EVENT_DRAIN_BATCH,
            TERMINAL_FRAME_EVENT_DRAIN_WALL_BUDGET,
        )
    }
    pub(in crate::features) fn drain_terminal_frame_events_for_input_wake(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drain_terminal_frame_events_with_budget(
            cx,
            TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_BATCH,
            TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_WALL_BUDGET,
        )
    }
    pub(super) fn drain_terminal_frame_events_with_budget(
        &mut self,
        cx: &mut Context<Self>,
        max_events: usize,
        wall_budget: Duration,
    ) -> bool {
        let started_at = Instant::now();
        let mut dirty = false;
        let surface_paint_count_before = terminal_surface_paint_count();
        let mut drained_events = 0usize;
        let mut output_events = 0usize;
        let mut coalesced_output_events = 0usize;
        let mut accepted_bytes = 0usize;
        let mut max_apply_duration = Duration::ZERO;
        let mut dirty_surface_sessions = Vec::new();
        let mut scroll_position_surface_sessions = Vec::new();
        let visible_session_ids = self
            .visible_terminal_session_ids()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();

        self.fill_pending_terminal_frame_events(max_events);

        'drain: while drained_events < max_events {
            if self.terminal.view.pending_frame_events.is_empty()
                && self.fill_pending_terminal_frame_events(max_events) == 0
            {
                break;
            }

            let (session_event_backlog_active, session_event_queued_output_bytes) =
                self.shell.terminal_frame_input_pressure();
            let allow_deferred_events = terminal_frame_deferred_events_can_apply(
                session_event_backlog_active,
                session_event_queued_output_bytes,
                self.session.event_bridge_queued_output_bytes(),
                pending_terminal_frame_output_events(&self.terminal.view.pending_frame_events),
                self.terminal.view.frame_pipeline.queued_output_bytes(),
            );
            let (frames, coalesced) = pop_terminal_frame_events_for_apply(
                &mut self.terminal.view.pending_frame_events,
                &visible_session_ids,
                allow_deferred_events,
            );
            if frames.is_empty() {
                break;
            }
            coalesced_output_events = coalesced_output_events.saturating_add(coalesced);
            let mut frames = frames.into_iter();
            while let Some(frame) = frames.next() {
                if let TerminalFrameEvent::Output(output) = &frame {
                    output_events += 1;
                    accepted_bytes = accepted_bytes.saturating_add(output.accepted_bytes);
                }
                let apply_started_at = Instant::now();
                let result = self.apply_terminal_frame_event(frame, cx);
                dirty |= result.chrome_dirty;
                if let Some(surface_notify) = result.surface_notify {
                    push_unique_terminal_surface_notify(
                        &mut dirty_surface_sessions,
                        &mut scroll_position_surface_sessions,
                        surface_notify,
                    );
                }
                max_apply_duration = max_apply_duration.max(apply_started_at.elapsed());
                drained_events += 1;

                if drained_events >= max_events || started_at.elapsed() >= wall_budget {
                    // The entire run was removed up front. Keep its unprocessed
                    // tail ahead of later events, including snapshot barriers.
                    for pending in frames.rev() {
                        self.terminal.view.pending_frame_events.push_front(pending);
                    }
                    break 'drain;
                }
            }
        }

        if drained_events > 0 {
            self.shell.note_terminal_frame_apply(started_at);
        }
        let surface_notify_count =
            dirty_surface_sessions.len() + scroll_position_surface_sessions.len();
        for session_id in dirty_surface_sessions {
            self.sync_terminal_surface_paint(&session_id, cx);
            self.shell.note_terminal_surface_frame_notifies(1);
        }
        for session_id in scroll_position_surface_sessions {
            self.notify_terminal_scroll_position_only(&session_id, cx);
            self.shell.note_terminal_surface_frame_notifies(1);
        }
        let total_duration = started_at.elapsed();
        if (total_duration >= TERMINAL_FRAME_EVENT_DRAIN_SLOW_TOTAL
            || max_apply_duration >= TERMINAL_FRAME_EVENT_APPLY_SLOW)
            && self.should_log_slow_diagnostic("terminal_frame_event_drain", Instant::now())
        {
            let (layout_cache_hits, layout_cache_misses) = terminal_layout_cache_stats_for_sessions(
                &self.terminal.view.views,
                &visible_session_ids,
            );
            let surface_paint_delta =
                terminal_surface_paint_count().saturating_sub(surface_paint_count_before);
            tracing::warn!(
                diagnostic = "terminal_frame_event_drain",
                drained_events,
                output_events,
                coalesced_output_events,
                accepted_bytes,
                surface_notify_count,
                surface_paint_delta,
                layout_cache_hits,
                layout_cache_misses,
                connect_settle_active = self.shell.connect_settle_active(Instant::now()),
                pending_events = self.terminal.view.pending_frame_events.len(),
                total_ms = total_duration.as_millis(),
                max_apply_ms = max_apply_duration.as_millis(),
                "slow terminal frame event drain"
            );
        }
        dirty
    }
    pub(super) fn fill_pending_terminal_frame_events(&mut self, max_events: usize) -> usize {
        let room = max_events.saturating_sub(self.terminal.view.pending_frame_events.len());
        self.terminal
            .view
            .frame_pipeline
            .drain_events_into(&mut self.terminal.view.pending_frame_events, room)
    }
    pub(super) fn apply_terminal_frame_event(
        &mut self,
        event: TerminalFrameEvent,
        cx: &mut Context<Self>,
    ) -> TerminalFrameApplyResult {
        match event {
            TerminalFrameEvent::Output(frame) => self.apply_terminal_output_frame(frame, cx),
            TerminalFrameEvent::Rekeyed {
                old_id,
                new_id,
                success,
            } => TerminalFrameApplyResult {
                chrome_dirty: self
                    .complete_reconnected_session_frame(&old_id, &new_id, success, cx),
                surface_notify: None,
            },
            TerminalFrameEvent::Snapshot(snapshot) => {
                self.apply_terminal_snapshot_frame(snapshot, cx)
            }
            TerminalFrameEvent::CommandNavigation {
                session_id,
                result,
                frame,
            } => {
                if frame.layout_generation != self.terminal.view.frame_pipeline.layout_generation()
                {
                    return TerminalFrameApplyResult::default();
                }
                let stale = self
                    .terminal
                    .view
                    .views
                    .get(&session_id)
                    .is_some_and(|view| {
                        frame.revision < view.screen_revision
                            && view.frame_snapshot.as_ref().is_some_and(|live| {
                                live.command_navigation_revision
                                    != frame.snapshot.command_navigation_revision
                                    || live.command_navigation_target
                                        != frame.snapshot.command_navigation_target
                            })
                    });
                if !stale && self.session.active_id() == Some(session_id.as_str()) {
                    if result.selection.is_some() {
                        self.clear_terminal_selection(cx);
                    }
                    self.clear_terminal_scroll_residual_for_session(Some(&session_id));
                    self.set_terminal_scroll_offset_for_session_state_only(
                        Some(&session_id),
                        self.terminal.view.views.get(&session_id).map_or(
                            result.display_offset,
                            |view| {
                                view.history_state()
                                    .reanchor_offset(frame.snapshot.history, result.display_offset)
                            },
                        ),
                    );
                    self.apply_terminal_snapshot_frame(frame, cx);
                    if let Some((start, end)) = result.selection {
                        self.terminal.selection.session_id = Some(session_id.clone());
                        self.terminal.selection.selection =
                            Some(crate::models::TerminalSelection::from_range(
                                crate::models::TerminalBufferCellPos::new(start, 0),
                                crate::models::TerminalBufferCellPos::new(
                                    end,
                                    result.cols.saturating_sub(1),
                                ),
                            ));
                    }
                    self.ensure_terminal_selection_text(cx);
                    self.notify_terminal_surface_only(Some(&session_id), cx);
                }
                TerminalFrameApplyResult {
                    chrome_dirty: false,
                    surface_notify: None,
                }
            }
            TerminalFrameEvent::ClearExceptInput(snapshot) => {
                // This is a local presentation operation. A shell redraw (Ctrl+L)
                // can archive the retained prompt again and recreate scrollback.
                if let Some(view) = self.terminal.view.views.get_mut(&snapshot.session_id) {
                    view.clear_presentation_except_input(snapshot.revision, &snapshot.snapshot);
                }
                if self.session.active_id() == Some(snapshot.session_id.as_str()) {
                    self.terminal.view.output.clear();
                    self.terminal.view.scroll_offset = 0;
                }
                self.clear_terminal_scroll_residual_for_session(Some(&snapshot.session_id));
                self.apply_terminal_snapshot_frame(snapshot, cx)
            }
            TerminalFrameEvent::Search(search) => self.apply_terminal_search_frame(search, cx),
            TerminalFrameEvent::TriggerMatched {
                session_id,
                generation,
                rule_id,
            } => {
                self.handle_trigger_matched(session_id, generation, rule_id, cx);
                TerminalFrameApplyResult::default()
            }
        }
    }
    pub(super) fn apply_terminal_output_frame(
        &mut self,
        frame: TerminalFrameOutputEvent,
        cx: &mut Context<Self>,
    ) -> TerminalFrameApplyResult {
        let TerminalFrameOutputEvent {
            layout_generation,
            session_id,
            visible_text,
            recording_text_bytes,
            snapshot,
            action_links,
            protocol_state,
            effects,
            command_running,
            accepted_bytes,
            skipped_output_bytes,
            revision,
            snapshot_duration,
            snapshot_stats,
            process_duration,
        } = frame;
        if !self.session.has_session(&session_id) {
            return TerminalFrameApplyResult::default();
        }
        self.terminal
            .editing
            .sessions
            .entry(session_id.clone())
            .or_default()
            .command_running = command_running;
        // Output effects and text remain ordered even when their picture predates
        // the current preview. Only presentation data is rejected.
        let layout_current =
            layout_generation == self.terminal.view.frame_pipeline.layout_generation();
        let snapshot = snapshot.filter(|_| layout_current);
        let action_links = action_links.filter(|_| layout_current);
        let snapshot = if !self.settings.summary().terminal_show_command_blocks
            || self
                .terminal
                .view
                .views
                .get(&session_id)
                .is_some_and(|view| view.command_blocks.collapsed.is_empty())
        {
            snapshot.map(crate::models::terminal::command_blocks::expanded_command_snapshot)
        } else {
            snapshot
        };
        let has_snapshot = snapshot.is_some();
        if terminal_geometry_diagnostics_enabled() {
            tracing::info!(
                diagnostic = "terminal_frame_geometry",
                frame_kind = "output",
                session_id = %session_id,
                revision,
                snapshot_rows = snapshot.as_ref().map(|snapshot| snapshot.row_count()),
                viewport_rows = snapshot.as_ref().map(|snapshot| snapshot.viewport_rows),
                scrollback_len = snapshot.as_ref().map(|snapshot| snapshot.scrollback_len),
                total_rows = snapshot.as_ref().map(|snapshot| snapshot.total_rows),
                "terminal output frame geometry"
            );
        }
        if let Some(recording) = self
            .commands
            .macros
            .recording
            .as_mut()
            .filter(|recording| recording.session == session_id)
        {
            if effects.shell_command_finished {
                recording.recorder.command_finished();
            }
            if skipped_output_bytes > 0
                || effects
                    .shell_lifecycle
                    .contains(&nyaterm_terminal::ShellLifecycleEvent::Lost)
            {
                recording.recorder.set_paused(true);
            }
        }
        self.observe_recording_prompt_output(&session_id, &visible_text);
        let is_active = self.session.active_id() == Some(session_id.as_str());
        if is_active
            && accepted_bytes > 0
            && self.terminal.assist.observe_credential_prompt_output()
        {
            cx.notify();
        }
        let surface_visible = self.terminal_session_has_visible_surface(&session_id);
        let presentation = TerminalPresentation::resolve(is_active, surface_visible);
        let work_policy = TerminalWorkPolicy::for_presentation(presentation);
        let is_visible = work_policy.surface_notify;
        if is_visible && accepted_bytes > 0 && !self.shell.connect_settle_active(Instant::now()) {
            self.enter_connect_settle();
        }
        let effects_need_chrome_update = terminal_effects_need_chrome_update(&effects);
        // Under output pressure, skip retaining full snapshots for hidden tabs.
        // Worker may already omit snapshot for low-priority sessions.
        let keep_hidden_snapshot = !self.runtime_output_pressure_active();
        let mut need_live_snapshot = false;
        let mut shell_edit_snapshot_available = false;
        let (unread_changed, output_scroll_offset) = {
            let view = self
                .terminal
                .view
                .views
                .entry(session_id.clone())
                .or_insert_with(TerminalViewState::new);
            let unread_changed = !self.security.screen_locked()
                && view.attention.observe(
                    self.settings.summary(),
                    self.terminal.window_active,
                    surface_visible,
                    accepted_bytes > 0,
                    effects.bell,
                );
            let snapshot = snapshot.filter(|snapshot| {
                terminal_snapshot_matches_grid_geometry(
                    snapshot.as_ref(),
                    view.screen.cols(),
                    view.screen.rows(),
                )
            });
            if !layout_current {
                view.apply_output_from_previous_layout(
                    &visible_text,
                    protocol_state,
                    accepted_bytes,
                    skipped_output_bytes,
                    revision,
                );
                need_live_snapshot = is_visible;
            } else if is_visible {
                if let Some(snapshot) = snapshot {
                    shell_edit_snapshot_available = true;
                    view.apply_terminal_frame_parts(TerminalFrameParts {
                        visible_text: &visible_text,
                        snapshot,
                        action_links,
                        protocol_state,
                        accepted_bytes,
                        skipped_output_bytes,
                        revision,
                    });
                } else {
                    // Priority lag: visible surface without a snapshot yet — keep
                    // protocol/revision current and request a live snapshot.
                    view.apply_terminal_background_frame_parts(
                        &visible_text,
                        None,
                        None,
                        protocol_state,
                        skipped_output_bytes,
                        revision,
                    );
                    if accepted_bytes > 0 {
                        view.output_burst_bytes =
                            view.output_burst_bytes.saturating_add(accepted_bytes);
                        view.enter_render_degraded_mode();
                    }
                    if view.scroll_offset > 0 {
                        view.has_new_while_scrolled = true;
                    }
                    need_live_snapshot = true;
                }
            } else {
                let retain = keep_hidden_snapshot.then_some(snapshot).flatten();
                shell_edit_snapshot_available = retain.is_some();
                view.apply_terminal_background_frame_parts(
                    &visible_text,
                    retain,
                    if keep_hidden_snapshot {
                        action_links
                    } else {
                        None
                    },
                    protocol_state,
                    skipped_output_bytes,
                    revision,
                );
            }
            (unread_changed, view.scroll_offset)
        };
        self.reanchor_terminal_selection_for_session(&session_id, cx);
        if shell_edit_snapshot_available {
            if let Some(state) = self.terminal.editing.sessions.get_mut(&session_id) {
                state.awaiting_snapshot = false;
            }
            self.reconcile_shell_editing(&session_id, cx);
        } else if accepted_bytes > 0 {
            let state = self
                .terminal
                .editing
                .sessions
                .entry(session_id.clone())
                .or_default();
            if state.model.phase == nyaterm_core::terminal::editing::EditPhase::Ready {
                state.invalidate();
            } else {
                state.mapping = None;
                state.selection = None;
                state.selection_origin_version = None;
                state.model.queued_cursor = None;
            }
            state.awaiting_snapshot = true;
        }
        if output_scroll_offset == 0 {
            self.clear_terminal_scroll_residual_for_session(Some(&session_id));
        }
        if need_live_snapshot {
            self.request_terminal_live_snapshot(&session_id);
        }
        if is_visible && output_scroll_offset == 0 && accepted_bytes > 0 {
            self.schedule_terminal_live_scrollback_prefetch(session_id.clone(), cx);
        }
        if effects.bell || effects_need_chrome_update {
            self.apply_terminal_effects(&session_id, effects, command_running, cx);
        }
        if process_duration >= Duration::from_millis(20)
            && self.should_log_slow_diagnostic("terminal_frame_processor", Instant::now())
        {
            tracing::warn!(
                diagnostic = "terminal_frame_processor",
                session_id = %session_id,
                accepted_bytes,
                skipped_output_bytes,
                visible_text_bytes = visible_text.len(),
                recording_text_bytes,
                snapshot_ms = snapshot_duration.as_millis(),
                snapshot_reused_rows = snapshot_stats.reused_rows,
                snapshot_rebuilt_rows = snapshot_stats.rebuilt_rows,
                snapshot_inspected_rows = snapshot_stats.inspected_rows,
                process_ms = process_duration.as_millis(),
                "slow terminal frame processing"
            );
        }
        if has_snapshot {
            tracing::debug!(
                diagnostic = "terminal_frame_snapshot_rows",
                session_id = %session_id,
                snapshot_us = snapshot_duration.as_micros(),
                snapshot_reused_rows = snapshot_stats.reused_rows,
                snapshot_rebuilt_rows = snapshot_stats.rebuilt_rows,
                snapshot_inspected_rows = snapshot_stats.inspected_rows,
                "terminal frame snapshot row reuse"
            );
        }
        let surface_notify = terminal_output_frame_surface_notify(
            presentation,
            output_scroll_offset,
            accepted_bytes,
        );
        let chrome_notify =
            terminal_output_frame_needs_chrome_notify(unread_changed, effects_need_chrome_update);
        if chrome_notify {
            self.shell.note_terminal_chrome_frame_notify();
        }
        // Only chrome dirtiness bubbles to NyaTermApp full-shell notify.
        TerminalFrameApplyResult {
            chrome_dirty: chrome_notify,
            surface_notify: surface_notify.map(|notify| notify.with_session(session_id)),
        }
    }
    pub(in crate::features) fn terminal_session_has_visible_surface(
        &self,
        session_id: &str,
    ) -> bool {
        if session_id.is_empty() {
            return false;
        }
        self.visible_terminal_session_ids().contains(&session_id)
    }
    pub(in crate::features) fn visible_terminal_session_ids(&self) -> Vec<&str> {
        if self.shell.pane_focus_mode() {
            if self.session.start_has_active_pending() || self.session.start_has_active_failed() {
                return Vec::new();
            }
            return self
                .session
                .active_id()
                .filter(|id| !self.shell.session_tab_is_hidden(id))
                .into_iter()
                .collect();
        }
        if let Some(root) = self.shell.terminal_window_tree_ref() {
            let mut visible = terminal_window_node_visible_tab_ids(root);
            if (self.session.start_has_active_pending() || self.session.start_has_active_failed())
                && let Some(group) = self.current_terminal_group()
            {
                visible.retain(|tab| root.leaf_for_tab(tab) != Some(group.as_str()));
            }
            // A tab whose content is a projected pane tree (tmux control mode
            // or a workspace split) renders its leaves inside the tab — those
            // sessions are on screen too. Without them the frame worker
            // deprioritizes pane snapshots and pane echoes only surface on
            // lazy live-snapshot fetches.
            let pane_roots = self.shell.workspace_pane_roots();
            let pane_leaves: Vec<&str> = visible
                .iter()
                .filter_map(|tab| pane_roots.get(*tab))
                .flat_map(workspace_pane_node_visible_session_ids)
                .filter(|id| !self.shell.session_tab_is_hidden(id))
                .collect();
            visible.extend(pane_leaves);
            return visible;
        }
        if let Some(root) = self.shell.workspace_split() {
            return workspace_pane_node_visible_session_ids(root)
                .into_iter()
                .filter(|id| !self.shell.session_tab_is_hidden(id))
                .collect();
        }
        self.session
            .active_id()
            .filter(|id| !self.shell.session_tab_is_hidden(id))
            .into_iter()
            .collect()
    }
    pub(super) fn apply_terminal_snapshot_frame(
        &mut self,
        mut frame: TerminalFrameSnapshotEvent,
        cx: &mut Context<Self>,
    ) -> TerminalFrameApplyResult {
        // Check before completing an offset: an old reply must not clear a new request.
        if frame.layout_generation != self.terminal.view.frame_pipeline.layout_generation() {
            return TerminalFrameApplyResult::default();
        }
        if !self.settings.summary().terminal_show_command_blocks
            || self
                .terminal
                .view
                .views
                .get(&frame.session_id)
                .is_some_and(|view| view.command_blocks.collapsed.is_empty())
        {
            frame.snapshot =
                crate::models::terminal::command_blocks::expanded_command_snapshot(frame.snapshot);
        }
        let current_revision = {
            let Some(view) = self.terminal.view.views.get_mut(&frame.session_id) else {
                return TerminalFrameApplyResult::default();
            };
            view.complete_snapshot_request(frame.offset);
            // A replay's recorded resize events are authoritative. Adopt only
            // fresh live snapshots so a late scrollback reply cannot resize it.
            if crate::models::is_playback_session_id(&frame.session_id)
                && frame.offset == 0
                && frame.revision >= view.screen_revision
                && !terminal_snapshot_matches_grid_geometry(
                    &frame.snapshot,
                    view.screen.cols(),
                    view.screen.rows(),
                )
            {
                view.screen.resize(
                    frame.snapshot.cols as u16,
                    frame.snapshot.viewport_rows as u16,
                );
                view.clear_scrollback_query_caches();
            }
            if !terminal_snapshot_matches_grid_geometry(
                frame.snapshot.as_ref(),
                view.screen.cols(),
                view.screen.rows(),
            ) {
                return TerminalFrameApplyResult::default();
            }
            view.screen_revision
        };
        if frame.offset > 0 {
            let view = self
                .terminal
                .view
                .views
                .get(&frame.session_id)
                .expect("snapshot session exists");
            let history = view.history_state();
            let stale_live_rows = frame.revision < current_revision
                && frame
                    .snapshot
                    .total_rows
                    .saturating_sub(frame.snapshot.display_offset)
                    > frame.snapshot.history.scrollback_len;
            if frame.snapshot.history != history || stale_live_rows {
                let Some(change) = history.changes_since(frame.snapshot.history) else {
                    return TerminalFrameApplyResult::default();
                };
                let rebased = (!stale_live_rows)
                    .then(|| frame.snapshot.reanchored_history(history))
                    .flatten();
                let Some(rebased) = rebased else {
                    let residual =
                        self.terminal_scroll_residual_for_session(Some(&frame.session_id));
                    let state = TerminalScrollVisualState {
                        session_id: frame.session_id.clone(),
                        history,
                        scroll_offset: view.scroll_offset,
                        scroll_residual_lines: residual,
                        display_offset: terminal_visual_display_offset(
                            view.scroll_offset,
                            residual,
                            history.scrollback_len,
                        ),
                        scrollback_len: history.scrollback_len,
                        viewport_rows: history.viewport_rows,
                        has_new_while_scrolled: view.has_new_while_scrolled,
                        performance_overlay: view.performance_overlay,
                        skipped_output_chars: view.skipped_output_chars,
                    };
                    if let Some(surface) =
                        self.terminal.view.surfaces.get(&frame.session_id).cloned()
                    {
                        surface.update(cx, |surface, cx| {
                            let changed = if frame.snapshot.logical_lines.is_some() {
                                surface.apply_retained_logical_frame(frame.snapshot.clone(), &state)
                            } else {
                                surface.advance_history(history);
                                surface.retain_surviving_prefetched_rows(&frame.snapshot);
                                surface.apply_scroll_visual_state(state.clone())
                            };
                            if changed {
                                cx.notify();
                            }
                        });
                    }
                    return TerminalFrameApplyResult::default();
                };
                frame.offset = history.reanchor_offset(frame.snapshot.history, frame.offset);
                if let Some(links) = frame.action_links.as_mut() {
                    if let (Some(start), Some(end)) = (
                        links.absolute_start_row.checked_sub(change.evicted),
                        links.absolute_end_row.checked_sub(change.evicted),
                    ) {
                        links.absolute_start_row = start;
                        links.absolute_end_row = end;
                    } else {
                        frame.action_links = None;
                    }
                }
                frame.snapshot = std::sync::Arc::new(rebased);
                // Row-relative highlights remain valid; no matching work is repeated.
            }
        } else if frame.revision < current_revision {
            return TerminalFrameApplyResult::default();
        }
        if terminal_geometry_diagnostics_enabled() {
            let frame_kind = match frame.purpose {
                TerminalFrameSnapshotPurpose::Paint => "snapshot",
                TerminalFrameSnapshotPurpose::ActionLinkEnrichment => "action_link_enrichment",
            };
            tracing::info!(
                diagnostic = "terminal_frame_geometry",
                frame_kind,
                session_id = %frame.session_id,
                revision = frame.revision,
                offset = frame.offset,
                snapshot_rows = frame.snapshot.row_count(),
                viewport_rows = frame.snapshot.viewport_rows,
                scrollback_len = frame.snapshot.scrollback_len,
                total_rows = frame.snapshot.total_rows,
                action_link_rows = frame.action_links.as_ref().map(|links| links.cell_ranges_by_line.iter().filter(|ranges| !ranges.is_empty()).count()).unwrap_or(0),
                "terminal snapshot frame geometry"
            );
        }
        let Some(view) = self.terminal.view.views.get_mut(&frame.session_id) else {
            return TerminalFrameApplyResult::default();
        };
        if frame.offset > 0
            && frame.revision < view.screen_revision
            && let Some(live) = view.frame_snapshot.as_ref()
        {
            let snapshot = std::sync::Arc::make_mut(&mut frame.snapshot);
            snapshot.command_navigation_target = live.command_navigation_target;
            snapshot.command_navigation_revision = live.command_navigation_revision;
        }
        if frame.offset == 0 {
            // Live viewport recovery for sessions that had worker snapshot skipped.
            view.apply_terminal_live_snapshot_frame(
                frame.snapshot.clone(),
                frame.action_links,
                frame.revision,
            );
            if let Some(protocol_state) = frame.protocol_state {
                view.protocol_state = protocol_state;
            }
        } else {
            if !view
                .history_state()
                .preserves_coordinates_from(frame.snapshot.history)
            {
                return TerminalFrameApplyResult::default();
            }
            view.remember_scrollback_snapshot(frame.offset, frame.snapshot.clone());
            if let Some(action_links) = frame.action_links {
                view.scrollback_action_links
                    .insert(frame.offset, action_links);
            } else {
                view.scrollback_action_links.remove(&frame.offset);
            }
            view.prune_scrollback_snapshot_cache(frame.offset);
        }
        self.reanchor_terminal_selection_for_session(&frame.session_id, cx);
        if frame.offset == 0 {
            if let Some(state) = self.terminal.editing.sessions.get_mut(&frame.session_id) {
                state.awaiting_snapshot = false;
            }
            self.reconcile_shell_editing(&frame.session_id, cx);
        }
        if frame.process_duration >= Duration::from_millis(20)
            && self.should_log_slow_diagnostic("terminal_frame_snapshot", Instant::now())
        {
            tracing::warn!(
                diagnostic = "terminal_frame_snapshot",
                session_id = %frame.session_id,
                offset = frame.offset,
                revision = frame.revision,
                snapshot_ms = frame.snapshot_duration.as_millis(),
                snapshot_reused_rows = frame.snapshot_stats.reused_rows,
                snapshot_rebuilt_rows = frame.snapshot_stats.rebuilt_rows,
                snapshot_inspected_rows = frame.snapshot_stats.inspected_rows,
                action_link_reused_rows = frame.action_link_stats.reused_rows,
                action_link_rebuilt_rows = frame.action_link_stats.rebuilt_rows,
                process_ms = frame.process_duration.as_millis(),
                "slow terminal frame snapshot"
            );
        }
        tracing::debug!(
            diagnostic = "terminal_frame_snapshot_rows",
            session_id = %frame.session_id,
            offset = frame.offset,
            snapshot_us = frame.snapshot_duration.as_micros(),
            snapshot_reused_rows = frame.snapshot_stats.reused_rows,
            snapshot_rebuilt_rows = frame.snapshot_stats.rebuilt_rows,
            snapshot_inspected_rows = frame.snapshot_stats.inspected_rows,
            action_link_reused_rows = frame.action_link_stats.reused_rows,
            action_link_rebuilt_rows = frame.action_link_stats.rebuilt_rows,
            "terminal frame snapshot row reuse"
        );
        // Snapshot applies only dirties the surface, not chrome.
        let current_action_link_matcher_key = self
            .settings
            .summary()
            .terminal_action_links_enabled
            .then(|| {
                terminal_action_link_matcher_key(
                    true,
                    &self.settings.summary().terminal_action_links_matchers,
                )
            });
        let should_paint = self.terminal_session_has_visible_surface(&frame.session_id)
            && self
                .terminal
                .view
                .views
                .get(&frame.session_id)
                .is_some_and(|view| {
                    terminal_snapshot_frame_covers_scroll_target(
                        frame.offset,
                        frame.snapshot.as_ref(),
                        view.scroll_offset,
                        self.terminal_scroll_residual_for_session(Some(&frame.session_id)),
                        view.scrollback_len_for_ui(),
                        view.viewport_rows_for_ui(),
                    )
                });
        if !should_paint
            && self.terminal_session_has_visible_surface(&frame.session_id)
            && let Some(surface) = self.terminal.view.surfaces.get(&frame.session_id).cloned()
        {
            let snapshot = frame.snapshot.clone();
            surface.update(cx, |surface, _cx| {
                surface.retain_prefetched_snapshot(snapshot);
            });
        }
        let should_request_scroll_enrichment = terminal_scroll_enrichment_should_request(
            should_paint,
            frame.offset,
            current_action_link_matcher_key,
            self.terminal.view.views.get(&frame.session_id),
            Some(frame.snapshot.as_ref()),
        );
        if should_request_scroll_enrichment {
            let session_id = frame.session_id.clone();
            let _ = self.request_terminal_frame_snapshot_for_scroll_enrichment(
                session_id.as_str(),
                frame.offset,
                Some(frame.snapshot.as_ref()),
            );
        }
        TerminalFrameApplyResult {
            chrome_dirty: false,
            surface_notify: if should_paint {
                Some(TerminalSurfaceFrameNotify::Full(frame.session_id))
            } else {
                None
            },
        }
    }
    pub(super) fn apply_terminal_search_frame(
        &mut self,
        frame: TerminalFrameSearchEvent,
        cx: &mut Context<Self>,
    ) -> TerminalFrameApplyResult {
        let session_id = frame.session_id.clone();
        let result_key = frame.result.key.clone();
        if matches!(
            frame.purpose,
            TerminalFrameSearchPurpose::Find | TerminalFrameSearchPurpose::FindVisible { .. }
        ) && (!self.terminal.search.open
            || self.session.active_id() != Some(session_id.as_str())
            || self.terminal_search_key().as_ref() != Some(&result_key))
        {
            return TerminalFrameApplyResult::default();
        }
        let previous_position = if frame.purpose == TerminalFrameSearchPurpose::Find {
            let matches = self.terminal_buffer_matches().unwrap_or_default();
            self.terminal_buffer_occurrence_ranges()
                .get(self.terminal.search.active_index)
                .and_then(|range| matches.get(range.start))
                .map(|m| (m.line_index, m.start_col))
        } else {
            None
        };
        let selected_occurrence_frame_is_current = terminal_selected_occurrence_frame_is_current(
            self.terminal
                .selection
                .selected_occurrence
                .session_id
                .as_deref(),
            self.terminal.selection.selected_occurrence.query.as_deref(),
            self.terminal
                .view
                .views
                .get(&frame.session_id)
                .and_then(|view| view.pending_selected_occurrence_key.as_ref()),
            self.terminal
                .view
                .views
                .get(&frame.session_id)
                .and_then(|view| view.pending_selected_occurrence_visible_key.as_ref()),
            frame.session_id.as_str(),
            frame.purpose,
            &frame.result.key,
        );
        let Some((current_revision, result_applied)) = self
            .terminal
            .view
            .views
            .get_mut(&frame.session_id)
            .map(|view| {
                let current_revision = view.screen_revision;
                let result_applied = terminal_apply_search_result_to_view(
                    view,
                    frame.purpose,
                    &frame.result,
                    selected_occurrence_frame_is_current,
                );
                (current_revision, result_applied)
            })
        else {
            return TerminalFrameApplyResult::default();
        };
        if frame.process_duration >= Duration::from_millis(20)
            && self.should_log_slow_diagnostic("terminal_frame_search", Instant::now())
        {
            let match_count = frame
                .result
                .matches
                .as_ref()
                .map(|matches| matches.len())
                .unwrap_or(0);
            tracing::warn!(
                diagnostic = "terminal_frame_search",
                session_id = %frame.session_id,
                query_len = frame.result.key.query.len(),
                revision = frame.result.revision,
                current_revision,
                stale = !result_applied,
                match_count,
                process_ms = frame.process_duration.as_millis(),
                "slow terminal frame search"
            );
        }
        if !result_applied {
            return TerminalFrameApplyResult::default();
        }
        if matches!(
            frame.purpose,
            TerminalFrameSearchPurpose::Find | TerminalFrameSearchPurpose::FindVisible { .. }
        ) {
            let matches = self.terminal_buffer_matches().unwrap_or_default();
            let occurrences = self.terminal_buffer_occurrence_ranges();
            if let Some(position) = self.terminal.search.initial_anchor.or(previous_position)
                && !occurrences.is_empty()
            {
                self.terminal.search.active_index =
                    terminal_search_index_for_position(&matches, &occurrences, position);
                if self.terminal.search.initial_anchor.take().is_some() {
                    let hit = &matches[occurrences[self.terminal.search.active_index].start];
                    if !self.terminal_search_hit_visible(hit.line_index) {
                        self.reveal_terminal_absolute_line(hit.line_index, cx);
                    }
                }
            }
        }
        let is_visible = self.terminal_session_has_visible_surface(&session_id);
        if matches!(
            frame.purpose,
            TerminalFrameSearchPurpose::Find | TerminalFrameSearchPurpose::FindVisible { .. }
        ) {
            let current_search_key = self.terminal_search_key();
            terminal_search_frame_apply_result(
                session_id,
                true,
                is_visible,
                self.session.active_id(),
                self.terminal.search.open,
                TerminalFrameSearchKeys {
                    current: current_search_key.as_ref(),
                    result: &result_key,
                },
            )
        } else {
            TerminalFrameApplyResult {
                chrome_dirty: false,
                surface_notify: is_visible.then_some(TerminalSurfaceFrameNotify::Full(session_id)),
            }
        }
    }
    pub(in crate::features) fn decode_session_output_for_recording(
        &mut self,
        session_id: &str,
        data: &[u8],
    ) -> String {
        let encoding = self.effective_session_encoding(session_id);
        let view = self
            .terminal
            .view
            .views
            .entry(session_id.to_string())
            .or_insert_with(TerminalViewState::new);
        if let Err(error) = view.recording_decoder.set_encoding(&encoding) {
            tracing::warn!(%error, "terminal encoding configuration rejected");
        }
        view.recording_decoder.decode_output_text(data)
    }
}
pub(super) fn push_unique_terminal_surface_session(sessions: &mut Vec<String>, session_id: String) {
    if !sessions.iter().any(|existing| existing == &session_id) {
        sessions.push(session_id);
    }
}
pub(super) fn push_unique_terminal_surface_notify(
    full_sessions: &mut Vec<String>,
    scroll_position_sessions: &mut Vec<String>,
    notify: TerminalSurfaceFrameNotify,
) {
    match notify {
        TerminalSurfaceFrameNotify::Full(session_id) => {
            scroll_position_sessions.retain(|existing| existing != &session_id);
            push_unique_terminal_surface_session(full_sessions, session_id);
        }
        TerminalSurfaceFrameNotify::ScrollPositionOnly(session_id) => {
            if !full_sessions.iter().any(|existing| existing == &session_id) {
                push_unique_terminal_surface_session(scroll_position_sessions, session_id);
            }
        }
    }
}
pub(super) fn terminal_layout_cache_stats_for_sessions(
    terminal_views: &HashMap<String, TerminalViewState>,
    session_ids: &[String],
) -> (u64, u64) {
    let mut hits = 0u64;
    let mut misses = 0u64;
    for session_id in session_ids {
        let Some(view) = terminal_views.get(session_id) else {
            continue;
        };
        let Ok(cache) = view.render_cache.layout_cache.lock() else {
            continue;
        };
        hits = hits.saturating_add(cache.hits);
        misses = misses.saturating_add(cache.misses);
    }
    (hits, misses)
}
pub(super) fn workspace_pane_node_visible_session_ids(root: &WorkspacePaneNode) -> Vec<&str> {
    let mut ids = Vec::new();
    collect_workspace_pane_node_visible_session_ids(root, &mut ids);
    ids
}
pub(super) fn collect_workspace_pane_node_visible_session_ids<'a>(
    node: &'a WorkspacePaneNode,
    ids: &mut Vec<&'a str>,
) {
    match node {
        WorkspacePaneNode::Leaf { session_id, .. } => {
            ids.push(session_id.as_str());
        }
        WorkspacePaneNode::Split { first, second, .. } => {
            collect_workspace_pane_node_visible_session_ids(first, ids);
            collect_workspace_pane_node_visible_session_ids(second, ids);
        }
    }
}
pub(super) fn terminal_output_frame_surface_notify(
    presentation: TerminalPresentation,
    scroll_offset: usize,
    accepted_bytes: usize,
) -> Option<TerminalSurfaceFrameNotify> {
    let policy = TerminalWorkPolicy::for_presentation(presentation);
    if !policy.surface_notify || accepted_bytes == 0 {
        return None;
    }
    if scroll_offset > 0 {
        Some(TerminalSurfaceFrameNotify::ScrollPositionOnly(String::new()))
    } else {
        Some(TerminalSurfaceFrameNotify::Full(String::new()))
    }
}
pub(super) fn terminal_output_frame_needs_chrome_notify(
    unread_changed: bool,
    effects_need_ui_apply: bool,
) -> bool {
    // Chrome-level notify only: unread badges / effects that change shell chrome.
    // Visible grid updates are handled by TerminalSurface entity notify.
    unread_changed || effects_need_ui_apply
}
pub(super) fn terminal_search_frame_apply_result(
    session_id: String,
    is_current_revision: bool,
    is_visible: bool,
    active_session_id: Option<&str>,
    search_open: bool,
    keys: TerminalFrameSearchKeys<'_>,
) -> TerminalFrameApplyResult {
    let updates_active_buffer_search = is_current_revision
        && is_visible
        && search_open
        && active_session_id == Some(session_id.as_str())
        && keys.current == Some(keys.result);
    TerminalFrameApplyResult {
        // Search-bar count/status is shell chrome. Terminal highlights are owned
        // by the surface entity, so notify both only for the visible active
        // query instead of letting background/stale search frames repaint the
        // whole app.
        chrome_dirty: updates_active_buffer_search,
        surface_notify: updates_active_buffer_search
            .then_some(TerminalSurfaceFrameNotify::Full(session_id)),
    }
}
pub(super) fn terminal_selected_occurrence_frame_is_current(
    current_session_id: Option<&str>,
    current_query: Option<&str>,
    pending_key: Option<&TerminalFrameSearchKey>,
    pending_visible_key: Option<&TerminalFrameSearchKey>,
    frame_session_id: &str,
    purpose: TerminalFrameSearchPurpose,
    result_key: &TerminalFrameSearchKey,
) -> bool {
    let pending_matches = match purpose {
        TerminalFrameSearchPurpose::SelectedOccurrenceVisible { .. } => {
            pending_visible_key == Some(result_key)
        }
        TerminalFrameSearchPurpose::SelectedOccurrence => pending_key == Some(result_key),
        TerminalFrameSearchPurpose::Find | TerminalFrameSearchPurpose::FindVisible { .. } => false,
    };
    current_session_id == Some(frame_session_id)
        && current_query == Some(result_key.query.as_str())
        && pending_matches
}
pub(super) fn terminal_apply_search_result_to_view(
    view: &mut TerminalViewState,
    purpose: TerminalFrameSearchPurpose,
    result: &crate::models::TerminalFrameSearchResult,
    selected_occurrence_is_current: bool,
) -> bool {
    match purpose {
        TerminalFrameSearchPurpose::Find => {
            if view.pending_search_key.as_ref() == Some(&result.key) {
                view.pending_search_key = None;
                view.pending_search_at = None;
            }
        }
        TerminalFrameSearchPurpose::FindVisible {
            absolute_start,
            absolute_end,
        } => {
            if view
                .pending_search_visible
                .as_ref()
                .is_some_and(|(key, start, end, _, _)| {
                    key == &result.key && *start == absolute_start && *end == absolute_end
                })
            {
                view.pending_search_visible = None;
            }
        }
        TerminalFrameSearchPurpose::SelectedOccurrenceVisible { .. } => {
            if view.pending_selected_occurrence_visible_key.as_ref() == Some(&result.key) {
                view.pending_selected_occurrence_visible_key = None;
            }
        }
        TerminalFrameSearchPurpose::SelectedOccurrence => {
            if view.pending_selected_occurrence_key.as_ref() == Some(&result.key) {
                view.pending_selected_occurrence_key = None;
            }
        }
    }
    if purpose == TerminalFrameSearchPurpose::Find && result.revision < view.screen_revision {
        let mut retained = result.clone();
        if !retained.retain_stable_history(view.history_state(), view.screen_revision) {
            return false;
        }
        view.search_result = Some(retained);
        return true;
    }
    if result.revision != view.screen_revision
        || (matches!(
            purpose,
            TerminalFrameSearchPurpose::SelectedOccurrenceVisible { .. }
                | TerminalFrameSearchPurpose::SelectedOccurrence
        ) && !selected_occurrence_is_current)
    {
        return false;
    }
    match purpose {
        TerminalFrameSearchPurpose::Find => view.search_result = Some(result.clone()),
        TerminalFrameSearchPurpose::FindVisible {
            absolute_start,
            absolute_end,
        } => {
            view.search_visible_result = Some(result.clone());
            view.search_visible_range = Some((absolute_start, absolute_end));
        }
        TerminalFrameSearchPurpose::SelectedOccurrenceVisible { .. } => {
            view.selected_occurrence_visible_result = Some(result.clone())
        }
        TerminalFrameSearchPurpose::SelectedOccurrence => {
            view.selected_occurrence_result = Some(result.clone())
        }
    }
    true
}
pub(super) fn terminal_window_node_visible_tab_ids(root: &TerminalWindowNode) -> Vec<&str> {
    let mut ids = Vec::new();
    collect_terminal_window_node_visible_tab_ids(root, &mut ids);
    ids
}
pub(super) fn collect_terminal_window_node_visible_tab_ids<'a>(
    node: &'a TerminalWindowNode,
    ids: &mut Vec<&'a str>,
) {
    match node {
        TerminalWindowNode::Leaf { active_tab_id, .. } => {
            if let Some(id) = active_tab_id.as_deref()
                && matches!(
                    crate::models::WorkspaceTabId::from_layout_key(id),
                    crate::models::WorkspaceTabId::Session(_)
                )
            {
                ids.push(id);
            }
        }
        TerminalWindowNode::Split { first, second, .. } => {
            collect_terminal_window_node_visible_tab_ids(first, ids);
            collect_terminal_window_node_visible_tab_ids(second, ids);
        }
    }
}
#[derive(Default)]
pub(super) struct TerminalFrameApplyResult {
    pub(super) chrome_dirty: bool,
    pub(super) surface_notify: Option<TerminalSurfaceFrameNotify>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TerminalSurfaceFrameNotify {
    Full(String),
    ScrollPositionOnly(String),
}

impl TerminalSurfaceFrameNotify {
    fn with_session(self, session_id: String) -> Self {
        match self {
            Self::Full(_) => Self::Full(session_id),
            Self::ScrollPositionOnly(_) => Self::ScrollPositionOnly(session_id),
        }
    }
}
pub(super) struct TerminalFrameSearchKeys<'a> {
    pub(super) current: Option<&'a TerminalFrameSearchKey>,
    pub(super) result: &'a TerminalFrameSearchKey,
}
pub(super) const TERMINAL_FRAME_EVENT_DRAIN_BATCH: usize = 64;
pub(super) const TERMINAL_FRAME_EVENT_DRAIN_WALL_BUDGET: Duration = Duration::from_millis(4);
pub(super) const TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_BATCH: usize = 8;
pub(super) const TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_WALL_BUDGET: Duration =
    Duration::from_millis(1);
pub(super) const TERMINAL_FRAME_EVENT_DRAIN_SLOW_TOTAL: Duration = Duration::from_millis(12);
pub(super) const TERMINAL_FRAME_EVENT_APPLY_SLOW: Duration = Duration::from_millis(8);
