use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::operation::AutoSyncOperationControls;
use gpui::Context;
use nyaterm_core::cloud_sync::control::CloudSyncOperationControl;
use nyaterm_core::{
    AppRuntime, CloudRemoteCheckDecision, CloudSyncError, CloudSyncResult, CloudSyncSettings,
    CloudSyncState, LocalCloudSyncOptions,
};
use nyaterm_i18n::t;
use nyaterm_store::{StoreBlockingClient, StoreDomain};

use crate::features::NyaTermApp;

use super::cloud_sync_provider::{
    check_provider_snapshot, cleanup_provider_snapshots, pull_checked_provider_snapshot,
    push_checked_provider_snapshot,
};

pub(crate) use nyaterm_sync::auto_sync::AutoSyncTrigger;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoSyncSkipReason {
    StartupCheckDisabled,
    AutoPushDisabled,
    LocalUnchanged,
}

impl AutoSyncSkipReason {
    fn diagnostic_name(self) -> &'static str {
        match self {
            Self::StartupCheckDisabled => "startup_check_disabled",
            Self::AutoPushDisabled => "auto_push_disabled",
            Self::LocalUnchanged => "local_unchanged",
        }
    }
}

pub(crate) enum AutoSyncResult {
    V4(super::cloud_sync_v4::SyncReport, Box<CloudSyncState>),
    Disabled,
    Skipped(AutoSyncSkipReason),
    Debouncing(Duration),
    Busy,
    RemoteAvailable {
        retry_when_safe: bool,
        revision: Option<String>,
    },
    UpToDate(Box<CloudSyncState>),
    LocalChanges(Box<CloudSyncState>),
    Synced(Box<CloudSyncResult>),
}

#[derive(Clone, Copy)]
pub(crate) struct AutoSyncRequest {
    pub trigger: AutoSyncTrigger,
    pub change_elapsed: Duration,
    pub pull_safe: bool,
    pub remote_available: bool,
}

pub(crate) fn run_auto_sync(
    store: &StoreBlockingClient,
    runtime: &AppRuntime,
    request: AutoSyncRequest,
    before_apply: &dyn Fn() -> Result<(), CloudSyncError>,
    controls: &AutoSyncOperationControls,
) -> Result<AutoSyncResult, CloudSyncError> {
    let mut scope = super::io_runtime::IoScope::new(request.trigger.history_name());
    let result = run_auto_sync_inner(store, runtime, request, before_apply, controls);
    scope.finish(&result);
    match &result {
        Ok(AutoSyncResult::Disabled) => scope.skipped("disabled", "sync_disabled"),
        Ok(AutoSyncResult::Skipped(reason)) => scope.skipped("skipped", reason.diagnostic_name()),
        Ok(AutoSyncResult::Busy) => scope.skipped("busy", "operation_busy"),
        Ok(AutoSyncResult::Debouncing(_)) => scope.skipped("debouncing", "local_change_debounce"),
        _ => {}
    }
    result
}

