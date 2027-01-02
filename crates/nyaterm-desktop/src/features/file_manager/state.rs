use std::collections::HashMap;

use gpui::{Entity, Task};

use super::pane::PaneId;
use super::workspace::FileManagerWorkspace;
use crate::models::NavItem;

#[derive(Default)]
pub(super) struct InitialListingWatch {
    pub(super) checks: u16,
    pub(super) task: Option<Task<()>>,
}

#[derive(Clone)]
pub(in crate::features) struct FileManagerSidebarRestore {
    pub left_open: bool,
    pub left_item: Option<NavItem>,
    pub left_collapsed: bool,
    pub right_open: bool,
    pub right_item: Option<NavItem>,
    pub right_collapsed: bool,
}

#[derive(Default)]
pub(in crate::features) struct FileManagerFeatureState {
    workspaces: HashMap<String, Entity<FileManagerWorkspace>>,
    pub(super) sftp_workspaces: HashMap<String, Entity<FileManagerWorkspace>>,
    /// Reload attempts spent on a pane whose first listing never completed.
    /// Keyed by `"{manager_id}/{pane}"`.
    pub(super) initial_reloads: HashMap<String, u8>,
    /// Each session owns its check budget and at most one cancellable timer.
    pub(super) initial_listing_watches: HashMap<String, InitialListingWatch>,
    /// When the first listing of a pane was requested, keyed by
    /// `"{manager_id}/{pane}"`, so the wait that ends on screen can be measured
    /// instead of guessed at.
    pub(super) initial_listing_started: HashMap<String, std::time::Instant>,
    next_id: u64,
    sidebar_restore: Option<FileManagerSidebarRestore>,
    sidebar_restore_suppressed: bool,
}

impl FileManagerFeatureState {
    /// Forget the watch kept on a file-only session's first listing.
    ///
    /// The watch is keyed by session id and a session id can be reused — a
    /// reconnect keeps it, a reopened connection copies the workspace — so a key
    /// left behind would make the next attempt believe a check is already
    /// scheduled and never re-check at all. The retry budget is deliberately not
    /// touched here: it belongs to the retry ladder and must only be cleared when
    /// a backend is replaced.
    pub(in crate::features) fn forget_initial_listing(&mut self, session_id: &str) {
        // Dropping the owned task also cancels a timer that has not fired yet.
        self.initial_listing_watches.remove(session_id);
    }

    pub(super) fn start_initial_listing(&mut self, manager_id: &str, pane: PaneId, unlisted: bool) {
        if !unlisted {
            return;
        }
        let key = format!("{manager_id}/{}", pane.as_str());
        if let std::collections::hash_map::Entry::Vacant(entry) =
            self.initial_listing_started.entry(key)
        {
            entry.insert(std::time::Instant::now());
            tracing::info!(
                stage = "file_manager_first_listing",
                manager_id,
                pane = pane.as_str(),
                "requested the first listing"
            );
        }
    }

    pub(super) fn finish_initial_listing(&mut self, manager_id: &str, pane: PaneId) {
        let key = format!("{manager_id}/{}", pane.as_str());
        let retries = self.initial_reloads.remove(&key).unwrap_or(0);
        if let Some(started) = self.initial_listing_started.remove(&key) {
            tracing::info!(
                stage = "file_manager_first_listing",
                manager_id,
                pane = pane.as_str(),
                elapsed_ms = started.elapsed().as_millis() as u64,
                retries,
                "the first listing is on screen"
            );
        }
    }

    pub(super) fn forget_initial_listing_pane(&mut self, manager_id: &str, pane: PaneId) {
        let key = format!("{manager_id}/{}", pane.as_str());
        self.initial_reloads.remove(&key);
        self.initial_listing_started.remove(&key);
    }

    /// The same for a file manager workspace that is going away entirely.
    pub(in crate::features) fn forget_initial_listing_manager(&mut self, manager_id: &str) {
        if let Some(session_id) = manager_id.strip_prefix("sftp-") {
            self.forget_initial_listing(session_id);
        }
        let prefix = format!("{manager_id}/");
        self.initial_reloads
            .retain(|key, _| !key.starts_with(&prefix));
        self.initial_listing_started
            .retain(|key, _| !key.starts_with(&prefix));
    }

