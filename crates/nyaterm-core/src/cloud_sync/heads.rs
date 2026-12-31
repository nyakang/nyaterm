use std::collections::{BTreeMap, HashSet};

use crate::portable_snapshot::SnapshotSyncClock;
use serde::{Deserialize, Serialize};

use super::{
    CloudLocalStore, CloudSyncError, CloudSyncRemote, CompatibilityPointerCandidate,
    LocalCloudSyncOptions, RemoteSyncPointer, SYNC_LATEST_FILE, SYNC_SNAPSHOTS_DIR,
    conflict_preview, load_sync_pointer_from_remote, remote_path,
};

pub(super) const HEADS_DIR: &str = "sync/heads/";
const MAX_HEAD_BYTES: usize = 64 * 1024;
const MAX_DEVICES: usize = 256;

pub(super) struct RemoteHeads {
    pub compatibility: Option<RemoteSyncPointer>,
    // A damaged pointer can be superseded only while its exact bytes and the
    // committed device records that made it safe to ignore remain unchanged.
    damaged_pointer_digest: Option<String>,
    pub selected: Option<RemoteSyncPointer>,
    pub concurrent: bool,
    heads: Vec<RemoteSyncPointer>,
}

impl RemoteHeads {
    pub(super) fn ensure_unchanged(
        &self,
        store: &dyn CloudLocalStore,
        remote: &dyn CloudSyncRemote,
        root: &str,
    ) -> Result<(), CloudSyncError> {
        if let Some(digest) = &self.damaged_pointer_digest {
            let mut current = read_device_heads(remote, root)?;
            current.sort_by(|a, b| a.revision_id.cmp(&b.revision_id));
            if current != self.heads
                || remote
                    .read_if_exists(&remote_path(root, SYNC_LATEST_FILE))?
                    .as_deref()
                    .map(super::protocol::sha256_hex)
                    .as_ref()
                    != Some(digest)
            {
                return Err(CloudSyncError::StaleRemoteRevision);
            }
            return Ok(());
        }
        let actual = load_sync_pointer_from_remote(store, remote, root)?;
        let expected_revision = self.compatibility.as_ref().map(|p| p.revision_id.clone());
        let actual_revision = actual.map(|p| p.revision_id);
        if expected_revision != actual_revision {
            return Err(CloudSyncError::ConcurrentUpdate {
                expected_revision,
                actual_revision,
            });
        }
        Ok(())
    }

    pub(super) fn maximal(&self) -> Vec<RemoteSyncPointer> {
        self.heads
            .iter()
            .filter(|head| !self.heads.iter().any(|other| dominates(other, head)))
            .cloned()
            .collect()
    }

    pub(super) fn observed_revisions(&self) -> Vec<String> {
        let mut revisions: Vec<_> = self.maximal().into_iter().map(|p| p.revision_id).collect();
        revisions.sort();
        revisions
    }

    pub fn require_single(
        &self,
        options: &LocalCloudSyncOptions,
        provider: &str,
        local_hash: &str,
    ) -> Result<(), CloudSyncError> {
        if self.concurrent {
            let mut preview = conflict_preview(
                options,
                provider,
                local_hash,
                self.selected.as_ref().expect("concurrent heads"),
            );
            preview.message = "Multiple devices published concurrent snapshots. Both branches are retained; explicitly choose local or cloud to resolve them.".into();
            return Err(CloudSyncError::Conflict(Box::new(preview)));
        }
        Ok(())
    }

    pub fn next_clock(
        &self,
        previous: Option<&SnapshotSyncClock>,
        device: &str,
    ) -> Result<SnapshotSyncClock, CloudSyncError> {
        let mut clock = previous.cloned().unwrap_or_default();
        for head in &self.heads {
            if let Some(other) = &head.sync_clock {
                clock.merge(other);
            }
        }
        if let Some(legacy) = self
            .compatibility
            .as_ref()
            .filter(|head| head.sync_clock.is_none())
        {
            clock.legacy_revision = Some(legacy.revision_id.clone());
        }
        let next = clock
            .counters
            .get(device)
            .copied()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| CloudSyncError::Remote("cloud sync device counter exhausted".into()))?;
        clock.counters.insert(device.into(), next);
        validate_clock(&clock)?;
        Ok(clock)
    }
}

