use super::{
    OpenSftpConnection, OpenSftpSession, RemoteFilePath, RemoteTextMetadata, RemoteTextRevision,
    RemoteTextWriteResult, SftpService, SftpWriteTextResult,
};
use nyaterm_transport::{SftpSettings, SshSessionConfig};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle, SftpString,
    Status, StatusCode, Version,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct MockFiles {
    pub(super) files: HashMap<String, Vec<u8>>,
    /// Symbolic links, by path, to the path they point at.
    links: HashMap<String, String>,
    fail_lstat: bool,
    swap_target_on_create: bool,
    realpath_override: Option<String>,
    attributes: HashMap<String, FileAttributes>,
    temporary_owner: Option<(u32, u32)>,
    deny_chown: bool,
    ignore_chown: bool,
    ignore_chmod: bool,
    ownership_changes: usize,
    rename_overwrites: bool,
    pub(super) fail_replace: bool,
    fail_restore: bool,
    fail_cleanup: bool,
    bad_replacement_size: bool,
    pub(super) atomic_replace: bool,
    omit_mtime: bool,
    pub(super) listing_text: Option<String>,
}

struct Peer {
    files: Arc<Mutex<MockFiles>>,
    supports_posix_rename: bool,
    supports_identities: bool,
    listed: bool,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: "en".into(),
    }
}

fn follow(files: &MockFiles, path: &str) -> String {
    files
        .links
        .get(path)
        .cloned()
        .unwrap_or_else(|| path.to_string())
}

fn rename(
    files: &mut MockFiles,
    source: &str,
    target: &str,
    replace: bool,
) -> Result<(), StatusCode> {
    if files.fail_replace
        && (source.contains(".nyaterm-edit-") || source.contains(".nyaterm-copy-"))
        && target == "/file.txt"
    {
        return Err(StatusCode::Failure);
    }
    if files.fail_restore && source.contains(".nyaterm-backup-") && target == "/file.txt" {
        return Err(StatusCode::Failure);
    }
    if !replace
        && !files.rename_overwrites
        && (files.files.contains_key(target) || files.links.contains_key(target))
    {
        return Err(StatusCode::Failure);
    }
    if let Some(link) = files.links.remove(source) {
        files.files.remove(target);
        files.attributes.remove(target);
        files.links.insert(target.to_string(), link);
        return Ok(());
    }
    let content = files.files.remove(source).ok_or(StatusCode::NoSuchFile)?;
    // Renaming over a symbolic link replaces the link, not the file it points at.
    files.links.remove(target);
    files.files.insert(target.to_string(), content);
    let attrs = files.attributes.remove(source).unwrap();
    files.attributes.insert(target.to_string(), attrs);
    Ok(())
}

