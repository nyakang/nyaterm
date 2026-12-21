//! The `sftp` subsystem: a jailed, read-only-by-default file browser.
//!
//! Every path is resolved through the FTP path helpers, so the same jail rules
//! apply: a request can never leave the configured root, not even through a
//! symbolic link. Uploads, overwrites, directory creation and deletion all sit
//! behind the same write switch, and every data path runs on the blocking pool
//! instead of a runtime worker.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle,
    SftpString, Status, StatusCode, Version,
};
use russh_sftp::server::{Handler, StatusReply};

use super::context::SshContext;
use crate::networktools::event::{NetworkToolEvent, TransferDirection, TransferOutcome};
use crate::networktools::ftp::path::{self, FtpPathError};
use crate::networktools::registry::NetworkToolKind;
use crate::networktools::status::TransferSnapshot;

/// One directory read returns at most this many names, so a huge directory
/// cannot turn into a single oversized packet.
const READDIR_PAGE: usize = 200;
/// Largest chunk returned for one read request.
const READ_CHUNK: u32 = 256 * 1024;

static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(0);

pub(super) struct SftpHandler {
    context: Arc<SshContext>,
    peer: String,
    root: PathBuf,
    handles: HashMap<SftpHandle, Entry>,
    next_handle: u64,
}

enum Entry {
    File(OpenFile),
    Directory(OpenDirectory),
}

struct OpenFile {
    file: File,
    /// Virtual path reported in transfer rows, never a host path.
    virtual_path: String,
    writable: bool,
    transfer: Option<ActiveTransfer>,
}

/// A directory being paged out to the client.
///
/// The walk is kept between requests instead of being completed up front, so the
/// first `READDIR` reply waits for one page rather than for every entry in the
/// directory.
struct OpenDirectory {
    directory: PathBuf,
    /// `None` until the first page is read, and after the walk is exhausted.
    reader: Option<std::fs::ReadDir>,
    /// True once the walk reached its end, so a further `READDIR` is EOF instead
    /// of a second pass over the directory.
    exhausted: bool,
}

struct ActiveTransfer {
    id: u64,
    direction: TransferDirection,
    done: u64,
}

#[derive(Debug)]
pub(super) struct SftpError {
    code: StatusCode,
    message: String,
}

impl SftpError {
    fn new(code: StatusCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn unsupported() -> Self {
        Self::new(StatusCode::OpUnsupported, "operation not supported")
    }

    fn denied() -> Self {
        Self::new(StatusCode::PermissionDenied, "permission denied")
    }

    fn unknown_handle() -> Self {
        Self::new(StatusCode::NoSuchFile, "unknown handle")
    }
}

impl From<SftpError> for StatusReply {
    fn from(error: SftpError) -> Self {
        StatusReply::new(error.code).with_message(error.message)
    }
}

impl From<FtpPathError> for SftpError {
    fn from(error: FtpPathError) -> Self {
        let code = match &error {
            FtpPathError::NotFound => StatusCode::NoSuchFile,
            FtpPathError::OutsideRoot => StatusCode::PermissionDenied,
            FtpPathError::AlreadyExists => StatusCode::Failure,
            FtpPathError::NotADirectory | FtpPathError::IsDirectory => StatusCode::Failure,
            FtpPathError::InvalidName => StatusCode::BadMessage,
            FtpPathError::Io(_) => StatusCode::Failure,
        };
        Self::new(code, error.to_string())
    }
}

fn io_error(error: &std::io::Error) -> SftpError {
    let code = match error.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        std::io::ErrorKind::AlreadyExists => StatusCode::Failure,
        _ => StatusCode::Failure,
    };
    SftpError::new(code, error.to_string())
}

fn ok_status(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "OK".to_string(),
        language_tag: "en-US".to_string(),
    }
}

/// SFTP paths are byte strings. Windows file names are Unicode, so the lossy
/// conversion only affects names the local filesystem cannot represent anyway.
fn path_string(value: &SftpString) -> String {
    value.to_string_lossy().into_owned()
}

