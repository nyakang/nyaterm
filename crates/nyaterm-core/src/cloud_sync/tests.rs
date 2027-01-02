use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

mod cancellation;
mod concurrent_heads;
mod recovery;
mod regressions;

use super::{
    CLOUD_SYNC_HISTORY_DOMAIN, CLOUD_SYNC_HISTORY_EVENT, CLOUD_SYNC_HISTORY_LIMIT,
    CloudConflictKind, CloudRemoteCheckDecision, CloudSyncError, CloudSyncHistoryEntry,
    CloudSyncRemote, CloudSyncSettings, CloudSyncState, GiteeSnippetHttpBackend,
    GiteeSnippetSyncSettings, GithubGistHttpBackend, GithubGistSyncSettings, LocalCloudSyncOptions,
    MASKED_SECRET_VALUE, RemoteSyncPointer, S3HttpMethod, S3SyncSettings, SnippetBlobBackend,
    SnippetHttpClient, SnippetHttpMethod, SnippetHttpRequest, SnippetHttpResponse, SnippetRemote,
    append_cloud_sync_history, build_s3_signed_request, build_s3_signed_request_with_query,
    decide_cloud_remote_check, decode_snippet_blob, drive_remote_segments, encode_snippet_blob,
    gitee_snippet_patch_body, github_gist_patch_body, google_drive_query_literal,
    merge_masked_cloud_sync_settings, read_cloud_sync_history, remote_path, s3_payload_sha256,
    snippet_remote_filename, snippet_remote_path,
};
use crate::{
    AiExecutionProfile, CloudLocalStore, CloudSyncBackupInfo, CloudSyncOutcome, CloudSyncResult,
    ConnectionType, PortableSnapshotKind, RawPortableSnapshot, SavedConnection, SessionsConfig,
};

#[derive(Default, Clone)]
struct TestLocalData {
    sessions: SessionsConfig,
    cloud_sync_state: CloudSyncState,
    entities: BTreeMap<String, String>,
}

fn test_local_data() -> &'static Mutex<HashMap<PathBuf, TestLocalData>> {
    static DATA: OnceLock<Mutex<HashMap<PathBuf, TestLocalData>>> = OnceLock::new();
    DATA.get_or_init(|| Mutex::new(HashMap::new()))
}

struct ConnectionStore {
    config_dir: PathBuf,
}

#[test]
fn cloud_sync_debug_output_redacts_all_secret_values() {
    let secret = "nya-cloud-secret-never-log";
    let mut settings = CloudSyncSettings::default();
    settings.webdav.endpoint = format!("https://example.test/?token={secret}");
    settings.s3.endpoint = format!("https://example.test/?signature={secret}");
    settings.gitee_snippet.api_endpoint = format!("https://example.test/?token={secret}");
    settings.webdav.password = Some(secret.to_string().into());
    settings.s3.access_key_id = Some(secret.to_string().into());
    settings.s3.secret_access_key = Some(secret.to_string().into());
    settings.s3.session_token = Some(secret.to_string().into());
    settings.gitee_snippet.access_token = Some(secret.to_string().into());
    settings.google_drive.access_token = Some(secret.to_string().into());
    settings.google_drive.refresh_token = Some(secret.to_string().into());
    settings.google_drive.client_secret = Some(secret.to_string().into());
    settings.aliyun_drive.access_token = Some(secret.to_string().into());
    settings.github_gist.access_token = Some(secret.to_string().into());
    let settings_output = format!("{settings:?}");
    let request = super::S3SignedRequest {
        method: super::S3HttpMethod::Get,
        url: format!("https://example.test/?signature={secret}"),
        headers: BTreeMap::from([("x-amz-security-token".into(), secret.into())]),
    };
    assert!(!format!("{request:?}").contains(secret));
    let file = super::SnippetHttpFile {
        content: Some(secret.into()),
        raw_url: Some(secret.into()),
        truncated: false,
    };
    assert!(!format!("{file:?}").contains(secret));

    let options = LocalCloudSyncOptions {
        device_name: None,
        config_dir: PathBuf::from("config"),
        portable_key_path: None,
        remote_dir: PathBuf::from("remote"),
        remote_root: "nyaterm".to_string(),
        device_id: "device".to_string(),
        app_version: "test".to_string(),
        master_password: secret.to_string().into(),
        enabled: true,
    };
    let options_output = format!("{options:?}");

    assert!(!settings_output.contains(secret));
    assert!(!options_output.contains(secret));
    assert!(settings_output.contains("<redacted>"));
    assert!(options_output.contains("<redacted>"));
}

#[test]
fn normalized_v2_hash_does_not_create_false_local_change() {
    let state = CloudSyncState {
        last_synced_payload_hash: Some("normalized-v3-hash".into()),
        last_applied_remote_revision: Some("v2-revision".into()),
        ..CloudSyncState::default()
    };
    let pointer = RemoteSyncPointer {
        schema_version: 1,
        revision_id: "v2-revision".into(),
        created_at_ms: 1,
        payload_hash: "original-v2-hash".into(),
        device_id: "tauri".into(),
        app_version: "1.9.0".into(),
        sync_clock: None,
    };
    assert_eq!(
        decide_cloud_remote_check(&state, "normalized-v3-hash", &pointer, true),
        CloudRemoteCheckDecision::UpToDate
    );
}

impl ConnectionStore {
    fn open(config_dir: impl AsRef<Path>) -> Result<Self, std::io::Error> {
        Self::open_with_portable_key_path(config_dir, None)
    }

    fn open_with_portable_key_path(
        config_dir: impl AsRef<Path>,
        _portable_key_path: Option<PathBuf>,
    ) -> Result<Self, std::io::Error> {
        let config_dir = config_dir.as_ref().to_path_buf();
        test_local_data()
            .lock()
            .expect("test local store lock")
            .entry(config_dir.clone())
            .or_default();
        Ok(Self { config_dir })
    }

    fn replace_sessions(&self, sessions: &SessionsConfig) -> Result<(), std::io::Error> {
        test_local_data()
            .lock()
            .expect("test local store lock")
            .entry(self.config_dir.clone())
            .or_default()
            .sessions = sessions.clone();
        Ok(())
    }

    fn load_sessions(&self) -> Result<SessionsConfig, std::io::Error> {
        Ok(test_local_data()
            .lock()
            .expect("test local store lock")
            .get(&self.config_dir)
            .cloned()
            .unwrap_or_default()
            .sessions)
    }

    fn save_cloud_sync_state(&self, state: &CloudSyncState) -> Result<(), std::io::Error> {
        test_local_data()
            .lock()
            .expect("test local store lock")
            .entry(self.config_dir.clone())
            .or_default()
            .cloud_sync_state = state.clone();
        Ok(())
    }

    fn load_cloud_sync_state(&self) -> Result<CloudSyncState, std::io::Error> {
        Ok(test_local_data()
            .lock()
            .expect("test local store lock")
            .get(&self.config_dir)
            .cloned()
            .unwrap_or_default()
            .cloud_sync_state)
    }

    fn build_raw_portable_snapshot(
        &self,
        kind: PortableSnapshotKind,
        device_id: String,
        app_version: String,
    ) -> Result<RawPortableSnapshot, std::io::Error> {
        let mut snapshot = match kind {
            PortableSnapshotKind::Sync => RawPortableSnapshot::sync(device_id, app_version),
            PortableSnapshotKind::Backup => RawPortableSnapshot::backup(device_id, app_version),
        };
        snapshot.entities.insert(
            "sessions".to_string(),
            serde_json::to_string(&self.load_sessions()?).map_err(std::io::Error::other)?,
        );
        snapshot.entities.extend(
            test_local_data().lock().unwrap()[&self.config_dir]
                .entities
                .clone(),
        );
        if snapshot.meta.snapshot_kind == PortableSnapshotKind::Sync {
            snapshot = crate::portable_snapshot::project_fixed_sync_snapshot(&snapshot)
                .map_err(std::io::Error::other)?;
        }
        Ok(snapshot)
    }

    fn apply_raw_portable_snapshot(
        &self,
        snapshot: &RawPortableSnapshot,
    ) -> Result<(), std::io::Error> {
        let sessions = snapshot
            .entities
            .get("sessions")
            .ok_or_else(|| std::io::Error::other("missing sessions"))?;
        self.replace_sessions(&serde_json::from_str(sessions).map_err(std::io::Error::other)?)
    }

    fn db_path(&self) -> PathBuf {
        self.config_dir.join("nyaterm.redb")
    }
}

struct TestLocalStore;

impl CloudLocalStore for TestLocalStore {
    fn encode_sync_snapshot(
        &self,
        snapshot: &RawPortableSnapshot,
        master_password: &str,
    ) -> Result<Vec<u8>, CloudSyncError> {
        let bytes = serde_json::to_vec(snapshot)?;
        crate::encrypt_snapshot_bytes(master_password, &bytes)
            .map_err(CloudSyncError::PortableSnapshot)
    }

    fn decode_sync_snapshot(
        &self,
        bytes: &[u8],
        master_password: &str,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        let bytes = crate::decrypt_snapshot_bytes(master_password, bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn encode_sync_pointer(&self, pointer: &RemoteSyncPointer) -> Result<Vec<u8>, CloudSyncError> {
        Ok(serde_json::to_vec(pointer)?)
    }

    fn decode_sync_pointer(&self, bytes: &[u8]) -> Result<RemoteSyncPointer, CloudSyncError> {
        Ok(serde_json::from_slice(bytes)?)
    }

    fn build_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        let store = ConnectionStore::open_with_portable_key_path(
            &options.config_dir,
            options.portable_key_path.clone(),
        )
        .map_err(|error| CloudSyncError::LocalStore(error.to_string()))?;
        store
            .build_raw_portable_snapshot(
                PortableSnapshotKind::Sync,
                options.device_id.clone(),
                options.app_version.clone(),
            )
            .map_err(|error| CloudSyncError::LocalStore(error.to_string()))
    }

    fn apply_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
        snapshot: &RawPortableSnapshot,
    ) -> Result<CloudSyncBackupInfo, CloudSyncError> {
        let store = ConnectionStore::open_with_portable_key_path(
            &options.config_dir,
            options.portable_key_path.clone(),
        )
        .map_err(|error| CloudSyncError::LocalStore(error.to_string()))?;
        store
            .apply_raw_portable_snapshot(snapshot)
            .map_err(|error| CloudSyncError::LocalStore(error.to_string()))?;
        Ok(CloudSyncBackupInfo {
            needs_setup: 0,
            deferred_fields: 0,
            database_path: store.db_path().to_path_buf(),
            safety_backup_path: None,
        })
    }

    fn persist_cloud_sync_state(&self, state: &CloudSyncState) -> Result<(), CloudSyncError> {
        Err(CloudSyncError::LocalStore(format!(
            "test store requires options to persist state for {}",
            state.device_id
        )))
    }
}

struct OptionsTestLocalStore<'a>(&'a LocalCloudSyncOptions);

impl CloudLocalStore for OptionsTestLocalStore<'_> {
    fn encode_sync_snapshot(
        &self,
        snapshot: &RawPortableSnapshot,
        master_password: &str,
    ) -> Result<Vec<u8>, CloudSyncError> {
        TestLocalStore.encode_sync_snapshot(snapshot, master_password)
    }

    fn decode_sync_snapshot(
        &self,
        bytes: &[u8],
        master_password: &str,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        TestLocalStore.decode_sync_snapshot(bytes, master_password)
    }

    fn encode_sync_pointer(&self, pointer: &RemoteSyncPointer) -> Result<Vec<u8>, CloudSyncError> {
        TestLocalStore.encode_sync_pointer(pointer)
    }

    fn decode_sync_pointer(&self, bytes: &[u8]) -> Result<RemoteSyncPointer, CloudSyncError> {
        TestLocalStore.decode_sync_pointer(bytes)
    }

    fn build_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        TestLocalStore.build_sync_snapshot(options)
    }

    fn apply_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
        snapshot: &RawPortableSnapshot,
    ) -> Result<CloudSyncBackupInfo, CloudSyncError> {
        TestLocalStore.apply_sync_snapshot(options, snapshot)
    }

    fn persist_cloud_sync_state(&self, state: &CloudSyncState) -> Result<(), CloudSyncError> {
        let store = ConnectionStore::open_with_portable_key_path(
            &self.0.config_dir,
            self.0.portable_key_path.clone(),
        )
        .map_err(|error| CloudSyncError::LocalStore(error.to_string()))?;
        store
            .save_cloud_sync_state(state)
            .map_err(|error| CloudSyncError::LocalStore(error.to_string()))
    }
}

