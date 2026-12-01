use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use nyaterm_core::cloud_sync::{CloudSyncRemote, RemoteFileCapacity};
use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::sync_selection::PreparedSelectedApply;
use nyaterm_store::{StoreBlockingClient, StoreDomain};
use serde_json::json;

use super::super::{publication, remote};
use super::setup;
use crate::test_support::TestConfigDir;

#[derive(Default)]
struct Snippet {
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    fail_extension: Cell<bool>,
    attempts: RefCell<Vec<(String, Vec<u8>)>>,
}
impl CloudSyncRemote for Snippet {
    fn provider(&self) -> &'static str {
        "gitee_snippet"
    }
    fn file_capacity(&self) -> Result<Option<RemoteFileCapacity>, CloudSyncError> {
        Ok(Some(RemoteFileCapacity {
            used: self.files.borrow().len(),
            limit: 10,
        }))
    }
    fn create_dir(&self, _: &str) -> Result<(), CloudSyncError> {
        Ok(())
    }
    fn read_if_exists(&self, path: &str) -> Result<Option<Vec<u8>>, CloudSyncError> {
        Ok(self.files.borrow().get(path).cloned())
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<(), CloudSyncError> {
        if path.contains("/extensions/") {
            self.attempts.borrow_mut().push((path.into(), bytes.into()));
            if self.fail_extension.replace(false) {
                return Err(CloudSyncError::Remote("injected interruption".into()));
            }
        }
        let mut files = self.files.borrow_mut();
        if !files.contains_key(path) && files.len() >= 10 {
            return Err(CloudSyncError::GistCapacity);
        }
        files.insert(path.into(), bytes.into());
        Ok(())
    }
    fn delete(&self, path: &str) -> Result<(), CloudSyncError> {
        self.files.borrow_mut().remove(path);
        Ok(())
    }
    fn list_files(&self, path: &str) -> Result<Vec<String>, CloudSyncError> {
        Ok(self
            .files
            .borrow()
            .keys()
            .filter(|key| key.starts_with(path))
            .cloned()
            .collect())
    }
}
fn capture(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    remote: &Snippet,
) -> Vec<String> {
    let selection = settings.selection.clone();
    let mut view = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_view("snippet", "password", &selection, KeybindingPlatform::Linux)
        })
        .unwrap();
    let sources = remote::read(store, settings, options, remote, &mut view.record).unwrap();
    let plan = view
        .record
        .state
        .prepare(
            settings.selection.clone(),
            view.projection,
            &sources.basic,
            &sources.extensions,
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let prepared = PreparedSelectedApply {
        destination: "snippet".into(),
        expected_record: view.record_hash,
        generation: view.generation,
        settings_hash: view.settings_hash,
        local: view.record,
        plan,
    };
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.apply_selected_plan(prepared, "password")
        })
        .unwrap();
    sources.legacy_inputs
}
#[test]
fn snippet_retries_exact_extension_bytes_and_collects_only_verified_ancestors() {
    let dir = TestConfigDir::new("nyaterm-selected-snippet");
    let unused = TestConfigDir::new("nyaterm-selected-snippet-unused");
    let (store, mut settings, options) = setup(&dir, &unused);
    settings.provider = "gitee_snippet".into();
    let saved = settings.clone();
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.save_cloud_sync_settings(saved)?;
            store.save_password(serde_json::from_value(
                json!({"id":"account", "name":"Account", "password":"fixture-secret"}),
            )?)?;
            Ok(())
        })
        .unwrap();
    let remote = Snippet::default();
    remote
        .files
        .borrow_mut()
        .insert("unrelated.txt".into(), b"keep".into());
    remote.fail_extension.set(true);
    let inputs = capture(&store, &settings, &options, &remote);
    assert!(
        publication::publish(
            &store,
            &settings,
            &options,
            &remote,
            "snippet",
            &inputs,
            &Default::default()
        )
        .is_err()
    );
    let pending = store
        .request_fn(StoreDomain::CloudSync, |store| {
            Ok(store
                .load_selected_replica("snippet", "password")?
                .unwrap()
                .0
                .pending)
        })
        .unwrap();
    assert_eq!(pending.len(), 1);
    let expected = pending.values().next().unwrap().pending.bytes.clone();
    let inputs = capture(&store, &settings, &options, &remote);
    publication::publish(
        &store,
        &settings,
        &options,
        &remote,
        "snippet",
        &inputs,
        &Default::default(),
    )
    .unwrap();
    assert!(
        remote
            .attempts
            .borrow()
            .iter()
            .all(|(_, bytes)| *bytes == expected)
    );
    for index in 0..3 {
        store.request_fn(StoreDomain::CloudSync, move |store| {
            store.save_password(serde_json::from_value(json!({"id":"account", "name":format!("Account {index}"), "password":"fixture-secret"}))?)?;
            Ok(())
        }).unwrap();
        let inputs = capture(&store, &settings, &options, &remote);
        publication::publish(
            &store,
            &settings,
            &options,
            &remote,
            "snippet",
            &inputs,
            &Default::default(),
        )
        .unwrap();
    }
    assert_eq!(remote.files.borrow().get("unrelated.txt").unwrap(), b"keep");
    assert_eq!(
        remote
            .files
            .borrow()
            .keys()
            .filter(|key| key.contains("/extensions/"))
            .count(),
        1
    );
    assert!(remote.files.borrow().len() <= 10);
}

#[test]
fn disabling_a_category_does_not_discover_its_unregistered_pending_blob() {
    use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
    use nyaterm_store::sync_selection::{SelectedPublication, SelectedReplica};
    use nyaterm_sync::protocol::PendingPublication;
    use uuid::Uuid;
    let dir = TestConfigDir::new("nyaterm-selected-frozen-pending");
    let unused = TestConfigDir::new("nyaterm-selected-frozen-unused");
    let (store, mut settings, options) = setup(&dir, &unused);
    settings.selection = CloudSyncSelection::only(CloudSyncCategory::AiConfiguration);
    let pending = PendingPublication::new(
        Uuid::new_v4(),
        1,
        vec![1, 2, 3],
        nyaterm_sync::engine::digest(b"document"),
    )
    .unwrap();
    let path = nyaterm_sync::extensions::path(&pending.id);
    let remote = Snippet::default();
    remote.files.borrow_mut().insert(
        format!("{}/{}", options.remote_root, path),
        pending.bytes.clone(),
    );
    let mut record = SelectedReplica::default();
    record.pending.insert(
        path,
        SelectedPublication {
            extensions: true,
            selection: CloudSyncSelection::only(CloudSyncCategory::Credentials),
            pending,
            state: Default::default(),
        },
    );
    // The bytes intentionally cannot be decrypted. Their writer has no
    // registry entry, and a disabled ticket must not make them discoverable.
    let sources = remote::read(&store, &settings, &options, &remote, &mut record).unwrap();
    assert!(sources.extensions.is_empty());
    assert!(sources.signature.is_empty());
    assert_eq!(record.pending.len(), 1);
}
