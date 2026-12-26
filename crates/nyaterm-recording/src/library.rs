//! Background-friendly recording library operations.

use crate::asciicast::{AsciicastError, AsciicastHeader, AsciicastMetadata, AsciicastReader};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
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
        collect_cast_paths(&self.root, &mut paths)?;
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

fn collect_cast_paths(root: &Path, paths: &mut Vec<PathBuf>) -> io::Result<()> {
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
