use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{
    ConcurrentUpdateRemote, MemoryRemote, OptionsTestLocalStore, options, unique_temp_dir,
};
use crate::CloudLocalStore;
use crate::cloud_sync::{
    CloudSyncError, CloudSyncRemote, CloudSyncState, RemoteSyncPointer, SYNC_LATEST_FILE, heads,
    probe_remote_sync, push_snapshot_with_remote, remote_path, write_sync_pointer,
};
use crate::portable_snapshot::SnapshotSyncClock;

fn snapshot_bytes(
    store: &OptionsTestLocalStore<'_>,
    revision: &str,
    device: &str,
    counters: &[(&str, u64)],
) -> Vec<u8> {
    let mut snapshot = crate::portable_snapshot::RawPortableSnapshot::sync(device, "test");
    snapshot.meta.revision_id = revision.into();
    snapshot.meta.sync_clock = Some(SnapshotSyncClock {
        counters: counters.iter().map(|(id, n)| ((*id).into(), *n)).collect(),
        ..Default::default()
    });
    snapshot.recalculate_hash().unwrap();
    store.encode_sync_snapshot(&snapshot, "secret").unwrap()
}

fn pointer(device: &str, revision: &str, counters: &[(&str, u64)]) -> RemoteSyncPointer {
    RemoteSyncPointer {
        schema_version: 1,
        revision_id: revision.into(),
        created_at_ms: 1,
        payload_hash: "hash".into(),
        device_id: device.into(),
        app_version: "test".into(),
        sync_clock: Some(SnapshotSyncClock {
            counters: counters.iter().map(|(id, n)| ((*id).into(), *n)).collect(),
            ..Default::default()
        }),
    }
}

#[test]
fn corrupt_compatibility_pointer_preserves_causal_order_and_concurrent_branches() {
    let dir = unique_temp_dir("recovery-heads");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote::default();
    let old = pointer("a", "z-old", &[("a", 1)]);
    let newest = pointer("b", "a-new", &[("a", 1), ("b", 1)]);
    heads::publish(&remote, &options.remote_root, &old).unwrap();
    heads::publish(&remote, &options.remote_root, &newest).unwrap();
    remote
        .write(
            &remote_path(&options.remote_root, SYNC_LATEST_FILE),
            b"corrupt",
        )
        .unwrap();
    let observed = heads::read(&store, &remote, &options.remote_root).unwrap();
    assert_eq!(observed.selected.as_ref(), Some(&newest));
    assert!(!observed.concurrent);
    let branch = pointer("c", "branch", &[("a", 1), ("c", 1)]);
    heads::publish(&remote, &options.remote_root, &branch).unwrap();
    let before = remote.files.lock().unwrap().clone();
    let observed = heads::read(&store, &remote, &options.remote_root).unwrap();
    assert!(observed.concurrent);
    assert!(matches!(
        observed.require_single(&options, "memory", "local"),
        Err(CloudSyncError::Conflict(_))
    ));
    assert_eq!(observed.observed_revisions(), vec!["a-new", "branch"]);
    assert_eq!(*remote.files.lock().unwrap(), before);
}

#[test]
fn corrupt_heads_and_pending_only_records_cannot_authorize_overwriting_corruption() {
    let dir = unique_temp_dir("recovery-invalid-heads");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    for damaged_head in [false, true] {
        let remote = MemoryRemote::default();
        remote
            .write(
                &remote_path(&options.remote_root, SYNC_LATEST_FILE),
                b"corrupt",
            )
            .unwrap();
        heads::stage(&remote, &options.remote_root, "remote", "uncommitted").unwrap();
        if damaged_head {
            remote
                .write(
                    &heads::device_head_path(&options.remote_root, "remote"),
                    b"bad head",
                )
                .unwrap();
        }
        let before = remote.files.lock().unwrap().clone();
        assert!(probe_remote_sync(&store, &remote, &options.remote_root).is_err());
        assert!(
            push_snapshot_with_remote(&store, &options, &remote, &CloudSyncState::default(), false)
                .is_err()
        );
        assert_eq!(
            *remote.files.lock().unwrap(),
            before,
            "failed recovery must not write or clean up"
        );
    }
}

struct ReadbackRemote {
    inner: MemoryRemote,
    faults: Mutex<usize>,
    network: bool,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl CloudSyncRemote for ReadbackRemote {
    fn provider(&self) -> &'static str {
        "script"
    }
    fn create_dir(&self, path: &str) -> Result<(), CloudSyncError> {
        self.inner.create_dir(path)
    }
    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        self.inner.list_files(path)
    }
    fn delete(&self, _: &str) -> Result<(), CloudSyncError> {
        panic!("failed read must not clean up")
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.inner.write(path, bytes)
    }
    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut faults = self.faults.lock().unwrap();
        if path.ends_with(SYNC_LATEST_FILE) && *faults > 0 {
            *faults -= 1;
            if self.network {
                return Err(CloudSyncError::Remote(
                    "authentication or network failed".into(),
                ));
            }
            return Ok(Some(b"corrupt".to_vec()));
        }
        self.inner.read_if_exists(path)
    }
}

