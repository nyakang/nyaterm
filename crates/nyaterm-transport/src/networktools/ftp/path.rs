//! Filesystem boundary for the FTP root.
//!
//! The client sees a virtual, POSIX-style tree whose root maps to the canonical
//! service directory. Every name is normalized into that virtual tree first,
//! then joined under the canonical root and re-canonicalized before use, so a
//! symlink or a platform-specific prefix cannot escape the shared directory.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

/// The virtual path clients see for the service root.
pub(crate) const ROOT: &str = "/";

#[derive(Debug)]
pub(crate) enum FtpPathError {
    InvalidName,
    OutsideRoot,
    NotFound,
    AlreadyExists,
    NotADirectory,
    IsDirectory,
    Io(io::Error),
}

impl fmt::Display for FtpPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("invalid path name"),
            Self::OutsideRoot => f.write_str("path escapes the shared directory"),
            Self::NotFound => f.write_str("no such file or directory"),
            Self::AlreadyExists => f.write_str("file already exists"),
            Self::NotADirectory => f.write_str("not a directory"),
            Self::IsDirectory => f.write_str("is a directory"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for FtpPathError {}

impl From<io::Error> for FtpPathError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::AlreadyExists => Self::AlreadyExists,
            io::ErrorKind::NotADirectory => Self::NotADirectory,
            _ => Self::Io(error),
        }
    }
}

/// Canonicalize the configured root once when the server starts.
pub(crate) fn canonical_root(root: &Path) -> io::Result<PathBuf> {
    let canonical = fs::canonicalize(root)?;
    if !canonical.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "FTP root is not a directory",
        ));
    }
    Ok(canonical)
}

/// Normalize `argument` against the current virtual directory.
///
/// `..` moves up and stops at the root, exactly like `chdir("..")` on `/`. Any
/// component that would need a platform-specific meaning on any host
/// (backslashes, drive or stream colons, NUL) is rejected instead of being
/// interpreted.
pub(crate) fn normalize(current: &str, argument: &str) -> Result<String, FtpPathError> {
    let mut parts: Vec<&str> = if argument.starts_with('/') {
        Vec::new()
    } else {
        current.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in argument.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => {
                validate_component(other)?;
                parts.push(other);
            }
        }
    }
    Ok(join_virtual(&parts))
}

fn validate_component(part: &str) -> Result<(), FtpPathError> {
    if part == "." || part == ".." || part.contains(['\0', '\\', ':']) {
        return Err(FtpPathError::InvalidName);
    }
    if part.chars().any(char::is_control) {
        return Err(FtpPathError::InvalidName);
    }
    Ok(())
}