/// A store that can check the master password, like the real application store,
/// so the "wrong password" and "foreign payload" causes can be told apart.
struct VerifyingTestLocalStore<'a> {
    options: &'a LocalCloudSyncOptions,
    valid_master_password: &'a str,
}

impl CloudLocalStore for VerifyingTestLocalStore<'_> {
    fn encode_sync_snapshot(
        &self,
        snapshot: &RawPortableSnapshot,
        master_password: &str,
    ) -> Result<Vec<u8>, CloudSyncError> {
        OptionsTestLocalStore(self.options).encode_sync_snapshot(snapshot, master_password)
    }

    fn decode_sync_snapshot(
        &self,
        bytes: &[u8],
        master_password: &str,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        OptionsTestLocalStore(self.options).decode_sync_snapshot(bytes, master_password)
    }

    fn encode_sync_pointer(&self, pointer: &RemoteSyncPointer) -> Result<Vec<u8>, CloudSyncError> {
        OptionsTestLocalStore(self.options).encode_sync_pointer(pointer)
    }

    fn decode_sync_pointer(&self, bytes: &[u8]) -> Result<RemoteSyncPointer, CloudSyncError> {
        OptionsTestLocalStore(self.options).decode_sync_pointer(bytes)
    }

    fn build_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
    ) -> Result<RawPortableSnapshot, CloudSyncError> {
        OptionsTestLocalStore(self.options).build_sync_snapshot(options)
    }

    fn apply_sync_snapshot(
        &self,
        options: &LocalCloudSyncOptions,
        snapshot: &RawPortableSnapshot,
    ) -> Result<CloudSyncBackupInfo, CloudSyncError> {
        OptionsTestLocalStore(self.options).apply_sync_snapshot(options, snapshot)
    }

    fn persist_cloud_sync_state(&self, state: &CloudSyncState) -> Result<(), CloudSyncError> {
        OptionsTestLocalStore(self.options).persist_cloud_sync_state(state)
    }

    fn verify_master_password(
        &self,
        master_password: &str,
    ) -> Result<Option<bool>, CloudSyncError> {
        Ok(Some(master_password == self.valid_master_password))
    }
}

fn push_local_snapshot(
    options: &LocalCloudSyncOptions,
    state: &CloudSyncState,
    force: bool,
) -> Result<CloudSyncResult, CloudSyncError> {
    super::push_local_snapshot(&OptionsTestLocalStore(options), options, state, force)
}

fn pull_local_snapshot(
    options: &LocalCloudSyncOptions,
    state: &CloudSyncState,
    force: bool,
) -> Result<CloudSyncResult, CloudSyncError> {
    super::pull_local_snapshot(&OptionsTestLocalStore(options), options, state, force)
}

fn push_snapshot_with_remote(
    options: &LocalCloudSyncOptions,
    remote: &dyn CloudSyncRemote,
    state: &CloudSyncState,
    force: bool,
) -> Result<CloudSyncResult, CloudSyncError> {
    super::push_snapshot_with_remote(
        &OptionsTestLocalStore(options),
        options,
        remote,
        state,
        force,
    )
}

fn pull_snapshot_with_remote(
    options: &LocalCloudSyncOptions,
    remote: &dyn CloudSyncRemote,
    state: &CloudSyncState,
    force: bool,
) -> Result<CloudSyncResult, CloudSyncError> {
    super::pull_snapshot_with_remote(
        &OptionsTestLocalStore(options),
        options,
        remote,
        state,
        force,
    )
}

fn recover_current_snapshot_with_remote(
    options: &LocalCloudSyncOptions,
    remote: &dyn CloudSyncRemote,
) -> Result<CloudSyncResult, CloudSyncError> {
    super::recover_current_snapshot_with_remote(&OptionsTestLocalStore(options), options, remote)
}

#[derive(Default)]
struct MemoryRemote {
    files: Mutex<HashMap<String, Vec<u8>>>,
    hidden_listing_path: Option<String>,
    fail_writes_containing: Mutex<VecDeque<String>>,
    capacity_limit: Option<usize>,
    fail_delete: bool,
    /// Keep only this many leading bytes of every write, like a proxy or gateway
    /// that truncates the upload body.
    write_prefix_limit: Option<usize>,
}
impl MemoryRemote {
    fn fail_next_write_containing(&self, path_fragment: &str) {
        self.fail_writes_containing
            .lock()
            .expect("failure queue lock")
            .push_back(path_fragment.to_string());
    }
}

/// The content a path still serves from before its last write, and how many
/// more reads keep serving it.
type StaleReads = HashMap<String, (Option<Vec<u8>>, usize)>;

/// A remote whose reads lag behind an accepted write, like a WebDAV gateway
/// with a slow write-back cache.
struct EventuallyConsistentRemote {
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// How many reads of a path keep returning the content from before its last
    /// write.
    stale_reads_after_write: usize,
    stale: Mutex<StaleReads>,
}

impl EventuallyConsistentRemote {
    fn new(stale_reads_after_write: usize) -> Self {
        Self {
            files: Mutex::new(HashMap::new()),
            stale_reads_after_write,
            stale: Mutex::new(HashMap::new()),
        }
    }
}

impl CloudSyncRemote for EventuallyConsistentRemote {
    fn provider(&self) -> &'static str {
        "eventually-consistent"
    }

    fn create_dir(&self, _path: &str) -> Result<(), CloudSyncError> {
        Ok(())
    }

    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        let mut stale = self.stale.lock().expect("stale lock");
        if let Some((previous, remaining)) = stale.get_mut(path) {
            if *remaining > 0 {
                *remaining -= 1;
                let previous = previous.clone();
                drop(stale);
                return Ok(previous);
            }
            stale.remove(path);
        }
        drop(stale);
        Ok(self.files.lock().expect("memory lock").get(path).cloned())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        let previous = self
            .files
            .lock()
            .expect("memory lock")
            .insert(path.to_string(), bytes.to_vec());
        self.stale
            .lock()
            .expect("stale lock")
            .insert(path.to_string(), (previous, self.stale_reads_after_write));
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), CloudSyncError> {
        self.files.lock().expect("memory lock").remove(path);
        Ok(())
    }

    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        Ok(self
            .files
            .lock()
            .expect("memory lock")
            .keys()
            .filter(|key| key.starts_with(path))
            .cloned()
            .collect())
    }
}

/// Pending writes become visible after a delay. Every PUT, including an
/// identical one, restarts that delay without publishing the pending content.
struct DelayedVisibilityRemote {
    inner: MemoryRemote,
    pending: Mutex<HashMap<String, (Vec<u8>, Instant)>>,
    writes: Mutex<HashMap<String, usize>>,
    delay: Duration,
}

impl CloudSyncRemote for DelayedVisibilityRemote {
    fn provider(&self) -> &'static str {
        "delayed-visibility"
    }

    fn create_dir(&self, path: &str) -> Result<(), CloudSyncError> {
        self.inner.create_dir(path)
    }

    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        let mut pending = self.pending.lock().expect("pending lock");
        if pending
            .get(path)
            .is_some_and(|(_, written_at)| written_at.elapsed() >= self.delay)
        {
            let (bytes, _) = pending.remove(path).expect("pending write");
            self.inner.write(path, &bytes)?;
        }
        self.inner.read_if_exists(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        *self
            .writes
            .lock()
            .expect("writes lock")
            .entry(path.to_string())
            .or_default() += 1;
        self.pending
            .lock()
            .expect("pending lock")
            .insert(path.to_string(), (bytes.to_vec(), Instant::now()));
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), CloudSyncError> {
        self.pending.lock().expect("pending lock").remove(path);
        self.inner.delete(path)
    }

    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        self.inner.list_files(path)
    }
}

#[derive(Default)]
struct MemorySnippetBackend {
    blobs: Mutex<std::collections::BTreeMap<String, String>>,
}

#[derive(Clone)]
struct RecordingSnippetHttpClient {
    inner: Arc<RecordingSnippetHttpClientInner>,
}

struct RecordingSnippetHttpClientInner {
    requests: Mutex<Vec<SnippetHttpRequest>>,
    responses: Mutex<VecDeque<Result<SnippetHttpResponse, CloudSyncError>>>,
}

impl RecordingSnippetHttpClient {
    fn new(responses: Vec<SnippetHttpResponse>) -> Self {
        Self {
            inner: Arc::new(RecordingSnippetHttpClientInner {
                requests: Mutex::new(Vec::new()),
                responses: Mutex::new(responses.into_iter().map(Ok).collect()),
            }),
        }
    }

    fn requests(&self) -> Vec<SnippetHttpRequest> {
        self.inner
            .requests
            .lock()
            .expect("http requests lock")
            .clone()
    }
}

impl SnippetHttpClient for RecordingSnippetHttpClient {
    fn send(&self, request: SnippetHttpRequest) -> Result<SnippetHttpResponse, CloudSyncError> {
        self.inner
            .requests
            .lock()
            .expect("http requests lock")
            .push(request);
        self.inner
            .responses
            .lock()
            .expect("http responses lock")
            .pop_front()
            .expect("queued response")
    }
}

impl SnippetBlobBackend for MemorySnippetBackend {
    fn fetch_blob(&self, filename: &str) -> Result<Option<String>, CloudSyncError> {
        Ok(self
            .blobs
            .lock()
            .expect("snippet lock")
            .get(filename)
            .cloned())
    }

    fn patch_blobs(
        &self,
        files: std::collections::BTreeMap<String, Option<String>>,
    ) -> Result<(), CloudSyncError> {
        let mut blobs = self.blobs.lock().expect("snippet lock");
        for (filename, content) in files {
            match content {
                Some(content) => {
                    blobs.insert(filename, content);
                }
                None => {
                    blobs.remove(&filename);
                }
            }
        }
        Ok(())
    }

    fn list_blob_names(&self) -> Result<Vec<String>, CloudSyncError> {
        Ok(self
            .blobs
            .lock()
            .expect("snippet lock")
            .keys()
            .cloned()
            .collect())
    }
}

impl CloudSyncRemote for MemoryRemote {
    fn file_capacity(&self) -> Result<Option<super::RemoteFileCapacity>, CloudSyncError> {
        Ok(self.capacity_limit.map(|limit| super::RemoteFileCapacity {
            used: self.files.lock().unwrap().len(),
            limit,
        }))
    }

    fn provider(&self) -> &'static str {
        "memory"
    }

    fn create_dir(&self, _path: &str) -> Result<(), CloudSyncError> {
        Ok(())
    }

    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        Ok(self.files.lock().expect("memory lock").get(path).cloned())
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        let mut failures = self
            .fail_writes_containing
            .lock()
            .expect("failure queue lock");
        if failures
            .front()
            .is_some_and(|fragment| path.contains(fragment))
        {
            failures.pop_front();
            return Err(CloudSyncError::Remote(format!(
                "injected write failure for {path}"
            )));
        }
        drop(failures);
        let mut stored = bytes.to_vec();
        if let Some(limit) = self.write_prefix_limit
            && path.contains("sync/snapshots/")
        {
            stored.truncate(limit);
        }
        self.files
            .lock()
            .expect("memory lock")
            .insert(path.to_string(), stored);
        Ok(())
    }

    fn delete(&self, path: &str) -> Result<(), CloudSyncError> {
        if self.fail_delete {
            return Err(CloudSyncError::Remote("injected delete failure".into()));
        }
        self.files.lock().expect("memory lock").remove(path);
        Ok(())
    }

    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        Ok(self
            .files
            .lock()
            .expect("memory lock")
            .keys()
            .filter(|key| key.starts_with(path))
            .filter(|key| self.hidden_listing_path.as_ref() != Some(*key))
            .cloned()
            .collect())
    }
}

#[derive(Default)]
struct ConcurrentUpdateRemote {
    inner: MemoryRemote,
    latest_reads_until_replace: Mutex<Option<usize>>,
    replacement_latest: Mutex<Option<Vec<u8>>>,
}