#[test]
fn pointer_verification_retries_corrupt_reads_without_repeating_put_and_propagates_io_errors() {
    let dir = unique_temp_dir("recovery-readback");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let pointer = pointer("a", "revision", &[("a", 1)]);
    for (faults, network, expected_reads, expected_writes, success) in [
        (1, false, 2, 1, true),
        (4, false, 3, 1, false),
        (4, true, 1, 1, false),
    ] {
        let remote = ReadbackRemote {
            inner: MemoryRemote::default(),
            faults: Mutex::new(faults),
            network,
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
        };
        assert_eq!(
            write_sync_pointer(&store, &remote, &options.remote_root, &pointer).is_ok(),
            success
        );
        assert_eq!(remote.writes.load(Ordering::Relaxed), expected_writes);
        assert_eq!(remote.reads.load(Ordering::Relaxed), expected_reads);
    }
    // A valid device head does not turn I/O/authentication errors into emptiness.
    let remote = ReadbackRemote {
        inner: MemoryRemote::default(),
        faults: Mutex::new(10),
        network: true,
        reads: AtomicUsize::new(0),
        writes: AtomicUsize::new(0),
    };
    let bytes =
        serde_json::to_vec(&serde_json::json!({"device_id":"a", "committed":pointer})).unwrap();
    remote
        .inner
        .write(&heads::device_head_path(&options.remote_root, "a"), &bytes)
        .unwrap();
    assert!(probe_remote_sync(&store, &remote, &options.remote_root).is_err());
    assert!(
        push_snapshot_with_remote(&store, &options, &remote, &CloudSyncState::default(), false)
            .is_err()
    );
    assert_eq!(remote.writes.load(Ordering::Relaxed), 0);
    assert!(!store.encode_sync_pointer(&pointer).unwrap().is_empty());
}

#[test]
fn damaged_pointer_is_rebuilt_from_the_unique_maximal_snapshot_branch() {
    let dir = unique_temp_dir("repair-unique-maximal");
    let options = options(&dir, &dir, "device");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote::default();
    for (revision, counters) in [("base", vec![("a", 1)]), ("tip", vec![("a", 1), ("b", 1)])] {
        remote
            .write(
                &remote_path(
                    &options.remote_root,
                    &format!("sync/snapshots/{revision}.redb.enc"),
                ),
                &snapshot_bytes(&store, revision, "device", &counters),
            )
            .unwrap();
    }
    remote
        .write(
            &remote_path(&options.remote_root, SYNC_LATEST_FILE),
            b"truncated",
        )
        .unwrap();
    let repaired =
        heads::read_with_password(&store, &remote, &options.remote_root, "secret").unwrap();
    assert_eq!(repaired.selected.unwrap().revision_id, "tip");
    assert_eq!(
        crate::cloud_sync::load_sync_pointer_from_remote(&store, &remote, &options.remote_root)
            .unwrap()
            .unwrap()
            .revision_id,
        "tip"
    );
}

#[test]
fn damaged_pointer_reports_multiple_maximal_snapshot_branches_for_repair() {
    let dir = unique_temp_dir("repair-multiple-maximal");
    let options = options(&dir, &dir, "device");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote::default();
    for (revision, device) in [("left", "a"), ("right", "b")] {
        remote
            .write(
                &remote_path(
                    &options.remote_root,
                    &format!("sync/snapshots/{revision}.redb.enc"),
                ),
                &snapshot_bytes(&store, revision, device, &[(device, 1)]),
            )
            .unwrap();
    }
    remote
        .write(
            &remote_path(&options.remote_root, SYNC_LATEST_FILE),
            b"truncated",
        )
        .unwrap();
    let error = match heads::read_with_password(&store, &remote, &options.remote_root, "secret") {
        Ok(_) => panic!("concurrent maximal branches require explicit repair"),
        Err(error) => error,
    };
    assert!(matches!(
        error,
        CloudSyncError::CompatibilityPointerNeedsRepair { candidates: 2, .. }
    ));
    assert_eq!(
        crate::cloud_sync::scan_compatibility_pointer_candidates(
            &store,
            &remote,
            &options.remote_root,
            "secret"
        )
        .unwrap()
        .len(),
        2
    );
    let repaired = crate::cloud_sync::repair_compatibility_pointer(
        &store,
        &remote,
        &options.remote_root,
        "secret",
        "right",
    )
    .unwrap();
    assert_eq!(repaired.revision_id, "right");
    assert_eq!(
        crate::cloud_sync::load_sync_pointer_from_remote(&store, &remote, &options.remote_root)
            .unwrap()
            .unwrap()
            .revision_id,
        "right"
    );
}

