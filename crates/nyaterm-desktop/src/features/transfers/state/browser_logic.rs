//! Memoized browser listings and navigation history owned by desktop.
use nyaterm_files::file_browser::listing::{
    FileBrowserSortColumn, FileBrowserSortDirection, compare_entries, entry_is_visible,
};
use nyaterm_files::sftp::SftpFileEntry;
use std::collections::VecDeque;
use std::sync::Arc;

/// What the filtered, sorted listing is derived from.
///
/// `entries` is the address of the listing `Arc`, which is an exact signal because
/// every write to that field replaces the vector whole. The rest are small values,
/// so the whole comparison costs a pointer compare, one short string compare and
/// three enum compares -- cheap on every flush, and impossible for a new mutator to
/// forget, because there is no counter to bump.
#[derive(Clone)]
pub(in crate::features) struct BrowserFilterKey {
    entries: Arc<Vec<SftpFileEntry>>,
    query: String,
    show_hidden: bool,
    sort_column: FileBrowserSortColumn,
    sort_direction: FileBrowserSortDirection,
}

impl PartialEq for BrowserFilterKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entries, &other.entries)
            && self.query == other.query
            && self.show_hidden == other.show_hidden
            && self.sort_column == other.sort_column
            && self.sort_direction == other.sort_direction
    }
}

impl BrowserFilterKey {
    pub(in crate::features) fn new(
        entries: &Arc<Vec<SftpFileEntry>>,
        search: &str,
        show_hidden: bool,
        sort_column: FileBrowserSortColumn,
        sort_direction: FileBrowserSortDirection,
    ) -> Self {
        Self {
            entries: entries.clone(),
            query: search.trim().to_lowercase(),
            show_hidden,
            sort_column,
            sort_direction,
        }
    }
}

/// The memo. Holds the key it was built for and the listing it produced.
#[derive(Default)]
pub(in crate::features) struct BrowserFilterCache {
    pending: Option<BrowserFilterKey>,
    key: Option<BrowserFilterKey>,
    entries: Option<Arc<[SftpFileEntry]>>,
    /// How many times the filter and sort actually ran.
    ///
    /// A coalesced progress batch changes job byte counts and nothing this listing
    /// is derived from, so it must leave this alone. Counting the recomputes is the
    /// only way to show that rather than assert it.
    #[cfg(test)]
    recomputes: usize,
}

impl BrowserFilterCache {
    pub(in crate::features) fn is_ready(&self, key: &BrowserFilterKey) -> bool {
        self.key.as_ref() == Some(key)
    }

    pub(in crate::features) fn entries_with_scroll(
        &mut self,
        key: BrowserFilterKey,
        entries: &Arc<Vec<SftpFileEntry>>,
        scroll: &gpui::UniformListScrollHandle,
        prefix: usize,
    ) -> Arc<[SftpFileEntry]> {
        let previous = self.entries.clone();
        let next = self.entries(key, entries);
        if let Some(previous) = previous
            && !Arc::ptr_eq(&previous, &next)
        {
            preserve_browser_anchor(scroll, &previous, &next, prefix);
        }
        next
    }
    pub(in crate::features) fn request(
        &mut self,
        key: BrowserFilterKey,
        entries: &Arc<Vec<SftpFileEntry>>,
    ) -> Option<(BrowserFilterKey, Arc<Vec<SftpFileEntry>>)> {
        if entries.len() < 2000 || self.key.as_ref() == Some(&key) || self.pending.is_some() {
            return None;
        }
        self.pending = Some(key.clone());
        Some((key, entries.clone()))
    }

    // Release the sole worker slot even when its query/listing was superseded.
    // The next flush schedules the newest input, without accumulating sort jobs.
    pub(in crate::features) fn discard_pending(&mut self, key: &BrowserFilterKey) -> bool {
        if self.pending.as_ref() != Some(key) {
            return false;
        }
        self.pending = None;
        true
    }

    pub(in crate::features) fn project(
        key: &BrowserFilterKey,
        entries: &[SftpFileEntry],
    ) -> Arc<[SftpFileEntry]> {
        let mut visible: Vec<_> = entries
            .iter()
            .filter(|entry| entry_is_visible(entry, &key.query, key.show_hidden))
            .cloned()
            .collect();
        visible.sort_by(|left, right| {
            compare_entries(left, right, key.sort_column, key.sort_direction)
        });
        visible.into()
    }

    pub(in crate::features) fn finish(
        &mut self,
        key: BrowserFilterKey,
        entries: Arc<[SftpFileEntry]>,
        scroll: &gpui::UniformListScrollHandle,
        prefix: usize,
    ) -> bool {
        if self.pending.as_ref() != Some(&key) {
            return false;
        }
        if let Some(previous) = &self.entries {
            preserve_browser_anchor(scroll, previous, &entries, prefix);
        }
        self.pending = None;
        self.key = Some(key);
        self.entries = Some(entries);
        #[cfg(test)]
        {
            self.recomputes += 1;
        }
        true
    }
    /// The listing for `key`, filtering and sorting only if the memo has nothing.
    pub(in crate::features) fn entries(
        &mut self,
        key: BrowserFilterKey,
        entries: &Arc<Vec<SftpFileEntry>>,
    ) -> Arc<[SftpFileEntry]> {
        if self.key.as_ref() == Some(&key)
            && let Some(cached) = self.entries.as_ref()
        {
            return cached.clone();
        }

        if entries.len() >= 2000 {
            return self.entries.clone().unwrap_or_default();
        }

        let mut visible = entries
            .iter()
            .filter(|entry| entry_is_visible(entry, &key.query, key.show_hidden))
            .cloned()
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| {
            compare_entries(left, right, key.sort_column, key.sort_direction)
        });
        let visible: Arc<[SftpFileEntry]> = visible.into();
        self.key = Some(key);
        self.entries = Some(visible.clone());
        #[cfg(test)]
        {
            self.recomputes += 1;
        }
        visible
    }

    #[cfg(test)]
    pub(in crate::features) fn recomputes(&self) -> usize {
        self.recomputes
    }
}

