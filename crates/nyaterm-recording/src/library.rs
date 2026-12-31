//! Background-friendly recording library operations.
pub mod index;

use crate::asciicast::{AsciicastError, AsciicastHeader, AsciicastMetadata, AsciicastReader};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RecordingLibraryError {
    #[error("recording library I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("cannot index cast file: {0}")]
    Cast(#[from] AsciicastError),
    #[error("recording is active: {0}")]
    Active(PathBuf),
    #[error("a recording must remain in its original directory")]
    CrossDirectoryRename,
    #[error("recording path is outside the recording library")]
    OutsideRoot,
    #[error("recording must be a regular .cast or .cast.zst file with an unchanged extension")]
    InvalidFile,
}

#[derive(Clone, Debug)]
pub struct RecordingFileMetadata {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_at: Option<SystemTime>,
    pub compressed: bool,
    pub header: AsciicastHeader,
    pub cast: AsciicastMetadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexState {
    Pending,
    Ready,
    InvalidHeader,
    Unreadable,
    Incomplete { line: u64 },
}

/// Keep only display metadata. In particular, never cache a cast's env or command.
#[derive(Clone, Debug)]
pub struct IndexedRecording {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_at: Option<SystemTime>,
    created_at: Option<SystemTime>,
    pub name: String,
    pub title: String,
    pub search: String,
    pub date: String,
    pub time: String,
    pub compressed: bool,
    pub segment: Option<(String, u64)>,
    pub cast: AsciicastMetadata,
    pub state: IndexState,
}

impl IndexedRecording {
    fn inspect(&mut self, cancelled: &impl Fn() -> bool) {
        let mut reader = match AsciicastReader::open(&self.path) {
            Ok(reader) => reader,
            Err(AsciicastError::Header(_)) => {
                self.state = IndexState::InvalidHeader;
                return;
            }
            Err(_) => {
                self.state = IndexState::Unreadable;
                return;
            }
        };
        let header = reader.header();
        self.title = header
            .title
            .as_deref()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        self.search.push(' ');
        self.search.push_str(&self.title.to_lowercase());
        for tag in header.tags.iter().take(16) {
            self.search.push(' ');
            self.search
                .extend(tag.chars().take(64).flat_map(char::to_lowercase));
        }
        let group = &header.extra["nyaterm"];
        if let (Some(id), Some(index)) = (group["group"].as_str(), group["segment"].as_u64())
            && id.len() == 36
            && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            self.segment = Some((id.into(), index));
        }
        self.state = match reader.scan_into(&mut self.cast, cancelled) {
            Ok(()) => IndexState::Ready,
            Err(_) => IndexState::Incomplete {
                line: reader.line_number(),
            },
        };
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecordingLibrary {
    root: PathBuf,
}

impl RecordingLibrary {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Recursively indexes only cast files. Transcript and raw logs retain
    /// their existing open-with-system behavior and are intentionally not
    /// parsed as asciicast documents.
    pub fn scan(&self) -> Result<Vec<RecordingFileMetadata>, RecordingLibraryError> {
        let mut paths = Vec::new();
        collect_cast_paths(&self.root, &mut paths, &|| false)?;
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            // One incomplete or corrupt recording must not hide the rest.
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let Ok(reader) = AsciicastReader::open(&path) else {
                continue;
            };
            let header = reader.header().clone();
            let Ok(cast) = reader.scan_metadata() else {
                continue;
            };
            files.push(RecordingFileMetadata {
                compressed: path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(".cast.zst")),
                modified_at: metadata.modified().ok(),
                size_bytes: metadata.len(),
                path,
                header,
                cast,
            });
        }
        files.sort_by_key(|file| std::cmp::Reverse(file.modified_at));
        Ok(files)
    }

    /// Publish names first, then reuse unchanged entries and index only changed files.
    pub fn scan_incremental(
        &self,
        previous: &[Arc<IndexedRecording>],
        active: &HashSet<PathBuf>,
        cancelled: impl Fn() -> bool,
        preview: impl FnOnce(Vec<Arc<IndexedRecording>>),
    ) -> Result<Vec<Arc<IndexedRecording>>, RecordingLibraryError> {
        let old: HashMap<_, _> = previous.iter().map(|entry| (&entry.path, entry)).collect();
        let mut paths = Vec::new();
        collect_cast_paths(&self.root, &mut paths, &cancelled)?;
        let mut files = Vec::with_capacity(paths.len());
        let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
        for path in paths {
            if cancelled() {
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            if active.contains(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified_at = meta.modified().ok();
            let created_at = meta.created().ok();
            if let Some(prev) = old.get(&path)
                && prev.state == IndexState::Ready
                && modified_at.is_some()
                && prev.modified_at == modified_at
                && prev.created_at == created_at
                && prev.size_bytes == meta.len()
            {
                files.push(Arc::clone(prev));
                continue;
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let (date, time) = modified_at
                .and_then(|stamp| stamp.duration_since(SystemTime::UNIX_EPOCH).ok())
                .and_then(|duration| {
                    time::OffsetDateTime::from_unix_timestamp(duration.as_secs() as i64).ok()
                })
                .and_then(|utc| utc.checked_to_offset(offset))
                .map(|t| {
                    (
                        t.date().to_string(),
                        format!("{:02}:{:02}", t.hour(), t.minute()),
                    )
                })
                .unwrap_or_default();
            let search = format!("{} {date}", path.to_string_lossy().to_lowercase());
            files.push(Arc::new(IndexedRecording {
                compressed: name.ends_with(".cast.zst"),
                name,
                path,
                search,
                date,
                time,
                size_bytes: meta.len(),
                modified_at,
                created_at,
                title: String::new(),
                segment: None,
                cast: Default::default(),
                state: IndexState::Pending,
            }));
        }
        files.sort_by(|a, b| {
            b.modified_at
                .cmp(&a.modified_at)
                .then_with(|| a.path.cmp(&b.path))
        });
        if files.iter().any(|entry| entry.state == IndexState::Pending) {
            preview(files.clone());
        }
        for entry in &mut files {
            if cancelled() {
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            if entry.state == IndexState::Pending {
                Arc::make_mut(entry).inspect(&cancelled);
                if cancelled() {
                    return Err(io::Error::from(io::ErrorKind::Interrupted).into());
                }
            }
        }
        Ok(files)
    }

    /// Produce an uncompressed, output-only v3 copy beside the source. The
    /// terminal's visible output may itself be sensitive. Never rewrite the source.
    pub fn export_output(
        &self,
        path: &Path,
        cancelled: impl Fn() -> bool,
    ) -> Result<PathBuf, RecordingLibraryError> {
        use nyaterm_terminal::playback::PlaybackTextFilter;
        use std::io::{BufWriter, Write};
        self.ensure_inside_root(path)?;
        let mut reader = AsciicastReader::open(path)?;
        let term = &reader.header().term;
        let dir = path.parent().ok_or(RecordingLibraryError::OutsideRoot)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let mut filter = PlaybackTextFilter::default();
        let mut last = std::time::Duration::ZERO;
        {
            let mut writer = BufWriter::new(tmp.as_file_mut());
            writeln!(
                writer,
                "{}",
                serde_json::json!({"version":3,"term":{"cols":term.cols,"rows":term.rows}})
            )?;
            while let Some(event) = reader.read_event(false, &cancelled)? {
                if cancelled() {
                    return Err(io::Error::from(io::ErrorKind::Interrupted).into());
                }
                let data = match event.code.as_str() {
                    "o" => filter.push(&event.data),
                    "r" => event.data,
                    _ => continue,
                };
                // Rebase on the previous retained event, including across discarded inputs.
                let mut remaining = data.as_str();
                while !remaining.is_empty() {
                    let mut end = remaining.len().min(1024 * 1024);
                    while !remaining.is_char_boundary(end) {
                        end -= 1;
                    }
                    let delta = event.at.saturating_sub(last);
                    serde_json::to_writer(
                        &mut writer,
                        &(delta.as_secs_f64(), &event.code, &remaining[..end]),
                    )
                    .map_err(io::Error::other)?;
                    writer.write_all(b"\n")?;
                    last = event.at;
                    remaining = &remaining[end..];
                }
            }
            writer.flush()?;
        }
        let result = dir.join(format!("output-{}.cast", nyaterm_core::uuid()));
        tmp.persist_noclobber(&result).map_err(|e| e.error)?;
        Ok(result)
    }

    /// Preserve the source format when completing a display name. Callers
    /// supplying exact file names can use `rename` without normalization.
    pub fn rename_from_display_name(
        &self,
        source: &Path,
        requested: &str,
        active_paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> Result<PathBuf, RecordingLibraryError> {
        let suffix = cast_extension(source).ok_or(RecordingLibraryError::InvalidFile)?;
        if requested.trim().is_empty() {
            return Err(RecordingLibraryError::InvalidFile);
        }
        let mut name = crate::recording::safe_recording_name(requested.trim());
        if !name.ends_with(suffix) {
            if suffix == ".cast.zst" && name.ends_with(".cast") {
                name.push_str(".zst");
            } else {
                name.push_str(suffix);
            }
        }
        self.rename(source, &name, active_paths)
    }

    pub fn rename(
        &self,
        source: impl AsRef<Path>,
        destination_name: &str,
        active_paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> Result<PathBuf, RecordingLibraryError> {
        let source = source.as_ref();
        let destination_name = Path::new(destination_name);
        if destination_name.components().count() != 1
            || destination_name.file_name() != Some(destination_name.as_os_str())
        {
            return Err(RecordingLibraryError::CrossDirectoryRename);
        }
        self.ensure_inside_root(source)?;
        if is_active_path(source, active_paths) {
            return Err(RecordingLibraryError::Active(source.to_path_buf()));
        }
        let destination = source
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(destination_name);
        if cast_extension(source) != cast_extension(&destination) {
            return Err(RecordingLibraryError::InvalidFile);
        }
        if destination == source {
            return Ok(destination);
        }
        // rename() overwrites an existing destination on Unix. A hard link
        // reserves the new name atomically and also fails for dangling links.
        fs::hard_link(source, &destination)?;
        if let Err(error) = fs::remove_file(source) {
            let _ = fs::remove_file(&destination);
            return Err(error.into());
        }
        Ok(destination)
    }

    pub fn delete(
        &self,
        path: impl AsRef<Path>,
        active_paths: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> Result<(), RecordingLibraryError> {
        let path = path.as_ref();
        self.ensure_inside_root(path)?;
        if is_active_path(path, active_paths) {
            return Err(RecordingLibraryError::Active(path.to_path_buf()));
        }
        fs::remove_file(path)?;
        Ok(())
    }

    fn ensure_inside_root(&self, path: &Path) -> Result<(), RecordingLibraryError> {
        let root = self
            .root
            .canonicalize()
            .map_err(RecordingLibraryError::Io)?;
        let parent = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()
            .map_err(RecordingLibraryError::Io)?;
        if !parent.starts_with(&root) {
            return Err(RecordingLibraryError::OutsideRoot);
        }
        if cast_extension(path).is_none() || !fs::symlink_metadata(path)?.is_file() {
            return Err(RecordingLibraryError::InvalidFile);
        }
        Ok(())
    }
}

fn is_active_path(path: &Path, active_paths: impl IntoIterator<Item = impl AsRef<Path>>) -> bool {
    active_paths.into_iter().any(|active| {
        let active = active.as_ref();
        active == path || same_file::is_same_file(path, active).unwrap_or(false)
    })
}

fn cast_extension(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    [".cast", ".cast.zst"]
        .into_iter()
        .find(|suffix| name.ends_with(suffix))
}

pub fn is_cast_path(path: &Path) -> bool {
    cast_extension(path).is_some()
}

fn collect_cast_paths(
    root: &Path,
    paths: &mut Vec<PathBuf>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    let mut directories = vec![root.to_owned()];
    while let Some(dir) = directories.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if dir == root => return Err(error),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            if cancelled() {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                directories.push(entry.path());
            } else if kind.is_file() && is_cast_path(&entry.path()) {
                paths.push(entry.path());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{RecordingLibrary, RecordingLibraryError};
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    #[test]
    fn output_copy_omits_inputs_header_secrets_and_split_graphics_but_keeps_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.cast");
        let sample = concat!(
            "{\"version\":3,\"term\":{\"cols\":80,\"rows\":24},\"title\":\"omitted\"}\n",
            "[1,\"i\",\"omitted\"]\n",
            "[1,\"o\",\"\\u001b_Gomitted\"]\n",
            "[2,\"o\",\"\\u001b\\\\ok\"]\n",
            "[1,\"r\",\"90x25\"]\n"
        );
        fs::write(&path, sample).unwrap();
        let library = RecordingLibrary::new(dir.path());
        let copy = library.export_output(&path, || false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), sample);
        assert!(!fs::read_to_string(&copy).unwrap().contains("omitted"));
        let meta = super::AsciicastReader::open(copy)
            .unwrap()
            .scan_metadata()
            .unwrap();
        assert_eq!(meta.event_count, 2);
        assert_eq!(meta.duration.as_secs(), 5);
        assert_eq!(meta.output_bytes, 2);
        assert!(meta.has_resize);
    }

    #[test]
    fn incremental_scan_reuses_metadata_and_surfaces_damaged_files() {
        let dir = tempfile::tempdir().unwrap();
        let library = RecordingLibrary::new(dir.path());
        let path = dir.path().join("one.cast");
        let header = "{\"version\":2,\"width\":80,\"height\":24}\n";
        fs::write(&path, header).unwrap();
        let scan = |old: &[std::sync::Arc<super::IndexedRecording>]| {
            library
                .scan_incremental(old, &Default::default(), || false, |_| {})
                .unwrap()
        };
        let first = scan(&[]);
        let second = scan(&first);
        assert!(std::sync::Arc::ptr_eq(&first[0], &second[0]));
        fs::write(&path, format!("{header}[0,\"o\",\"ok\"]\nbad")).unwrap();
        let damaged = scan(&second);
        assert_eq!(damaged[0].state, super::IndexState::Incomplete { line: 3 });
        assert_eq!(damaged[0].cast.output_bytes, 2);
        assert!(
            library
                .scan_incremental(&damaged, &[path].into(), || false, |_| {})
                .unwrap()
                .is_empty()
        );
        fs::write(dir.path().join("two.cast"), "bad").unwrap();
        assert!(
            scan(&[])
                .iter()
                .any(|f| f.state == super::IndexState::InvalidHeader)
        );
    }

    #[test]
    fn display_names_preserve_the_source_encoding_and_library_guards() {
        let dir = tempfile::tempdir().unwrap();
        let library = RecordingLibrary::new(dir.path());
        for (source, requested, expected) in [
            ("a.cast", "  新 记录/one  ", "新_记录_one.cast"),
            ("b.cast", "two.cast", "two.cast"),
            ("c.cast.zst", "three", "three.cast.zst"),
            ("d.cast.zst", "four.cast", "four.cast.zst"),
            ("e.cast.zst", "five.cast.zst", "five.cast.zst"),
            ("f.cast", "six.cast.zst", "six.cast.zst.cast"),
        ] {
            let path = dir.path().join(source);
            fs::write(&path, "fixture").unwrap();
            let rename =
                |name| library.rename_from_display_name(&path, name, std::iter::empty::<&Path>());
            assert!(matches!(
                rename(" "),
                Err(RecordingLibraryError::InvalidFile)
            ));
            assert!(matches!(
                library.rename_from_display_name(&path, requested, [&path]),
                Err(RecordingLibraryError::Active(_))
            ));
            let target = dir.path().join(expected);
            fs::write(&target, "other").unwrap();
            assert!(rename(requested).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"other");
            fs::remove_file(&target).unwrap();
            assert_eq!(rename(requested).unwrap(), target);
            assert_eq!(fs::read(target).unwrap(), b"fixture");
            assert!(!path.exists());
        }
    }

    #[test]
    fn scans_casts_and_rejects_active_delete_or_cross_directory_rename() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one.cast");
        let mut file = fs::File::create(&path).unwrap();
        writeln!(
            file,
            "{{\"version\":3,\"term\":{{\"cols\":80,\"rows\":24}}}}"
        )
        .unwrap();
        writeln!(file, "[0,\"o\",\"hello\"]").unwrap();
        let library = RecordingLibrary::new(root.path());
        let files = library.scan().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].cast.output_bytes, 5);
        assert!(matches!(
            library.delete(&path, [&path]),
            Err(RecordingLibraryError::Active(_))
        ));
        assert!(matches!(
            library.rename(&path, "nested/two.cast", std::iter::empty::<&Path>()),
            Err(RecordingLibraryError::CrossDirectoryRename)
        ));
    }

    #[test]
    fn refuses_paths_outside_the_library_root() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let path = outside.path().join("outside.cast");
        fs::write(&path, b"cast").unwrap();
        let library = RecordingLibrary::new(root.path());
        assert!(matches!(
            library.delete(&path, std::iter::empty::<&Path>()),
            Err(RecordingLibraryError::OutsideRoot)
        ));
        assert!(matches!(
            library.rename(&path, "renamed.cast", std::iter::empty::<&Path>()),
            Err(RecordingLibraryError::OutsideRoot)
        ));
    }

    #[test]
    fn corrupt_files_and_symlink_loops_do_not_hide_other_casts_or_permit_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("one.cast");
        let other = root.path().join("two.cast");
        fs::write(&first, r#"{"version":2,"width":80,"height":24}"#).unwrap();
        fs::write(&other, b"incomplete").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path(), root.path().join("cycle")).unwrap();
        let library = RecordingLibrary::new(root.path());
        assert_eq!(library.scan().unwrap().len(), 1);
        assert!(
            library
                .rename(&first, "two.cast", std::iter::empty::<&Path>())
                .is_err()
        );
        assert_eq!(fs::read(&other).unwrap(), b"incomplete");
        let alias = root.path().join("alias.cast");
        fs::hard_link(&first, &alias).unwrap();
        assert!(matches!(
            library.delete(&first, [&alias]),
            Err(RecordingLibraryError::Active(_))
        ));
        let renamed = library
            .rename(&first, "new.cast", std::iter::empty::<&Path>())
            .unwrap();
        assert!(!first.exists());
        library
            .delete(&renamed, std::iter::empty::<&Path>())
            .unwrap();
        assert!(!renamed.exists());
    }
}
