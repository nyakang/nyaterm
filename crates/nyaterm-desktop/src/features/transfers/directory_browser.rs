//! Desktop-owned browsing cache and coalesced delivery, shared by every browser.
mod cache;
mod runtime;
#[cfg(test)]
mod tests;
mod ui;

use super::file_operations::FileOperationEndpoint;
use crate::blocking_jobs::{BlockingJobScheduler, JobHandle, JobOutcome};
use nyaterm_files::file_browser::listing::{
    FileBrowserSortColumn, FileBrowserSortDirection, compare_entries,
};
use nyaterm_files::file_browser::{FileBrowserService, browse::BrowseEvent};
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry, SftpTransferControl};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(in crate::features) struct DirectoryKey {
    pub endpoint: FileOperationEndpoint,
    pub access: Option<u64>,
    pub service: usize,
    pub path: String,
}

impl DirectoryKey {
    pub(in crate::features) fn new(
        endpoint: FileOperationEndpoint,
        access: Option<u64>,
        service: &FileBrowserService,
        path: &RemoteFilePath,
    ) -> Self {
        let service = match service {
            FileBrowserService::Remote(s) => Arc::as_ptr(s) as usize,
            FileBrowserService::Adb(s) => Arc::as_ptr(s) as usize,
            FileBrowserService::Mtp(s) => Arc::as_ptr(s) as usize,
            FileBrowserService::Ftp(s) => Arc::as_ptr(s) as usize,
            FileBrowserService::Local(_) => 0,
        };
        Self {
            endpoint,
            access,
            service,
            path: directory_identity(path),
        }
    }
}

// UTF-8 tokens and their display-only paths name the same directory. Preserve
// byte identities when decoding is lossy, just as the tree navigation policy does.
fn directory_identity(path: &RemoteFilePath) -> String {
    match path.raw_path() {
        Ok(Some(raw)) if std::str::from_utf8(&raw).ok() == Some(path.display_path.as_str()) => {
            path.display_path.clone()
        }
        _ => path.identity_key(),
    }
}

#[derive(Clone, Default)]
pub(in crate::features) struct DirectorySnapshot {
    pub entries: Arc<Vec<SftpFileEntry>>,
    pub pending_links: Arc<HashSet<String>>,
    pub complete: bool,
    pub cached: bool,
    pub finished: bool,
    pub error: Option<String>,
}

struct Flight {
    job: Mutex<Option<JobHandle>>,
    control: SftpTransferControl,
    sender: watch::Sender<DirectorySnapshot>,
    subscribers: AtomicUsize,
}

impl Flight {
    fn cancel(&self) {
        self.control.cancel();
        if let Some(job) = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            job.cancel();
        }
    }
}

pub(in crate::features) struct DirectorySubscription {
    flight: Arc<Flight>,
    receiver: watch::Receiver<DirectorySnapshot>,
    stop: tokio_util::sync::CancellationToken,
}

impl DirectorySubscription {
    pub(in crate::features) fn cancellation(&self) -> tokio_util::sync::CancellationToken {
        self.stop.clone()
    }
    pub(in crate::features) fn snapshot(&mut self) -> DirectorySnapshot {
        self.receiver.borrow_and_update().clone()
    }
    pub(in crate::features) async fn changed(&mut self) -> bool {
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => false,
            result = self.receiver.changed() => result.is_ok(),
        }
    }
}

impl Drop for DirectorySubscription {
    fn drop(&mut self) {
        if self.flight.subscribers.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.flight.cancel();
        }
    }
}

#[derive(Default)]
struct State {
    cache: cache::DirectoryCache,
    flights: HashMap<DirectoryKey, Weak<Flight>>,
}

#[derive(Clone, Default)]
pub(in crate::features) struct DirectoryBrowser {
    state: Arc<Mutex<State>>,
    admission: Arc<runtime::Admission>,
}

impl DirectoryBrowser {
    pub(in crate::features) fn invalidate_path(
        &self,
        endpoint: &FileOperationEndpoint,
        path: &RemoteFilePath,
    ) {
        let identity = directory_identity(path);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.cache.invalidate_path(endpoint, &identity);
        state.flights.retain(|key, flight| {
            if &key.endpoint != endpoint || key.path != identity {
                return true;
            }
            if let Some(flight) = flight.upgrade() {
                flight.cancel();
            }
            false
        });
    }

