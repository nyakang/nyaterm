use crate::features::NyaTermApp;
use crate::features::formatting::short_id;
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobResult, TransferJobState,
    TransferJobStatus,
};
use gpui::{Context, PathPromptOptions, SharedString};
use nyaterm_files::sftp::SftpService;
use nyaterm_files::sftp_transfer_types::{
    SftpDuplicateDecision, SftpDuplicatePolicy, SftpDuplicateRequest, SftpDuplicateResolver,
    SftpTransferDirection, SftpTransferProgress,
};
use nyaterm_transport::zmodem::runtime::{
    ZmodemRuntime as ZmodemWorker, ZmodemRuntimeEvent as ZmodemWorkerEvent,
};
use nyaterm_transport::{
    SshSessionConfig, ZmodemAction, ZmodemDetectResult, ZmodemDetector, ZmodemDirection,
    ZmodemEvent, ZmodemTransfer,
};
use std::{collections::HashSet, path::PathBuf, time::Instant};

pub(super) struct ZmodemSessionState {
    pub(super) terminal_progress: Option<super::zmodem_progress::ZmodemTerminalProgressState>,
    detector: ZmodemDetector,
    worker: Option<ZmodemWorker>,
    pending_upload: Option<Vec<PathBuf>>,
    /// Download waiting for user to pick a save directory.
    pending_download: bool,
    cancel_requested: bool,
    download_directory: Option<PathBuf>,
    last_download_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::features) struct ZmodemProgressPresentation {
    pub(in crate::features) job_id: String,
    pub(in crate::features) session_id: String,
    pub(in crate::features) direction: ZmodemDirection,
    pub(in crate::features) file_name: String,
    pub(in crate::features) bytes_transferred: u64,
    pub(in crate::features) total_bytes: Option<u64>,
    pub(in crate::features) speed_bytes_per_sec: f64,
    pub(in crate::features) cancelling: bool,
}

impl Default for ZmodemSessionState {
    fn default() -> Self {
        Self {
            terminal_progress: None,
            detector: ZmodemDetector::new(),
            worker: None,
            pending_upload: None,
            pending_download: false,
            cancel_requested: false,
            download_directory: None,
            last_download_path: None,
        }
    }
}

impl ZmodemSessionState {
    pub(crate) fn runtime_consumer(&self) -> Option<nyaterm_transport::SessionEventConsumerId> {
        self.worker.as_ref().map(ZmodemWorker::consumer_id)
    }
    pub(crate) fn rebind_wake(&self, wake: nyaterm_transport::zmodem::runtime::RuntimeWake) {
        if let Some(worker) = &self.worker {
            worker.set_wake(wake);
        }
    }

    fn flush_idle_output(&mut self, now: Instant) -> Vec<u8> {
        if self.worker.is_some() {
            return Vec::new();
        }
        self.detector.flush_pending_if_idle(now)
    }

    pub(super) fn is_active(&self) -> bool {
        self.worker.is_some() || self.pending_upload.is_some() || self.pending_download
    }
    pub(super) fn stop_worker(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }

    fn finish_transfer(&mut self) {
        self.worker = None;
        self.detector = ZmodemDetector::new();
        self.pending_download = false;
        self.pending_upload = None;
        self.cancel_requested = false;
        self.clear_download_target();
    }

    fn clear_download_target(&mut self) {
        self.download_directory = None;
        self.last_download_path = None;
    }

    fn note_download_progress(&mut self, file_name: &str) -> Option<PathBuf> {
        // Transport supplies the sanitized name used to create the local file.
        let path = self.download_directory.as_ref()?.join(file_name);
        self.last_download_path = Some(path.clone());
        Some(path)
    }

    fn finish_completed_transfer(
        &mut self,
        direction: ZmodemDirection,
        file_count: u32,
    ) -> Option<PathBuf> {
        let target = if direction == ZmodemDirection::Download && file_count > 0 {
            self.last_download_path.take()
        } else {
            None
        };
        self.finish_transfer();
        target
    }
}

impl Drop for ZmodemSessionState {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

impl NyaTermApp {
    pub(in crate::features) fn zmodem_progress_presentation(
        &self,
        session_id: &str,
    ) -> Option<ZmodemProgressPresentation> {
        self.transfer.transfer_jobs().iter().rev().find_map(|job| {
            if job.session_id.as_deref() != Some(session_id)
                || !matches!(
                    job.status,
                    TransferJobStatus::Running | TransferJobStatus::Cancelling
                )
            {
                return None;
            }
            let (direction, file_name) = match &job.kind {
                TransferJobKind::ZmodemUpload { file_name, .. } => {
                    (ZmodemDirection::Upload, file_name)
                }
                TransferJobKind::ZmodemDownload { file_name, .. } => {
                    (ZmodemDirection::Download, file_name)
                }
                _ => return None,
            };
            let progress = job.progress.as_ref()?;
            Some(ZmodemProgressPresentation {
                job_id: job.id.clone(),
                session_id: session_id.to_string(),
                direction,
                file_name: file_name.clone(),
                bytes_transferred: progress.bytes_transferred,
                total_bytes: progress.total_bytes,
                speed_bytes_per_sec: job.speed.bytes_per_second(),
                cancelling: job.status == TransferJobStatus::Cancelling,
            })
        })
    }

    pub(in crate::features) fn modem_transfer_disabled_message(&self, session_id: &str) -> String {
        if self.tmux.is_control_session(session_id)
            || self.tmux.pane_for_session(session_id).is_some()
        {
            nyaterm_i18n::t!("tmux.modemDisabled").to_string()
        } else {
            nyaterm_i18n::t!("dialog.serialSoftwareFlowControlModemDisabled").to_string()
        }
    }

    pub(in crate::features) fn rebind_zmodem_recording(&mut self) {
        let recording = self.recording.writer();
        for (_, state) in self.session.zmodem_states_mut() {
            if let Some(worker) = &state.worker {
                let recording = recording.clone();
                worker.set_input_observer(std::sync::Arc::new(move |session, data| {
                    if recording
                        .capture_policy(session)
                        .include_binary_transfer_payloads
                    {
                        recording.write_raw_output(session, data);
                    }
                }));
            }
        }
    }

    fn zmodem_state_mut(&mut self, session_id: &str) -> &mut ZmodemSessionState {
        self.session.zmodem_state_mut_or_default(session_id)
    }

    pub(in crate::features) fn clear_zmodem_session(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.finish_zmodem_progress(
            session_id,
            &nyaterm_i18n::t!("sessionNotice.disconnected"),
            false,
        );
        if self.session.remove_zmodem_session_runtime(session_id) {
            self.session
                .finish_zmodem_runtime(session_id, Default::default());
            self.sync_session_event_bridge_session_policy(session_id);
        }
        self.finish_zmodem_transfer_jobs(
            session_id,
            false,
            Some(&nyaterm_i18n::t!("sessionNotice.disconnected")),
            cx,
        );
    }

    pub(in crate::features) fn cancel_zmodem_job(
        &mut self,
        session_id: &str,
        job_id: &str,
        cx: &mut Context<Self>,
    ) {
        let active = self.transfer.transfer_jobs().iter().any(|job| {
            job.id == job_id
                && job.status == TransferJobStatus::Running
                && matches!(&job.kind,
                    TransferJobKind::ZmodemUpload { session_id: sid, .. }
                    | TransferJobKind::ZmodemDownload { session_id: sid, .. } if sid == session_id)
        });
        if active {
            self.cancel_zmodem_transfer(session_id, cx);
        }
    }