fn preserve_browser_anchor(
    scroll: &gpui::UniformListScrollHandle,
    old: &[SftpFileEntry],
    new: &[SftpFileEntry],
    prefix: usize,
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
    if height <= 0. || offset.y >= gpui::px(0.) {
        return;
    }
    let index = (-f32::from(offset.y) / height).floor() as usize;
    let Some(entry) = index.checked_sub(prefix).and_then(|index| old.get(index)) else {
        return;
    };
    let identity = entry.identity_key();
    if let Some(next) = new
        .iter()
        .position(|entry| entry.matches_identity(&identity))
    {
        state.base_handle.set_offset(gpui::point(
            offset.x,
            offset.y - gpui::px((next as f32 + prefix as f32 - index as f32) * height),
        ));
    }
}

/// Shared back/forward history used by the sidebar browser and file-manager panes.
pub(in crate::features) fn record_browser_history(
    history: &mut VecDeque<String>,
    history_index: &mut usize,
    path: &str,
) -> bool {
    if history.get(*history_index).map(String::as_str) == Some(path) {
        return false;
    }
    if !history.is_empty() {
        let current_index = (*history_index).min(history.len() - 1);
        history.drain(..current_index);
    }
    history.push_front(path.to_string());
    *history_index = 0;
    true
}

#[cfg(test)]
mod tests {
    use super::{BrowserFilterCache, BrowserFilterKey};
    use nyaterm_files::file_browser::listing::{FileBrowserSortColumn, FileBrowserSortDirection};
    use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
    use std::sync::Arc;
    fn entry(name: &str, file_type: SftpFileType, target_is_directory: bool) -> SftpFileEntry {
        SftpFileEntry {
            mtp_object: None,
            name: name.to_string(),
            path: name.to_string(),
            file_type,
            size: None,
            permissions: None,
            owner: String::new(),
            group: String::new(),
            modified_at: None,
            raw_path_token: None,
            symlink_target_is_directory: target_is_directory,
        }
    }

    const COLUMNS: [FileBrowserSortColumn; 6] = [
        FileBrowserSortColumn::Name,
        FileBrowserSortColumn::Size,
        FileBrowserSortColumn::Modified,
        FileBrowserSortColumn::Permissions,
        FileBrowserSortColumn::Owner,
        FileBrowserSortColumn::Group,
    ];
    const DIRECTIONS: [FileBrowserSortDirection; 2] = [
        FileBrowserSortDirection::Ascending,
        FileBrowserSortDirection::Descending,
    ];
    const KINDS: [(SftpFileType, bool); 5] = [
        (SftpFileType::Directory, false),
        (SftpFileType::Symlink, true),
        (SftpFileType::Symlink, false),
        (SftpFileType::File, false),
        (SftpFileType::Other, false),
    ];

    #[test]
    fn browser_cache_sorts_large_mixed_listings_and_reuses_each_result() {
        let entries = Arc::new(
            (0..128)
                .map(|offset| {
                    let index = (offset * 73) % 128;
                    let (file_type, directory_link) = KINDS[index % KINDS.len()];
                    let mut item = entry(&format!("entry{index}"), file_type, directory_link);
                    item.size = Some(index as u64);
                    item.modified_at = Some(index as u32);
                    item.permissions = Some(index as u32);
                    item.owner = format!("owner{index}");
                    item.group = format!("group{index}");
                    item
                })
                .collect::<Vec<_>>(),
        );
        let mut cache = BrowserFilterCache::default();
        let mut recomputes = 0;
        for column in COLUMNS {
            for direction in DIRECTIONS {
                let key = BrowserFilterKey::new(&entries, "", true, column, direction);
                let sorted = cache.entries(key.clone(), &entries);
                let mut expected = Vec::new();
                for directory in [true, false] {
                    let mut indices: Vec<_> = (0..128)
                        .filter(|index| (*index % KINDS.len() < 2) == directory)
                        .collect();
                    if direction == FileBrowserSortDirection::Descending {
                        indices.reverse();
                    }
                    expected.extend(indices.into_iter().map(|index| format!("entry{index}")));
                }
                assert_eq!(
                    sorted.iter().map(|item| &item.name).collect::<Vec<_>>(),
                    expected.iter().collect::<Vec<_>>(),
                    "{column:?}, {direction:?}",
                );
                recomputes += 1;
                assert_eq!(cache.recomputes(), recomputes);
                assert!(Arc::ptr_eq(&sorted, &cache.entries(key, &entries)));
                assert_eq!(cache.recomputes(), recomputes);
            }
        }
    }
}
