use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use gpui::{ClipboardItem, Context};
use nyaterm_core::terminal::dynamic_title::sanitize_dynamic_title;
use nyaterm_terminal::{TerminalClipboardLoad, TerminalEffects, TerminalSnapshot};

use crate::features::NyaTermApp;
use crate::features::formatting::trim_terminal_output_to;
use crate::features::terminal::terminal_search_runtime::terminal_search_index_for_position;
use crate::features::terminal::terminal_surface::terminal_snapshot_absolute_range;
use crate::features::terminal::terminal_surface_entity::{
    terminal_snapshot_covers_display_offset, terminal_surface_paint_count,
};
use crate::models::{
    TERMINAL_UI_OUTPUT_TAIL_CAP, TerminalFrameActionLinks, TerminalFrameEvent,
    TerminalFrameOutputEvent, TerminalFrameOutputSubmission, TerminalFrameParts,
    TerminalFrameSearchEvent, TerminalFrameSearchKey, TerminalFrameSearchPurpose,
    TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose, TerminalPresentation,
    TerminalViewState, TerminalWindowNode, TerminalWorkPolicy, WorkspacePaneNode,
    terminal_action_link_matcher_key, terminal_frame_scroll_window_extra_rows,
    terminal_frame_search_result_is_current, terminal_geometry_diagnostics_enabled,
    terminal_snapshot_matches_grid_geometry,
};

use super::TerminalScrollVisualState;
use super::view_io::{terminal_cached_snapshot_is_current, terminal_visual_display_offset};

const MAX_OSC52_REPLY_CHARS: usize = 1_048_576;
const TERMINAL_LIVE_PREFETCH_IDLE_DELAY: Duration = Duration::from_millis(80);
const TERMINAL_FIND_REQUEST_RETRY: Duration = Duration::from_millis(500);

fn terminal_find_request_still_pending(
    pending_key: Option<&TerminalFrameSearchKey>,
    _pending_revision: u64,
    pending_at: Option<Instant>,
    key: &TerminalFrameSearchKey,
    _revision: u64,
    now: Instant,
) -> bool {
    pending_key == Some(key)
        && pending_at
            .is_some_and(|at| now.saturating_duration_since(at) < TERMINAL_FIND_REQUEST_RETRY)
}

fn terminal_live_scrollback_prefetch_offset(view: &TerminalViewState) -> Option<usize> {
    if view.scroll_offset != 0 {
        return None;
    }
    let snapshot = view.frame_snapshot.as_ref()?;
    if snapshot.scrollback_len == 0 || snapshot.row_count() > snapshot.viewport_rows {
        return None;
    }
    Some(
        snapshot
            .viewport_rows
            .saturating_mul(2)
            .min(snapshot.scrollback_len),
    )
}

fn terminal_live_scrollback_prefetch_request_offset(view: &TerminalViewState) -> Option<usize> {
    let offset = terminal_live_scrollback_prefetch_offset(view)?;
    (!terminal_view_has_cached_scrollback_snapshot_covering_offset(view, offset)).then_some(offset)
}

fn terminal_view_has_cached_scrollback_snapshot_covering_offset(
    view: &TerminalViewState,
    offset: usize,
) -> bool {
    if offset == 0 {
        return view.frame_snapshot.is_some();
    }
    if view
        .scrollback_snapshots
        .get(&offset)
        .is_some_and(|snapshot| {
            view.history_state()
                .preserves_coordinates_from(snapshot.history)
                && terminal_cached_snapshot_is_current(view, snapshot)
        })
    {
        return true;
    }
    let viewport_rows = view.viewport_rows_for_ui();
    let scrollback_len = view.scrollback_len_for_ui();
    view.scrollback_snapshots.values().any(|snapshot| {
        view.history_state()
            .preserves_coordinates_from(snapshot.history)
            && terminal_cached_snapshot_is_current(view, snapshot)
            && terminal_snapshot_covers_display_offset(
                snapshot.as_ref(),
                offset,
                viewport_rows,
                scrollback_len,
            )
    })
}

fn terminal_scroll_snapshot_ready_margin_rows(viewport_rows: usize) -> usize {
    terminal_frame_scroll_window_extra_rows(viewport_rows, true)
}

fn terminal_snapshot_margin_for_display_offset(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
    scrollback_len: usize,
) -> Option<(usize, usize)> {
    let viewport_rows = viewport_rows.max(1);
    let real_total_rows = scrollback_len.saturating_add(viewport_rows);
    let (snapshot_start, snapshot_end) = terminal_snapshot_absolute_range(snapshot);
    let desired_end = real_total_rows.saturating_sub(display_offset);
    let desired_start = desired_end.saturating_sub(viewport_rows);
    if snapshot_start > desired_start || desired_end > snapshot_end {
        return None;
    }
    Some((
        desired_start.saturating_sub(snapshot_start),
        snapshot_end.saturating_sub(desired_end),
    ))
}

fn terminal_snapshot_covers_display_offset_with_margin(
    snapshot: &TerminalSnapshot,
    display_offset: usize,
    viewport_rows: usize,
    scrollback_len: usize,
    margin_rows: usize,
) -> bool {
    let Some((older_margin, newer_margin)) = terminal_snapshot_margin_for_display_offset(
        snapshot,
        display_offset,
        viewport_rows,
        scrollback_len,
    ) else {
        return false;
    };
    let required_older = scrollback_len
        .saturating_sub(display_offset)
        .min(margin_rows);
    let required_newer = display_offset.min(margin_rows);
    older_margin >= required_older && newer_margin >= required_newer
}

fn terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(
    view: &TerminalViewState,
    offset: usize,
) -> bool {
    if offset == 0 {
        return view.frame_snapshot.is_some();
    }
    let viewport_rows = view.viewport_rows_for_ui();
    let scrollback_len = view.scrollback_len_for_ui();
    let margin_rows = terminal_scroll_snapshot_ready_margin_rows(viewport_rows);
    view.scrollback_snapshots.values().any(|snapshot| {
        view.history_state()
            .preserves_coordinates_from(snapshot.history)
            && terminal_cached_snapshot_is_current(view, snapshot)
            && terminal_snapshot_covers_display_offset_with_margin(
                snapshot.as_ref(),
                offset,
                viewport_rows,
                scrollback_len,
                margin_rows,
            )
    })
}

fn terminal_scroll_snapshot_request_should_enqueue(
    view: &mut TerminalViewState,
    offset: usize,
    priority: bool,
) -> bool {
    if offset == 0 {
        if view.frame_snapshot.is_some() {
            return false;
        }
        if priority {
            if !view.priority_pending_snapshot_offsets.insert(0) {
                return false;
            }
            view.pending_snapshot_offsets.insert(0);
            return true;
        }
        return view.pending_snapshot_offsets.insert(0);
    }

    if priority {
        if terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(view, offset) {
            return false;
        }
        if view.priority_pending_snapshot_offsets.contains(&offset) {
            return false;
        }
        for stale_offset in std::mem::take(&mut view.priority_pending_snapshot_offsets) {
            view.pending_snapshot_offsets.remove(&stale_offset);
        }
        view.pending_snapshot_offsets.insert(offset);
        view.priority_pending_snapshot_offsets.insert(offset);
        return true;
    }

    !terminal_view_has_cached_scrollback_snapshot_covering_offset(view, offset)
        && view.pending_snapshot_offsets.insert(offset)
}

fn terminal_scroll_snapshot_request_action_links_enabled(
    priority: bool,
    action_links_enabled: bool,
) -> bool {
    priority && action_links_enabled
}

fn terminal_live_action_link_enrichment_should_enqueue(
    view: &mut TerminalViewState,
    snapshot: &TerminalSnapshot,
    matcher_key: u64,
) -> bool {
    if view.frame_action_links.as_ref().is_some_and(|links| {
        links.matcher_key == matcher_key && links.covers_all_snapshot_rows(snapshot)
    }) {
        return false;
    }
    view.pending_snapshot_offsets.insert(0)
}

impl NyaTermApp {
    pub(in crate::features) fn terminal_scrollback_line_limit(&self) -> usize {
        self.settings
            .summary()
            .terminal_scrollback_lines
            .clamp(100, 100_000) as usize
    }

    pub(in crate::features) fn sync_terminal_scrollback_limits(&mut self) {
        let limit = self.terminal_scrollback_line_limit();
        self.terminal.view.screen.set_scrollback_limit(limit);
        for view in self.terminal.view.views.values_mut() {
            view.screen.set_scrollback_limit(limit);
            view.clamp_scroll_offset();
            view.clear_scrollback_query_caches();
        }
        if self.terminal.view.scroll_offset > self.terminal.view.screen.scrollback_len() {
            self.terminal.view.scroll_offset = self.terminal.view.screen.scrollback_len();
        }
    }

    pub(in crate::features) fn terminal_scrollback_max_bytes(&self) -> usize {
        self.terminal_scrollback_line_limit().saturating_mul(96)
    }

    pub(in crate::features) fn submit_terminal_decoded_output(
        &self,
        session_id: &str,
        text: String,
    ) {
        self.terminal.view.frame_pipeline.ensure_session(
            session_id.to_string(),
            self.effective_session_encoding(session_id),
            self.terminal_scrollback_line_limit(),
        );
        self.terminal
            .view
            .frame_pipeline
            .submit_decoded_output(session_id.to_string(), text);
    }

