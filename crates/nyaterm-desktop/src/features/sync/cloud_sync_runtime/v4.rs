use gpui::Context;
use nyaterm_core::CloudSyncError;
use nyaterm_core::cloud_sync::control::CloudSyncOperationControl;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;

use crate::features::NyaTermApp;
use crate::features::sync::coordinator as cloud_sync_v4;
use crate::features::sync::operation::{await_cloud_sync_job, lock_cloud_sync_operation};

enum JobResult {
    UpToDate,
    Preview(Box<cloud_sync_v4::Preview>),
    Applied(cloud_sync_v4::SyncReport),
}

enum ManualSyncAction {
    Check,
    Merge,
    Restore,
    Conflicts(Vec<(usize, usize)>),
}

impl NyaTermApp {
    pub(in crate::features) fn submit_store_request_with_password_rotation<R>(
        &mut self,
        generation: u64,
        password: Option<nyaterm_core::SecretString>,
        request: R,
        apply: impl FnOnce(&mut Self, nyaterm_store::StoreEvent<R::Response>, &mut Context<Self>)
        + 'static,
        cx: &mut Context<Self>,
    ) -> bool
    where
        R: nyaterm_store::StoreRequest,
    {
        let Some(password) = password else {
            return self.submit_store_request(generation, request, apply, cx);
        };
        if !self.begin_cloud_sync_job(cx) {
            return false;
        }
        self.cloud_sync.set_status(t!("settings.syncV3Rotating"));
        let store = self.store_blocking_client();
        let runtime = self.runtime.clone();
        let control = CloudSyncOperationControl::default();
        let Some(registration) =
            self.cloud_sync
                .operations
                .register("cloud-sync-v4", vec![control.clone()], None)
        else {
            self.cloud_sync.cancel_job_for_shutdown();
            return false;
        };
        let worker_control = control.clone();
        let task = self
            .blocking_jobs
            .submit_task("cloud-sync-password-rotation", move |_| {
                cloud_sync_v4::rotate_master_password(&store, &runtime, password, &worker_control)
            });
        cx.spawn(async move |this, cx| {
            let result = await_cloud_sync_job(
                task,
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(300)),
                control,
                |_| {},
            )
            .await;
            let _ = this.update(cx, |this, cx| {
                if registration.shutdown_cancelled(&result) {
                    this.cloud_sync.cancel_job_for_shutdown();
                    cx.notify();
                    return;
                }
                match result {
                    Ok(settings) => {
                        if let Some(settings) = settings {
                            if let Some(mut snapshot) = this.settings.take_settings_draft_snapshot()
                            {
                                snapshot.cloud_sync_settings = settings.clone();
                                snapshot.cloud_sync_secret_draft = Default::default();
                                snapshot.master_password_enabled = true;
                                snapshot.master_password_draft = Default::default();
                                this.settings.set_settings_draft_snapshot(snapshot);
                            }
                            this.cloud_sync
                                .replace_settings(settings, Default::default());
                            this.cloud_sync.take_v4_preview();
                            this.settings.rebase_master_password();
                            this.request_shared_state_refresh(
                                crate::app_shell::SharedStateDomain::All,
                                cx,
                            );
                        }
                        this.cloud_sync.complete_job(
                            this.cloud_sync.state().clone(),
                            t!("settings.syncV3RotationVerified").to_string(),
                        );
                        this.submit_store_request(generation, request, apply, cx);
                    }
                    Err(error) => {
                        let message = t!("settings.applyFailed", error = error).to_string();
                        this.cloud_sync.fail_job_with_status(message.clone());
                        this.settings.update_store_status(message.clone(), false);
                        this.shell.set_status(message);
                    }
                }
                this.request_settings_panel_refresh(cx);
                cx.notify();
            });
            drop(registration);
        })
        .detach();
        self.request_settings_panel_refresh(cx);
        cx.notify();
        true
    }
    // Run only on the settings owner, after cross-window navigation has settled.
    pub(crate) fn reveal_manual_sync(&mut self, cx: &mut Context<Self>) {
        if !self.settings.has_settings_draft() {
            return;
        }
        let settings = self.cloud_sync.settings();
        let target = if !settings.enabled || !self.cloud_sync_form_enabled() {
            "settings.enableCloudSync"
        } else if super::super::cloud_sync_validation_key(settings).is_some() {
            "settings.syncProviderConfig"
        } else if settings.selection.is_empty() {
            "settings.syncSelectionTitle"
        } else if super::super::uses_causal_sync(settings) {
            if !self.cloud_sync.has_preview() && !self.cloud_sync.job_running() {
                self.run_cloud_sync_v3_preview(cx);
            }
            "settings.syncConflictSection"
        } else {
            "settings.manualSyncActions"
        };
        let panel = self.settings_panel.clone();
        cx.defer(move |cx| panel.update(cx, |panel, cx| panel.reveal_sync_section(target, cx)));
    }

    /// Starts or inspects a manual sync directly from the Cloud Sync side panel.
    /// Routes to Settings only when setup is incomplete or conflicts need the
    /// full-width resolution view.
    pub(in crate::features) fn trigger_sidebar_manual_sync(&mut self, cx: &mut Context<Self>) {
        if self.cloud_sync.job_running() {
            return;
        }
        let settings = self.cloud_sync.settings();
        let needs_setup = !settings.enabled
            || !self.cloud_sync_form_enabled()
            || super::super::cloud_sync_validation_key(settings).is_some()
            || settings.selection.is_empty();
        let causal = super::super::uses_causal_sync(settings);
        if needs_setup {
            self.open_manual_sync(cx);
            return;
        }
        if self.block_cloud_sync_for_settings_draft(cx) {
            return;
        }
        if !causal {
            self.open_manual_sync(cx);
            return;
        }
        if let Some(summary) = self.cloud_sync.v4_summary() {
            if !summary.conflicts.is_empty()
                || summary.can_restore
                || !summary.needs_setup.is_empty()
                || !summary.deferred.is_empty()
            {
                self.open_manual_sync(cx);
            }
            return;
        }
        self.run_cloud_sync_v3_preview(cx);
    }

    pub(in crate::features) fn cancel_manual_preview(&mut self, cx: &mut Context<Self>) {
        self.cloud_sync.invalidate_preview();
        self.shell.set_status("");
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }

    pub(in crate::features) fn run_cloud_sync_v3_preview(&mut self, cx: &mut Context<Self>) {
        self.run_cloud_sync_v3_job(ManualSyncAction::Check, cx);
    }
    pub(in crate::features) fn apply_cloud_sync_v3_preview(&mut self, cx: &mut Context<Self>) {
        self.run_cloud_sync_v3_job(ManualSyncAction::Merge, cx);
    }
    pub(in crate::features) fn restore_cloud_sync_preview(&mut self, cx: &mut Context<Self>) {
        if self
            .cloud_sync
            .v4_summary()
            .is_some_and(|summary| summary.can_restore)
        {
            self.run_cloud_sync_v3_job(ManualSyncAction::Restore, cx);
        }
    }
    /// Applies every staged conflict decision in one background job.
    pub(in crate::features) fn resolve_cloud_sync_v3_preview_batch(
        &mut self,
        decisions: Vec<(usize, usize)>,
        cx: &mut Context<Self>,
    ) {
        self.run_cloud_sync_v3_job(ManualSyncAction::Conflicts(decisions), cx);
    }

    fn run_cloud_sync_v3_job(&mut self, action: ManualSyncAction, cx: &mut Context<Self>) {
        let apply = matches!(action, ManualSyncAction::Merge | ManualSyncAction::Restore);
        let restore = matches!(action, ManualSyncAction::Restore);
        let reviewed = !matches!(action, ManualSyncAction::Check);
        let started_at = std::time::Instant::now();
        if self.block_cloud_sync_for_settings_draft(cx) {
            return;
        }
        let replacement = if apply {
            let Some(lease) =
                self.begin_configuration_replacement("settings.syncCloseBeforeApply", cx)
            else {
                self.request_settings_panel_refresh(cx);
                return;
            };
            Some(lease)
        } else {
            None
        };
        if !super::super::uses_causal_sync(self.cloud_sync.settings())
            || self.cloud_sync.settings().selection.is_empty()
            || !self.cloud_sync_form_enabled()
            || super::super::cloud_sync_validation_key(self.cloud_sync.settings()).is_some()
            || (reviewed && !self.cloud_sync.has_preview())
            || !self.begin_cloud_sync_snapshot_job(cx)
        {
            return;
        }
        let previous = if reviewed {
            self.cloud_sync.take_v4_preview()
        } else {
            None
        };
        let generation = self.cloud_sync.start_manual(apply);
        let settings = self.cloud_sync.settings().clone();
        let provider = settings.provider.clone();
        let runtime = self.runtime.clone();
        let store = self.store_blocking_client();
        let control = CloudSyncOperationControl::default();
        let Some(registration) =
            self.cloud_sync
                .operations
                .register("cloud-sync-v4", vec![control.clone()], None)
        else {
            self.cloud_sync.cancel_job_for_shutdown();
            return;
        };
        let worker_control = control.clone();
        let worker_replacement = replacement.clone();
        let replacement_controller = self.desktop_controller.clone();
        let task = self.blocking_jobs.submit_task("cloud-sync-v3", move |_| {
            let _replacement = worker_replacement;
            if let Some(lease) = &_replacement {
                lease.require_refresh();
            }
            let _operation = lock_cloud_sync_operation(&worker_control)?;
            let state = store
                .request_fn(StoreDomain::CloudSync, |store| {
                    store.load_cloud_sync_state()
                })
                .map_err(|_| CloudSyncError::LocalChangedDuringSync)?;
            let options =
                super::jobs::load_cloud_sync_options(&store, &runtime, &settings, &state)?;
            let result = if apply {
                let preview = previous.ok_or(CloudSyncError::LocalChangedDuringSync)?;
                cloud_sync_v4::apply_reviewed(
                    &store,
                    &settings,
                    &options,
                    preview,
                    &worker_control,
                    restore,
                )
                .map(JobResult::Applied)?
            } else if let ManualSyncAction::Conflicts(decisions) = action {
                let mut preview = previous.ok_or(CloudSyncError::LocalChangedDuringSync)?;
                preview.resolve_batch(
                    &store,
                    options.master_password.expose_secret(),
                    &decisions,
                )?;
                JobResult::Preview(Box::new(preview))
            } else {
                let preview =
                    cloud_sync_v4::preview_manual(&store, &settings, &options, &worker_control)?;
                worker_control.checkpoint()?;
                if preview.up_to_date() {
                    super::super::cloud_sync_v4::record_sync(&store);
                    JobResult::UpToDate
                } else {
                    if super::super::uses_selected_sync(&settings) {
                        super::super::cloud_sync_v4::record_check(&store);
                    }
                    JobResult::Preview(Box::new(preview))
                }
            };
            // Publication updates the timestamps in storage. Read them on this
            // worker so applying the result never blocks the GPUI thread.
            let state = store
                .request_fn(StoreDomain::CloudSync, |store| {
                    store.load_cloud_sync_state()
                })
                .unwrap_or(state);
            Ok((result, state))
        });
        cx.spawn(async move |this, cx| {
            let result = await_cloud_sync_job(
                task,
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(300)),
                control,
                |_| {},
            )
            .await;
            let _ = this.update(cx, |this, cx| {
                if registration.shutdown_cancelled(&result) {
                    this.cloud_sync.cancel_job_for_shutdown();
                    cx.notify();
                    return;
                }
                // An accepted Apply still owns its result after the editor closes.
                // A late preview must never repopulate a different draft.
                if !apply && this.cloud_sync.preview_generation() != generation {
                    this.cloud_sync.cancel_job_for_shutdown();
                    this.request_settings_panel_refresh(cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok((JobResult::UpToDate, state)) => {
                        this.cloud_sync.finish_current(state);
                        let entry = nyaterm_core::CloudSyncHistoryEntry::sync(
                            "success",
                            "manual_sync",
                            Some(provider),
                            None,
                            t!("settings.syncUpToDate").to_string(),
                        );
                        this.queue_cloud_sync_history_refresh(Some(entry), cx);
                    }
                    Ok((JobResult::Preview(preview), state)) => {
                        let message = if preview.summary().can_restore {
                            t!("settings.syncRestoreHint")
                        } else if preview.summary().conflicts.is_empty() {
                            t!("settings.syncReview")
                        } else {
                            t!("settings.syncV3PreviewReady")
                        };
                        this.cloud_sync.set_v4_preview(*preview);
                        this.cloud_sync.finish_check(state, message.to_string());
                    }
                    Ok((JobResult::Applied(report), state)) => {
                        this.cloud_sync.finish_report(state, &report);
                        // A finished manual sync must land in the history list;
                        // otherwise the panel tells the user "no conflicts and
                        // no successful sync" while the status bar just said
                        // the apply was verified.
                        let entry = report.history_entry(
                            "manual_sync",
                            Some(provider),
                            Some(started_at.elapsed().as_millis() as u64),
                        );
                        this.queue_cloud_sync_history_refresh(Some(entry), cx);
                        this.refresh_store_from_runtime_and_sync_theme(cx);
                    }
                    Err(error) => {
                        let message = match error {
                            CloudSyncError::LocalChangedDuringSync
                            | CloudSyncError::StaleRemoteRevision => {
                                t!("settings.syncStale").to_string()
                            }
                            _ => error.to_string(),
                        };
                        let entry = nyaterm_core::CloudSyncHistoryEntry::sync(
                            "failed",
                            "manual_sync",
                            Some(provider),
                            None,
                            message.clone(),
                        );
                        this.queue_cloud_sync_history_refresh(Some(entry), cx);
                        this.cloud_sync.fail_job_with_status(message.clone());
                    }
                }
                this.shell.set_status(this.cloud_sync.status().to_string());
                this.request_settings_panel_refresh(cx);
                cx.notify();
            });
            if let Some(lease) = replacement {
                Self::finish_configuration_replacement(lease, replacement_controller, &this, cx);
            }
            drop(registration);
        })
        .detach();
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }
}