/// Read one length-prefixed SFTP string from a raw extended-request payload.
fn take_string(data: &[u8], offset: &mut usize) -> Option<String> {
    let end = offset.checked_add(4)?;
    let length = u32::from_be_bytes(data.get(*offset..end)?.try_into().ok()?) as usize;
    let start = end;
    let end = start.checked_add(length)?;
    let value = data.get(start..end)?;
    *offset = end;
    String::from_utf8(value.to_vec()).ok()
}

fn begin_snapshot(
    context: &SshContext,
    peer: &str,
    file: &str,
    direction: TransferDirection,
    total: Option<u64>,
) -> ActiveTransfer {
    let id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed) + 1;
    {
        let mut transfers = context
            .transfers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        transfers.push(TransferSnapshot::new(
            context.generation,
            id,
            direction,
            file.to_string(),
            peer.to_string(),
            total,
        ));
    }
    context.send(NetworkToolEvent::TransferStarted {
        kind: NetworkToolKind::Ssh,
        generation: context.generation,
        id,
        direction,
        file: file.to_string(),
        total,
        remote: peer.to_string(),
    });
    ActiveTransfer {
        id,
        direction,
        done: 0,
    }
}

fn advance_snapshot(context: &SshContext, id: u64, done: u64) {
    let mut transfers = context
        .transfers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(snapshot) = transfers.iter_mut().find(|row| row.id == id) {
        snapshot.advance(done);
    }
}

/// Start a transfer on first use and advance it, so a client that opens a file
/// and never transfers anything produces no row.
fn record_transfer(
    context: &SshContext,
    peer: &str,
    file: &mut OpenFile,
    direction: TransferDirection,
    total: Option<u64>,
    done: u64,
) {
    if file.transfer.is_none() {
        let transfer = begin_snapshot(context, peer, &file.virtual_path, direction, total);
        file.transfer = Some(transfer);
    }
    if let Some(transfer) = file.transfer.as_mut() {
        transfer.done = done;
        advance_snapshot(context, transfer.id, done);
    }
}

fn finish_file_transfer(
    context: &SshContext,
    peer: &str,
    file: &mut OpenFile,
    outcome: TransferOutcome,
) {
    let Some(transfer) = file.transfer.take() else {
        return;
    };
    {
        let mut transfers = context
            .transfers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        transfers.retain(|row| row.id != transfer.id);
    }
    context.send(NetworkToolEvent::TransferFinished {
        kind: NetworkToolKind::Ssh,
        generation: context.generation,
        id: transfer.id,
        direction: transfer.direction,
        file: file.virtual_path.clone(),
        remote: peer.to_string(),
        outcome,
    });
}

impl SftpHandler {
    pub(super) fn new(context: Arc<SshContext>, peer: String) -> Self {
        let root = context.root.clone().unwrap_or_else(|| PathBuf::from("/"));
        Self {
            context,
            peer,
            root,
            handles: HashMap::new(),
            next_handle: 0,
        }
    }

    fn insert_entry(&mut self, entry: Entry) -> SftpHandle {
        self.next_handle += 1;
        let key = SftpHandle::from(format!("nyaterm-{}", self.next_handle));
        self.handles.insert(key.clone(), entry);
        key
    }

    /// Resolve a virtual path for reading, honoring the jail root itself.
    fn read_path(&self, virtual_path: &str) -> Result<PathBuf, SftpError> {
        if virtual_path == path::ROOT {
            return Ok(self.root.clone());
        }
        Ok(path::file(&self.root, virtual_path)?)
    }

    /// Normalize a client-supplied path into the virtual tree.
    ///
    /// Clients send relative names as often as absolute ones: listing a folder
    /// right after `realpath` commonly asks for `.`, and a fresh panel may ask
    /// for `..`. Those names only mean something after normalization, and the
    /// jail checks reject them verbatim.
    fn virtual_path(&self, path: &SftpString) -> Result<String, SftpError> {
        Ok(path::normalize(path::ROOT, &path_string(path))?)
    }

    fn write_allowed(&self) -> bool {
        self.context.settings.allow_upload
    }
}