    pub(in crate::features) fn note_zmodem_output_discontinuity(
        &mut self,
        session_id: &str,
        dropped_bytes: usize,
        _cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.session.zmodem_state_mut(session_id) else {
            return false;
        };
        let reason = format!("terminal output dropped {dropped_bytes} byte(s)");
        if let Some(worker) = state.worker.as_ref() {
            worker.cancel(reason);
        }
        state.detector = ZmodemDetector::new();
        state.pending_download = false;
        state.clear_download_target();
        false
    }

    /// Queue local files for ZMODEM upload (remote `rz`) after optional SFTP conflict probe.
    pub(in crate::features) fn start_zmodem_upload(
        &mut self,
        session_id: String,
        files: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if !self.session.manager().supports_modem_transfer(&session_id) {
            self.shell
                .set_status(self.modem_transfer_disabled_message(&session_id));
            cx.notify();
            return;
        }
        if files.is_empty() {
            return;
        }
        if self.session.is_disconnected(&session_id) {
            self.shell
                .set_status("session disconnected — reconnect before ZMODEM upload".to_string());
            cx.notify();
            return;
        }
        let state = self.zmodem_state_mut(&session_id);
        if state.worker.is_some() {
            self.shell
                .set_status("ZMODEM transfer already active".to_string());
            cx.notify();
            return;
        }

        // Prefer SSH config bound to this session, fall back to active.
        let ssh_config = self
            .session
            .metadata(&session_id)
            .and_then(|meta| meta.ssh_config.clone())
            .or_else(|| self.session.active_ssh_config_owned());

        let Some(config) = ssh_config else {
            // Non-SSH sessions cannot probe; start rz immediately.
            self.begin_zmodem_upload_after_probe(session_id, files, false, cx);
            return;
        };

        let remote_dir = self
            .session
            .cwd(&session_id)
            .map(ToOwned::to_owned)
            .filter(|cwd| !cwd.trim().is_empty())
            .unwrap_or_else(|| "/".to_string());
        let remote_dir = remote_dir.trim_end_matches('/').to_string();
        let remote_dir = if remote_dir.is_empty() {
            "/".to_string()
        } else {
            remote_dir
        };

        let policy = self.transfer.duplicate_policy();
        let resolver = self.session.prompts.duplicate_broker();
        let id = self.transfer.next_transfer_job_id("zmodem-probe");
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: id.clone(),
            session_id: Some(session_id.clone()),
            kind: TransferJobKind::ZmodemConflictProbe {
                session_id: session_id.clone(),
                remote_dir: remote_dir.clone(),
            },
            status: TransferJobStatus::Running,
            detail: format!(
                "Probing remote conflicts in {remote_dir} ({} file(s))",
                files.len()
            ),
            created_at_ms: TransferJobState::now_ms(),
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: None,
            control: None,
            speed: Default::default(),
        });
        self.shell.set_status(format!(
            "ZMODEM preparing upload ({} file(s)) — probing remote conflicts",
            files.len()
        ));
        let transfer_tx = self.transfer.transfer_event_sender();
        let probe_session_id = session_id.clone();
        self.submit_transfer_blocking_job(
            "zmodem-conflict-probe",
            id.clone(),
            transfer_tx.clone(),
            move || {
                let result = probe_zmodem_remote_conflicts(
                    config,
                    remote_dir,
                    files,
                    policy,
                    resolver.as_ref(),
                )
                .map(
                    |(resolved, probe_skipped, overwrite)| TransferJobOutput::ZmodemProbeReady {
                        session_id: probe_session_id,
                        files: resolved,
                        probe_skipped,
                        overwrite,
                    },
                )
                .map_err(|error| error.to_string());
                let _ = transfer_tx.unbounded_send(TransferJobResult {
                    id,
                    event: TransferJobEvent::Finished(result),
                });
            },
        );
        cx.notify();
    }

    /// Start remote `rz` after conflict resolution (or when probing is unavailable).
    pub(in crate::features) fn begin_zmodem_upload_after_probe(
        &mut self,
        session_id: String,
        files: Vec<PathBuf>,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.session.manager().supports_modem_transfer(&session_id) {
            self.shell
                .set_status(self.modem_transfer_disabled_message(&session_id));
            cx.notify();
            return;
        }
        if files.is_empty() {
            self.shell.set_status(
                "ZMODEM upload cancelled — no files remaining after conflict resolution"
                    .to_string(),
            );
            cx.notify();
            return;
        }
        if self.session.is_disconnected(&session_id) {
            self.shell
                .set_status("session disconnected — reconnect before ZMODEM upload".to_string());
            cx.notify();
            return;
        }
        let state = self.zmodem_state_mut(&session_id);
        if state.worker.is_some() {
            self.shell
                .set_status("ZMODEM transfer already active".to_string());
            cx.notify();
            return;
        }
        state.pending_upload = Some(files.clone());
        state.pending_download = false;
        // Remote side runs `rz` and emits ZMODEM upload (local send) headers.
        let cmd = nyaterm_transport::zmodem::receive_command(overwrite);
        match self.write_session_input_recorded(&session_id, &cmd) {
            Ok(()) => {
                self.shell.set_status(format!(
                    "ZMODEM upload prepared ({} file(s)) — waiting for remote rz",
                    files.len()
                ));
            }
            Err(error) => {
                self.zmodem_state_mut(&session_id).pending_upload = None;
                self.shell
                    .set_status(format!("ZMODEM upload failed to start: {error}"));
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn cancel_zmodem_transfer(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let has_worker = {
            let Some(state) = self.session.zmodem_state_mut(session_id) else {
                self.cancel_zmodem_transfer_jobs(session_id, cx);
                cx.notify();
                return;
            };
            if state.cancel_requested {
                return;
            }
            state.pending_upload = None;
            state.pending_download = false;
            state.clear_download_target();
            if let Some(worker) = state.worker.as_ref() {
                state.cancel_requested = true;
                worker.cancel("cancelled");
                true
            } else {
                state.finish_transfer();
                false
            }
        };
        if has_worker {
            self.transfer.visit_transfer_jobs_mut(|job| {
                let matches_session = matches!(
                    &job.kind,
                    TransferJobKind::ZmodemUpload { session_id: sid, .. }
                        | TransferJobKind::ZmodemDownload { session_id: sid, .. }
                        if sid == session_id
                );
                if matches_session && job.status == TransferJobStatus::Running {
                    job.status = TransferJobStatus::Cancelling;
                    job.detail = nyaterm_i18n::t!("fileTransfer.cancelling").to_string();
                }
            });
            self.defer_transfer_panel_snapshot_flush(cx);
            self.present_zmodem_progress(session_id, true);
            self.shell
                .set_status(nyaterm_i18n::t!("zmodem.cancelling").to_string());
            cx.notify();
            return;
        }
        self.cancel_zmodem_transfer_jobs(session_id, cx);
        self.finish_zmodem_progress(
            session_id,
            &nyaterm_i18n::t!("fileTransfer.cancelled"),
            false,
        );
        self.shell
            .set_status(nyaterm_i18n::t!("zmodem.cancelled").to_string());
        cx.notify();
    }

    pub(in crate::features) fn accept_zmodem_download(
        &mut self,
        session_id: String,
        save_dir: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.session.zmodem_state_mut(&session_id) {
            state.pending_download = false;
            if let Some(worker) = state.worker.as_ref() {
                state.download_directory = Some(save_dir.clone());
                state.last_download_path = None;
                worker.accept_download(save_dir);
            }
        }
        cx.notify();
    }

    fn accept_zmodem_upload(
        &mut self,
        session_id: String,
        files: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(worker) = self
            .session
            .zmodem_state(&session_id)
            .and_then(|state| state.worker.as_ref())
        {
            worker.accept_upload(files);
        }
        cx.notify();
    }

    pub(in crate::features) fn drain_zmodem_worker_events(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.session.has_zmodem_runtime_sessions() {
            return false;
        }
        let mut events = Vec::new();
        for (session_id, state) in self.session.zmodem_states_mut() {
            let Some(worker) = state.worker.as_ref() else {
                continue;
            };
            while let Some(event) = worker.try_recv_event() {
                events.push((session_id.clone(), event));
                if events.len() >= ZMODEM_WORKER_EVENT_DRAIN_BATCH {
                    break;
                }
            }
            if events.len() >= ZMODEM_WORKER_EVENT_DRAIN_BATCH {
                break;
            }
        }
        if events.is_empty() {
            return false;
        }

        let mut root_chrome_dirty = false;
        for (session_id, event) in events {
            root_chrome_dirty |= self.apply_zmodem_worker_event(&session_id, event, cx);
        }
        root_chrome_dirty
    }

    fn apply_zmodem_worker_event(
        &mut self,
        session_id: &str,
        event: ZmodemWorkerEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        // Completion handlers reset feature state. Keep the worker lease alive
        // until the bridge owns input again, so its Drop cannot unassign a live
        // consumer between publishing the final line and handing back output.
        let finished_worker = if event.done {
            self.session
                .zmodem_state_mut(session_id)
                .and_then(|state| state.worker.take())
        } else {
            None
        };
        let dirty = self.apply_zmodem_actions(session_id, event.actions, cx);
        // Commit the final local line before the bridge can resume remote output.
        if event.done {
            self.session
                .finish_zmodem_runtime(session_id, event.pending_events);
        } else {
            self.session.extend_pending_events(event.pending_events);
        }
        if event.done {
            if let Some(state) = self.session.zmodem_state_mut(session_id) {
                state.finish_transfer();
            }
            self.sync_session_event_bridge_session_policy(session_id);
        }
        drop(finished_worker);
        dirty
    }

    /// Process raw session output for ZMODEM interception. Returns bytes that
    /// should still be painted in the terminal (empty while a transfer is active).
    pub(in crate::features) fn process_zmodem_output(
        &mut self,
        session_id: &str,
        data: &[u8],
        cx: &mut Context<Self>,
    ) -> (Vec<u8>, bool) {
        if !self.session.manager().supports_modem_transfer(session_id) {
            return (data.to_vec(), false);
        }
        if data.is_empty() {
            return (Vec::new(), false);
        }
        if self.zmodem_output_can_bypass_detector(session_id, data) {
            self.zmodem_state_mut(session_id)
                .detector
                .note_passthrough(data);
            return (data.to_vec(), false);
        }

        // A live worker owns this session's transport consumer. Startup handoff
        // extracts every already-dequeued event before it is activated.
        if self
            .session
            .zmodem_state(session_id)
            .is_some_and(|state| state.worker.is_some())
        {
            return (Vec::new(), false);
        }

        // Detection path.
        let feed_result = {
            let state = self.zmodem_state_mut(session_id);
            state.detector.feed(data)
        };
        match feed_result {
            ZmodemDetectResult::NoMatch { passthrough } => (passthrough, false),
            ZmodemDetectResult::Detected {
                direction,
                passthrough,
                initial_bytes,
            } => {
                let prepared_upload = if direction == ZmodemDirection::Upload {
                    self.zmodem_state_mut(session_id).pending_upload.take()
                } else {
                    None
                };
                let prompt_for_upload =
                    direction == ZmodemDirection::Upload && prepared_upload.is_none();
                let options = self.session.manager().zmodem_transfer_options(session_id);
                let transfer = ZmodemTransfer::with_options(direction, &initial_bytes, options);
                let worker = match self.session.start_zmodem_runtime(session_id, transfer) {
                    Ok(worker) => worker,
                    Err(error) => {
                        let actions = ZmodemTransfer::new(direction, &[])
                            .cancel_with_reason(format!("Failed to start ZMODEM worker: {error}"));
                        return (
                            passthrough,
                            self.apply_zmodem_actions(session_id, actions, cx),
                        );
                    }
                };
                let recording = self.recording.writer();
                worker.set_input_observer(std::sync::Arc::new(move |session, data| {
                    if recording
                        .capture_policy(session)
                        .include_binary_transfer_payloads
                    {
                        recording.write_raw_output(session, data);
                    }
                }));
                if let Some(files) = prepared_upload {
                    worker.accept_upload(files);
                }
                let state = self.zmodem_state_mut(session_id);
                state.clear_download_target();
                state.worker = Some(worker);
                state.pending_download = direction == ZmodemDirection::Download;
                // Surface detection event status before opening a path picker.
                self.shell.set_status(match direction {
                    ZmodemDirection::Upload if prompt_for_upload => {
                        "ZMODEM upload detected — choose local files".to_string()
                    }
                    ZmodemDirection::Upload => "ZMODEM upload detected".to_string(),
                    ZmodemDirection::Download => {
                        "ZMODEM download detected — choose save folder".to_string()
                    }
                });
                match direction {
                    ZmodemDirection::Upload if prompt_for_upload => {
                        self.prompt_zmodem_upload_files(session_id.to_string(), cx);
                    }
                    ZmodemDirection::Download => {
                        self.prompt_zmodem_download_directory(session_id.to_string(), cx);
                    }
                    ZmodemDirection::Upload => {}
                }
                (passthrough, true)
            }
        }
    }

    pub(in crate::features) fn drain_zmodem_idle_output(
        &mut self,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> (Vec<(String, Vec<u8>)>, bool) {
        self.drain_zmodem_idle_output_matching(None, now, cx)
    }

    pub(in crate::features) fn drain_zmodem_idle_output_for_session(
        &mut self,
        session: &str,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> (Vec<(String, Vec<u8>)>, bool) {
        self.drain_zmodem_idle_output_matching(Some(session), now, cx)
    }

    fn drain_zmodem_idle_output_matching(
        &mut self,
        only_session: Option<&str>,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> (Vec<(String, Vec<u8>)>, bool) {
        let expired = self
            .session
            .zmodem_states_mut()
            .filter(|(session, _)| only_session.is_none_or(|only| only == session.as_str()))
            .filter_map(|(session_id, state)| {
                let bytes = state.flush_idle_output(now);
                (!bytes.is_empty()).then(|| (session_id.clone(), bytes))
            })
            .collect::<Vec<_>>();
        let mut outputs = Vec::new();
        let mut root_chrome_dirty = false;
        for (session_id, bytes) in expired {
            if !self.session.has_session(&session_id)
                || self.terminal.session_id_is_retired(&session_id)
            {
                continue;
            }
            // Match the ordinary output path: ZMODEM precedes trzsz.
            let (bytes, dirty) = self.process_trzsz_output(&session_id, &bytes, cx);
            root_chrome_dirty |= dirty;
            if !bytes.is_empty() {
                outputs.push((session_id, bytes));
            }
        }
        (outputs, root_chrome_dirty)
    }

    pub(in crate::features) fn zmodem_output_can_bypass_detector(
        &self,
        session_id: &str,
        data: &[u8],
    ) -> bool {
        let state_is_idle = self.session.zmodem_state(session_id).is_none_or(|state| {
            state.worker.is_none()
                && state.pending_upload.is_none()
                && !state.pending_download
                && state.detector.is_idle()
        });
        state_is_idle && !ZmodemDetector::output_may_contain_trigger(data)
    }

    fn apply_zmodem_actions(
        &mut self,
        session_id: &str,
        actions: Vec<ZmodemAction>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut root_chrome_dirty = false;
        for action in actions {
            match action {
                ZmodemAction::SendToRemote(bytes) => {
                    if let Err(error) = self.write_session_protocol_response(session_id, &bytes) {
                        self.shell
                            .set_status(format!("ZMODEM write failed: {error}"));
                        root_chrome_dirty = true;
                    }
                }
                ZmodemAction::EmitEvent(event) => {
                    root_chrome_dirty |= self.handle_zmodem_event(session_id, event, cx);
                }
            }
        }
        root_chrome_dirty
    }

    fn handle_zmodem_event(
        &mut self,
        session_id: &str,
        event: ZmodemEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ZmodemEvent::Detected { direction } => {
                self.shell.set_status(match direction {
                    ZmodemDirection::Upload => "ZMODEM upload in progress".to_string(),
                    ZmodemDirection::Download => "ZMODEM download in progress".to_string(),
                });
            }
            ZmodemEvent::Progress {
                file_name,
                bytes_transferred,
                total_size,
                direction,
            } => {
                let dir = match direction {
                    ZmodemDirection::Upload => "↑",
                    ZmodemDirection::Download => "↓",
                };
                if let Some(pct) = bytes_transferred
                    .saturating_mul(100)
                    .checked_div(total_size)
                    .map(|pct| pct.min(100))
                {
                    self.shell.set_status(format!(
                        "ZMODEM {dir} {file_name}: {pct}% ({bytes_transferred}/{total_size})"
                    ));
                } else {
                    self.shell.set_status(format!(
                        "ZMODEM {dir} {file_name}: {bytes_transferred} bytes"
                    ));
                }
                self.upsert_zmodem_transfer_job(
                    ZmodemTransferJobUpdate {
                        session_id,
                        direction,
                        file_name: &file_name,
                        bytes_transferred,
                        total_size,
                        completed: false,
                        fail_reason: None,
                    },
                    cx,
                );
                self.present_zmodem_progress(session_id, false);
            }
            ZmodemEvent::Complete {
                direction,
                file_count,
            } => {
                let dir = match direction {
                    ZmodemDirection::Upload => "upload",
                    ZmodemDirection::Download => "download",
                };
                self.shell.set_status(format!(
                    "ZMODEM {dir} complete ({file_count} file(s)) [{session_id}]"
                ));
                // Surface completion in the top-right notification stack; the
                // transfer queue row alone is easy to miss when it is collapsed.
                self.notify_background_operation(
                    if direction == ZmodemDirection::Upload {
                        "zmodem-upload-complete"
                    } else {
                        "zmodem-download-complete"
                    },
                    nyaterm_ui::notification::NyaNotificationKind::Success,
                    nyaterm_i18n::t!("zmodem.complete").to_string(),
                    cx,
                );
                self.finish_zmodem_transfer_jobs(session_id, true, None, cx);
                self.finish_zmodem_progress(
                    session_id,
                    &nyaterm_i18n::t!("fileTransfer.completed"),
                    true,
                );
                if let Some(target) = self
                    .session
                    .zmodem_state_mut(session_id)
                    .and_then(|state| state.finish_completed_transfer(direction, file_count))
                {
                    self.reveal_transfer_local_path(target, false, cx);
                }
            }
            ZmodemEvent::Failed { reason } => {
                let cancelled = self
                    .session
                    .zmodem_state(session_id)
                    .is_some_and(|state| state.cancel_requested);
                if cancelled {
                    self.shell
                        .set_status(nyaterm_i18n::t!("zmodem.cancelled").to_string());
                    self.cancel_zmodem_transfer_jobs(session_id, cx);
                    self.finish_zmodem_progress(
                        session_id,
                        &nyaterm_i18n::t!("fileTransfer.cancelled"),
                        false,
                    );
                } else {
                    self.shell.set_status(format!("ZMODEM failed: {reason}"));
                    self.notify_background_operation(
                        "zmodem-transfer-failed",
                        nyaterm_ui::notification::NyaNotificationKind::Error,
                        nyaterm_i18n::t!("zmodem.failed", reason = reason.as_str()).to_string(),
                        cx,
                    );
                    self.finish_zmodem_transfer_jobs(session_id, false, Some(reason.as_str()), cx);
                    self.finish_zmodem_progress(
                        session_id,
                        &nyaterm_i18n::t!("zmodem.failed", reason = reason.as_str()),
                        false,
                    );
                }
                if let Some(state) = self.session.zmodem_state_mut(session_id) {
                    state.finish_transfer();
                }
            }
        }
        true
    }

    fn upsert_zmodem_transfer_job(
        &mut self,
        update: ZmodemTransferJobUpdate<'_>,
        cx: &mut Context<Self>,
    ) {
        let ZmodemTransferJobUpdate {
            session_id,
            direction,
            file_name,
            bytes_transferred,
            total_size,
            completed,
            fail_reason,
        } = update;
        let short = short_id(session_id);
        let cancelling = self
            .session
            .zmodem_state(session_id)
            .is_some_and(|state| state.cancel_requested);
        let kind = match direction {
            ZmodemDirection::Upload => TransferJobKind::ZmodemUpload {
                session_id: session_id.to_string(),
                file_name: file_name.to_string(),
            },
            ZmodemDirection::Download => TransferJobKind::ZmodemDownload {
                session_id: session_id.to_string(),
                file_name: file_name.to_string(),
            },
        };
        let local_path = if direction == ZmodemDirection::Download {
            self.session
                .zmodem_state_mut(session_id)
                .and_then(|state| state.note_download_progress(file_name))
                .unwrap_or_else(|| PathBuf::from(file_name))
        } else {
            PathBuf::from(file_name)
        };
        let progress = SftpTransferProgress {
            phase: None,
            remote_path: format!("zmodem://{short}/{file_name}"),
            local_path,
            bytes_transferred,
            total_bytes: (total_size > 0).then_some(total_size),
            item_count_completed: None,
            item_count_total: None,
        };
        let existing_job_id = self
            .transfer
            .transfer_jobs()
            .iter()
            .find(|job| {
                matches!(
                    &job.kind,
                    TransferJobKind::ZmodemUpload {
                        session_id: sid,
                        file_name: name
                    }
                    | TransferJobKind::ZmodemDownload {
                        session_id: sid,
                        file_name: name
                    } if sid == session_id && name == file_name
                ) && matches!(
                    job.status,
                    TransferJobStatus::Running | TransferJobStatus::Cancelling
                )
            })
            .map(|job| job.id.clone());
        if existing_job_id.is_none() {
            self.transfer.visit_transfer_jobs_mut(|job| {
                let previous_file = match &job.kind {
                    TransferJobKind::ZmodemUpload {
                        session_id: sid,
                        file_name,
                    }
                    | TransferJobKind::ZmodemDownload {
                        session_id: sid,
                        file_name,
                    } if sid == session_id => Some(file_name),
                    _ => None,
                };
                if previous_file.is_some_and(|name| name != file_name)
                    && matches!(
                        job.status,
                        TransferJobStatus::Running | TransferJobStatus::Cancelling
                    )
                {
                    job.status = TransferJobStatus::Completed;
                    job.detail = nyaterm_i18n::t!("fileTransfer.completed").to_string();
                }
            });
        }
        if let Some(job) = existing_job_id
            .as_deref()
            .and_then(|job_id| self.transfer.transfer_job_mut(job_id))
        {
            job.update_progress(progress);
            job.detail = if completed {
                nyaterm_i18n::t!("fileTransfer.completed").to_string()
            } else if let Some(reason) = fail_reason {
                nyaterm_i18n::t!("zmodem.failed", reason = reason).to_string()
            } else if cancelling {
                nyaterm_i18n::t!("fileTransfer.cancelling").to_string()
            } else if total_size > 0 {
                format!(
                    "{:.0}%",
                    (bytes_transferred as f64 / total_size as f64 * 100.).clamp(0., 100.)
                )
            } else {
                format!("{bytes_transferred} bytes")
            };
            if completed {
                job.status = TransferJobStatus::Completed;
            } else if fail_reason.is_some() {
                job.status = TransferJobStatus::Failed;
            } else if cancelling {
                job.status = TransferJobStatus::Cancelling;
            }
            self.defer_transfer_panel_snapshot_flush(cx);
            return;
        }

        let id = self.transfer.next_transfer_job_id("zmodem");
        let status = if completed {
            TransferJobStatus::Completed
        } else if fail_reason.is_some() {
            TransferJobStatus::Failed
        } else if cancelling {
            TransferJobStatus::Cancelling
        } else {
            TransferJobStatus::Running
        };
        let detail = fail_reason
            .map(|reason| format!("Failed: {reason}"))
            .unwrap_or_else(|| {
                if completed {
                    nyaterm_i18n::t!("fileTransfer.completed").to_string()
                } else if cancelling {
                    nyaterm_i18n::t!("fileTransfer.cancelling").to_string()
                } else {
                    format!("Transferring {file_name}")
                }
            });
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id,
            session_id: Some(session_id.to_string()),
            kind,
            status,
            detail,
            created_at_ms: TransferJobState::now_ms(),
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: Some(progress),
            control: None,
            speed: Default::default(),
        });
        self.defer_transfer_panel_snapshot_flush(cx);
    }

    fn finish_zmodem_transfer_jobs(
        &mut self,
        session_id: &str,
        success: bool,
        fail_reason: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        self.transfer.visit_transfer_jobs_mut(|job| {
            let is_zmodem = matches!(
                &job.kind,
                TransferJobKind::ZmodemUpload {
                    session_id: sid,
                    ..
                }
                | TransferJobKind::ZmodemDownload {
                    session_id: sid,
                    ..
                } if sid == session_id
            );
            if !is_zmodem {
                return;
            }
            if !matches!(
                job.status,
                TransferJobStatus::Running | TransferJobStatus::Cancelling
            ) {
                return;
            }
            if success {
                job.status = TransferJobStatus::Completed;
                job.detail = nyaterm_i18n::t!("fileTransfer.completed").to_string();
            } else {
                job.status = TransferJobStatus::Failed;
                job.detail = fail_reason
                    .map(|reason| nyaterm_i18n::t!("zmodem.failed", reason = reason).to_string())
                    .unwrap_or_else(|| nyaterm_i18n::t!("fileTransfer.failed").to_string());
            }
            changed = true;
        });
        if changed {
            self.defer_transfer_panel_snapshot_flush(cx);
        }
    }

    fn cancel_zmodem_transfer_jobs(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let mut changed = false;
        self.transfer.visit_transfer_jobs_mut(|job| {
            let is_zmodem = matches!(
                &job.kind,
                TransferJobKind::ZmodemUpload { session_id: sid, .. }
                    | TransferJobKind::ZmodemDownload { session_id: sid, .. }
                    if sid == session_id
            );
            if is_zmodem
                && matches!(
                    job.status,
                    TransferJobStatus::Running | TransferJobStatus::Cancelling
                )
            {
                job.status = TransferJobStatus::Cancelled;
                job.detail = nyaterm_i18n::t!("fileTransfer.cancelled").to_string();
                changed = true;
            }
        });
        if changed {
            self.defer_transfer_panel_snapshot_flush(cx);
        }
    }

    fn prompt_zmodem_upload_files(&mut self, session_id: String, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from("Select ZMODEM upload files")),
        });
        self.shell
            .set_status("selecting ZMODEM upload files…".to_string());
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => Some(paths),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(files) = result {
                    this.accept_zmodem_upload(session_id, files, cx);
                } else {
                    this.cancel_zmodem_transfer(&session_id, cx);
                }
            });
        })
        .detach();
    }

    fn prompt_zmodem_download_directory(&mut self, session_id: String, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from("Select ZMODEM download folder")),
        };
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status("selecting ZMODEM download folder…".to_string());
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(dir) = result {
                    this.accept_zmodem_download(session_id, dir, cx);
                } else {
                    this.cancel_zmodem_transfer(&session_id, cx);
                }
            });
        })
        .detach();
    }
}