    pub(in crate::features) fn submit_mosh_frame(
        &self,
        session_id: &str,
        frame: nyaterm_transport::mosh::MoshFrame,
    ) {
        self.terminal.view.frame_pipeline.submit_mosh_frame(
            session_id.to_owned(),
            frame,
            self.terminal_scrollback_line_limit(),
        );
    }

    pub(in crate::features) fn submit_terminal_frame_output(
        &self,
        session_id: &str,
        data: Vec<u8>,
    ) {
        self.terminal.view.frame_pipeline.submit_captured_output(
            session_id.to_string(),
            data,
            self.effective_session_encoding(session_id),
            self.terminal_scrollback_line_limit(),
        );
    }

    pub(in crate::features) fn submit_terminal_local_progress(
        &self,
        session_id: &str,
        command: nyaterm_terminal::local_progress::LocalProgressCommand,
    ) {
        if self.terminal.session_id_is_retired(session_id) {
            return;
        }
        if matches!(
            command,
            nyaterm_terminal::local_progress::LocalProgressCommand::Begin { .. }
        ) {
            self.terminal.view.frame_pipeline.ensure_session(
                session_id.to_owned(),
                self.effective_session_encoding(session_id),
                self.terminal_scrollback_line_limit(),
            );
        }
        self.terminal
            .view
            .frame_pipeline
            .submit_local_progress(session_id.to_owned(), command);
    }

    pub(in crate::features) fn submit_terminal_frame_outputs(
        &self,
        outputs: Vec<(String, Vec<u8>)>,
    ) {
        if outputs.is_empty() {
            return;
        }
        let scrollback_limit = self.terminal_scrollback_line_limit();
        let submissions = outputs
            .into_iter()
            .filter_map(|(session_id, data)| {
                (!data.is_empty()).then_some(TerminalFrameOutputSubmission {
                    raw_already_captured: true,
                    data,
                    encoding: self.effective_session_encoding(&session_id),
                    scrollback_limit,
                    session_id,
                })
            })
            .collect::<Vec<_>>();
        self.terminal
            .view
            .frame_pipeline
            .submit_outputs(submissions);
    }

