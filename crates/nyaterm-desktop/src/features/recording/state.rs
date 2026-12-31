use super::playback::PlaybackState;
use crate::models::{RecordingEventReceiver, RecordingWriteHandle, RecordingWritePipeline};
use gpui::{ListAlignment, ListState, px};
use nyaterm_recording::{
    library::{IndexedRecording, index::RecordingIndex},
    recording::RecordingStatus,
};
use nyaterm_terminal::recording_sanitizer::RecordingSanitizer;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

pub(in crate::features) struct RecordingFeatureState {
    pub(in crate::features) timer_pending: bool,
    pipeline: RecordingWritePipeline,
    search_draft: String,
    panel_list: ListState,
    /// Invalidates cached measurements when optional lines appear or disappear.
    panel_row_layout: Vec<RecordingPanelRowLayout>,
    busy_actions: HashMap<String, String>,
    rekeyed_sessions: HashMap<String, String>,
    statuses: HashMap<String, RecordingStatus>,
    prompts: HashMap<String, RecordingPrompt>,
    pub(super) playbacks: HashMap<String, PlaybackState>,
    library_root: Option<PathBuf>,
    index: RecordingIndex,
    library_scan_pending: bool,
    scan_cancel: Option<nyaterm_executor::blocking::JobCancellationHandle>,
    history_projection: Option<(String, Arc<Vec<Arc<IndexedRecording>>>)>,
    history_changed: bool,
    pub(in crate::features) legacy_downloads: bool,
    pub(in crate::features) scan_failed: bool,
    library_dirty: bool,
    library_generation: u64,
    resolved_root: Option<PathBuf>,
}

#[derive(PartialEq, Eq)]
pub(in crate::features) struct RecordingPanelRowLayout {
    pub session_id: String,
    pub has_path: bool,
    pub has_error: bool,
}

#[derive(Default)]
struct RecordingPrompt {
    tail: String,
    sensitive: bool,
    sanitizer: RecordingSanitizer,
}

