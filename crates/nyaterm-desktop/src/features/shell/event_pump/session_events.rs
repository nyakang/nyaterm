use crate::features::session::notice_runtime::session_notice_text;
use crate::features::session::notices::SessionNoticeKind;
use crate::features::shell::event_pump::helpers::{
    SESSION_EVENT_DRAIN_CONNECT_SETTLE_OUTPUT_BUDGET, SESSION_EVENT_DRAIN_SLOW_CHUNK,
    SessionEventDrainBudget, SessionEventDrainTimings, connect_settle_active,
    session_event_backlog_active, session_event_drain_budget, session_event_drain_is_slow,
    session_event_drain_should_yield, session_event_input_wake_drain_budget,
    terminal_frame_backlog_active_from_counts, terminal_log_plain_text,
    terminal_output_dropped_marker,
};
use crate::features::{NyaTermApp, formatting::short_id};
use crate::models::recording::ExecutionRecordingEvent;
use gpui::Context;
use nyaterm_core::completion::session_history::CommandHistoryLearning;
use nyaterm_transport::SessionEvent;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum SessionOutputDrainStep {
    SidebandOnly {
        chunk_duration: Duration,
        root_chrome_dirty: bool,
    },
    Accepted {
        chunk_duration: Duration,
        root_chrome_dirty: bool,
    },
}

impl SessionOutputDrainStep {
    fn chunk_duration(self) -> Duration {
        match self {
            Self::SidebandOnly { chunk_duration, .. } | Self::Accepted { chunk_duration, .. } => {
                chunk_duration
            }
        }
    }

    fn root_chrome_dirty(self) -> bool {
        match self {
            Self::SidebandOnly {
                root_chrome_dirty, ..
            }
            | Self::Accepted {
                root_chrome_dirty, ..
            } => root_chrome_dirty,
        }
    }
}

fn terminal_output_has_error_keyword(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    [
        "permission denied",
        "no space left on device",
        "connection refused",
        "segmentation fault",
        "out of memory",
        "cannot allocate memory",
        "command not found",
        "module not found",
        "port already in use",
    ]
    .iter()
    .any(|keyword| lower.contains(keyword))
        || ascii_word_present(&lower, "error")
        || ascii_word_present(&lower, "failed")
}

fn ascii_word_present(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(index, _)| {
        let before = index
            .checked_sub(1)
            .and_then(|before| text.as_bytes().get(before))
            .copied();
        let after = text.as_bytes().get(index + word.len()).copied();
        !before.is_some_and(|value| value.is_ascii_alphanumeric() || value == b'_')
            && !after.is_some_and(|value| value.is_ascii_alphanumeric() || value == b'_')
    })
}

fn terminal_error_notice_output(output: &str) -> String {
    const LIMIT: usize = 4_000;
    let char_count = output.chars().count();
    if char_count <= LIMIT {
        return output.to_string();
    }
    output
        .chars()
        .skip(char_count.saturating_sub(LIMIT))
        .collect()
}

impl NyaTermApp {
    pub(in crate::features) fn drain_session_events(&mut self, cx: &mut Context<Self>) -> bool {
        let settle = connect_settle_active(self.shell.runtime.connect_settle_until, Instant::now());
        let mut drain_budget =
            session_event_drain_budget(self.runtime_output_pressure_active() || settle);
        if settle {
            // First frames after connect: smaller wall budget leaves room for paint.
            drain_budget.wall_budget = Duration::from_millis(4);
            drain_budget.max_output_bytes = drain_budget
                .max_output_bytes
                .min(SESSION_EVENT_DRAIN_CONNECT_SETTLE_OUTPUT_BUDGET);
        }
        self.drain_session_events_with_budget(cx, drain_budget, true)
    }

    pub(in crate::features) fn drain_session_events_for_input_wake(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drain_session_events_with_budget(cx, session_event_input_wake_drain_budget(), false)
    }