impl ConcurrentUpdateRemote {
    fn replace_latest_on_second_read(&self, bytes: Vec<u8>) {
        *self
            .latest_reads_until_replace
            .lock()
            .expect("read counter lock") = Some(2);
        *self.replacement_latest.lock().expect("replacement lock") = Some(bytes);
    }
}

impl CloudSyncRemote for ConcurrentUpdateRemote {
    fn file_capacity(&self) -> Result<Option<super::RemoteFileCapacity>, CloudSyncError> {
        self.inner.file_capacity()
    }
    fn provider(&self) -> &'static str {
        "concurrent-memory"
    }

    fn create_dir(&self, path: &str) -> Result<(), CloudSyncError> {
        self.inner.create_dir(path)
    }

    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        if path.ends_with(super::SYNC_LATEST_FILE) {
            let mut counter = self
                .latest_reads_until_replace
                .lock()
                .expect("read counter lock");
            if let Some(remaining) = counter.as_mut() {
                *remaining = remaining.saturating_sub(1);
                if *remaining == 0 {
                    if let Some(bytes) = self
                        .replacement_latest
                        .lock()
                        .expect("replacement lock")
                        .take()
                    {
                        self.inner
                            .files
                            .lock()
                            .expect("memory lock")
                            .insert(path.to_string(), bytes);
                    }
                    *counter = None;
                }
            }
        }
        self.inner.read_if_exists(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        self.inner.write(path, bytes)
    }

    fn delete(&self, path: &str) -> Result<(), CloudSyncError> {
        self.inner.delete(path)
    }

    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        self.inner.list_files(path)
    }
}

#[test]
fn remote_path_joins_without_duplicate_slashes() {
    assert_eq!(
        remote_path("nyaterm", "sync/latest.redb"),
        "nyaterm/sync/latest.redb"
    );
    assert_eq!(
        remote_path("/nyaterm/", "/sync/latest.redb"),
        "nyaterm/sync/latest.redb"
    );
    assert_eq!(remote_path("", "sync/latest.redb"), "sync/latest.redb");
}

#[test]
fn remote_pointer_defaults_legacy_documents_to_schema_v1() {
    let pointer: RemoteSyncPointer = serde_json::from_value(serde_json::json!({
        "revision_id": "r1",
        "created_at_ms": 1,
        "payload_hash": "hash",
        "device_id": "device",
        "app_version": "1"
    }))
    .expect("legacy pointer");
    assert_eq!(pointer.schema_version, 1);
}

#[test]
fn drive_remote_segments_trim_root_and_child_paths() {
    assert_eq!(
        drive_remote_segments("/root/", "/sync/latest.redb"),
        vec!["root", "sync", "latest.redb"]
    );
    assert_eq!(
        drive_remote_segments("", "nyaterm//sync/latest.redb"),
        vec!["nyaterm", "sync", "latest.redb"]
    );
}

#[test]
fn google_drive_query_literal_escapes_quotes_and_backslashes() {
    assert_eq!(google_drive_query_literal("a'b\\c"), "'a\\'b\\\\c'");
}

#[test]
fn s3_signed_request_uses_path_style_url_and_headers() {
    let settings = S3SyncSettings {
        endpoint: "https://s3.example.com/".to_string(),
        bucket: "nyaterm-sync".to_string(),
        region: "ap-east-1".to_string(),
        root: "/profiles/default/".to_string(),
        access_key_id: Some("AKIDEXAMPLE".to_string().into()),
        secret_access_key: Some("SECRET".to_string().into()),
        session_token: Some("SESSION".to_string().into()),
        virtual_host_style: false,
    };
    let request = build_s3_signed_request(
        &settings,
        S3HttpMethod::Put,
        "/nyaterm/sync/latest redb",
        &s3_payload_sha256(b"payload"),
        UNIX_EPOCH + Duration::from_secs(1_704_067_200),
    )
    .expect("signed request");

    assert_eq!(
        request.url,
        "https://s3.example.com/nyaterm-sync/profiles/default/nyaterm/sync/latest%20redb"
    );
    assert_eq!(
        request.headers.get("x-amz-date").map(String::as_str),
        Some("20240101T000000Z")
    );
    assert_eq!(
        request
            .headers
            .get("x-amz-security-token")
            .map(String::as_str),
        Some("SESSION")
    );
    let authorization = request.headers.get("authorization").expect("authorization");
    assert!(authorization.contains("Credential=AKIDEXAMPLE/20240101/ap-east-1/s3/aws4_request"));
    assert!(
        authorization
            .contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token")
    );
}

#[test]
fn s3_signed_request_supports_virtual_host_style() {
    let settings = S3SyncSettings {
        endpoint: "https://objects.example.com/base".to_string(),
        bucket: "nyaterm".to_string(),
        region: String::new(),
        root: String::new(),
        access_key_id: Some("key".to_string().into()),
        secret_access_key: Some("secret".to_string().into()),
        session_token: None,
        virtual_host_style: true,
    };
    let request = build_s3_signed_request(
        &settings,
        S3HttpMethod::Get,
        "sync/current.redb.enc",
        &s3_payload_sha256(&[]),
        UNIX_EPOCH,
    )
    .expect("signed request");

    assert_eq!(
        request.url,
        "https://nyaterm.objects.example.com/base/sync/current.redb.enc"
    );
    assert_eq!(
        request.headers.get("host").map(String::as_str),
        Some("nyaterm.objects.example.com")
    );
    assert!(request.headers["authorization"].contains("/19700101/us-east-1/s3/aws4_request"));
}

#[test]
fn s3_signed_list_request_sorts_and_encodes_query_parameters() {
    let settings = S3SyncSettings {
        endpoint: "https://s3.example.com".to_string(),
        bucket: "bucket".to_string(),
        region: "us-east-1".to_string(),
        access_key_id: Some("key".to_string().into()),
        secret_access_key: Some("secret".to_string().into()),
        ..S3SyncSettings::default()
    };
    let query = BTreeMap::from([
        ("prefix".to_string(), "nyaterm/sync snapshots/".to_string()),
        ("list-type".to_string(), "2".to_string()),
        ("continuation-token".to_string(), "next+/=".to_string()),
    ]);

    let request = build_s3_signed_request_with_query(
        &settings,
        S3HttpMethod::Get,
        "",
        &query,
        &s3_payload_sha256(&[]),
        UNIX_EPOCH + Duration::from_secs(1_704_067_200),
    )
    .expect("signed list request");

    assert_eq!(
        request.url,
        "https://s3.example.com/bucket?continuation-token=next%2B%2F%3D&list-type=2&prefix=nyaterm%2Fsync%20snapshots%2F"
    );
    assert!(
        request.headers["authorization"]
            .contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date")
    );
}

#[test]
fn s3_signed_request_requires_bucket_and_credentials() {
    let settings = S3SyncSettings {
        endpoint: "https://s3.example.com".to_string(),
        access_key_id: Some("key".to_string().into()),
        secret_access_key: Some("secret".to_string().into()),
        ..S3SyncSettings::default()
    };
    let error = build_s3_signed_request(
        &settings,
        S3HttpMethod::Head,
        "sync/latest.redb",
        &s3_payload_sha256(&[]),
        UNIX_EPOCH,
    )
    .expect_err("missing bucket");
    assert!(error.to_string().contains("S3 bucket is required"));

    let settings = S3SyncSettings {
        endpoint: "https://s3.example.com".to_string(),
        bucket: "bucket".to_string(),
        ..S3SyncSettings::default()
    };
    let error = build_s3_signed_request(
        &settings,
        S3HttpMethod::Head,
        "sync/latest.redb",
        &s3_payload_sha256(&[]),
        UNIX_EPOCH,
    )
    .expect_err("missing access key");
    assert!(error.to_string().contains("S3 access key ID is required"));
}

