//! Admission barrier shared by every window using the same configuration store.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use nyaterm_core::{AppSettingsSummary, WorkspaceId, WorkspaceRestoreManifest, WorkspaceUiState};

#[derive(Clone, Default)]
pub(crate) struct ConfigurationReplacementGate(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    running: Weak<Permit>,
    refresh_required: bool,
    backup_layout: Option<BackupLayoutRestore>,
}

struct BackupLayoutRestore {
    origin: WorkspaceId,
    snapshot: Option<BackupLayoutSnapshot>,
    applied: HashSet<WorkspaceId>,
}

struct BackupLayoutSnapshot {
    settings: AppSettingsSummary,
    workspaces: HashMap<WorkspaceId, WorkspaceUiState>,
    most_recent: Option<WorkspaceId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigurationReplacementBlockReason {
    CurrentWindowSession,
    OtherWindowSession,
    Running,
    RefreshRequired,
}

#[derive(Clone)]
pub(crate) struct ConfigurationReplacementLease(Arc<Permit>);

struct Permit {
    gate: ConfigurationReplacementGate,
}

impl ConfigurationReplacementGate {
    pub(crate) fn backup_layout_pending(&self) -> bool {
        let state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.backup_layout.is_some()
            && (state.running.strong_count() > 0 || state.refresh_required)
    }

    pub(crate) fn block_reason(&self) -> Option<ConfigurationReplacementBlockReason> {
        let state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.running.strong_count() > 0 {
            Some(ConfigurationReplacementBlockReason::Running)
        } else if state.refresh_required {
            Some(ConfigurationReplacementBlockReason::RefreshRequired)
        } else {
            None
        }
    }

    pub(crate) fn try_acquire(&self) -> Option<ConfigurationReplacementLease> {
        self.acquire(false)
    }

    /// A failed post-commit refresh can be retried without admitting another writer.
    pub(crate) fn try_recover(&self) -> Option<ConfigurationReplacementLease> {
        self.acquire(true)
    }

    fn acquire(&self, recovery: bool) -> Option<ConfigurationReplacementLease> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.running.strong_count() > 0 || state.refresh_required != recovery {
            return None;
        }
        if !recovery {
            state.backup_layout = None;
        }
        let permit = Arc::new(Permit { gate: self.clone() });
        state.running = Arc::downgrade(&permit);
        Some(ConfigurationReplacementLease(permit))
    }
}

impl ConfigurationReplacementLease {
    pub(crate) fn begin_backup_layout_restore(&self, origin: WorkspaceId) {
        self.0
            .gate
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .backup_layout = Some(BackupLayoutRestore {
            origin,
            snapshot: None,
            applied: HashSet::new(),
        });
    }

    /// Capture committed layout data on the store worker, before any subsequent
    /// local save or shared refresh can replace its projection. Keep it for retries.
    pub(crate) fn backup_layout_imported(
        &self,
        settings: AppSettingsSummary,
        manifest: WorkspaceRestoreManifest,
    ) {
        let mut state = self
            .0
            .gate
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(restore) = &mut state.backup_layout {
            restore.snapshot = Some(BackupLayoutSnapshot {
                settings,
                most_recent: manifest.most_recent().map(|workspace| workspace.id),
                workspaces: manifest
                    .workspaces
                    .into_iter()
                    .map(|workspace| (workspace.id, workspace.ui))
                    .collect(),
            });
        }
    }

    pub(crate) fn take_backup_layout(
        &self,
        workspace_id: WorkspaceId,
    ) -> Option<(AppSettingsSummary, WorkspaceUiState)> {
        let mut state = self
            .0
            .gate
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let restore = state.backup_layout.as_mut()?;
        if restore.applied.contains(&workspace_id) {
            return None;
        }
        let snapshot = restore.snapshot.as_ref()?;
        let ui = snapshot.workspaces.get(&workspace_id).or_else(|| {
            (workspace_id == restore.origin)
                .then(|| {
                    snapshot
                        .most_recent
                        .and_then(|id| snapshot.workspaces.get(&id))
                })
                .flatten()
        })?;
        let result = (snapshot.settings.clone(), ui.clone());
        restore.applied.insert(workspace_id);
        Some(result)
    }

    /// Set before entering code that may commit, including code that can return
    /// an error after committing. Dropping a worker never clears this latch.
    pub(crate) fn require_refresh(&self) {
        self.0
            .gate
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .refresh_required = true;
    }