    fn drain_session_events_with_budget(
        &mut self,
        cx: &mut Context<Self>,
        drain_budget: SessionEventDrainBudget,
        drain_sideband_workers: bool,
    ) -> bool {
        self.ensure_resilient_auxiliary_services(cx);
        let drain_started_at = Instant::now();
        let mut root_chrome_dirty = false;
        // Common calm path: no local pending events, no bridge UI work, no file
        // transfer sideband. Skip harvest/atomics so idle and window-drag ticks
        // do not touch the session event pipeline at all.
        if self.session.pending_events_are_empty()
            && !self.session.event_bridge_has_pending_ui_work()
            && (!drain_sideband_workers || !self.session.has_protocol_runtime_sessions())
        {
            if self.shell.runtime.session_event_queued_events != 0
                || self.shell.runtime.session_event_queued_output_bytes != 0
                || self.shell.runtime.session_event_backlog_active
                || self.shell.runtime.session_event_last_output_event_count != 0
                || self.shell.runtime.session_event_last_drained_output_bytes != 0
            {
                self.shell.runtime.session_event_queued_events = 0;
                self.shell.runtime.session_event_queued_output_bytes = 0;
                self.shell.runtime.session_event_backlog_active = false;
                self.shell.runtime.session_event_last_output_event_count = 0;
                self.shell.runtime.session_event_last_drained_output_bytes = 0;
            }
            return false;
        }
        // Bridge encoding/scrollback and per-session routing are updated on the
        // state transitions that need them, not on every runtime tick.
        if drain_sideband_workers {
            root_chrome_dirty |= self.drain_xymodem_worker_events(cx);
            root_chrome_dirty |= self.drain_zmodem_worker_events(cx);
            root_chrome_dirty |= self.drain_trzsz_download_worker_events(cx);
            root_chrome_dirty |= self.drain_trzsz_upload_prepare_events(cx);
            root_chrome_dirty |= self.drain_trzsz_upload_worker_events(cx);
        }
        let mut drained_events = 0usize;
        let mut output_event_count = 0usize;
        let mut drain_timings = SessionEventDrainTimings::default();
        let mut max_output_chunk_duration = Duration::ZERO;
        let mut processed_output_bytes = 0usize;
        let mut transport_queued_events = 0usize;
        let mut transport_queued_output_bytes = 0usize;
        let mut bridge_direct_output_events = 0u64;
        let mut bridge_direct_output_bytes = 0u64;
        let mut bridge_direct_backpressure_events = 0u64;
        let mut bridge_direct_backpressure_bytes = 0u64;
        let mut bridge_drained_ui_events = 0usize;
        let mut bridge_drained_ui_output_bytes = 0usize;
        let mut pending_frame_outputs: Vec<(String, Vec<u8>)> = Vec::new();
        let mut output_boundary_waiting_for_sideband = None;
        if self.session.pending_events_are_empty() {
            if self.session.event_bridge_has_pending_ui_work() {
                let drain = self
                    .session
                    .drain_event_bridge(drain_budget.max_events, drain_budget.max_output_bytes);
                transport_queued_events = drain
                    .stats
                    .source_queued_events
                    .saturating_add(drain.stats.ui_queued_events);
                transport_queued_output_bytes = drain
                    .stats
                    .source_queued_output_bytes
                    .saturating_add(drain.stats.ui_queued_output_bytes);
                bridge_direct_output_events = drain.stats.direct_output_events;
                bridge_direct_output_bytes = drain.stats.direct_output_bytes;
                bridge_direct_backpressure_events = drain.stats.direct_backpressure_events;
                bridge_direct_backpressure_bytes = drain.stats.direct_backpressure_bytes;
                bridge_drained_ui_events = drain.stats.drained_ui_events;
                bridge_drained_ui_output_bytes = drain.stats.drained_ui_output_bytes;
                if drain.stats.dropped_output_bytes > 0 {
                    self.shell.runtime.session_event_dropped_output_bytes = self
                        .shell
                        .runtime
                        .session_event_dropped_output_bytes
                        .saturating_add(drain.stats.dropped_output_bytes as u64);
                }
                self.session.extend_pending_events(drain.events);
            } else {
                // Direct-output-only ticks: harvest counters without UI queue lock.
                let stats = self.session.harvest_event_bridge_stats();
                transport_queued_events = stats
                    .source_queued_events
                    .saturating_add(stats.ui_queued_events);
                transport_queued_output_bytes = stats
                    .source_queued_output_bytes
                    .saturating_add(stats.ui_queued_output_bytes);
                bridge_direct_output_events = stats.direct_output_events;
                bridge_direct_output_bytes = stats.direct_output_bytes;
                bridge_direct_backpressure_events = stats.direct_backpressure_events;
                bridge_direct_backpressure_bytes = stats.direct_backpressure_bytes;
            }
        }

        if !self.session.pending_events_are_empty() {
            while let Some(event) = self.session.pop_pending_event() {
                if let SessionEvent::Output { session_id, .. } = &event {
                    // Either UI queue can outlive the tab. Reject stale bytes
                    // before sideband handling can defer them or create state.
                    if !self.session.has_session(session_id)
                        || self.terminal.session_id_is_retired(session_id)
                    {
                        continue;
                    }
                    if !self.trzsz_output_ready(session_id) {
                        self.session.defer_pending_event(event);
                        break;
                    }
                }
                drained_events += 1;
                match event {
                    SessionEvent::MoshFrame { session_id, frame } => {
                        self.submit_mosh_frame(&session_id, frame);
                    }
                    SessionEvent::Output { session_id, data } => {
                        self.ensure_sftp_session_view(&session_id, cx);
                        output_event_count += 1;
                        let chunk_input_bytes = data.len();
                        processed_output_bytes =
                            processed_output_bytes.saturating_add(chunk_input_bytes);
                        let step = self.handle_session_output_event(
                            session_id,
                            data,
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                            cx,
                        );
                        max_output_chunk_duration =
                            max_output_chunk_duration.max(step.chunk_duration());
                        root_chrome_dirty |= step.root_chrome_dirty();
                        if matches!(step, SessionOutputDrainStep::SidebandOnly { .. })
                            && session_event_drain_should_yield(
                                drain_started_at,
                                !self.session.pending_events_are_empty(),
                                transport_queued_events,
                                transport_queued_output_bytes,
                                drain_budget,
                            )
                        {
                            break;
                        }
                    }
                    SessionEvent::OutputBoundary { session_id, token } => {
                        if token.starts_with("encoding:") {
                            if !self.session_sideband_detectors_idle(&session_id)
                                && !self.xymodem_transfer_active(&session_id)
                                && !self.trzsz_transfer_active(&session_id)
                                && !self.zmodem_owns_terminal_input(&session_id)
                            {
                                output_boundary_waiting_for_sideband = Some(session_id.clone());
                                self.session
                                    .defer_pending_event(SessionEvent::OutputBoundary {
                                        session_id,
                                        token,
                                    });
                                break;
                            }
                            self.flush_pending_session_frame_outputs(
                                &mut pending_frame_outputs,
                                &mut drain_timings,
                            );
                            self.complete_terminal_encoding_change(&session_id, &token, cx);
                            continue;
                        }
                        if (self.is_script_output_boundary(&token)
                            || self.is_plugin_boundary(&session_id, &token))
                            && !self.session_sideband_detectors_idle(&session_id)
                        {
                            if self.xymodem_transfer_active(&session_id)
                                || self.trzsz_transfer_active(&session_id)
                                || self.zmodem_owns_terminal_input(&session_id)
                            {
                                self.stop_plugin_observer(&session_id, "SessionBusy");
                                self.stop_scripts_for_session(&session_id, cx);
                            } else {
                                // Held protocol prefixes precede this source fence.
                                // Drain them before registering a fresh observer or
                                // returning a discard cursor; later source bytes
                                // must remain behind the fence until then.
                                output_boundary_waiting_for_sideband = Some(session_id.clone());
                                self.session
                                    .defer_pending_event(SessionEvent::OutputBoundary {
                                        session_id,
                                        token,
                                    });
                                break;
                            }
                        }
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        self.macro_output_boundary(&session_id, &token);
                        self.script_output_boundary(&session_id, &token, cx);
                        self.plugin_output_boundary(&session_id, &token, cx);
                        if let Some(event) = self
                            .mcp
                            .capabilities
                            .terminal_executions
                            .begin_capture(&session_id, &token)
                        {
                            self.present_terminal_execution(event);
                        }
                    }
                    SessionEvent::OutputDropped { session_id, bytes } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        root_chrome_dirty |=
                            self.handle_session_output_dropped_event(session_id, bytes, cx);
                    }
                    SessionEvent::CwdChanged { session_id, cwd } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        self.apply_session_cwd(&session_id, cwd, cx);
                    }
                    SessionEvent::CommandContext {
                        session_id,
                        context,
                    } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        self.commands
                            .set_command_context(session_id.clone(), context);
                        // Mode confirmation and shell discovery can arrive in
                        // either order, including with a zero startup delay.
                        let startup = self.session.metadata_mut(&session_id).and_then(|metadata| {
                            metadata
                                .pending_ssh_startup_command
                                .as_ref()
                                .is_some_and(
                                    crate::models::StartupCommandRequest::is_directory_inheritance,
                                )
                                .then(|| metadata.pending_ssh_startup_command.take())
                                .flatten()
                        });
                        if let Some(startup) = startup {
                            self.schedule_startup_command(session_id, startup, cx);
                        }
                    }
                    SessionEvent::CommandAccepted {
                        session_id,
                        command,
                    } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        let recorded = self
                            .session
                            .take_recorded_command_submission(&session_id, &command);
                        if recorded
                            .is_some_and(|learning| learning != CommandHistoryLearning::GlobalOnly)
                        {
                            continue;
                        }
                        // Matched input has already passed the privacy gate. Its
                        // report must not consume latches belonging to newer input.
                        if recorded.is_none() {
                            self.commands.take_completion_confirmed(&session_id);
                            let sensitive = self.commands.take_completion_sensitive(&session_id)
                                || self.recording_input_is_sensitive(&session_id);
                            if !nyaterm_core::completion::privacy::command_may_be_learned(
                                &command, sensitive,
                            ) {
                                continue;
                            }
                            self.session
                                .record_accepted_command_history(&session_id, &command);
                        }
                        let context = self
                            .commands
                            .command_context(&session_id)
                            .map(|_| self.command_suggestion_context(&session_id));
                        let queued = if let Some(context) = context {
                            self.commands.observe_completion_submission(
                                context,
                                command,
                                recorded.is_none(),
                            )
                        } else if recorded.is_none() {
                            self.commands.queue_command_history(vec![command])
                        } else {
                            true
                        };
                        if !queued {
                            self.settings.update_store_status(
                                "command history worker is unavailable",
                                false,
                            );
                            self.request_settings_panel_refresh(cx);
                        }
                    }
                    SessionEvent::TmuxState { session_id, state } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        root_chrome_dirty |=
                            self.handle_session_tmux_state_event(session_id, *state, cx);
                    }
                    SessionEvent::SshRuntimeModeConfirmed { session_id, mode } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        if !self.terminal.session_id_is_retired(&session_id)
                            && let Some(metadata) = self.session.metadata_mut(&session_id)
                            && metadata.confirm_ssh_runtime_mode(mode)
                        {
                            let startup = metadata.pending_ssh_startup_command.take();
                            if mode == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp {
                                self.terminal.cancel_pending_automatic_input(&session_id);
                                self.ensure_sftp_session_view(&session_id, cx);
                            } else if let Some(startup) = startup {
                                self.schedule_startup_command(session_id, startup, cx);
                            }
                            root_chrome_dirty = true;
                        }
                    }
                    SessionEvent::Exited { session_id, reason } => {
                        self.terminal.cancel_pending_automatic_input(&session_id);
                        self.extension_session_event(&session_id, false, cx);
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        let reason = if self.session.metadata(&session_id).is_some_and(|metadata| {
                            matches!(
                                metadata.launch_config,
                                crate::models::SessionLaunchConfig::AdbShell(_)
                            )
                        }) {
                            crate::features::android::labels::shell_event_message(&reason)
                        } else {
                            reason
                        };
                        root_chrome_dirty |=
                            self.handle_session_exited_event(session_id, reason, cx);
                    }
                    SessionEvent::CleanupFailed { operation, .. } => {
                        self.shell
                            .set_status(format!("Local session cleanup failed: {operation:?}"));
                        root_chrome_dirty = true;
                    }
                    SessionEvent::Notice { session_id, notice } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        if !self.terminal.session_id_is_retired(&session_id)
                            && self.session.has_session(&session_id)
                        {
                            let kind = SessionNoticeKind::Transport(notice);
                            let (title, detail) = session_notice_text(&kind);
                            if !matches!(
                                kind,
                                SessionNoticeKind::Transport(
                                    nyaterm_transport::session_notice::SessionNotice::MoshNetwork { .. } | nyaterm_transport::session_notice::SessionNotice::EtNetwork { .. }
                                )
                            ) {
                                self.terminal.submit_system_recording(
                                    &session_id,
                                    format!("{title}: {detail}"),
                                );
                            }
                            root_chrome_dirty |= self.publish_session_notice(&session_id, kind);
                        }
                    }
                    SessionEvent::Error {
                        session_id,
                        message,
                    } => {
                        self.flush_pending_session_frame_outputs(
                            &mut pending_frame_outputs,
                            &mut drain_timings,
                        );
                        let message =
                            if self.session.metadata(&session_id).is_some_and(|metadata| {
                                matches!(
                                    metadata.launch_config,
                                    crate::models::SessionLaunchConfig::AdbShell(_)
                                )
                            }) {
                                crate::features::android::labels::shell_event_message(&message)
                            } else {
                                message
                            };
                        root_chrome_dirty |=
                            self.handle_session_error_event(session_id, message, cx);
                    }
                }
                if session_event_drain_should_yield(
                    drain_started_at,
                    !self.session.pending_events_are_empty(),
                    transport_queued_events,
                    transport_queued_output_bytes,
                    drain_budget,
                ) {
                    break;
                }
            }
        }
        // Process queued continuations before expiring detector prefixes. An
        // incomplete marker must also release text when no next packet arrives.
        if drain_sideband_workers
            && (output_boundary_waiting_for_sideband.is_some()
                || (self.session.pending_events_are_empty()
                    && !self.session.event_bridge_has_pending_ui_work()))
        {
            let now = Instant::now();
            let (mut outputs, dirty) = if let Some(session) = &output_boundary_waiting_for_sideband
            {
                self.drain_zmodem_idle_output_for_session(session, now, cx)
            } else {
                self.drain_zmodem_idle_output(now, cx)
            };
            root_chrome_dirty |= dirty;
            let (trzsz_outputs, dirty) =
                if let Some(session) = &output_boundary_waiting_for_sideband {
                    self.drain_trzsz_idle_output_for_session(session, now, cx)
                } else {
                    self.drain_trzsz_idle_output(now, cx)
                };
            root_chrome_dirty |= dirty;
            outputs.extend(trzsz_outputs);
            for (session_id, data) in outputs {
                let started_at = Instant::now();
                output_event_count += 1;
                processed_output_bytes = processed_output_bytes.saturating_add(data.len());
                let mut chunk_timings = SessionEventDrainTimings::default();
                let writer = self.recording.writer();
                if !writer
                    .capture_policy(&session_id)
                    .include_binary_transfer_payloads
                {
                    writer.write_raw_output(&session_id, &data);
                }
                self.handle_session_output_after_sideband(
                    &session_id,
                    data,
                    &mut pending_frame_outputs,
                    &mut drain_timings,
                    &mut chunk_timings,
                    cx,
                );
                drain_timings.output_total += started_at.elapsed();
                // Submit held bytes before allowing the bridge to send later
                // output directly to the frame worker.
                self.flush_pending_session_frame_outputs(
                    &mut pending_frame_outputs,
                    &mut drain_timings,
                );
                self.sync_session_event_bridge_session_policy(&session_id);
            }
        }
        self.flush_pending_session_frame_outputs(&mut pending_frame_outputs, &mut drain_timings);
        // A finished handoff must not pin a plain-text session to the UI drain
        // path for as long as its backlog lasts: the bridge only releases the
        // handoff once its queue reaches zero, which a sustained flood never
        // does. Take the remaining queued bytes here, on the UI thread and with
        // nothing of ours in flight, so they stay ahead of the direct output that
        // follows them.
        let mut handoff_sessions = self
            .session
            .session_ids()
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
        if let Some(active_session_id) = self.session.active_id_owned()
            && !handoff_sessions.contains(&active_session_id)
        {
            handoff_sessions.push(active_session_id);
        }
        let mut handoff_event_budget = drain_budget
            .max_events
            .saturating_sub(drained_events.saturating_add(bridge_drained_ui_events));
        let mut handoff_output_budget = drain_budget
            .max_output_bytes
            .saturating_sub(processed_output_bytes);
        for session_id in handoff_sessions {
            if handoff_event_budget == 0
                || handoff_output_budget == 0
                || self.session.pending_events_contain_session(&session_id)
                || self.session.encoding_change_is_pending(&session_id)
                || self.session_has_active_ai_capture(&session_id)
                || !self.session_sideband_detectors_idle(&session_id)
            {
                continue;
            }
            let handoff_outputs = self.session.take_event_bridge_ui_handoff_for_direct(
                &session_id,
                handoff_event_budget,
                handoff_output_budget,
            );
            if handoff_outputs.is_empty() {
                continue;
            }
            for data in handoff_outputs {
                handoff_event_budget = handoff_event_budget.saturating_sub(1);
                handoff_output_budget = handoff_output_budget.saturating_sub(data.len());
                output_event_count += 1;
                processed_output_bytes = processed_output_bytes.saturating_add(data.len());
                let mut chunk_timings = SessionEventDrainTimings::default();
                let writer = self.recording.writer();
                if !writer
                    .capture_policy(&session_id)
                    .include_binary_transfer_payloads
                {
                    writer.write_raw_output(&session_id, &data);
                }
                self.handle_session_output_after_sideband(
                    &session_id,
                    data,
                    &mut pending_frame_outputs,
                    &mut drain_timings,
                    &mut chunk_timings,
                    cx,
                );
            }
            self.flush_pending_session_frame_outputs(
                &mut pending_frame_outputs,
                &mut drain_timings,
            );
            // The fence is released only after the extracted bytes are in the
            // frame queue. New bridge output remains queued behind the fence if
            // it arrived while this batch was being submitted.
            self.session
                .release_event_bridge_ui_handoff_for_direct(&session_id);
            self.sync_session_event_bridge_session_policy(&session_id);
            if session_event_drain_should_yield(
                drain_started_at,
                !self.session.pending_events_are_empty(),
                transport_queued_events,
                transport_queued_output_bytes,
                drain_budget,
            ) {
                break;
            }
        }
        self.session.complete_event_bridge_ui_drain();

        let queued_events =
            transport_queued_events.saturating_add(self.session.pending_event_count());
        let queued_output_bytes =
            transport_queued_output_bytes.saturating_add(self.session.pending_event_output_bytes());
        let drained_output_bytes = processed_output_bytes;
        self.shell.runtime.session_event_queued_events = queued_events;
        self.shell.runtime.session_event_queued_output_bytes = queued_output_bytes;
        self.shell.runtime.session_event_last_output_event_count = output_event_count;
        self.shell.runtime.session_event_last_drained_output_bytes = drained_output_bytes;

        self.shell.runtime.session_event_backlog_active = session_event_backlog_active(
            drained_events,
            drained_output_bytes,
            queued_output_bytes,
            drain_budget,
        );

        if session_event_drain_is_slow(drain_timings.output_total, max_output_chunk_duration)
            && self.should_log_slow_diagnostic("session_event_drain", Instant::now())
        {
            tracing::warn!(
                diagnostic = "session_event_drain",
                drained_events,
                output_event_count,
                drained_output_bytes,
                drain_output_budget = drain_budget.max_output_bytes,
                queued_events,
                queued_output_bytes,
                bridge_direct_output_events,
                bridge_direct_output_bytes,
                bridge_direct_backpressure_events,
                bridge_direct_backpressure_bytes,
                bridge_drained_ui_events,
                bridge_drained_ui_output_bytes,
                dropped_output_bytes = self.shell.runtime.session_event_dropped_output_bytes,
                drain_total_ms = drain_started_at.elapsed().as_millis(),
                output_total_ms = drain_timings.output_total.as_millis(),
                max_output_chunk_ms = max_output_chunk_duration.as_millis(),
                zmodem_us = drain_timings.zmodem.as_micros(),
                trzsz_us = drain_timings.trzsz.as_micros(),
                decode_us = drain_timings.decode.as_micros(),
                recording_us = drain_timings.recording.as_micros(),
                terminal_append_us = drain_timings.terminal_append.as_micros(),
                credential_autofill_us = drain_timings.credential_autofill.as_micros(),
                ai_capture_us = drain_timings.ai_capture.as_micros(),
                "slow session event drain"
            );
        }
        root_chrome_dirty
    }

    fn handle_session_output_dropped_event(
        &mut self,
        session_id: String,
        bytes: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.session.has_session(&session_id)
            || self.terminal.session_id_is_retired(&session_id)
        {
            return false;
        }
        self.stop_macros_for_session(&session_id, cx);
        self.stop_plugin_observer(&session_id, "OutputLost");
        self.fail_scripts_for_session(
            &session_id,
            nyaterm_automation_runtime::host::ErrorKind::OutputLost,
            "Terminal output was lost",
            cx,
        );
        self.note_trzsz_output_discontinuity(&session_id);
        self.cancel_xymodem_transfer(&session_id);
        let mut root_chrome_dirty = self.note_zmodem_output_discontinuity(&session_id, bytes, cx);
        self.note_terminal_execution_output_dropped(&session_id, cx);
        self.session.route_session_events_to_ui(&session_id);
        let encoding = self.effective_session_encoding(&session_id);
        self.terminal
            .note_session_output_discontinuity(session_id.clone(), &encoding, bytes);
        let marker = terminal_output_dropped_marker(bytes);
        self.recording
            .write_local_message(session_id.clone(), marker.clone());
        root_chrome_dirty |=
            self.publish_session_notice(&session_id, SessionNoticeKind::OutputDropped(bytes));
        if self.session.active_id() == Some(session_id.as_str()) {
            self.shell.set_status(format!(
                "terminal output overloaded; dropped {} queued byte(s)",
                bytes
            ));
            root_chrome_dirty = true;
        }
        root_chrome_dirty
    }

    fn handle_session_exited_event(
        &mut self,
        session_id: String,
        reason: String,
        cx: &mut Context<Self>,
    ) -> bool {
        self.stop_plugin_observer(&session_id, "Disconnected");
        self.fail_scripts_for_session(
            &session_id,
            nyaterm_automation_runtime::host::ErrorKind::Disconnected,
            "The script session disconnected",
            cx,
        );
        if self.terminal.session_id_is_retired(&session_id) {
            return false;
        }
        let known_session = self.session.has_session(&session_id);
        tracing::warn!(
            diagnostic = "session_exited",
            session_id = %session_id,
            known_session,
            "session exited or disconnected"
        );
        let log_reason = terminal_log_plain_text(&reason);
        let android = self.session.metadata(&session_id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::AdbShell(_)
            )
        });
        let log = if android {
            format!(
                "\n# {}: {log_reason}\n",
                nyaterm_i18n::t!("sessionNotice.disconnected")
            )
        } else {
            format!("\n# session disconnected: {log_reason}\n")
        };
        if known_session && !self.session.is_disconnected(&session_id) {
            self.recording.write_local_message(session_id.clone(), log);
            self.publish_session_notice(&session_id, SessionNoticeKind::Disconnected(reason));
        }
        self.clear_trzsz_session(&session_id);
        self.disconnect_xymodem_session(&session_id, cx);
        self.clear_zmodem_session(&session_id, cx);
        self.session.clear_event_bridge_session(&session_id);
        self.disconnect_recording_for_session(&session_id);
        let _ = self.session.manager().close(&session_id);
        if known_session {
            // Keep the tab so the user can reconnect (Tauri disconnected pane).
            self.mark_session_disconnected(&session_id, cx);
            self.shell.set_status(
                if self.session.metadata(&session_id).is_some_and(|metadata| {
                    matches!(
                        metadata.launch_config,
                        crate::models::SessionLaunchConfig::AdbShell(_)
                    )
                }) {
                    nyaterm_i18n::t!("android.errors.disconnected").into_owned()
                } else {
                    format!("session disconnected {}", short_id(&session_id))
                },
            );
        } else {
            self.shell
                .set_status(format!("session exited {}", short_id(&session_id)));
        }
        true
    }

    fn handle_session_error_event(
        &mut self,
        session_id: String,
        message: String,
        cx: &mut Context<Self>,
    ) -> bool {
        self.fail_scripts_for_session(
            &session_id,
            nyaterm_automation_runtime::host::ErrorKind::Host,
            "The script session failed",
            cx,
        );
        if self.terminal.session_id_is_retired(&session_id) {
            return false;
        }
        self.terminal.invalidate_shell_editing_session(&session_id);
        tracing::warn!(
            diagnostic = "session_error",
            session_id = %session_id,
            "session error"
        );
        let log_message = terminal_log_plain_text(&message);
        let android = self.session.metadata(&session_id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::AdbShell(_)
            )
        });
        let log = if android {
            format!(
                "\n# {}: {log_message}\n",
                nyaterm_i18n::t!("sessionNotice.error")
            )
        } else {
            format!("\n# session error: {log_message}\n")
        };
        if !session_id.is_empty() {
            self.sync_session_event_bridge_session_policy(&session_id);
            self.recording
                .write_local_message(session_id.clone(), log.clone());
        }
        if self.session.has_session(&session_id) {
            self.publish_session_notice(&session_id, SessionNoticeKind::Error(message));
        } else {
            self.notify_background_operation(
                "session-error",
                nyaterm_ui::notification::NyaNotificationKind::Error,
                session_notice_text(&SessionNoticeKind::Error(message)).1,
                cx,
            );
        }
        true
    }

    fn handle_session_output_event(
        &mut self,
        session_id: String,
        data: Vec<u8>,
        pending_frame_outputs: &mut Vec<(String, Vec<u8>)>,
        drain_timings: &mut SessionEventDrainTimings,
        cx: &mut Context<Self>,
    ) -> SessionOutputDrainStep {
        if !self.session.has_session(&session_id)
            || self.terminal.session_id_is_retired(&session_id)
        {
            return SessionOutputDrainStep::SidebandOnly {
                chunk_duration: Duration::ZERO,
                root_chrome_dirty: false,
            };
        }
        let recording_writer = self.recording.writer();
        let include_transfer_payloads = recording_writer
            .capture_policy(&session_id)
            .include_binary_transfer_payloads;
        if include_transfer_payloads {
            recording_writer.write_raw_output(&session_id, &data);
        }
        let chunk_started_at = Instant::now();
        let chunk_input_bytes = data.len();
        let mut chunk_timings = SessionEventDrainTimings::default();
        let mut root_chrome_dirty = false;
        let sideband_bypass = self.session_output_can_bypass_sideband_detectors(&session_id, &data);
        let data = if sideband_bypass {
            data
        } else {
            if let Some(data) = self.process_xymodem_output(&session_id, &data)
                && data.is_empty()
            {
                self.flush_pending_session_frame_outputs(pending_frame_outputs, drain_timings);
                self.sync_session_event_bridge_session_policy(&session_id);
                let chunk_duration = chunk_started_at.elapsed();
                drain_timings.output_total += chunk_duration;
                chunk_timings.output_total += chunk_duration;
                return SessionOutputDrainStep::SidebandOnly {
                    chunk_duration,
                    root_chrome_dirty,
                };
            }
            let stage_started_at = Instant::now();
            let (data, zmodem_root_chrome_dirty) =
                self.process_zmodem_output(&session_id, &data, cx);
            root_chrome_dirty |= zmodem_root_chrome_dirty;
            let stage_duration = stage_started_at.elapsed();
            drain_timings.zmodem += stage_duration;
            chunk_timings.zmodem += stage_duration;
            if data.is_empty() {
                self.flush_pending_session_frame_outputs(pending_frame_outputs, drain_timings);
                self.sync_session_event_bridge_session_policy(&session_id);
                let chunk_duration = chunk_started_at.elapsed();
                drain_timings.output_total += chunk_duration;
                chunk_timings.output_total += chunk_duration;
                self.maybe_log_slow_session_output_chunk(
                    &session_id,
                    chunk_input_bytes,
                    chunk_duration,
                    &chunk_timings,
                );
                return SessionOutputDrainStep::SidebandOnly {
                    chunk_duration,
                    root_chrome_dirty,
                };
            }
            // Consume side-band markers after active transfer payloads are removed.
            let stage_started_at = Instant::now();
            let (data, trzsz_root_chrome_dirty) = self.process_trzsz_output(&session_id, &data, cx);
            root_chrome_dirty |= trzsz_root_chrome_dirty;
            let stage_duration = stage_started_at.elapsed();
            drain_timings.trzsz += stage_duration;
            chunk_timings.trzsz += stage_duration;
            if data.is_empty() {
                self.flush_pending_session_frame_outputs(pending_frame_outputs, drain_timings);
                self.sync_session_event_bridge_session_policy(&session_id);
                let chunk_duration = chunk_started_at.elapsed();
                drain_timings.output_total += chunk_duration;
                chunk_timings.output_total += chunk_duration;
                self.maybe_log_slow_session_output_chunk(
                    &session_id,
                    chunk_input_bytes,
                    chunk_duration,
                    &chunk_timings,
                );
                return SessionOutputDrainStep::SidebandOnly {
                    chunk_duration,
                    root_chrome_dirty,
                };
            }
            data
        };
        if !include_transfer_payloads {
            recording_writer.write_raw_output(&session_id, &data);
        }
        self.handle_session_output_after_sideband(
            &session_id,
            data,
            pending_frame_outputs,
            drain_timings,
            &mut chunk_timings,
            cx,
        );
        // Routing only changes when sideband detectors activate/deactivate.
        if !sideband_bypass {
            self.flush_pending_session_frame_outputs(pending_frame_outputs, drain_timings);
            self.sync_session_event_bridge_session_policy(&session_id);
        }
        let chunk_duration = chunk_started_at.elapsed();
        drain_timings.output_total += chunk_duration;
        chunk_timings.output_total += chunk_duration;
        self.maybe_log_slow_session_output_chunk(
            &session_id,
            chunk_input_bytes,
            chunk_duration,
            &chunk_timings,
        );
        SessionOutputDrainStep::Accepted {
            chunk_duration,
            root_chrome_dirty,
        }
    }

    fn handle_session_output_after_sideband(
        &mut self,
        session_id: &str,
        data: Vec<u8>,
        pending_frame_outputs: &mut Vec<(String, Vec<u8>)>,
        drain_timings: &mut SessionEventDrainTimings,
        chunk_timings: &mut SessionEventDrainTimings,
        cx: &mut Context<Self>,
    ) {
        if self.session_has_active_ai_capture(session_id) {
            self.flush_pending_session_frame_outputs(pending_frame_outputs, drain_timings);
            let stage_started_at = Instant::now();
            let text = self.decode_session_output_for_recording(session_id, &data);
            let stage_duration = stage_started_at.elapsed();
            drain_timings.decode += stage_duration;
            chunk_timings.decode += stage_duration;
            let stage_started_at = Instant::now();
            let result = self.process_terminal_execution_output(session_id, &text, cx);
            let stage_duration = stage_started_at.elapsed();
            drain_timings.ai_capture += stage_duration;
            chunk_timings.ai_capture += stage_duration;
            if !result.recording_text.is_empty() {
                self.terminal.submit_execution_recording(
                    session_id,
                    ExecutionRecordingEvent::Output(result.recording_text),
                );
            }
            if !result.visible_text.is_empty() {
                let stage_started_at = Instant::now();
                self.submit_terminal_decoded_output(session_id, result.visible_text);
                let stage_duration = stage_started_at.elapsed();
                drain_timings.terminal_append += stage_duration;
                chunk_timings.terminal_append += stage_duration;
            }
            let stage_started_at = Instant::now();
            self.sync_session_event_bridge_session_policy(session_id);
            for captured in result.completed {
                let Some(id) = self
                    .mcp
                    .capabilities
                    .terminal_executions
                    .execution_id_for_capture(session_id, &captured.marker_id)
                else {
                    continue;
                };
                self.finish_terminal_execution(
                    session_id,
                    &id,
                    Ok(nyaterm_mcp_protocol::TerminalExecuteResult {
                        job_id: None,
                        output: nyaterm_terminal::recording_sanitizer::RecordingSanitizer::default(
                        )
                        .feed(&captured.output),
                        exit_code: captured.exit_code,
                        duration_ms: captured.duration_ms,
                        timed_out: false,
                        source_truncated: captured.source_truncated,
                    }),
                    crate::features::terminal::ai_execution::TerminalExecutionStatus::Completed,
                    cx,
                );
            }
            let stage_duration = stage_started_at.elapsed();
            drain_timings.ai_capture += stage_duration;
            chunk_timings.ai_capture += stage_duration;
        } else {
            self.maybe_detect_ai_terminal_error(session_id, &data, cx);
            pending_frame_outputs.push((session_id.to_string(), data));
        }
    }

    fn maybe_detect_ai_terminal_error(
        &mut self,
        session_id: &str,
        data: &[u8],
        cx: &mut Context<Self>,
    ) {
        if !self.ai.settings_config().terminal_error_detection_enabled || data.is_empty() {
            return;
        }
        let watched = self.session.active_id() == Some(session_id)
            || self.ai.chat_targets_session(session_id);
        if !watched {
            return;
        }

        let output = String::from_utf8_lossy(data);
        if !terminal_output_has_error_keyword(&output) {
            return;
        }

        if self.ai.note_detected_error(
            session_id.to_string(),
            terminal_error_notice_output(&output),
            Instant::now(),
        ) {
            self.defer_ai_panel_snapshot_flush(cx);
        }
    }

    pub(super) fn maybe_log_slow_session_output_chunk(
        &mut self,
        session_id: &str,
        chunk_input_bytes: usize,
        chunk_duration: Duration,
        timings: &SessionEventDrainTimings,
    ) {
        if chunk_duration < SESSION_EVENT_DRAIN_SLOW_CHUNK {
            return;
        }
        if !self.should_log_slow_diagnostic("session_event_output_chunk", Instant::now()) {
            return;
        }
        tracing::warn!(
            diagnostic = "session_event_drain",
            session_id = %session_id,
            chunk_input_bytes,
            chunk_duration_ms = chunk_duration.as_millis(),
            zmodem_us = timings.zmodem.as_micros(),
            trzsz_us = timings.trzsz.as_micros(),
            decode_us = timings.decode.as_micros(),
            recording_us = timings.recording.as_micros(),
            terminal_append_us = timings.terminal_append.as_micros(),
            credential_autofill_us = timings.credential_autofill.as_micros(),
            ai_capture_us = timings.ai_capture.as_micros(),
            "slow session output chunk"
        );
    }

    pub(super) fn session_has_active_ai_capture(&self, session_id: &str) -> bool {
        self.mcp
            .capabilities
            .terminal_executions
            .intercepting(session_id)
    }

    pub(super) fn flush_pending_session_frame_outputs(
        &self,
        pending_frame_outputs: &mut Vec<(String, Vec<u8>)>,
        timings: &mut SessionEventDrainTimings,
    ) {
        pending_frame_outputs.retain(|(session_id, _)| {
            self.session.has_session(session_id) && !self.terminal.session_id_is_retired(session_id)
        });
        if pending_frame_outputs.is_empty() {
            return;
        }
        let stage_started_at = Instant::now();
        self.submit_terminal_frame_outputs(std::mem::take(pending_frame_outputs));
        let stage_duration = stage_started_at.elapsed();
        timings.terminal_append += stage_duration;
        timings.output_total += stage_duration;
    }

    pub(super) fn terminal_frame_backlog_active(&self) -> bool {
        terminal_frame_backlog_active_from_counts(
            self.terminal.frame_queue_metrics().pending_event_count,
            self.terminal.frame_queue_metrics().event_count,
            self.terminal.frame_queue_metrics().command_count,
        )
    }

    pub(in crate::features) fn session_sideband_detectors_idle(&self, session_id: &str) -> bool {
        !self.xymodem_transfer_active(session_id)
            && self.zmodem_output_can_bypass_detector(session_id, &[])
            && self.trzsz_output_can_bypass_detector(session_id, &[])
    }

    pub(super) fn session_output_can_bypass_sideband_detectors(
        &self,
        session_id: &str,
        data: &[u8],
    ) -> bool {
        !self.xymodem_transfer_active(session_id)
            && self.zmodem_output_can_bypass_detector(session_id, data)
            && self.trzsz_output_can_bypass_detector(session_id, data)
    }
}

