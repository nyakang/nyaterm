use crate::features::{AutoSyncResult, AutoSyncTrigger};
pub(super) use nyaterm_sync::auto_sync::AutoSyncJob;
use nyaterm_sync::auto_sync::{AutoSyncCompletion, AutoSyncSchedule};
use std::time::{Duration, Instant};

pub(in crate::app_shell::controller) struct AutoSyncCoordinator {
    pub(in crate::app_shell::controller) operations:
        crate::features::sync::operation::CloudSyncOperationRegistry,
    schedule: AutoSyncSchedule,
    started_at: Option<Instant>,
    history_errors: std::collections::HashMap<String, Instant>,
    had_error: bool,
    last_attention: Option<(usize, usize, Vec<String>)>,
}

impl AutoSyncCoordinator {
    pub(in crate::app_shell::controller) fn new(generation: u64) -> Self {
        Self {
            operations: Default::default(),
            schedule: AutoSyncSchedule::new(Instant::now(), generation),
            started_at: None,
            history_errors: Default::default(),
            had_error: false,
            last_attention: None,
        }
    }

    pub(super) fn cancel_for_shutdown(&mut self) {
        self.schedule.cancel_for_shutdown(Instant::now());
    }

    pub(in crate::app_shell::controller) fn running(&self) -> bool {
        self.schedule.running()
    }

    pub(super) fn record_sync_mutation(&mut self, generation: u64) {
        self.schedule
            .record_sync_mutation(Instant::now(), generation);
    }

    pub(in crate::app_shell::controller) fn settings_changed(&mut self) {
        self.schedule.settings_changed(Instant::now());
    }

    pub(in crate::app_shell::controller) fn observed_remote_check(&mut self, at: Instant) {
        self.schedule.observed_remote_check(at);
    }

    pub(in crate::app_shell::controller) fn focused(&mut self) {
        self.schedule.focused(Instant::now());
    }

    pub(super) fn next_job(
        &mut self,
        now: Instant,
        generation: u64,
        pull_safe: impl FnOnce() -> bool,
    ) -> Option<AutoSyncJob> {
        let job = self.schedule.next_job(now, generation, pull_safe)?;
        self.started_at = Some(now);
        Some(job)
    }

    pub(super) fn complete(
        &mut self,
        trigger: AutoSyncTrigger,
        result: &Result<AutoSyncResult, nyaterm_core::CloudSyncError>,
        observed_generation: Option<u64>,
    ) {
        let completion = match result {
            Ok(AutoSyncResult::V4(report, _)) if !report.verified => {
                AutoSyncCompletion::V4Unverified
            }
            Ok(
                AutoSyncResult::V4(..)
                | AutoSyncResult::Synced(_)
                | AutoSyncResult::UpToDate(_)
                | AutoSyncResult::LocalChanges(_),
            ) => AutoSyncCompletion::Success,
            Ok(AutoSyncResult::Disabled) => AutoSyncCompletion::Disabled,
            Ok(AutoSyncResult::Skipped(_)) => AutoSyncCompletion::Skipped,
            Ok(AutoSyncResult::Debouncing(remaining)) => AutoSyncCompletion::Debouncing(*remaining),
            Ok(AutoSyncResult::Busy) => AutoSyncCompletion::Busy,
            Ok(AutoSyncResult::RemoteAvailable {
                retry_when_safe, ..
            }) => AutoSyncCompletion::RemoteAvailable {
                retry_when_safe: *retry_when_safe,
            },
            Err(error) => AutoSyncCompletion::from_error(error),
        };
        self.schedule
            .complete(Instant::now(), trigger, &completion, observed_generation);
    }

