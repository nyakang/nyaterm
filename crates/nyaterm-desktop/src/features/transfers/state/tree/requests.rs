//! Bounded tree listings, with remaining demand retained in session state.

use super::super::TransferFeatureState;
use super::{TransferTreeState, TreeSession, key};
use crate::blocking_jobs::JobHandle;
use nyaterm_files::file_browser::{FileBrowserBackendKind, file_browser_parent};
use nyaterm_files::sftp::RemoteFilePath;

pub(super) struct TreeListingRequest {
    session: String,
    backend: FileBrowserBackendKind,
    path: RemoteFilePath,
    generation: u64,
    job_id: String,
    handle: Option<JobHandle>,
    cancellation: Option<tokio_util::sync::CancellationToken>,
}

impl TreeSession {
    fn is_expanded_visible(&self, id: &str) -> bool {
        let (Some(backend), Some(root), Some(node)) =
            (self.backend, &self.root, self.nodes.get(id))
        else {
            return false;
        };
        if !self.expanded.contains(id) {
            return false;
        }
        let root_key = key(backend, root);
        let mut path = node.path.clone();
        // Check only this path's ancestry; do not rebuild/sort the entire visible tree.
        for _ in 0..64 {
            let id = key(backend, &path);
            if id == root_key {
                return true;
            }
            let parent = match backend {
                FileBrowserBackendKind::Remote
                | FileBrowserBackendKind::Mtp
                | FileBrowserBackendKind::Adb => match path.parent() {
                    Ok(parent) => parent,
                    Err(_) => return false,
                },
                FileBrowserBackendKind::Local => {
                    RemoteFilePath::new(file_browser_parent(backend, &path.display_path))
                }
            };
            let parent_key = key(backend, &parent);
            if id == parent_key
                || !self.expanded.contains(&parent_key)
                || !self
                    .nodes
                    .get(&parent_key)
                    .and_then(|node| node.preview.as_ref().or(node.entries.as_ref()))
                    .is_some_and(|entries| {
                        entries
                            .iter()
                            .any(|entry| key(backend, &entry.remote_path()) == id)
                    })
            {
                return false;
            }
            path = parent;
        }
        false
    }

    fn wants_listing(&self, id: &str) -> bool {
        self.reveal_chain.iter().any(|ancestor| ancestor == id)
            || (self.manual_requests.iter().any(|pending| pending == id)
                && self.is_expanded_visible(id))
    }
}

impl TransferTreeState {
    pub(super) fn cancel_obsolete_listing(&mut self) {
        let obsolete: Vec<_> = self
            .listing
            .iter()
            .filter(|request| {
                !self.sessions.get(&request.session).is_some_and(|state| {
                    state.backend == Some(request.backend)
                        && state.wants_listing(&key(request.backend, &request.path))
                })
            })
            .map(|request| request.job_id.clone())
            .collect();
        for id in obsolete {
            self.cancel_listing(&id);
        }
    }

    fn cancel_listing(&mut self, id: &str) {
        let Some(request) = self.listing.iter_mut().find(|request| request.job_id == id) else {
            return;
        };
        if let Some(handle) = &request.handle {
            handle.cancel();
        }
        if let Some(cancel) = &request.cancellation {
            cancel.cancel();
        }
        if let Some(state) = self.sessions.get_mut(&request.session)
            && let Some(node) = state.nodes.get_mut(&key(request.backend, &request.path))
            && node.pending == Some(request.generation)
        {
            node.pending = None;
            // Partial listings cannot become reusable tree caches after cancellation.
            node.preview = None;
            state.mark_dirty();
        }
    }

    pub(super) fn cancel_session_requests(&mut self, session: &str) {
        let ids: Vec<_> = self
            .listing
            .iter()
            .filter(|r| r.session == session)
            .map(|r| r.job_id.clone())
            .collect();
        for id in ids {
            self.cancel_listing(&id);
        }
        if let Some(state) = self.sessions.get_mut(session) {
            state.scroll_to_selection = false;
        }
    }