#[cfg(test)]
mod terminal_error_detection_tests {
    use super::{ascii_word_present, terminal_output_has_error_keyword};
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn detects_common_terminal_error_phrases() {
        assert!(terminal_output_has_error_keyword("Permission denied"));
        assert!(terminal_output_has_error_keyword("command failed"));
        assert!(terminal_output_has_error_keyword("connection refused"));
    }

    #[test]
    fn does_not_match_error_as_part_of_an_identifier() {
        assert!(!ascii_word_present("error_code failed_task", "error"));
        assert!(!ascii_word_present("error_code failed_task", "failed"));
        assert!(terminal_output_has_error_keyword("request failed"));
    }

    #[test]
    fn disabled_detection_does_not_create_an_error_banner() {
        let root = TestTempDir::new("nyaterm-terminal-error-detection-disabled");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "session");

        cx.update_entity(&app, |app, cx| {
            app.ai
                .settings_config_mut()
                .terminal_error_detection_enabled = false;
            app.maybe_detect_ai_terminal_error("session", b"permission denied", cx);
            assert!(app.ai.panel_detected_error().is_none());
        });
    }
}

#[cfg(test)]
mod close_tests {
    use crate::features::shell::event_pump::helpers::SessionEventDrainTimings;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_transport::SessionEvent;