fn join_virtual(parts: &[&str]) -> String {
    if parts.is_empty() {
        ROOT.to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

/// Resolve a virtual path to a filesystem path inside `root` without following
/// anything outside it. The parent of a new upload is canonicalized; the target
/// name itself must not exist yet.
fn candidate(root: &Path, virtual_path: &str) -> Result<PathBuf, FtpPathError> {
    let mut relative = PathBuf::new();
    for part in virtual_path.split('/').filter(|part| !part.is_empty()) {
        validate_component(part)?;
        relative.push(part);
    }
    Ok(root.join(relative))
}

fn ensure_inside(root: &Path, resolved: &Path) -> Result<(), FtpPathError> {
    if resolved.starts_with(root) {
        Ok(())
    } else {
        Err(FtpPathError::OutsideRoot)
    }
}

/// Resolve a virtual path to an existing directory.
pub(crate) fn directory(root: &Path, virtual_path: &str) -> Result<PathBuf, FtpPathError> {
    let resolved = fs::canonicalize(candidate(root, virtual_path)?).map_err(FtpPathError::from)?;
    ensure_inside(root, &resolved)?;
    if !resolved.is_dir() {
        return Err(FtpPathError::NotADirectory);
    }
    Ok(resolved)
}

/// Resolve a virtual path to an existing regular file.
pub(crate) fn file(root: &Path, virtual_path: &str) -> Result<PathBuf, FtpPathError> {
    let resolved = fs::canonicalize(candidate(root, virtual_path)?).map_err(FtpPathError::from)?;
    ensure_inside(root, &resolved)?;
    if !resolved.is_file() {
        return Err(FtpPathError::IsDirectory);
    }
    Ok(resolved)
}

/// A pending upload: bytes go to a temporary file in the target directory and
/// are only committed when the transfer completes, so an aborted upload never
/// leaves a partial file behind.
pub(crate) struct WriteTarget {
    pub path: PathBuf,
    pub temp: NamedTempFile,
    allow_overwrite: bool,
}

impl WriteTarget {
    pub(crate) fn commit(self) -> io::Result<()> {
        // Close the writer before renaming on Windows. TempPath keeps its RAII
        // cleanup if persistence fails. Noclobber checks at commit, not at STOR.
        let temp = self.temp.into_temp_path();
        let result = if self.allow_overwrite {
            temp.persist(&self.path)
        } else {
            temp.persist_noclobber(&self.path)
        };
        result.map_err(|error| error.error)
    }
}

/// Resolve an upload target, refusing overwrites and directories unless the
/// settings allow it.
pub(crate) fn write_target(
    root: &Path,
    virtual_path: &str,
    allow_overwrite: bool,
) -> Result<WriteTarget, FtpPathError> {
    let candidate = candidate(root, virtual_path)?;
    let file_name = candidate
        .file_name()
        .ok_or(FtpPathError::InvalidName)?
        .to_owned();
    let parent = candidate.parent().ok_or(FtpPathError::InvalidName)?;
    let canonical_parent = fs::canonicalize(parent).map_err(FtpPathError::from)?;
    ensure_inside(root, &canonical_parent)?;
    let path = canonical_parent.join(&file_name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => return Err(FtpPathError::IsDirectory),
        Ok(_) if !allow_overwrite => return Err(FtpPathError::AlreadyExists),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(FtpPathError::from(error)),
    }
    let temp = tempfile::Builder::new()
        .prefix(".nyaterm-ftp-")
        .tempfile_in(&canonical_parent)?;
    Ok(WriteTarget {
        path,
        temp,
        allow_overwrite,
    })
}

/// Infix NyaTerm's own FTP client appends while it streams an upload. The part
/// file is renamed over the target once every byte is written, so notices and
/// transfer rows name the logical target instead of the file that only exists
/// mid-transfer. Other uploads keep the exact name the client asked for.
const PART_INFIX: &str = ".nyaterm-part-";

/// The name to report for an upload target: the final name when the client is
/// streaming to a NyaTerm part file, otherwise `virtual_path` unchanged.
pub(crate) fn upload_notice_path(virtual_path: &str) -> &str {
    let Some((base, suffix)) = virtual_path.rsplit_once(PART_INFIX) else {
        return virtual_path;
    };
    if base.is_empty() || base.ends_with('/') || !is_uuid(suffix) {
        return virtual_path;
    }
    base
}

/// Matches the UUIDs `nyaterm_core::uuid()` produces, so an ordinary file that
/// merely contains the part infix is not renamed in a notice.
fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// Resolve a virtual path to an existing non-directory entry inside the root.
///
/// The leaf is not canonicalized, so renaming or deleting a symbolic link acts
/// on the link itself instead of on a file it points to. This is the source of
/// `RNFR` and the target of `DELE`.
pub(crate) fn existing_file(root: &Path, virtual_path: &str) -> Result<PathBuf, FtpPathError> {
    let candidate = candidate(root, virtual_path)?;
    let file_name = candidate
        .file_name()
        .ok_or(FtpPathError::InvalidName)?
        .to_owned();
    let parent = candidate.parent().ok_or(FtpPathError::InvalidName)?;
    let canonical_parent = fs::canonicalize(parent).map_err(FtpPathError::from)?;
    ensure_inside(root, &canonical_parent)?;
    let path = canonical_parent.join(&file_name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => Err(FtpPathError::IsDirectory),
        Ok(_) => Ok(path),
        Err(error) => Err(FtpPathError::from(error)),
    }
}

/// Resolve the destination of a rename.
///
/// The parent must already exist inside the root. The target may be new, and an
/// existing target is only accepted when overwriting is enabled, so a rename
/// can never replace a file the settings protect.
pub(crate) fn rename_target(
    root: &Path,
    virtual_path: &str,
    allow_overwrite: bool,
) -> Result<PathBuf, FtpPathError> {
    let candidate = candidate(root, virtual_path)?;
    let file_name = candidate
        .file_name()
        .ok_or(FtpPathError::InvalidName)?
        .to_owned();
    let parent = candidate.parent().ok_or(FtpPathError::InvalidName)?;
    let canonical_parent = fs::canonicalize(parent).map_err(FtpPathError::from)?;
    ensure_inside(root, &canonical_parent)?;
    let path = canonical_parent.join(&file_name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => return Err(FtpPathError::IsDirectory),
        Ok(_) if !allow_overwrite => return Err(FtpPathError::AlreadyExists),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(FtpPathError::from(error)),
    }
    Ok(path)
}

/// Enforce the overwrite policy at commit even if the target appeared since RNFR.
/// Never move an existing destination aside after an unrelated rename failure.
pub(crate) fn commit_rename(from: &Path, to: &Path, overwrite: bool) -> Result<(), FtpPathError> {
    if overwrite {
        fs::rename(from, to)?;
    } else {
        rename_local_no_replace(from, to)?;
    }
    Ok(())
}

#[cfg(windows)]
fn rename_local_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if source[..source.len() - 1].contains(&0) || destination[..destination.len() - 1].contains(&0)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // std::fs::rename enables REPLACE_EXISTING on Windows. Pass zero flags so
    // another writer's destination is protected by the operating system.
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            0,
        )
    };
    if result != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_local_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let source = std::ffi::CString::new(source.as_os_str().as_bytes())?;
    let destination = std::ffi::CString::new(destination.as_os_str().as_bytes())?;
    // Both C strings remain alive through the syscall. The exclusive flag is
    // necessary: an existence preflight alone cannot protect another writer.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result =
        unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rename_local_no_replace(_: &Path, _: &Path) -> io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "exclusive rename is unavailable on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::{
        FtpPathError, ROOT, commit_rename, directory, existing_file, file, normalize,
        rename_target, upload_notice_path, write_target,
    };

    fn root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        (dir, root)
    }

    #[test]
    fn relative_and_absolute_arguments_normalize_inside_the_virtual_tree() {
        assert_eq!(normalize("/", "docs").unwrap(), "/docs");
        assert_eq!(normalize("/docs", "images").unwrap(), "/docs/images");
        assert_eq!(normalize("/docs", "/etc").unwrap(), "/etc");
        assert_eq!(normalize("/docs/images", "../logs").unwrap(), "/docs/logs");
        assert_eq!(normalize("/docs", "..").unwrap(), ROOT);
        assert_eq!(normalize("/", "..").unwrap(), ROOT);
        assert_eq!(normalize("/docs", "/").unwrap(), ROOT);
        assert_eq!(normalize("/docs", "").unwrap(), "/docs");
        assert_eq!(normalize("/docs", "././.").unwrap(), "/docs");
    }

    #[test]
    fn platform_specific_names_are_rejected() {
        for name in [
            "C:\\Windows\\win.ini",
            "C:relative.txt",
            "file.txt:stream",
            "\\\\server\\share\\file",
            "bad\0name",
            "line\nbreak",
        ] {
            assert!(
                matches!(normalize("/", name), Err(FtpPathError::InvalidName)),
                "{name} should be rejected"
            );
        }
    }

    #[test]
    fn reads_stay_inside_the_root() {
        let (_dir, root) = root();
        fs::create_dir(root.join("docs")).unwrap();
        fs::write(root.join("docs/readme.txt"), b"data").unwrap();
        assert_eq!(
            file(&root, "/docs/readme.txt").unwrap(),
            root.join("docs/readme.txt")
        );
        assert_eq!(directory(&root, "/docs").unwrap(), root.join("docs"));
        assert!(matches!(
            file(&root, "/docs/missing.txt"),
            Err(FtpPathError::NotFound)
        ));
        assert!(matches!(
            file(&root, "/docs"),
            Err(FtpPathError::IsDirectory)
        ));
        assert!(matches!(
            directory(&root, "/docs/readme.txt"),
            Err(FtpPathError::NotADirectory)
        ));
        assert!(matches!(
            file(&root, "/../outside.txt"),
            Err(FtpPathError::InvalidName | FtpPathError::NotFound)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_rejected() {
        let (_dir, root) = root();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();

        assert!(matches!(
            file(&root, "/link/secret.txt"),
            Err(FtpPathError::OutsideRoot)
        ));
        assert!(matches!(
            write_target(&root, "/link/upload.txt", true),
            Err(FtpPathError::OutsideRoot)
        ));
    }

    #[test]
    fn uploads_commit_atomically_and_refuse_overwrites_by_default() {
        let (_dir, root) = root();
        let target = write_target(&root, "/backup.cfg", false).unwrap();
        let temporary = target.temp.path().to_path_buf();
        assert!(!root.join("backup.cfg").exists());
        fs::write(target.temp.path(), b"new").unwrap();
        target.commit().unwrap();
        assert_eq!(fs::read(root.join("backup.cfg")).unwrap(), b"new");
        assert!(!temporary.exists());

        assert!(matches!(
            write_target(&root, "/backup.cfg", false),
            Err(FtpPathError::AlreadyExists)
        ));
        let overwrite = write_target(&root, "/backup.cfg", true).unwrap();
        fs::write(overwrite.temp.path(), b"replaced").unwrap();
        overwrite.commit().unwrap();
        assert_eq!(fs::read(root.join("backup.cfg")).unwrap(), b"replaced");
    }

    #[test]
    fn dropping_an_uncommitted_upload_removes_its_temporary_file() {
        let (_dir, root) = root();
        let target = write_target(&root, "/cancel.bin", false).unwrap();
        let temporary = target.temp.path().to_path_buf();
        drop(target);
        assert!(!temporary.exists());
        assert!(!root.join("cancel.bin").exists());
    }

    #[test]
    fn rename_targets_reject_directories_and_protected_names() {
        let (_dir, root) = root();
        fs::create_dir(root.join("docs")).unwrap();
        fs::write(root.join("old.txt"), b"old").unwrap();
        fs::write(root.join("exists.txt"), b"keep").unwrap();

        assert!(matches!(
            rename_target(&root, "/docs", true),
            Err(FtpPathError::IsDirectory)
        ));
        assert!(matches!(
            rename_target(&root, "/exists.txt", false),
            Err(FtpPathError::AlreadyExists)
        ));
        assert_eq!(
            rename_target(&root, "/exists.txt", true).unwrap(),
            root.join("exists.txt")
        );
        assert_eq!(
            rename_target(&root, "/documents/new.txt", true)
                .unwrap_err()
                .to_string(),
            "no such file or directory"
        );
        assert_eq!(
            existing_file(&root, "/old.txt").unwrap(),
            root.join("old.txt")
        );
        assert!(matches!(
            existing_file(&root, "/docs"),
            Err(FtpPathError::IsDirectory)
        ));
        assert!(matches!(
            existing_file(&root, "/missing.txt"),
            Err(FtpPathError::NotFound)
        ));
    }

    #[test]
    fn renaming_onto_a_new_name_keeps_the_source_until_the_call_succeeds() {
        let (_dir, root) = root();
        fs::write(root.join("part.bin"), b"data").unwrap();
        let from = existing_file(&root, "/part.bin").unwrap();
        let to = rename_target(&root, "/final.bin", false).unwrap();
        commit_rename(&from, &to, false).unwrap();
        assert!(!root.join("part.bin").exists());
        assert_eq!(fs::read(root.join("final.bin")).unwrap(), b"data");
    }

    #[test]
    fn exclusive_rename_preserves_a_destination_created_after_validation() {
        let (_dir, root) = root();
        let from = root.join("part");
        fs::write(&from, "upload").unwrap();
        let to = rename_target(&root, "/final", false).unwrap();
        fs::write(&to, "other").unwrap();
        assert!(commit_rename(&from, &to, false).is_err());
        assert_eq!(fs::read(&to).unwrap(), b"other");
        assert_eq!(fs::read(&from).unwrap(), b"upload");
    }

    #[test]
    fn overwriting_a_rename_target_replaces_it_without_leaving_recovery_files() {
        let (_dir, root) = root();
        fs::write(root.join("part.bin"), b"new").unwrap();
        fs::write(root.join("final.bin"), b"old").unwrap();
        let from = existing_file(&root, "/part.bin").unwrap();
        let to = rename_target(&root, "/final.bin", true).unwrap();
        commit_rename(&from, &to, true).unwrap();
        assert_eq!(fs::read(root.join("final.bin")).unwrap(), b"new");
        assert!(!root.join("part.bin").exists());
        let names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["final.bin".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn renaming_or_deleting_a_symlinked_leaf_acts_on_the_link() {
        let (_dir, root) = root();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), root.join("link.txt"))
            .unwrap();

        let link = existing_file(&root, "/link.txt").unwrap();
        assert_eq!(link, root.join("link.txt"));
        fs::remove_file(&link).unwrap();
        assert!(outside.path().join("secret.txt").exists());

        // A path that resolves outside the share is still refused.
        fs::remove_file(root.join("link.txt")).ok();
        std::os::unix::fs::symlink(outside.path(), root.join("dir-link")).unwrap();
        assert!(matches!(
            existing_file(&root, "/dir-link/secret.txt"),
            Err(FtpPathError::OutsideRoot)
        ));
        assert!(matches!(
            rename_target(&root, "/dir-link/new.txt", true),
            Err(FtpPathError::OutsideRoot)
        ));
    }

    #[test]
    fn a_part_upload_is_reported_by_the_target_it_will_be_renamed_to() {
        assert_eq!(
            upload_notice_path("/nyaterm.exe.nyaterm-part-78583992-7b01-4bd4-adea-30f1bbd5025d"),
            "/nyaterm.exe"
        );
        assert_eq!(
            upload_notice_path(
                "/docs/report.tar.gz.nyaterm-part-00000000-0000-4000-8000-000000000000"
            ),
            "/docs/report.tar.gz"
        );
    }

    #[test]
    fn names_that_only_resemble_a_part_upload_are_reported_verbatim() {
        for name in [
            "/nyaterm.exe",
            "/docs/nyaterm-part-notes.txt",
            "/nyaterm.exe.nyaterm-part",
            "/nyaterm.exe.nyaterm-part-78583992-7b01-4bd4-adea",
            "/nyaterm.exe.nyaterm-part-78583992-7b01-4bd4-adea-30f1bbd5025g",
            "/.nyaterm-part-78583992-7b01-4bd4-adea-30f1bbd5025d",
        ] {
            assert_eq!(upload_notice_path(name), name, "{name}");
        }
    }
}