    pub(in crate::features) fn link_is_pending(
        &self,
        endpoint: &FileOperationEndpoint,
        identity: &str,
    ) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .flights
            .iter()
            .filter(|(key, _)| &key.endpoint == endpoint)
            .filter_map(|(_, flight)| flight.upgrade())
            .any(|flight| {
                !flight.control.is_cancelled()
                    && flight.sender.borrow().pending_links.contains(identity)
            })
    }
    pub(in crate::features) fn invalidate_endpoint(&self, endpoint: &FileOperationEndpoint) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.cache.invalidate(endpoint);
        state.flights.retain(|key, flight| {
            if &key.endpoint != endpoint {
                return true;
            }
            if let Some(flight) = flight.upgrade() {
                flight.cancel();
            }
            false
        });
    }

    pub(in crate::features) fn request(
        &self,
        key: DirectoryKey,
        path: RemoteFilePath,
        service: FileBrowserService,
        scheduler: &BlockingJobScheduler,
    ) -> DirectorySubscription {
        self.request_with_priority(key, path, service, scheduler, 0)
    }

    pub(in crate::features) fn request_tree(
        &self,
        key: DirectoryKey,
        path: RemoteFilePath,
        service: FileBrowserService,
        scheduler: &BlockingJobScheduler,
    ) -> DirectorySubscription {
        self.request_with_priority(key, path, service, scheduler, 1)
    }

    fn request_with_priority(
        &self,
        key: DirectoryKey,
        path: RemoteFilePath,
        service: FileBrowserService,
        scheduler: &BlockingJobScheduler,
        priority: u8,
    ) -> DirectorySubscription {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A replacement service or authorization never inherits the previous context.
        state.cache.retain_context(&key);
        state.flights.retain(|other, weak| {
            let Some(flight) = weak.upgrade() else {
                return false;
            };
            if other.endpoint == key.endpoint
                && (other.access != key.access || other.service != key.service)
            {
                flight.cancel();
                return false;
            }
            true
        });
        if let Some(flight) = state.flights.get(&key).and_then(Weak::upgrade)
            && !flight.control.is_cancelled()
            && !flight.sender.borrow().finished
        {
            flight.subscribers.fetch_add(1, Ordering::Relaxed);
            let receiver = flight.sender.subscribe();
            return DirectorySubscription {
                flight,
                receiver,
                stop: Default::default(),
            };
        }
        let initial = state
            .cache
            .get(&key)
            .map(|mut snapshot| {
                snapshot.cached = true;
                snapshot.finished = false;
                snapshot
            })
            .unwrap_or_default();
        let (sender, receiver) = watch::channel(initial);
        let flight = Arc::new(Flight {
            job: Mutex::new(None),
            control: SftpTransferControl::new(),
            sender,
            subscribers: AtomicUsize::new(1),
        });
        state.flights.insert(key.clone(), Arc::downgrade(&flight));
        drop(state);
        let worker = flight.clone();
        let browser = self.clone();
        let outcome = flight.clone();
        let submitted = scheduler.submit_with_outcome(
            "browse-directory",
            move |_| {
                let _result = browser
                    .admission
                    .acquire(
                        &key.endpoint,
                        service.browse_parallelism(),
                        priority,
                        &worker.control,
                    )
                    .and_then(|permit| {
                        let permit = Arc::new(Mutex::new(Some(permit)));
                        let sink_permit = permit.clone();
                        let builder = Arc::new(Mutex::new(Builder::default()));
                        let sink_builder = builder.clone();
                        let sink_flight = worker.clone();
                        let sink_browser = browser.clone();
                        let sink_key = key.clone();
                        let result = service.browse_directory(
                            &path,
                            worker.control.clone(),
                            Arc::new(move |event| {
                                if matches!(event, BrowseEvent::Complete) {
                                    sink_permit.lock().unwrap_or_else(|e| e.into_inner()).take();
                                }
                                if sink_flight.control.is_cancelled() {
                                    return;
                                }
                                let mut builder =
                                    sink_builder.lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(snapshot) = builder.apply(event, Instant::now()) {
                                    sink_browser.publish(&sink_key, &sink_flight, snapshot);
                                }
                            }),
                        );
                        let mut builder = builder.lock().unwrap_or_else(|e| e.into_inner());
                        let mut snapshot = builder.snapshot();
                        snapshot.finished = true;
                        if let Err(error) = &result {
                            snapshot.error =
                                Some(crate::features::android::labels::file_error_message(error));
                            // Retain the previously displayed cache on a failed revalidation.
                            if worker.sender.borrow().cached {
                                let old = worker.sender.borrow().clone();
                                snapshot.entries = old.entries;
                                snapshot.cached = true;
                            }
                        }
                        browser.publish(&key, &worker, snapshot);
                        result
                    });
                if !worker.sender.borrow().finished {
                    finish_error(&worker, "Directory loading cancelled");
                }
            },
            move |result| {
                if !matches!(result, JobOutcome::Completed) && !outcome.sender.borrow().finished {
                    finish_error(&outcome, "Directory loading stopped");
                }
            },
        );
        match submitted {
            Ok(job) => {
                if flight.control.is_cancelled() {
                    job.cancel();
                }
                *flight.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
            }
            Err(_) => finish_error(&flight, "Directory loader is busy"),
        }
        DirectorySubscription {
            flight,
            receiver,
            stop: Default::default(),
        }
    }

    fn publish(&self, key: &DirectoryKey, flight: &Arc<Flight>, mut snapshot: DirectorySnapshot) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let current = state
            .flights
            .get(key)
            .and_then(Weak::upgrade)
            .is_some_and(|current| Arc::ptr_eq(&current, flight));
        if !current || flight.control.is_cancelled() {
            return;
        }
        if snapshot.complete && snapshot.error.is_none() {
            state.cache.insert(key.clone(), snapshot.clone());
        }
        if flight.sender.borrow().cached && !snapshot.complete && snapshot.error.is_none() {
            // Revalidate separately; never merge deleted cached entries into fresh data.
            return;
        }
        snapshot.cached &= snapshot.error.is_some();
        flight.sender.send_replace(snapshot);
    }
}

