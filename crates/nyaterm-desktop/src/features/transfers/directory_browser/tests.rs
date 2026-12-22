use super::cache::DirectoryCache;
use super::{Builder, DirectoryBrowser, DirectoryKey, DirectorySnapshot, Flight, finish_error};
use crate::blocking_jobs::BlockingJobScheduler;
use crate::features::transfers::file_operations::FileOperationEndpoint;
use nyaterm_files::file_browser::{FileBrowserService, browse::BrowseEvent};
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry, SftpFileType, SftpTransferControl};
use std::collections::HashMap;
use std::sync::{Arc, atomic::AtomicUsize};
use std::time::{Duration, Instant};
use tokio::sync::watch;

fn entry(name: &str) -> SftpFileEntry {
    SftpFileEntry {
        mtp_object: None,
        name: name.into(),
        path: format!("/{name}"),
        file_type: SftpFileType::File,
        size: Some(1),
        permissions: None,
        owner: "1000".into(),
        group: "100".into(),
        modified_at: None,
        raw_path_token: None,
        symlink_target_is_directory: false,
    }
}
fn key(path: &str) -> DirectoryKey {
    DirectoryKey {
        endpoint: FileOperationEndpoint::Session("test".into()),
        access: Some(1),
        service: 1,
        path: path.into(),
    }
}
fn snapshot(name: &str) -> DirectorySnapshot {
    DirectorySnapshot {
        complete: true,
        entries: Arc::new(vec![entry(name)]),
        ..Default::default()
    }
}

#[test]
fn first_batch_is_immediate_later_batches_coalesce_and_complete_flushes() {
    let mut builder = Builder::default();
    let now = Instant::now();
    let first = builder
        .apply(BrowseEvent::Entries(vec![entry("file10")]), now)
        .unwrap();
    assert_eq!(first.entries.len(), 1);
    assert!(!first.complete);
    assert!(
        builder
            .apply(
                BrowseEvent::Entries(vec![entry("file2")]),
                now + Duration::from_millis(1)
            )
            .is_none()
    );
    let done = builder
        .apply(BrowseEvent::Complete, now + Duration::from_millis(2))
        .unwrap();
    assert!(done.complete);
    assert_eq!(
        done.entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["file2", "file10"]
    );
    let named = builder
        .apply(
            BrowseEvent::Identities {
                owners: HashMap::from([(1000, "owner".into())]),
                groups: HashMap::new(),
            },
            now,
        )
        .unwrap();
    assert!(named.entries.iter().all(|entry| entry.owner == "owner"));
    assert_eq!(
        first.entries[0].owner, "1000",
        "published snapshots are immutable"
    );
}

#[test]
fn unresolved_links_cannot_enter_complete_cache() {
    let mut builder = Builder::default();
    let mut link = entry("link");
    link.file_type = SftpFileType::Symlink;
    let id = link.identity_key();
    builder.apply(BrowseEvent::Entries(vec![link]), Instant::now());
    let incomplete = builder
        .apply(BrowseEvent::Complete, Instant::now())
        .unwrap();
    let mut cache = DirectoryCache::default();
    cache.insert(key("/"), incomplete);
    assert!(cache.get(&key("/")).is_none());
    builder.apply(BrowseEvent::Links(vec![(id, true)]), Instant::now());
    let resolved = builder.snapshot();
    assert!(resolved.entries[0].is_directory());
    cache.insert(key("/"), resolved);
    assert!(cache.get(&key("/")).is_some());
}

#[test]
fn cache_is_lru_bounded_and_isolates_authorization_contexts() {
    let mut cache = DirectoryCache::default();
    for index in 0..32 {
        cache.insert(key(&index.to_string()), snapshot("file"));
    }
    assert!(cache.get(&key("0")).is_some());
    cache.insert(key("32"), snapshot("file"));
    assert!(cache.get(&key("1")).is_none());
    assert!(cache.get(&key("0")).is_some());
    let mut replacement = key("0");
    replacement.access = Some(2);
    cache.retain_context(&replacement);
    assert!(cache.get(&key("0")).is_none());
}