#[test]
fn cloud_sync_history_append_and_read_matches_legacy_log_shape() {
    let dir = unique_temp_dir("cloud-history-append");
    let entry = CloudSyncHistoryEntry {
        id: "history-1".to_string(),
        timestamp_ms: 300,
        kind: "sync".to_string(),
        status: "success".to_string(),
        trigger: "manual_push".to_string(),
        provider: Some("local_directory".to_string()),
        revision: Some("rev-1".to_string()),
        duration_ms: Some(42),
        message: "uploaded".to_string(),
    };

    append_cloud_sync_history(&dir, &entry).expect("append history");
    let entries =
        read_cloud_sync_history(&dir, 7, CLOUD_SYNC_HISTORY_LIMIT).expect("read appended history");

    assert_eq!(entries, vec![entry]);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn cloud_sync_history_reads_only_recent_cloud_entries_with_limit() {
    let dir = unique_temp_dir("cloud-history-limit");
    let path = dir.join(format!(
        "{}-legacy.{}",
        crate::diagnostics::LOG_FILE_PREFIX,
        crate::diagnostics::LOG_FILE_SUFFIX
    ));
    let lines = [
        serde_json::json!({
            "domain": "session.lifecycle",
            "event": "entry",
            "message": "ignored",
            "data": {
                "id": "ignored",
                "timestamp_ms": 999,
                "kind": "sync",
                "status": "success",
                "trigger": "manual_push"
            }
        })
        .to_string(),
        history_line("old", 100),
        history_line("new", 200),
    ];
    std::fs::write(&path, lines.join("\n")).expect("write legacy history log");

    let entries = read_cloud_sync_history(&dir, 7, 1).expect("read history");

    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["new"]
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn local_cloud_sync_push_and_forced_pull_round_trip() {
    let source_dir = unique_temp_dir("cloud-source");
    let target_dir = unique_temp_dir("cloud-target");
    let remote_dir = unique_temp_dir("cloud-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let source_store = ConnectionStore::open(&source_dir).expect("source store");
    source_store
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Synced Shell", "bash")],
        })
        .expect("seed source");
    drop(source_store);

    let push = push_local_snapshot(&source_options, &CloudSyncState::default(), false)
        .expect("push snapshot");
    assert_eq!(push.status.message, "Cloud sync snapshot uploaded");
    assert_eq!(push.outcome, CloudSyncOutcome::Uploaded);
    assert!(remote_dir.join("nyaterm/sync/current.redb.enc").exists());
    assert!(remote_dir.join("nyaterm/sync/latest.redb").exists());
    let saved_source_state = ConnectionStore::open(&source_dir)
        .expect("source reopen")
        .load_cloud_sync_state()
        .expect("source cloud state");
    assert_eq!(
        saved_source_state.last_synced_payload_hash,
        push.state.last_synced_payload_hash
    );

    let pull = pull_local_snapshot(&target_options, &CloudSyncState::default(), true)
        .expect("pull snapshot");
    assert_eq!(pull.status.message, "Cloud sync snapshot downloaded");
    assert_eq!(pull.outcome, CloudSyncOutcome::Downloaded);
    assert!(pull.backup.is_some());
    let saved_target_state = ConnectionStore::open(&target_dir)
        .expect("target reopen")
        .load_cloud_sync_state()
        .expect("target cloud state");
    assert_eq!(
        saved_target_state.last_applied_remote_revision,
        pull.state.last_applied_remote_revision
    );

    let loaded = ConnectionStore::open(&target_dir)
        .expect("target store")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Synced Shell");
    assert_eq!(
        pull.state.last_synced_payload_hash,
        push.state.last_synced_payload_hash
    );

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn equal_payload_without_prior_hash_is_up_to_date_for_push_and_pull() {
    let source_dir = unique_temp_dir("cloud-up-to-date-source");
    let target_dir = unique_temp_dir("cloud-up-to-date-target");
    let remote_dir = unique_temp_dir("cloud-up-to-date-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let sessions = SessionsConfig {
        custom_icons: Vec::new(),
        groups: Vec::new(),
        connections: vec![local_connection("conn-1", "Synced Shell", "bash")],
    };
    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&sessions)
        .expect("seed source");
    ConnectionStore::open(&target_dir)
        .expect("target store")
        .replace_sessions(&sessions)
        .expect("seed target");

    let uploaded = push_local_snapshot(&source_options, &CloudSyncState::default(), false)
        .expect("upload initial snapshot");
    assert_eq!(uploaded.outcome, CloudSyncOutcome::Uploaded);

    let push = push_local_snapshot(&source_options, &CloudSyncState::default(), false)
        .expect("equal push");
    assert_eq!(push.outcome, CloudSyncOutcome::UpToDate);
    assert!(push.state.last_synced_payload_hash.is_some());

    let pull = pull_local_snapshot(&target_options, &CloudSyncState::default(), false)
        .expect("equal pull");
    assert_eq!(pull.outcome, CloudSyncOutcome::UpToDate);
    assert!(pull.state.last_synced_payload_hash.is_some());

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn cloud_sync_algorithm_uses_remote_backend_abstraction() {
    let source_dir = unique_temp_dir("cloud-remote-source");
    let target_dir = unique_temp_dir("cloud-remote-target");
    let remote_dir = unique_temp_dir("cloud-remote-unused");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();

    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Remote Trait Shell", "bash")],
        })
        .expect("seed source");

    let push =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push through memory remote");
    assert_eq!(push.status.provider, "memory");
    assert_eq!(
        push.state.last_validated_remote_revision,
        push.pointer
            .as_ref()
            .map(|pointer| pointer.revision_id.clone())
    );
    assert!(push.state.last_full_validation_at_ms.is_some());
    assert!(
        remote
            .read_if_exists("nyaterm/sync/latest.redb")
            .expect("read pointer")
            .is_some()
    );

    let pull =
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true)
            .expect("pull through memory remote");
    assert_eq!(pull.status.provider, "memory");
    assert_eq!(
        pull.state.last_validated_remote_revision,
        pull.pointer
            .as_ref()
            .map(|pointer| pointer.revision_id.clone())
    );
    assert!(pull.state.last_full_validation_at_ms.is_some());

    let loaded = ConnectionStore::open(&target_dir)
        .expect("target store")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Remote Trait Shell");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn first_pull_on_an_empty_local_store_adopts_the_remote() {
    let source_dir = unique_temp_dir("cloud-first-pull-source");
    let target_dir = unique_temp_dir("cloud-first-pull-target");
    let remote_dir = unique_temp_dir("cloud-first-pull-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();
    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "First Pull Shell", "bash")],
        })
        .expect("seed source");
    push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
        .expect("push remote");

    // A device that never synced holds no user content, so its first pull
    // adopts the remote instead of raising a conflict.
    let pulled =
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), false)
            .expect("first pull adopts the remote");
    assert_eq!(pulled.outcome, CloudSyncOutcome::Downloaded);

    let loaded = ConnectionStore::open(&target_dir)
        .expect("target store")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "First Pull Shell");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn a_local_edit_still_conflicts_with_an_unseen_remote_revision() {
    let source_dir = unique_temp_dir("cloud-keep-conflict-source");
    let target_dir = unique_temp_dir("cloud-keep-conflict-target");
    let remote_dir = unique_temp_dir("cloud-keep-conflict-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();
    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("remote", "Remote Shell", "bash")],
        })
        .expect("seed source");
    push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
        .expect("push remote");

    // Unlike the empty device above, local user content keeps the conflict:
    // the pull must not silently discard connections the user created.
    ConnectionStore::open(&target_dir)
        .expect("target store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("local", "Local Shell", "bash")],
        })
        .expect("seed target");
    assert!(matches!(
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), false,),
        Err(CloudSyncError::Conflict(_))
    ));

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn an_empty_remote_revision_lets_the_local_side_push() {
    let source_dir = unique_temp_dir("cloud-empty-remote-source");
    let target_dir = unique_temp_dir("cloud-empty-remote-target");
    let remote_dir = unique_temp_dir("cloud-empty-remote-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();

    // The cloud only holds an empty snapshot, the way a wiped device or a
    // bootstrap upload leaves it.
    push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
        .expect("push empty remote");

    ConnectionStore::open(&target_dir)
        .expect("target store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("local", "Local Shell", "bash")],
        })
        .expect("seed target");

    // There is nothing to adopt from the empty remote, so the check asks for
    // a push instead of raising a conflict.
    let checked = super::check_snapshot_with_remote_state(
        &OptionsTestLocalStore(&target_options),
        &target_options,
        &remote,
        &CloudSyncState::default(),
        true,
    )
    .expect("check against an empty remote");
    assert_eq!(checked.decision, CloudRemoteCheckDecision::LocalChanged);

    // The cached path applies the same rule from the recorded receipt, so a
    // warm check still asks for a push instead of a conflict.
    use crate::cloud_sync::{cache::CloudSyncCheckCache, check_snapshot_with_remote_cached};
    let mut cache = CloudSyncCheckCache::default();
    for _ in 0..2 {
        let checked = check_snapshot_with_remote_cached(
            &OptionsTestLocalStore(&target_options),
            &target_options,
            &remote,
            &CloudSyncState::default(),
            true,
            &mut cache,
        )
        .expect("cached check against an empty remote");
        assert_eq!(checked.decision, CloudRemoteCheckDecision::LocalChanged);
    }

    let pushed =
        push_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), false)
            .expect("push over an empty remote");
    assert_eq!(pushed.outcome, CloudSyncOutcome::Uploaded);

    let adoption_dir = unique_temp_dir("cloud-empty-remote-adoption");
    let adoption_options = options(&adoption_dir, &remote_dir, "adoption-device");
    let pulled =
        pull_snapshot_with_remote(&adoption_options, &remote, &CloudSyncState::default(), true)
            .expect("fresh device adopts the pushed content");
    assert_eq!(pulled.outcome, CloudSyncOutcome::Downloaded);
    let loaded = ConnectionStore::open(&adoption_dir)
        .expect("adoption store")
        .load_sessions()
        .expect("load adoption");
    assert_eq!(loaded.connections[0].name, "Local Shell");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
    std::fs::remove_dir_all(adoption_dir).ok();
}

