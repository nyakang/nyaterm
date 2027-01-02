use crate::features::{
    NyaTermApp,
    runtime_jobs::{await_blocking_job, await_blocking_result},
    text_inputs::TextInputSetup,
};
use crate::models::{
    ConfigPathPromptKind, ConfigPathPromptResult, SnapshotPasswordPromptKind,
    TranslationSecretDraft,
};
use gpui::{
    AnyElement, Context, FontWeight, KeyDownEvent, PathPromptOptions, SharedString, Window, div,
    prelude::*, rgb,
};
use nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy;
use nyaterm_i18n::t;
use nyaterm_store::{BootstrapSnapshot, LoadBootstrap, PreparedPortableImport, StoreDomain};
use nyaterm_ui::NyaDialogWindowExt;
use std::sync::Arc;

fn snapshot_password_status(kind: SnapshotPasswordPromptKind) -> std::borrow::Cow<'static, str> {
    match kind {
        SnapshotPasswordPromptKind::Export => t!("settings.nyaExportPassword"),
        SnapshotPasswordPromptKind::Import => t!("settings.nyaImportPassword"),
    }
}

fn snapshot_password_prompt_title_key(kind: SnapshotPasswordPromptKind) -> &'static str {
    match kind {
        SnapshotPasswordPromptKind::Export => "runtimePrompt.snapshotExport",
        SnapshotPasswordPromptKind::Import => "runtimePrompt.snapshotImport",
    }
}

impl NyaTermApp {
    pub(in crate::features) fn prompt_encrypted_portable_snapshot_export(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked()
            || self.settings.config_path_prompt_active()
            || window.has_active_nya_dialog(cx)
        {
            self.shell.set_status(t!("settings.backupOrSyncPromptOpen"));
            cx.notify();
            return;
        }
        self.open_snapshot_password_dialog(SnapshotPasswordPromptKind::Export, window, cx);
    }