    pub(super) fn history_entry(
        &mut self,
        trigger: AutoSyncTrigger,
        result: &Result<AutoSyncResult, nyaterm_core::CloudSyncError>,
    ) -> Option<nyaterm_core::CloudSyncHistoryEntry> {
        use nyaterm_core::{CloudSyncHistoryEntry, CloudSyncOutcome};
        let now = Instant::now();
        let duration = self
            .started_at
            .take()
            .map(|start| now.duration_since(start).as_millis() as u64);
        if let Ok(AutoSyncResult::V4(report, _)) = result {
            if report.verified
                && (report.conflicts > 0 || report.needs_setup > 0 || !report.deferred.is_empty())
            {
                let attention = (
                    report.conflicts,
                    report.needs_setup,
                    report.deferred.clone(),
                );
                self.had_error = false;
                if self.last_attention.as_ref() == Some(&attention) {
                    return None;
                }
                self.last_attention = Some(attention);
                return Some(report.history_entry(trigger.history_name(), None, duration));
            }
            if report.verified {
                self.last_attention = None;
            }
        }
        let mut entry = match result {
            Ok(AutoSyncResult::Synced(sync)) if sync.outcome != CloudSyncOutcome::UpToDate => {
                self.had_error = false;
                CloudSyncHistoryEntry::sync(
                    if sync.partially_applied() {
                        "partial"
                    } else {
                        "success"
                    },
                    trigger.history_name(),
                    Some(sync.status.provider.clone()),
                    sync.pointer.as_ref().map(|p| p.revision_id.clone()),
                    match sync.outcome {
                        CloudSyncOutcome::Uploaded => "Cloud snapshot uploaded",
                        CloudSyncOutcome::Downloaded => "Cloud snapshot downloaded",
                        _ => "Cloud snapshot recovered",
                    },
                )
            }
            Ok(AutoSyncResult::V4(report, _)) if report.verified && report.published => {
                self.had_error = false;
                CloudSyncHistoryEntry::sync(
                    "success",
                    trigger.history_name(),
                    None,
                    None,
                    "Cloud synchronization applied and verified",
                )
            }
            // A publication that did not verify repeats on every pass until the
            // transport recovers; one entry per quarter hour keeps the list
            // readable without hiding that publishing is broken.
            Ok(AutoSyncResult::V4(report, _)) if !report.verified => {
                self.had_error = true;
                self.history_errors
                    .retain(|_, at| now.duration_since(*at) < Duration::from_secs(900));
                if self
                    .history_errors
                    .contains_key(&format!("{}:v4-publish", trigger.history_name()))
                {
                    return None;
                }
                self.history_errors
                    .insert(format!("{}:v4-publish", trigger.history_name()), now);
                CloudSyncHistoryEntry::sync(
                    "failed",
                    trigger.history_name(),
                    None,
                    None,
                    "Cloud synchronization could not be verified",
                )
            }
            // A verified no-op V4 pass is "both sides match": worth a recovery
            // note after failures, not an entry on every check.
            Ok(AutoSyncResult::V4(report, _))
                if report.verified && !report.published && self.had_error =>
            {
                self.had_error = false;
                CloudSyncHistoryEntry::sync(
                    "success",
                    trigger.history_name(),
                    None,
                    None,
                    "Cloud synchronization recovered",
                )
            }
            Ok(AutoSyncResult::UpToDate(_))
            | Ok(AutoSyncResult::Synced(_))
            | Ok(AutoSyncResult::RemoteAvailable { .. })
                if self.had_error =>
            {
                self.had_error = false;
                CloudSyncHistoryEntry::sync(
                    "success",
                    trigger.history_name(),
                    None,
                    match result {
                        Ok(AutoSyncResult::UpToDate(state)) => {
                            state.last_applied_remote_revision.clone()
                        }
                        Ok(AutoSyncResult::Synced(sync)) => {
                            sync.pointer.as_ref().map(|p| p.revision_id.clone())
                        }
                        Ok(AutoSyncResult::RemoteAvailable { revision, .. }) => revision.clone(),
                        _ => None,
                    },
                    "Cloud synchronization recovered",
                )
            }
            // A local edit that raced the job is retried in seconds and is not
            // worth a failure entry (nor a later "recovered" entry).
            Err(nyaterm_core::CloudSyncError::LocalChangedDuringSync) => return None,
            Err(error) => {
                self.had_error = true;
                let revision = match error {
                    nyaterm_core::CloudSyncError::Conflict(p) => Some(p.remote_revision.clone()),
                    _ => None,
                };
                let key = format!(
                    "{}:{}:{}",
                    trigger.history_name(),
                    error.classification(),
                    revision.as_deref().unwrap_or_default()
                );
                self.history_errors
                    .retain(|_, at| now.duration_since(*at) < Duration::from_secs(900));
                if self.history_errors.contains_key(&key) {
                    return None;
                }
                self.history_errors.insert(key, now);
                // Error classifications are controlled strings, never raw transport diagnostics.
                CloudSyncHistoryEntry::sync(
                    if matches!(error, nyaterm_core::CloudSyncError::Conflict(_)) {
                        "conflict"
                    } else {
                        "failed"
                    },
                    trigger.history_name(),
                    None,
                    revision,
                    error.classification(),
                )
            }
            _ => return None,
        };
        entry.duration_ms = duration;
        Some(entry)
    }
}

#[cfg(test)]
mod tests;
