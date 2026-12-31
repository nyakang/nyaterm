//! Pending requests live on the runtime instance, never on a reusable plugin ID.
use crate::package::{io_error, reject_link};
use crate::tasks::Completion;
use nyaterm_core::plugins::extension::{Capability, Grant, PermissionResult, Scope, TaskEvent};
use nyaterm_core::plugins::{ErrorCode, PluginError, PluginResult};

pub(crate) fn scoped_grant(capability: Capability, scope: &str) -> PluginResult<Grant> {
    if scope.len() > 32768 || scope.chars().any(char::is_control) {
        return Err(io_error());
    }
    let scope = match capability {
        Capability::Network => {
            let url = reqwest::Url::parse(scope).map_err(|_| io_error())?;
            if !matches!(url.scheme(), "https" | "http")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(io_error());
            }
            Scope::Origin {
                origin: url.origin().ascii_serialization(),
            }
        }
        Capability::LocalFilesRead | Capability::LocalFilesWrite => {
            let path = std::path::Path::new(scope);
            if !path.is_absolute() {
                return Err(io_error());
            }
            Scope::Directory {
                path: scope.to_owned(),
            }
        }
        Capability::ProcessExecute => {
            let path = std::path::Path::new(scope);
            if !path.is_absolute() {
                return Err(io_error());
            }
            Scope::Executable {
                path: scope.to_owned(),
            }
        }
        Capability::RemoteFilesRead
        | Capability::RemoteFilesWrite
        | Capability::RemoteExecute
        | Capability::TerminalRead
        | Capability::TerminalWrite => {
            if scope.trim().is_empty() || scope.len() > 256 {
                return Err(io_error());
            }
            Scope::Connection {
                id: scope.to_owned(),
            }
        }
        Capability::SessionsRead if scope.is_empty() => Scope::Plugin,
        _ => return Err(io_error()),
    };

    Ok(Grant { capability, scope })
}

/// Only probe filesystem metadata after the user chooses to grant access.
pub(crate) fn validate_resources(grants: &[Grant]) -> PluginResult<()> {
    for grant in grants {
        let (path, directory) = match &grant.scope {
            Scope::Directory { path } => (path, true),
            Scope::Executable { path } => (path, false),
            _ => continue,
        };
        let path = std::path::Path::new(path);
        reject_link(path)?;
        let valid = if directory {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !valid {
            return Err(io_error());
        }
    }
    Ok(())
}

pub(crate) fn validate_batch(input: Vec<Grant>) -> PluginResult<Vec<Grant>> {
    if !(1..=16).contains(&input.len()) {
        return Err(invalid());
    }
    let mut result = Vec::new();
    for grant in input {
        let value = match &grant.scope {
            Scope::Plugin => "",
            Scope::Origin { origin } => origin,
            Scope::Connection { id } => id,
            Scope::Directory { path } | Scope::Executable { path } => path,
        };
        let canonical = scoped_grant(grant.capability, value)?;
        if canonical != grant {
            return Err(invalid());
        }
        if !result.contains(&grant) {
            result.push(grant);
        }
    }
    Ok(result)
}

fn invalid() -> PluginError {
    PluginError::new(
        ErrorCode::PermissionDenied,
        "Invalid extension permission request",
    )
}

#[derive(Default)]
pub(crate) struct Pending {
    denied: Vec<Grant>,
    last_denial: Option<(u64, u64)>,
    waiting: Vec<(Vec<Grant>, Completion)>,
}

fn result(requested: Vec<Grant>, allowed: &[Grant]) -> TaskEvent {
    let (granted, denied) = requested.into_iter().partition(|g| allowed.contains(g));
    TaskEvent::Completed {
        bytes: serde_json::to_vec(&PermissionResult { granted, denied }).unwrap(),
        exit_code: None,
    }
}

impl Pending {
    pub fn list(&self, allowed: &[Grant]) -> Vec<Grant> {
        let mut all = self.denied.clone();
        for (grants, _) in &self.waiting {
            for grant in grants {
                if !allowed.contains(grant) && !all.contains(grant) {
                    all.push(grant.clone());
                }
            }
        }
        all
    }
    pub fn origin(&self) -> Option<(u64, u64)> {
        self.waiting
            .iter()
            .rev()
            .find_map(|(_, task)| task.origin.map(|panel| (panel, task.id)))
            .or(self.last_denial)
    }
    pub fn deny(&mut self, grant: Grant, allowed: &[Grant], origin: Option<u64>) -> bool {
        // Legacy guests may only discover a grant when submission is denied.
        if let Some(panel) = origin {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 63);
            self.last_denial = Some((
                panel,
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            ));
        }
        if self.denied.contains(&grant) {
            return origin.is_some();
        }
        if self.list(allowed).len() >= 16 {
            return false;
        }
        self.denied.push(grant);
        true
    }
    pub fn submit(
        &mut self,
        grants: Vec<Grant>,
        task: Completion,
        allowed: &[Grant],
    ) -> PluginResult<TaskEvent> {
        if task.cancelled() {
            return Ok(TaskEvent::Cancelled);
        }
        if grants.iter().all(|g| allowed.contains(g)) {
            return Ok(result(grants, allowed));
        }
        self.waiting.push((grants, task));
        if self.list(allowed).len() > 16 {
            self.waiting.pop();
            return Err(invalid());
        }
        Ok(TaskEvent::Pending)
    }
    pub fn cancel(&mut self, id: u64) -> bool {
        if let Some(index) = self.waiting.iter().position(|(_, task)| task.id == id) {
            self.waiting.remove(index).1.finish(TaskEvent::Cancelled);
            return true;
        }
        false
    }
    pub fn resolve(&mut self, reviewed: &[Grant], allowed: &[Grant], cancelled: bool) {
        self.denied.retain(|grant| !allowed.contains(grant));
        if self.denied.is_empty() || !reviewed.is_empty() {
            self.last_denial = None;
        }
        let mut remaining = Vec::new();
        for (grants, task) in self.waiting.drain(..) {
            if grants
                .iter()
                .all(|g| allowed.contains(g) || reviewed.contains(g))
            {
                if cancelled {
                    task.finish(TaskEvent::Cancelled);
                } else {
                    for g in &grants {
                        if !allowed.contains(g) && !self.denied.contains(g) {
                            self.denied.push(g.clone());
                        }
                    }
                    task.finish(result(grants, allowed));
                }
            } else {
                remaining.push((grants, task));
            }
        }
        self.waiting = remaining;
    }
}

