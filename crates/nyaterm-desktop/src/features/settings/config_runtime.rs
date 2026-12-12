use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};
use crate::models::{
    ConfigPathPromptKind, ConfigPathPromptResult, SnapshotPasswordPromptKind,
    TranslationSecretDraft,
};
use gpui::{
    AnyElement, Context, FontWeight, KeyDownEvent, PathPromptOptions, SharedString, Window, div,
    prelude::*, rgb,
};
use nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy;
use nyaterm_store::{BootstrapSnapshot, LoadBootstrap, StoreDomain};
use nyaterm_ui::NyaDialogWindowExt;
use rust_i18n::t;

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
        self.open_snapshot_password_dialog(SnapshotPasswordPromptKind::Export, None, window, cx);
    }

    pub(in crate::features) fn prompt_encrypted_portable_snapshot_export_for_group(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_snapshot_password_dialog(
            SnapshotPasswordPromptKind::Export,
            Some(group_id),
            window,
            cx,
        );
    }

    pub(in crate::features) fn prompt_encrypted_portable_snapshot_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.open_confirm_dialog(
            (
                t!("savedConnections.restoreBackupConfirmTitle").to_string(),
                t!("savedConnections.restoreBackupConfirmDesc").to_string(),
                t!("savedConnections.restoreBackupConfirmAction").to_string(),
                true,
                |_app: &mut NyaTermApp, window: &mut Window, cx: &mut Context<NyaTermApp>| {
                    let app = cx.weak_entity();
                    let window = window.window_handle();
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, cx| {
                            let _ = app.update(cx, |app, cx| {
                                app.open_snapshot_password_dialog(
                                    SnapshotPasswordPromptKind::Import,
                                    None,
                                    window,
                                    cx,
                                );
                            });
                        });
                    });
                    true
                },
            ),
            window,
            cx,
        );
    }

    fn open_snapshot_password_dialog(
        &mut self,
        kind: SnapshotPasswordPromptKind,
        export_group_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_stale_local_snapshot_password_prompt(cx);
        if !self
            .settings
            .begin_snapshot_password_prompt(kind, export_group_id)
        {
            self.shell.set_status(t!("settings.backupOrSyncPromptOpen"));
            cx.notify();
            return;
        }

        self.forget_text_inputs("snapshot-password.");
        let field = self.text_input("snapshot-password.value", "", TextInputSetup::masked(), cx);
        self.shell.set_status(match kind {
            SnapshotPasswordPromptKind::Export => t!("settings.nyaExportPassword"),
            SnapshotPasswordPromptKind::Import => t!("settings.nyaImportPassword"),
        });
        self.settings
            .set_store_message(t!("settings.nyaAwaitingMasterPassword"));
        let title = t!(snapshot_password_prompt_title_key(kind));
        self.open_form_dialog(
            (
                title.to_string(),
                448.,
                t!("runtimePrompt.submit").to_string(),
                |app, _, cx| app.snapshot_password_dialog_content(cx),
                |app, _, cx| app.submit_snapshot_password_prompt(cx),
                |app, cx| app.cancel_snapshot_password_prompt(cx),
            ),
            window,
            cx,
        );
        window.focus(&field.read(cx).focus_handle(), cx);
        cx.notify();
    }

    fn clear_stale_local_snapshot_password_prompt(&mut self, cx: &mut Context<Self>) {
        if self.settings.take_snapshot_password_prompt().is_some() {
            self.forget_text_inputs("snapshot-password.");
            self.settings.set_store_message("config picker cancelled");
            cx.notify();
        }
    }

    fn snapshot_password_dialog_content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(prompt) = self.settings.snapshot_password_prompt() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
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
            .into_any_element()
    }

    fn submit_snapshot_password_prompt(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.settings.take_snapshot_password_prompt() else {
            return true;
        };
        let password: nyaterm_core::SecretString = state.value.trim().to_owned().into();
        if password.is_empty() {
            self.settings.restore_snapshot_password_prompt(state);
            self.reset_text_input("snapshot-password.value", "", cx);
            self.shell
                .set_status(t!("settings.nyaMasterPasswordRequired"));
            cx.notify();
            return false;
        }
        self.forget_text_inputs("snapshot-password.");

        match state.kind {
            SnapshotPasswordPromptKind::Export => {
                self.prompt_encrypted_portable_snapshot_export_path(
                    password,
                    state.export_group_id,
                    cx,
                );
            }
            SnapshotPasswordPromptKind::Import => {
                self.prompt_encrypted_portable_snapshot_import_path(password, cx);
            }
        }
        true
    }

    pub(in crate::features) fn cancel_snapshot_password_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.settings.take_snapshot_password_prompt() else {
            return;
        };
        self.forget_text_inputs("snapshot-password.");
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
                if self.submit_snapshot_password_prompt(cx) {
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
        if !self.settings.apply_snapshot_password_input(text) {
            return;
        }

        cx.notify();
    }

    fn prompt_encrypted_portable_snapshot_export_path(
        &mut self,
        master_password: nyaterm_core::SecretString,
        group_id: Option<String>,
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
                    let group_id_opt = group_id.clone();
                    let task = scheduler.submit_task("portable-snapshot-export", move |_| {
                        match store.request_fn(StoreDomain::Settings, move |database| {
                            if let Some(ref gid) = group_id_opt {
                                database
                                    .export_encrypted_portable_snapshot_for_group_from_open_store(
                                        &path,
                                        "native-local",
                                        env!("CARGO_PKG_VERSION"),
                                        master_password.expose_secret(),
                                        gid,
                                    )
                            } else {
                                database.export_encrypted_portable_snapshot_from_open_store(
                                    &path,
                                    "native-local",
                                    env!("CARGO_PKG_VERSION"),
                                    master_password.expose_secret(),
                                )
                            }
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

    fn prompt_encrypted_portable_snapshot_import_path(
        &mut self,
        master_password: nyaterm_core::SecretString,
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
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        self.shell.set_status(t!("settings.nyaSelectingSnapshot"));
        self.settings
            .set_store_message(t!("settings.nyaSelectingSnapshot"));
        self.request_settings_panel_refresh(cx);
        let replacement_controller = self.desktop_controller.clone();
        cx.spawn(async move |this, cx| {
            let mut replacement = None;
            let mut registration = None;
            let result = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => {
                        replacement = this
                            .update(cx, |this, cx| {
                                if this.block_import_for_settings_draft(cx) {
                                    return None;
                                }
                                let lease = this.begin_configuration_replacement(
                                    "settings.closeActiveSessionBeforeImport",
                                    cx,
                                )?;
                                registration = this.cloud_sync.operations.register(
                                    "portable-snapshot-import",
                                    vec![],
                                    None,
                                );
                                registration.as_ref()?;
                                lease.begin_backup_layout_restore(this.workspace_id);
                                Some(lease)
                            })
                            .ok()
                            .flatten();
                        let Some(worker_replacement) = replacement.clone() else {
                            let _ = this.update(cx, |this, cx| {
                                this.settings.finish_config_path_prompt(
                                    ConfigPathPromptKind::EncryptedPortableImport,
                                );
                                this.request_settings_panel_refresh(cx);
                            });
                            return;
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.settings.update_store_status(
                                t!("settings.nyaImporting").to_string(),
                                false,
                            );
                            this.request_settings_panel_refresh(cx);
                        });
                        tracing::info!(operation = "portable_snapshot_import", "started");
                        let task = scheduler.submit_task("portable-snapshot-import", move |_| {
                            worker_replacement.require_refresh();
                            match store.request_mutation_fn(
                                StoreDomain::Settings,
                                move |database| {
                                    let info = database
                                        .import_encrypted_portable_snapshot_into_open_store(
                                            &path,
                                            master_password.expose_secret(),
                                        )?;
                                    worker_replacement.backup_layout_imported(
                                        database.load_app_settings_summary()?,
                                        database.load_workspace_restore_manifest()?,
                                    );
                                    Ok(info)
                                },
                            ) {
                                Ok(info) => ConfigPathPromptResult::Imported(info),
                                Err(error) => ConfigPathPromptResult::Failed(error.to_string()),
                            }
                        });
                        await_blocking_job(task)
                            .await
                            .unwrap_or_else(ConfigPathPromptResult::Failed)
                    }
                    None => ConfigPathPromptResult::Cancelled,
                },
                Ok(Ok(None)) => ConfigPathPromptResult::Cancelled,
                Ok(Err(error)) => ConfigPathPromptResult::Failed(error.to_string()),
                Err(_) => ConfigPathPromptResult::Closed,
            };
            let _ = this.update(cx, |this, cx| {
                this.apply_config_path_prompt_result(
                    ConfigPathPromptKind::EncryptedPortableImport,
                    result,
                    cx,
                );
                cx.notify();
            });
            if let Some(lease) = replacement {
                Self::finish_configuration_replacement(lease, replacement_controller, &this, cx);
            }
            drop(registration);
        })
        .detach();
        cx.notify();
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