    pub(in crate::features) fn workspace(&self, id: &str) -> Option<Entity<FileManagerWorkspace>> {
        self.workspaces
            .get(id)
            .or_else(|| self.sftp_workspaces.get(id.strip_prefix("sftp-")?))
            .cloned()
    }

    pub(in crate::features) fn workspaces(
        &self,
    ) -> impl Iterator<Item = (&String, &Entity<FileManagerWorkspace>)> {
        self.workspaces.iter()
    }

    pub(in crate::features) fn all_workspaces(
        &self,
    ) -> impl Iterator<Item = Entity<FileManagerWorkspace>> + '_ {
        self.workspaces
            .values()
            .chain(self.sftp_workspaces.values())
            .cloned()
    }

    pub(in crate::features) fn take_embedded(
        &mut self,
        id: &str,
    ) -> Option<Entity<FileManagerWorkspace>> {
        self.forget_initial_listing_manager(&format!("sftp-{id}"));
        self.sftp_workspaces.remove(id)
    }

    pub(in crate::features) fn remove_sftp_session(&mut self, id: &str) {
        self.forget_initial_listing_manager(&format!("sftp-{id}"));
        self.sftp_workspaces.remove(id);
    }
    pub(in crate::features) fn insert_android(
        &mut self,
        id: String,
        workspace: Entity<FileManagerWorkspace>,
    ) {
        self.sftp_workspaces.insert(id, workspace);
    }

    pub(in crate::features) fn active_id(&self) -> Option<&str> {
        self.workspaces.keys().next().map(String::as_str)
    }

    pub(in crate::features) fn insert(
        &mut self,
        id: String,
        workspace: Entity<FileManagerWorkspace>,
    ) {
        self.workspaces.insert(id, workspace);
    }

    pub(in crate::features) fn remove(&mut self, id: &str) -> Option<Entity<FileManagerWorkspace>> {
        self.forget_initial_listing_manager(id);
        self.workspaces.remove(id)
    }

    pub(in crate::features) fn next_id(&mut self) -> String {
        self.next_id = self.next_id.saturating_add(1);
        format!("fm-{}", self.next_id)
    }

    pub(in crate::features) fn references_session(
        &self,
        session_id: &str,
        cx: &AppContext,
    ) -> bool {
        self.workspaces
            .values()
            .any(|workspace| workspace.read(cx).references_session(session_id))
    }

    pub(in crate::features) fn replace_session_id(
        &mut self,
        old_id: &str,
        new_id: &str,
        cx: &mut AppContext,
    ) {
        // The driver is keyed by manager id, so a reused id must not inherit the
        // bookkeeping of the session that used it before.
        self.forget_initial_listing_manager(&format!("sftp-{old_id}"));
        self.forget_initial_listing_manager(&format!("sftp-{new_id}"));
        if let Some(workspace) = self.sftp_workspaces.remove(old_id) {
            self.sftp_workspaces.insert(new_id.to_string(), workspace);
        }
        for workspace in self
            .workspaces
            .values()
            .chain(self.sftp_workspaces.values())
        {
            workspace.update(cx, |workspace, cx| {
                workspace.replace_session_id(old_id, new_id);
                if workspace.id == format!("sftp-{old_id}") {
                    workspace.id = format!("sftp-{new_id}");
                }
                cx.notify();
            });
        }
    }

    pub(in crate::features) fn set_sidebar_restore(&mut self, restore: FileManagerSidebarRestore) {
        if self.sidebar_restore.is_none() {
            self.sidebar_restore = Some(restore);
        }
        self.sidebar_restore_suppressed = false;
    }

    pub(in crate::features) fn take_sidebar_restore(
        &mut self,
    ) -> Option<FileManagerSidebarRestore> {
        if self.sidebar_restore_suppressed {
            self.sidebar_restore = None;
            return None;
        }
        self.sidebar_restore.take()
    }

    pub(in crate::features) fn suppress_sidebar_restore(&mut self) {
        self.sidebar_restore_suppressed = true;
        self.sidebar_restore = None;
    }

    pub(in crate::features) fn sidebar_restore_pending(&self) -> bool {
        self.sidebar_restore.is_some() && !self.sidebar_restore_suppressed
    }
}

type AppContext = gpui::App;