#[test]
fn invalidation_prevents_a_late_worker_from_refilling_cache() {
    let browser = DirectoryBrowser::default();
    let (sender, _) = watch::channel(DirectorySnapshot::default());
    let flight = Arc::new(Flight {
        job: std::sync::Mutex::new(None),
        control: SftpTransferControl::new(),
        sender,
        subscribers: AtomicUsize::new(1),
    });
    browser
        .state
        .lock()
        .unwrap()
        .flights
        .insert(key("/"), Arc::downgrade(&flight));
    browser.invalidate_endpoint(&key("/").endpoint);
    browser.publish(&key("/"), &flight, snapshot("late"));
    assert!(flight.control.is_cancelled());
    assert!(browser.state.lock().unwrap().cache.get(&key("/")).is_none());
}

#[test]
fn a_cancelled_flight_finishes_without_reporting_an_error() {
    let (sender, receiver) = watch::channel(snapshot("kept"));
    let flight = Flight {
        job: std::sync::Mutex::new(None),
        control: SftpTransferControl::new(),
        sender,
        subscribers: AtomicUsize::new(1),
    };
    // A queued load that is cancelled still resolves the flight; the pane must
    // keep its rows instead of showing "Directory loading cancelled".
    flight.control.cancel();
    finish_error(&flight, "Directory loading cancelled");
    let value = receiver.borrow().clone();
    assert!(value.finished);
    assert!(value.error.is_none());
    assert_eq!(value.entries[0].name, "kept");
}

#[test]
fn an_uncancelled_flight_still_reports_the_failure() {
    let (sender, receiver) = watch::channel(DirectorySnapshot::default());
    let flight = Flight {
        job: std::sync::Mutex::new(None),
        control: SftpTransferControl::new(),
        sender,
        subscribers: AtomicUsize::new(1),
    };
    finish_error(&flight, "Directory loader is busy");
    let value = receiver.borrow().clone();
    assert!(value.finished);
    assert_eq!(value.error.as_deref(), Some("Directory loader is busy"));
}

#[test]
fn duplicate_subscribers_share_request_and_only_last_drop_cancels() {
    let browser = DirectoryBrowser::default();
    let scheduler = BlockingJobScheduler::new();
    let (sender, _) = watch::channel(DirectorySnapshot::default());
    let flight = Arc::new(Flight {
        job: std::sync::Mutex::new(None),
        control: SftpTransferControl::new(),
        sender,
        subscribers: AtomicUsize::new(0),
    });
    browser
        .state
        .lock()
        .unwrap()
        .flights
        .insert(key("/"), Arc::downgrade(&flight));
    let first = browser.request(
        key("/"),
        RemoteFilePath::new("/"),
        FileBrowserService::local(),
        &scheduler,
    );
    let second = browser.request(
        key("/"),
        RemoteFilePath::new("/"),
        FileBrowserService::local(),
        &scheduler,
    );
    assert!(Arc::ptr_eq(&first.flight, &second.flight));
    drop(first);
    assert!(!flight.control.is_cancelled());
    drop(second);
    assert!(flight.control.is_cancelled());
}

#[test]
fn cached_revalidation_never_merges_removed_entries_into_fresh_listing() {
    let browser = DirectoryBrowser::default();
    let mut old = snapshot("deleted");
    old.cached = true;
    let (sender, _) = watch::channel(old);
    let flight = Arc::new(Flight {
        job: std::sync::Mutex::new(None),
        control: SftpTransferControl::new(),
        sender,
        subscribers: AtomicUsize::new(1),
    });
    browser
        .state
        .lock()
        .unwrap()
        .flights
        .insert(key("/"), Arc::downgrade(&flight));
    let mut fresh = snapshot("new");
    fresh.complete = false;
    browser.publish(&key("/"), &flight, fresh.clone());
    assert_eq!(flight.sender.borrow().entries[0].name, "deleted");
    fresh.complete = true;
    browser.publish(&key("/"), &flight, fresh);
    assert_eq!(flight.sender.borrow().entries[0].name, "new");
    assert!(!flight.sender.borrow().cached);
}