fn finish_error(flight: &Flight, message: &str) {
    let mut snapshot = flight.sender.borrow().clone();
    snapshot.finished = true;
    // Cancellation is this browser's own lifecycle signal — the pane moved on,
    // the session changed, or the last subscriber left. Reporting it as an error
    // only paints "cancelled" over whatever the pane already shows.
    if !flight.control.is_cancelled() {
        snapshot.error = Some(message.to_string());
    }
    flight.sender.send_replace(snapshot);
}

#[derive(Default)]
struct Builder {
    entries: Vec<SftpFileEntry>,
    positions: HashMap<String, usize>,
    pending: HashSet<String>,
    complete: bool,
    last: Option<Instant>,
}

impl Builder {
    fn apply(&mut self, event: BrowseEvent, now: Instant) -> Option<DirectorySnapshot> {
        let force = matches!(
            event,
            BrowseEvent::Complete | BrowseEvent::Identities { .. }
        );
        match event {
            BrowseEvent::Entries(entries) => {
                for entry in entries {
                    let key = entry.identity_key();
                    if entry.is_symlink() {
                        self.pending.insert(key.clone());
                    }
                    if let Some(&index) = self.positions.get(&key) {
                        self.entries[index] = entry;
                    } else {
                        self.positions.insert(key, self.entries.len());
                        self.entries.push(entry);
                    }
                }
            }
            BrowseEvent::Links(links) => {
                for (key, directory) in links {
                    if let Some(&index) = self.positions.get(&key) {
                        self.entries[index].symlink_target_is_directory = directory;
                    }
                    self.pending.remove(&key);
                }
            }
            BrowseEvent::Complete => self.complete = true,
            BrowseEvent::Identities { owners, groups } => {
                for entry in &mut self.entries {
                    if let Some(name) = entry.owner.parse().ok().and_then(|id| owners.get(&id)) {
                        entry.owner.clone_from(name);
                    }
                    if let Some(name) = entry.group.parse().ok().and_then(|id| groups.get(&id)) {
                        entry.group.clone_from(name);
                    }
                }
            }
        }
        if force
            || self
                .last
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(100))
        {
            self.last = Some(now);
            Some(self.snapshot())
        } else {
            None
        }
    }

    fn snapshot(&mut self) -> DirectorySnapshot {
        let mut entries = self.entries.clone();
        entries.sort_by(|left, right| {
            compare_entries(
                left,
                right,
                FileBrowserSortColumn::Name,
                FileBrowserSortDirection::Ascending,
            )
        });
        DirectorySnapshot {
            entries: Arc::new(entries),
            pending_links: Arc::new(self.pending.clone()),
            complete: self.complete,
            ..Default::default()
        }
    }
}
