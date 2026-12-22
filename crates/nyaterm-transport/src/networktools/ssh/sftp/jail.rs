//! All client paths are normalized virtual paths. Keep the root open across
//! requests and use directory-relative operations even after validation.
use super::{SftpError, io_error};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, Metadata, OpenOptions};
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use std::fs::File;
use std::path::Path;

pub(super) fn relative(name: &str) -> &Path {
    Path::new(if name == "/" {
        "."
    } else {
        name.trim_start_matches('/')
    })
}

pub(super) fn leaf(name: &str) -> Result<&Path, SftpError> {
    let path = relative(name);
    path.file_name().map(|_| path).ok_or_else(SftpError::denied)
}

pub(super) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(super) fn open_file(
    root: &Dir,
    name: &str,
    flags: OpenFlags,
    writes: bool,
    overwrite: bool,
) -> Result<File, SftpError> {
    let path = leaf(name)?;
    let create = flags.contains(OpenFlags::CREATE);
    let exclusive = flags.contains(OpenFlags::EXCLUDE);
    if (exclusive && !create) || (writes && !overwrite && !create) {
        return Err(SftpError::denied());
    }
    let mut options = OpenOptions::new();
    options.read(!writes || flags.contains(OpenFlags::READ));
    if writes {
        options
            .follow(FollowSymlinks::No)
            .write(true)
            .create(create)
            .create_new(create && (exclusive || !overwrite))
            .append(flags.contains(OpenFlags::APPEND));
    }
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = root
        .open_with(path, &options)
        .map_err(|e| io_error(&e))?
        .into_std();
    let metadata = file.metadata().map_err(|e| io_error(&e))?;
    if !metadata.is_file() {
        return Err(SftpError::denied());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(SftpError::denied());
        }
    }
    // Delay truncation until we have checked the exact handle we will use.
    if flags.contains(OpenFlags::TRUNCATE) {
        file.set_len(0).map_err(|e| io_error(&e))?;
    }
    Ok(file)
}

pub(super) fn rename(root: &Dir, from: &str, to: &str, overwrite: bool) -> Result<(), SftpError> {
    let from = leaf(from)?;
    let to = leaf(to)?;
    let src = root.open_dir(parent(from)).map_err(|e| io_error(&e))?;
    let dst = root.open_dir(parent(to)).map_err(|e| io_error(&e))?;
    let from = Path::new(from.file_name().expect("validated leaf"));
    let to = Path::new(to.file_name().expect("validated leaf"));
    if !src
        .symlink_metadata(from)
        .map_err(|e| io_error(&e))?
        .is_file()
    {
        return Err(SftpError::denied());
    }
    if overwrite {
        return src.rename(from, &dst, to).map_err(|e| io_error(&e));
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{RenameFlags, renameat_with};
        renameat_with(&src, from, &dst, to, RenameFlags::NOREPLACE).map_err(|e| io_error(&e.into()))
    }
    #[cfg(windows)]
    {
        // cap-std pins both parent directories without FILE_SHARE_DELETE.
        let src = src.into_std_file();
        let dst = dst.into_std_file();
        let old = winx::file::get_file_path(&src)
            .map_err(|e| io_error(&e))?
            .join(from);
        let new = winx::file::get_file_path(&dst)
            .map_err(|e| io_error(&e))?
            .join(to);
        crate::networktools::ftp::path::commit_rename(&old, &new, false)?;
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    Err(SftpError::unsupported())
}

pub(super) fn attributes(meta: &Metadata) -> FileAttributes {
    #[cfg(unix)]
    use cap_std::fs::MetadataExt;
    let seconds = |t: cap_std::time::SystemTime| {
        t.into_std()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as u32
    };
    let mut attrs = FileAttributes {
        size: Some(meta.len()),
        #[cfg(unix)]
        uid: Some(meta.uid()),
        #[cfg(unix)]
        gid: Some(meta.gid()),
        #[cfg(unix)]
        permissions: Some(meta.mode()),
        #[cfg(windows)]
        permissions: Some(if meta.permissions().readonly() {
            0o555
        } else {
            0o777
        }),
        atime: meta.accessed().ok().map(seconds),
        mtime: meta.modified().ok().map(seconds),
        ..FileAttributes::empty()
    };
    attrs.set_dir(meta.is_dir());
    attrs.set_regular(meta.is_file());
    attrs.set_symlink(meta.is_symlink());
    attrs
}