pub(super) fn device_head_path(root: &str, device: &str) -> String {
    remote_path(
        root,
        &format!(
            "{HEADS_DIR}{}.json",
            super::protocol::sha256_hex(device.as_bytes())
        ),
    )
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct DeviceHead {
    device_id: String,
    committed: Option<RemoteSyncPointer>,
    pending_revision: Option<String>,
}

fn read_records(
    remote: &dyn CloudSyncRemote,
    root: &str,
) -> Result<Vec<DeviceHead>, CloudSyncError> {
    let prefix = remote_path(root, HEADS_DIR);
    let paths = remote.list_files(&prefix)?;
    if paths.len() > MAX_DEVICES * 2 {
        return Err(CloudSyncError::Remote(
            "too many cloud sync device heads".into(),
        ));
    }
    let mut records = Vec::new();
    for path in paths {
        if !path.starts_with(&prefix) || !path.ends_with(".json") {
            continue;
        }
        let Some(bytes) = remote.read_if_exists(&path)? else {
            continue;
        };
        let record = decode_record(&bytes)?;
        let expected_path = if record.committed.is_none() && record.pending_revision.is_some() {
            pending_head_path(root, &record.device_id)
        } else {
            device_head_path(root, &record.device_id)
        };
        if path != expected_path {
            return Err(CloudSyncError::Remote(
                "cloud sync device head path does not match its device".into(),
            ));
        }
        records.push(record);
    }
    records.sort_by(|a, b| {
        a.device_id
            .cmp(&b.device_id)
            .then_with(|| a.pending_revision.cmp(&b.pending_revision))
    });
    Ok(records)
}

fn decode_record(bytes: &[u8]) -> Result<DeviceHead, CloudSyncError> {
    if bytes.len() > MAX_HEAD_BYTES {
        return Err(CloudSyncError::Remote(
            "cloud sync device head is too large".into(),
        ));
    }
    let record: DeviceHead = serde_json::from_slice(bytes)?;
    if let Some(head) = &record.committed {
        if head.device_id != record.device_id {
            return Err(CloudSyncError::Remote(
                "cloud sync device identity mismatch".into(),
            ));
        }
        validate_clock(head.sync_clock.as_ref().ok_or_else(|| {
            CloudSyncError::Remote("cloud sync device head has no causal clock".into())
        })?)?;
    }
    Ok(record)
}

pub(super) fn read_device_heads(
    remote: &dyn CloudSyncRemote,
    root: &str,
) -> Result<Vec<RemoteSyncPointer>, CloudSyncError> {
    Ok(read_records(remote, root)?
        .into_iter()
        .filter_map(|record| record.committed)
        .collect())
}

/// Register the staged object before uploading it. Even capacity-pressure GC
/// must not delete another writer's verified but not-yet-published snapshot.
pub(super) fn stage(
    remote: &dyn CloudSyncRemote,
    root: &str,
    device: &str,
    revision: &str,
) -> Result<(), CloudSyncError> {
    // A separate marker cannot roll back a committed head if the provider
    // serves a stale read, or if cancellation interrupts staging.
    write_record(
        remote,
        &pending_head_path(root, device),
        &DeviceHead {
            device_id: device.into(),
            committed: None,
            pending_revision: Some(revision.into()),
        },
    )
}

pub(super) fn pending_head_path(root: &str, device: &str) -> String {
    remote_path(
        root,
        &format!(
            "{HEADS_DIR}{}.pending.json",
            super::protocol::sha256_hex(device.as_bytes())
        ),
    )
}

pub(super) fn read(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
) -> Result<RemoteHeads, CloudSyncError> {
    read_inner(local_store, remote, root, None)
}

pub(super) fn read_with_password(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: &str,
) -> Result<RemoteHeads, CloudSyncError> {
    read_inner(local_store, remote, root, Some(password))
}

enum PointerRead {
    Missing,
    Valid(RemoteSyncPointer),
    Damaged(Vec<u8>, CloudSyncError),
}

fn read_pointer(
    store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
) -> Result<PointerRead, CloudSyncError> {
    let Some(bytes) = remote.read_if_exists(&remote_path(root, SYNC_LATEST_FILE))? else {
        return Ok(PointerRead::Missing);
    };
    match store.decode_sync_pointer(&bytes) {
        Ok(pointer) => Ok(PointerRead::Valid(pointer)),
        Err(error @ (CloudSyncError::PortableSnapshot(_) | CloudSyncError::Json(_))) => {
            Ok(PointerRead::Damaged(bytes, error))
        }
        Err(error) => Err(error),
    }
}

fn read_inner(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: Option<&str>,
) -> Result<RemoteHeads, CloudSyncError> {
    let mut heads = read_device_heads(remote, root)?;
    let mut damaged_pointer_digest = None;
    let compatibility = match read_pointer(local_store, remote, root)? {
        PointerRead::Missing => None,
        PointerRead::Valid(pointer) => Some(pointer),
        PointerRead::Damaged(bytes, _) if !heads.is_empty() => {
            damaged_pointer_digest = Some(super::protocol::sha256_hex(&bytes));
            None
        }
        PointerRead::Damaged(bytes, error) => {
            let password = password.ok_or(error)?;
            Some(rebuild_pointer(
                local_store,
                remote,
                root,
                password,
                None,
                Some(&bytes),
            )?)
        }
    };
    if let Some(latest) = &compatibility {
        heads.push(latest.clone());
    }
    let mut unique = BTreeMap::new();
    for head in heads {
        if let Some(previous) = unique.insert(head.revision_id.clone(), head.clone())
            && previous != head
        {
            return Err(CloudSyncError::Remote(
                "conflicting metadata for the same cloud revision".into(),
            ));
        }
    }
    let heads: Vec<_> = unique.into_values().collect();
    let maximal: Vec<_> = heads
        .iter()
        .filter(|head| !heads.iter().any(|other| dominates(other, head)))
        .collect();
    let selected = compatibility
        .as_ref()
        .and_then(|latest| {
            maximal
                .iter()
                .find(|head| head.revision_id == latest.revision_id)
                .copied()
        })
        .or_else(|| maximal.last().copied())
        .cloned();
    remote.observe(super::io::CloudSyncIoEvent::HeadsChecked);
    Ok(RemoteHeads {
        compatibility,
        damaged_pointer_digest,
        selected,
        concurrent: maximal.len() > 1,
        heads,
    })
}

pub(super) fn scan_compatibility_pointer_candidates(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: &str,
) -> Result<Vec<CompatibilityPointerCandidate>, CloudSyncError> {
    if matches!(
        read_pointer(local_store, remote, root)?,
        PointerRead::Valid(_)
    ) {
        return Ok(Vec::new());
    }
    let records = read_records(remote, root)?;
    scan_candidates(local_store, remote, root, password, &records)
}

fn scan_candidates(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: &str,
    records: &[DeviceHead],
) -> Result<Vec<CompatibilityPointerCandidate>, CloudSyncError> {
    // Uploads precede commit. Even a valid snapshot with a newer clock may
    // belong to an abandoned upload whose pending marker was later reused.
    let committed: Vec<_> = records
        .iter()
        .filter_map(|r| r.committed.as_ref())
        .collect();
    if !committed.is_empty() {
        let mut candidates = Vec::new();
        for head in &committed {
            if committed.iter().any(|other| dominates(other, head)) {
                continue;
            }
            if head.revision_id.is_empty() || head.revision_id.contains(['/', '\\']) {
                return Err(CloudSyncError::StaleRemoteRevision);
            }
            let path = remote_path(root, &super::legacy_sync_snapshot_file(&head.revision_id));
            let bytes =
                remote
                    .read_if_exists(&path)?
                    .ok_or_else(|| CloudSyncError::SnapshotMissing {
                        revision: head.revision_id.clone(),
                    })?;
            let snapshot = super::protocol::decode_and_validate_remote_snapshot(
                local_store,
                &bytes,
                password,
                &path,
                head,
            )?;
            if snapshot.meta.device_id != head.device_id {
                return Err(CloudSyncError::StaleRemoteRevision);
            }
            candidates.push(CompatibilityPointerCandidate {
                pointer: (*head).clone(),
                bytes: bytes.len(),
            });
        }
        return Ok(candidates);
    }

    // Older stores may only have snapshots. Exclude staged revisions before
    // comparing clocks so an interrupted upload cannot hide a valid branch.
    let pending: HashSet<_> = records
        .iter()
        .filter_map(|r| r.pending_revision.as_deref())
        .collect();
    let prefix = remote_path(root, SYNC_SNAPSHOTS_DIR);
    let mut candidates = Vec::new();
    for path in remote.list_files(&prefix)? {
        let Some(revision) = path
            .strip_prefix(&prefix)
            .and_then(|name| name.strip_suffix(".redb.enc"))
        else {
            continue;
        };
        if pending.contains(revision) {
            continue;
        }
        let Some(bytes) = remote.read_if_exists(&path)? else {
            continue;
        };
        let snapshot = match local_store.decode_sync_snapshot(&bytes, password) {
            Ok(snapshot) if snapshot.meta.revision_id == revision => snapshot,
            Ok(_) | Err(CloudSyncError::PortableSnapshot(_) | CloudSyncError::Json(_)) => continue,
            Err(error) => return Err(error),
        };
        candidates.push(CompatibilityPointerCandidate {
            pointer: super::protocol::pointer_from_snapshot(&snapshot),
            bytes: bytes.len(),
        });
    }
    Ok(candidates
        .iter()
        .filter(|candidate| {
            !candidates.iter().any(|other| {
                other.pointer.revision_id != candidate.pointer.revision_id
                    && dominates(&other.pointer, &candidate.pointer)
            })
        })
        .cloned()
        .collect())
}

pub(super) fn repair_compatibility_pointer(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: &str,
    revision: &str,
) -> Result<RemoteSyncPointer, CloudSyncError> {
    let bytes = match read_pointer(local_store, remote, root)? {
        PointerRead::Valid(_) => return Err(CloudSyncError::StaleRemoteRevision),
        PointerRead::Damaged(bytes, _) => Some(bytes),
        PointerRead::Missing => None,
    };
    rebuild_pointer(
        local_store,
        remote,
        root,
        password,
        Some(revision),
        bytes.as_deref(),
    )
}

fn rebuild_pointer(
    local_store: &dyn CloudLocalStore,
    remote: &dyn CloudSyncRemote,
    root: &str,
    password: &str,
    revision: Option<&str>,
    original: Option<&[u8]>,
) -> Result<RemoteSyncPointer, CloudSyncError> {
    let records = read_records(remote, root)?;
    let candidates = scan_candidates(local_store, remote, root, password, &records)?;
    let path = remote_path(root, SYNC_LATEST_FILE);
    if revision.is_none()
        && (candidates.len() != 1 || records.iter().any(|r| r.committed.is_some()))
    {
        return Err(CloudSyncError::CompatibilityPointerNeedsRepair {
            path,
            candidates: candidates.len(),
        });
    }
    let pointer = candidates
        .into_iter()
        .find(|c| revision.is_none_or(|id| c.pointer.revision_id == id))
        .ok_or(CloudSyncError::StaleRemoteRevision)?
        .pointer;
    if read_records(remote, root)? != records
        || remote.read_if_exists(&path)?.as_deref() != original
    {
        return Err(CloudSyncError::StaleRemoteRevision);
    }
    super::write_sync_pointer(local_store, remote, root, &pointer)?;
    Ok(pointer)
}

fn dominates(new: &RemoteSyncPointer, old: &RemoteSyncPointer) -> bool {
    match (&new.sync_clock, &old.sync_clock) {
        (Some(new), Some(old)) => new.strictly_dominates(old),
        (Some(new), None) => new.legacy_revision.as_deref() == Some(&old.revision_id),
        _ => false,
    }
}

fn validate_clock(clock: &SnapshotSyncClock) -> Result<(), CloudSyncError> {
    if clock.counters.is_empty()
        || clock.counters.len() > MAX_DEVICES
        || clock
            .counters
            .iter()
            .any(|(device, count)| device.is_empty() || device.len() > 256 || *count == 0)
    {
        return Err(CloudSyncError::Remote(
            "invalid cloud sync causal clock".into(),
        ));
    }
    Ok(())
}

pub(super) fn publish(
    remote: &dyn CloudSyncRemote,
    root: &str,
    head: &RemoteSyncPointer,
) -> Result<(), CloudSyncError> {
    write_record(
        remote,
        &device_head_path(root, &head.device_id),
        &DeviceHead {
            device_id: head.device_id.clone(),
            committed: Some(head.clone()),
            pending_revision: None,
        },
    )?;
    let _ = remote.delete(&pending_head_path(root, &head.device_id));
    Ok(())
}

fn write_record(
    remote: &dyn CloudSyncRemote,
    path: &str,
    record: &DeviceHead,
) -> Result<(), CloudSyncError> {
    let bytes = serde_json::to_vec(record)?;
    if bytes.len() > MAX_HEAD_BYTES {
        return Err(CloudSyncError::Remote(
            "cloud sync device head is too large".into(),
        ));
    }
    remote.write(path, &bytes)?;
    for attempt in 0..super::protocol::READBACK_VERIFY_ATTEMPTS {
        if remote.read_if_exists(path)?.as_deref() == Some(bytes.as_slice()) {
            return Ok(());
        }
        if attempt + 1 < super::protocol::READBACK_VERIFY_ATTEMPTS {
            super::protocol::readback_backoff(attempt);
        }
    }
    Err(CloudSyncError::Remote(
        "cloud sync device commit could not be verified".into(),
    ))
}

pub(super) fn protected_revisions(
    remote: &dyn CloudSyncRemote,
    root: &str,
) -> Result<HashSet<String>, CloudSyncError> {
    Ok(read_records(remote, root)?
        .into_iter()
        .flat_map(|record| {
            record
                .committed
                .map(|head| head.revision_id)
                .into_iter()
                .chain(record.pending_revision)
        })
        .collect())
}
