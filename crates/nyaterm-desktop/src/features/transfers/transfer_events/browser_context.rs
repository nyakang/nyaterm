use crate::features::NyaTermApp;
use crate::features::transfers::state::TransferFeatureState;
use nyaterm_files::sftp::SftpFileEntry;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct TransferBrowserEventSnapshot {
    remote_path: String,
    browser_path: String,
    raw_path_token: Option<String>,
    list_scroll: gpui::UniformListScrollHandle,
    horizontal_scroll: gpui::ScrollHandle,
    home_dir: String,
    home_dir_pending: bool,
    entries: Arc<Vec<SftpFileEntry>>,
    loading: bool,
    error: Option<String>,
    status: String,
    history: VecDeque<String>,
    history_index: usize,
    visited_history: VecDeque<String>,
    selected_path: Option<String>,
    selected_paths: HashSet<String>,
}

/// Save/restore of everything a browser event may rewind.
///
/// Taking `&TransferFeatureState` rather than `&NyaTermApp` means a snapshot
/// can only capture and replay transfer state, which is what the callers
/// intend. The captured fields are unchanged.
impl TransferFeatureState {
    pub(super) fn browser_event_snapshot(&self) -> TransferBrowserEventSnapshot {
        TransferBrowserEventSnapshot {
            remote_path: self.remote_path().to_string(),
            browser_path: self.browser.path.clone(),
            raw_path_token: self.browser.raw_path_token.clone(),
            list_scroll: self.browser.list_scroll.clone(),
            horizontal_scroll: self.browser.horizontal_scroll.clone(),
            home_dir: self.browser.home_dir.clone(),
            home_dir_pending: self.browser.home_dir_pending,
            entries: self.browser.entries.clone(),
            loading: self.browser.loading,
            error: self.browser.error.clone(),
            status: self.browser.status.clone(),
            history: self.browser.history.clone(),
            history_index: self.browser.history_index,
            visited_history: self.browser.visited_history.clone(),
            selected_path: self.browser.selected_remote_path.clone(),
            selected_paths: self.browser.selected_remote_paths.clone(),
        }
    }

    pub(super) fn restore_browser_event_snapshot(
        &mut self,
        snapshot: TransferBrowserEventSnapshot,
    ) {
        self.set_remote_path(snapshot.remote_path);
        self.browser.path = snapshot.browser_path;
        self.browser.raw_path_token = snapshot.raw_path_token;
        self.browser.list_scroll = snapshot.list_scroll;
        self.browser.horizontal_scroll = snapshot.horizontal_scroll;
        self.browser.home_dir = snapshot.home_dir;
        self.browser.home_dir_pending = snapshot.home_dir_pending;
        self.browser.entries = snapshot.entries;
        self.browser.loading = snapshot.loading;
        self.browser.error = snapshot.error;
        self.browser.status = snapshot.status;
        self.browser.history = snapshot.history;
        self.browser.history_index = snapshot.history_index;
        self.browser.visited_history = snapshot.visited_history;
        self.browser.selected_remote_path = snapshot.selected_path;
        self.browser.selected_remote_paths = snapshot.selected_paths;
    }
}

impl NyaTermApp {
    /// Picker results belong to their captured session even after a tab switch.
    pub(in crate::features::transfers) fn with_transfer_browser_session(
        &mut self,
        session_id: Option<&str>,
        apply: impl FnOnce(&mut Self),
    ) {
        let inactive = session_id.filter(|id| self.session.active_id() != Some(*id));
        let snapshot = inactive.map(|id| {
            let snapshot = self.transfer.browser_event_snapshot();
            self.load_transfer_browser_event_session(id);
            snapshot
        });
        apply(self);
        if let (Some(id), Some(snapshot)) = (inactive, snapshot) {
            self.cache_transfer_browser_session(id);
            self.transfer.restore_browser_event_snapshot(snapshot);
        }
    }

    pub(super) fn load_transfer_browser_event_session(&mut self, session_id: &str) {
        self.validate_android_browser_cache(session_id);
        let Some(cache) = self.transfer.browser.session_cache.get(session_id).cloned() else {
            let path = self
                .android_file_initial_directory(session_id)
                .unwrap_or_else(|| ".".into());
            self.transfer.set_remote_path(path.clone());
            self.transfer.browser.path = path;
            self.transfer.browser.raw_path_token = None;
            self.transfer.browser.home_dir = self
                .android_file_initial_directory(session_id)
                .unwrap_or_default();
            self.transfer.browser.home_dir_pending = false;
            self.transfer.browser.entries = Arc::new(Vec::new());
            self.transfer.browser.loading = false;
            self.transfer.browser.error = None;
            self.transfer.browser.status.clear();
            self.transfer.browser.history.clear();
            self.transfer.browser.history_index = 0;
            self.transfer.browser.visited_history.clear();
            self.transfer.browser.selected_remote_path = None;
            self.transfer.browser.selected_remote_paths.clear();
            self.transfer.browser.path_menu = None;
            return;
        };

        self.transfer.set_remote_path(cache.current_path.clone());
        self.transfer.browser.path = cache.current_path;
        self.transfer.browser.raw_path_token = cache.current_raw_path_token;
        self.transfer.browser.home_dir = cache.home_dir;
        self.transfer.browser.home_dir_pending = false;
        self.transfer.browser.entries = cache.entries;
        self.transfer.browser.loading = false;
        self.transfer.browser.error = None;
        self.transfer.browser.status.clear();
        self.transfer.browser.history = cache.history;
        self.transfer.browser.history_index = cache.history_index;
        self.transfer.browser.visited_history = cache.visited_history;
        self.transfer.browser.selected_remote_path = None;
        self.transfer.browser.selected_remote_paths.clear();
        self.transfer.browser.path_menu = None;
    }
}