struct ZmodemTransferJobUpdate<'a> {
    session_id: &'a str,
    direction: ZmodemDirection,
    file_name: &'a str,
    bytes_transferred: u64,
    total_size: u64,
    completed: bool,
    fail_reason: Option<&'a str>,
}

fn probe_zmodem_remote_conflicts(
    config: SshSessionConfig,
    remote_dir: String,
    files: Vec<PathBuf>,
    policy: SftpDuplicatePolicy,
    resolver: &dyn SftpDuplicateResolver,
) -> Result<(Vec<PathBuf>, bool, bool), String> {
    let service = SftpService::new(config);
    let entries = match service.list_dir(&remote_dir) {
        Ok(entries) => entries,
        Err(_) => {
            // Tauri: SFTP probe failure/timeout falls through without blocking upload.
            return Ok((files, true, false));
        }
    };
    let existing: HashSet<String> = entries.into_iter().map(|entry| entry.name).collect();
    let mut clean = Vec::new();
    let mut conflicts = Vec::new();
    for path in files {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        if existing.contains(&name) {
            conflicts.push((path, name));
        } else {
            clean.push(path);
        }
    }
    if conflicts.is_empty() {
        return Ok((clean, false, false));
    }

    let join_remote = |name: &str| -> String {
        if remote_dir == "/" {
            format!("/{name}")
        } else {
            format!("{remote_dir}/{name}")
        }
    };

    match policy {
        SftpDuplicatePolicy::Skip => Ok((clean, false, false)),
        SftpDuplicatePolicy::Overwrite | SftpDuplicatePolicy::Rename => {
            let mut all = clean;
            all.extend(conflicts.into_iter().map(|(path, _)| path));
            Ok((all, false, true))
        }
        SftpDuplicatePolicy::Ask => {
            let mut resolved = clean;
            let mut overwrite = false;
            for (path, name) in conflicts {
                let remote_path = join_remote(&name);
                let request = SftpDuplicateRequest {
                    allow_overwrite: true,
                    direction: SftpTransferDirection::Upload,
                    source_path: path.display().to_string(),
                    target_path: remote_path.clone(),
                    is_directory: false,
                };
                let decision = resolver
                    .resolve_duplicate(&request)
                    .unwrap_or(SftpDuplicateDecision::Skip);
                match decision {
                    SftpDuplicateDecision::Overwrite | SftpDuplicateDecision::Rename => {
                        overwrite = true;
                        resolved.push(path);
                    }
                    SftpDuplicateDecision::Skip => {}
                }
            }
            Ok((resolved, false, overwrite))
        }
    }
}