#[test]
fn an_empty_remote_pull_reports_no_newer_snapshot_instead_of_conflict() {
    let source_dir = unique_temp_dir("cloud-empty-pull-source");
    let target_dir = unique_temp_dir("cloud-empty-pull-target");
    let remote_dir = unique_temp_dir("cloud-empty-pull-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();
    push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
        .expect("push empty remote");

    ConnectionStore::open(&target_dir)
        .expect("target store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("local", "Local Shell", "bash")],
        })
        .expect("seed target");

    // Pulling an empty remote has nothing to offer, so it must not be
    // presented as a conflict whose "keep the cloud" answer discards local
    // connections.
    assert!(matches!(
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), false,),
        Err(CloudSyncError::NoNewerRemoteSnapshot)
    ));
    let loaded = ConnectionStore::open(&target_dir)
        .expect("target store")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Local Shell");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn guarded_auto_pull_preserves_local_data_when_session_becomes_active() {
    let source_dir = unique_temp_dir("cloud-guard-source");
    let target_dir = unique_temp_dir("cloud-guard-target");
    let remote_dir = unique_temp_dir("cloud-guard-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let remote = MemoryRemote::default();
    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("remote", "Remote Shell", "bash")],
        })
        .expect("seed source");
    super::push_snapshot_with_remote(
        &OptionsTestLocalStore(&source_options),
        &source_options,
        &remote,
        &CloudSyncState::default(),
        false,
    )
    .expect("push remote");
    let target_store = ConnectionStore::open(&target_dir).expect("target store");
    target_store
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("local", "Local Shell", "bash")],
        })
        .expect("seed target");
    let checked = std::cell::Cell::new(false);
    let result = super::pull_snapshot_with_remote_guarded(
        &OptionsTestLocalStore(&target_options),
        &target_options,
        &remote,
        &CloudSyncState::default(),
        true,
        &|| {
            checked.set(true);
            Err(CloudSyncError::AutoPullDeferred)
        },
    );
    assert!(matches!(result, Err(CloudSyncError::AutoPullDeferred)));
    assert!(checked.get());
    assert_eq!(
        target_store
            .load_sessions()
            .expect("load target")
            .connections[0]
            .name,
        "Local Shell"
    );
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn snapshot_upload_failure_does_not_commit_latest_pointer() {
    let source_dir = unique_temp_dir("cloud-upload-failure-source");
    let unused_remote = unique_temp_dir("cloud-upload-failure-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let remote = MemoryRemote::default();
    remote.fail_next_write_containing("sync/snapshots/");

    let error =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect_err("snapshot upload must fail");

    assert!(matches!(error, CloudSyncError::Remote(_)));
    assert!(
        super::load_sync_pointer_from_remote(
            &OptionsTestLocalStore(&source_options),
            &remote,
            &source_options.remote_root,
        )
        .expect("load latest")
        .is_none()
    );
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn pointer_commit_failure_keeps_previous_head_readable() {
    let source_dir = unique_temp_dir("cloud-pointer-failure-source");
    let unused_remote = unique_temp_dir("cloud-pointer-failure-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let remote = MemoryRemote::default();
    let store = ConnectionStore::open(&source_dir).expect("source store");
    store
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("first", "First", "bash")],
        })
        .expect("seed first");
    drop(store);
    let first =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("first push");
    ConnectionStore::open(&source_dir)
        .expect("source store reopen")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("second", "Second", "zsh")],
        })
        .expect("seed second");
    remote.fail_next_write_containing(&super::heads::device_head_path(
        &source_options.remote_root,
        &source_options.device_id,
    ));

    let error = push_snapshot_with_remote(&source_options, &remote, &first.state, false)
        .expect_err("pointer commit must fail");

    assert!(matches!(error, CloudSyncError::Remote(_)));
    let latest = super::load_sync_pointer_from_remote(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options.remote_root,
    )
    .expect("load latest")
    .expect("previous latest");
    assert_eq!(
        latest.revision_id,
        first.pointer.expect("first pointer").revision_id
    );
    super::protocol::read_snapshot_for_pointer(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options,
        &latest,
    )
    .expect("previous snapshot remains readable");
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn compatibility_snapshot_failure_does_not_reverse_committed_push() {
    let source_dir = unique_temp_dir("cloud-current-failure-source");
    let unused_remote = unique_temp_dir("cloud-current-failure-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let remote = MemoryRemote::default();
    remote.fail_next_write_containing(super::SYNC_CURRENT_FILE);

    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("committed push");

    let pointer = pushed.pointer.expect("pointer");
    let latest = super::load_sync_pointer_from_remote(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options.remote_root,
    )
    .expect("load latest")
    .expect("latest");
    assert_eq!(latest.revision_id, pointer.revision_id);
    super::protocol::read_snapshot_for_pointer(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options,
        &pointer,
    )
    .expect("immutable snapshot");
    assert!(
        remote
            .read_if_exists(&remote_path(
                &source_options.remote_root,
                super::SYNC_CURRENT_FILE
            ))
            .expect("read current")
            .is_none()
    );
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn concurrent_pointer_update_is_rejected_before_commit() {
    let source_dir = unique_temp_dir("cloud-concurrent-source");
    let unused_remote = unique_temp_dir("cloud-concurrent-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let remote = ConcurrentUpdateRemote::default();
    let store = ConnectionStore::open(&source_dir).expect("source store");
    store
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("first", "First", "bash")],
        })
        .expect("seed first");
    drop(store);
    let first =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("first push");
    ConnectionStore::open(&source_dir)
        .expect("source store reopen")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("second", "Second", "zsh")],
        })
        .expect("seed second");
    let competitor = remote_pointer("competitor", "competing-hash");
    remote.replace_latest_on_second_read(
        TestLocalStore
            .encode_sync_pointer(&competitor)
            .expect("encode competing pointer"),
    );

    let error = push_snapshot_with_remote(&source_options, &remote, &first.state, false)
        .expect_err("concurrent update");

    assert!(matches!(error, CloudSyncError::ConcurrentUpdate { .. }));
    let latest = super::load_sync_pointer_from_remote(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options.remote_root,
    )
    .expect("load latest")
    .expect("latest");
    assert_eq!(latest.revision_id, competitor.revision_id);
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn pull_rejects_hash_revision_and_corrupted_snapshot_data() {
    let source_dir = unique_temp_dir("cloud-validation-source");
    let target_dir = unique_temp_dir("cloud-validation-target");
    let unused_remote = unique_temp_dir("cloud-validation-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let target_options = options(&target_dir, &unused_remote, "target-device");
    let remote = MemoryRemote::default();
    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push");
    let pointer = pushed.pointer.expect("pointer");
    remote
        .delete(&super::heads::device_head_path(
            &source_options.remote_root,
            &source_options.device_id,
        ))
        .unwrap();
    let snapshot_path = remote_path(
        &source_options.remote_root,
        &super::legacy_sync_snapshot_file(&pointer.revision_id),
    );
    let encrypted = remote
        .read_if_exists(&snapshot_path)
        .expect("read snapshot")
        .expect("snapshot");

    let mut wrong_hash = pointer.clone();
    wrong_hash.payload_hash = "wrong-hash".to_string();
    remote
        .write(
            &remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE),
            &TestLocalStore
                .encode_sync_pointer(&wrong_hash)
                .expect("encode wrong hash pointer"),
        )
        .expect("write wrong hash pointer");
    assert!(matches!(
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true),
        Err(CloudSyncError::Conflict(conflict))
            if conflict.kind == CloudConflictKind::RemoteInconsistent
    ));

    let mut wrong_revision = pointer.clone();
    wrong_revision.revision_id = "wrong-revision".to_string();
    remote
        .write(
            &remote_path(
                &source_options.remote_root,
                &super::legacy_sync_snapshot_file(&wrong_revision.revision_id),
            ),
            &encrypted,
        )
        .expect("write aliased snapshot");
    remote
        .write(
            &remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE),
            &TestLocalStore
                .encode_sync_pointer(&wrong_revision)
                .expect("encode wrong revision pointer"),
        )
        .expect("write wrong revision pointer");
    assert!(matches!(
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true),
        Err(CloudSyncError::Conflict(conflict))
            if conflict.kind == CloudConflictKind::RemoteInconsistent
    ));

    remote
        .write(
            &remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE),
            &TestLocalStore
                .encode_sync_pointer(&pointer)
                .expect("encode pointer"),
        )
        .expect("restore pointer");
    remote
        .write(&snapshot_path, b"broken")
        .expect("write corrupt snapshot");
    let recovered =
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true)
            .expect("matching current repairs corrupt immutable snapshot");
    assert_eq!(recovered.outcome, CloudSyncOutcome::UpToDate);
    remote
        .write(&snapshot_path, b"broken")
        .expect("break snapshot again");
    remote
        .write(
            &remote_path(&source_options.remote_root, super::SYNC_CURRENT_FILE),
            b"broken",
        )
        .expect("break compatible current");
    assert!(matches!(
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true),
        Err(CloudSyncError::Conflict(conflict))
            if conflict.kind == CloudConflictKind::RemoteInconsistent
                && conflict.recovery_revision.is_none()
    ));

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn missing_immutable_snapshot_is_migrated_from_matching_current() {
    let source_dir = unique_temp_dir("cloud-migrate-source");
    let target_dir = unique_temp_dir("cloud-migrate-target");
    let unused_remote = unique_temp_dir("cloud-migrate-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let target_options = options(&target_dir, &unused_remote, "target-device");
    let remote = MemoryRemote::default();
    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn", "Migrated", "bash")],
        })
        .expect("seed");

    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push");
    let pointer = pushed.pointer.expect("pointer");
    let snapshot_path = remote_path(
        &source_options.remote_root,
        &super::legacy_sync_snapshot_file(&pointer.revision_id),
    );
    remote.files.lock().expect("memory").remove(&snapshot_path);

    pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true)
        .expect("legacy migration pull");

    assert!(
        remote
            .files
            .lock()
            .expect("memory")
            .contains_key(&snapshot_path)
    );
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn inconsistent_remote_requires_explicit_current_recovery() {
    let first_dir = unique_temp_dir("cloud-recover-first");
    let second_dir = unique_temp_dir("cloud-recover-second");
    let target_dir = unique_temp_dir("cloud-recover-target");
    let unused_remote = unique_temp_dir("cloud-recover-unused");
    let first_options = options(&first_dir, &unused_remote, "first-device");
    let second_options = options(&second_dir, &unused_remote, "second-device");
    let target_options = options(&target_dir, &unused_remote, "target-device");
    let remote = MemoryRemote::default();

    ConnectionStore::open(&first_dir)
        .expect("first")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("first", "Recover Me", "bash")],
        })
        .expect("seed first");
    let first =
        push_snapshot_with_remote(&first_options, &remote, &CloudSyncState::default(), false)
            .expect("first push");
    let current_path = remote_path(&first_options.remote_root, super::SYNC_CURRENT_FILE);
    let recoverable_current = remote
        .files
        .lock()
        .expect("memory")
        .get(&current_path)
        .cloned()
        .expect("current");

    ConnectionStore::open(&second_dir)
        .expect("second")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("second", "New Head", "zsh")],
        })
        .expect("seed second");
    let second =
        push_snapshot_with_remote(&second_options, &remote, &CloudSyncState::default(), true)
            .expect("second push");
    let second_pointer = second.pointer.expect("second pointer");
    let second_snapshot_path = remote_path(
        &second_options.remote_root,
        &super::legacy_sync_snapshot_file(&second_pointer.revision_id),
    );
    {
        let mut files = remote.files.lock().expect("memory");
        files.remove(&second_snapshot_path);
        files.insert(current_path, recoverable_current);
    }

    let error =
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true)
            .expect_err("remote must be inconsistent");
    let CloudSyncError::Conflict(preview) = error else {
        panic!("expected structured conflict");
    };
    assert_eq!(preview.kind, CloudConflictKind::RemoteInconsistent);
    assert_eq!(
        preview.recovery_revision.as_deref(),
        first
            .pointer
            .as_ref()
            .map(|pointer| pointer.revision_id.as_str())
    );

    let recovered =
        recover_current_snapshot_with_remote(&target_options, &remote).expect("recover current");
    assert_ne!(
        recovered
            .pointer
            .as_ref()
            .map(|pointer| pointer.revision_id.as_str()),
        first
            .pointer
            .as_ref()
            .map(|pointer| pointer.revision_id.as_str())
    );
    let sessions = ConnectionStore::open(&target_dir)
        .expect("target")
        .load_sessions()
        .expect("sessions");
    assert_eq!(sessions.connections[0].name, "Recover Me");

    std::fs::remove_dir_all(first_dir).ok();
    std::fs::remove_dir_all(second_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn snippet_remote_codec_matches_legacy_blob_layout_and_syncs() {
    let source_dir = unique_temp_dir("cloud-snippet-source");
    let target_dir = unique_temp_dir("cloud-snippet-target");
    let remote_dir = unique_temp_dir("cloud-snippet-unused");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let backend = MemorySnippetBackend::default();
    let remote = SnippetRemote::new("gitee_snippet", backend);

    assert_eq!(
        snippet_remote_path(&snippet_remote_filename("nyaterm/sync/latest.redb")).as_deref(),
        Some("nyaterm/sync/latest.redb")
    );
    assert_eq!(
        decode_snippet_blob(&encode_snippet_blob(b"hello")).expect("decode"),
        b"hello"
    );

    ConnectionStore::open(&source_dir)
        .expect("source store")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Snippet Shell", "bash")],
        })
        .expect("seed source");

    let push =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push snippet");
    assert_eq!(push.status.provider, "gitee_snippet");
    assert!(
        remote
            .read_if_exists("nyaterm/sync/latest.redb")
            .expect("snippet pointer")
            .is_some()
    );

    let pull =
        pull_snapshot_with_remote(&target_options, &remote, &CloudSyncState::default(), true)
            .expect("pull snippet");
    assert_eq!(pull.status.provider, "gitee_snippet");

    let loaded = ConnectionStore::open(&target_dir)
        .expect("target store")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Snippet Shell");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn gitee_http_backend_fetches_raw_filename_with_access_token() {
    let settings = GiteeSnippetSyncSettings {
        api_endpoint: "https://gitee.example/api/v5/".to_string(),
        gist_id: "gist-1".to_string(),
        access_token: Some("token-1".to_string().into()),
    };
    let client = RecordingSnippetHttpClient::new(vec![SnippetHttpResponse {
        status: 200,
        body: encode_snippet_blob(b"hello"),
    }]);
    let backend = GiteeSnippetHttpBackend::new(&settings, client.clone()).expect("backend");

    let content = backend
        .fetch_blob(&snippet_remote_filename("nyaterm/sync/latest.redb"))
        .expect("fetch blob")
        .expect("blob");

    assert_eq!(decode_snippet_blob(&content).expect("decode"), b"hello");
    let requests = client.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, SnippetHttpMethod::Get);
    assert_eq!(
        requests[0].query.get("access_token").map(String::as_str),
        Some("token-1")
    );
    assert!(requests[0].url.contains("/gists/gist-1/raw/nyaterm-"));
}

#[test]
fn github_gist_http_backend_fetches_raw_url_for_truncated_file() {
    let filename = snippet_remote_filename("nyaterm/sync/current.redb.enc");
    let settings = GithubGistSyncSettings {
        gist_id: "gist-2".to_string(),
        access_token: Some("gh-token".to_string().into()),
    };
    let document = serde_json::json!({
        "files": {
            filename.clone(): {
                "content": "partial",
                "raw_url": "https://gist.example/raw/file",
                "truncated": true
            }
        }
    });
    let client = RecordingSnippetHttpClient::new(vec![
        SnippetHttpResponse {
            status: 200,
            body: document.to_string(),
        },
        SnippetHttpResponse {
            status: 200,
            body: encode_snippet_blob(b"full"),
        },
    ]);
    let backend = GithubGistHttpBackend::new(&settings, client.clone()).expect("backend");

    let content = backend
        .fetch_blob(&filename)
        .expect("fetch blob")
        .expect("blob");

    assert_eq!(decode_snippet_blob(&content).expect("decode"), b"full");
    let requests = client.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].url, "https://api.github.com/gists/gist-2");
    assert_eq!(requests[1].url, "https://gist.example/raw/file");
    assert_eq!(
        requests[0].headers.get("Authorization").map(String::as_str),
        Some("Bearer gh-token")
    );
}

#[test]
fn github_gist_http_backend_retries_retryable_update_conflict() {
    let settings = GithubGistSyncSettings {
        gist_id: "gist-3".to_string(),
        access_token: Some("gh-token".to_string().into()),
    };
    let client = RecordingSnippetHttpClient::new(vec![
        SnippetHttpResponse {
            status: 409,
            body: r#"{"message":"Gist cannot be updated."}"#.to_string(),
        },
        SnippetHttpResponse {
            status: 200,
            body: "{}".to_string(),
        },
    ]);
    let backend = GithubGistHttpBackend::new(&settings, client.clone()).expect("backend");
    let mut files = BTreeMap::new();
    files.insert("nyaterm-rev.blob".to_string(), Some("payload".to_string()));

    backend.patch_blobs(files).expect("patch retry");

    let requests = client.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[0].method, SnippetHttpMethod::Patch);
}

#[test]
fn snippet_patch_bodies_match_gitee_and_github_shapes() {
    let mut files = BTreeMap::new();
    files.insert("nyaterm-a.blob".to_string(), Some("payload".to_string()));
    files.insert("nyaterm-b.blob".to_string(), None);

    let gitee = gitee_snippet_patch_body("token", files.clone());
    assert_eq!(gitee["access_token"], "token");
    assert_eq!(gitee["files"]["nyaterm-a.blob"]["content"], "payload");
    assert!(gitee["files"]["nyaterm-b.blob"].is_null());

    let github = github_gist_patch_body(files);
    assert!(github.get("access_token").is_none());
    assert_eq!(github["files"]["nyaterm-a.blob"]["content"], "payload");
    assert!(github["files"]["nyaterm-b.blob"].is_null());
}

