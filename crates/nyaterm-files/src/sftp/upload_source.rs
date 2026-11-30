//! An upload source owns the file it validated, including across SSH reconnects.

use std::fs::{Metadata, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum UploadSourceError {
    #[error("Upload source requires an absolute filesystem path")]
    InvalidPath,
    #[error("Upload source must be a regular file, not a symbolic link")]
    InvalidFile,
    #[error("Upload source is unavailable")]
    Unavailable(#[source] std::io::Error),
}

/// Open on a blocking worker before connecting. The path is informational after
/// opening: replacing it cannot redirect the transfer or any automatic retry.
/// The handle does not prevent another writer from modifying the file in place.
pub struct SftpUploadSource {
    pub(super) path: PathBuf,
    pub(super) reader: UploadReader,
}

pub(super) struct UploadReader {
    pub file: tokio::fs::File,
    pub metadata: Option<Metadata>,
}

pub(super) enum UploadInput {
    Path(PathBuf),
    Opened(Box<SftpUploadSource>),
}

impl UploadInput {
    pub fn path(&self) -> &Path {
        match self {
            Self::Path(path) => path,
            Self::Opened(source) => &source.path,
        }
    }
}

impl SftpUploadSource {
    pub fn open(path: &Path) -> Result<Self, UploadSourceError> {
        if !path.is_absolute() {
            return Err(UploadSourceError::InvalidPath);
        }
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            // Do not open Win32 device/pipe namespaces, even to inspect metadata.
            if !matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _)))
            {
                return Err(UploadSourceError::InvalidPath);
            }
        }
        // Reject known special files before opening. This is only a preflight;
        // no-follow flags and handle metadata enforce the actual source policy.
        let before = std::fs::symlink_metadata(path).map_err(UploadSourceError::Unavailable)?;
        if !before.is_file() {
            return Err(UploadSourceError::InvalidFile);
        }
        let (file, metadata) = open_regular_file(path)?;
        Ok(Self {
            path: path.to_owned(),
            reader: UploadReader {
                file: tokio::fs::File::from_std(file),
                metadata: Some(metadata),
            },
        })
    }

    pub fn size(&self) -> u64 {
        self.reader
            .metadata
            .as_ref()
            .expect("validated source")
            .len()
    }
}

fn open_regular_file(path: &Path) -> Result<(std::fs::File, Metadata), UploadSourceError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A FIFO substituted after preflight must not block opening forever.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(UploadSourceError::Unavailable)?;
    let metadata = file.metadata().map_err(UploadSourceError::Unavailable)?;
    if !metadata.is_file() {
        return Err(UploadSourceError::InvalidFile);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(UploadSourceError::InvalidFile);
        }
    }
    Ok((file, metadata))
}

#[cfg(test)]
mod tests {
    use super::{SftpUploadSource, UploadSourceError, open_regular_file};
    use std::path::Path;

    #[test]
    fn source_rejects_relative_paths_directories_and_missing_files() -> anyhow::Result<()> {
        assert!(matches!(
            SftpUploadSource::open(Path::new("relative")),
            Err(UploadSourceError::InvalidPath)
        ));
        let directory = tempfile::tempdir()?;
        assert!(matches!(
            SftpUploadSource::open(directory.path()),
            Err(UploadSourceError::InvalidFile)
        ));
        assert!(matches!(
            SftpUploadSource::open(&directory.path().join("missing")),
            Err(UploadSourceError::Unavailable(_))
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn source_rejects_symlinks_fifos_and_devices() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("source");
        let link = directory.path().join("link");
        std::fs::write(&path, b"source")?;
        std::os::unix::fs::symlink(&path, &link)?;
        assert!(matches!(
            SftpUploadSource::open(&link),
            Err(UploadSourceError::InvalidFile)
        ));
        let pipe = directory.path().join("pipe");
        use std::os::unix::ffi::OsStrExt as _;
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes())?;
        // SAFETY: the CString is NUL terminated and lives through mkfifo.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(matches!(
            SftpUploadSource::open(&pipe),
            Err(UploadSourceError::InvalidFile)
        ));
        assert!(matches!(
            SftpUploadSource::open(Path::new("/dev/null")),
            Err(UploadSourceError::InvalidFile)
        ));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn replacement_after_preflight_cannot_follow_a_link_or_block_on_a_fifo() -> anyhow::Result<()> {
        use std::os::unix::ffi::OsStrExt as _;
        for pipe in [false, true] {
            let directory = tempfile::tempdir()?;
            let source = directory.path().join("source");
            let other = directory.path().join("other");
            std::fs::write(&source, b"approved")?;
            std::fs::write(&other, b"secret!!")?;
            assert!(std::fs::symlink_metadata(&source)?.is_file());
            std::fs::remove_file(&source)?;
            if pipe {
                let name = std::ffi::CString::new(source.as_os_str().as_bytes())?;
                // SAFETY: the CString is NUL terminated and lives through mkfifo.
                assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            } else {
                std::os::unix::fs::symlink(&other, &source)?;
            }
            let (sender, receiver) = std::sync::mpsc::channel();
            let task = std::thread::spawn(move || {
                sender.send(open_regular_file(&source).is_err()).unwrap();
            });
            assert!(receiver.recv_timeout(std::time::Duration::from_secs(2))?);
            task.join().unwrap();
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn source_rejects_device_and_pipe_namespaces_before_opening() {
        for path in [
            r"\\.\pipe\nyaterm-upload-test",
            r"\\.\NUL",
            r"\\?\GLOBALROOT\Device\Null",
        ] {
            assert!(matches!(
                SftpUploadSource::open(Path::new(path)),
                Err(UploadSourceError::InvalidPath)
            ));
        }
    }

    #[cfg(windows)]
    #[test]
    fn source_rejects_windows_file_reparse_points() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        let link = directory.path().join("link");
        std::fs::write(&source, b"source")?;
        std::os::windows::fs::symlink_file(&source, &link)?;
        assert!(open_regular_file(&link).is_err());
        assert!(matches!(
            SftpUploadSource::open(&link),
            Err(UploadSourceError::InvalidFile)
        ));
        Ok(())
    }
}