impl Handler for SftpHandler {
    type Error = SftpError;

    fn unimplemented(&self) -> Self::Error {
        SftpError::unsupported()
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let filename = self.virtual_path(&filename)?;
        let writes = pflags.intersects(
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::APPEND,
        );
        if writes {
            if !self.write_allowed() {
                return Err(SftpError::denied());
            }
            // Resolving the target refuses a directory leaf and enforces the
            // overwrite switch before a single byte is written.
            let target =
                path::rename_target(&self.root, &filename, self.context.settings.allow_overwrite)?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true);
            if pflags.contains(OpenFlags::CREATE) {
                options.create(true);
            }
            if pflags.contains(OpenFlags::TRUNCATE) {
                options.truncate(true);
            }
            if pflags.contains(OpenFlags::APPEND) {
                options.append(true);
            }
            let file = options.open(&target).map_err(|error| io_error(&error))?;
            let handle = self.insert_entry(Entry::File(OpenFile {
                file,
                virtual_path: filename,
                writable: true,
                transfer: None,
            }));
            return Ok(Handle { id, handle });
        }

        let target = self.read_path(&filename)?;
        let file = File::open(&target).map_err(|error| io_error(&error))?;
        let handle = self.insert_entry(Entry::File(OpenFile {
            file,
            virtual_path: filename,
            writable: false,
            transfer: None,
        }));
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        let Some(entry) = self.handles.remove(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        if let Entry::File(mut file) = entry {
            let bytes = file.file.metadata().map(|meta| meta.len()).unwrap_or(0);
            let done = file
                .transfer
                .as_ref()
                .map(|transfer| transfer.done)
                .unwrap_or(bytes);
            finish_file_transfer(
                &self.context,
                &self.peer,
                &mut file,
                TransferOutcome::Completed { bytes: done },
            );
        }
        Ok(ok_status(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let (reader, total) = match self.handles.get(&handle) {
            Some(Entry::File(file)) => (
                file.file.try_clone().map_err(|error| io_error(&error))?,
                file.file.metadata().ok().map(|meta| meta.len()),
            ),
            _ => return Err(SftpError::unknown_handle()),
        };
        let data = tokio::task::spawn_blocking(move || {
            let mut reader = reader;
            reader
                .seek(SeekFrom::Start(offset))
                .map_err(|error| io_error(&error))?;
            let mut buffer = vec![0u8; len.min(READ_CHUNK) as usize];
            let count = reader.read(&mut buffer).map_err(|error| io_error(&error))?;
            buffer.truncate(count);
            Ok::<Vec<u8>, SftpError>(buffer)
        })
        .await
        .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))??;

        let done = offset.saturating_add(data.len() as u64);
        let context = Arc::clone(&self.context);
        let Some(Entry::File(file)) = self.handles.get_mut(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        record_transfer(
            &context,
            &self.peer,
            file,
            TransferDirection::Download,
            total,
            done,
        );
        if data.is_empty() {
            finish_file_transfer(
                &context,
                &self.peer,
                file,
                TransferOutcome::Completed { bytes: done },
            );
            return Err(SftpError::new(StatusCode::Eof, "end of file"));
        }
        Ok(Data { id, data })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let writer = match self.handles.get(&handle) {
            Some(Entry::File(file)) if file.writable => {
                file.file.try_clone().map_err(|error| io_error(&error))?
            }
            Some(Entry::File(_)) => return Err(SftpError::denied()),
            _ => return Err(SftpError::unknown_handle()),
        };
        let length = data.len() as u64;
        tokio::task::spawn_blocking(move || {
            let mut writer = writer;
            writer
                .seek(SeekFrom::Start(offset))
                .map_err(|error| io_error(&error))?;
            writer.write_all(&data).map_err(|error| io_error(&error))
        })
        .await
        .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))??;

