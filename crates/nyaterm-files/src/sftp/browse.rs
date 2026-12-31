mod hints;
mod identities;
pub(super) use hints::ListingHints;
mod pool;
#[cfg(test)]
mod tests;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures::StreamExt;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use crate::file_browser::browse::{BrowseEvent, BrowseSink};
use crate::sftp::remote_metadata::{attrs_to_sftp_file_type, remote_file_path_bytes};
use crate::sftp::transfer_paths::remote_join;
use crate::sftp::{
    RemoteFilePath, SftpFileEntry, SftpFileType, SftpPathCodec, SftpService, SftpTransferControl,
};

/// Budget for the optional owner/group name lookup of one directory listing.
const IDENTITY_BUDGET: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct BrowseResources {
    pool: Arc<pool::Pool>,
    identities: identities::IdentityCache,
}

impl std::fmt::Debug for BrowseResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowseResources").finish_non_exhaustive()
    }
}

impl BrowseResources {
    pub(super) async fn prime_identities(
        &self,
        sftp: &russh_sftp::client::SftpSession,
        uids: &HashSet<u32>,
        gids: &HashSet<u32>,
    ) {
        // Bound the time spent on optional metadata while holding a channel.
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            self.identities.prime(sftp, uids, gids),
        )
        .await;
    }

    pub(super) fn apply_hints(&self, hints: ListingHints) {
        self.identities.apply_hints(hints);
    }

    pub(super) fn list_identities(
        &self,
        service: &SftpService,
        database: &'static str,
    ) -> anyhow::Result<Vec<crate::sftp::SftpRemoteIdentity>> {
        self.identities.catalog(service, database)
    }
}

impl SftpService {
    pub(super) fn resolve_identities(
        &self,
        uids: HashSet<u32>,
        gids: HashSet<u32>,
    ) -> (HashMap<u32, String>, HashMap<u32, String>) {
        let Ok(runtime) = self.export_runtime() else {
            return Default::default();
        };
        runtime.block_on(self.browse.identities.resolve_listing(
            self,
            uids,
            gids,
            &SftpTransferControl::new(),
            IDENTITY_BUDGET,
        ))
    }

    pub(crate) fn browse_directory(
        &self,
        path: &RemoteFilePath,
        control: SftpTransferControl,
        sink: BrowseSink,
    ) -> anyhow::Result<()> {
        let service = self.clone();
        let path = path.clone();
        let cancel = control.clone();
        let listing_sink = sink.clone();
        let listing_control = cancel.clone();
        let (uids, gids) = self.run_controlled_operation(control, false, async move {
            let result = service
                .browse_entries(&path, &listing_control, &listing_sink)
                .await;
            if result.is_err()
                && let Some(state) = &service.compatibility
            {
                state.evict_failed_session().await;
            }
            result
        })?;
        // Release the compatibility gate before independent exec enrichment.
        self.export_runtime()?.block_on(async {
            // Owner/group names are decoration: never hold a listing open for
            // a command channel that may be refused or throttled remotely.
            let (owners, groups) = self
                .browse
                .identities
                .resolve_listing(self, uids, gids, &cancel, IDENTITY_BUDGET)
                .await;
            cancel.check_cancelled()?;
            sink(BrowseEvent::Identities { owners, groups });
            Ok(())
        })
    }

    async fn browse_entries(
        &self,
        path: &RemoteFilePath,
        control: &SftpTransferControl,
        sink: &BrowseSink,
    ) -> anyhow::Result<(HashSet<u32>, HashSet<u32>)> {
        let codec = SftpPathCodec::from_ssh_config(&self.config)?;
        let raw = remote_file_path_bytes(&codec, path)?;
        let factory = self.session_factory();
        let lease = self.browse.pool.acquire(&factory, control).await?;
        let sftp = &lease.session().sftp;
        let depth = if self.config.sftp.compatibility_mode {
            1
        } else {
            self.config
                .sftp
                .pipeline_depth
                .map_or(8, |n| n.clamp(1, 16) as usize)
        };
        let mut directory = control
            .until_cancelled(sftp.open_dir_stream(raw, depth))
            .await??;
        let mut links = Vec::new();
        let mut hints = ListingHints::default();
        let mut uids = HashSet::new();
        let mut gids = HashSet::new();
        loop {
            let batch = control
                .until_cancelled(tokio::time::timeout(
                    Duration::from_secs(60),
                    directory.next_batch(),
                ))
                .await???;
            let Some(batch) = batch else { break };
            let mut entries = Vec::new();
            for entry in batch {
                let name_bytes = entry.file_name_bytes();
                anyhow::ensure!(
                    !name_bytes.contains(&b'/') && !name_bytes.contains(&0),
                    "invalid directory entry"
                );
                let name = codec.decode_path_lossy(name_bytes);
                let raw_path = entry.path_bytes();
                let attrs = entry.metadata();
                let file_type = attrs_to_sftp_file_type(&attrs);
                if self.config.runtime_mode
                    == nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp
                {
                    hints.observe(entry.longname(), &attrs);
                }
                uids.extend(attrs.uid);
                gids.extend(attrs.gid);
                let entry = SftpFileEntry {
                    mtp_object: None,
                    path: remote_join(&path.display_path, &name),
                    name,
                    file_type,
                    size: attrs.size,
                    permissions: attrs.permissions,
                    owner: attrs.uid.map(|id| id.to_string()).unwrap_or_default(),
                    group: attrs.gid.map(|id| id.to_string()).unwrap_or_default(),
                    modified_at: attrs.mtime,
                    raw_path_token: Some(URL_SAFE_NO_PAD.encode(&raw_path)),
                    symlink_target_is_directory: false,
                };
                if file_type == SftpFileType::Symlink {
                    links.push((entry.identity_key(), raw_path));
                }
                entries.push(entry);
            }
            if !entries.is_empty() {
                sink(BrowseEvent::Entries(entries));
            }
        }
        let concurrency = if self.config.sftp.compatibility_mode {
            1
        } else {
            16
        };
        let mut resolved = futures::stream::iter(links.into_iter().map(|(key, raw)| async move {
            let result = control.until_cancelled(sftp.metadata_bytes(raw)).await?;
            let directory = result
                .ok()
                .is_some_and(|attrs| attrs_to_sftp_file_type(&attrs) == SftpFileType::Directory);
            Ok::<_, anyhow::Error>((key, directory))
        }))
        .buffer_unordered(concurrency);
        while let Some(link) = resolved.next().await {
            sink(BrowseEvent::Links(vec![link?]));
        }
        drop(resolved);
        drop(directory);
        control.check_cancelled()?;
        sink(BrowseEvent::Complete);
        control
            .until_cancelled(self.browse.prime_identities(sftp, &uids, &gids))
            .await?;
        self.browse.apply_hints(hints);
        lease.recycle();
        Ok((uids, gids))
    }
}