    #[test]
    fn queued_output_after_close_does_not_recreate_parser_or_view() {
        for bridge_queue in [false, true] {
            let root = TestTempDir::new("nyaterm-close-queued-output");
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "closing");
            cx.update_entity(&app, |app, cx| {
                let metadata = app.session.metadata("closing").unwrap().clone();
                app.session.register_session_metadata("live", metadata);
                let events = [
                    SessionEvent::Output {
                        session_id: "live".into(),
                        data: b"before\r\n".to_vec(),
                    },
                    SessionEvent::Output {
                        session_id: "closing".into(),
                        data: b"late output\r\n".to_vec(),
                    },
                    SessionEvent::OutputDropped {
                        session_id: "closing".into(),
                        bytes: 42,
                    },
                    SessionEvent::Output {
                        session_id: "live".into(),
                        data: b"after\r\n".to_vec(),
                    },
                ];
                if bridge_queue {
                    for event in events {
                        app.session.push_event_bridge_ui_event_for_test(event);
                    }
                } else {
                    app.session.extend_pending_events(events);
                }
                app.session.mark_session_disconnected("closing");
                app.close_session("closing".into(), cx);
                (app.terminal.recording_output_fence())().unwrap();
                assert!(
                    futures::executor::block_on(
                        app.terminal.request_frame_text_for_test("closing")
                    )
                    .unwrap()
                    .is_none()
                );

                for _ in 0..16 {
                    app.drain_session_events(cx);
                }
                assert!(app.session.pending_events_are_empty());
                assert_eq!(app.session.event_bridge_queued_event_count(), 0);
                (app.terminal.recording_output_fence())().unwrap();
                app.drain_terminal_frame_events(cx);
                assert!(
                    futures::executor::block_on(
                        app.terminal.request_frame_text_for_test("closing")
                    )
                    .unwrap()
                    .is_none(),
                    "queued output recreated a closed parser"
                );
                assert!(app.terminal.session_output("closing").is_none());
                let text =
                    futures::executor::block_on(app.terminal.request_frame_text_for_test("live"))
                        .unwrap()
                        .unwrap();
                assert_eq!(text.trim_end(), "before\nafter");
            });
        }
    }

    #[test]
    fn output_batch_filters_sessions_closed_since_acceptance() {
        let root = TestTempDir::new("nyaterm-close-output-batch");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "closing");
        cx.update_entity(&app, |app, cx| {
            let metadata = app.session.metadata("closing").unwrap().clone();
            app.session.register_session_metadata("live", metadata);
            let mut outputs = vec![
                ("closing".into(), b"late output".to_vec()),
                ("live".into(), b"live output".to_vec()),
            ];
            app.session.mark_session_disconnected("closing");
            app.close_session("closing".into(), cx);
            app.flush_pending_session_frame_outputs(
                &mut outputs,
                &mut SessionEventDrainTimings::default(),
            );
            assert!(outputs.is_empty());
            (app.terminal.recording_output_fence())().unwrap();
            assert!(
                futures::executor::block_on(app.terminal.request_frame_text_for_test("closing"))
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                futures::executor::block_on(app.terminal.request_frame_text_for_test("live"))
                    .unwrap()
                    .unwrap()
                    .trim_end(),
                "live output"
            );
        });
    }
}