fn run_auto_sync_inner(
    store: &StoreBlockingClient,
    runtime: &AppRuntime,
    request: AutoSyncRequest,
    before_apply: &dyn Fn() -> Result<(), CloudSyncError>,
    controls: &AutoSyncOperationControls,
) -> Result<AutoSyncResult, CloudSyncError> {
    let AutoSyncRequest {
        trigger,
        change_elapsed,
        pull_safe,
        remote_available,
    } = request;
    controls.sync.checkpoint()?;
    let _operation = match crate::features::cloud_sync_operation_lock().try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => return Ok(AutoSyncResult::Busy),
        Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
    };
    let (settings, state, password) = store
        .request_fn(StoreDomain::CloudSync, |database| {
            Ok((
                database.load_cloud_sync_settings()?,
                database.load_cloud_sync_state()?,
                database.load_cloud_sync_master_password()?,
            ))
        })
        .map_err(|error| CloudSyncError::LocalStore(error.category().to_string()))?;
    if let Some(skipped) = auto_sync_skip(&settings, trigger, change_elapsed) {
        return Ok(skipped);
    }
    let protocol_version = super::effective_protocol_version(&settings);
    if !matches!(protocol_version, 3 | 4) {
        return Err(CloudSyncError::Remote(
            "Unsupported cloud sync protocol".into(),
        ));
    }
    let password = password.ok_or(nyaterm_core::PortableSnapshotError::MissingMasterPassword)?;
    let options = LocalCloudSyncOptions {
        device_name: Some(settings.device_name.clone()),
        config_dir: runtime.config_dir().to_path_buf(),
        portable_key_path: runtime.portable_key_path().map(ToOwned::to_owned),
        remote_dir: runtime
            .local_dir()
            .join(nyaterm_core::data_directory::CLOUD_SYNC_LOCAL_DIR_NAME),
        remote_root: settings.remote_root.clone(),
        device_id: state.device_id.clone(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        master_password: password,
        enabled: true,
    };
    // Return the post-commit timestamps with the worker result. Each window
    // consumes the same snapshot without a synchronous store call on the UI thread.
    let completed = |report| {
        let latest = store
            .request_fn(StoreDomain::CloudSync, |store| {
                store.load_cloud_sync_state()
            })
            .unwrap_or_else(|_| state.clone());
        AutoSyncResult::V4(report, Box::new(latest))
    };
    let checked_unchanged = |summary: &super::cloud_sync_v4::PreviewSummary| {
        // Unlike a preflight skip, this preview inspected the remote and
        // found no remaining work. Complete the scheduler's deferred pull
        // and refresh the UI with the check timestamp persisted by preview.
        controls.sync.checkpoint()?;
        let state = store
            .request_fn(StoreDomain::CloudSync, |database| {
                database.load_cloud_sync_state()
            })
            .map_err(|error| CloudSyncError::LocalStore(error.category().to_string()))?;
        if !summary.conflicts.is_empty()
            || !summary.deferred.is_empty()
            || !summary.needs_setup.is_empty()
        {
            // An unchanged document can still have outstanding decisions.
            return Ok(AutoSyncResult::V4(
                super::cloud_sync_v4::SyncReport {
                    restored: false,
                    needs_setup: summary.needs_setup.len(),
                    conflicts: summary.conflicts.len(),
                    deferred: summary.deferred.clone(),
                    kept: vec![],
                    verified: true,
                    published: false,
                    publication_error: None,
                },
                Box::new(state),
            ));
        }
        Ok(AutoSyncResult::UpToDate(Box::new(state)))
    };
    if super::uses_selected_sync(&settings) {
        if trigger == AutoSyncTrigger::Change && !remote_available {
            let caches = super::io_runtime::CloudSyncIoRuntime::shared().caches(
                store,
                &settings,
                Some(&options),
            )?;
            if !caches
                .pending_remote
                .load(std::sync::atomic::Ordering::Acquire)
                && !super::cloud_sync_selected::needs_remote(store, &settings, &options)?
            {
                return Ok(AutoSyncResult::Skipped(AutoSyncSkipReason::LocalUnchanged));
            }
        }
        let preview =
            super::cloud_sync_selected::preview(store, &settings, &options, &controls.sync)?;
        if preview.restored_unchanged() {
            return checked_unchanged(preview.presentation());
        }
        if preview.migration
            || !pull_safe
            || !settings.auto_pull_remote_changes
            || !settings.auto_push_on_change
        {
            return Ok(AutoSyncResult::RemoteAvailable {
                retry_when_safe: !pull_safe,
                revision: None,
            });
        }
        before_apply()?;
        return super::cloud_sync_selected::apply_and_publish(
            store,
            &settings,
            &options,
            preview,
            &controls.sync,
        )
        .map(completed);
    }
    if protocol_version == 4 {
        let preview = if trigger == AutoSyncTrigger::Change {
            let Some(preview) = super::cloud_sync_v4::preview_on_change(
                store,
                &settings,
                &options,
                remote_available,
                &controls.sync,
            )?
            else {
                return Ok(AutoSyncResult::Skipped(AutoSyncSkipReason::LocalUnchanged));
            };
            preview
        } else {
            super::cloud_sync_v4::preview(store, &settings, &options, &controls.sync)?
        };
        if preview.migration
            || !pull_safe
            || !settings.auto_pull_remote_changes
            || !settings.auto_push_on_change
        {
            return Ok(AutoSyncResult::RemoteAvailable {
                retry_when_safe: !pull_safe,
                revision: None,
            });
        }
        let unchanged = preview
            .apply
            .local
            .replica
            .as_ref()
            .is_some_and(|replica| replica.document == preview.apply.plan.replica.document);
        let published = preview.apply.local.published_document.as_deref()
            == Some(nyaterm_sync::engine::digest(&preview.apply.plan.replica.document).as_str());
        if unchanged
            && published
            && preview.apply.local.pending.is_none()
            && (preview.apply.local.deferred.is_empty()
                || (preview.apply.local.applied_generation == preview.apply.generation
                    && !preview.presentation().deferred.is_empty()))
        {
            return checked_unchanged(preview.presentation());
        }
        before_apply()?;
        return super::cloud_sync_v4::apply_and_publish(
            store,
            &settings,
            &options,
            preview,
            &controls.sync,
        )
        .map(completed);
    }
    if trigger == AutoSyncTrigger::Change {
        let caches = super::io_runtime::CloudSyncIoRuntime::shared().caches(
            store,
            &settings,
            Some(&options),
        )?;
        if !caches
            .pending_remote
            .load(std::sync::atomic::Ordering::Acquire)
        {
            use nyaterm_core::cloud_sync::CloudLocalStore;
            let local = store.build_sync_snapshot(&options)?;
            if state.last_synced_content_hash.as_deref()
                == Some(local.sync_content_hash()?.as_str())
            {
                controls.sync.checkpoint()?;
                return Ok(AutoSyncResult::Skipped(AutoSyncSkipReason::LocalUnchanged));
            }
        }
    }
    let checked = check_provider_snapshot(store, &settings, &options, &state, &controls.sync)?;
    let revision = checked.pointer.as_ref().map(|p| p.revision_id.clone());
    match checked.decision {
        CloudRemoteCheckDecision::LocalChanged if settings.auto_push_on_change => {
            let debounce = Duration::from_secs(settings.sync_debounce_seconds.clamp(1, 3_600));
            if !change_elapsed.is_zero() && change_elapsed < debounce {
                return Ok(AutoSyncResult::Debouncing(debounce - change_elapsed));
            }
            let result = push_checked_provider_snapshot(
                store,
                &settings,
                &options,
                checked,
                &controls.sync,
            )?;
            cleanup_if_due(store, &settings, &options, &result, &controls.cleanup);
            Ok(AutoSyncResult::Synced(Box::new(result)))
        }
        CloudRemoteCheckDecision::AutoPull if pull_safe => {
            let result = match pull_checked_provider_snapshot(
                store,
                &settings,
                &options,
                checked,
                before_apply,
                &controls.sync,
            ) {
                Err(CloudSyncError::AutoPullDeferred) => {
                    return Ok(AutoSyncResult::RemoteAvailable {
                        retry_when_safe: true,
                        revision: revision.clone(),
                    });
                }
                result => result?,
            };
            cleanup_if_due(store, &settings, &options, &result, &controls.cleanup);
            Ok(AutoSyncResult::Synced(Box::new(result)))
        }
        CloudRemoteCheckDecision::AutoPull => Ok(AutoSyncResult::RemoteAvailable {
            retry_when_safe: true,
            revision: revision.clone(),
        }),
        CloudRemoteCheckDecision::RemoteAvailable => Ok(AutoSyncResult::RemoteAvailable {
            retry_when_safe: false,
            revision,
        }),
        CloudRemoteCheckDecision::Conflict => unreachable!("conflict returned by remote check"),
        CloudRemoteCheckDecision::UpToDate | CloudRemoteCheckDecision::LocalChanged => {
            let checked_decision = checked.decision;
            let checked = checked.state;
            let persisted = checked.clone();
            controls.sync.begin_commit()?;
            store
                .request_fn(StoreDomain::CloudSync, move |database| {
                    database.save_cloud_sync_state(&persisted)
                })
                .map_err(|error| CloudSyncError::LocalStore(error.category().to_string()))?;
            Ok(
                if checked_decision == CloudRemoteCheckDecision::LocalChanged {
                    AutoSyncResult::LocalChanges(Box::new(checked))
                } else {
                    AutoSyncResult::UpToDate(Box::new(checked))
                },
            )
        }
    }
}

