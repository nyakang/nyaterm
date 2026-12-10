//! Incremental, cancellable browsing. Complete-list consumers retain `list_dir_path`.
use std::collections::HashMap;
use std::sync::Arc;

use crate::file_browser::FileBrowserService;
use crate::sftp::{RemoteFilePath, SftpFileEntry, SftpTransferControl};

pub enum BrowseEvent {
    Entries(Vec<SftpFileEntry>),
    /// Raw identity and the resolved directory flag. A failed STAT resolves to false.
    Links(Vec<(String, bool)>),
    /// Enumeration and link classification are complete; names may arrive later.
    Complete,
    Identities {
        owners: HashMap<u32, String>,
        groups: HashMap<u32, String>,
    },
}

pub type BrowseSink = Arc<dyn Fn(BrowseEvent) + Send + Sync>;

impl FileBrowserService {
    /// Browsing admission policy, available without probing the remote server.
    pub fn browse_parallelism(&self) -> usize {
        match self {
            Self::Remote(service) => service.browse_parallelism(),
            _ => 2,
        }
    }
    pub fn browse_directory(
        &self,
        path: &RemoteFilePath,
        control: SftpTransferControl,
        sink: BrowseSink,
    ) -> anyhow::Result<()> {
        control.check_cancelled()?;
        if let Self::Remote(service) = self {
            return service.browse_directory(path, control, sink);
        }
        let entries = self.list_dir_path(path)?;
        control.check_cancelled()?;
        // Other backends already return resolved link metadata.
        let links = entries
            .iter()
            .filter(|entry| entry.is_symlink())
            .map(|entry| (entry.identity_key(), entry.is_directory()))
            .collect();
        sink(BrowseEvent::Entries(entries));
        sink(BrowseEvent::Links(links));
        sink(BrowseEvent::Complete);
        Ok(())
    }
}