    pub(in crate::features) fn request_terminal_frame_snapshot(
        &mut self,
        session_id: &str,
        offset: usize,
    ) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        // offset 0 is live viewport recovery (after worker skipped hidden snaps).
        if offset == 0 {
            if view.frame_snapshot.is_some() || !view.pending_snapshot_offsets.insert(0) {
                return false;
            }
        } else if terminal_view_has_cached_scrollback_snapshot_covering_offset(view, offset)
            || !view.pending_snapshot_offsets.insert(offset)
        {
            return false;
        }
        self.terminal.view.frame_pipeline.request_anchored_snapshot(
            session_id.to_string(),
            offset,
            view.history_state(),
            self.settings.summary().terminal_action_links_enabled,
            self.settings
                .summary()
                .terminal_action_links_matchers
                .clone(),
            false,
        );
        true
    }

    pub(in crate::features) fn request_terminal_live_snapshot(&mut self, session_id: &str) -> bool {
        self.request_terminal_frame_snapshot(session_id, 0)
    }

    pub(in crate::features) fn request_terminal_live_action_link_enrichment(
        &mut self,
        session_id: &str,
        snapshot: &TerminalSnapshot,
    ) -> bool {
        if session_id.is_empty() || !self.settings.summary().terminal_action_links_enabled {
            return false;
        }
        let matcher_key = terminal_action_link_matcher_key(
            true,
            &self.settings.summary().terminal_action_links_matchers,
        );
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        if !terminal_live_action_link_enrichment_should_enqueue(view, snapshot, matcher_key) {
            return false;
        }
        self.terminal
            .view
            .frame_pipeline
            .request_action_link_enrichment(
                session_id.to_string(),
                self.settings
                    .summary()
                    .terminal_action_links_matchers
                    .clone(),
            );
        true
    }

    fn request_terminal_live_scrollback_prefetch(&mut self, session_id: &str) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        let Some(offset) = terminal_live_scrollback_prefetch_request_offset(view) else {
            return false;
        };
        if !view.pending_snapshot_offsets.insert(offset) {
            return false;
        }
        self.terminal.view.frame_pipeline.request_anchored_snapshot(
            session_id.to_string(),
            offset,
            view.history_state(),
            false,
            self.settings
                .summary()
                .terminal_action_links_matchers
                .clone(),
            false,
        );
        true
    }

    fn schedule_terminal_live_scrollback_prefetch(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        self.terminal.view.live_prefetch_generation = self
            .terminal
            .view
            .live_prefetch_generation
            .saturating_add(1);
        let generation = self.terminal.view.live_prefetch_generation;
        self.terminal.view.live_prefetch_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(TERMINAL_LIVE_PREFETCH_IDLE_DELAY)
                .await;
            let _ = this.update(cx, |this, _cx| {
                if this.terminal.view.live_prefetch_generation == generation {
                    this.request_terminal_live_scrollback_prefetch(&session_id);
                }
            });
        }));
    }

    pub(in crate::features) fn terminal_scroll_text_cached_for_session(
        &self,
        session_id: &str,
        offset: usize,
    ) -> bool {
        self.terminal
            .view
            .views
            .get(session_id)
            .is_some_and(|view| {
                terminal_view_has_cached_scrollback_snapshot_covering_offset(view, offset)
            })
    }

    pub(in crate::features) fn sync_terminal_frame_snapshot_priority(&self) {
        let visible_session_ids = self.visible_terminal_session_ids();
        let session_ids =
            terminal_snapshot_priority_session_ids(self.session.active_id(), &visible_session_ids);
        self.terminal
            .view
            .frame_pipeline
            .set_snapshot_priority(session_ids);
    }

    pub(in crate::features) fn request_terminal_frame_snapshot_for_user_scroll(
        &mut self,
        session_id: &str,
        offset: usize,
    ) -> bool {
        let requested =
            self.request_terminal_frame_snapshot_for_scroll_text(session_id, offset, true);
        if self.runtime_output_pressure_active()
            && requested
            && self.should_log_slow_diagnostic("terminal_user_scroll_snapshot", Instant::now())
        {
            tracing::warn!(
                diagnostic = "terminal_user_scroll_snapshot",
                session_id = %session_id,
                offset,
                "terminal user scroll snapshot requested during output pressure"
            );
        }
        requested
    }

    fn request_terminal_frame_snapshot_for_scroll_text(
        &mut self,
        session_id: &str,
        offset: usize,
        priority: bool,
    ) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        if !terminal_scroll_snapshot_request_should_enqueue(view, offset, priority) {
            return false;
        }
        if priority {
            let action_links_enabled = terminal_scroll_snapshot_request_action_links_enabled(
                priority,
                self.settings.summary().terminal_action_links_enabled,
            );
            self.terminal.view.frame_pipeline.request_anchored_snapshot(
                session_id.to_string(),
                offset,
                view.history_state(),
                action_links_enabled,
                self.settings
                    .summary()
                    .terminal_action_links_matchers
                    .clone(),
                true,
            );
        } else {
            self.terminal.view.frame_pipeline.request_anchored_snapshot(
                session_id.to_string(),
                offset,
                view.history_state(),
                false,
                self.settings
                    .summary()
                    .terminal_action_links_matchers
                    .clone(),
                false,
            );
        }
        true
    }

    pub(in crate::features) fn request_terminal_frame_snapshot_for_scroll_enrichment(
        &mut self,
        session_id: &str,
        offset: usize,
        snapshot: Option<&TerminalSnapshot>,
    ) -> bool {
        if session_id.is_empty()
            || offset == 0
            || !self.settings.summary().terminal_action_links_enabled
        {
            return false;
        }
        let matcher_key = terminal_action_link_matcher_key(
            true,
            &self.settings.summary().terminal_action_links_matchers,
        );
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        let action_links_current = if let Some(snapshot) = snapshot {
            terminal_action_links_current_for_snapshot(
                &view.scrollback_action_links,
                snapshot,
                matcher_key,
            )
        } else {
            terminal_action_links_current_for_offset(
                &view.scrollback_action_links,
                offset,
                matcher_key,
            )
        };
        if action_links_current || view.pending_snapshot_offsets.contains(&offset) {
            return false;
        }
        view.pending_snapshot_offsets.insert(offset);
        view.priority_pending_snapshot_offsets.insert(offset);
        self.terminal.view.frame_pipeline.request_anchored_snapshot(
            session_id.to_string(),
            offset,
            view.history_state(),
            true,
            self.settings
                .summary()
                .terminal_action_links_matchers
                .clone(),
            true,
        );
        true
    }

    pub(in crate::features) fn request_terminal_frame_search(
        &mut self,
        session_id: &str,
        purpose: TerminalFrameSearchPurpose,
        key: TerminalFrameSearchKey,
    ) -> bool {
        if session_id.is_empty() {
            return false;
        }
        let Some(view) = self.terminal.view.views.get_mut(session_id) else {
            return false;
        };
        match purpose {
            TerminalFrameSearchPurpose::Find => {
                if view.search_result.as_ref().is_some_and(|result| {
                    !result.partial
                        && terminal_frame_search_result_is_current(
                            result,
                            &key,
                            view.screen_revision,
                        )
                }) || terminal_find_request_still_pending(
                    view.pending_search_key.as_ref(),
                    view.pending_search_revision,
                    view.pending_search_at,
                    &key,
                    view.screen_revision,
                    Instant::now(),
                ) {
                    return false;
                }
                view.pending_search_key = Some(key.clone());
                view.pending_search_revision = view.screen_revision;
                view.pending_search_at = Some(Instant::now());
            }
            TerminalFrameSearchPurpose::FindVisible {
                absolute_start,
                absolute_end,
            } => {
                if view.search_visible_result.as_ref().is_some_and(|result| {
                    terminal_frame_search_result_is_current(result, &key, view.screen_revision)
                        && view.search_visible_range == Some((absolute_start, absolute_end))
                }) || view.pending_search_visible.as_ref().is_some_and(
                    |(pending, start, end, revision, at)| {
                        pending == &key
                            && *start == absolute_start
                            && *end == absolute_end
                            && *revision == view.screen_revision
                            && at.elapsed() < TERMINAL_FIND_REQUEST_RETRY
                    },
                ) {
                    return false;
                }
                view.pending_search_visible = Some((
                    key.clone(),
                    absolute_start,
                    absolute_end,
                    view.screen_revision,
                    Instant::now(),
                ));
            }
            TerminalFrameSearchPurpose::SelectedOccurrenceVisible { .. } => {
                if view
                    .selected_occurrence_visible_result
                    .as_ref()
                    .is_some_and(|result| {
                        terminal_frame_search_result_is_current(result, &key, view.screen_revision)
                    })
                    || view.pending_selected_occurrence_visible_key.as_ref() == Some(&key)
                {
                    return false;
                }
                view.pending_selected_occurrence_visible_key = Some(key.clone());
            }
            TerminalFrameSearchPurpose::SelectedOccurrence => {
                if view
                    .selected_occurrence_result
                    .as_ref()
                    .is_some_and(|result| {
                        terminal_frame_search_result_is_current(result, &key, view.screen_revision)
                    })
                    || view.pending_selected_occurrence_key.as_ref() == Some(&key)
                {
                    return false;
                }
                view.pending_selected_occurrence_key = Some(key.clone());
            }
        }
        self.terminal
            .view
            .frame_pipeline
            .request_search(session_id.to_string(), purpose, key);
        true
    }

    pub(in crate::features) fn seed_terminal_frame_session(
        &self,
        session_id: &str,
        output: String,
        encoding: &str,
    ) {
        self.terminal.view.frame_pipeline.seed_session(
            session_id.to_string(),
            output,
            encoding.to_string(),
            self.terminal_scrollback_line_limit(),
        );
    }

    pub(in crate::features) fn drive_terminal_render_requests(
        &mut self,
        allow_deferred_work: bool,
    ) -> bool {
        if !allow_deferred_work {
            return false;
        }
        let visible_session_ids = self
            .visible_terminal_session_ids()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let live_recovery_ids = visible_session_ids
            .iter()
            .filter(|session_id| {
                self.terminal
                    .view
                    .views
                    .get(session_id.as_str())
                    .is_some_and(|view| view.frame_snapshot.is_none() && view.scroll_offset == 0)
            })
            .cloned()
            .collect::<Vec<_>>();
        let visible_refs = visible_session_ids
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        let snapshot_requests = terminal_frame_snapshot_request_candidates(
            &self.terminal.view.views,
            &self.terminal.view.scroll_delta_residuals,
            &visible_refs,
        );
        let mut requested = false;
        for session_id in live_recovery_ids {
            // Recover live paint after worker skipped hidden snapshots.
            requested |= self.request_terminal_live_snapshot(&session_id);
        }
        for (session_id, offset) in snapshot_requests {
            requested |= self.request_terminal_frame_snapshot(&session_id, offset);
        }
        requested |= self.request_active_terminal_buffer_search();
        requested
    }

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

    fn drain_terminal_frame_events_with_budget(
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

        while drained_events < max_events {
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
            for frame in frames {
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
                    break;
                }
            }
            if drained_events >= max_events || started_at.elapsed() >= wall_budget {
                break;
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

    fn fill_pending_terminal_frame_events(&mut self, max_events: usize) -> usize {
        let room = max_events.saturating_sub(self.terminal.view.pending_frame_events.len());
        self.terminal
            .view
            .frame_pipeline
            .drain_events_into(&mut self.terminal.view.pending_frame_events, room)
    }

    fn apply_terminal_frame_event(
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
        }
    }

    fn apply_terminal_output_frame(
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
        let presentation = TerminalPresentation::resolve(
            is_active,
            self.terminal_session_has_visible_surface(&session_id),
        );
        let work_policy = TerminalWorkPolicy::for_presentation(presentation);
        let is_visible = work_policy.surface_notify;
        if is_visible && accepted_bytes > 0 && !self.shell.connect_settle_active(Instant::now()) {
            self.enter_connect_settle();
        }
        let effects_need_ui_apply = terminal_effects_need_ui_apply(&effects);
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
            let had_unread = view.has_unread;
            if !is_active {
                view.has_unread = true;
            }
            let unread_changed = !is_active && !had_unread;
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
        if effects_need_ui_apply {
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
            terminal_output_frame_needs_chrome_notify(unread_changed, effects_need_ui_apply);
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

    fn apply_terminal_snapshot_frame(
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

    fn apply_terminal_search_frame(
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
                    let view = &self.terminal.view.views[&session_id];
                    let bottom = view.total_rows_for_ui().saturating_sub(view.scroll_offset);
                    if !(bottom.saturating_sub(view.viewport_rows_for_ui())..bottom)
                        .contains(&hit.line_index)
                    {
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

    pub(in crate::features) fn enforce_terminal_scrollback_limit(&mut self) {
        self.sync_terminal_scrollback_limits();
        let max_bytes = self.terminal_scrollback_max_bytes();
        trim_terminal_output_to(&mut self.terminal.view.output, max_bytes);
        let ui_output_tail_cap = max_bytes.min(TERMINAL_UI_OUTPUT_TAIL_CAP);
        for view in self.terminal.view.views.values_mut() {
            trim_terminal_output_to(&mut view.output, ui_output_tail_cap);
        }
        self.sync_session_event_bridge_config();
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

    fn write_terminal_pty_responses(&mut self, session_id: &str, responses: Vec<Vec<u8>>) {
        for response in responses {
            if response.is_empty() {
                continue;
            }
            if let Err(error) = self.write_session_protocol_response(session_id, &response) {
                self.shell
                    .set_status(format!("terminal response failed: {error}"));
                break;
            }
        }
    }

    pub(in crate::features) fn apply_terminal_effects(
        &mut self,
        session_id: &str,
        effects: TerminalEffects,
        command_running: bool,
        cx: &mut Context<Self>,
    ) {
        if effects.bell {
            self.request_terminal_bell(session_id, cx);
        }
        let mut pending_pty_writes = effects.pty_write;
        let mut clipboard_store = effects.clipboard_store;
        let mut clipboard_loads = effects.clipboard_loads;
        self.apply_terminal_title_effect(session_id, effects.title, effects.reset_title);
        self.handle_terminal_clipboard_effects(
            &mut clipboard_store,
            &mut clipboard_loads,
            &mut pending_pty_writes,
            Some(cx),
        );
        self.write_terminal_pty_responses(session_id, pending_pty_writes);
        if effects.shell_command_started || effects.shell_command_finished {
            self.apply_shell_integration_edges(
                session_id,
                effects.shell_command_started,
                effects.shell_command_finished,
                command_running,
            );
        }
        if let Some(cwd) = effects.cwd {
            self.apply_session_cwd(session_id, cwd, cx);
        }
    }

    fn apply_terminal_title_effect(
        &mut self,
        session_id: &str,
        title: Option<String>,
        reset_title: bool,
    ) {
        let enabled = self
            .session
            .metadata(session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref())
            .and_then(|connection_id| self.connection_state.connection_by_id(connection_id))
            .is_some_and(|connection| connection.config.dynamic_tab_title_enabled());

        if !enabled {
            if title.is_some() || reset_title {
                self.session.set_dynamic_title(session_id, None);
            }
            return;
        }

        if let Some(title) = title {
            self.session
                .set_dynamic_title(session_id, sanitize_dynamic_title(&title));
        } else if reset_title {
            self.session.set_dynamic_title(session_id, None);
        }
    }

    fn handle_terminal_clipboard_effects(
        &mut self,
        clipboard_store: &mut Option<String>,
        clipboard_loads: &mut Vec<TerminalClipboardLoad>,
        pending_pty_writes: &mut Vec<Vec<u8>>,
        cx: Option<&mut Context<Self>>,
    ) {
        if let Some(cx) = cx {
            if let Some(text) = clipboard_store.take() {
                if self
                    .settings
                    .summary()
                    .interaction_allow_osc52_clipboard_write
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.shell
                        .set_status("OSC 52 clipboard updated".to_string());
                } else {
                    self.shell
                        .set_status("OSC 52 clipboard write blocked by settings".to_string());
                }
            }
            if !clipboard_loads.is_empty() {
                let clipboard_text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                queue_osc52_clipboard_load_replies(
                    clipboard_loads,
                    &clipboard_text,
                    pending_pty_writes,
                );
            }
        } else {
            if clipboard_store.take().is_some() {
                self.shell
                    .set_status("OSC 52 clipboard update skipped: UI unavailable".to_string());
            }
            if !clipboard_loads.is_empty() {
                queue_osc52_clipboard_load_replies(clipboard_loads, "", pending_pty_writes);
            }
        }
    }
}

#[derive(Default)]
struct TerminalFrameApplyResult {
    chrome_dirty: bool,
    surface_notify: Option<TerminalSurfaceFrameNotify>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TerminalSurfaceFrameNotify {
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

fn push_unique_terminal_surface_session(sessions: &mut Vec<String>, session_id: String) {
    if !sessions.iter().any(|existing| existing == &session_id) {
        sessions.push(session_id);
    }
}

fn push_unique_terminal_surface_notify(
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

fn terminal_layout_cache_stats_for_sessions(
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

fn pop_terminal_frame_events_for_apply(
    events: &mut VecDeque<TerminalFrameEvent>,
    visible_session_ids: &[String],
    allow_deferred_events: bool,
) -> (Vec<TerminalFrameEvent>, usize) {
    if !allow_deferred_events {
        return pop_terminal_frame_critical_events_for_apply(events, visible_session_ids);
    }
    let Some(first) = events.pop_front() else {
        return (Vec::new(), 0);
    };
    if !matches!(first, TerminalFrameEvent::Output(_)) {
        return (vec![first], 0);
    }

    let mut output_run = vec![first];
    while matches!(events.front(), Some(TerminalFrameEvent::Output(_))) {
        let Some(event) = events.pop_front() else {
            break;
        };
        output_run.push(event);
    }
    coalesce_terminal_output_run_for_apply(output_run, visible_session_ids)
}

fn pop_terminal_frame_critical_events_for_apply(
    events: &mut VecDeque<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    let Some(first_critical_index) = events.iter().position(|event| {
        matches!(
            event,
            TerminalFrameEvent::Output(_)
                | TerminalFrameEvent::Snapshot(_)
                | TerminalFrameEvent::ClearExceptInput(_)
                | TerminalFrameEvent::Rekeyed { .. }
        )
    }) else {
        return (Vec::new(), 0);
    };

    if matches!(
        events.get(first_critical_index),
        Some(
            TerminalFrameEvent::Snapshot(_)
                | TerminalFrameEvent::ClearExceptInput(_)
                | TerminalFrameEvent::Rekeyed { .. }
        )
    ) {
        let Some(event) = events.remove(first_critical_index) else {
            return (Vec::new(), 0);
        };
        return (vec![event], 0);
    }

    let mut output_run = Vec::new();
    let index = first_critical_index;
    while matches!(events.get(index), Some(TerminalFrameEvent::Output(_))) {
        let Some(event) = events.remove(index) else {
            break;
        };
        output_run.push(event);
    }
    coalesce_terminal_output_run_for_apply(output_run, visible_session_ids)
}

fn coalesce_terminal_output_run_for_apply(
    output_run: Vec<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    let mut frames = Vec::new();
    let mut segment = Vec::new();
    let mut coalesced = 0usize;

    for event in output_run {
        let TerminalFrameEvent::Output(frame) = event else {
            continue;
        };
        if terminal_output_frame_is_apply_barrier(&frame) {
            let (mut coalesced_segment, segment_coalesced) =
                coalesce_terminal_pure_output_segment_for_apply(segment, visible_session_ids);
            frames.append(&mut coalesced_segment);
            coalesced = coalesced.saturating_add(segment_coalesced);
            segment = Vec::new();
            frames.push(TerminalFrameEvent::Output(frame));
        } else {
            segment.push(TerminalFrameEvent::Output(frame));
        }
    }

    let (mut coalesced_segment, segment_coalesced) =
        coalesce_terminal_pure_output_segment_for_apply(segment, visible_session_ids);
    frames.append(&mut coalesced_segment);
    coalesced = coalesced.saturating_add(segment_coalesced);

    (frames, coalesced)
}

fn coalesce_terminal_pure_output_segment_for_apply(
    output_run: Vec<TerminalFrameEvent>,
    visible_session_ids: &[String],
) -> (Vec<TerminalFrameEvent>, usize) {
    if output_run.is_empty() {
        return (Vec::new(), 0);
    }
    let original_count = output_run.len();
    let mut latest_by_session: HashMap<String, (usize, TerminalFrameOutputEvent)> = HashMap::new();
    for (index, event) in output_run.into_iter().enumerate() {
        let TerminalFrameEvent::Output(frame) = event else {
            continue;
        };
        if let Some((stored_index, stored)) = latest_by_session.get_mut(&frame.session_id) {
            *stored_index = index;
            merge_terminal_output_frame_for_apply(stored, frame);
        } else {
            latest_by_session.insert(frame.session_id.clone(), (index, frame));
        }
    }
    let mut latest = latest_by_session.into_values().collect::<Vec<_>>();
    latest.sort_by_key(|(index, frame)| {
        (
            terminal_output_frame_apply_priority(frame, visible_session_ids),
            *index,
        )
    });
    let events = latest
        .into_iter()
        .map(|(_, frame)| TerminalFrameEvent::Output(frame))
        .collect::<Vec<_>>();
    let coalesced = original_count.saturating_sub(events.len());
    (events, coalesced)
}

fn terminal_output_frame_is_apply_barrier(frame: &TerminalFrameOutputEvent) -> bool {
    terminal_effects_need_ui_apply(&frame.effects)
}

fn terminal_output_frame_apply_priority(
    frame: &TerminalFrameOutputEvent,
    visible_session_ids: &[String],
) -> u8 {
    if visible_session_ids
        .iter()
        .any(|session_id| session_id == &frame.session_id)
    {
        0
    } else {
        1
    }
}

fn merge_terminal_output_frame_for_apply(
    older: &mut TerminalFrameOutputEvent,
    newer: TerminalFrameOutputEvent,
) {
    older.recording_text_bytes = older
        .recording_text_bytes
        .saturating_add(newer.recording_text_bytes);
    older.accepted_bytes = older.accepted_bytes.saturating_add(newer.accepted_bytes);
    older.skipped_output_bytes = older
        .skipped_output_bytes
        .saturating_add(newer.skipped_output_bytes);
    append_terminal_apply_visible_tail(&mut older.visible_text, &newer.visible_text);
    // Prefer the newest revision's snapshot even when None (avoids stale grids).
    older.snapshot = newer.snapshot;
    older.action_links = newer.action_links;
    older.protocol_state = newer.protocol_state;
    older.command_running = newer.command_running;
    older.revision = newer.revision;
    older.snapshot_duration = newer.snapshot_duration;
    older.snapshot_stats = newer.snapshot_stats;
    older.process_duration = older
        .process_duration
        .saturating_add(newer.process_duration);
}

fn append_terminal_apply_visible_tail(output: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    output.push_str(text);
    trim_terminal_apply_string_to_tail(output, TERMINAL_FRAME_APPLY_VISIBLE_TEXT_TAIL_CAP);
}

fn trim_terminal_apply_string_to_tail(output: &mut String, max_bytes: usize) {
    if output.len() <= max_bytes {
        return;
    }
    let mut start = output.len().saturating_sub(max_bytes);
    while start < output.len() && !output.is_char_boundary(start) {
        start += 1;
    }
    output.drain(..start);
}

fn terminal_frame_snapshot_request_candidates(
    terminal_views: &HashMap<String, TerminalViewState>,
    scroll_delta_residuals: &HashMap<String, f32>,
    visible_session_ids: &[&str],
) -> Vec<(String, usize)> {
    terminal_views
        .iter()
        .filter_map(|(session_id, view)| {
            if !visible_session_ids
                .iter()
                .any(|visible_id| *visible_id == session_id)
            {
                return None;
            }
            let residual = scroll_delta_residuals
                .get(session_id)
                .copied()
                .unwrap_or_default();
            let scrollback_len = view.scrollback_len_for_ui();
            let display_offset = terminal_frame_snapshot_prefetch_offset(
                view.scroll_offset,
                residual,
                scrollback_len,
            );
            (display_offset > 0).then(|| (session_id.clone(), display_offset))
        })
        .collect()
}

fn terminal_frame_snapshot_prefetch_offset(
    scroll_offset: usize,
    residual_lines: f32,
    scrollback_len: usize,
) -> usize {
    if scrollback_len == 0 {
        return 0;
    }
    if residual_lines > 0.0 && residual_lines.is_finite() {
        return scroll_offset.saturating_add(1).min(scrollback_len);
    }
    if residual_lines < 0.0 && residual_lines.is_finite() {
        return scroll_offset.saturating_sub(1);
    }
    terminal_visual_display_offset(scroll_offset, residual_lines, scrollback_len)
}

#[cfg(test)]
fn terminal_snapshot_frame_matches_scroll_target(
    frame_offset: usize,
    scroll_offset: usize,
    residual_lines: f32,
    scrollback_len: usize,
) -> bool {
    if frame_offset == 0 {
        return scroll_offset == 0;
    }
    terminal_frame_snapshot_prefetch_offset(scroll_offset, residual_lines, scrollback_len)
        == frame_offset
}

fn terminal_snapshot_frame_covers_scroll_target(
    frame_offset: usize,
    snapshot: &TerminalSnapshot,
    scroll_offset: usize,
    residual_lines: f32,
    scrollback_len: usize,
    viewport_rows: usize,
) -> bool {
    if frame_offset == 0 {
        return scroll_offset == 0;
    }
    let display_offset =
        terminal_visual_display_offset(scroll_offset, residual_lines, scrollback_len);
    display_offset > 0
        && terminal_snapshot_covers_display_offset(
            snapshot,
            display_offset,
            viewport_rows,
            scrollback_len,
        )
}

fn terminal_action_links_current_for_offset(
    scrollback_action_links: &HashMap<usize, TerminalFrameActionLinks>,
    offset: usize,
    matcher_key: u64,
) -> bool {
    scrollback_action_links
        .get(&offset)
        .is_some_and(|links| links.matcher_key == matcher_key)
}

fn terminal_action_links_current_for_snapshot(
    scrollback_action_links: &HashMap<usize, TerminalFrameActionLinks>,
    snapshot: &TerminalSnapshot,
    matcher_key: u64,
) -> bool {
    let links = scrollback_action_links
        .values()
        .filter(|links| {
            links.matcher_key == matcher_key
                && crate::features::terminal::terminal_surface::terminal_action_links_overlap_snapshot(
                    snapshot, links,
                )
        })
        .cloned()
        .collect::<Vec<_>>();
    crate::features::terminal::terminal_surface::terminal_action_links_cover_all_snapshot_rows(
        snapshot, &links,
    )
}

pub(super) fn terminal_scroll_enrichment_should_request(
    should_paint: bool,
    offset: usize,
    matcher_key: Option<u64>,
    view: Option<&TerminalViewState>,
    snapshot: Option<&TerminalSnapshot>,
) -> bool {
    should_paint
        && offset > 0
        && matcher_key.is_some_and(|matcher_key| {
            view.is_some_and(|view| {
                if let Some(snapshot) = snapshot {
                    !terminal_action_links_current_for_snapshot(
                        &view.scrollback_action_links,
                        snapshot,
                        matcher_key,
                    )
                } else {
                    !terminal_action_links_current_for_offset(
                        &view.scrollback_action_links,
                        offset,
                        matcher_key,
                    )
                }
            })
        })
}

fn terminal_frame_deferred_events_can_apply(
    session_event_backlog_active: bool,
    session_event_queued_output_bytes: usize,
    bridge_queued_output_bytes: usize,
    pending_terminal_frame_output_events: usize,
    queued_terminal_frame_output_bytes: usize,
) -> bool {
    !session_event_backlog_active
        && session_event_queued_output_bytes == 0
        && bridge_queued_output_bytes == 0
        && pending_terminal_frame_output_events == 0
        && queued_terminal_frame_output_bytes == 0
}

fn pending_terminal_frame_output_events(events: &VecDeque<TerminalFrameEvent>) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, TerminalFrameEvent::Output(_)))
        .count()
}

fn workspace_pane_node_visible_session_ids(root: &WorkspacePaneNode) -> Vec<&str> {
    let mut ids = Vec::new();
    collect_workspace_pane_node_visible_session_ids(root, &mut ids);
    ids
}

fn collect_workspace_pane_node_visible_session_ids<'a>(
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

#[cfg(test)]
mod frame_event_queue_tests {
    #[test]
    fn late_folded_snapshot_cannot_hide_output_after_disabling_command_rail() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::models::{TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose};
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::{AppContext, TestAppContext};
        use nyaterm_terminal::TerminalScreen;
        use std::sync::Arc;
        use std::time::Duration;
        let dir = TestConfigDir::new("nyaterm-late-command-fold");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            let mut screen = TerminalScreen::new(20, 8);
            screen.advance(b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
            let id = screen.snapshot().command_blocks[0].id;
            screen.set_collapsed_commands([id].into());
            let snapshot = Arc::new(screen.viewport_snapshot(0));
            assert!(snapshot.display_rows.as_ref().unwrap().has_folds());
            app.terminal.view.views.get_mut("s1").unwrap().screen.resize(20, 8);
            app.settings.set_terminal_command_blocks(false);
            for enabled in [false, true] {
                app.settings.set_terminal_command_blocks(enabled);
                app.apply_terminal_snapshot_frame(TerminalFrameSnapshotEvent {
                    layout_generation: Default::default(),
                    session_id: "s1".into(),
                    offset: 0,
                    snapshot: snapshot.clone(),
                    action_links: None,
                    revision: 100,
                    purpose: TerminalFrameSnapshotPurpose::Paint,
                    snapshot_duration: Duration::ZERO,
                    snapshot_stats: Default::default(),
                    action_link_stats: Default::default(),
                    process_duration: Duration::ZERO,
                }, cx);
                let applied = app.terminal.view.views["s1"].frame_snapshot.as_ref().unwrap();
                assert!(applied.display_rows.is_none());
                assert_eq!(applied.rows(), snapshot.rows());
            }
        });
    }

    use nyaterm_terminal::action_links::prepare_terminal_frame_action_links;
    #[test]
    fn manual_wheel_at_live_bottom_and_input_end_same_screen_navigation() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::{AppContext as _, TestAppContext};
        use nyaterm_terminal::command_navigation::CommandNavigationAction;
        let dir = TestConfigDir::new("nyaterm-navigation-reset-input-wheel");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            let text =
                "\x1b]133;A\x07$ \x1b]133;B\x07echo\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07"
                    .repeat(5);
            app.terminal
                .seed_session_view("s1".into(), text.clone(), "UTF-8");
            app.terminal
                .ensure_frame_session("s1".into(), "UTF-8".into(), 10000);
            app.terminal
                .view
                .frame_pipeline
                .append_local_text("s1", text);
            for wheel in [true, false] {
                app.navigate_terminal_command(CommandNavigationAction::Previous, cx);
                app.terminal.view.frame_pipeline.flush_for_test();
                app.drain_terminal_frame_events(cx);
                let view = app.terminal.view.views.get("s1").unwrap();
                assert_eq!(view.scroll_offset, 0);
                assert!(
                    view.frame_snapshot
                        .as_ref()
                        .unwrap()
                        .command_navigation_target
                        .is_some()
                );
                if wheel {
                    assert!(
                        app.terminal_scroll_wheel_state_for_session(
                            "s1",
                            -20.0,
                            gpui::Point::default(),
                            gpui::Modifiers::default(),
                            cx,
                        )
                        .handled
                    );
                } else {
                    app.note_shell_editing_input(b"x", cx);
                }
                app.terminal.view.frame_pipeline.flush_for_test();
                app.drain_terminal_frame_events(cx);
                assert_eq!(
                    app.terminal
                        .view
                        .views
                        .get("s1")
                        .unwrap()
                        .frame_snapshot
                        .as_ref()
                        .unwrap()
                        .command_navigation_target,
                    None
                );
            }
        });
    }

    #[test]
    fn late_navigation_reply_cannot_override_a_newer_manual_scroll_reset() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::models::{
            TerminalFrameEvent, TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose,
        };
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::{AppContext as _, TestAppContext};
        use nyaterm_terminal::TerminalCore;
        use nyaterm_terminal::command_navigation::CommandNavigationAction;
        use std::sync::Arc;
        use std::time::Duration;
        let dir = TestConfigDir::new("nyaterm-late-navigation");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            let mut screen = TerminalCore::new(20, 3);
            for _ in 0..5 {
                screen.advance(
                    b"\x1b]133;A\x07$ \x1b]133;B\x07echo\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07",
                );
            }
            let result = screen
                .navigate_command(CommandNavigationAction::Previous)
                .unwrap();
            let snapshot = Arc::new(screen.viewport_snapshot(result.display_offset));
            screen.reset_command_navigation();
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.resize(20, 3);
            view.frame_snapshot = Some(Arc::new(screen.snapshot()));
            view.screen_revision = 2;
            view.scroll_offset = 4;
            let frame = TerminalFrameSnapshotEvent {
                layout_generation: Default::default(),
                session_id: "s1".into(),
                offset: result.display_offset,
                snapshot,
                action_links: None,
                revision: 1,
                purpose: TerminalFrameSnapshotPurpose::Paint,
                snapshot_duration: Duration::ZERO,
                snapshot_stats: Default::default(),
                action_link_stats: Default::default(),
                process_duration: Duration::ZERO,
            };
            app.apply_terminal_frame_event(
                TerminalFrameEvent::CommandNavigation {
                    session_id: "s1".into(),
                    result,
                    frame,
                },
                cx,
            );
            let view = app.terminal.view.views.get("s1").unwrap();
            assert_eq!(view.scroll_offset, 4);
            assert_eq!(
                view.frame_snapshot
                    .as_ref()
                    .unwrap()
                    .command_navigation_target,
                None
            );
        });
    }

    #[test]
    fn stale_revision_history_frame_reuses_surviving_rows_but_live_frame_is_rejected() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::{AppContext as _, TestAppContext};
        use nyaterm_terminal::TerminalScreen;
        use std::sync::Arc;
        use std::time::Duration;
        let dir = TestConfigDir::new("nyaterm-stale-history-frame");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            let mut screen = TerminalScreen::new(16, 3);
            screen.set_scrollback_limit(128);
            for i in 0..134 {
                screen.advance_decoded_text(&format!("line {i}\r\n"));
            }
            let old = Arc::new(screen.viewport_snapshot(40));
            let old_live = Arc::new(screen.viewport_snapshot(0));
            screen.advance(b"new\r\nnew\r\n");
            let current = Arc::new(screen.viewport_snapshot(0));
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.resize(16, 3);
            view.frame_snapshot = Some(current.clone());
            view.screen_revision = 2;
            view.scroll_offset = 42;
            let event = |snapshot: Arc<nyaterm_terminal::TerminalSnapshot>, offset| {
                crate::models::TerminalFrameSnapshotEvent {
                    layout_generation: Default::default(),
                    session_id: "s1".into(),
                    offset,
                    snapshot,
                    action_links: None,
                    revision: 1,
                    purpose: crate::models::TerminalFrameSnapshotPurpose::Paint,
                    snapshot_duration: Duration::ZERO,
                    snapshot_stats: Default::default(),
                    action_link_stats: Default::default(),
                    process_duration: Duration::ZERO,
                }
            };
            app.apply_terminal_snapshot_frame(event(old.clone(), 40), cx);
            let view = app.terminal.view.views.get("s1").unwrap();
            let retained = &view.scrollback_snapshots[&42];
            assert_eq!(retained.history, current.history);
            assert!(Arc::ptr_eq(&retained.row_data, &old.row_data));
            app.apply_terminal_snapshot_frame(event(old_live, 0), cx);
            assert!(Arc::ptr_eq(
                app.terminal.view.views["s1"]
                    .frame_snapshot
                    .as_ref()
                    .unwrap(),
                &current
            ));
        });
    }

    use std::collections::{HashMap, VecDeque};
    use std::time::Duration;

    use nyaterm_terminal::TerminalEffects;

    use crate::models::{
        TerminalFrameActionLinks, TerminalFrameEvent, TerminalFrameOutputEvent,
        TerminalFrameSearchEvent, TerminalFrameSearchKey, TerminalFrameSearchPurpose,
        TerminalFrameSearchResult, TerminalFrameSnapshotEvent, TerminalFrameSnapshotPurpose,
        TerminalProtocolState, TerminalViewState,
    };
    use nyaterm_core::ActionLinksMatcherSettings;

    use super::{
        TerminalSurfaceFrameNotify, pop_terminal_frame_events_for_apply,
        push_unique_terminal_surface_notify, push_unique_terminal_surface_session,
        terminal_action_link_matcher_key, terminal_action_links_current_for_offset,
        terminal_frame_deferred_events_can_apply, terminal_frame_snapshot_request_candidates,
        terminal_live_action_link_enrichment_should_enqueue,
        terminal_live_scrollback_prefetch_offset, terminal_live_scrollback_prefetch_request_offset,
        terminal_scroll_enrichment_should_request, terminal_scroll_snapshot_ready_margin_rows,
        terminal_scroll_snapshot_request_action_links_enabled,
        terminal_scroll_snapshot_request_should_enqueue,
        terminal_snapshot_frame_covers_scroll_target,
        terminal_snapshot_frame_matches_scroll_target,
        terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll,
        terminal_view_has_cached_scrollback_snapshot_covering_offset,
    };

    fn output_frame(session_id: &str, revision: u64) -> TerminalFrameEvent {
        TerminalFrameEvent::Output(TerminalFrameOutputEvent {
            layout_generation: Default::default(),
            session_id: session_id.to_string(),
            visible_text: format!("rev-{revision}"),
            recording_text_bytes: 0,
            snapshot: Some(std::sync::Arc::new(
                nyaterm_terminal::TerminalScreen::default().viewport_snapshot(0),
            )),
            action_links: None,
            protocol_state: TerminalProtocolState::default(),
            effects: TerminalEffects::default(),
            command_running: false,
            accepted_bytes: revision as usize,
            skipped_output_bytes: 0,
            revision,
            snapshot_duration: Duration::from_millis(revision),
            snapshot_stats: nyaterm_terminal::TerminalSnapshotBuildStats {
                reused_rows: revision as usize,
                rebuilt_rows: revision.saturating_add(1) as usize,
                inspected_rows: revision.saturating_add(1) as usize,
            },
            process_duration: Duration::ZERO,
        })
    }

    fn search_frame(session_id: &str) -> TerminalFrameEvent {
        TerminalFrameEvent::Search(TerminalFrameSearchEvent {
            session_id: session_id.to_string(),
            purpose: TerminalFrameSearchPurpose::Find,
            result: TerminalFrameSearchResult::new(
                TerminalFrameSearchKey {
                    query: "query".to_string(),
                    case_sensitive: false,
                    regex: false,
                    whole_word: false,
                    limit: 100,
                    request_generation: 0,
                },
                1,
                Ok(Vec::new()),
            ),
            process_duration: Duration::ZERO,
        })
    }

    fn snapshot_frame(session_id: &str, offset: usize) -> TerminalFrameEvent {
        TerminalFrameEvent::Snapshot(TerminalFrameSnapshotEvent {
            layout_generation: Default::default(),
            session_id: session_id.to_string(),
            offset,
            snapshot: std::sync::Arc::new(
                nyaterm_terminal::TerminalScreen::default().viewport_snapshot(offset),
            ),
            action_links: None,
            revision: 1,
            purpose: TerminalFrameSnapshotPurpose::Paint,
            snapshot_duration: Duration::ZERO,
            snapshot_stats: Default::default(),
            action_link_stats: Default::default(),
            process_duration: Duration::ZERO,
        })
    }

    fn terminal_view_with_scrollback(scroll_offset: usize) -> TerminalViewState {
        let output = (0..80)
            .map(|index| format!("line-{index:02}"))
            .collect::<Vec<_>>()
            .join("\r\n");
        let mut view = TerminalViewState::from_output(output);
        view.scroll_offset = scroll_offset;
        assert!(view.scrollback_len_for_ui() >= scroll_offset);
        view
    }

    #[test]
    fn terminal_frame_snapshot_requests_only_include_visible_scrolled_sessions() {
        let mut views = HashMap::new();
        let visible_scrolled = terminal_view_with_scrollback(5);
        views.insert("visible-scrolled".to_string(), visible_scrolled);

        let hidden_scrolled = terminal_view_with_scrollback(7);
        views.insert("hidden-scrolled".to_string(), hidden_scrolled);

        let visible_at_bottom = terminal_view_with_scrollback(0);
        views.insert("visible-at-bottom".to_string(), visible_at_bottom);

        assert_eq!(
            terminal_frame_snapshot_request_candidates(
                &views,
                &HashMap::new(),
                &["visible-scrolled", "visible-at-bottom"]
            ),
            vec![("visible-scrolled".to_string(), 5)]
        );
    }

    #[test]
    fn terminal_frame_snapshot_requests_visual_display_offset_with_fractional_scroll() {
        let mut views = HashMap::new();
        views.insert("visible".to_string(), terminal_view_with_scrollback(4));
        let residuals = HashMap::from([("visible".to_string(), 0.25)]);

        assert_eq!(
            terminal_frame_snapshot_request_candidates(&views, &residuals, &["visible"]),
            vec![("visible".to_string(), 5)]
        );
    }

    #[test]
    fn terminal_snapshot_frame_matches_fractional_visual_scroll_target() {
        assert!(terminal_snapshot_frame_matches_scroll_target(0, 0, 0.0, 10));
        assert!(!terminal_snapshot_frame_matches_scroll_target(
            0, 1, 0.0, 10
        ));
        assert!(terminal_snapshot_frame_matches_scroll_target(
            5, 4, 0.25, 10
        ));
        assert!(!terminal_snapshot_frame_matches_scroll_target(
            4, 4, 0.25, 10
        ));
    }

    #[test]
    fn terminal_snapshot_frame_covers_nearby_scroll_target() {
        let view = terminal_view_with_scrollback(6);
        let mut snapshot = view.screen.viewport_snapshot(6);
        let viewport_rows = snapshot.row_count().max(1);
        snapshot.row_data = snapshot
            .rows()
            .iter()
            .cloned()
            .cycle()
            .take(snapshot.row_count().saturating_add(viewport_rows))
            .collect::<Vec<_>>()
            .into();

        assert!(terminal_snapshot_frame_covers_scroll_target(
            6,
            &snapshot,
            7,
            0.0,
            view.scrollback_len_for_ui(),
            viewport_rows,
        ));
        assert!(!terminal_snapshot_frame_matches_scroll_target(
            6,
            7,
            0.0,
            view.scrollback_len_for_ui(),
        ));
    }

    #[test]
    fn terminal_cached_snapshot_coverage_prevents_duplicate_scroll_request() {
        let mut view = terminal_view_with_scrollback(0);
        let cached_key = 4;
        let covered_offset = 6;
        view.scrollback_snapshots.insert(
            cached_key,
            std::sync::Arc::new(view.screen.viewport_snapshot(covered_offset)),
        );

        assert!(!view.scrollback_snapshots.contains_key(&covered_offset));
        assert!(
            terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, covered_offset)
        );
    }

    #[test]
    fn terminal_live_scrollback_prefetch_only_runs_for_viewport_only_snapshot() {
        let mut view = terminal_view_with_scrollback(0);
        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        let viewport_rows = view.viewport_rows_for_ui();
        assert_eq!(
            terminal_live_scrollback_prefetch_offset(&view),
            Some(viewport_rows.saturating_mul(2))
        );

        view.frame_snapshot = Some(std::sync::Arc::new(
            view.screen.viewport_snapshot_with_window(0, 32, 32),
        ));
        assert_eq!(terminal_live_scrollback_prefetch_offset(&view), None);

        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        view.scroll_offset = 1;
        assert_eq!(terminal_live_scrollback_prefetch_offset(&view), None);
    }

    #[test]
    fn terminal_live_action_link_enrichment_deduplicates_and_skips_current_links() {
        let mut view = terminal_view_with_scrollback(0);
        let snapshot = view.screen.viewport_snapshot(0);
        let matchers = ActionLinksMatcherSettings::default();
        let matcher_key = terminal_action_link_matcher_key(true, &matchers);

        assert!(terminal_live_action_link_enrichment_should_enqueue(
            &mut view,
            &snapshot,
            matcher_key,
        ));
        assert!(!terminal_live_action_link_enrichment_should_enqueue(
            &mut view,
            &snapshot,
            matcher_key,
        ));

        view.pending_snapshot_offsets.clear();
        view.frame_action_links = prepare_terminal_frame_action_links(&snapshot, true, &matchers);
        assert!(!terminal_live_action_link_enrichment_should_enqueue(
            &mut view,
            &snapshot,
            matcher_key,
        ));
        assert!(!view.pending_snapshot_offsets.contains(&0));
    }

    #[test]
    fn terminal_live_scrollback_prefetch_skips_cached_target_window() {
        let mut view = terminal_view_with_scrollback(0);
        view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        let offset = terminal_live_scrollback_prefetch_offset(&view).expect("prefetch offset");
        view.scrollback_snapshots.insert(
            offset,
            std::sync::Arc::new(view.screen.viewport_snapshot(offset)),
        );

        assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
        assert_eq!(
            terminal_live_scrollback_prefetch_request_offset(&view),
            None
        );
    }

    #[test]
    fn terminal_user_scroll_snapshot_cache_requires_edge_margin() {
        let mut view = terminal_view_with_scrollback(20);
        let offset = 20;
        view.scrollback_snapshots.insert(
            offset,
            std::sync::Arc::new(view.screen.viewport_snapshot(offset)),
        );

        assert!(terminal_view_has_cached_scrollback_snapshot_covering_offset(&view, offset));
        assert!(!terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
    }

    #[test]
    fn terminal_user_scroll_snapshot_cache_accepts_margin_window() {
        let mut view = terminal_view_with_scrollback(20);
        let offset = 20;
        let mut snapshot = view.screen.viewport_snapshot(offset);
        let viewport_rows = snapshot.row_count().max(1);
        let margin_rows = terminal_scroll_snapshot_ready_margin_rows(viewport_rows);
        snapshot.row_data = snapshot
            .rows()
            .iter()
            .cloned()
            .cycle()
            .take(viewport_rows.saturating_add(margin_rows.saturating_mul(2)))
            .collect::<Vec<_>>()
            .into();
        snapshot.total_rows = snapshot.total_rows.saturating_add(margin_rows);
        view.scrollback_snapshots
            .insert(offset, std::sync::Arc::new(snapshot));

        assert!(terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(&view, offset));
    }

    #[test]
    fn terminal_user_scroll_snapshot_ready_margin_matches_priority_window_scale() {
        assert_eq!(terminal_scroll_snapshot_ready_margin_rows(12), 64);
        assert_eq!(terminal_scroll_snapshot_ready_margin_rows(40), 120);
        assert_eq!(terminal_scroll_snapshot_ready_margin_rows(160), 256);
    }

    #[test]
    fn terminal_user_scroll_snapshot_upgrades_existing_normal_pending_request() {
        let mut view = terminal_view_with_scrollback(20);
        let offset = 20;

        assert!(terminal_scroll_snapshot_request_should_enqueue(
            &mut view, offset, false
        ));
        assert!(view.pending_snapshot_offsets.contains(&offset));
        assert!(!view.priority_pending_snapshot_offsets.contains(&offset));

        assert!(terminal_scroll_snapshot_request_should_enqueue(
            &mut view, offset, true
        ));
        assert!(view.pending_snapshot_offsets.contains(&offset));
        assert!(view.priority_pending_snapshot_offsets.contains(&offset));
        assert!(!terminal_scroll_snapshot_request_should_enqueue(
            &mut view, offset, true
        ));

        let newer_offset = offset + 3;
        assert!(terminal_scroll_snapshot_request_should_enqueue(
            &mut view,
            newer_offset,
            true
        ));
        assert!(!view.pending_snapshot_offsets.contains(&offset));
        assert!(!view.priority_pending_snapshot_offsets.contains(&offset));
        assert!(view.pending_snapshot_offsets.contains(&newer_offset));
        assert!(
            view.priority_pending_snapshot_offsets
                .contains(&newer_offset)
        );
    }

    #[test]
    fn terminal_action_links_cache_requires_current_matcher_key() {
        let matchers = ActionLinksMatcherSettings::default();
        let current_key = terminal_action_link_matcher_key(true, &matchers);
        let lightweight_key = terminal_action_link_matcher_key(false, &matchers);
        let mut links = HashMap::from([(
            3,
            TerminalFrameActionLinks {
                matcher_key: lightweight_key,
                absolute_start_row: 0,
                absolute_end_row: 0,
                row_signatures: Vec::new(),
                matches_by_line: Vec::new(),
                cell_ranges_by_line: Vec::new(),
            },
        )]);

        assert!(!terminal_action_links_current_for_offset(
            &links,
            3,
            current_key
        ));

        links.insert(
            3,
            TerminalFrameActionLinks {
                matcher_key: current_key,
                absolute_start_row: 0,
                absolute_end_row: 0,
                row_signatures: Vec::new(),
                matches_by_line: Vec::new(),
                cell_ranges_by_line: Vec::new(),
            },
        );
        assert!(terminal_action_links_current_for_offset(
            &links,
            3,
            current_key
        ));
    }

    #[test]
    fn terminal_scroll_snapshot_action_links_only_for_priority_user_requests() {
        assert!(terminal_scroll_snapshot_request_action_links_enabled(
            true, true
        ));
        assert!(!terminal_scroll_snapshot_request_action_links_enabled(
            false, true
        ));
        assert!(!terminal_scroll_snapshot_request_action_links_enabled(
            true, false
        ));
    }

    #[test]
    fn terminal_scroll_enrichment_requests_visible_missing_action_links_immediately() {
        let matchers = ActionLinksMatcherSettings::default();
        let matcher_key = terminal_action_link_matcher_key(true, &matchers);
        let mut view = terminal_view_with_scrollback(20);
        let snapshot = view.screen.viewport_snapshot(4);

        assert!(terminal_scroll_enrichment_should_request(
            true,
            4,
            Some(matcher_key),
            Some(&view),
            Some(&snapshot),
        ));
        let (absolute_start_row, absolute_end_row) =
            crate::features::terminal::terminal_surface::terminal_snapshot_absolute_range(
                &snapshot,
            );

        view.scrollback_action_links.insert(
            98,
            TerminalFrameActionLinks {
                matcher_key,
                absolute_start_row,
                absolute_end_row: absolute_start_row + 1,
                row_signatures: snapshot
                    .rows()
                    .iter()
                    .take(1)
                    .map(|row| row.signature)
                    .collect(),
                matches_by_line: vec![Vec::new()],
                cell_ranges_by_line: vec![Vec::new()],
            },
        );
        assert!(terminal_scroll_enrichment_should_request(
            true,
            4,
            Some(matcher_key),
            Some(&view),
            Some(&snapshot),
        ));

        view.scrollback_action_links.insert(
            99,
            TerminalFrameActionLinks {
                matcher_key,
                absolute_start_row,
                absolute_end_row,
                row_signatures: snapshot.rows().iter().map(|row| row.signature).collect(),
                matches_by_line: vec![Vec::new(); snapshot.row_count()],
                cell_ranges_by_line: vec![Vec::new(); snapshot.row_count()],
            },
        );
        assert!(!terminal_scroll_enrichment_should_request(
            true,
            4,
            Some(matcher_key),
            Some(&view),
            Some(&snapshot),
        ));
        assert!(!terminal_scroll_enrichment_should_request(
            false,
            4,
            Some(matcher_key),
            Some(&view),
            Some(&snapshot),
        ));
        assert!(!terminal_scroll_enrichment_should_request(
            true,
            0,
            Some(matcher_key),
            Some(&view),
            Some(&snapshot),
        ));
        assert!(!terminal_scroll_enrichment_should_request(
            true,
            4,
            None,
            Some(&view),
            Some(&snapshot),
        ));
    }

    #[test]
    fn terminal_frame_apply_coalesces_consecutive_output_to_latest_per_session() {
        let mut events = VecDeque::from([
            output_frame("a", 1),
            output_frame("a", 2),
            output_frame("b", 3),
        ]);

        let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

        assert_eq!(coalesced, 1);
        assert!(events.is_empty());
        assert_eq!(frames.len(), 2);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame) if frame.session_id == "a" && frame.revision == 2
        ));
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame)
                if frame.accepted_bytes == 3 && frame.visible_text == "rev-1rev-2"
        ));
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame)
                if frame.snapshot_duration == Duration::from_millis(2)
                    && frame.snapshot_stats.reused_rows == 2
                    && frame.snapshot_stats.rebuilt_rows == 3
        ));
        assert!(matches!(
            &frames[1],
            TerminalFrameEvent::Output(frame) if frame.session_id == "b" && frame.revision == 3
        ));
    }

    #[test]
    fn terminal_frame_apply_prioritizes_visible_output() {
        let mut events = VecDeque::from([
            output_frame("hidden", 1),
            output_frame("visible", 2),
            output_frame("hidden", 3),
        ]);

        let (frames, coalesced) =
            pop_terminal_frame_events_for_apply(&mut events, &["visible".to_string()], true);

        assert_eq!(coalesced, 1);
        assert!(events.is_empty());
        assert_eq!(frames.len(), 2);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame)
                if frame.session_id == "visible" && frame.revision == 2
        ));
        assert!(matches!(
            &frames[1],
            TerminalFrameEvent::Output(frame)
                if frame.session_id == "hidden" && frame.revision == 3
        ));
    }

    #[test]
    fn terminal_frame_apply_preserves_output_effect_barriers() {
        let mut effect = output_frame("a", 3);
        if let TerminalFrameEvent::Output(frame) = &mut effect {
            frame.effects.bell = true;
        }
        let mut events = VecDeque::from([
            output_frame("a", 1),
            output_frame("a", 2),
            effect,
            output_frame("a", 4),
        ]);

        let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

        assert_eq!(coalesced, 1);
        assert!(events.is_empty());
        assert_eq!(frames.len(), 3);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame) if frame.revision == 2
        ));
        assert!(matches!(
            &frames[1],
            TerminalFrameEvent::Output(frame) if frame.revision == 3 && frame.effects.bell
        ));
        assert!(matches!(
            &frames[2],
            TerminalFrameEvent::Output(frame) if frame.revision == 4
        ));
    }

    #[test]
    fn terminal_frame_apply_does_not_coalesce_across_non_output_events() {
        let mut events = VecDeque::from([
            output_frame("a", 1),
            search_frame("a"),
            output_frame("a", 2),
        ]);

        let (first, first_coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
        let (second, second_coalesced) =
            pop_terminal_frame_events_for_apply(&mut events, &[], true);
        let (third, third_coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], true);

        assert_eq!(first_coalesced, 0);
        assert!(matches!(
            &first[0],
            TerminalFrameEvent::Output(frame) if frame.revision == 1
        ));
        assert_eq!(second_coalesced, 0);
        assert!(matches!(second[0], TerminalFrameEvent::Search(_)));
        assert_eq!(third_coalesced, 0);
        assert!(matches!(
            &third[0],
            TerminalFrameEvent::Output(frame) if frame.revision == 2
        ));
        assert!(events.is_empty());
    }

    #[test]
    fn terminal_frame_apply_skips_deferred_events_under_output_pressure() {
        let mut events = VecDeque::from([
            search_frame("a"),
            output_frame("a", 1),
            output_frame("a", 2),
        ]);

        let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

        assert_eq!(coalesced, 1);
        assert_eq!(frames.len(), 1);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame) if frame.revision == 2
        ));
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events.front(),
            Some(TerminalFrameEvent::Search(_))
        ));

        let (pressure_frames, _) = pop_terminal_frame_events_for_apply(&mut events, &[], false);
        assert!(pressure_frames.is_empty());
        assert_eq!(events.len(), 1);

        let (idle_frames, _) = pop_terminal_frame_events_for_apply(&mut events, &[], true);
        assert!(matches!(
            idle_frames.first(),
            Some(TerminalFrameEvent::Search(_))
        ));
        assert!(events.is_empty());
    }

    #[test]
    fn terminal_frame_apply_keeps_snapshots_critical_under_output_pressure() {
        let mut events = VecDeque::from([
            search_frame("a"),
            snapshot_frame("a", 4),
            output_frame("a", 1),
        ]);

        let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

        assert_eq!(coalesced, 0);
        assert_eq!(frames.len(), 1);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Snapshot(frame) if frame.offset == 4
        ));
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events.front(),
            Some(TerminalFrameEvent::Search(_))
        ));

        let (frames, coalesced) = pop_terminal_frame_events_for_apply(&mut events, &[], false);

        assert_eq!(coalesced, 0);
        assert_eq!(frames.len(), 1);
        assert!(matches!(
            &frames[0],
            TerminalFrameEvent::Output(frame) if frame.revision == 1
        ));
        assert!(matches!(
            events.front(),
            Some(TerminalFrameEvent::Search(_))
        ));
    }

    #[test]
    fn terminal_surface_notify_sessions_are_unique_per_drain() {
        let mut sessions = Vec::new();

        push_unique_terminal_surface_session(&mut sessions, "a".to_string());
        push_unique_terminal_surface_session(&mut sessions, "a".to_string());
        push_unique_terminal_surface_session(&mut sessions, "b".to_string());

        assert_eq!(sessions, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn terminal_surface_notify_prefers_full_paint_over_scroll_only() {
        let mut full_sessions = Vec::new();
        let mut scroll_sessions = Vec::new();

        push_unique_terminal_surface_notify(
            &mut full_sessions,
            &mut scroll_sessions,
            TerminalSurfaceFrameNotify::ScrollPositionOnly("a".to_string()),
        );
        push_unique_terminal_surface_notify(
            &mut full_sessions,
            &mut scroll_sessions,
            TerminalSurfaceFrameNotify::Full("a".to_string()),
        );
        push_unique_terminal_surface_notify(
            &mut full_sessions,
            &mut scroll_sessions,
            TerminalSurfaceFrameNotify::ScrollPositionOnly("a".to_string()),
        );
        push_unique_terminal_surface_notify(
            &mut full_sessions,
            &mut scroll_sessions,
            TerminalSurfaceFrameNotify::ScrollPositionOnly("b".to_string()),
        );

        assert_eq!(full_sessions, vec!["a".to_string()]);
        assert_eq!(scroll_sessions, vec!["b".to_string()]);
    }

    #[test]
    fn terminal_frame_deferred_events_wait_for_output_backlog() {
        assert!(terminal_frame_deferred_events_can_apply(false, 0, 0, 0, 0));
        assert!(!terminal_frame_deferred_events_can_apply(true, 0, 0, 0, 0));
        assert!(!terminal_frame_deferred_events_can_apply(false, 1, 0, 0, 0));
        assert!(!terminal_frame_deferred_events_can_apply(false, 0, 1, 0, 0));
        assert!(!terminal_frame_deferred_events_can_apply(false, 0, 0, 1, 0));
        assert!(!terminal_frame_deferred_events_can_apply(false, 0, 0, 0, 1));
    }
}

const TERMINAL_FRAME_EVENT_DRAIN_BATCH: usize = 64;
const TERMINAL_FRAME_EVENT_DRAIN_WALL_BUDGET: Duration = Duration::from_millis(4);
const TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_BATCH: usize = 8;
const TERMINAL_FRAME_INPUT_WAKE_EVENT_DRAIN_WALL_BUDGET: Duration = Duration::from_millis(1);
const TERMINAL_FRAME_EVENT_DRAIN_SLOW_TOTAL: Duration = Duration::from_millis(12);
const TERMINAL_FRAME_EVENT_APPLY_SLOW: Duration = Duration::from_millis(8);
const TERMINAL_FRAME_APPLY_VISIBLE_TEXT_TAIL_CAP: usize = 16 * 1024;

fn limit_osc52_clipboard_reply_text(text: &str) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(MAX_OSC52_REPLY_CHARS) {
        Some((boundary, _)) => std::borrow::Cow::Owned(text[..boundary].to_string()),
        None => std::borrow::Cow::Borrowed(text),
    }
}