        let done = offset.saturating_add(length);
        let context = Arc::clone(&self.context);
        let Some(Entry::File(file)) = self.handles.get_mut(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        record_transfer(
            &context,
            &self.peer,
            file,
            TransferDirection::Upload,
            None,
            done,
        );
        Ok(ok_status(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let path = self.virtual_path(&path)?;
        let target = if path == path::ROOT {
            self.root.clone()
        } else {
            // The leaf is not resolved, so a link is reported as a link.
            path::entry_path(&self.root, &path)?
        };
        let metadata = std::fs::symlink_metadata(&target).map_err(|error| io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let path = self.virtual_path(&path)?;
        let target = if path == path::ROOT {
            self.root.clone()
        } else {
            path::entry_path(&self.root, &path)?
        };
        let metadata = std::fs::metadata(&target).map_err(|error| io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let Some(Entry::File(file)) = self.handles.get(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        let metadata = file.file.metadata().map_err(|error| io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let path = self.virtual_path(&path)?;
        let target = path::entry_path(&self.root, &path)?;
        apply_attributes(&target, &attrs)?;
        Ok(ok_status(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: SftpHandle,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let Some(Entry::File(file)) = self.handles.get(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        if let Some(size) = attrs.size {
            file.file.set_len(size).map_err(|error| io_error(&error))?;
        }
        apply_permissions(&file.file, &attrs)?;
        Ok(ok_status(id))
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let path = self.virtual_path(&path)?;
        let directory = if path == path::ROOT {
            self.root.clone()
        } else {
            path::directory(&self.root, &path)?
        };
        let handle = self.insert_entry(Entry::Directory(OpenDirectory {
            directory,
            reader: None,
            exhausted: false,
        }));
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        let Some(Entry::Directory(directory)) = self.handles.get_mut(&handle) else {
            return Err(SftpError::unknown_handle());
        };
        if directory.exhausted {
            return Err(SftpError::new(StatusCode::Eof, "end of directory"));
        }
        let path = directory.directory.clone();
        let reader = directory.reader.take();
        let (files, reader) = directory_page(path, reader).await?;
        if let Some(Entry::Directory(directory)) = self.handles.get_mut(&handle) {
            directory.exhausted = reader.is_none();
            directory.reader = reader;
        }
        if files.is_empty() {
            return Err(SftpError::new(StatusCode::Eof, "end of directory"));
        }
        Ok(Name { id, files })
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let filename = self.virtual_path(&filename)?;
        let target = path::existing_file(&self.root, &filename)?;
        tokio::fs::remove_file(&target)
            .await
            .map_err(|error| io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let path = self.virtual_path(&path)?;
        let target = path::entry_path(&self.root, &path)?;
        tokio::fs::create_dir(&target)
            .await
            .map_err(|error| io_error(&error))?;
        apply_directory_permissions(&target, &attrs)?;
        Ok(ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let path = self.virtual_path(&path)?;
        let target = path::directory(&self.root, &path)?;
        if target == self.root {
            return Err(SftpError::denied());
        }
        tokio::fs::remove_dir(&target)
            .await
            .map_err(|error| io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let path = self.virtual_path(&path)?;
        if path != path::ROOT {
            path::entry_path(&self.root, &path)?;
        }
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(path)],
        })
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        if !self.write_allowed() {
            return Err(SftpError::denied());
        }
        let oldpath = self.virtual_path(&oldpath)?;
        let newpath = self.virtual_path(&newpath)?;
        let overwrite = self.context.settings.allow_overwrite;
        let from = path::existing_file(&self.root, &oldpath)?;
        let to = path::rename_target(&self.root, &newpath, overwrite)?;
        tokio::task::spawn_blocking(move || path::commit_rename(&from, &to, overwrite))
            .await
            .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))??;
        Ok(ok_status(id))
    }

    async fn readlink(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let path = self.virtual_path(&path)?;
        let target = path::entry_path(&self.root, &path)?;
        let resolved = std::fs::canonicalize(&target).map_err(|error| io_error(&error))?;
        path::ensure_inside(&self.root, &resolved)?;
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(resolved.to_string_lossy().to_string())],
        })
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        match request.as_str() {
            "posix-rename@openssh.com" => {
                if !self.write_allowed() {
                    return Err(SftpError::denied());
                }
                let mut offset = 0usize;
                let from = take_string(&data, &mut offset)
                    .ok_or_else(|| SftpError::new(StatusCode::BadMessage, "malformed rename"))?;
                let to = take_string(&data, &mut offset)
                    .ok_or_else(|| SftpError::new(StatusCode::BadMessage, "malformed rename"))?;
                let from = path::existing_file(&self.root, &from)?;
                let to = path::rename_target(&self.root, &to, true)?;
                tokio::task::spawn_blocking(move || path::commit_rename(&from, &to, true))
                    .await
                    .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))??;
                Ok(Packet::status(id, StatusCode::Ok, "OK", "en-US"))
            }
            "fsync@openssh.com" => {
                let mut offset = 0usize;
                let name = take_string(&data, &mut offset)
                    .ok_or_else(|| SftpError::new(StatusCode::BadMessage, "malformed fsync"))?;
                let handle = SftpHandle::from(name);
                let Some(Entry::File(file)) = self.handles.get(&handle) else {
                    return Err(SftpError::unknown_handle());
                };
                let file = file.file.try_clone().map_err(|error| io_error(&error))?;
                tokio::task::spawn_blocking(move || file.sync_all())
                    .await
                    .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))?
                    .map_err(|error| io_error(&error))?;
                Ok(Packet::status(id, StatusCode::Ok, "OK", "en-US"))
            }
            _ => Err(SftpError::unsupported()),
        }
    }
}