    pub(super) fn next_listing_path(
        &mut self,
        session: &str,
        navigation_path: Option<&RemoteFilePath>,
    ) -> Option<RemoteFilePath> {
        self.cancel_obsolete_listing();
        if self.listing.len() >= 2 {
            return None;
        }
        let state = self.sessions.get(session)?;
        let backend = state.backend?;
        let excluded = navigation_path.map(|path| key(backend, path));
        for id in &state.manual_requests {
            if excluded.as_ref() != Some(id)
                && let Some(node) = state.nodes.get(id)
                && node.entries.is_none()
                && node.pending.is_none()
                && node.error.is_none()
                && state.is_expanded_visible(id)
            {
                return Some(node.path.clone());
            }
        }
        for id in &state.reveal_chain {
            let node = state.nodes.get(id)?;
            // An ancestor error blocks descendants until another explicit reveal or retry.
            if node.error.is_some() || node.pending.is_some() {
                return None;
            }
            if node.entries.is_none() && excluded.as_ref() != Some(id) {
                return Some(node.path.clone());
            }
        }
        None
    }

    pub(super) fn track_listing(
        &mut self,
        session: String,
        backend: FileBrowserBackendKind,
        path: RemoteFilePath,
        generation: u64,
        job_id: String,
    ) {
        assert!(self.listing.len() < 2, "bounded tree listings");
        self.listing.push(TreeListingRequest {
            session,
            backend,
            path,
            generation,
            job_id,
            handle: None,
            cancellation: None,
        });
    }

    pub(super) fn bind_listing_handle(&mut self, handle: Option<JobHandle>) {
        if let Some(request) = self.listing.last_mut() {
            request.handle = handle;
        }
    }

    pub(super) fn finish_listing(&mut self, job_id: &str) -> bool {
        if let Some(index) = self
            .listing
            .iter()
            .position(|request| request.job_id == job_id)
        {
            self.listing.remove(index);
            return true;
        }
        false
    }

    pub(super) fn discard_listing(&mut self, job_id: &str) -> bool {
        self.cancel_listing(job_id);
        self.finish_listing(job_id)
    }
}

impl TransferFeatureState {
    pub(in crate::features) fn bind_tree_listing_cancellation(
        &mut self,
        job_id: &str,
        cancel: tokio_util::sync::CancellationToken,
    ) {
        if let Some(request) = self
            .tree
            .listing
            .iter_mut()
            .find(|request| request.job_id == job_id)
        {
            request.cancellation = Some(cancel);
        }
    }

    pub(in crate::features) fn preview_tree_listing(
        &mut self,
        session: &str,
        path: &RemoteFilePath,
        generation: u64,
        entries: std::sync::Arc<Vec<nyaterm_files::sftp::SftpFileEntry>>,
    ) {
        let Some(state) = self.tree.sessions.get_mut(session) else {
            return;
        };
        let Some(backend) = state.backend else { return };
        let id = key(backend, path);
        if !state
            .nodes
            .get(&id)
            .is_some_and(|node| node.pending == Some(generation))
        {
            return;
        }
        for entry in entries.iter().filter(|entry| entry.is_directory()) {
            let path = entry.remote_path();
            state
                .nodes
                .entry(key(backend, &path))
                .or_insert_with(|| super::DirectoryNode::new(path));
        }
        if let Some(node) = state.nodes.get_mut(&id) {
            node.preview = Some(entries);
        }
        state.mark_dirty();
    }

    pub(in crate::features) fn next_tree_listing_path(
        &mut self,
        session: &str,
        navigation_path: Option<&RemoteFilePath>,
        limit: usize,
    ) -> Option<RemoteFilePath> {
        if self.tree.listing.len() >= limit {
            return None;
        }
        self.tree.next_listing_path(session, navigation_path)
    }

    pub(in crate::features) fn track_tree_listing(
        &mut self,
        session: String,
        backend: FileBrowserBackendKind,
        path: RemoteFilePath,
        generation: u64,
        job_id: String,
    ) {
        self.tree
            .track_listing(session, backend, path, generation, job_id);
    }

    pub(in crate::features) fn bind_tree_listing_handle(&mut self, handle: Option<JobHandle>) {
        self.tree.bind_listing_handle(handle);
    }

    pub(in crate::features) fn finish_tree_listing(&mut self, job_id: &str) -> bool {
        self.tree.finish_listing(job_id)
    }

    pub(in crate::features) fn discard_tree_listing(&mut self, job_id: &str) -> bool {
        self.tree.discard_listing(job_id)
    }

    pub(in crate::features) fn cancel_tree_session_requests(&mut self, session: &str) {
        self.tree.cancel_session_requests(session);
    }
}
