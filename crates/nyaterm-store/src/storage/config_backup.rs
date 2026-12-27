use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::StorageError;

pub(crate) const MAX_CONFIG_BACKUP_BYTES: u64 = 65 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigBackupInfo {
    pub database_path: PathBuf,
    pub backup_path: PathBuf,
    pub bytes: u64,
    pub safety_backup_path: Option<PathBuf>,
}

pub(super) fn ensure_parent_dir(path: &Path) -> Result<(), StorageError> {
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Ok(());
    };
    std::fs::create_dir_all(parent).map_err(|source| StorageError::CreateDir {
        path: parent.to_path_buf(),
        source,
    })
}

pub(super) fn write_portable_snapshot_file(
    database_path: PathBuf,
    output_path: impl AsRef<Path>,
    bytes: &[u8],
) -> Result<ConfigBackupInfo, StorageError> {
    let backup_path = output_path.as_ref().to_path_buf();
    ensure_not_same_existing_file(&database_path, &backup_path)?;
    ensure_parent_dir(&backup_path)?;
    write_atomic_bytes(&backup_path, bytes).map_err(|source| StorageError::ConfigBackupCopy {
        from: database_path.clone(),
        to: backup_path.clone(),
        source,
    })?;

    Ok(ConfigBackupInfo {
        database_path,
        backup_path,
        bytes: bytes.len().try_into().unwrap_or(u64::MAX),
        safety_backup_path: None,
    })
}

pub(super) fn validate_config_backup_source(path: &Path) -> Result<(), StorageError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            StorageError::ConfigBackupMissing {
                path: path.to_path_buf(),
            }
        } else {
            StorageError::ConfigBackupRead(error)
        }
    })?;
    if !metadata.is_file() {
        return Err(StorageError::ConfigBackupNotFile {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

pub(super) fn ensure_not_same_existing_file(left: &Path, right: &Path) -> Result<(), StorageError> {
    // `Path::exists` turns permission errors into `false`, which could let an
    // unreadable source be replaced. Probe both paths explicitly so only a
    // genuinely missing destination skips the identity check. `metadata`
    // follows links intentionally because a symlink to the source aliases the
    // same bytes and must be rejected too.
    match fs::metadata(left) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(StorageError::ConfigBackupRead(error)),
    }
    match fs::metadata(right) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(StorageError::ConfigBackupRead(error)),
    }
    if same_file_identity(left, right).map_err(StorageError::ConfigBackupRead)? {
        return Err(StorageError::ConfigBackupSamePath {
            path: left.canonicalize().unwrap_or_else(|_| left.to_path_buf()),
        });
    }
    Ok(())
}

pub(super) fn copy_config_database(from: &Path, to: &Path) -> Result<u64, StorageError> {
    validate_config_backup_source(from)?;
    ensure_not_same_existing_file(from, to)?;
    ensure_parent_dir(to)?;
    let temporary = temporary_path(to);
    let mut created = false;
    let result = (|| -> std::io::Result<u64> {
        let mut source = File::open(from)?;
        let mut target = private_new_file(&temporary).inspect(|_| created = true)?;
        let bytes = std::io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        drop(target);
        replace_file(&temporary, to)?;
        sync_parent(to).map(|()| bytes)
    })();
    if result.is_err() && created {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|source| StorageError::ConfigBackupCopy {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        source,
    })
}

/// Read a backup through a bounded stream. `cancelled` is checked between
/// chunks so large imports can stop without retaining an unbounded allocation.
pub(crate) fn read_config_backup_bytes(
    path: &Path,
    max_bytes: u64,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, StorageError> {
    validate_config_backup_source(path)?;
    let mut file = File::open(path).map_err(StorageError::ConfigBackupRead)?;
    let metadata = file.metadata().map_err(StorageError::ConfigBackupRead)?;
    if metadata.len() > max_bytes {
        return Err(StorageError::InvalidData(format!(
            "configuration backup exceeds {} MiB",
            max_bytes / (1024 * 1024),
        )));
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes) as usize);
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        if cancelled() {
            return Err(StorageError::ConfigBackupRead(
                std::io::ErrorKind::Interrupted.into(),
            ));
        }
        let count = file
            .read(&mut chunk)
            .map_err(StorageError::ConfigBackupRead)?;
        if count == 0 {
            break;
        }
        if bytes.len().saturating_add(count) as u64 > max_bytes {
            return Err(StorageError::InvalidData(format!(
                "configuration backup exceeds {} MiB",
                max_bytes / (1024 * 1024)
            )));
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = temporary_path(path);
    let mut created = false;
    let result = (|| {
        let mut file = private_new_file(&temporary).inspect(|_| created = true)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path)?;
        sync_parent(path)
    })();
    if result.is_err() && created {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn temporary_path(path: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    path.with_extension(format!("nya-backup-{stamp}-{}.tmp", uuid::Uuid::new_v4()))
}

fn private_new_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

pub(crate) fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        };
        let source = source
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let destination = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        // SAFETY: both paths are owned, NUL-terminated UTF-16 buffers.
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(source, destination)
    }
}