    pub(crate) fn refresh_completed(&self) {
        let mut state = self
            .0
            .gate
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.refresh_required = false;
        state.backup_layout = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigurationReplacementBlockReason, ConfigurationReplacementGate};
    use nyaterm_core::{
        AppSettingsSummary, WorkspaceId, WorkspaceRestoreManifest, WorkspaceRestoreState,
    };

    #[test]
    fn backup_layout_recovery_maps_matching_windows_and_origin_only_once() {
        let gate = ConfigurationReplacementGate::default();
        let origin = WorkspaceId::new();
        let other = WorkspaceId::new();
        let mut manifest = WorkspaceRestoreManifest::single(WorkspaceRestoreState::empty(other));
        manifest.workspaces[0].ui.left_panel_width = 410;
        let lease = gate.try_acquire().unwrap();
        lease.begin_backup_layout_restore(origin);
        assert!(gate.backup_layout_pending());
        assert!(lease.take_backup_layout(origin).is_none());
        lease.require_refresh();
        lease.backup_layout_imported(AppSettingsSummary::default(), manifest);
        assert!(lease.take_backup_layout(WorkspaceId::new()).is_none());
        assert_eq!(
            lease.take_backup_layout(other).unwrap().1.left_panel_width,
            410
        );
        drop(lease);
        assert!(gate.backup_layout_pending());
        let retry = gate.try_recover().unwrap();
        assert!(retry.take_backup_layout(other).is_none());
        assert_eq!(
            retry.take_backup_layout(origin).unwrap().1.left_panel_width,
            410
        );
        assert!(retry.take_backup_layout(origin).is_none());
        retry.refresh_completed();
        assert!(!gate.backup_layout_pending());
    }

    #[test]
    fn cancelled_backup_does_not_restore_layout_on_the_next_sync() {
        let gate = ConfigurationReplacementGate::default();
        let origin = WorkspaceId::new();
        let lease = gate.try_acquire().unwrap();
        lease.begin_backup_layout_restore(origin);
        drop(lease);
        assert!(!gate.backup_layout_pending());
        let sync = gate.try_acquire().unwrap();
        assert!(sync.take_backup_layout(origin).is_none());
        assert!(!gate.backup_layout_pending());
    }

    #[test]
    fn worker_and_all_window_refreshes_retain_admission() {
        let gate = ConfigurationReplacementGate::default();
        let lease = gate.try_acquire().unwrap();
        let worker = lease.clone();
        lease.require_refresh();
        drop(lease);
        assert!(gate.try_acquire().is_none());
        let window_refresh = worker.clone();
        worker.refresh_completed();
        drop(worker);
        assert_eq!(
            gate.block_reason(),
            Some(ConfigurationReplacementBlockReason::Running)
        );
        drop(window_refresh);
        assert_eq!(gate.block_reason(), None);
    }

    #[test]
    fn failed_refresh_requires_recovery_even_after_origin_window_closes() {
        let gate = ConfigurationReplacementGate::default();
        let lease = gate.try_acquire().unwrap();
        lease.require_refresh();
        drop(lease);
        assert_eq!(
            gate.block_reason(),
            Some(ConfigurationReplacementBlockReason::RefreshRequired)
        );
        assert!(gate.try_acquire().is_none());
        let recovery = gate.try_recover().unwrap();
        recovery.refresh_completed();
        drop(recovery);
        assert!(gate.try_acquire().is_some());
    }

    #[test]
    fn rejected_or_cancelled_job_releases_unstarted_permit() {
        let gate = ConfigurationReplacementGate::default();
        drop(gate.try_acquire().unwrap());
        assert!(gate.try_acquire().is_some());
    }

    #[test]
    fn a_queued_worker_keeps_admission_closed_after_the_ui_owner_is_dropped() {
        use crate::blocking_jobs::BlockingJobScheduler;
        use std::sync::mpsc;
        use std::time::Duration;

        let scheduler = BlockingJobScheduler::with_limits(1, 4).unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        scheduler
            .submit_detached("occupied", move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            })
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let gate = ConfigurationReplacementGate::default();
        let lease = gate.try_acquire().unwrap();
        let worker = lease.clone();
        let task = scheduler
            .submit_task("configuration-replacement", move |_| {
                worker.require_refresh();
            })
            .unwrap();
        drop(lease);
        assert!(gate.try_acquire().is_none());
        release_tx.send(()).unwrap();
        futures::executor::block_on(task).unwrap();
        assert_eq!(
            gate.block_reason(),
            Some(ConfigurationReplacementBlockReason::RefreshRequired)
        );
        scheduler.shutdown();
    }
}