#[test]
fn background_projection_rejects_superseded_search_and_keeps_natural_order() {
    use crate::features::transfers::{BrowserFilterCache, BrowserFilterKey};
    use nyaterm_files::file_browser::listing::{FileBrowserSortColumn, FileBrowserSortDirection};
    let entries = Arc::new(
        (0..3000)
            .rev()
            .map(|index| entry(&format!("file{index}")))
            .collect::<Vec<_>>(),
    );
    let mut filter = BrowserFilterCache::default();
    let old = BrowserFilterKey::new(
        &entries,
        "",
        true,
        FileBrowserSortColumn::Name,
        FileBrowserSortDirection::Ascending,
    );
    let new = BrowserFilterKey::new(
        &entries,
        "file2",
        true,
        FileBrowserSortColumn::Name,
        FileBrowserSortDirection::Ascending,
    );
    filter.request(old.clone(), &entries).unwrap();
    assert!(filter.request(new.clone(), &entries).is_none());
    assert!(filter.discard_pending(&old));
    filter.request(new.clone(), &entries).unwrap();
    let scroll = gpui::UniformListScrollHandle::new();
    assert!(!filter.finish(
        old.clone(),
        BrowserFilterCache::project(&old, &entries),
        &scroll,
        0
    ));
    assert!(filter.finish(
        new.clone(),
        BrowserFilterCache::project(&new, &entries),
        &scroll,
        0
    ));
    let visible = filter.entries(new, &entries);
    assert_eq!(visible[0].name, "file2");
    assert_eq!(visible[1].name, "file20");
    assert!(visible.iter().all(|entry| entry.name.contains("file2")));
}

#[test]
fn cache_keys_share_utf8_paths_but_keep_lossy_byte_names_distinct() {
    let service = FileBrowserService::local();
    let endpoint = key("/").endpoint;
    let plain = RemoteFilePath::new("/folder");
    let token = RemoteFilePath::from_raw("/folder", b"/folder");
    let first = DirectoryKey::new(endpoint.clone(), Some(1), &service, &plain);
    let second = DirectoryKey::new(endpoint.clone(), Some(1), &service, &token);
    assert!(first == second);
    let first = RemoteFilePath::from_raw("/�", b"/\xff");
    let second = RemoteFilePath::from_raw("/�", b"/\xfe");
    assert!(
        DirectoryKey::new(endpoint.clone(), Some(1), &service, &first)
            != DirectoryKey::new(endpoint, Some(1), &service, &second)
    );
}

#[tokio::test]
async fn revisiting_returns_cached_rows_before_queued_revalidation_replaces_them() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("old"), b"old").unwrap();
    let path = RemoteFilePath::new(directory.path().to_string_lossy());
    let service = FileBrowserService::local();
    let key = DirectoryKey::new(FileOperationEndpoint::Local, None, &service, &path);
    let browser = DirectoryBrowser::default();
    let scheduler = BlockingJobScheduler::with_limits(1, 8).unwrap();
    let mut first = browser.request(key.clone(), path.clone(), service.clone(), &scheduler);
    tokio::time::timeout(Duration::from_secs(5), async {
        while !first.snapshot().finished {
            assert!(first.changed().await);
        }
    })
    .await
    .unwrap();
    assert_eq!(first.snapshot().entries[0].name, "old");
    drop(first);
    std::fs::remove_file(directory.path().join("old")).unwrap();
    std::fs::write(directory.path().join("new"), b"new").unwrap();
    let (release, blocked) = std::sync::mpsc::channel();
    let (started, ready) = tokio::sync::oneshot::channel();
    let _blocker = scheduler
        .submit("hold-revalidation", move |_| {
            started.send(()).ok();
            blocked.recv().ok();
        })
        .unwrap();
    ready.await.unwrap();
    let mut revisit = browser.request(key, path, service, &scheduler);
    let cached = revisit.snapshot();
    assert!(cached.cached);
    assert_eq!(cached.entries[0].name, "old");
    release.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !revisit.snapshot().finished {
            assert!(revisit.changed().await);
        }
    })
    .await
    .unwrap();
    let fresh = revisit.snapshot();
    assert!(!fresh.cached);
    assert!(fresh.complete);
    assert!(fresh.error.is_none());
    assert_eq!(fresh.entries.len(), 1);
    assert_eq!(fresh.entries[0].name, "new");
}