#[test]
fn damaged_pointer_guard_detects_changed_bytes_and_device_heads() {
    let dir = unique_temp_dir("damaged-pointer-guard");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let root = &options.remote_root;
    let remote = MemoryRemote::default();
    let path = remote_path(root, SYNC_LATEST_FILE);
    let head = pointer("a", "old", &[("a", 1)]);
    heads::publish(&remote, root, &head).unwrap();
    remote.write(&path, b"broken").unwrap();
    let observed = heads::read(&store, &remote, root).unwrap();
    heads::stage(&remote, root, "local", "staged").unwrap();
    observed.ensure_unchanged(&store, &remote, root).unwrap();
    for changed in [
        b"broken2".to_vec(),
        store.encode_sync_pointer(&head).unwrap(),
    ] {
        remote.write(&path, &changed).unwrap();
        assert!(matches!(
            observed.ensure_unchanged(&store, &remote, root),
            Err(CloudSyncError::StaleRemoteRevision)
        ));
    }
    remote.delete(&path).unwrap();
    assert!(observed.ensure_unchanged(&store, &remote, root).is_err());
    remote.write(&path, b"broken").unwrap();
    heads::publish(&remote, root, &pointer("a", "new", &[("a", 2)])).unwrap();
    assert!(matches!(
        observed.ensure_unchanged(&store, &remote, root),
        Err(CloudSyncError::StaleRemoteRevision)
    ));
}

#[test]
fn repair_ignores_uncommitted_successors_and_preserves_concurrent_repairs() {
    let dir = unique_temp_dir("repair-committed");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let root = &options.remote_root;
    let remote = MemoryRemote::default();
    let path = remote_path(root, SYNC_LATEST_FILE);
    remote.write(&path, b"broken").unwrap();
    let upload = |revision, counter| {
        let bytes = snapshot_bytes(&store, revision, "a", &[("a", counter)]);
        remote
            .write(
                &remote_path(
                    root,
                    &crate::cloud_sync::legacy_sync_snapshot_file(revision),
                ),
                &bytes,
            )
            .unwrap();
        super::super::protocol::pointer_from_snapshot(
            &store.decode_sync_snapshot(&bytes, "secret").unwrap(),
        )
    };
    let first = upload("first", 1);
    heads::stage(&remote, root, "a", "pending").unwrap();
    upload("pending", 2);
    let scan =
        || heads::scan_compatibility_pointer_candidates(&store, &remote, root, "secret").unwrap();
    let candidates = scan();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].pointer, first);
    heads::publish(&remote, root, &first).unwrap();
    // A later attempt can replace the pending marker of the abandoned upload.
    heads::stage(&remote, root, "a", "retry").unwrap();
    upload("retry", 3);
    let candidates = scan();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].pointer, first);
    let repair =
        |revision| heads::repair_compatibility_pointer(&store, &remote, root, "secret", revision);
    assert!(repair("pending").is_err());
    assert_eq!(repair("first").unwrap(), first);
    assert!(scan().is_empty());
    let other = pointer("b", "other", &[("b", 1)]);
    write_sync_pointer(&store, &remote, root, &other).unwrap();
    assert!(matches!(
        repair("first"),
        Err(CloudSyncError::StaleRemoteRevision)
    ));
    assert_eq!(
        remote.read_if_exists(&path).unwrap().unwrap(),
        store.encode_sync_pointer(&other).unwrap()
    );
}

#[test]
fn automatic_repair_never_promotes_a_pending_only_upload() {
    let dir = unique_temp_dir("repair-pending-only");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote::default();
    let root = &options.remote_root;
    remote
        .write(&remote_path(root, SYNC_LATEST_FILE), b"broken")
        .unwrap();
    heads::stage(&remote, root, "a", "pending").unwrap();
    remote
        .write(
            &remote_path(root, "sync/snapshots/pending.redb.enc"),
            &snapshot_bytes(&store, "pending", "a", &[("a", 1)]),
        )
        .unwrap();
    let before = remote.files.lock().unwrap().clone();
    assert!(matches!(
        heads::read_with_password(&store, &remote, root, "secret"),
        Err(CloudSyncError::CompatibilityPointerNeedsRepair { candidates: 0, .. })
    ));
    assert_eq!(*remote.files.lock().unwrap(), before);
}

#[test]
fn pointer_repair_rechecks_the_remote_after_scanning() {
    let dir = unique_temp_dir("repair-concurrent");
    let options = options(&dir, &dir, "local");
    let store = OptionsTestLocalStore(&options);
    let root = &options.remote_root;
    let path = remote_path(root, SYNC_LATEST_FILE);
    let remote = ConcurrentUpdateRemote::default();
    remote.write(&path, b"broken").unwrap();
    remote
        .write(
            &remote_path(root, "sync/snapshots/first.redb.enc"),
            &snapshot_bytes(&store, "first", "a", &[("a", 1)]),
        )
        .unwrap();
    let other = store
        .encode_sync_pointer(&pointer("b", "other", &[("b", 1)]))
        .unwrap();
    remote.replace_latest_on_second_read(other.clone());
    assert!(matches!(
        heads::repair_compatibility_pointer(&store, &remote, root, "secret", "first"),
        Err(CloudSyncError::StaleRemoteRevision)
    ));
    assert_eq!(remote.read_if_exists(&path).unwrap(), Some(other));
}
