//! MTP object navigation and Local ↔ MTP copy policy; no presentation dependencies.
use crate::sftp::{RemoteFilePath, SftpFileEntry, SftpFileProperties, SftpFileType};
use nyaterm_android::mtp::{Client, Entry, ErrorCode, ObjectId};
use nyaterm_core::models::android::mtp::MtpObjectRef;
use std::sync::Arc;

pub mod copy;
#[derive(Debug)]
pub struct MtpFileService {
    pub client: Arc<Client>,
}
impl MtpFileService {
    pub fn new(client: Arc<Client>) -> Self {
        Self { client }
    }
    pub fn is_valid(&self) -> bool {
        self.client.is_valid()
    }
    fn object(&self, reference: &MtpObjectRef) -> anyhow::Result<ObjectId> {
        anyhow::ensure!(
            self.is_valid() && reference.generation == self.client.generation(),
            nyaterm_android::mtp::Error::Disconnected
        );
        Ok(ObjectId {
            storage: reference.storage.clone(),
            object: reference.object.clone(),
        })
    }
    fn reference(&self, id: ObjectId, child: Option<String>) -> Arc<MtpObjectRef> {
        Arc::new(MtpObjectRef {
            generation: self.client.generation(),
            storage: id.storage,
            object: id.object,
            child,
        })
    }
    pub fn resolve(&self, path: &RemoteFilePath) -> anyhow::Result<Option<ObjectId>> {
        if let Some(reference) = &path.mtp_object {
            let id = self.object(reference)?;
            return if let Some(name) = &reference.child {
                self.find(Some(&id), name).map(|entry| Some(entry.id))
            } else {
                Ok(Some(id))
            };
        }
        anyhow::ensure!(
            path.raw_path_token.is_none() && path.display_path.starts_with('/'),
            ErrorCode::InvalidData
        );
        let mut parent = None;
        let components: Vec<_> = path
            .display_path
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        anyhow::ensure!(components.len() <= 256, ErrorCode::LimitExceeded);
        for component in components {
            parent = Some(self.find(parent.as_ref(), component)?.id);
        }
        Ok(parent)
    }
    fn find(&self, parent: Option<&ObjectId>, name: &str) -> anyhow::Result<Entry> {
        anyhow::ensure!(valid_name(name), ErrorCode::InvalidData);
        let mut found = self
            .client
            .list(parent)?
            .into_iter()
            .filter(|entry| entry.name == name);
        let entry = found.next().ok_or(ErrorCode::NotFound)?;
        anyhow::ensure!(found.next().is_none(), ErrorCode::InvalidData);
        Ok(entry)
    }
    pub fn entry(&self, parent: &str, entry: Entry) -> SftpFileEntry {
        SftpFileEntry {
            path: format!("{}/{}", parent.trim_end_matches('/'), entry.name),
            name: entry.name,
            file_type: if entry.directory {
                SftpFileType::Directory
            } else {
                SftpFileType::File
            },
            size: entry.size,
            modified_at: entry.modified.and_then(|n| u32::try_from(n).ok()),
            permissions: None,
            owner: String::new(),
            group: String::new(),
            raw_path_token: None,
            mtp_object: Some(self.reference(entry.id, None)),
            symlink_target_is_directory: false,
        }
    }
    pub fn list(&self, path: &RemoteFilePath) -> anyhow::Result<Vec<SftpFileEntry>> {
        let id = self.resolve(path)?;
        let entries = self.client.list(id.as_ref())?;
        let mut names = std::collections::HashSet::new();
        for entry in &entries {
            anyhow::ensure!(
                valid_name(&entry.name) && names.insert(&entry.name),
                ErrorCode::InvalidData
            );
        }
        Ok(entries
            .into_iter()
            .map(|entry| self.entry(&path.display_path, entry))
            .collect())
    }
    pub fn child_path(
        &self,
        parent: &RemoteFilePath,
        name: &str,
    ) -> anyhow::Result<RemoteFilePath> {
        anyhow::ensure!(valid_name(name), ErrorCode::InvalidData);
        let id = self.resolve(parent)?.ok_or(ErrorCode::Unsupported)?;
        Ok(RemoteFilePath {
            display_path: format!("{}/{}", parent.display_path.trim_end_matches('/'), name),
            raw_path_token: None,
            mtp_object: Some(self.reference(id, Some(name.into()))),
        })
    }
    pub fn destination(&self, path: &RemoteFilePath) -> anyhow::Result<(ObjectId, String)> {
        if let Some(reference) = &path.mtp_object {
            let id = self.object(reference)?;
            return Ok((id, reference.child.clone().ok_or(ErrorCode::Unsupported)?));
        }
        let (parent, name) = path
            .display_path
            .rsplit_once('/')
            .ok_or(ErrorCode::InvalidData)?;
        anyhow::ensure!(valid_name(name), ErrorCode::InvalidData);
        let parent = RemoteFilePath::new(if parent.is_empty() { "/" } else { parent });
        Ok((
            self.resolve(&parent)?.ok_or(ErrorCode::Unsupported)?,
            name.into(),
        ))
    }
    pub fn mkdir(&self, path: &RemoteFilePath) -> anyhow::Result<()> {
        let (parent, name) = self.destination(path)?;
        self.client.mkdir(&parent, &name)?;
        Ok(())
    }
    pub fn properties(&self, path: &RemoteFilePath) -> anyhow::Result<SftpFileProperties> {
        let entry = match self.resolve(path)? {
            Some(id) => self.client.stat(&id)?,
            None => Entry {
                id: ObjectId {
                    storage: String::new(),
                    object: String::new(),
                },
                name: String::new(),
                directory: true,
                size: None,
                modified: None,
            },
        };
        Ok(SftpFileProperties {
            name: entry.name,
            path: path.display_path.clone(),
            file_type: if entry.directory {
                SftpFileType::Directory
            } else {
                SftpFileType::File
            },
            size: entry.size,
            permissions: None,
            permissions_symbolic: String::new(),
            owner: String::new(),
            group: String::new(),
            uid: None,
            gid: None,
            modified_at: entry.modified.and_then(|n| u32::try_from(n).ok()),
            accessed_at: None,
            raw_path_token: None,
            mtp_object: path.mtp_object.clone(),
            symlink_target: None,
            symlink_target_is_directory: false,
        })
    }
}
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 4096
        && !name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
}

#[cfg(all(test, unix))]
mod tests;