#[test]
fn local_cloud_sync_detects_push_conflict() {
    let source_dir = unique_temp_dir("cloud-conflict-source");
    let other_dir = unique_temp_dir("cloud-conflict-other");
    let remote_dir = unique_temp_dir("cloud-conflict-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let other_options = options(&other_dir, &remote_dir, "other-device");

    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Local A", "bash")],
        })
        .expect("seed source");
    let source_state = push_local_snapshot(&source_options, &CloudSyncState::default(), false)
        .expect("initial push")
        .state;

    ConnectionStore::open(&other_dir)
        .expect("other")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-2", "Remote B", "zsh")],
        })
        .expect("seed other");
    push_local_snapshot(&other_options, &CloudSyncState::default(), true)
        .expect("remote force push");

    ConnectionStore::open(&source_dir)
        .expect("source reopen")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Local Changed", "fish")],
        })
        .expect("change source");
    let error =
        push_local_snapshot(&source_options, &source_state, false).expect_err("conflict expected");
    assert!(matches!(error, CloudSyncError::Conflict(_)));

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(other_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn local_cloud_sync_detects_pull_conflict_until_forced() {
    let source_dir = unique_temp_dir("cloud-pull-conflict-source");
    let target_dir = unique_temp_dir("cloud-pull-conflict-target");
    let other_dir = unique_temp_dir("cloud-pull-conflict-other");
    let remote_dir = unique_temp_dir("cloud-pull-conflict-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let target_options = options(&target_dir, &remote_dir, "target-device");
    let other_options = options(&other_dir, &remote_dir, "other-device");

    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Initial", "bash")],
        })
        .expect("seed source");
    push_local_snapshot(&source_options, &CloudSyncState::default(), false).expect("initial push");
    let target_state = pull_local_snapshot(&target_options, &CloudSyncState::default(), true)
        .expect("initial pull")
        .state;

    ConnectionStore::open(&other_dir)
        .expect("other")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-2", "Remote Changed", "zsh")],
        })
        .expect("seed other");
    push_local_snapshot(&other_options, &CloudSyncState::default(), true)
        .expect("remote force push");

    ConnectionStore::open(&target_dir)
        .expect("target reopen")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Local Changed", "fish")],
        })
        .expect("change target");

    let error = pull_local_snapshot(&target_options, &target_state, false)
        .expect_err("pull conflict expected");
    assert!(matches!(error, CloudSyncError::Conflict(_)));

    pull_local_snapshot(&target_options, &target_state, true).expect("forced pull");
    let loaded = ConnectionStore::open(&target_dir)
        .expect("target final")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Remote Changed");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(other_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn local_cloud_sync_wrong_password_does_not_replace_target() {
    let source_dir = unique_temp_dir("cloud-password-source");
    let target_dir = unique_temp_dir("cloud-password-target");
    let remote_dir = unique_temp_dir("cloud-password-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let mut wrong_options = options(&target_dir, &remote_dir, "target-device");
    wrong_options.master_password = "wrong".to_string().into();

    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Remote State", "bash")],
        })
        .expect("seed source");
    push_local_snapshot(&source_options, &CloudSyncState::default(), false).expect("push");

    ConnectionStore::open(&target_dir)
        .expect("target")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("keep", "Keep Local", "zsh")],
        })
        .expect("seed target");

    let error = pull_local_snapshot(&wrong_options, &CloudSyncState::default(), true)
        .expect_err("wrong password");
    // A payload that cannot be decrypted is reported as a recoverable conflict,
    // and the message carries the remote path, byte count and digest so the
    // cause can be told apart from "the cloud copy is gone".
    let preview = match error {
        CloudSyncError::Conflict(preview) => *preview,
        other => panic!("expected a recoverable remote-inconsistent conflict, got {other}"),
    };
    assert_eq!(preview.kind, CloudConflictKind::RemoteInconsistent);
    assert!(preview.recovery_revision.is_none());
    assert!(
        preview.message.contains("could not be decrypted"),
        "{}",
        preview.message
    );
    assert!(
        preview.message.contains("sync/snapshots/"),
        "{}",
        preview.message
    );
    assert!(preview.message.contains("sha256"), "{}", preview.message);
    assert!(preview.message.contains(" bytes"), "{}", preview.message);
    let loaded = ConnectionStore::open(&target_dir)
        .expect("target reopen")
        .load_sessions()
        .expect("load target");
    assert_eq!(loaded.connections[0].name, "Keep Local");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn wrong_master_password_blocks_overwriting_the_cloud_copy() {
    let source_dir = unique_temp_dir("cloud-guard-source");
    let target_dir = unique_temp_dir("cloud-guard-target");
    let remote_dir = unique_temp_dir("cloud-guard-remote");
    let source_options = options(&source_dir, &remote_dir, "source-device");
    let mut wrong_options = options(&target_dir, &remote_dir, "target-device");
    wrong_options.master_password = "wrong".to_string().into();

    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Remote State", "bash")],
        })
        .expect("seed source");
    push_local_snapshot(&source_options, &CloudSyncState::default(), false).expect("push");
    ConnectionStore::open(&target_dir)
        .expect("target")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("keep", "Keep Local", "zsh")],
        })
        .expect("seed target");

    let store = VerifyingTestLocalStore {
        options: &wrong_options,
        valid_master_password: "secret",
    };
    let error =
        super::push_local_snapshot(&store, &wrong_options, &CloudSyncState::default(), true)
            .expect_err("a forced push must refuse to clobber a readable cloud copy");
    let preview = match error {
        CloudSyncError::Conflict(preview) => *preview,
        other => panic!("expected a recoverable conflict, got {other}"),
    };
    assert_eq!(preview.kind, CloudConflictKind::RemoteInconsistent);
    assert!(preview.overwrite_blocked);
    assert!(
        preview.message.contains("master password"),
        "{}",
        preview.message
    );

    // The remote head still points at the source revision, untouched.
    let head = super::load_sync_pointer(&OptionsTestLocalStore(&source_options), &source_options)
        .expect("load head")
        .expect("head");
    assert_eq!(head.payload_hash, preview.remote_payload_hash);

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn wrong_master_password_blocks_overwrite_when_only_current_can_authenticate() {
    for head_damage in ["missing", "truncated", "unauthentic"] {
        let source_dir = unique_temp_dir("cloud-current-guard-source");
        let target_dir = unique_temp_dir("cloud-current-guard-target");
        let unused_remote = unique_temp_dir("cloud-current-guard-unused");
        let source_options = options(&source_dir, &unused_remote, "source-device");
        let mut wrong_options = options(&target_dir, &unused_remote, "target-device");
        wrong_options.master_password = "wrong".to_string().into();
        let remote = MemoryRemote::default();
        let pushed =
            push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
                .expect("seed remote");
        let pointer = pushed.pointer.expect("pointer");
        let snapshot_path = remote_path(
            &source_options.remote_root,
            &super::legacy_sync_snapshot_file(&pointer.revision_id),
        );
        match head_damage {
            "missing" => remote.delete(&snapshot_path).expect("remove head snapshot"),
            "truncated" => remote
                .write(&snapshot_path, &[0; 12])
                .expect("truncate head"),
            "unauthentic" => remote.write(&snapshot_path, &[7; 64]).expect("alter head"),
            _ => unreachable!(),
        }
        let before = remote.files.lock().expect("memory lock").clone();
        let store = VerifyingTestLocalStore {
            options: &wrong_options,
            valid_master_password: "secret",
        };
        for force in [false, true] {
            let error = super::push_snapshot_with_remote(
                &store,
                &wrong_options,
                &remote,
                &CloudSyncState::default(),
                force,
            )
            .expect_err("current must remain protected even when the head is unusable");
            let CloudSyncError::Conflict(preview) = error else {
                panic!("expected a recoverable conflict, got {error}");
            };
            assert_eq!(preview.kind, CloudConflictKind::RemoteInconsistent);
            assert!(
                preview.overwrite_blocked,
                "{head_damage}: {}",
                preview.message
            );
            assert!(preview.recovery_revision.is_none());
            assert!(
                preview.message.contains(&pointer.revision_id),
                "{}",
                preview.message
            );
            assert!(
                preview.message.contains(super::SYNC_CURRENT_FILE),
                "{}",
                preview.message
            );
            assert!(
                preview.message.contains("does not match"),
                "{}",
                preview.message
            );
            assert_eq!(*remote.files.lock().expect("memory lock"), before);
        }
        std::fs::remove_dir_all(source_dir).ok();
        std::fs::remove_dir_all(target_dir).ok();
        std::fs::remove_dir_all(unused_remote).ok();
    }
}

#[test]
fn forced_push_overwrites_an_unreadable_remote_head() {
    let source_dir = unique_temp_dir("cloud-force-source");
    let target_dir = unique_temp_dir("cloud-force-target");
    let unused_remote = unique_temp_dir("cloud-force-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let target_options = options(&target_dir, &unused_remote, "target-device");
    let remote = MemoryRemote::default();

    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Foreign State", "bash")],
        })
        .expect("seed source");
    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push");
    let pointer = pushed.pointer.expect("pointer");
    let snapshot_path = remote_path(
        &source_options.remote_root,
        &super::legacy_sync_snapshot_file(&pointer.revision_id),
    );
    // Replace both the immutable snapshot and the compatible current copy with
    // bytes that cannot be decrypted, so nothing can repair the head.
    remote
        .write(&snapshot_path, &[7u8; 64])
        .expect("corrupt snapshot");
    remote
        .write(
            &remote_path(&source_options.remote_root, super::SYNC_CURRENT_FILE),
            &[9u8; 64],
        )
        .expect("corrupt current");

    // An unforced push reports a recoverable conflict instead of a dead end.
    let store = VerifyingTestLocalStore {
        options: &target_options,
        valid_master_password: "secret",
    };
    let error = super::push_snapshot_with_remote(
        &store,
        &target_options,
        &remote,
        &CloudSyncState::default(),
        false,
    )
    .expect_err("unforced push must not clobber the remote");
    let preview = match error {
        CloudSyncError::Conflict(preview) => *preview,
        other => panic!("expected a recoverable conflict, got {other}"),
    };
    assert_eq!(preview.kind, CloudConflictKind::RemoteInconsistent);
    assert!(!preview.overwrite_blocked);
    assert!(
        preview.message.contains("password is correct"),
        "{}",
        preview.message
    );

    // ...and a forced push is the documented way out.
    let forced = super::push_snapshot_with_remote(
        &store,
        &target_options,
        &remote,
        &CloudSyncState::default(),
        true,
    )
    .expect("forced push");
    assert_eq!(forced.outcome, CloudSyncOutcome::Uploaded);
    let head = super::load_sync_pointer_from_remote(
        &OptionsTestLocalStore(&target_options),
        &remote,
        &target_options.remote_root,
    )
    .expect("load head")
    .expect("head");
    assert_ne!(head.revision_id, pointer.revision_id);

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn push_survives_a_remote_whose_reads_lag_behind_its_writes() {
    let source_dir = unique_temp_dir("cloud-stale-source");
    let unused_remote = unique_temp_dir("cloud-stale-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Lagging Gateway", "bash")],
        })
        .expect("seed source");
    // Every read of a freshly written path still returns the previous content
    // once, which is how a WebDAV gateway with a slow write-back cache behaves.
    let remote = EventuallyConsistentRemote::new(1);

    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("push through a lagging gateway");
    assert_eq!(pushed.outcome, CloudSyncOutcome::Uploaded);

    let pointer = pushed.pointer.expect("pointer");
    let stored = super::load_sync_pointer_from_remote(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options.remote_root,
    )
    .expect("load head")
    .expect("head");
    assert_eq!(stored, pointer);
    super::protocol::read_snapshot_for_pointer(
        &OptionsTestLocalStore(&source_options),
        &remote,
        &source_options,
        &pointer,
    )
    .expect("the uploaded snapshot is readable");

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn push_waits_for_visibility_without_restarting_remote_propagation() {
    let source_dir = unique_temp_dir("cloud-delayed-source");
    let unused_remote = unique_temp_dir("cloud-delayed-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    let remote = DelayedVisibilityRemote {
        inner: MemoryRemote::default(),
        pending: Mutex::new(HashMap::new()),
        writes: Mutex::new(HashMap::new()),
        // Longer than the first backoff, shorter than the full retry window.
        delay: super::protocol::READBACK_VERIFY_BACKOFF * 2,
    };
    let pushed =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("wait for snapshot and pointer propagation without repeating PUT");
    assert_eq!(pushed.outcome, CloudSyncOutcome::Uploaded);
    let pointer = pushed.pointer.expect("pointer");
    let snapshot_path = remote_path(
        &source_options.remote_root,
        &super::legacy_sync_snapshot_file(&pointer.revision_id),
    );
    let latest_path = remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE);
    let writes = remote.writes.lock().expect("writes lock");
    assert_eq!(writes.get(&snapshot_path), Some(&1));
    assert_eq!(writes.get(&latest_path), Some(&1));
    assert_eq!(
        super::load_sync_pointer_from_remote(
            &OptionsTestLocalStore(&source_options),
            &remote,
            &source_options.remote_root,
        )
        .expect("load head"),
        Some(pointer),
    );
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn a_remote_that_does_not_keep_the_uploaded_bytes_reports_a_divergent_write() {
    let source_dir = unique_temp_dir("cloud-divergent-source");
    let unused_remote = unique_temp_dir("cloud-divergent-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Truncating Gateway", "bash")],
        })
        .expect("seed source");
    // The remote accepts every upload and keeps only part of it, so no read-back
    // ever returns the bytes that were sent.
    let remote = MemoryRemote {
        write_prefix_limit: Some(64),
        ..MemoryRemote::default()
    };

    let error =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect_err("a remote that drops part of the upload cannot be verified");
    let message = error.to_string();
    // The bytes never matched what was sent, so the failure is reported as a
    // write that did not stick — not as a payload that cannot be decrypted,
    // which is what the same symptom looks like after the fact.
    assert!(
        message.contains("did not keep the snapshot just written"),
        "unexpected message: {message}"
    );
    assert!(
        message.contains("the remote accepted the upload but serves different data"),
        "unexpected message: {message}"
    );
    assert_eq!(
        message.matches("sha256").count(),
        2,
        "both digests are reported: {message}"
    );

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn a_truncated_compatibility_pointer_does_not_block_push_when_a_device_head_exists() {
    let source_dir = unique_temp_dir("cloud-truncated-pointer-source");
    let unused_remote = unique_temp_dir("cloud-truncated-pointer-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Truncated Pointer", "bash")],
        })
        .expect("seed source");
    let remote = MemoryRemote::default();
    let first =
        push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), false)
            .expect("first push");
    ConnectionStore::open(&source_dir)
        .unwrap()
        .replace_sessions(&SessionsConfig {
            connections: vec![local_connection("conn-1", "After edit", "bash")],
            ..Default::default()
        })
        .unwrap();
    let latest_path = remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE);
    remote
        .files
        .lock()
        .expect("files lock")
        .get_mut(&latest_path)
        .expect("pointer")
        .truncate(64);

    let store = OptionsTestLocalStore(&source_options);
    assert!(
        super::load_sync_pointer_from_remote(&store, &remote, &source_options.remote_root).is_err(),
        "the truncated pointer stays visibly corrupt"
    );
    super::probe_remote_sync(&store, &remote, &source_options.remote_root)
        .expect("a device head makes the shared pointer advisory");
    let pushed = push_snapshot_with_remote(&source_options, &remote, &first.state, false)
        .expect("a truncated pointer must not block a push");
    assert_eq!(pushed.outcome, CloudSyncOutcome::Uploaded);
    assert_eq!(
        super::load_sync_pointer_from_remote(&store, &remote, &source_options.remote_root)
            .expect("repair read"),
        pushed.pointer
    );

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn a_truncated_compatibility_pointer_remains_fatal_without_device_heads() {
    let source_dir = unique_temp_dir("cloud-truncated-legacy-source");
    let unused_remote = unique_temp_dir("cloud-truncated-legacy-unused");
    let source_options = options(&source_dir, &unused_remote, "source-device");
    ConnectionStore::open(&source_dir)
        .expect("source")
        .replace_sessions(&SessionsConfig {
            custom_icons: Vec::new(),
            groups: Vec::new(),
            connections: vec![local_connection("conn-1", "Truncated Legacy", "bash")],
        })
        .expect("seed source");
    let remote = MemoryRemote::default();
    push_snapshot_with_remote(&source_options, &remote, &CloudSyncState::default(), true)
        .expect("first push");
    let heads_prefix = remote_path(&source_options.remote_root, super::heads::HEADS_DIR);
    remote
        .files
        .lock()
        .expect("files lock")
        .retain(|path, _| !path.starts_with(&heads_prefix));
    let latest_path = remote_path(&source_options.remote_root, super::SYNC_LATEST_FILE);
    remote
        .files
        .lock()
        .expect("files lock")
        .get_mut(&latest_path)
        .expect("pointer")
        .truncate(64);

    let store = OptionsTestLocalStore(&source_options);
    let error = super::probe_remote_sync(&store, &remote, &source_options.remote_root)
        .expect_err("without a device head the corrupt pointer has no safe replacement");
    assert!(matches!(
        error,
        CloudSyncError::PortableSnapshot(_) | CloudSyncError::Json(_)
    ));

    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(unused_remote).ok();
}

