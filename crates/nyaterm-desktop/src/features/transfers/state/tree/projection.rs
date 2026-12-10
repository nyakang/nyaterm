//! Sendable tree input; GPUI scroll and selection ownership stays in TreeSession.
use super::{TransferTreeRow, TreeSession, key};
use crate::features::transfers::state::TransferFeatureState;
use gpui::{UniformListScrollHandle, point, px};
use nyaterm_files::file_browser::{FileBrowserBackendKind, listing::natural_compare};
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry, SftpFileType};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

struct Node {
    entries: Option<Arc<Vec<SftpFileEntry>>>,
    loading: bool,
    error: Option<String>,
}

pub(super) struct TreeProjectionInput {
    root: Option<RemoteFilePath>,
    backend: Option<FileBrowserBackendKind>,
    nodes: HashMap<String, Node>,
    expanded: HashSet<String>,
    show_hidden: bool,
}

impl TreeSession {
    pub(super) fn projection_input(&self, show_hidden: bool) -> TreeProjectionInput {
        TreeProjectionInput {
            root: self.root.clone(),
            backend: self.backend,
            expanded: self.expanded.clone(),
            show_hidden,
            nodes: self
                .nodes
                .iter()
                .map(|(key, node)| {
                    (
                        key.clone(),
                        Node {
                            entries: node.preview.as_ref().or(node.entries.as_ref()).cloned(),
                            loading: node.pending.is_some(),
                            error: node.error.clone(),
                        },
                    )
                })
                .collect(),
        }
    }
}

impl TreeProjectionInput {
    pub(super) fn build(self) -> Arc<[TransferTreeRow]> {
        let mut rows = Vec::new();
        if let Some(root) = &self.root {
            self.append(root, None, 0, &mut HashSet::new(), &mut rows);
        }
        rows.into()
    }
    fn append(
        &self,
        path: &RemoteFilePath,
        entry: Option<&SftpFileEntry>,
        depth: usize,
        visited: &mut HashSet<String>,
        rows: &mut Vec<TransferTreeRow>,
    ) {
        let Some(backend) = self.backend else { return };
        let id = key(backend, path);
        if depth >= 64 || !visited.insert(id.clone()) {
            return;
        }
        let node = self.nodes.get(&id);
        let root = entry.is_none();
        let directory = entry.is_none_or(SftpFileEntry::is_directory);
        let expandable =
            root || entry.is_some_and(|entry| entry.file_type == SftpFileType::Directory);
        let expanded = expandable && self.expanded.contains(&id);
        rows.push(TransferTreeRow {
            key: id,
            path: path.clone(),
            label: entry
                .map(|entry| entry.name.clone())
                .unwrap_or_else(|| path.display_path.clone()),
            depth,
            directory,
            expandable,
            root,
            expanded,
            loading: node.is_some_and(|node| node.loading),
            error: node.and_then(|node| node.error.clone()),
            entry: entry.cloned(),
        });
        if expanded && let Some(entries) = node.and_then(|node| node.entries.as_ref()) {
            let mut sorted: Vec<_> = entries
                .iter()
                .filter(|entry| {
                    entry.name != "."
                        && entry.name != ".."
                        && (self.show_hidden || !entry.name.starts_with('.'))
                })
                .collect();
            sorted.sort_by(|left, right| {
                right
                    .is_directory()
                    .cmp(&left.is_directory())
                    .then_with(|| natural_compare(&left.name, &right.name))
            });
            for entry in sorted {
                self.append(&entry.remote_path(), Some(entry), depth + 1, visited, rows);
            }
        }
    }
}

impl TransferFeatureState {
    pub(in crate::features) fn request_tree_projection(
        &mut self,
        session: &str,
        hidden: bool,
    ) -> Option<(
        String,
        u64,
        impl FnOnce() -> Arc<[TransferTreeRow]> + Send + 'static,
    )> {
        let state = self.tree.sessions.get_mut(session)?;
        if state.projection_size() < 2000
            || (!state.dirty && state.show_hidden == hidden)
            || state.projection_pending.is_some()
        {
            return None;
        }
        let revision = state.projection_revision;
        state.projection_pending = Some((revision, hidden));
        let input = state.projection_input(hidden);
        Some((session.to_string(), revision, move || input.build()))
    }

    pub(in crate::features) fn finish_tree_projection(
        &mut self,
        session: &str,
        revision: u64,
        hidden: bool,
        current_hidden: bool,
        rows: Arc<[TransferTreeRow]>,
    ) -> bool {
        let Some(state) = self.tree.sessions.get_mut(session) else {
            return false;
        };
        if state.projection_pending != Some((revision, hidden)) {
            return false;
        }
        state.projection_pending = None;
        if state.projection_revision != revision || hidden != current_hidden {
            return true;
        }
        state.apply_projected_rows(rows, hidden);
        true
    }
}

pub(super) fn preserve_anchor(
    scroll: &UniformListScrollHandle,
    old: &[TransferTreeRow],
    new: &[TransferTreeRow],
) {
    let state = scroll.0.borrow();
    if state.deferred_scroll_to_item.is_some() {
        return;
    }
    let Some(size) = state.last_item_size else {
        return;
    };
    let height = f32::from(size.item.height);
    let offset = state.base_handle.offset();
    if height <= 0. || offset.y >= px(0.) {
        return;
    }
    let index = (-f32::from(offset.y) / height).floor() as usize;
    let Some(row) = old.get(index) else { return };
    if let Some(next) = new.iter().position(|entry| entry.key == row.key) {
        state.base_handle.set_offset(point(
            offset.x,
            offset.y - px((next as f32 - index as f32) * height),
        ));
    }
}