/// Read one page of a directory walk on the blocking pool.
///
/// The walk itself is threaded through the call so a large directory costs one
/// page of system calls per request instead of one full scan at `OPENDIR`.
async fn directory_page(
    directory: PathBuf,
    reader: Option<std::fs::ReadDir>,
) -> Result<(Vec<SftpFile>, Option<std::fs::ReadDir>), SftpError> {
    tokio::task::spawn_blocking(move || {
        let mut reader = match reader {
            Some(reader) => reader,
            None => std::fs::read_dir(&directory).map_err(|error| io_error(&error))?,
        };
        let mut files = Vec::with_capacity(READDIR_PAGE);
        while files.len() < READDIR_PAGE {
            let Some(entry) = reader.next() else {
                return Ok((files, None));
            };
            let entry = entry.map_err(|error| io_error(&error))?;
            let name = entry.file_name().to_string_lossy().to_string();
            files.push(SftpFile::new(
                name,
                FileAttributes::from(&entry_metadata(&entry)?),
            ));
        }
        Ok((files, Some(reader)))
    })
    .await
    .map_err(|error| SftpError::new(StatusCode::Failure, error.to_string()))?
}

/// Metadata for one directory entry.
///
/// Windows already carries the entry attributes in the directory listing, so a
/// second call only costs a round trip through the filesystem filter drivers.
/// Elsewhere the link itself is described, so a symbolic link is reported as a
/// link instead of as its target.
fn entry_metadata(entry: &std::fs::DirEntry) -> Result<std::fs::Metadata, SftpError> {
    #[cfg(windows)]
    let metadata = entry.metadata();
    #[cfg(not(windows))]
    let metadata = std::fs::symlink_metadata(entry.path());
    metadata.map_err(|error| io_error(&error))
}

fn apply_attributes(target: &Path, attrs: &FileAttributes) -> Result<(), SftpError> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(target)
        .map_err(|error| io_error(&error))?;
    if let Some(size) = attrs.size {
        file.set_len(size).map_err(|error| io_error(&error))?;
    }
    apply_permissions(&file, attrs)
}

fn apply_directory_permissions(target: &Path, attrs: &FileAttributes) -> Result<(), SftpError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Some(mode) = attrs.permissions {
            std::fs::set_permissions(target, std::fs::Permissions::from_mode(mode))
                .map_err(|error| io_error(&error))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (target, attrs);
    Ok(())
}

fn apply_permissions(file: &File, attrs: &FileAttributes) -> Result<(), SftpError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Some(mode) = attrs.permissions {
            file.set_permissions(std::fs::Permissions::from_mode(mode))
                .map_err(|error| io_error(&error))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (file, attrs);
    Ok(())
}