#[test]
fn masked_cloud_sync_merge_preserves_provider_secrets() {
    let mut current = CloudSyncSettings::default();
    current.webdav.password = Some("webdav-password".to_string().into());
    current.s3.secret_access_key = Some("s3-secret".to_string().into());
    current.google_drive.access_token = Some("google-access".to_string().into());
    current.google_drive.refresh_token = Some("google-refresh".to_string().into());
    current.google_drive.client_secret = Some("google-secret".to_string().into());
    current.onedrive.access_token = Some("onedrive-access".to_string().into());
    current.aliyun_drive.refresh_token = Some("aliyun-refresh".to_string().into());
    current.github_gist.access_token = Some("github-token".to_string().into());

    let mut next = CloudSyncSettings::default();
    next.webdav.password = Some(MASKED_SECRET_VALUE.to_string().into());
    next.s3.secret_access_key = Some(String::new().into());
    next.google_drive.access_token = Some(MASKED_SECRET_VALUE.to_string().into());
    next.google_drive.refresh_token = Some(MASKED_SECRET_VALUE.to_string().into());
    next.google_drive.client_secret = Some(MASKED_SECRET_VALUE.to_string().into());
    next.onedrive.access_token = Some(MASKED_SECRET_VALUE.to_string().into());
    next.aliyun_drive.refresh_token = Some(MASKED_SECRET_VALUE.to_string().into());
    next.github_gist.access_token = Some("replacement".to_string().into());

    let merged = merge_masked_cloud_sync_settings(&current, next);

    assert_eq!(merged.webdav.password.as_deref(), Some("webdav-password"));
    assert_eq!(merged.s3.secret_access_key, None);
    assert_eq!(
        merged.google_drive.access_token.as_deref(),
        Some("google-access")
    );
    assert_eq!(
        merged.google_drive.refresh_token.as_deref(),
        Some("google-refresh")
    );
    assert_eq!(
        merged.google_drive.client_secret.as_deref(),
        Some("google-secret")
    );
    assert_eq!(
        merged.onedrive.access_token.as_deref(),
        Some("onedrive-access")
    );
    assert_eq!(
        merged.aliyun_drive.refresh_token.as_deref(),
        Some("aliyun-refresh")
    );
    assert_eq!(
        merged.github_gist.access_token.as_deref(),
        Some("replacement")
    );
}

fn remote_pointer(revision_id: &str, payload_hash: &str) -> RemoteSyncPointer {
    RemoteSyncPointer {
        schema_version: super::REMOTE_SYNC_POINTER_SCHEMA_VERSION,
        revision_id: revision_id.to_string(),
        created_at_ms: 2,
        payload_hash: payload_hash.to_string(),
        device_id: "remote-device".to_string(),
        app_version: "test".to_string(),
        sync_clock: None,
    }
}

fn synced_state(revision_id: &str, payload_hash: &str) -> CloudSyncState {
    CloudSyncState {
        device_id: "local-device".to_string(),
        last_synced_payload_hash: Some(payload_hash.to_string()),
        last_applied_remote_revision: Some(revision_id.to_string()),
        last_checked_at_ms: None,
        last_synced_at_ms: None,
        ..CloudSyncState::default()
    }
}

