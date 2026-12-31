//! Read-only projections of a scan. No filesystem access or writer lifetimes.
use super::{IndexState, IndexedRecording};
use crate::asciicast::AsciicastMetadata;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
pub struct RecordingIndex {
    files: Arc<Vec<Arc<IndexedRecording>>>,
}

impl RecordingIndex {
    pub fn new(files: Vec<Arc<IndexedRecording>>) -> Self {
        Self {
            files: Arc::new(files),
        }
    }

    pub fn files(&self) -> &Arc<Vec<Arc<IndexedRecording>>> {
        &self.files
    }

    /// The caller normalizes the query once for both session and history rows.
    pub fn visible<'a>(
        &self,
        query: &str,
        writing: impl IntoIterator<Item = &'a Path>,
    ) -> Arc<Vec<Arc<IndexedRecording>>> {
        let writing: HashSet<_> = writing.into_iter().collect();
        if query.is_empty() && writing.is_empty() {
            return Arc::clone(&self.files);
        }
        Arc::new(
            self.files
                .iter()
                .filter(|file| {
                    !writing.contains(file.path.as_path())
                        && (query.is_empty() || file.search.contains(query))
                })
                .cloned()
                .collect(),
        )
    }

    pub fn segment_paths(&self, group: &str) -> Option<Vec<PathBuf>> {
        let mut parts = self
            .files
            .iter()
            .filter_map(|file| {
                let (key, index) = file.segment.as_ref()?;
                (key == group && file.state == IndexState::Ready).then_some((*index, &file.path))
            })
            .collect::<Vec<_>>();
        if parts.len() < 2 {
            return None;
        }
        parts.sort_unstable_by_key(|part| part.0);
        // Missing or repeated indices cannot be played as a continuous recording.
        if !parts
            .iter()
            .enumerate()
            .all(|(n, (index, _))| n as u64 == *index)
        {
            return None;
        }
        Some(parts.into_iter().map(|(_, path)| path.clone()).collect())
    }

    /// Produce the timeline fields used by playback. The source order controls
    /// marker offsets even when the library is sorted by descending time.
    pub fn playback_metadata(&self, paths: &[PathBuf]) -> Option<AsciicastMetadata> {
        let mut result = AsciicastMetadata::default();
        let mut append = |cast: &AsciicastMetadata| {
            result.markers.extend(
                cast.markers
                    .iter()
                    .take(4096usize.saturating_sub(result.markers.len()))
                    .map(|at| result.duration.saturating_add(*at)),
            );
            result.duration = result.duration.saturating_add(cast.duration);
            result.input_bytes = result.input_bytes.saturating_add(cast.input_bytes);
            result.has_binary_graphics |= cast.has_binary_graphics;
        };
        if let [path] = paths {
            let entry = self
                .files
                .iter()
                .find(|file| file.path == *path && file.state == IndexState::Ready)?;
            append(&entry.cast);
        } else {
            // Index only the requested segments. Searching the whole library
            // separately for each segment made long replays quadratic.
            let mut requested: HashMap<_, _> = paths.iter().map(|p| (p, None)).collect();
            for file in self.files.iter() {
                if file.state == IndexState::Ready
                    && let Some(slot) = requested.get_mut(&file.path)
                {
                    slot.get_or_insert(&file.cast);
                }
            }
            for path in paths {
                append(requested[path]?);
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::{IndexState, IndexedRecording, RecordingIndex};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    fn part(index: u64) -> Arc<IndexedRecording> {
        let name = format!("part-{index}.cast");
        Arc::new(IndexedRecording {
            path: name.clone().into(),
            search: name.clone(),
            name,
            title: String::new(),
            date: String::new(),
            time: String::new(),
            modified_at: None,
            created_at: None,
            size_bytes: 0,
            compressed: false,
            segment: Some(("group".into(), index)),
            state: IndexState::Ready,
            cast: crate::asciicast::AsciicastMetadata {
                duration: Duration::from_secs(index + 2),
                markers: vec![Duration::from_secs(1)],
                input_bytes: index,
                has_binary_graphics: index == 1,
                ..Default::default()
            },
        })
    }

    #[test]
    fn unfiltered_history_shares_the_scan_and_search_preserves_order() {
        let index = RecordingIndex::new((0..10_000).map(part).collect());
        assert!(Arc::ptr_eq(index.files(), &index.visible("", [])));
        let rows = index.visible("part-99", [Path::new("part-99.cast")]);
        assert_eq!(rows.len(), 110);
        assert!(Arc::ptr_eq(&rows[0], &index.files()[990]));
    }

    #[test]
    fn segments_require_a_contiguous_ready_sequence() {
        for parts in [
            vec![part(0)],
            vec![part(0), part(2)],
            vec![part(0), part(0)],
        ] {
            assert!(RecordingIndex::new(parts).segment_paths("group").is_none());
        }
        let mut bad = part(1);
        Arc::make_mut(&mut bad).state = IndexState::InvalidHeader;
        let index = RecordingIndex::new(vec![part(0), bad.clone()]);
        assert!(index.segment_paths("group").is_none());
        assert!(
            index
                .playback_metadata(&[bad.path.clone(), part(0).path.clone()])
                .is_none()
        );
    }

    #[test]
    fn ordered_playback_offsets_and_caps_markers_and_rejects_missing_files() {
        let mut last = part(1);
        Arc::make_mut(&mut last)
            .cast
            .markers
            .resize(4100, Duration::from_secs(2));
        let index = RecordingIndex::new(vec![last, part(0)]);
        let paths = index.segment_paths("group").unwrap();
        assert_eq!(paths[0], Path::new("part-0.cast"));
        let meta = index.playback_metadata(&paths).unwrap();
        assert_eq!(meta.duration, Duration::from_secs(5));
        assert_eq!(meta.markers.len(), 4096);
        assert_eq!(meta.markers[1], Duration::from_secs(3));
        assert_eq!(meta.input_bytes, 1);
        assert!(meta.has_binary_graphics);
        assert!(
            !index
                .playback_metadata(&paths[..1])
                .unwrap()
                .has_binary_graphics
        );
        assert!(index.playback_metadata(&["other.cast".into()]).is_none());
    }
}
