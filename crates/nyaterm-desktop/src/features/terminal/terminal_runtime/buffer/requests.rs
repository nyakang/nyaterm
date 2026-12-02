use super::super::view_io::{terminal_cached_snapshot_is_current, terminal_visual_display_offset};
use crate::features::NyaTermApp;
use crate::features::formatting::trim_terminal_output_to;
use crate::features::terminal::terminal_surface::terminal_snapshot_absolute_range;
use crate::features::terminal::terminal_surface_entity::terminal_snapshot_covers_display_offset;
use crate::models::{
    TERMINAL_UI_OUTPUT_TAIL_CAP, TerminalFrameActionLinks, TerminalFrameOutputSubmission,
    TerminalFrameSearchKey, TerminalFrameSearchPurpose, TerminalPresentation, TerminalViewState,
    TerminalWorkPolicy, terminal_action_link_matcher_key, terminal_frame_scroll_window_extra_rows,
    terminal_frame_search_result_is_current,
};
use gpui::Context;
use nyaterm_terminal::TerminalSnapshot;
use std::collections::HashMap;
use std::time::{Duration, Instant};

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
    pub(super) fn request_terminal_live_scrollback_prefetch(&mut self, session_id: &str) -> bool {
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
    pub(super) fn schedule_terminal_live_scrollback_prefetch(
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
    pub(super) fn request_terminal_frame_snapshot_for_scroll_text(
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
}
pub(super) fn terminal_find_request_still_pending(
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
pub(super) fn terminal_live_scrollback_prefetch_offset(view: &TerminalViewState) -> Option<usize> {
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
pub(super) fn terminal_live_scrollback_prefetch_request_offset(
    view: &TerminalViewState,
) -> Option<usize> {
    let offset = terminal_live_scrollback_prefetch_offset(view)?;
    (!terminal_view_has_cached_scrollback_snapshot_covering_offset(view, offset)).then_some(offset)
}
pub(super) fn terminal_view_has_cached_scrollback_snapshot_covering_offset(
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
pub(super) fn terminal_scroll_snapshot_ready_margin_rows(viewport_rows: usize) -> usize {
    terminal_frame_scroll_window_extra_rows(viewport_rows, true)
}
pub(super) fn terminal_snapshot_margin_for_display_offset(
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
pub(super) fn terminal_snapshot_covers_display_offset_with_margin(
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
pub(super) fn terminal_view_has_cached_scroll_snapshot_ready_for_user_scroll(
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
pub(super) fn terminal_scroll_snapshot_request_should_enqueue(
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
pub(super) fn terminal_scroll_snapshot_request_action_links_enabled(
    priority: bool,
    action_links_enabled: bool,
) -> bool {
    priority && action_links_enabled
}
pub(super) fn terminal_live_action_link_enrichment_should_enqueue(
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
pub(super) fn terminal_frame_snapshot_request_candidates(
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
pub(super) fn terminal_frame_snapshot_prefetch_offset(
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
pub(super) fn terminal_snapshot_frame_matches_scroll_target(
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
pub(super) fn terminal_snapshot_frame_covers_scroll_target(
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
pub(super) fn terminal_action_links_current_for_offset(
    scrollback_action_links: &HashMap<usize, TerminalFrameActionLinks>,
    offset: usize,
    matcher_key: u64,
) -> bool {
    scrollback_action_links
        .get(&offset)
        .is_some_and(|links| links.matcher_key == matcher_key)
}
pub(super) fn terminal_action_links_current_for_snapshot(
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
pub(in crate::features::terminal::terminal_runtime) fn terminal_scroll_enrichment_should_request(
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
pub(super) fn terminal_snapshot_priority_session_ids(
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
pub(super) const TERMINAL_LIVE_PREFETCH_IDLE_DELAY: Duration = Duration::from_millis(80);
pub(super) const TERMINAL_FIND_REQUEST_RETRY: Duration = Duration::from_millis(500);