#[test]
fn cloud_sync_settings_default_auto_pull_remote_changes_to_enabled() {
    let settings: CloudSyncSettings =
        serde_json::from_str(r#"{"enabled":true}"#).expect("legacy settings deserialize");

    assert!(settings.auto_pull_remote_changes);
    assert!(CloudSyncSettings::default().auto_pull_remote_changes);
    assert_eq!(settings.sync_debounce_seconds, 60);
    let explicit: CloudSyncSettings =
        serde_json::from_str(r#"{"enabled":true,"sync_debounce_seconds":15}"#)
            .expect("existing debounce setting deserialize");
    assert_eq!(explicit.sync_debounce_seconds, 15);
}

#[test]
fn legacy_cloud_sync_state_defaults_maintenance_fields() {
    let state: CloudSyncState = serde_json::from_value(serde_json::json!({
        "device_id": "device", "last_synced_payload_hash": "hash",
        "last_applied_remote_revision": "revision",
        "last_checked_at_ms": 10, "last_synced_at_ms": 20
    }))
    .expect("legacy cloud sync state");
    assert!(state.last_validated_remote_revision.is_none());
    assert!(state.last_full_validation_at_ms.is_none());
    assert!(state.last_gc_attempt_at_ms.is_none());
    assert_eq!(
        serde_json::from_value::<CloudSyncState>(serde_json::to_value(&state).unwrap()).unwrap(),
        state
    );
}

#[test]
fn remote_check_decides_up_to_date_when_local_and_remote_match() {
    let state = synced_state("r1", "hash-1");
    let remote = remote_pointer("r2", "hash-1");

    assert_eq!(
        decide_cloud_remote_check(&state, "hash-1", &remote, true),
        CloudRemoteCheckDecision::UpToDate
    );
}

#[test]
fn remote_check_decides_auto_pull_when_remote_changed_and_local_clean() {
    let state = synced_state("r1", "hash-1");
    let remote = remote_pointer("r2", "hash-2");

    assert_eq!(
        decide_cloud_remote_check(&state, "hash-1", &remote, true),
        CloudRemoteCheckDecision::AutoPull
    );
}

#[test]
fn remote_check_decides_remote_available_when_auto_pull_disabled() {
    let state = synced_state("r1", "hash-1");
    let remote = remote_pointer("r2", "hash-2");

    assert_eq!(
        decide_cloud_remote_check(&state, "hash-1", &remote, false),
        CloudRemoteCheckDecision::RemoteAvailable
    );
}

#[test]
fn remote_check_decides_local_changed_when_only_local_changed() {
    let state = synced_state("r1", "hash-1");
    let remote = remote_pointer("r1", "hash-remote");

    assert_eq!(
        decide_cloud_remote_check(&state, "hash-local", &remote, true),
        CloudRemoteCheckDecision::LocalChanged
    );
}

#[test]
fn remote_check_decides_conflict_when_local_and_remote_changed() {
    let state = synced_state("r1", "hash-1");
    let remote = remote_pointer("r2", "hash-2");

    assert_eq!(
        decide_cloud_remote_check(&state, "hash-local", &remote, true),
        CloudRemoteCheckDecision::Conflict
    );
}

fn options(config_dir: &Path, remote_dir: &Path, device_id: &str) -> LocalCloudSyncOptions {
    LocalCloudSyncOptions {
        device_name: None,
        config_dir: config_dir.to_path_buf(),
        portable_key_path: None,
        remote_dir: remote_dir.to_path_buf(),
        remote_root: "nyaterm".to_string(),
        device_id: device_id.to_string(),
        app_version: "test".to_string(),
        master_password: "secret".to_string().into(),
        enabled: true,
    }
}

fn local_connection(id: &str, name: &str, shell: &str) -> SavedConnection {
    SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: id.to_string(),
        name: name.to_string(),
        config: ConnectionType::LocalTerminal {
            shell_path: shell.to_string(),
            shell_args: String::new(),
            working_dir: None,
            ai_execution_profile: AiExecutionProfile::Auto,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        recording: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    }
}

fn unique_temp_dir(name: &str) -> crate::test_support::TestTempDir {
    let dir = crate::test_support::TestTempDir::new(&format!("nyaterm-cloud-sync-{name}"));
    std::fs::create_dir_all(dir.path()).expect("create temp dir");
    dir
}

fn history_line(id: &str, timestamp_ms: u64) -> String {
    serde_json::json!({
        "domain": CLOUD_SYNC_HISTORY_DOMAIN,
        "event": CLOUD_SYNC_HISTORY_EVENT,
        "message": format!("history {id}"),
        "data": {
            "id": id,
            "timestamp_ms": timestamp_ms,
            "kind": "sync",
            "status": "success",
            "trigger": "manual_pull",
            "provider": "webdav",
            "revision": null,
            "duration_ms": 1,
        }
    })
    .to_string()
}

#[test]
fn capacity_cleanup_protects_head_target_foreign_and_corrupted_snapshots() {
    let dir = unique_temp_dir("capacity-source");
    let options = options(&dir, &dir, "device");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote {
        capacity_limit: Some(10),
        ..Default::default()
    };
    let mut snapshots = Vec::new();
    for (age, revision) in ["old", "head", "target", "recent"].into_iter().enumerate() {
        let mut snapshot = crate::portable_snapshot::project_fixed_sync_snapshot(
            &store.build_sync_snapshot(&options).unwrap(),
        )
        .unwrap();
        snapshot.meta.revision_id = revision.into();
        snapshot.meta.created_at_ms = age as u64;
        snapshot.recalculate_hash().unwrap();
        let bytes = store.encode_sync_snapshot(&snapshot, "secret").unwrap();
        remote
            .write(
                &remote_path("nyaterm", &super::legacy_sync_snapshot_file(revision)),
                &bytes,
            )
            .unwrap();
        snapshots.push(snapshot);
    }
    let pointer = super::protocol::pointer_from_snapshot(&snapshots[1]);
    super::write_sync_pointer(&store, &remote, "nyaterm", &pointer).unwrap();
    remote
        .write(
            &remote_path("nyaterm", super::SYNC_CURRENT_FILE),
            &store.encode_sync_snapshot(&snapshots[1], "secret").unwrap(),
        )
        .unwrap();
    remote
        .write("foreign/sync/snapshots/old.redb.enc", b"foreign")
        .unwrap();
    remote
        .write(
            &remote_path("nyaterm", &super::legacy_sync_snapshot_file("corrupted")),
            b"corrupted",
        )
        .unwrap();
    // An overwrite consumes no extra slot and must not collect the oldest snapshot.
    super::gc::reserve_snapshot_capacity(&store, &options, &remote, Some(&pointer), "target")
        .unwrap();
    let old = remote_path("nyaterm", &super::legacy_sync_snapshot_file("old"));
    assert!(remote.read_if_exists(&old).unwrap().is_some());
    super::gc::reserve_snapshot_capacity(&store, &options, &remote, Some(&pointer), "new").unwrap();
    assert!(remote.read_if_exists(&old).unwrap().is_none());
    assert!(
        remote
            .read_if_exists("foreign/sync/snapshots/old.redb.enc")
            .unwrap()
            .is_some()
    );
    assert!(
        remote
            .read_if_exists(&remote_path(
                "nyaterm",
                &super::legacy_sync_snapshot_file("corrupted")
            ))
            .unwrap()
            .is_some()
    );
    assert!(
        super::protocol::read_snapshot_for_pointer(&store, &remote, &options, &pointer).is_ok()
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn capacity_cleanup_rechecks_changed_or_unreadable_head_before_deleting() {
    for corrupt in [false, true] {
        let dir = unique_temp_dir("capacity-head-change");
        let options = options(&dir, &dir, "device");
        let store = OptionsTestLocalStore(&options);
        let remote = ConcurrentUpdateRemote {
            inner: MemoryRemote {
                capacity_limit: Some(7),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut snapshots = Vec::new();
        for (age, revision) in ["old", "expected", "spare"].into_iter().enumerate() {
            let mut snapshot = crate::portable_snapshot::project_fixed_sync_snapshot(
                &store.build_sync_snapshot(&options).unwrap(),
            )
            .unwrap();
            snapshot.meta.revision_id = revision.into();
            snapshot.meta.created_at_ms = age as u64;
            snapshot.recalculate_hash().unwrap();
            remote
                .write(
                    &remote_path("nyaterm", &super::legacy_sync_snapshot_file(revision)),
                    &store.encode_sync_snapshot(&snapshot, "secret").unwrap(),
                )
                .unwrap();
            snapshots.push(snapshot);
        }
        let expected = super::protocol::pointer_from_snapshot(&snapshots[1]);
        super::write_sync_pointer(&store, &remote, "nyaterm", &expected).unwrap();
        remote
            .write(
                &remote_path("nyaterm", super::SYNC_CURRENT_FILE),
                &store.encode_sync_snapshot(&snapshots[1], "secret").unwrap(),
            )
            .unwrap();
        let changed = super::protocol::pointer_from_snapshot(&snapshots[0]);
        remote.replace_latest_on_second_read(if corrupt {
            b"unreadable-head".to_vec()
        } else {
            store.encode_sync_pointer(&changed).unwrap()
        });
        let result =
            super::gc::reserve_snapshot_capacity(&store, &options, &remote, Some(&expected), "new");
        assert_eq!(result.is_err(), corrupt);
        for revision in ["old", "expected"] {
            assert!(
                remote
                    .read_if_exists(&remote_path(
                        "nyaterm",
                        &super::legacy_sync_snapshot_file(revision)
                    ))
                    .unwrap()
                    .is_some()
            );
        }
        assert_eq!(
            remote
                .read_if_exists(&remote_path(
                    "nyaterm",
                    &super::legacy_sync_snapshot_file("spare")
                ))
                .unwrap()
                .is_some(),
            corrupt
        );
    }
}

#[test]
fn capacity_cleanup_stops_on_delete_failure_without_removing_other_files() {
    let dir = unique_temp_dir("capacity-delete-failure");
    let options = options(&dir, &dir, "device");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote {
        capacity_limit: Some(2),
        fail_delete: true,
        ..Default::default()
    };
    for revision in ["old-a", "old-b"] {
        let mut snapshot = crate::portable_snapshot::project_fixed_sync_snapshot(
            &store.build_sync_snapshot(&options).unwrap(),
        )
        .unwrap();
        snapshot.meta.revision_id = revision.into();
        snapshot.recalculate_hash().unwrap();
        remote
            .write(
                &remote_path("nyaterm", &super::legacy_sync_snapshot_file(revision)),
                &store.encode_sync_snapshot(&snapshot, "secret").unwrap(),
            )
            .unwrap();
    }
    assert!(super::gc::reserve_snapshot_capacity(&store, &options, &remote, None, "new").is_err());
    assert_eq!(remote.files.lock().unwrap().len(), 2);
}

#[test]
fn cleanup_and_capacity_preserve_legacy_schema_three_snapshots() {
    let dir = unique_temp_dir("retained-legacy-snapshots");
    let options = options(&dir, &dir, "device");
    let store = OptionsTestLocalStore(&options);
    let remote = MemoryRemote {
        capacity_limit: Some(8),
        ..Default::default()
    };
    for index in 0..8 {
        let mut snapshot = RawPortableSnapshot::sync("legacy-device", "supported-version");
        assert_eq!(snapshot.meta.schema_version, 3);
        snapshot.meta.revision_id = format!("legacy-{index}");
        snapshot.meta.created_at_ms = index;
        snapshot.recalculate_hash().unwrap();
        remote
            .write(
                &remote_path(
                    "nyaterm",
                    &super::legacy_sync_snapshot_file(&snapshot.meta.revision_id),
                ),
                &store.encode_sync_snapshot(&snapshot, "secret").unwrap(),
            )
            .unwrap();
    }
    let original = remote.files.lock().unwrap().clone();
    super::gc::cleanup_sync_snapshots_with_remote(&store, &options, &remote, None).unwrap();
    assert_eq!(*remote.files.lock().unwrap(), original);
    assert!(matches!(
        super::gc::reserve_snapshot_capacity(&store, &options, &remote, None, "new"),
        Err(CloudSyncError::GistCapacity)
    ));
    assert_eq!(*remote.files.lock().unwrap(), original);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn selected_bridge_preserves_legacy_interchange_and_rejects_unreviewed_heads() {
    let source_dir = unique_temp_dir("selected-legacy-bridge");
    let remote_dir = unique_temp_dir("selected-legacy-unused");
    let opts = options(&source_dir, &remote_dir, "selected-device");
    let store = OptionsTestLocalStore(&opts);
    let remote = MemoryRemote::default();
    ConnectionStore::open(&source_dir)
        .unwrap()
        .replace_sessions(&SessionsConfig {
            connections: vec![local_connection("server", "Selected edit", "bash")],
            ..Default::default()
        })
        .unwrap();
    let snapshot = store.build_sync_snapshot(&opts).unwrap();
    let published = super::publish_merged_sync_snapshot(
        &store,
        &remote,
        &opts,
        &CloudSyncState::default(),
        &snapshot,
        &[],
        &Default::default(),
    )
    .unwrap();
    let branches = super::read_legacy_sync_branches(&store, &remote, &opts).unwrap();
    assert_eq!(branches.len(), 1);
    let inputs = branches
        .iter()
        .map(|raw| raw.source_payload_hash().to_owned())
        .collect::<Vec<_>>();
    let repeated = super::publish_merged_sync_snapshot(
        &store,
        &remote,
        &opts,
        &published.state,
        &snapshot,
        &inputs,
        &Default::default(),
    )
    .unwrap();
    assert!(matches!(
        repeated.outcome,
        super::CloudSyncOutcome::UpToDate
    ));
    assert_eq!(repeated.pointer, published.pointer);
    assert!(matches!(
        super::publish_merged_sync_snapshot(
            &store,
            &remote,
            &opts,
            &published.state,
            &snapshot,
            &[],
            &Default::default()
        ),
        Err(CloudSyncError::StaleRemoteRevision)
    ));
    // A released client can pull the bridge, edit it, and publish a successor.
    let target_dir = unique_temp_dir("selected-legacy-reader");
    let legacy_opts = options(&target_dir, &remote_dir, "old-device");
    let pulled =
        pull_snapshot_with_remote(&legacy_opts, &remote, &CloudSyncState::default(), true).unwrap();
    let legacy = ConnectionStore::open(&target_dir).unwrap();
    let mut sessions = legacy.load_sessions().unwrap();
    assert_eq!(sessions.connections[0].name, "Selected edit");
    sessions.connections[0].name = "Legacy edit".into();
    legacy.replace_sessions(&sessions).unwrap();
    push_snapshot_with_remote(&legacy_opts, &remote, &pulled.state, false).unwrap();
    assert!(matches!(
        super::publish_merged_sync_snapshot(
            &store,
            &remote,
            &opts,
            &published.state,
            &snapshot,
            &inputs,
            &Default::default()
        ),
        Err(CloudSyncError::StaleRemoteRevision)
    ));
    let branches = super::read_legacy_sync_branches(&store, &remote, &opts).unwrap();
    assert_eq!(branches.len(), 1);
    assert_ne!(branches[0].source_payload_hash(), inputs[0]);
    std::fs::remove_dir_all(source_dir).ok();
    std::fs::remove_dir_all(target_dir).ok();
    std::fs::remove_dir_all(remote_dir).ok();
}

#[test]
fn legacy_forced_push_preserves_browser_schema_after_the_last_browser_is_deleted() {
    let config = unique_temp_dir("browser-schema-floor");
    let unused_remote = unique_temp_dir("browser-schema-remote");
    let options = options(&config, &unused_remote, "browser-device");
    let store = ConnectionStore::open(&config).unwrap();
    let remote = MemoryRemote::default();
    let mut browser = local_connection("browser", "Console", "bash");
    browser.config = ConnectionType::Browser {
        url: "https://console.example/".into(),
        username: String::new(),
        open_mode: "embedded".into(),
        auto_type: Default::default(),
        allow_invalid_certificates: false,
    };
    store
        .replace_sessions(&SessionsConfig {
            connections: vec![browser],
            ..SessionsConfig::default()
        })
        .unwrap();
    let first =
        push_snapshot_with_remote(&options, &remote, &CloudSyncState::default(), false).unwrap();
    let snapshot = super::protocol::read_snapshot_for_pointer(
        &TestLocalStore,
        &remote,
        &options,
        first.pointer.as_ref().unwrap(),
    )
    .unwrap();
    assert_eq!(snapshot.meta.schema_version, 6);
    store.replace_sessions(&SessionsConfig::default()).unwrap();
    let deleted = push_snapshot_with_remote(&options, &remote, &first.state, true).unwrap();
    let snapshot = super::protocol::read_snapshot_for_pointer(
        &TestLocalStore,
        &remote,
        &options,
        deleted.pointer.as_ref().unwrap(),
    )
    .unwrap();
    assert_eq!(snapshot.meta.schema_version, 6);
    assert!(!snapshot.has_user_content());
}