impl russh_sftp::server::Handler for Peer {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        let mut version = Version::new();
        if self.supports_identities {
            version
                .extensions
                .insert("users-groups-by-id@openssh.com".into(), "1".into());
        }
        if self.supports_posix_rename {
            version
                .extensions
                .insert("posix-rename@openssh.com".into(), "1".into());
        }
        Ok(version)
    }

    async fn open(
        &mut self,
        id: u32,
        filename: SftpString,
        flags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let filename = std::str::from_utf8(filename.as_bytes()).unwrap().to_owned();
        let mut files = self.files.lock().unwrap();
        let filename = follow(&files, &filename);
        if flags.contains(OpenFlags::CREATE) && !files.files.contains_key(&filename) {
            if files.swap_target_on_create {
                rename(&mut files, "/file.txt", "/moved.txt", false)?;
                files.links.insert("/file.txt".into(), "/moved.txt".into());
            }
            files.files.insert(filename.clone(), Vec::new());
            let (uid, gid) = files.temporary_owner.unwrap_or((1000, 1000));
            files.attributes.insert(
                filename.clone(),
                FileAttributes {
                    uid: Some(uid),
                    gid: Some(gid),
                    permissions: Some(0o100600),
                    ..FileAttributes::empty()
                },
            );
        } else if !files.files.contains_key(&filename) {
            return Err(StatusCode::NoSuchFile);
        }
        if flags.contains(OpenFlags::TRUNCATE) {
            files.files.get_mut(&filename).unwrap().clear();
        }
        Ok(Handle {
            id,
            handle: filename.into(),
        })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let handle = std::str::from_utf8(handle.as_bytes()).unwrap().to_owned();
        let mut files = self.files.lock().unwrap();
        let content = files.files.get_mut(&handle).ok_or(StatusCode::NoSuchFile)?;
        let offset = offset as usize;
        content.resize(content.len().max(offset + data.len()), 0);
        content[offset..offset + data.len()].copy_from_slice(&data);
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let handle = std::str::from_utf8(handle.as_bytes()).unwrap().to_owned();
        let files = self.files.lock().unwrap();
        let content = files.files.get(&handle).ok_or(StatusCode::NoSuchFile)?;
        let offset = offset as usize;
        if offset >= content.len() {
            return Err(StatusCode::Eof);
        }
        let end = content.len().min(offset + len as usize);
        Ok(Data {
            id,
            data: content[offset..end].to_vec(),
        })
    }

    async fn close(&mut self, id: u32, _handle: SftpHandle) -> Result<Status, Self::Error> {
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let name = std::str::from_utf8(path.as_bytes()).unwrap();
        if self.files.lock().unwrap().fail_lstat {
            return Err(StatusCode::Failure);
        }
        if let Some(target) = self.files.lock().unwrap().links.get(name) {
            return Ok(Attrs {
                id,
                attrs: FileAttributes {
                    size: Some(target.len() as u64),
                    permissions: Some(0o120777),
                    ..FileAttributes::empty()
                },
            });
        }
        self.stat(id, path).await
    }

    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let path = std::str::from_utf8(path.as_bytes()).unwrap();
        let files = self.files.lock().unwrap();
        let resolved = files
            .realpath_override
            .clone()
            .unwrap_or_else(|| follow(&files, path));
        Ok(Name {
            id,
            files: vec![File::dummy(resolved)],
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        if path.as_bytes() != b"/" {
            return Err(StatusCode::NoSuchFile);
        }
        self.listed = false;
        Ok(Handle {
            id,
            handle: "/".into(),
        })
    }

    async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, Self::Error> {
        if std::mem::replace(&mut self.listed, true) {
            return Err(StatusCode::Eof);
        }
        let state = self.files.lock().unwrap();
        let files = state
            .attributes
            .iter()
            .map(|(path, attrs)| {
                let mut file = File::new(path.trim_start_matches('/'), attrs.clone());
                if let Some(text) = &state.listing_text {
                    file.attrs.size = Some(state.files[path].len() as u64);
                    file.longname.clone_from(text);
                }
                file
            })
            .collect();
        Ok(Name { id, files })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let path = std::str::from_utf8(path.as_bytes()).unwrap().to_owned();
        let files = self.files.lock().unwrap();
        let path = follow(&files, &path);
        let content = files.files.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes {
                size: Some(
                    if files.bad_replacement_size
                        && path == "/file.txt"
                        && content == b"new content"
                    {
                        0
                    } else {
                        content.len() as u64
                    },
                ),
                mtime: (!files.omit_mtime).then_some(1),
                ..files.attributes[&path].clone()
            },
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        let path = std::str::from_utf8(path.as_bytes()).unwrap().to_owned();
        let mut files = self.files.lock().unwrap();
        if attrs.uid.is_some() || attrs.gid.is_some() {
            files.ownership_changes += 1;
            if files.deny_chown {
                return Err(StatusCode::PermissionDenied);
            }
            if !files.ignore_chown {
                let current = files
                    .attributes
                    .get_mut(&path)
                    .ok_or(StatusCode::NoSuchFile)?;
                current.uid = attrs.uid;
                current.gid = attrs.gid;
                // POSIX chown can clear setuid/setgid.
                current.permissions = current.permissions.map(|mode| mode & !0o6000);
            }
        }
        if let Some(mode) = attrs.permissions
            && !files.ignore_chmod
        {
            files
                .attributes
                .get_mut(&path)
                .ok_or(StatusCode::NoSuchFile)?
                .permissions = Some(0o100000 | mode);
        }
        Ok(ok(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: SftpString,
        newpath: SftpString,
    ) -> Result<Status, Self::Error> {
        let oldpath = std::str::from_utf8(oldpath.as_bytes()).unwrap().to_owned();
        let newpath = std::str::from_utf8(newpath.as_bytes()).unwrap().to_owned();
        rename(&mut self.files.lock().unwrap(), &oldpath, &newpath, false)?;
        Ok(ok(id))
    }

    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        let filename = std::str::from_utf8(filename.as_bytes()).unwrap().to_owned();
        let mut files = self.files.lock().unwrap();
        if files.fail_cleanup && filename.contains(".nyaterm-backup-") {
            return Err(StatusCode::Failure);
        }
        if files.links.remove(&filename).is_some() {
            return Ok(ok(id));
        }
        files
            .files
            .remove(&filename)
            .ok_or(StatusCode::NoSuchFile)?;
        files.attributes.remove(&filename);
        Ok(ok(id))
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        if self.supports_identities && request == "users-groups-by-id@openssh.com" {
            assert_eq!(data, b"\0\0\0\x04\0\0\x03\xe8\0\0\0\x04\0\0\x03\xe8");
            return Ok(russh_sftp::protocol::ExtendedReply {
                id,
                data: b"\0\0\0\x07\0\0\0\x03www\0\0\0\x07\0\0\0\x03dev".to_vec(),
            }
            .into());
        }
        if request != "posix-rename@openssh.com" {
            return Err(StatusCode::OpUnsupported);
        }
        let mut cursor = data.as_slice();
        let mut next_path = || {
            let (length, rest) = cursor.split_at(4);
            let length = u32::from_be_bytes(length.try_into().unwrap()) as usize;
            let (path, rest) = rest.split_at(length);
            cursor = rest;
            String::from_utf8(path.to_vec()).unwrap()
        };
        let source = next_path();
        let target = next_path();
        let mut files = self.files.lock().unwrap();
        files.atomic_replace = true;
        rename(&mut files, &source, &target, true)?;
        Ok(Packet::Status(ok(id)))
    }
}

pub(super) fn seeded_service(supports_posix_rename: bool) -> (SftpService, Arc<Mutex<MockFiles>>) {
    seeded_peer(supports_posix_rename, false)
}

pub(super) fn seeded_peer(
    supports_posix_rename: bool,
    supports_identities: bool,
) -> (SftpService, Arc<Mutex<MockFiles>>) {
    let service = SftpService::new(SshSessionConfig {
        sftp: SftpSettings {
            compatibility_mode: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let files = Arc::new(Mutex::new(MockFiles::default()));
    files
        .lock()
        .unwrap()
        .files
        .insert("/file.txt".into(), b"old".to_vec());
    files.lock().unwrap().attributes.insert(
        "/file.txt".into(),
        FileAttributes {
            uid: Some(1000),
            gid: Some(1000),
            permissions: Some(0o100644),
            ..FileAttributes::empty()
        },
    );
    let peer = Peer {
        files: files.clone(),
        supports_posix_rename,
        supports_identities,
        listed: false,
    };
    let compatibility = service.compatibility.as_ref().unwrap();
    let session = compatibility
        .block_on(async move {
            let (client, server) = tokio::io::duplex(65536);
            tokio::spawn(russh_sftp::server::run(server, peer));
            Ok(OpenSftpSession {
                sftp: Arc::new(SftpSession::new(client).await?),
                connection: Arc::new(Mutex::new(Some(OpenSftpConnection::Multiplex))),
                persistent: true,
                lane: None,
                lane_handle: None,
                lane_permit: None,
                keeps_connection: false,
                owner: None,
            })
        })
        .unwrap();
    *compatibility.cache.lock().unwrap() = Some(session);
    (service, files)
}

fn save(service: &SftpService) -> anyhow::Result<RemoteTextWriteResult> {
    save_path(service, "/file.txt")
}

fn save_path(service: &SftpService, path: &str) -> anyhow::Result<RemoteTextWriteResult> {
    let revision = RemoteTextRevision::from_bytes(
        b"old",
        RemoteTextMetadata {
            size: 3,
            modified_at: Some(1),
        },
    );
    service.write_text_document_path(
        &RemoteFilePath::new(path),
        "new content",
        Some(revision),
        false,
    )
}

#[test]
fn editor_save_uses_atomic_replacement_when_available() {
    let (service, files) = seeded_service(true);
    assert!(matches!(
        save(&service).unwrap(),
        RemoteTextWriteResult::Saved { .. }
    ));
    let files = files.lock().unwrap();
    assert_eq!(files.files["/file.txt"], b"new content");
    assert!(files.atomic_replace);
    assert_eq!(files.files.len(), 1);
}

#[test]
fn editor_save_through_a_symbolic_link_keeps_the_link() {
    for supports_posix_rename in [true, false] {
        let (service, files) = seeded_service(supports_posix_rename);
        files
            .lock()
            .unwrap()
            .links
            .insert("/link.txt".into(), "/file.txt".into());
        let result = save_path(&service, "/link.txt").unwrap();
        assert!(matches!(result, RemoteTextWriteResult::Saved { .. }));
        let files = files.lock().unwrap();
        assert_eq!(
            files.links.get("/link.txt").map(String::as_str),
            Some("/file.txt")
        );
        assert_eq!(files.files["/file.txt"], b"new content");
        assert_eq!(files.files.len(), 1);
    }
}

#[test]
fn editor_save_refuses_unverified_links_even_when_forced() {
    for atomic in [true, false] {
        for force in [false, true] {
            for (target, realpath, fail_lstat) in [
                ("/file.txt", None, true),
                ("/file.txt", Some("/link.txt"), false),
                ("/file.txt", Some("/other.txt"), false),
                ("/missing.txt", None, false),
            ] {
                let (service, files) = seeded_service(atomic);
                let links = {
                    let mut files = files.lock().unwrap();
                    files.links.insert("/link.txt".into(), target.into());
                    files.links.insert("/other.txt".into(), "/file.txt".into());
                    files.fail_lstat = fail_lstat;
                    files.realpath_override = realpath.map(str::to_owned);
                    files.links.clone()
                };
                let result = if force {
                    service.write_text_document_path(
                        &RemoteFilePath::new("/link.txt"),
                        "new content",
                        None,
                        true,
                    )
                } else {
                    save_path(&service, "/link.txt")
                };
                assert!(
                    result.is_err(),
                    "target={target}, realpath={realpath:?}, atomic={atomic}, force={force}"
                );
                let files = files.lock().unwrap();
                assert_eq!(files.links, links);
                assert_eq!(files.files["/file.txt"], b"old");
                assert_eq!(files.files.len(), 1);
                assert!(!files.atomic_replace);
            }
        }
    }
}

#[test]
fn editor_save_refuses_a_target_replaced_by_a_link_during_upload() {
    for atomic in [true, false] {
        let (service, files) = seeded_service(atomic);
        files.lock().unwrap().swap_target_on_create = true;
        assert!(save(&service).is_err());
        let files = files.lock().unwrap();
        assert_eq!(files.links["/file.txt"], "/moved.txt");
        assert_eq!(files.files["/moved.txt"], b"old");
        assert_eq!(files.files.len(), 1);
        assert!(!files.atomic_replace);
    }
}

#[test]
fn editor_save_through_link_restores_target_on_backup_replacement_failure() {
    let (service, files) = seeded_service(false);
    {
        let mut files = files.lock().unwrap();
        files
            .links
            .insert("/dir/link.txt".into(), "/file.txt".into());
        files.fail_replace = true;
    }
    let error = save_path(&service, "/dir/link.txt").unwrap_err();
    assert!(error.to_string().contains("replace original"));
    let files = files.lock().unwrap();
    assert_eq!(files.links["/dir/link.txt"], "/file.txt");
    assert_eq!(files.files["/file.txt"], b"old");
    assert_eq!(files.files.len(), 1);
}

#[test]
fn editor_save_uses_backup_on_older_servers() {
    let (service, files) = seeded_service(false);
    assert!(matches!(
        save(&service).unwrap(),
        RemoteTextWriteResult::Saved { .. }
    ));
    let files = files.lock().unwrap();
    assert_eq!(files.files["/file.txt"], b"new content");
    assert!(!files.atomic_replace);
    assert_eq!(files.files.len(), 1);
}

#[test]
fn editor_save_restores_original_when_replacement_fails() {
    let (service, files) = seeded_service(false);
    files.lock().unwrap().fail_replace = true;
    assert!(
        save(&service)
            .unwrap_err()
            .to_string()
            .contains("replace original")
    );
    let files = files.lock().unwrap();
    assert_eq!(files.files["/file.txt"], b"old");
    assert_eq!(files.files.len(), 1);
}

#[test]
fn editor_save_preserves_backup_when_restore_fails() {
    let (service, files) = seeded_service(false);
    {
        let mut files = files.lock().unwrap();
        files.fail_replace = true;
        files.fail_restore = true;
    }
    let error = save(&service).unwrap_err().to_string();
    let files = files.lock().unwrap();
    let backup = files
        .files
        .iter()
        .find(|(path, _)| path.contains(".nyaterm-backup-"))
        .unwrap();
    assert_eq!(backup.1, b"old");
    assert!(error.contains(backup.0));
}

#[test]
fn editor_save_reports_cleanup_warning_after_success() {
    let (service, files) = seeded_service(false);
    files.lock().unwrap().fail_cleanup = true;
    let result = save(&service).unwrap();
    let RemoteTextWriteResult::SavedWithBackup { backup_path, .. } = result else {
        panic!("expected backup warning");
    };
    let files = files.lock().unwrap();
    assert_eq!(files.files["/file.txt"], b"new content");
    assert_eq!(files.files[&backup_path], b"old");
}

#[test]
fn editor_save_restores_original_when_replacement_verification_fails() {
    let (service, files) = seeded_service(false);
    files.lock().unwrap().bad_replacement_size = true;
    assert!(
        save(&service)
            .unwrap_err()
            .to_string()
            .contains("verification")
    );
    let files = files.lock().unwrap();
    assert_eq!(files.files["/file.txt"], b"old");
    assert_eq!(files.files.len(), 1);
}

#[test]
fn editor_save_preserves_ownership_and_special_permissions_for_both_rename_paths() {
    for atomic in [false, true] {
        for (original_owner, temporary_owner) in [
            ((1000, 1000), (1000, 1000)), // ordinary user
            ((0, 0), (0, 0)),             // root's own file
            ((1000, 1001), (0, 0)),       // root editing another user's file
            ((1000, 1001), (1000, 1000)), // directory group differs
        ] {
            let (service, files) = seeded_service(atomic);
            {
                let mut files = files.lock().unwrap();
                files.temporary_owner = Some(temporary_owner);
                let attrs = files.attributes.get_mut("/file.txt").unwrap();
                attrs.uid = Some(original_owner.0);
                attrs.gid = Some(original_owner.1);
                attrs.permissions = Some(0o106755);
            }
            assert!(matches!(
                save(&service).unwrap(),
                RemoteTextWriteResult::Saved { .. }
            ));
            let files = files.lock().unwrap();
            let attrs = &files.attributes["/file.txt"];
            assert_eq!(attrs.uid, Some(original_owner.0));
            assert_eq!(attrs.gid, Some(original_owner.1));
            assert_eq!(attrs.permissions, Some(0o106755));
            assert_eq!(
                files.ownership_changes,
                usize::from(original_owner != temporary_owner)
            );
            assert_eq!(files.files.len(), 1);
        }
    }
}

#[test]
fn editor_save_of_own_file_does_not_require_chown_permission() {
    let (service, files) = seeded_service(true);
    files.lock().unwrap().deny_chown = true;
    assert!(matches!(
        save(&service).unwrap(),
        RemoteTextWriteResult::Saved { .. }
    ));
    assert_eq!(files.lock().unwrap().ownership_changes, 0);
}

#[test]
fn editor_force_save_and_legacy_save_cannot_bypass_ownership_protection() {
    for legacy in [false, true] {
        for denied in [false, true] {
            let (service, files) = seeded_service(false);
            {
                let mut files = files.lock().unwrap();
                files.temporary_owner = Some((0, 0));
                files.deny_chown = denied;
                files.rename_overwrites = legacy;
            }
            let path = RemoteFilePath::new("/file.txt");
            let result = if legacy {
                service
                    .write_text_file_path(&path, "new content", None, None, true)
                    .map(|_| ())
            } else {
                service
                    .write_text_document_path(&path, "new content", None, true)
                    .map(|_| ())
            };
            let files = files.lock().unwrap();
            assert_eq!(files.ownership_changes, 1);
            if denied {
                assert!(result.unwrap_err().to_string().contains("ownership"));
                assert_eq!(files.files["/file.txt"], b"old");
            } else {
                result.unwrap();
                assert_eq!(files.files["/file.txt"], b"new content");
                assert_eq!(files.attributes["/file.txt"].uid, Some(1000));
                assert_eq!(files.attributes["/file.txt"].gid, Some(1000));
            }
            assert_eq!(files.files.len(), 1);
        }
    }
}

#[test]
fn editor_save_leaves_original_untouched_when_attributes_cannot_be_preserved() {
    for atomic in [false, true] {
        for failure in [
            "denied",
            "ignored ownership",
            "ignored mode",
            "missing ownership",
            "missing mode",
        ] {
            let (service, files) = seeded_service(atomic);
            {
                let mut files = files.lock().unwrap();
                files.temporary_owner = Some((0, 0));
                match failure {
                    "denied" => files.deny_chown = true,
                    "ignored ownership" => files.ignore_chown = true,
                    "ignored mode" => files.ignore_chmod = true,
                    "missing ownership" => {
                        // SFTP v3 carries uid/gid together under one flag.
                        let attrs = files.attributes.get_mut("/file.txt").unwrap();
                        attrs.uid = None;
                        attrs.gid = None;
                    }
                    "missing mode" => {
                        files.attributes.get_mut("/file.txt").unwrap().permissions = None
                    }
                    _ => unreachable!(),
                }
            }
            let original = files.lock().unwrap().attributes["/file.txt"].clone();
            assert!(save(&service).is_err(), "{failure}, atomic={atomic}");
            let files = files.lock().unwrap();
            assert_eq!(files.files["/file.txt"], b"old");
            assert_eq!(files.attributes["/file.txt"].uid, original.uid);
            assert_eq!(files.attributes["/file.txt"].gid, original.gid);
            assert_eq!(
                files.attributes["/file.txt"].permissions,
                original.permissions
            );
            assert!(!files.atomic_replace);
            assert_eq!(files.files.len(), 1);
        }
    }
}

#[test]
fn write_text_file_creates_missing_files_and_replaces_existing_ones() {
    for supports_posix_rename in [false, true] {
        let (service, files) = seeded_service(supports_posix_rename);
        let created = service
            .write_text_file_path(
                &RemoteFilePath::new("/new.txt"),
                "created",
                None,
                None,
                false,
            )
            .unwrap();
        assert!(matches!(
            created,
            SftpWriteTextResult::Saved { size: 7, .. }
        ));
        let replaced = service
            .write_text_file_path(
                &RemoteFilePath::new("/file.txt"),
                "new content",
                None,
                None,
                false,
            )
            .unwrap();
        assert!(matches!(
            replaced,
            SftpWriteTextResult::Saved { size: 11, .. }
        ));

        let files = files.lock().unwrap();
        assert_eq!(files.files["/new.txt"], b"created");
        assert_eq!(files.files["/file.txt"], b"new content");
        assert_eq!(files.attributes["/file.txt"].permissions, Some(0o100644));
        assert_eq!(
            files.files.len(),
            2,
            "temporary and backup files are cleaned up"
        );
    }
}

#[test]
fn write_text_file_reports_a_conflict_when_an_expected_file_is_missing() {
    let (service, files) = seeded_service(true);
    let result = service
        .write_text_file_path(
            &RemoteFilePath::new("/new.txt"),
            "created",
            None,
            Some(3),
            false,
        )
        .unwrap();
    assert!(matches!(result, SftpWriteTextResult::Conflict { .. }));
    assert!(!files.lock().unwrap().files.contains_key("/new.txt"));
}

#[test]
fn encoded_sftp_documents_keep_bom_and_raw_revision_through_replacement() {
    use nyaterm_core::file_encoding::{FileEncoding, FileReadEncoding, FileTextFormat};
    for (atomic, omit_mtime) in [(true, false), (false, false), (true, true)] {
        let (service, files) = seeded_service(atomic);
        files.lock().unwrap().omit_mtime = omit_mtime;
        let path = RemoteFilePath::new("/file.txt");
        let format = FileTextFormat {
            encoding: FileEncoding::Utf16Le,
            bom: true,
        };
        let original = format.encode("中文\r\n", 1024).unwrap();
        files
            .lock()
            .unwrap()
            .files
            .insert("/file.txt".into(), original.clone());
        let document = service
            .read_document_bytes(&path, 1024)
            .unwrap()
            .decode(FileReadEncoding::Auto)
            .unwrap();
        assert_eq!(document.format, format);
        assert_eq!(
            document.document.revision.content_sha256,
            RemoteTextRevision::from_bytes(&original, document.document.revision.metadata.clone())
                .content_sha256
        );
        let edited = format.encode("修改\r\n", 1024).unwrap();
        let result = service
            .write_document_bytes(&path, &edited, Some(document.document.revision), false)
            .unwrap();
        let RemoteTextWriteResult::Saved { revision } = result else {
            panic!("expected saved document");
        };
        assert_eq!(files.lock().unwrap().files["/file.txt"], edited);
        assert_eq!(files.lock().unwrap().files.len(), 1);
        assert_eq!(
            service.read_document_bytes(&path, 1024).unwrap().revision,
            revision
        );
        files
            .lock()
            .unwrap()
            .files
            .insert("/file.txt".into(), original);
        assert_eq!(
            service
                .write_document_bytes(&path, &edited, Some(revision), false)
                .unwrap(),
            RemoteTextWriteResult::Conflict
        );
    }
}