const ZMODEM_WORKER_EVENT_DRAIN_BATCH: usize = 32;

#[cfg(test)]
mod tests {
    use super::{ZmodemSessionState, ZmodemTransferJobUpdate, ZmodemWorkerEvent};
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata, TransferJobStatus};
    use crate::test_support::TestConfigDir;
    use gpui::{AppContext as _, Context, Subscription, TestAppContext};
    use nyaterm_core::{AiExecutionProfile, AppRuntime, RuntimeMode, uuid};
    use nyaterm_transport::{LocalSessionConfig, ZmodemAction, ZmodemDirection, ZmodemEvent};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const SESSION_ID: &str = "zmodem-panel-session";

    fn seed_progress(app: &mut NyaTermApp, name: &str, cx: &mut Context<NyaTermApp>) -> String {
        app.handle_zmodem_event(
            SESSION_ID,
            ZmodemEvent::Progress {
                file_name: name.into(),
                bytes_transferred: 2,
                total_size: 10,
                direction: ZmodemDirection::Upload,
            },
            cx,
        );
        app.zmodem_progress_presentation(SESSION_ID).unwrap().job_id
    }

    #[test]
    fn zmodem_cancel_from_terminal_and_queue_waits_for_worker_and_preserves_progress() {
        for from_queue in [false, true] {
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app(&mut cx);
            cx.update_entity(&app, |app, cx| {
                let worker = app
                    .session
                    .start_zmodem_runtime(
                        SESSION_ID,
                        nyaterm_transport::ZmodemTransfer::new(ZmodemDirection::Upload, &[]),
                    )
                    .unwrap();
                app.zmodem_state_mut(SESSION_ID).worker = Some(worker);
                assert!(app.ensure_terminal_input_allowed(SESSION_ID).is_err());
                assert!(app.ensure_terminal_input_allowed("other-session").is_ok());
                let id = seed_progress(app, "first.bin", cx);
                if from_queue {
                    app.cancel_transfer_job(&id, cx);
                } else {
                    assert!(app.cancel_active_terminal_zmodem(cx));
                }
                app.cancel_zmodem_job(SESSION_ID, &id, cx);
                let progress = app.zmodem_progress_presentation(SESSION_ID).unwrap();
                assert!(progress.cancelling);
                assert_eq!(progress.bytes_transferred, 2);
                // A queued progress event for the next file must not re-enable cancel.
                seed_progress(app, "second.bin", cx);
                assert!(
                    app.zmodem_progress_presentation(SESSION_ID)
                        .unwrap()
                        .cancelling
                );
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let finished = cx.update_entity(&app, |app, cx| {
                    app.drain_zmodem_worker_events(cx);
                    app.session
                        .zmodem_state(SESSION_ID)
                        .unwrap()
                        .worker
                        .is_none()
                });
                if finished {
                    break;
                }
                assert!(Instant::now() < deadline, "worker cancellation timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
            cx.update_entity(&app, |app, _| {
                assert!(app.ensure_terminal_input_allowed(SESSION_ID).is_ok());
                assert!(app.zmodem_progress_presentation(SESSION_ID).is_none());
                assert_eq!(
                    app.transfer.transfer_jobs().last().unwrap().status,
                    TransferJobStatus::Cancelled
                );
            });
        }
    }

    #[test]
    fn zmodem_inline_files_finish_in_order_and_do_not_overwrite_the_prompt() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        cx.update_entity(&app, |app, cx| {
            app.submit_terminal_frame_output(SESSION_ID, b"$ rz\r\n".to_vec());
            seed_progress(app, "first.bin", cx);
            seed_progress(app, "second.bin", cx);
            app.handle_zmodem_event(
                SESSION_ID,
                ZmodemEvent::Complete {
                    direction: ZmodemDirection::Upload,
                    file_count: 2,
                },
                cx,
            );
            app.submit_terminal_frame_output(SESSION_ID, b"$ echo finished\r\n".to_vec());
            let text =
                futures::executor::block_on(app.terminal.request_frame_text_for_test(SESSION_ID))
                    .unwrap()
                    .unwrap();
            assert!(text.find("$ rz").unwrap() < text.find("first.bin").unwrap());
            assert!(text.find("first.bin").unwrap() < text.find("second.bin").unwrap());
            assert!(text.find("second.bin").unwrap() < text.find("$ echo finished").unwrap());
            assert_eq!(text.matches("100%").count(), 2);
        });
    }

    #[test]
    fn zmodem_ctrl_c_on_the_terminal_requests_cancellation() {
        use gpui::{IntoElement, Render, Window};
        struct Host(gpui::Entity<NyaTermApp>);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.0.update(cx, |app, cx| {
                    app.terminal_canvas_for(SESSION_ID.into(), cx)
                        .into_any_element()
                })
            }
        }
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            app.terminal
                .seed_session_view(SESSION_ID.into(), String::new(), "UTF-8");
            let worker = app
                .session
                .start_zmodem_runtime(
                    SESSION_ID,
                    nyaterm_transport::ZmodemTransfer::new(ZmodemDirection::Upload, &[]),
                )
                .unwrap();
            app.zmodem_state_mut(SESSION_ID).worker = Some(worker);
            seed_progress(app, "file.bin", cx);
        });
        let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
            let focus = app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
            Host(app.clone())
        });
        vcx.simulate_keystrokes("ctrl-c");
        app.read_with(vcx, |app, _| {
            assert!(
                app.session
                    .zmodem_state(SESSION_ID)
                    .unwrap()
                    .cancel_requested
            );
            assert!(
                app.zmodem_progress_presentation(SESSION_ID)
                    .unwrap()
                    .cancelling
            );
        });
    }

    #[test]
    fn zmodem_cleanup_finishes_jobs_and_old_card_cannot_cancel_the_next_transfer() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        cx.update_entity(&app, |app, cx| {
            let old_id = seed_progress(app, "file.bin", cx);
            app.clear_zmodem_session(SESSION_ID, cx);
            assert!(app.zmodem_progress_presentation(SESSION_ID).is_none());
            assert_eq!(
                app.transfer.transfer_jobs().last().unwrap().status,
                TransferJobStatus::Failed
            );
            let new_id = seed_progress(app, "file.bin", cx);
            assert_ne!(old_id, new_id);
            app.cancel_zmodem_job(SESSION_ID, &old_id, cx);
            assert!(
                !app.zmodem_progress_presentation(SESSION_ID)
                    .unwrap()
                    .cancelling
            );
            app.handle_zmodem_event(
                SESSION_ID,
                ZmodemEvent::Complete {
                    direction: ZmodemDirection::Upload,
                    file_count: 1,
                },
                cx,
            );
            assert!(app.zmodem_progress_presentation(SESSION_ID).is_none());
            assert_eq!(
                app.transfer.transfer_jobs().last().unwrap().status,
                TransferJobStatus::Completed
            );
        });
    }

    #[test]
    fn successful_download_reveals_last_file_once_including_empty_files() {
        for names in [vec!["empty.txt"], vec!["first.txt", "last.txt"]] {
            let directory = PathBuf::from("downloads");
            let mut state = ZmodemSessionState::default();
            state.download_directory = Some(directory.clone());
            for name in &names {
                assert_eq!(
                    state.note_download_progress(name),
                    Some(directory.join(name))
                );
            }
            assert_eq!(
                state.finish_completed_transfer(ZmodemDirection::Download, names.len() as u32),
                Some(directory.join(names.last().unwrap()))
            );
            assert!(state.download_directory.is_none());
            assert_eq!(
                state.finish_completed_transfer(ZmodemDirection::Download, names.len() as u32),
                None
            );
        }
    }

    #[test]
    fn upload_and_zero_file_download_do_not_reveal_a_file() {
        for (direction, file_count) in
            [(ZmodemDirection::Upload, 1), (ZmodemDirection::Download, 0)]
        {
            let mut state = ZmodemSessionState::default();
            state.download_directory = Some(PathBuf::from("downloads"));
            state.note_download_progress("old.txt");
            assert_eq!(state.finish_completed_transfer(direction, file_count), None);
            assert!(state.last_download_path.is_none());
            assert!(state.download_directory.is_none());
        }
    }

    #[test]
    fn consecutive_downloads_do_not_reuse_the_previous_target() {
        let mut state = ZmodemSessionState::default();
        for directory in ["first", "second"] {
            state.download_directory = Some(PathBuf::from(directory));
            state.note_download_progress("file.txt");
            assert_eq!(
                state.finish_completed_transfer(ZmodemDirection::Download, 1),
                Some(PathBuf::from(directory).join("file.txt"))
            );
        }
        assert_eq!(state.note_download_progress("missing-directory.txt"), None);
        assert_eq!(
            state.finish_completed_transfer(ZmodemDirection::Download, 1),
            None
        );
    }

    struct RootNotifyObserver {
        count: usize,
        _subscription: Subscription,
    }

    impl RootNotifyObserver {
        fn new(app: gpui::Entity<NyaTermApp>, cx: &mut Context<Self>) -> Self {
            let subscription = cx.observe(&app, |observer, _, _| {
                observer.count += 1;
            });
            Self {
                count: 0,
                _subscription: subscription,
            }
        }
    }

    fn app(cx: &mut TestAppContext) -> gpui::Entity<NyaTermApp> {
        let root = std::env::temp_dir().join(format!(
            "nyaterm-zmodem-panel-{}-{}",
            std::process::id(),
            uuid()
        ));
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.clone(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.session.register_session_metadata(
                SESSION_ID,
                SessionRuntimeMetadata {
                    temporary_encoding: None,
                    confirmed_ssh_runtime_mode: None,
                    pending_ssh_startup_command: None,
                    ssh_config: None,
                    ssh_multiplex_key: None,
                    source_connection_id: None,
                    ai_execution_profile: AiExecutionProfile::Posix,
                    launch_config: SessionLaunchConfig::Local(LocalSessionConfig::default()),
                    disconnected: false,
                },
            );
            app.session.select_active_session(SESSION_ID);
            app.flush_transfer_panel_snapshot(cx);
        });
        app
    }

    fn root_notify_count(
        observer: &gpui::Entity<RootNotifyObserver>,
        cx: &mut TestAppContext,
    ) -> usize {
        cx.update_entity(observer, |observer, _| observer.count)
    }

    #[test]
    fn idle_zmodem_asterisk_reaches_terminal_without_a_second_output_event() {
        let root = TestConfigDir::new("nyaterm-zmodem-idle-asterisk");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), SESSION_ID);
        cx.update_entity(&app, |app, cx| {
            assert_eq!(
                app.process_zmodem_output(SESSION_ID, b"*", cx),
                (Vec::new(), false)
            );
            assert!(app.session.has_protocol_runtime_sessions());
            let now = Instant::now() + Duration::from_millis(100);
            assert_eq!(
                app.drain_zmodem_idle_output(now, cx),
                (vec![(SESSION_ID.to_string(), b"*".to_vec())], false)
            );
            assert!(app.zmodem_output_can_bypass_detector(SESSION_ID, b"normal output"));
            assert_eq!(app.drain_zmodem_idle_output(now, cx), (Vec::new(), false));
            assert_eq!(
                app.process_zmodem_output(SESSION_ID, b"*", cx),
                (b"*".to_vec(), false)
            );
        });
    }

    #[test]
    fn output_discontinuity_discards_zmodem_prefix_before_idle_flush() {
        let root = TestConfigDir::new("nyaterm-zmodem-idle-reset");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), SESSION_ID);
        cx.update_entity(&app, |app, cx| {
            app.process_zmodem_output(SESSION_ID, b"**", cx);
            app.note_zmodem_output_discontinuity(SESSION_ID, 1, cx);
            assert_eq!(
                app.drain_zmodem_idle_output(Instant::now() + Duration::from_secs(2), cx),
                (Vec::new(), false)
            );
        });
    }

    #[test]
    fn manual_rz_prompts_for_upload_files_and_starts_worker() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);

        cx.update_entity(&app, |app, cx| {
            let (passthrough, dirty) =
                app.process_zmodem_output(SESSION_ID, b"\x18z waiting to receive.**\x18B01", cx);
            assert!(
                passthrough.is_empty(),
                "the lrzsz receive banner must not reach the terminal"
            );
            assert!(dirty);
            assert!(
                app.session
                    .zmodem_state(SESSION_ID)
                    .unwrap()
                    .worker
                    .is_some()
            );
        });
        assert!(cx.platform().did_prompt_for_paths());

        cx.platform().simulate_path_prompt_response(|options| {
            assert!(options.files);
            assert!(!options.directories);
            assert!(options.multiple);
            Some(vec![std::path::PathBuf::from("upload.txt")])
        });
        cx.run_until_parked();

        cx.update_entity(&app, |app, _| {
            let state = app.session.zmodem_state(SESSION_ID).unwrap();
            assert!(state.worker.is_some());
        });
    }

    #[test]
    fn prepared_zmodem_upload_starts_without_another_picker() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);

        cx.update_entity(&app, |app, cx| {
            app.zmodem_state_mut(SESSION_ID).pending_upload =
                Some(vec![std::path::PathBuf::from("upload.txt")]);
            let (_, dirty) = app.process_zmodem_output(SESSION_ID, b"**\x18B01", cx);
            assert!(dirty);
            let state = app.session.zmodem_state(SESSION_ID).unwrap();
            assert!(state.pending_upload.is_none());
            assert!(state.worker.is_some());
        });

        assert!(!cx.platform().did_prompt_for_paths());
    }

    #[test]
    fn zmodem_progress_refreshes_transfer_panel_without_root_notify() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let observer = cx.new(|cx| RootNotifyObserver::new(app.clone(), cx));

        cx.update_entity(&app, |app, cx| {
            assert_eq!(app.transfer_panel.read(cx).queue_row_count_for_test(), 0);
            app.upsert_zmodem_transfer_job(
                ZmodemTransferJobUpdate {
                    session_id: SESSION_ID,
                    direction: ZmodemDirection::Upload,
                    file_name: "artifact.bin",
                    bytes_transferred: 7,
                    total_size: 10,
                    completed: false,
                    fail_reason: None,
                },
                cx,
            );
        });
        cx.run_until_parked();

        cx.update_entity(&app, |app, cx| {
            assert_eq!(
                app.transfer_panel.read(cx).queue_row_count_for_test(),
                1,
                "ZMODEM progress should refresh TransferPanel through its own snapshot"
            );
        });
        assert_eq!(
            root_notify_count(&observer, &mut cx),
            0,
            "transfer progress should not rely on a root app notification"
        );
    }

    #[test]
    fn zmodem_progress_presentation_is_scoped_to_the_current_session() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);

        cx.update_entity(&app, |app, cx| {
            app.upsert_zmodem_transfer_job(
                ZmodemTransferJobUpdate {
                    session_id: SESSION_ID,
                    direction: ZmodemDirection::Download,
                    file_name: "archive.bin",
                    bytes_transferred: 7,
                    total_size: 0,
                    completed: false,
                    fail_reason: None,
                },
                cx,
            );

            let progress = app.zmodem_progress_presentation(SESSION_ID).unwrap();
            assert_eq!(progress.direction, ZmodemDirection::Download);
            assert_eq!(progress.file_name, "archive.bin");
            assert_eq!(progress.bytes_transferred, 7);
            assert_eq!(progress.total_bytes, None);
            assert!(!progress.cancelling);
            assert!(app.zmodem_progress_presentation("other-session").is_none());
        });
    }

    #[test]
    fn next_zmodem_file_completes_the_previous_queue_row() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);

        cx.update_entity(&app, |app, cx| {
            for file_name in ["first.bin", "second.bin"] {
                app.upsert_zmodem_transfer_job(
                    ZmodemTransferJobUpdate {
                        session_id: SESSION_ID,
                        direction: ZmodemDirection::Upload,
                        file_name,
                        bytes_transferred: 1,
                        total_size: 10,
                        completed: false,
                        fail_reason: None,
                    },
                    cx,
                );
            }

            let jobs = app
                .transfer
                .transfer_jobs()
                .iter()
                .filter(|job| job.session_id.as_deref() == Some(SESSION_ID))
                .collect::<Vec<_>>();
            assert_eq!(jobs.len(), 2);
            assert_eq!(jobs[0].status, TransferJobStatus::Completed);
            assert_eq!(jobs[1].status, TransferJobStatus::Running);
            assert_eq!(
                app.zmodem_progress_presentation(SESSION_ID)
                    .unwrap()
                    .file_name,
                "second.bin"
            );
        });
    }

    #[test]
    fn requested_cancellation_is_not_reported_as_a_failed_transfer() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);

        cx.update_entity(&app, |app, cx| {
            app.upsert_zmodem_transfer_job(
                ZmodemTransferJobUpdate {
                    session_id: SESSION_ID,
                    direction: ZmodemDirection::Upload,
                    file_name: "archive.bin",
                    bytes_transferred: 7,
                    total_size: 10,
                    completed: false,
                    fail_reason: None,
                },
                cx,
            );
            app.zmodem_state_mut(SESSION_ID).cancel_requested = true;
            app.handle_zmodem_event(
                SESSION_ID,
                ZmodemEvent::Failed {
                    reason: "cancelled".to_string(),
                },
                cx,
            );

            let job = app
                .transfer
                .transfer_jobs()
                .iter()
                .find(|job| job.session_id.as_deref() == Some(SESSION_ID))
                .unwrap();
            assert_eq!(job.status, TransferJobStatus::Cancelled);
            assert!(app.zmodem_progress_presentation(SESSION_ID).is_none());
        });
    }

    #[test]
    fn download_progress_preserves_each_sessions_full_local_path() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        cx.update_entity(&app, |app, cx| {
            for session_id in [SESSION_ID, "other-session"] {
                let directory = PathBuf::from("downloads").join(session_id);
                app.zmodem_state_mut(session_id).download_directory = Some(directory.clone());
                app.handle_zmodem_event(
                    session_id,
                    ZmodemEvent::Progress {
                        file_name: "empty.txt".to_string(),
                        bytes_transferred: 0,
                        total_size: 0,
                        direction: ZmodemDirection::Download,
                    },
                    cx,
                );
                let job = app
                    .transfer
                    .transfer_jobs()
                    .iter()
                    .find(|job| job.session_id.as_deref() == Some(session_id))
                    .unwrap();
                assert_eq!(
                    job.progress.as_ref().unwrap().local_path,
                    directory.join("empty.txt")
                );
                assert_eq!(
                    app.session
                        .zmodem_state_mut(session_id)
                        .unwrap()
                        .finish_completed_transfer(ZmodemDirection::Download, 1),
                    Some(directory.join("empty.txt"))
                );
            }
        });
    }

    #[test]
    fn failed_and_cancelled_downloads_discard_the_reveal_target() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        cx.update_entity(&app, |app, cx| {
            for cancelled in [false, true] {
                let state = app.zmodem_state_mut(SESSION_ID);
                state.download_directory = Some(PathBuf::from("downloads"));
                state.note_download_progress("partial.txt");
                if cancelled {
                    app.cancel_zmodem_transfer(SESSION_ID, cx);
                } else {
                    app.handle_zmodem_event(
                        SESSION_ID,
                        ZmodemEvent::Failed {
                            reason: "download failed".to_string(),
                        },
                        cx,
                    );
                }
                let state = app.session.zmodem_state_mut(SESSION_ID).unwrap();
                assert!(state.download_directory.is_none());
                assert!(state.last_download_path.is_none());
                assert_eq!(
                    state.finish_completed_transfer(ZmodemDirection::Download, 1),
                    None
                );
            }
        });
    }

    #[test]
    fn automatic_reveal_failure_preserves_success_when_worker_finishes() {
        let root = TestConfigDir::new("nyaterm-zmodem-reveal-failure");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        // Both the file and parent are unavailable, so no native file manager is opened.
        let directory = root.path().join("unavailable");
        cx.update_entity(&app, |app, cx| {
            app.zmodem_state_mut(SESSION_ID).download_directory = Some(directory.clone());
            app.apply_zmodem_worker_event(
                SESSION_ID,
                ZmodemWorkerEvent {
                    actions: vec![
                        ZmodemAction::EmitEvent(ZmodemEvent::Progress {
                            file_name: "empty.txt".to_string(),
                            bytes_transferred: 0,
                            total_size: 0,
                            direction: ZmodemDirection::Download,
                        }),
                        ZmodemAction::EmitEvent(ZmodemEvent::Complete {
                            direction: ZmodemDirection::Download,
                            file_count: 1,
                        }),
                    ],
                    done: true,
                    pending_events: Default::default(),
                },
                cx,
            );
        });
        cx.run_until_parked();
        cx.update_entity(&app, |app, _| {
            assert_eq!(
                app.shell.status(),
                format!("ZMODEM download complete (1 file(s)) [{SESSION_ID}]")
            );
            let job = app.transfer.transfer_jobs().first().unwrap();
            assert_eq!(job.status, TransferJobStatus::Completed);
            assert_eq!(
                job.progress.as_ref().unwrap().local_path,
                directory.join("empty.txt")
            );
            let state = app.session.zmodem_state(SESSION_ID).unwrap();
            assert!(state.download_directory.is_none());
            assert!(state.last_download_path.is_none());
        });
    }
}