#[cfg(test)]
mod tests {
    use super::validate_batch;
    use crate::{authority::Authority, host_io::LocalHost, tasks::TaskBroker};
    use nyaterm_core::plugins::extension::{
        Authorization, Capability, Grant, HostRequest, PermissionResult, Scope, TaskEvent,
    };
    use nyaterm_core::test_support::TestTempDir;
    use std::{sync::Arc, time::Duration};

    fn grant(c: Capability) -> Grant {
        Grant {
            capability: c,
            scope: Scope::Connection { id: "saved".into() },
        }
    }

    #[test]
    fn rejects_wrong_scope_and_deduplicates() {
        let read = grant(Capability::TerminalRead);
        assert_eq!(
            validate_batch(vec![read.clone(), read.clone()]).unwrap(),
            std::slice::from_ref(&read)
        );
        assert!(validate_batch(vec![read.clone(), grant(Capability::Network)]).is_err());
        assert!(validate_batch(vec![read; 17]).is_err());
        assert!(
            validate_batch(vec![Grant {
                capability: Capability::Network,
                scope: Scope::Origin {
                    origin: "https://example.org/path".into()
                }
            }])
            .is_err()
        );
    }

    #[test]
    fn deferred_requests_release_workers_and_keep_unselected_scopes() {
        let root = TestTempDir::new("nyaterm-permissions-async");
        let read = grant(Capability::TerminalRead);
        let write = grant(Capability::TerminalWrite);
        let mut auth = Authorization {
            plugin_id: "demo".into(),
            source: "test".into(),
            grants: vec![],
        };
        let authority = Authority::new(
            vec![read.capability, write.capability, Capability::Storage],
            auth.clone(),
        );
        let mut broker = TaskBroker::new(
            authority.clone(),
            Arc::new(LocalHost::new(root.path().into()).unwrap()),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        broker.set_wake(Arc::new(move |id| {
            let _ = tx.send(id);
        }));
        let request = HostRequest::RequestPermissions {
            grants: vec![read.clone(), write.clone()],
        };
        let one = broker.submit_from(request.clone(), Some(42)).unwrap();
        let two = broker.submit(request.clone()).unwrap();
        let other = broker
            .submit(HostRequest::StorageWrite {
                key: "value".into(),
                bytes: vec![],
            })
            .unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), other);
        assert!(matches!(
            broker.poll(other),
            Ok(TaskEvent::Completed { .. })
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while authority.pending().1.is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(authority.pending().1, Some((42, one)));
        assert_eq!(authority.pending().0.len(), 2);
        broker.cancel(two).unwrap();
        assert_eq!(next(), two);
        assert!(matches!(broker.poll(two), Ok(TaskEvent::Cancelled)));
        auth.grants.push(read.clone());
        authority.update_authorization(&auth);
        authority.resolve(&[read.clone(), write.clone()], false);
        assert_eq!(next(), one);
        let TaskEvent::Completed { bytes, .. } = broker.poll(one).unwrap() else {
            panic!("missing approval result")
        };
        let result: PermissionResult = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(result.granted, [read]);
        assert_eq!(result.denied, std::slice::from_ref(&write));
        assert_eq!(authority.pending().0, std::slice::from_ref(&write));
        auth.grants.push(write);
        authority.update_authorization(&auth);
        assert!(authority.pending().0.is_empty());
        let already = broker.submit(request).unwrap();
        assert_eq!(next(), already);
        assert!(matches!(
            broker.poll(already),
            Ok(TaskEvent::Completed { .. })
        ));
    }
}