fn auto_sync_skip(
    settings: &CloudSyncSettings,
    trigger: AutoSyncTrigger,
    change_elapsed: Duration,
) -> Option<AutoSyncResult> {
    if !settings.enabled || settings.selection.is_empty() {
        return Some(AutoSyncResult::Disabled);
    }
    if trigger == AutoSyncTrigger::Startup && !settings.auto_check_on_startup {
        return Some(AutoSyncResult::Skipped(
            AutoSyncSkipReason::StartupCheckDisabled,
        ));
    }
    if trigger == AutoSyncTrigger::Change {
        if !settings.auto_push_on_change {
            return Some(AutoSyncResult::Skipped(
                AutoSyncSkipReason::AutoPushDisabled,
            ));
        }
        let debounce = Duration::from_secs(settings.sync_debounce_seconds.clamp(1, 3_600));
        if change_elapsed < debounce {
            return Some(AutoSyncResult::Debouncing(debounce - change_elapsed));
        }
    }
    None
}

fn cleanup_if_due(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    result: &CloudSyncResult,
    control: &CloudSyncOperationControl,
) {
    const DAY_MS: u64 = 24 * 60 * 60 * 1_000;
    if result
        .state
        .last_gc_attempt_at_ms
        .is_some_and(|last| now_ms().saturating_sub(last) < DAY_MS)
    {
        return;
    }
    let _ = cleanup_provider_snapshots(store, settings, options, result.pointer.as_ref(), control);
    if control.begin_commit().is_err() {
        return;
    }
    let _ = store.request_fn(StoreDomain::CloudSync, |database| {
        let mut latest = database.load_cloud_sync_state()?;
        latest.last_gc_attempt_at_ms = Some(now_ms());
        database.save_cloud_sync_state(&latest)
    });
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

impl NyaTermApp {
    pub(crate) fn auto_cloud_sync_pull_blocked(&self) -> bool {
        self.manual_sync_active()
            || self.session.has_live_remote_sessions()
            || self.session.start_is_busy()
            || self.remote_desktop.blocks_configuration_replacement()
            || self.settings_draft_dirty()
    }

    pub(crate) fn apply_auto_cloud_sync_result(
        &mut self,
        result: &Result<AutoSyncResult, CloudSyncError>,
        cx: &mut Context<Self>,
    ) {
        if self.cloud_sync.job_running() {
            return;
        }
        match result {
            Ok(AutoSyncResult::V4(report, state)) => {
                self.cloud_sync
                    .finish_report(state.as_ref().clone(), report);
                self.shell.set_status(self.cloud_sync.status().to_owned());
                self.refresh_store_from_runtime_and_sync_theme(cx);
            }
            Ok(AutoSyncResult::RemoteAvailable {
                retry_when_safe, ..
            }) => {
                let message =
                    if !retry_when_safe && super::uses_causal_sync(self.cloud_sync.settings()) {
                        t!("settings.syncPreviewHint")
                    } else {
                        t!("settings.syncRemoteAvailable")
                    };
                self.cloud_sync
                    .finish_check(self.cloud_sync.state().clone(), message.to_string());
            }
            Ok(AutoSyncResult::LocalChanges(state)) => {
                self.cloud_sync.finish_unpublished(state.as_ref().clone());
            }
            Ok(AutoSyncResult::UpToDate(state)) => {
                self.cloud_sync.finish_current(state.as_ref().clone());
            }
            Ok(AutoSyncResult::Synced(sync)) => {
                let (_, message) = super::cloud_sync_runtime::snapshot_outcome(sync);
                self.cloud_sync
                    .finish_snapshot(sync.as_ref().clone(), message.clone());
                self.shell.set_status(message);
                if sync.outcome == nyaterm_core::CloudSyncOutcome::Downloaded {
                    self.refresh_store_from_runtime_and_sync_theme(cx);
                }
            }
            Err(CloudSyncError::LocalChangedDuringSync) => {
                // The save that raced this job is already in the store; the
                // scheduler retries in seconds. Report it as progress, not as a
                // failure the user has to act on.
                let message = t!("settings.syncLocalChangeRetry").to_string();
                self.cloud_sync
                    .finish_check(self.cloud_sync.state().clone(), message.clone());
                self.shell.set_status(message);
            }
            Err(error) => {
                let message = match error {
                    CloudSyncError::Conflict(_) => t!("settings.syncConflictTitle").to_string(),
                    _ => t!("settings.syncAutoFailed", detail = error).to_string(),
                };
                self.cloud_sync.fail_job(
                    error,
                    message.clone(),
                    self.cloud_sync.settings().provider.clone(),
                    true,
                );
                self.shell.set_status(message);
            }
            _ => return,
        }
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoSyncResult, AutoSyncSkipReason, AutoSyncTrigger, auto_sync_skip};
    use nyaterm_core::CloudSyncSettings;
    use std::time::Duration;

    #[test]
    fn checked_noop_replaces_the_remote_available_status_and_check_timestamp() {
        use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
        use crate::features::NyaTermApp;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::{AppContext as _, TestAppContext};
        use nyaterm_core::{AppRuntime, CloudSyncState, RuntimeMode};

        let dir = TestConfigDir::new("nyaterm-auto-sync-noop-status");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            dir.path().into(),
            dir.join("config"),
            dir.join("logs"),
            dir.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        app.update(&mut cx, |app, cx| {
            app.apply_auto_cloud_sync_result(
                &Ok(AutoSyncResult::RemoteAvailable {
                    retry_when_safe: true,
                    revision: None,
                }),
                cx,
            );
            // Parallel app fixtures may change the global locale after the
            // operation. Match the message key using explicit catalog locales.
            assert!(nyaterm_i18n::available_locales().iter().any(|locale| {
                app.cloud_sync.status()
                    == nyaterm_i18n::t!("settings.syncRemoteAvailable", locale = locale.as_ref())
            }));
            let state = CloudSyncState {
                last_checked_at_ms: Some(123),
                ..Default::default()
            };
            app.apply_auto_cloud_sync_result(&Ok(AutoSyncResult::UpToDate(Box::new(state))), cx);
            assert!(nyaterm_i18n::available_locales().iter().any(|locale| {
                app.cloud_sync.status()
                    == nyaterm_i18n::t!("settings.syncUpToDate", locale = locale.as_ref())
            }));
            assert_eq!(app.cloud_sync.state().last_checked_at_ms, Some(123));
            assert!(app.cloud_sync.state().last_synced_at_ms.is_none());
            app.apply_auto_cloud_sync_result(&Ok(AutoSyncResult::LocalChanges(Box::default())), cx);
            assert_eq!(
                app.cloud_sync.live_state(),
                crate::features::sync::CloudSyncLiveState::Unpublished
            );
        });
    }

    #[test]
    fn cloud_sync_unchanged_local_notification_skips_all_network_requests() {
        use crate::features::sync::io_runtime::IoScope;
        use crate::features::sync::operation::AutoSyncOperationControls;
        use crate::test_support::{TestConfigDir, blocking_test_store};
        use nyaterm_core::cloud_sync::CloudLocalStore;
        use nyaterm_core::{AppRuntime, LocalCloudSyncOptions, RuntimeMode};
        use nyaterm_store::StoreDomain;
        let dir = TestConfigDir::new("nyaterm-cloud-sync-unchanged-notification");
        let store = blocking_test_store(dir.path());
        store
            .request_fn(StoreDomain::CloudSync, |s| {
                s.save_master_password(Some("fixture-password"))?;
                let settings = CloudSyncSettings {
                    enabled: true,
                    provider: "s3".into(),
                    ..Default::default()
                };
                // Invalid storage configuration makes any accidental connection fail.
                s.save_cloud_sync_settings(settings)?;
                Ok(())
            })
            .unwrap();
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            dir.path().into(),
            dir.join("config"),
            dir.join("logs"),
            dir.join("cache"),
            None,
        );
        let mut state = store
            .request_fn(StoreDomain::CloudSync, |s| s.load_cloud_sync_state())
            .unwrap();
        let options = LocalCloudSyncOptions {
            config_dir: dir.join("config"),
            portable_key_path: None,
            remote_dir: dir.join("cloud-sync-local"),
            remote_root: "nyaterm".into(),
            device_id: state.device_id.clone(),
            device_name: None,
            app_version: "test".into(),
            master_password: "fixture-password".into(),
            enabled: true,
        };
        state.last_synced_content_hash = Some(
            store
                .build_sync_snapshot(&options)
                .unwrap()
                .sync_content_hash()
                .unwrap(),
        );
        store
            .request_fn(StoreDomain::CloudSync, move |s| {
                s.save_cloud_sync_state(&state)
            })
            .unwrap();
        let scope = IoScope::new("fixture");
        // Other unit tests may briefly own the process operation lock.
        let mut result = Ok(AutoSyncResult::Busy);
        // Other sync tests share the process-wide operation lock, including
        // encrypted round trips and conflict resolution. Wait for that work.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while std::time::Instant::now() < deadline {
            result = super::run_auto_sync(
                &store,
                &runtime,
                super::AutoSyncRequest {
                    trigger: AutoSyncTrigger::Change,
                    change_elapsed: Duration::from_secs(61),
                    pull_safe: true,
                    remote_available: false,
                },
                &|| Ok(()),
                &AutoSyncOperationControls::default(),
            );
            if !matches!(result, Ok(AutoSyncResult::Busy)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(
            result,
            Ok(AutoSyncResult::Skipped(AutoSyncSkipReason::LocalUnchanged))
        ));
        assert_eq!(scope.stats.lock().unwrap().requests, 0);
    }

    #[test]
    fn github_gist_uses_every_background_trigger_and_the_same_switches_and_debounce() {
        let mut settings = CloudSyncSettings {
            enabled: true,
            provider: "github_gist".into(),
            auto_check_on_startup: true,
            auto_push_on_change: true,
            sync_debounce_seconds: 10,
            ..CloudSyncSettings::default()
        };
        for trigger in [
            AutoSyncTrigger::Startup,
            AutoSyncTrigger::Periodic,
            AutoSyncTrigger::Focus,
            AutoSyncTrigger::Settings,
            AutoSyncTrigger::Change,
            AutoSyncTrigger::DeferredPull,
            AutoSyncTrigger::Retry,
        ] {
            assert!(auto_sync_skip(&settings, trigger, Duration::from_secs(11)).is_none());
        }
        assert!(
            matches!(auto_sync_skip(&settings, AutoSyncTrigger::Change, Duration::from_secs(4)), Some(AutoSyncResult::Debouncing(delay)) if delay == Duration::from_secs(6))
        );
        settings.auto_check_on_startup = false;
        assert!(matches!(
            auto_sync_skip(&settings, AutoSyncTrigger::Startup, Duration::ZERO),
            Some(AutoSyncResult::Skipped(
                AutoSyncSkipReason::StartupCheckDisabled
            ))
        ));
        assert!(auto_sync_skip(&settings, AutoSyncTrigger::Periodic, Duration::ZERO).is_none());
        settings.auto_push_on_change = false;
        assert!(matches!(
            auto_sync_skip(&settings, AutoSyncTrigger::Change, Duration::ZERO),
            Some(AutoSyncResult::Skipped(
                AutoSyncSkipReason::AutoPushDisabled
            ))
        ));
        settings.enabled = false;
        assert!(matches!(
            auto_sync_skip(&settings, AutoSyncTrigger::Focus, Duration::ZERO),
            Some(AutoSyncResult::Disabled)
        ));
    }

    #[test]
    fn a_stored_v4_preference_does_not_block_a_legacy_gist_auto_sync() {
        use crate::features::sync::io_runtime::IoScope;
        use crate::features::sync::operation::AutoSyncOperationControls;
        use crate::test_support::{TestConfigDir, blocking_test_store};
        use nyaterm_core::{AppRuntime, CloudSyncError, RuntimeMode};
        use nyaterm_store::StoreDomain;
        let dir = TestConfigDir::new("nyaterm-cloud-sync-gist-v4-fallback");
        let store = blocking_test_store(dir.path());
        store
            .request_fn(StoreDomain::CloudSync, |s| {
                s.save_master_password(Some("fixture-password"))?;
                s.save_cloud_sync_settings(CloudSyncSettings {
                    enabled: true,
                    provider: "github_gist".into(),
                    protocol_version: 4,
                    ..CloudSyncSettings::default()
                })?;
                Ok(())
            })
            .unwrap();
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            dir.path().into(),
            dir.join("config"),
            dir.join("logs"),
            dir.join("cache"),
            None,
        );
        let scope = IoScope::new("fixture");
        let mut result = Ok(AutoSyncResult::Busy);
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while std::time::Instant::now() < deadline {
            result = super::run_auto_sync(
                &store,
                &runtime,
                super::AutoSyncRequest {
                    trigger: AutoSyncTrigger::Settings,
                    change_elapsed: Duration::ZERO,
                    pull_safe: false,
                    remote_available: false,
                },
                &|| Ok(()),
                &AutoSyncOperationControls::default(),
            );
            if !matches!(result, Ok(AutoSyncResult::Busy)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let error = match result {
            Err(error) => error,
            _ => panic!("the gist access token is missing"),
        };
        let message = match error {
            CloudSyncError::Remote(message) => message,
            other => panic!("unexpected cloud sync error: {other:?}"),
        };
        assert_eq!(
            message, "GitHub Gist access token is required",
            "auto sync must take the legacy gist path instead of failing V4 validation"
        );
        assert_eq!(scope.stats.lock().unwrap().requests, 0);
    }
}