    /// Whole-profile restore. The import wizard no longer offers it (a `.nya`
    /// picked there only merges records), so nothing calls this today; it stays
    /// for the dedicated entry point and stays covered by the restore tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::features) fn prompt_encrypted_portable_snapshot_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked()
            || self.settings.config_path_prompt_active()
            || window.has_active_nya_dialog(cx)
        {
            self.shell.set_status(t!("settings.backupOrSyncPromptOpen"));
            cx.notify();
            return;
        }
        if self.block_import_for_settings_draft(cx) {
            return;
        }
        if let Some(message) =
            self.configuration_replacement_message("settings.closeActiveSessionBeforeImport", cx)
        {
            self.shell.set_status(message);
            self.retry_configuration_refresh(cx);
            cx.notify();
            return;
        }
        self.prompt_encrypted_portable_snapshot_import_file(window, cx);
    }

    fn open_snapshot_password_dialog(
        &mut self,
        kind: SnapshotPasswordPromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.end_snapshot_dialog();
        if !self.settings.begin_snapshot_password_prompt(kind) {
            self.shell.set_status(t!("settings.backupOrSyncPromptOpen"));
            cx.notify();
            return;
        }

        self.forget_text_inputs("snapshot-password.");
        let field = self.text_input("snapshot-password.value", "", TextInputSetup::masked(), cx);
        self.shell.set_status(snapshot_password_status(kind));
        self.settings
            .set_store_message(t!("settings.nyaAwaitingPassword"));
        let title = t!(snapshot_password_prompt_title_key(kind));
        let generation = self.settings.snapshot_generation();
        let dialog = self.open_cancellable_form_dialog(
            (
                title.to_string(),
                448.,
                t!("runtimePrompt.submit").to_string(),
                |app, _, cx| app.snapshot_password_dialog_content(cx),
                |app, window, cx| app.submit_snapshot_password_prompt(window, cx),
                move |app, cx| {
                    // Release after the exit animation can race a new prompt.
                    if app.settings.snapshot_generation() == generation {
                        app.cancel_snapshot_password_prompt(cx);
                    }
                },
                |app| app.settings.snapshot_validating(),
            ),
            window,
            cx,
        );
        self.settings.track_snapshot_dialog(dialog);
        window.focus(&field.read(cx).focus_handle(), cx);
        cx.notify();
    }

    pub(in crate::features) fn dismiss_snapshot_prompts(&mut self, cx: &mut Context<Self>) {
        if self
            .settings
            .finish_config_path_prompt(ConfigPathPromptKind::EncryptedPortableImport)
            || self.settings.snapshot_password_prompt_active()
        {
            self.settings.end_snapshot_dialog();
            self.forget_text_inputs("snapshot-password.");
            self.settings
                .set_store_message(t!("settings.configPathPickerClosed"));
            self.request_settings_panel_refresh(cx);
            cx.notify();
        }
    }

    fn snapshot_password_dialog_content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(prompt) = self.settings.snapshot_password_prompt() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        if self.settings.snapshot_validating() {
            return div().child(t!("common.loading")).into_any_element();
        }
        let description = t!("runtimePrompt.localSnapshotDescription");
        let password_input = self.text_input_box(
            "snapshot-password.value",
            &prompt.value,
            TextInputSetup::masked(),
            cx,
        );

        div()
            .debug_selector(|| "snapshot-password-dialog-content".to_string())
            .flex()
            .flex_col()
            .gap_3()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_snapshot_password_key_down(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.text))
                    .child(description),
            )
            .child(password_input)
            .when_some(self.settings.snapshot_validation_error(), |el, error| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.danger))
                        .child(error.to_owned()),
                )
            })
            .into_any_element()
    }

    fn submit_snapshot_password_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.snapshot_validating() || self.security.screen_locked() {
            return false;
        }
        let Some(state) = self.settings.take_snapshot_password_prompt() else {
            return true;
        };
        let password: nyaterm_core::SecretString = state.value.trim().to_owned().into();
        if password.is_empty() {
            let message = t!("settings.nyaPasswordRequired").to_string();
            self.settings.restore_snapshot_password_prompt(state.kind);
            self.settings.fail_snapshot_validation(message.clone());
            self.reset_text_input("snapshot-password.value", "", cx);
            let field =
                self.text_input("snapshot-password.value", "", TextInputSetup::masked(), cx);
            window.focus(&field.read(cx).focus_handle(), cx);
            self.shell.set_status(message);
            cx.notify();
            return false;
        }
        self.forget_text_inputs("snapshot-password.");

        match state.kind {
            SnapshotPasswordPromptKind::Export => {
                self.settings.end_snapshot_dialog();
                self.prompt_encrypted_portable_snapshot_export_path(password, cx);
            }
            SnapshotPasswordPromptKind::Import => {
                let Some(path) = self.settings.pending_portable_import_path() else {
                    self.shell.set_status(t!("settings.configPathPickerClosed"));
                    cx.notify();
                    return true;
                };
                self.settings.restore_snapshot_password_prompt(state.kind);
                let task =
                    self.blocking_jobs
                        .submit_task("portable-snapshot-validate", move |token| {
                            PreparedPortableImport::read(path, password, || token.is_cancelled())
                        });
                let Ok(job) = &task else {
                    self.settings
                        .fail_snapshot_validation(t!("settings.nyaImportFailed").to_string());
                    cx.notify();
                    return false;
                };
                let cancel = job.cancellation_handle();
                self.settings.start_snapshot_validation(cancel.clone());
                let origin = window.window_handle();
                cx.spawn(async move |this, cx| {
                    let result = await_blocking_result(task).await;
                    let _ = origin.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |app, cx| {
                            if cancel.is_cancelled() {
                                return;
                            }
                            if app.security.screen_locked()
                                || !app
                                    .settings
                                    .snapshot_dialog()
                                    .is_some_and(|id| id.is_top(window, cx))
                            {
                                app.dismiss_snapshot_prompts(cx);
                                return;
                            }
                            match result {
                                Ok(prepared) => {
                                    app.settings.end_snapshot_dialog();
                                    window.close_nya_dialog(cx);
                                    app.open_portable_import_confirm(prepared, window, cx);
                                }
                                Err(error) => {
                                    app.settings.fail_snapshot_validation(format!(
                                        "{}: {error}",
                                        t!("settings.nyaImportFailed")
                                    ));
                                    let field = app.text_input(
                                        "snapshot-password.value",
                                        "",
                                        TextInputSetup::masked(),
                                        cx,
                                    );
                                    window.focus(&field.read(cx).focus_handle(), cx);
                                }
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
                cx.notify();
                return false;
            }
        }
        true
    }

    fn open_portable_import_confirm(
        &mut self,
        prepared: PreparedPortableImport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prepared = Arc::new(prepared);
        self.open_confirm_dialog_with_cancel(
            (
                t!("savedConnections.restoreBackupConfirmTitle").to_string(),
                format!(
                    "{}\n\n{}",
                    t!("savedConnections.restoreBackupConfirmDesc"),
                    prepared.path().display()
                ),
                t!("savedConnections.restoreBackupConfirmAction").to_string(),
                true,
                move |app, _, cx| {
                    app.start_encrypted_portable_snapshot_import(prepared.clone(), cx)
                },
                move |app, cx| {
                    app.shell.set_status(t!("settings.nyaImportCancelled"));
                    app.settings
                        .set_store_message(t!("settings.configPathPickerClosed"));
                    cx.notify();
                },
            ),
            window,
            cx,
        );
    }

    pub(in crate::features) fn cancel_snapshot_password_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.settings.take_snapshot_password_prompt() else {
            return;
        };
        self.forget_text_inputs("snapshot-password.");
        self.settings.end_snapshot_dialog();
        self.shell.set_status(match state.kind {
            SnapshotPasswordPromptKind::Export => t!("settings.nyaExportCancelled"),
            SnapshotPasswordPromptKind::Import => t!("settings.nyaImportCancelled"),
        });
        self.settings
            .set_store_message(t!("settings.configPathPickerClosed"));
        cx.notify();
    }

    pub(in crate::features) fn handle_snapshot_password_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings.snapshot_password_prompt_active() {
            return false;
        }
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return false;
        }

        match keystroke.key.as_str() {
            "enter" => {
                if self.submit_snapshot_password_prompt(window, cx) {
                    window.close_nya_dialog(cx);
                }
            }
            "escape" => {
                self.cancel_snapshot_password_prompt(cx);
                window.close_nya_dialog(cx);
            }
            _ => return false,
        }
        true
    }

    pub(in crate::features) fn apply_snapshot_password_input(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let restore_status = self
            .settings
            .snapshot_validation_error()
            .is_some_and(|error| self.shell.status() == error);
        let Some(kind) = self.settings.apply_snapshot_password_input(text) else {
            return;
        };
        if restore_status {
            self.shell.set_status(snapshot_password_status(kind));
        }
        cx.notify();
    }

    fn prompt_encrypted_portable_snapshot_export_path(
        &mut self,
        master_password: nyaterm_core::SecretString,
        cx: &mut Context<Self>,
    ) {
        if !self
            .settings
            .begin_config_path_prompt(ConfigPathPromptKind::EncryptedPortableExport)
        {
            self.shell.set_status(t!("settings.configPathPickerOpen"));
            cx.notify();
            return;
        }
        let directory = self.runtime.config_dir().to_path_buf();
        let receiver = cx.prompt_for_new_path(&directory, Some("nyaterm-encrypted.nya"));
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        self.shell
            .set_status(t!("settings.nyaSelectingDestination"));
        self.settings
            .set_store_message(t!("settings.nyaSelectingDestination"));
        self.request_settings_panel_refresh(cx);
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    let _ = this.update(cx, |this, cx| {
                        this.settings
                            .update_store_status(t!("settings.nyaExporting").to_string(), false);
                        this.request_settings_panel_refresh(cx);
                    });
                    tracing::info!(operation = "portable_snapshot_export", "started");
                    let task = scheduler.submit_task("portable-snapshot-export", move |_| {
                        match store.request_fn(StoreDomain::Settings, move |database| {
                            database.export_encrypted_portable_snapshot_from_open_store(
                                &path,
                                "native-local",
                                env!("CARGO_PKG_VERSION"),
                                master_password.expose_secret(),
                            )
                        }) {
                            Ok(info) => ConfigPathPromptResult::Exported(info),
                            Err(error) => ConfigPathPromptResult::Failed(error.to_string()),
                        }
                    });
                    await_blocking_job(task)
                        .await
                        .unwrap_or_else(ConfigPathPromptResult::Failed)
                }
                Ok(Ok(None)) => ConfigPathPromptResult::Cancelled,
                Ok(Err(error)) => ConfigPathPromptResult::Failed(error.to_string()),
                Err(_) => ConfigPathPromptResult::Closed,
            };
            let _ = this.update(cx, |this, cx| {
                this.apply_config_path_prompt_result(
                    ConfigPathPromptKind::EncryptedPortableExport,
                    result,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn prompt_encrypted_portable_snapshot_import_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .settings
            .begin_config_path_prompt(ConfigPathPromptKind::EncryptedPortableImport)
        {
            self.shell.set_status(t!("settings.configPathPickerOpen"));
            cx.notify();
            return;
        }
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("Select encrypted .nya snapshot")),
        };
        let receiver = cx.prompt_for_paths(options);
        let origin = window.window_handle();
        let generation = self.settings.snapshot_generation();
        self.shell.set_status(t!("settings.nyaSelectingSnapshot"));
        self.settings
            .set_store_message(t!("settings.nyaSelectingSnapshot"));
        self.request_settings_panel_refresh(cx);
        cx.spawn(async move |this, cx| {
            let selection = match receiver.await {
                Ok(Ok(paths)) => paths
                    .and_then(|paths| paths.into_iter().next())
                    .ok_or(ConfigPathPromptResult::Cancelled),
                Ok(Err(error)) => Err(ConfigPathPromptResult::Failed(error.to_string())),
                Err(_) => Err(ConfigPathPromptResult::Closed),
            };
            let _ = origin.update(cx, |_, window, cx| {
                let _ = this.update(cx, |app, cx| {
                    let kind = ConfigPathPromptKind::EncryptedPortableImport;
                    if generation != app.settings.snapshot_generation()
                        || !app.settings.finish_config_path_prompt(kind)
                    {
                        return;
                    }
                    match selection {
                        Ok(path)
                            if !app.security.screen_locked()
                                && !window.has_active_nya_dialog(cx) =>
                        {
                            app.open_snapshot_password_dialog(
                                SnapshotPasswordPromptKind::Import,
                                window,
                                cx,
                            );
                            app.settings.set_pending_portable_import_path(path);
                        }
                        Ok(_) => app.apply_config_path_result(
                            kind,
                            ConfigPathPromptResult::Cancelled,
                            cx,
                        ),
                        Err(result) => app.apply_config_path_result(kind, result, cx),
                    }
                    app.request_settings_panel_refresh(cx);
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn start_encrypted_portable_snapshot_import(
        &mut self,
        prepared: Arc<PreparedPortableImport>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.security.screen_locked() || self.block_import_for_settings_draft(cx) {
            return false;
        }
        let Some(replacement) =
            self.begin_configuration_replacement("settings.closeActiveSessionBeforeImport", cx)
        else {
            return false;
        };
        let Some(registration) =
            self.cloud_sync
                .operations
                .register("portable-snapshot-import", vec![], None)
        else {
            self.shell
                .set_status(t!("settings.configurationReplacementInProgress"));
            cx.notify();
            return false;
        };
        replacement.begin_backup_layout_restore(self.workspace_id);
        let worker_replacement = replacement.clone();
        let replacement_controller = self.desktop_controller.clone();
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        self.settings
            .update_store_status(t!("settings.nyaImporting").to_string(), false);
        self.request_settings_panel_refresh(cx);
        tracing::info!(operation = "portable_snapshot_import", "started");
        let task = scheduler.submit_task("portable-snapshot-import", move |_| {
            worker_replacement.require_refresh();
            match store.request_mutation_fn(StoreDomain::Settings, move |database| {
                let info = database.apply_prepared_portable_import(&prepared)?;
                worker_replacement.backup_layout_imported(
                    database.load_app_settings_summary()?,
                    database.load_workspace_restore_manifest()?,
                );
                Ok(info)
            }) {
                Ok(info) => ConfigPathPromptResult::Imported(info),
                Err(error) => ConfigPathPromptResult::Failed(error.to_string()),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task)
                .await
                .unwrap_or_else(ConfigPathPromptResult::Failed);
            let _ = this.update(cx, |this, cx| {
                this.apply_config_path_result(
                    ConfigPathPromptKind::EncryptedPortableImport,
                    result,
                    cx,
                );
                cx.notify();
            });
            Self::finish_configuration_replacement(replacement, replacement_controller, &this, cx);
            drop(registration);
        })
        .detach();
        cx.notify();
        true
    }

    fn apply_config_path_prompt_result(
        &mut self,
        kind: ConfigPathPromptKind,
        result: ConfigPathPromptResult,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.finish_config_path_prompt(kind) {
            return;
        }
        self.apply_config_path_result(kind, result, cx);
    }

    fn apply_config_path_result(
        &mut self,
        kind: ConfigPathPromptKind,
        result: ConfigPathPromptResult,
        cx: &mut Context<Self>,
    ) {
        match result {
            ConfigPathPromptResult::Exported(info) => {
                tracing::info!(
                    operation = "portable_snapshot_export",
                    bytes = info.bytes,
                    "completed"
                );
                let message = t!("settings.nyaExportedCount", count = info.bytes).to_string();
                self.settings.replace_store_status(
                    info.database_path.display().to_string(),
                    message,
                    true,
                );
                self.shell.set_status(t!(
                    "settings.nyaExportedTo",
                    path = info.backup_path.display().to_string()
                ));
            }
            ConfigPathPromptResult::Imported(info) => {
                tracing::info!(
                    operation = "portable_snapshot_import",
                    bytes = info.bytes,
                    safety_backup = info.safety_backup_path.is_some(),
                    "completed"
                );
                let safety = info
                    .safety_backup_path
                    .as_ref()
                    .map(|path| {
                        format!(
                            "; {}",
                            t!(
                                "settings.nyaPreviousDbSavedTo",
                                path = path.display().to_string()
                            )
                        )
                    })
                    .unwrap_or_default();
                let message = format!(
                    "{}{}",
                    t!("settings.nyaImportedCount", count = info.bytes),
                    safety
                );
                self.refresh_store_after_portable_import(message, cx);
                self.shell.set_status(t!(
                    "settings.nyaImportedFrom",
                    path = info.backup_path.display().to_string()
                ));
            }
            ConfigPathPromptResult::Cancelled => {
                tracing::info!(operation = ?kind, "portable snapshot picker cancelled");
                self.shell.set_status(match kind {
                    ConfigPathPromptKind::EncryptedPortableExport => {
                        t!("settings.nyaExportCancelled")
                    }
                    ConfigPathPromptKind::EncryptedPortableImport => {
                        t!("settings.nyaImportCancelled")
                    }
                });
                self.settings
                    .set_store_message(t!("settings.configPathPickerClosed"));
            }
            ConfigPathPromptResult::Failed(error) => {
                tracing::warn!(operation = ?kind, error = %error, "portable snapshot operation failed");
                self.shell.set_status(match kind {
                    ConfigPathPromptKind::EncryptedPortableExport => {
                        format!("{}: {error}", t!("settings.nyaExportFailed"))
                    }
                    ConfigPathPromptKind::EncryptedPortableImport => {
                        format!("{}: {error}", t!("settings.nyaImportFailed"))
                    }
                });
                self.settings
                    .update_store_status(self.shell.status().to_string(), false);
            }
            ConfigPathPromptResult::Closed => {
                tracing::warn!(operation = ?kind, "portable snapshot picker closed");
                self.shell.set_status(t!("settings.configPathPickerClosed"));
                self.settings
                    .set_store_message(t!("settings.configPathPickerClosed"));
            }
        }
        self.request_settings_panel_refresh(cx);
    }

    fn refresh_store_after_portable_import(
        &mut self,
        success_message: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .cloud_sync
            .operations
            .replacement_gate()
            .block_reason()
            .is_some()
        {
            self.settings.update_store_status(success_message, true);
            self.request_settings_panel_refresh(cx);
            return;
        }
        self.submit_store_request(
            0,
            LoadBootstrap,
            move |this, event, cx| match event.outcome {
                Ok(snapshot) => {
                    this.apply_store_refresh(snapshot.clone(), cx);
                    this.replace_shared_snapshot(
                        snapshot,
                        crate::app_shell::SharedStateDomain::All,
                        cx,
                    );
                    this.rebase_open_settings_draft(cx);
                    this.settings.update_store_status(success_message, true);
                    this.request_settings_panel_refresh(cx);
                    cx.notify();
                }
                Err(error) => {
                    let message = format!("store refresh after import failed: {error}");
                    tracing::warn!(error = %error, "portable snapshot import refresh failed");
                    this.settings.update_store_status(message.clone(), false);
                    this.shell.set_status(message);
                    this.request_settings_panel_refresh(cx);
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Reload the whole store after a pull or import.
    ///
    /// Rebases an untouched settings draft onto the refreshed values so the
    /// panel does not read the pull as an unsaved edit; edited drafts keep the
    /// normal conflict path.
    pub(in crate::features) fn refresh_store_from_runtime_and_sync_theme(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.refresh_store_from_runtime_and_sync_theme_then(|_, _| {}, cx);
    }

    pub(in crate::features) fn refresh_store_from_runtime_and_sync_theme_then(
        &mut self,
        on_refresh: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self
            .cloud_sync
            .operations
            .replacement_gate()
            .block_reason()
            .is_some()
        {
            return;
        }
        let registration = self
            .cloud_sync
            .operations
            .followup("cloud-sync-store-refresh");
        self.submit_store_request(
            0,
            LoadBootstrap,
            move |this, event, cx| {
                match event.outcome {
                    Ok(snapshot) => {
                        // Capture draft cleanliness before the baseline is replaced.
                        let rebase_draft =
                            this.settings.has_settings_draft() && !this.settings_draft_dirty();
                        this.apply_store_refresh(snapshot.clone(), cx);
                        this.replace_shared_snapshot(
                            snapshot,
                            crate::app_shell::SharedStateDomain::All,
                            cx,
                        );
                        if rebase_draft {
                            this.rebase_open_settings_draft(cx);
                        }
                        on_refresh(this, cx);
                        cx.notify();
                    }
                    Err(error) => {
                        let message = format!("store refresh failed: {error}");
                        this.settings.update_store_status(message.clone(), false);
                        this.shell.set_status(message);
                        cx.notify();
                    }
                }
                drop(registration);
            },
            cx,
        );
    }

    pub(super) fn apply_store_refresh(
        &mut self,
        snapshot: BootstrapSnapshot,
        cx: &mut Context<Self>,
    ) {
        let mut shared_settings = snapshot.settings;
        super::settings_runtime::draft::copy_workspace_state(
            &mut shared_settings,
            self.settings.summary(),
        );
        self.update_custom_icons(snapshot.custom_icons, cx);
        self.connection_state
            .replace_loaded(snapshot.connections, snapshot.connection_groups);
        if self.transfer.preview_has_workspace() {
            cx.emit(crate::features::transfers::preview::PreviewChanged);
        }
        self.security.replace_catalog(
            snapshot.ssh_keys,
            snapshot.otp_entries,
            snapshot.saved_passwords,
            snapshot.saved_credentials,
        );
        self.tunnel_state.replace_loaded_catalog(
            snapshot.tunnels,
            snapshot.tunnel_groups,
            snapshot.proxies,
            snapshot.proxy_groups,
        );
        self.commands.replace_loaded(
            snapshot.quick_commands,
            snapshot.quick_command_categories,
            snapshot.command_history,
        );
        self.replace_terminal_macro_catalog(snapshot.terminal_macros);
        self.settings
            .replace_keyword_config(snapshot.keyword_highlights);
        self.apply_gpui_settings(shared_settings, cx);
        self.translation.replace_settings(
            snapshot.translation_settings,
            TranslationSecretDraft::default(),
        );
        self.recording
            .set_memory_limit(self.settings.summary().recording_memory_limit_bytes as usize);
        self.ai.replace_settings_config(snapshot.ai_settings, true);
        self.schedule_http_mcp(false, cx);
        self.sync_ai_drafts_from_active_profile();
        self.settings.rebase_master_password();
        self.cloud_sync
            .replace_loaded(snapshot.cloud_sync_settings, snapshot.cloud_sync_state);
        self.monitoring
            .replace_document(snapshot.monitoring_dashboards, cx);
        self.transfer
            .set_duplicate_policy(SftpDuplicatePolicy::from_legacy_value(
                &self.settings.summary().transfer_duplicate_strategy,
            ));
        self.settings.replace_store_status(
            snapshot.database_path.display().to_string(),
            t!("settings.redbStoreOnline").to_string(),
            true,
        );
        // Notes are not part of BootstrapSnapshot because their Markdown bodies
        // are loaded on demand. A backup import or cloud pull may have replaced
        // the entire catalog, so refresh its lightweight tree explicitly.
        self.refresh_notes(cx);
        // The snapshot also replaced the shared proxy catalog and every
        // connection's network settings. An embedded page's relay is bound to
        // the route it was started with, so re-resolve open tabs against the
        // new catalog instead of leaving them on a stale (or now-deleted) one.
        self.refresh_browser_proxy_tabs(cx);
        self.request_settings_panel_refresh(cx);
    }

    pub(crate) fn apply_shared_state(
        &mut self,
        snapshot: BootstrapSnapshot,
        event: crate::app_shell::SharedStateEvent,
        cx: &mut Context<Self>,
    ) {
        use crate::app_shell::SharedStateDomain;

        if let Some(mut draft) = self.settings.settings_draft_snapshot().cloned() {
            self.cloud_sync.rebase_credential_rotation(
                &mut draft.cloud_sync_settings,
                &snapshot.cloud_sync_settings,
            );
            self.settings.set_settings_draft_snapshot(draft);
        }
        let has_clean_settings_draft =
            self.settings.has_settings_draft() && !self.settings_draft_dirty();
        let settings_blocked = self.settings_draft_dirty()
            && matches!(
                event.domain,
                SharedStateDomain::Settings
                    | SharedStateDomain::Ai
                    | SharedStateDomain::Translation
                    | SharedStateDomain::CloudSync
                    | SharedStateDomain::All
            );
        if settings_blocked {
            self.shell.set_status(format!(
                "shared settings changed at revision {}; reload before applying",
                event.revision
            ));
        }

        if matches!(
            event.domain,
            SharedStateDomain::Connections | SharedStateDomain::All
        ) {
            self.update_custom_icons(snapshot.custom_icons.clone(), cx);
            self.connection_state.replace_loaded(
                snapshot.connections.clone(),
                snapshot.connection_groups.clone(),
            );
            self.networktools.sync_connection_labels(cx);
            if self.transfer.preview_has_workspace() {
                cx.emit(crate::features::transfers::preview::PreviewChanged);
            }
            self.start_workspace
                .sync_group_options(&snapshot.connection_groups, cx);
        }
        if matches!(
            event.domain,
            SharedStateDomain::Security | SharedStateDomain::All
        ) {
            self.security.replace_catalog(
                snapshot.ssh_keys.clone(),
                snapshot.otp_entries.clone(),
                snapshot.saved_passwords.clone(),
                snapshot.saved_credentials.clone(),
            );
        }
        if matches!(
            event.domain,
            SharedStateDomain::Tunnels | SharedStateDomain::All
        ) {
            self.tunnel_state.replace_loaded_catalog(
                snapshot.tunnels.clone(),
                snapshot.tunnel_groups.clone(),
                snapshot.proxies.clone(),
                snapshot.proxy_groups.clone(),
            );
        }
        if matches!(
            event.domain,
            SharedStateDomain::Commands | SharedStateDomain::All
        ) {
            self.commands.replace_loaded(
                snapshot.quick_commands.clone(),
                snapshot.quick_command_categories.clone(),
                snapshot.command_history.clone(),
            );
            self.replace_terminal_macro_catalog(snapshot.terminal_macros.clone());
        }
        if !settings_blocked
            && matches!(
                event.domain,
                SharedStateDomain::Settings | SharedStateDomain::All
            )
        {
            let mut settings = snapshot.settings.clone();
            // Apply publishes a shared refresh too; it must not replace layout
            // that is still local or waiting for the workspace debounce.
            super::settings_runtime::draft::copy_workspace_state(
                &mut settings,
                self.settings.summary(),
            );
            self.settings
                .replace_keyword_config(snapshot.keyword_highlights.clone());
            self.monitoring
                .replace_document(snapshot.monitoring_dashboards.clone(), cx);
            self.apply_gpui_settings(settings, cx);
            self.recording
                .set_memory_limit(self.settings.summary().recording_memory_limit_bytes as usize);
            self.transfer
                .set_duplicate_policy(SftpDuplicatePolicy::from_legacy_value(
                    &self.settings.summary().transfer_duplicate_strategy,
                ));
        }
        if matches!(
            event.domain,
            SharedStateDomain::Commands | SharedStateDomain::All
        ) {
            self.sync_quick_command_selected_category(cx);
        }
        if !settings_blocked
            && matches!(event.domain, SharedStateDomain::Ai | SharedStateDomain::All)
        {
            let previous_mcp = self.http_mcp_settings();
            self.ai.replace_settings_config(snapshot.ai_settings, true);
            self.reconcile_mcp_after_shared_settings(&previous_mcp, cx);
            self.sync_ai_drafts_from_active_profile();
        }
        if !settings_blocked
            && matches!(
                event.domain,
                SharedStateDomain::Translation | SharedStateDomain::All
            )
        {
            self.translation.replace_settings(
                snapshot.translation_settings,
                TranslationSecretDraft::default(),
            );
        }
        if !settings_blocked
            && matches!(
                event.domain,
                SharedStateDomain::CloudSync | SharedStateDomain::All
            )
        {
            self.cloud_sync
                .replace_loaded(snapshot.cloud_sync_settings, snapshot.cloud_sync_state);
        }
        if has_clean_settings_draft
            && matches!(
                event.domain,
                SharedStateDomain::Settings
                    | SharedStateDomain::Ai
                    | SharedStateDomain::Translation
                    | SharedStateDomain::CloudSync
                    | SharedStateDomain::All
            )
        {
            self.rebase_open_settings_draft(cx);
        }
        // Connections, the shared proxy catalog and the vault are replaced
        // above without going through `apply_loaded_sessions`. Another window,
        // a backup import or a cloud pull can therefore change an open page's
        // route here, so re-resolve browser tabs against the new catalogs.
        // An unchanged fingerprint makes this a no-op.
        if matches!(
            event.domain,
            SharedStateDomain::Connections
                | SharedStateDomain::Security
                | SharedStateDomain::Tunnels
                | SharedStateDomain::All
        ) {
            self.refresh_browser_proxy_tabs(cx);
        }
        self.flush_connection_panel_snapshot(cx);
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SnapshotPasswordPromptKind;
    use crate::test_support::TestConfigDir;
    use gpui::{AppContext as _, IntoElement, Render, Styled as _, TestAppContext, div};
    use std::path::PathBuf;

    struct Host;

    impl Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div().size_full()
        }
    }

    #[test]
    fn portable_import_selects_the_file_before_asking_for_a_password() {
        let dir = TestConfigDir::new("nyaterm-portable-import-order");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
        cx.update(nyaterm_ui::init_components);
        let fixture = cx.new(|_| Host);
        let (_, ref mut cx) =
            cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.prompt_encrypted_portable_snapshot_import(window, cx);
                assert!(app.settings.config_path_prompt_active());
                assert!(!app.settings.snapshot_password_prompt_active());
                assert!(app.settings.pending_portable_import_path().is_none());
            });
        });

        let path = PathBuf::from("C:/backups/config.nya");
        cx.platform().simulate_path_prompt_response(|options| {
            assert!(options.files);
            assert!(!options.directories);
            assert!(!options.multiple);
            Some(vec![path.clone()])
        });
        cx.run_until_parked();

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert!(!app.settings.config_path_prompt_active());
                assert!(app.settings.snapshot_password_prompt_active());
                assert_eq!(app.settings.pending_portable_import_path(), Some(path));
                app.prompt_encrypted_portable_snapshot_import(window, cx);
                assert!(!app.settings.config_path_prompt_active());
                assert!(app.settings.snapshot_password_prompt_active());
                app.cancel_snapshot_password_prompt(cx);
                assert!(!app.settings.snapshot_password_prompt_active());
                assert!(app.settings.pending_portable_import_path().is_none());
            });
        });
    }

    fn lock_during_import(before_selection: bool) {
        use nyaterm_ui::NyaDialogWindowExt as _;
        let dir = TestConfigDir::new("nyaterm-import-lock");
        let mut cx = TestAppContext::single();
        cx.update(|cx| cx.set_reduce_motion(true));
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
        cx.update(nyaterm_ui::init_components);
        let fixture = cx.new(|_| Host);
        let (_, ref mut cx) =
            cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.prompt_encrypted_portable_snapshot_import(window, cx);
                assert!(app.settings.config_path_prompt_active());
                if before_selection {
                    app.apply_shared_screen_lock(true, window, cx);
                }
            });
        });
        cx.platform()
            .simulate_path_prompt_response(|_| Some(vec![PathBuf::from("backup.nya")]));
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if before_selection {
                    assert!(app.security.screen_locked());
                    assert!(
                        !window.has_active_nya_dialog(cx),
                        "picker opened dialog while locked"
                    );
                    return;
                }
                assert!(app.settings.snapshot_password_prompt_active());
                app.apply_shared_screen_lock(true, window, cx);
                app.apply_shared_screen_lock(false, window, cx);
                assert!(!window.has_active_nya_dialog(cx));
                app.prompt_encrypted_portable_snapshot_import(window, cx);
                assert!(!app.settings.snapshot_password_prompt_active());
                assert!(app.settings.pending_portable_import_path().is_none());
                assert!(app.settings.config_path_prompt_active());
            });
        });
    }

    #[test]
    fn empty_snapshot_password_keeps_import_dialog_and_file() {
        check_empty_snapshot_password(SnapshotPasswordPromptKind::Import);
    }

    #[test]
    fn empty_snapshot_password_keeps_export_dialog() {
        check_empty_snapshot_password(SnapshotPasswordPromptKind::Export);
    }

    fn check_empty_snapshot_password(kind: SnapshotPasswordPromptKind) {
        use nyaterm_ui::NyaDialogWindowExt as _;

        let dir = TestConfigDir::new("nyaterm-empty-snapshot-password");
        let mut cx = TestAppContext::single();
        cx.update(|cx| cx.set_reduce_motion(true));
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
        cx.update(nyaterm_ui::init_components);
        let fixture = cx.new(|_| Host);
        let (_, ref mut cx) =
            cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture, window, cx));
        let path =
            (kind == SnapshotPasswordPromptKind::Import).then(|| dir.path().join("backup.nya"));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| match kind {
                SnapshotPasswordPromptKind::Import => {
                    app.prompt_encrypted_portable_snapshot_import(window, cx)
                }
                SnapshotPasswordPromptKind::Export => {
                    app.prompt_encrypted_portable_snapshot_export(window, cx)
                }
            });
        });
        if let Some(path) = &path {
            cx.platform()
                .simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        }
        cx.run_until_parked_with_frame();
        let prompt = app.read_with(cx, |app, _| app.shell.status().into_owned());
        let field = app.read_with(cx, |app, _| {
            app.existing_text_input("snapshot-password.value").unwrap()
        });
        let check_error = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked_with_frame();
            cx.update(|window, cx| {
                assert!(window.has_active_nya_dialog(cx));
                let app = app.read(cx);
                assert!(app.settings.snapshot_password_prompt_active());
                assert!(!app.settings.snapshot_validating());
                assert_eq!(app.settings.pending_portable_import_path(), path);
                let required = nyaterm_i18n::t!("settings.nyaPasswordRequired");
                assert_eq!(
                    app.settings.snapshot_validation_error(),
                    Some(required.as_ref())
                );
                assert_eq!(app.shell.status(), required);
                assert!(field.read(cx).component_focus_handle(cx).is_focused(window));
                assert!(field.read(cx).value(cx).is_empty());
            });
        };

        cx.simulate_keystrokes("enter");
        check_error(cx);
        cx.simulate_input("   ");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.settings.snapshot_validation_error(), None);
            assert_eq!(app.shell.status(), prompt);
        });

        let submit = cx.debug_bounds("nya-dialog-action-button").unwrap();
        cx.simulate_click(submit.center(), gpui::Modifiers::default());
        check_error(cx);
        app.update(cx, |app, _| app.shell.set_status("newer status"));
        cx.simulate_input("fixture");
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.settings.snapshot_validation_error(), None);
            assert_eq!(app.settings.pending_portable_import_path(), path);
            assert_eq!(app.shell.status(), "newer status");
        });
    }

    #[test]
    fn validation_retries_same_file_then_opens_confirmation() {
        use nyaterm_ui::NyaDialogWindowExt as _;
        use std::time::{Duration, Instant};

        let dir = TestConfigDir::new("nyaterm-import-retry");
        let mut cx = TestAppContext::single();
        cx.update(|cx| cx.set_reduce_motion(true));
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
        cx.update(nyaterm_ui::init_components);
        let fixture = cx.new(|_| Host);
        let (_, ref mut cx) =
            cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
        let path = dir.path().join("backup.nya");
        let mut snapshot = nyaterm_core::RawPortableSnapshot::backup("test", "1");
        snapshot.recalculate_hash().unwrap();
        let bytes =
            nyaterm_store::encode_encrypted_raw_portable_snapshot(&snapshot, "fixture").unwrap();
        std::fs::write(&path, bytes).unwrap();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.prompt_encrypted_portable_snapshot_import(window, cx)
            });
        });
        cx.platform()
            .simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        for password in ["wrong", "fixture"] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    assert_eq!(
                        app.settings.pending_portable_import_path(),
                        Some(path.clone())
                    );
                    app.apply_snapshot_password_input(password.to_owned(), cx);
                    assert!(!app.submit_snapshot_password_prompt(window, cx));
                    assert!(app.settings.snapshot_validating());
                });
            });
            let deadline = Instant::now() + Duration::from_secs(60);
            while cx.update(|_, cx| app.read(cx).settings.snapshot_validating()) {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
                cx.run_until_parked();
            }
            cx.update(|window, cx| {
                assert!(window.has_active_nya_dialog(cx));
                let settings = &app.read(cx).settings;
                if password == "wrong" {
                    assert!(settings.snapshot_validation_error().is_some());
                    assert!(
                        settings
                            .snapshot_password_prompt()
                            .unwrap()
                            .value
                            .is_empty()
                    );
                } else {
                    assert!(!settings.snapshot_password_prompt_active());
                    assert!(settings.pending_portable_import_path().is_none());
                }
            });
        }
    }

    #[test]
    fn locked_picker_result_cannot_open_a_password_dialog() {
        lock_during_import(true);
    }

    #[test]
    fn locking_password_dialog_allows_fresh_import_after_unlock() {
        lock_during_import(false);
    }
}