pub(crate) fn sync_parent(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        match File::open(parent)?.sync_all() {
            Ok(()) => Ok(()),
            // Some Unix filesystems reject fsync on a directory even though
            // the rename itself is durable enough for their implementation.
            // Do not report a committed backup as failed in that case.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::InvalidInput | std::io::ErrorKind::Unsupported
                ) =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn same_file_identity(left: &Path, right: &Path) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let left = fs::metadata(left)?;
        let right = fs::metadata(right)?;
        Ok(left.dev() == right.dev() && left.ino() == right.ino())
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
            let file = File::open(path)?;
            let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: the file owns a live handle and the output is correctly sized.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok((
                u64::from(information.dwVolumeSerialNumber),
                (u64::from(information.nFileIndexHigh) << 32)
                    | u64::from(information.nFileIndexLow),
            ))
        }
        Ok(identity(left)? == identity(right)?)
    }
    #[cfg(not(any(unix, windows)))]
    {
        Ok(left.canonicalize()? == right.canonicalize()?)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_CONFIG_BACKUP_BYTES, copy_config_database, read_config_backup_bytes,
        write_portable_snapshot_file,
    };
    use crate::StorageError;
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn bounded_backup_reader_rejects_oversized_files() {
        let root = TestTempDir::new("nyaterm-bounded-backup");
        std::fs::create_dir_all(root.path()).unwrap();
        let path = root.join("oversized.nya");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_CONFIG_BACKUP_BYTES + 1)
            .unwrap();
        let error = read_config_backup_bytes(&path, MAX_CONFIG_BACKUP_BYTES, || false)
            .expect_err("oversized backup must be rejected");
        assert!(matches!(error, StorageError::InvalidData(_)));
    }

    #[test]
    fn snapshot_export_rejects_a_hard_link_to_the_database() {
        let root = TestTempDir::new("nyaterm-backup-hard-link");
        std::fs::create_dir_all(root.path()).unwrap();
        let database = root.join("nyaterm.redb");
        let output = root.join("backup.nya");
        std::fs::write(&database, b"database-bytes").unwrap();
        std::fs::hard_link(&database, &output).unwrap();
        let error = write_portable_snapshot_file(database.clone(), &output, b"snapshot")
            .expect_err("hard-linked export target must be rejected");
        assert!(matches!(error, StorageError::ConfigBackupSamePath { .. }));
        assert_eq!(std::fs::read(&database).unwrap(), b"database-bytes");
    }

    #[cfg(unix)]
    #[test]
    fn snapshot_export_rejects_a_symlink_to_the_database() {
        let root = TestTempDir::new("nyaterm-backup-symlink");
        std::fs::create_dir_all(root.path()).unwrap();
        let database = root.join("nyaterm.redb");
        let output = root.join("backup.nya");
        std::fs::write(&database, b"database-bytes").unwrap();
        std::os::unix::fs::symlink(&database, &output).unwrap();
        let error = write_portable_snapshot_file(database.clone(), &output, b"snapshot")
            .expect_err("symlinked export target must be rejected");
        assert!(matches!(error, StorageError::ConfigBackupSamePath { .. }));
        assert_eq!(std::fs::read(&database).unwrap(), b"database-bytes");
    }

    #[test]
    fn snapshot_export_replaces_existing_target_atomically() {
        let root = TestTempDir::new("nyaterm-backup-atomic");
        std::fs::create_dir_all(root.path()).unwrap();
        let database = root.join("nyaterm.redb");
        let output = root.join("backup.nya");
        std::fs::write(&database, b"database-bytes").unwrap();
        std::fs::write(&output, b"old-snapshot").unwrap();
        write_portable_snapshot_file(database, &output, b"new-snapshot").unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"new-snapshot");
        assert!(root.read_dir().unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("nya-backup-")
        }));
    }

    #[test]
    fn database_copy_rejects_a_hard_link_to_the_source() {
        let root = TestTempDir::new("nyaterm-database-copy-hard-link");
        std::fs::create_dir_all(root.path()).unwrap();
        let source = root.join("source.redb");
        let target = root.join("target.redb");
        std::fs::write(&source, b"database-bytes").unwrap();
        std::fs::hard_link(&source, &target).unwrap();
        let error = copy_config_database(&source, &target)
            .expect_err("database copy must reject an aliased target");
        assert!(matches!(error, StorageError::ConfigBackupSamePath { .. }));
    }
}