fn queue_osc52_clipboard_load_replies(
    clipboard_loads: &mut Vec<TerminalClipboardLoad>,
    clipboard_text: &str,
    pending_pty_writes: &mut Vec<Vec<u8>>,
) {
    let clipboard_text = limit_osc52_clipboard_reply_text(clipboard_text);
    for formatter in clipboard_loads.drain(..) {
        let reply = formatter(clipboard_text.as_ref());
        if !reply.is_empty() {
            pending_pty_writes.push(reply.into_bytes());
        }
    }
}

fn terminal_effects_need_ui_apply(effects: &TerminalEffects) -> bool {
    effects.bell
        || effects.title.is_some()
        || effects.reset_title
        || effects.cwd.is_some()
        || effects.shell_command_started
        || effects.shell_command_finished
        || !effects.pty_write.is_empty()
        || effects.clipboard_store.is_some()
        || !effects.clipboard_loads.is_empty()
}

fn terminal_snapshot_priority_session_ids(
    active_session_id: Option<&str>,
    visible_session_ids: &[&str],
) -> Vec<String> {
    visible_session_ids
        .iter()
        .copied()
        .filter(|session_id| {
            let presentation =
                TerminalPresentation::resolve(active_session_id == Some(*session_id), true);
            TerminalWorkPolicy::for_presentation(presentation).live_snapshot
        })
        .map(str::to_string)
        .collect()
}

fn terminal_output_frame_surface_notify(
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

fn terminal_output_frame_needs_chrome_notify(
    unread_changed: bool,
    effects_need_ui_apply: bool,
) -> bool {
    // Chrome-level notify only: unread badges / effects that change shell chrome.
    // Visible grid updates are handled by TerminalSurface entity notify.
    unread_changed || effects_need_ui_apply
}

fn terminal_search_frame_apply_result(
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

fn terminal_selected_occurrence_frame_is_current(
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

fn terminal_apply_search_result_to_view(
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

struct TerminalFrameSearchKeys<'a> {
    current: Option<&'a TerminalFrameSearchKey>,
    result: &'a TerminalFrameSearchKey,
}

fn terminal_window_node_visible_tab_ids(root: &TerminalWindowNode) -> Vec<&str> {
    let mut ids = Vec::new();
    collect_terminal_window_node_visible_tab_ids(root, &mut ids);
    ids
}

fn collect_terminal_window_node_visible_tab_ids<'a>(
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

#[cfg(test)]
mod tests;