#[cfg(test)]
mod recording_tests {
    use crate::features::shell::event_pump::helpers::SessionEventDrainTimings;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_recording::recording::{
        ExistingFileBehavior, RecordingContext, RecordingMode, RecordingProfile,
        RecordingRotationPolicy,
    };

    #[test]
    fn raw_ui_output_is_captured_before_decode_and_transfer_filter_obeys_profile() {
        for include_binary in [false, true] {
            let root = TestTempDir::new("nyaterm-raw-ui-filter");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "raw");
            cx.update_entity(&app, |app, cx| {
                let path = root.join("output.log");
                app.recording
                    .writer()
                    .start(
                        "raw".into(),
                        RecordingContext {
                            session_id: "raw".into(),
                            session_name: "synthetic".into(),
                            connection_id: None,
                            connection_name: None,
                            group_path: None,
                            protocol: "terminal".into(),
                            host: None,
                            port: None,
                            username: None,
                            cols: 80,
                            rows: 24,
                            term_type: Some("xterm-256color".into()),
                            encoding: "UTF-8".into(),
                            started_at: time::OffsetDateTime::now_utc(),
                        },
                        RecordingProfile {
                            mode: RecordingMode::Raw,
                            base_path: root.path().into(),
                            path_template: "unused.log".into(),
                            include_timestamps: false,
                            include_io_labels: false,
                            include_session_metadata: false,
                            rotation: RecordingRotationPolicy::Session,
                            existing_file_behavior: ExistingFileBehavior::Unique,
                            include_binary_transfer_payloads: include_binary,
                            include_input: false,
                        },
                        Some(path.clone()),
                        4096,
                    )
                    .unwrap();
                let mut outputs = Vec::new();
                let mut timings = SessionEventDrainTimings::default();
                for data in [b"\xb2\xe2\xff\x1b[31m".to_vec(), b":".to_vec()] {
                    app.handle_session_output_event(
                        "raw".into(),
                        data,
                        &mut outputs,
                        &mut timings,
                        cx,
                    );
                }
                app.flush_pending_session_frame_outputs(&mut outputs, &mut timings);
                app.terminal.recording_output_fence()().unwrap();
                app.recording.writer().stop_complete("raw".into()).unwrap();
                let expected = if include_binary {
                    b"\xb2\xe2\xff\x1b[31m:".as_slice()
                } else {
                    b"\xb2\xe2\xff\x1b[31m".as_slice()
                };
                assert_eq!(std::fs::read(path).unwrap(), expected);
            });
        }
    }
}