impl RecordingFeatureState {
    pub(in crate::features) fn new(memory_limit_bytes: usize) -> Self {
        let pipeline = RecordingWritePipeline::spawn(memory_limit_bytes);
        Self {
            timer_pending: false,
            pipeline,
            search_draft: String::new(),
            panel_list: ListState::new(0, ListAlignment::Top, px(100.)),
            panel_row_layout: Vec::new(),
            busy_actions: HashMap::new(),
            rekeyed_sessions: HashMap::new(),
            statuses: HashMap::new(),
            prompts: HashMap::new(),
            playbacks: HashMap::new(),
            library_root: None,
            index: RecordingIndex::default(),
            library_scan_pending: false,
            scan_cancel: None,
            history_projection: None,
            history_changed: true,
            legacy_downloads: false,
            scan_failed: false,
            library_dirty: true,
            library_generation: 0,
            resolved_root: None,
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn seed_library_scan_for_test(&mut self) {
        let root = PathBuf::new();
        self.library_root = Some(root.clone());
        self.library_scan_pending = false;
        self.library_dirty = false;
        self.resolved_root = Some(root);
    }

    pub(in crate::features) fn panel_list(
        &mut self,
        rows: Vec<RecordingPanelRowLayout>,
        count: usize,
    ) -> ListState {
        if std::mem::take(&mut self.history_changed)
            || !self
                .panel_row_layout
                .iter()
                .map(|row| &row.session_id)
                .eq(rows.iter().map(|row| &row.session_id))
        {
            self.panel_list.reset(count);
        } else {
            // Recording start/stop and failures can change even an off-screen row's height.
            for (index, (previous, next)) in self.panel_row_layout.iter().zip(&rows).enumerate() {
                if previous != next {
                    self.panel_list.remeasure_items(index..index + 1);
                }
            }
        }
        self.panel_row_layout = rows;
        self.panel_list.clone()
    }

    pub(in crate::features) fn observe_prompt(
        &mut self,
        session_id: &str,
        text: &str,
        classify: impl FnOnce(&str) -> bool,
    ) {
        let prompt = self.prompts.entry(session_id.to_string()).or_default();
        let text = prompt.sanitizer.feed(text);
        if let Some(newline) = text.rfind('\n') {
            prompt.tail.clear();
            prompt.tail.push_str(&text[newline + 1..]);
            prompt.sensitive = false;
        } else {
            prompt.tail.push_str(&text);
        }
        if prompt.tail.len() > 2048 {
            let mut start = prompt.tail.len() - 2048;
            while !prompt.tail.is_char_boundary(start) {
                start += 1;
            }
            prompt.tail.drain(..start);
        }
        prompt.sensitive |= classify(&prompt.tail);
    }

    pub(in crate::features) fn has_observed_prompt(&self, session_id: &str) -> bool {
        self.prompts.contains_key(session_id)
    }

    pub(in crate::features) fn input_is_sensitive(&self, session_id: &str) -> bool {
        self.prompts
            .get(session_id)
            .is_some_and(|prompt| prompt.sensitive)
    }

    pub(in crate::features) fn writer(&self) -> RecordingWriteHandle {
        self.pipeline.writer()
    }

    pub(in crate::features) fn set_memory_limit(&self, memory_limit_bytes: usize) {
        self.pipeline.set_memory_limit(memory_limit_bytes);
    }

    pub(in crate::features) fn active_count(&self) -> usize {
        self.statuses
            .values()
            .filter(|s| s.state != nyaterm_recording::recording::RecordingStatusState::Failed)
            .count()
    }

    pub(in crate::features) fn is_recording(&self, session_id: &str) -> bool {
        self.statuses.contains_key(session_id)
    }

    pub(in crate::features) fn status(&self, session_id: &str) -> Option<RecordingStatus> {
        self.statuses.get(session_id).cloned()
    }

    pub(in crate::features) fn active_recording_paths(&self) -> HashSet<PathBuf> {
        let mut paths = self.writing_paths();
        paths.extend(
            self.playbacks
                .values()
                .flat_map(|state| state.paths.iter().cloned()),
        );
        paths
    }

    pub(in crate::features) fn is_writing_path(&self, path: &std::path::Path) -> bool {
        self.statuses.values().any(|s| {
            s.file_path.as_deref() == Some(path) || s.input_file_path.as_deref() == Some(path)
        })
    }

    pub(in crate::features) fn writing_paths(&self) -> HashSet<PathBuf> {
        self.statuses
            .values()
            .flat_map(|status| {
                status
                    .file_path
                    .iter()
                    .chain(status.input_file_path.iter())
                    .cloned()
            })
            .collect()
    }

    pub(in crate::features) fn apply_status(&mut self, status: RecordingStatus) {
        if matches!(
            status.state,
            nyaterm_recording::recording::RecordingStatusState::Recording
                | nyaterm_recording::recording::RecordingStatusState::Degraded
                | nyaterm_recording::recording::RecordingStatusState::Failed
        ) {
            if self
                .statuses
                .get(&status.session_id)
                .and_then(|s| s.file_path.as_ref())
                != status.file_path.as_ref()
            {
                self.history_projection = None;
            }
            self.statuses.insert(status.session_id.clone(), status);
        } else {
            self.remove_status(&status.session_id);
        }
    }

    pub(in crate::features) fn remove_status(&mut self, session_id: &str) {
        // Stopping can carry the same path as the last writer progress event.
        if self
            .statuses
            .remove(session_id)
            .is_some_and(|status| status.file_path.is_some())
        {
            self.history_projection = None;
        }
    }

    pub(in crate::features) fn busy_action(&self, session_id: &str) -> Option<&str> {
        self.busy_actions.get(session_id).map(String::as_str)
    }

    pub(in crate::features) fn begin_action(&mut self, session_id: &str, action: &str) -> bool {
        if self.busy_actions.contains_key(session_id) {
            return false;
        }
        self.busy_actions
            .insert(session_id.to_string(), action.to_string());
        true
    }

    pub(in crate::features) fn finish_action(&mut self, session_id: &str) {
        let current_id = self.current_session_id(session_id);
        self.busy_actions.remove(&current_id);
    }

    pub(in crate::features) fn current_session_id(&self, session_id: &str) -> String {
        let mut current = session_id;
        while let Some(next) = self.rekeyed_sessions.get(current) {
            current = next;
        }
        current.to_string()
    }

    pub(in crate::features) fn search_draft(&self) -> &str {
        &self.search_draft
    }

    pub(in crate::features) fn set_search_draft(&mut self, text: String) {
        self.search_draft = text;
    }

    pub(in crate::features) fn clear_search_draft(&mut self) {
        self.search_draft.clear();
    }

    pub(in crate::features) fn index(&self) -> &RecordingIndex {
        &self.index
    }

    pub(in crate::features) fn is_playback_path(&self, path: &std::path::Path) -> bool {
        self.playbacks
            .values()
            .any(|playback| playback.paths.iter().any(|p| p == path))
    }

    pub(in crate::features) fn visible_history(
        &mut self,
        query: &str,
    ) -> Arc<Vec<Arc<IndexedRecording>>> {
        if let Some((previous, rows)) = &self.history_projection
            && previous == query
        {
            return Arc::clone(rows);
        }
        let rows = self.index.visible(
            query,
            self.statuses
                .values()
                .filter_map(|s| s.file_path.as_deref()),
        );
        self.history_projection = Some((query.into(), Arc::clone(&rows)));
        self.history_changed = true;
        rows
    }

    pub(in crate::features) fn scanning(&self) -> bool {
        self.library_scan_pending
    }

    pub(in crate::features) fn track_scan(
        &mut self,
        handle: nyaterm_executor::blocking::JobCancellationHandle,
    ) {
        self.scan_cancel = Some(handle);
    }

    pub(in crate::features) fn preview_scan(
        &mut self,
        generation: u64,
        root: PathBuf,
        files: Vec<Arc<IndexedRecording>>,
    ) -> bool {
        if generation != self.library_generation || !self.library_scan_pending {
            return false;
        }
        self.resolved_root = Some(root);
        self.index = RecordingIndex::new(files);
        self.history_projection = None;
        true
    }

    pub(in crate::features) fn begin_library_scan(&mut self, root: PathBuf) -> Option<u64> {
        if self.library_root.as_ref() == Some(&root) {
            if self.library_scan_pending || !self.library_dirty {
                return None;
            }
        } else {
            self.history_projection = None;
            self.index = RecordingIndex::default();
            self.resolved_root = None;
        }
        if let Some(handle) = self.scan_cancel.take() {
            handle.cancel();
        }
        self.scan_failed = false;
        self.library_root = Some(root);
        self.library_scan_pending = true;
        self.library_dirty = false;
        self.library_generation += 1;
        Some(self.library_generation)
    }

    pub(in crate::features) fn finish_library_scan(
        &mut self,
        generation: u64,
        files: Result<(PathBuf, Vec<Arc<IndexedRecording>>), String>,
    ) -> Result<(), String> {
        if self.library_generation != generation {
            return Ok(());
        }
        self.library_scan_pending = false;
        self.scan_cancel = None;
        self.scan_failed = files.is_err();
        let (root, files) = files?;
        self.resolved_root = Some(root);
        self.index = RecordingIndex::new(files);
        self.history_projection = None;
        Ok(())
    }

    pub(in crate::features) fn library_root(&self) -> Option<PathBuf> {
        self.resolved_root.clone()
    }

    pub(in crate::features) fn mark_library_dirty(&mut self) {
        self.library_dirty = true;
    }

    pub(in crate::features) fn set_history_include_input(&self, enabled: bool) {
        self.pipeline.set_history_include_input(enabled);
    }

    pub(in crate::features) fn take_shutdown(
        &mut self,
    ) -> Option<impl FnOnce() -> Vec<String> + Send + 'static> {
        if let Some(handle) = self.scan_cancel.take() {
            handle.cancel();
        }
        self.playbacks.clear();
        self.pipeline.take_shutdown()
    }

    pub(in crate::features) fn cleanup_writer_session(&self, session_id: &str) {
        self.pipeline.cleanup_session(session_id.to_string());
    }

    pub(in crate::features) fn stop_playback(&mut self, session_id: &str) {
        self.playbacks.remove(session_id);
    }

    pub(in crate::features) fn write_local_message(
        &self,
        session_id: impl Into<String>,
        text: impl Into<String>,
    ) {
        self.pipeline.writer().write_local_message(session_id, text);
    }

    #[cfg(test)]
    pub(in crate::features) fn write_output(
        &self,
        session_id: impl Into<String>,
        text: impl Into<String>,
    ) {
        self.pipeline.write_output(session_id, text);
    }

    pub(in crate::features) fn write_input(
        &self,
        session_id: impl Into<String>,
        data: impl Into<Vec<u8>>,
    ) {
        self.pipeline.write_input(session_id, data);
    }

    pub(in crate::features) fn resync_input_line(
        &self,
        session_id: impl Into<String>,
        line: String,
    ) {
        self.pipeline.resync_input_line(session_id, line);
    }

    pub(in crate::features) fn write_raw_input(
        &self,
        session_id: impl Into<String>,
        data: impl Into<Vec<u8>>,
    ) {
        self.pipeline.write_raw_input(session_id, data);
    }

    pub(in crate::features) fn take_event_receiver(&mut self) -> Option<RecordingEventReceiver> {
        self.pipeline.take_event_receiver()
    }

    pub(in crate::features) fn cleanup_session(&mut self, session_id: &str) {
        self.stop_playback(session_id);
        self.prompts.remove(session_id);
        self.busy_actions.remove(session_id);
        self.remove_status(session_id);
        self.pipeline.cleanup_session(session_id.to_string());
    }

    pub(in crate::features) fn disconnect_session(&self, session_id: &str) {
        self.pipeline.disconnect_session(session_id.to_string());
    }

    pub(in crate::features) fn rekey_session(&mut self, old_id: &str, new_id: &str) {
        if old_id == new_id {
            return;
        }
        self.prompts.remove(old_id);
        self.prompts.remove(new_id);
        if let Some(action) = self.busy_actions.remove(old_id) {
            self.busy_actions.insert(new_id.to_string(), action);
        }
        self.rekeyed_sessions
            .insert(old_id.to_string(), new_id.to_string());
        self.pipeline
            .rekey_session(old_id.to_string(), new_id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::RecordingFeatureState;

    #[test]
    fn recording_state_owns_runtime_and_session_cleanup_state() {
        let mut recording = RecordingFeatureState::new(1024);
        assert!(recording.begin_action("session-1", "record"));
        assert!(!recording.begin_action("session-1", "save"));

        let _writer = recording.writer();
        recording.cleanup_session("session-1");

        assert_eq!(recording.active_count(), 0);
        assert!(recording.busy_action("session-1").is_none());
    }

    #[test]
    fn sensitive_prompts_are_incremental_and_owned_by_each_session() {
        let mut recording = RecordingFeatureState::new(1024);
        let classify = |text: &str| text.trim() == "Password:" || text.trim() == "OTP:";
        recording.observe_prompt("first", "Pass", classify);
        recording.observe_prompt("first", "word:", classify);
        recording.observe_prompt("second", "shell$ ", classify);
        assert!(recording.input_is_sensitive("first"));
        assert!(!recording.input_is_sensitive("second"));
        recording.observe_prompt("first", "*", classify);
        assert!(recording.input_is_sensitive("first"));
        recording.observe_prompt("first", "\nready$ ", classify);
        assert!(!recording.input_is_sensitive("first"));
        recording.observe_prompt("second", "\nOTP:", classify);
        assert!(recording.input_is_sensitive("second"));
        recording.cleanup_session("second");
        assert!(!recording.input_is_sensitive("second"));
    }

    #[test]
    fn stopping_with_the_same_path_restores_history_without_another_scan() {
        use nyaterm_recording::library::RecordingLibrary;
        use nyaterm_recording::recording::{RecordingMode, RecordingStatus, RecordingStatusState};
        use std::sync::Arc;

        let dir = nyaterm_core::test_support::TestTempDir::new("nyaterm-recording-history");
        std::fs::create_dir_all(dir.path()).unwrap();
        let path = dir.join("session.cast");
        std::fs::write(&path, r#"{"version":2,"width":80,"height":24}"#).unwrap();
        let files = RecordingLibrary::new(dir.path())
            .scan_incremental(&[], &Default::default(), || false, |_| {})
            .unwrap();
        let mut state = RecordingFeatureState::new(1024);
        let generation = state.begin_library_scan(dir.path().into()).unwrap();
        state
            .finish_library_scan(generation, Ok((dir.path().into(), files)))
            .unwrap();
        let original = state.visible_history("");
        assert_eq!(original.len(), 1);
        assert!(Arc::ptr_eq(&original, state.index().files()));
        let mut status = RecordingStatus {
            session_id: "recording".into(),
            file_path: Some(path),
            input_file_path: None,
            started_at: None,
            last_error: None,
            mode: RecordingMode::Asciicast,
            state: RecordingStatusState::Recording,
            include_input: false,
            written_bytes: 0,
            queued_bytes: 0,
            dropped_bytes: 0,
        };
        state.apply_status(status.clone());
        let hidden = state.visible_history("");
        assert!(hidden.is_empty());
        status.written_bytes = 42;
        state.apply_status(status.clone());
        assert!(Arc::ptr_eq(&hidden, &state.visible_history("")));
        status.state = RecordingStatusState::Stopping;
        state.apply_status(status);
        assert!(Arc::ptr_eq(&original, &state.visible_history("")));
    }

    #[test]
    fn reconnect_moves_busy_action_once() {
        let mut recording = RecordingFeatureState::new(1024);
        assert!(recording.begin_action("s1", "record"));
        recording.rekey_session("s1", "s2");
        assert_eq!(recording.busy_action("s2"), Some("record"));
        assert!(recording.busy_action("s1").is_none());
    }
}