#[cfg(test)]
mod notice_tests {
    use crate::features::session::notices::SessionNoticeKind;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_transport::{SessionEvent, session_notice::SessionNotice};

    #[test]
    fn session_diagnostics_leave_terminal_content_unchanged_including_background_sessions() {
        let root = TestTempDir::new("nyaterm-notice-isolation");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "active");
        cx.update_entity(&app, |app, cx| {
            let metadata = app.session.metadata("active").unwrap().clone();
            app.session
                .register_session_metadata("background", metadata);
            for id in ["active", "background"] {
                app.submit_terminal_frame_output(id, b"remote text\r\n".to_vec());
            }
            app.flush_terminal_frames_for_test(cx);
            let output = app.terminal.session_output("active").unwrap().to_owned();
            let background = app
                .terminal
                .session_output("background")
                .unwrap()
                .to_owned();
            app.session.extend_pending_events([
                SessionEvent::Error {
                    session_id: "active".into(),
                    message: "fixture-error".into(),
                },
                SessionEvent::Notice {
                    session_id: "active".into(),
                    notice: SessionNotice::X11ForwardingDenied,
                },
                SessionEvent::OutputDropped {
                    session_id: "background".into(),
                    bytes: 17,
                },
                SessionEvent::Notice {
                    session_id: "background".into(),
                    notice: SessionNotice::TmuxCommandFailed {
                        message: "fixture-tmux".into(),
                    },
                },
            ]);
            // Each drain has a wall-time budget and can yield even with only
            // four notices when a CI worker is descheduled between events.
            while !app.session.pending_events_are_empty() {
                let pending = app.session.pending_event_count();
                app.drain_session_events(cx);
                assert!(app.session.pending_event_count() < pending);
            }
            app.flush_terminal_frames_for_test(cx);
            assert_eq!(app.terminal.session_output("active").unwrap(), output);
            assert_eq!(
                app.terminal.session_output("background").unwrap(),
                background
            );
            assert_eq!(
                app.session.notices.get("active").unwrap().visible().count(),
                2
            );
            assert_eq!(
                app.session
                    .notices
                    .get("background")
                    .unwrap()
                    .visible()
                    .count(),
                2
            );
            assert!(
                app.write_session_protocol_response("active", b"\x1b[0n")
                    .is_err()
            );
            assert_eq!(app.terminal.session_output("active").unwrap(), output);
            assert!(
                app.session
                    .notices
                    .get("active")
                    .unwrap()
                    .contains("write-failed")
            );
            app.terminal
                .rekey_session_view("background", "new-background", "UTF-8");
            assert!(
                !app.publish_session_notice("background", SessionNoticeKind::Error("late".into()))
            );
        });
    }

    #[test]
    fn duplicate_disconnects_append_one_banner_and_preserve_reason_as_notice() {
        let root = TestTempDir::new("nyaterm-notice-disconnect");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "session");
        cx.update_entity(&app, |app, cx| {
            for _ in 0..2 {
                app.session.extend_pending_events([SessionEvent::Exited {
                    session_id: "session".into(),
                    reason: "fixture-reason".into(),
                }]);
                app.drain_session_events(cx);
            }
            let output = app.terminal.session_output("session").unwrap();
            assert_eq!(output.matches("[Session disconnected]").count(), 1);
            assert_eq!(output.matches("[Press Enter to reconnect]").count(), 1);
            assert!(!output.contains("fixture-reason"));
            assert_eq!(
                app.session
                    .notices
                    .get("session")
                    .unwrap()
                    .visible()
                    .count(),
                1
            );
        });
    }
}
