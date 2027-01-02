use super::merge::copy_settings_shell_state;
use super::merge::{merge_workspace_draft, settings_apply_matches};
use crate::features::NyaTermApp;
use crate::models::TranslationSecretDraft;
use gpui::Context;
use nyaterm_files::sftp_transfer_types::SftpDuplicatePolicy;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;

type QuakeChange = (
    std::rc::Rc<()>,
    Option<crate::platform::global_shortcut::Registration>,
);

impl NyaTermApp {
    pub(in crate::features) fn apply_settings_draft(
        &mut self,
        close_after_apply: bool,
        cx: &mut Context<Self>,
    ) {
        let value = &self.settings.summary().quake_mode_hotkey;
        if let Some(base) = self.settings.settings_draft_snapshot()
            && base.settings.quake_mode_hotkey != *value
            && self.pending_settings_validation_error().is_none()
            && !self.settings.theme_designer().dirty()
        {
            let Some(change) = self.settings.begin_quake_change() else {
                return;
            };
            let value = self.settings.summary().quake_mode_hotkey.clone();
            if value.is_empty() {
                self.apply_with_quake_change(close_after_apply, Some((change, None)), cx);
                return;
            }
            let task = crate::platform::global_shortcut::reserve(value.clone(), cx);
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |app, cx| {
                    if !app.settings.is_current_quake_change(&change)
                        || app.settings.summary().quake_mode_hotkey != value
                    {
                        return;
                    }
                    match result {
                        Ok(key) => app.apply_with_quake_change(
                            close_after_apply,
                            Some((change, Some(key))),
                            cx,
                        ),
                        Err(error) => {
                            app.settings.restore_quake_hotkey();
                            app.report_quake_error(error, cx);
                        }
                    }
                });
            })
            .detach();
            return;
        }
        self.apply_with_quake_change(close_after_apply, None, cx);
    }

    fn apply_with_quake_change(
        &mut self,
        close_after_apply: bool,
        quake: Option<QuakeChange>,
        cx: &mut Context<Self>,
    ) {
        // A login-startup change is a platform side effect. Complete it before
        // committing the draft so a registry failure leaves both the draft and
        // persisted preference unchanged.
        let launch_at_login_changed = self.settings.settings_draft_snapshot().is_some_and(|base| {
            base.settings.launch_at_login != self.settings.summary().launch_at_login
        });
        if launch_at_login_changed && crate::platform::launch_at_login_supported() {
            // Preserve the normal validation and theme-designer flows before
            // starting the platform operation.
            let validation_blocked =
                self.settings_draft_dirty() && self.pending_settings_validation_error().is_some();
            if validation_blocked || self.settings.theme_designer().dirty() {
                self.apply_settings_draft_without_launch_preflight(close_after_apply, quake, cx);
                return;
            }
            let enabled = self.settings.summary().launch_at_login;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::platform::set_launch_at_login(enabled) })
                    .await;
                let _ = this.update(cx, |app, cx| match result {
                    Ok(()) => app.apply_settings_draft_without_launch_preflight(
                        close_after_apply,
                        quake,
                        cx,
                    ),
                    Err(error) => {
                        let message =
                            t!("settings.launchAtLoginFailed", error = error.as_str()).to_string();
                        app.settings.update_store_status(message.clone(), false);
                        app.shell.set_status(message);
                        app.request_settings_panel_refresh(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        self.apply_settings_draft_without_launch_preflight(close_after_apply, quake, cx);
    }

    fn apply_settings_draft_without_launch_preflight(
        &mut self,
        close_after_apply: bool,
        quake: Option<QuakeChange>,
        cx: &mut Context<Self>,
    ) {
        // Theme saves commit independently before resuming this intent. Reject an
        // invalid ordinary draft before starting that flow, but allow theme-only saves.
        if self.settings_draft_dirty()
            && let Some(error) = self.pending_settings_validation_error()
        {
            self.ai.expand_agent_validation_errors();
            self.settings.update_store_status(error.clone(), false);
            self.shell
                .set_status(t!("settings.applyBlocked", detail = error));
            cx.notify();
            self.request_settings_panel_refresh(cx);
            return;
        }
        if self.settings.theme_designer().dirty() {
            self.theme_designer_action(
                crate::features::settings::theme_designer::ThemeIntent::Apply(close_after_apply),
                cx,
            );
            return;
        }
        if !self.settings.has_settings_draft() {
            if close_after_apply {
                self.finish_settings_page(cx);
            }
            self.request_settings_panel_refresh(cx);
            return;
        }
        // The platform task may have outlived an edit, cancellation or a new draft.
        let hotkey = &self.settings.summary().quake_mode_hotkey;
        match &quake {
            Some((change, key))
                if !self.settings.is_current_quake_change(change)
                    || key.as_ref().map_or("", |key| key.value.as_str()) != hotkey =>
            {
                return;
            }
            None if self
                .settings
                .settings_draft_snapshot()
                .is_some_and(|base| base.settings.quake_mode_hotkey != *hotkey) =>
            {
                return;
            }
            _ => {}
        }
        self.hide_ai_provider_secret(cx);
        self.ai.invalidate_provider_jobs();
        let settings = self.settings.summary().clone();
        let base = self
            .settings
            .settings_draft_snapshot()
            .expect("settings draft checked above")
            .clone();
        let workspace_layout_base = base.workspace_layout.clone();
        let workspace_layout_edited = self
            .settings
            .workspace_layout_draft()
            .cloned()
            .unwrap_or_else(|| workspace_layout_base.clone());
        let settings_domains = self.settings.draft_dirty_domains();
        let settings_changed = !settings_domains.is_empty();
        let keyword_changed = self.settings.keyword_config() != &base.keyword_highlights;
        let ai_changed = !self.ai.settings_draft_matches(
            &base.ai_settings,
            &base.ai_model_draft,
            &base.ai_base_url_draft,
            &base.ai_secret_draft,
        );
        let cloud_changed = !self
            .cloud_sync
            .settings_draft_matches(&base.cloud_sync_settings, &base.cloud_sync_secret_draft);
        let translation_changed = !self
            .translation
            .settings_draft_matches(&base.translation_settings, &base.translation_secret_draft);
        let master_password = self.settings.master_password();
        let master_password_changed = base.master_password_enabled != master_password.enabled
            || base.master_password_draft.expose_secret() != master_password.draft;
        let revisions = self.process_state.read(cx).settings_draft_revisions();
        let settings_revision_conflict =
            (settings_changed || keyword_changed || master_password_changed)
                && revisions.settings != base.revisions.settings;
        let ai_revision_conflict = ai_changed && revisions.ai != base.revisions.ai;
        let cloud_revision_conflict =
            cloud_changed && revisions.cloud_sync != base.revisions.cloud_sync;
        let translation_revision_conflict =
            translation_changed && revisions.translation != base.revisions.translation;
        let layout_conflict = workspace_layout_edited
            .reconcile(
                &workspace_layout_base,
                &self.live_workspace_layout_preferences(),
            )
            .is_none();
        if layout_conflict
            || settings_revision_conflict
            || ai_revision_conflict
            || cloud_revision_conflict
            || translation_revision_conflict
        {
            let message = t!("settings.changedInAnotherWindow").to_string();
            self.settings.update_store_status(message.clone(), false);
            self.shell.set_status(message);
            self.request_settings_panel_refresh(cx);
            cx.notify();
            return;
        }
        let ai_settings = self.pending_ai_settings();
        let mut cloud_sync_settings = self.cloud_sync.pending_settings();
        let translation_settings = self.translation.pending_settings();
        let keyword_highlights = self.settings.keyword_config().clone();
        let master_password_update = if master_password.draft.is_empty() {
            (self.settings.summary().has_master_password && !master_password.enabled)
                .then_some(None)
        } else {
            Some(Some(master_password.draft.to_string()))
        };
        let password_rotation =
            (crate::features::sync::effective_protocol_version(&base.cloud_sync_settings) == 4
                && base.settings.has_master_password)
                .then(|| {
                    master_password_update
                        .as_ref()
                        .and_then(|value| value.as_ref())
                        .cloned()
                })
                .flatten()
                .map(nyaterm_core::SecretString::from);
        let sync_configuration_changed = cloud_changed || master_password_update.is_some();
        if password_rotation.is_some() && cloud_changed {
            let message = t!("settings.syncV3RotateSeparately").to_string();
            self.settings.update_store_status(message.clone(), false);
            self.shell.set_status(message);
            self.request_settings_panel_refresh(cx);
            cx.notify();
            return;
        }
        self.settings
            .update_store_status(t!("settings.applying").to_string(), false);
        self.submit_store_request_with_password_rotation(
            0,
            password_rotation,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                let conflict = || {
                    nyaterm_store::StorageError::InvalidData(
                        t!("settings.changedInAnotherWindow").to_string(),
                    )
                };
                let mut shared_settings = settings.clone();
                if settings_changed {
                    let persisted_settings = store.load_app_settings_summary()?;
                    if !settings_apply_matches(&base.settings, &persisted_settings) {
                        return Err(conflict());
                    }
                    merge_workspace_draft(
                        &mut shared_settings,
                        &base.settings,
                        &persisted_settings,
                    );
                }
                if keyword_changed && store.load_keyword_highlights()? != base.keyword_highlights {
                    return Err(conflict());
                }
                if ai_changed && store.load_ai_settings()? != base.ai_settings {
                    return Err(conflict());
                }
                let current_cloud = store.load_cloud_sync_settings()?;
                let mut cloud_base = base.cloud_sync_settings.clone();
                nyaterm_core::cloud_sync::credentials::rebase_rotated_tokens(
                    &mut cloud_base,
                    &mut cloud_sync_settings,
                    &current_cloud,
                );
                if cloud_changed && current_cloud != cloud_base {
                    return Err(conflict());
                }
                if translation_changed
                    && store.load_translation_settings()? != base.translation_settings
                {
                    return Err(conflict());
                }
                if let Some(next_password) = master_password_update.as_ref() {
                    store.save_master_password(next_password.as_deref())?;
                }
                for domain in settings_domains {
                    match domain {
                        crate::features::settings::SettingsPersistenceDomain::Diagnostics => {
                            store.save_diagnostics_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::General => {
                            store.save_general_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Interaction => {
                            store.save_interaction_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::ScreenLock => {
                            store.save_screen_lock_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::HostKey => {
                            store.save_host_key_policy(&shared_settings.host_key_policy)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Recording => {
                            store.save_recording_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Transfer => {
                            store.save_transfer_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Terminal => {
                            store.save_terminal_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::QuickCommands => {
                            store.save_quick_command_ui_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Appearance => {
                            store.save_appearance_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::UiLayout => {
                            // Workspace writes run through their own debounce/generation slot.
                        }
                        crate::features::settings::SettingsPersistenceDomain::HeaderStatus => {
                            store.save_header_status_settings(&shared_settings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::Keybindings => {
                            store.save_keybindings(&shared_settings.keybindings)?;
                        }
                        crate::features::settings::SettingsPersistenceDomain::FileExplorer => {
                            store.save_file_explorer_favorite_dirs(&shared_settings)?;
                        }
                    }
                }
                if settings_changed && !settings.startup_restore_window_layout {
                    store.save_terminal_window_layout(None)?;
                    store.save_workspace_pane_layout(None)?;
                }
                let saved_keyword_highlights = if keyword_changed {
                    store.save_keyword_highlights(&keyword_highlights)?
                } else {
                    store.load_keyword_highlights()?
                };
                let saved_translation_settings = if translation_changed {
                    store.save_translation_settings(translation_settings)?
                } else {
                    store.load_translation_settings()?
                };
                let saved_cloud_sync_settings = if cloud_changed {
                    store.save_cloud_sync_preferences(cloud_sync_settings)?
                } else {
                    store.load_cloud_sync_settings()?
                };
                let saved_ai_settings = if ai_changed {
                    store.save_ai_settings(ai_settings)?
                } else {
                    store.load_ai_settings()?
                };
                Ok((
                    store.load_app_settings_summary()?,
                    saved_keyword_highlights,
                    saved_translation_settings,
                    saved_cloud_sync_settings,
                    store.load_cloud_sync_state()?,
                    saved_ai_settings,
                ))
            }),
            move |this, event, cx| match event.outcome {
                Ok((
                    saved_settings,
                    saved_keyword_highlights,
                    saved_translation_settings,
                    saved_cloud_sync_settings,
                    saved_cloud_sync_state,
                    saved_ai_settings,
                )) => {
                    if let Some((_change, key)) = quake
                        && let Some(controller) = this
                            .desktop_controller
                            .as_ref()
                            .and_then(gpui::WeakEntity::upgrade)
                    {
                        controller.update(cx, |controller, cx| {
                            controller.commit_quake_shortcut(key, cx)
                        });
                    }
                    // Apply owns settings, not the workspace projection. In particular,
                    // a layout debounce may still be pending (or have advanced in flight).
                    let mut live_settings = saved_settings.clone();
                    copy_settings_shell_state(&mut live_settings, this.settings.summary());
                    this.apply_gpui_settings(live_settings, cx);
                    this.publish_shared_settings(saved_settings, cx);
                    if sync_configuration_changed
                        && let Some(controller) = this.desktop_controller.clone()
                    {
                        cx.defer(move |cx| {
                            let _ = controller.update(cx, |controller, _| {
                                controller.cloud_sync_settings_changed();
                            });
                        });
                    }
                    this.request_shared_state_refresh(crate::app_shell::SharedStateDomain::All, cx);
                    this.settings.rebase_master_password();
                    let previous_mcp = this.http_mcp_settings();
                    this.ai.replace_settings_config(saved_ai_settings, true);
                    this.reconcile_mcp_after_shared_settings(&previous_mcp, cx);
                    this.cloud_sync
                        .replace_loaded(saved_cloud_sync_settings, saved_cloud_sync_state);
                    this.translation.replace_settings(
                        saved_translation_settings,
                        TranslationSecretDraft::default(),
                    );
                    this.reset_translation_settings_inputs(cx);
                    this.settings
                        .replace_keyword_config(saved_keyword_highlights);
                    this.sync_ai_drafts_from_active_profile();
                    this.reset_ai_settings_inputs(cx);
                    this.forget_text_inputs("ai.credential.");
                    this.forget_text_inputs("ai.settings.action.");
                    this.forget_text_inputs("ai.settings.manual-model.");
                    this.recording.set_memory_limit(
                        this.settings.summary().recording_memory_limit_bytes as usize,
                    );
                    this.transfer
                        .set_duplicate_policy(SftpDuplicatePolicy::from_legacy_value(
                            &this.settings.summary().transfer_duplicate_strategy,
                        ));
                    this.sync_terminal_encodings_from_settings();
                    this.enforce_terminal_scrollback_limit();
                    if !this
                        .settings
                        .summary()
                        .interaction_command_suggestions_enabled
                    {
                        this.terminal.clear_command_tracking();
                    }
                    if !this
                        .settings
                        .summary()
                        .interaction_credential_autofill_enabled
                    {
                        this.cancel_credential_autofill(cx);
                    }
                    this.invalidate_terminal_cell_metrics(cx);
                    this.refresh_visible_terminal_surfaces(cx);
                    if !this.commit_workspace_layout_draft(
                        &workspace_layout_base,
                        &workspace_layout_edited,
                        cx,
                    ) {
                        // A live layout edit can also arrive while the store request runs.
                        // Keep its draft available instead of overwriting that edit.
                        let message = t!("settings.changedInAnotherWindow").to_string();
                        this.settings.update_store_status(message.clone(), false);
                        this.shell.set_status(message);
                        this.request_settings_panel_refresh(cx);
                        cx.notify();
                        return;
                    }
                    this.settings.clear_settings_draft_snapshot();
                    this.settings.clear_draft_dirty_domains();
                    this.settings
                        .update_store_status(t!("settings.applied").to_string(), true);
                    this.shell.set_status(t!("settings.applied").to_string());
                    if close_after_apply {
                        this.finish_settings_page(cx);
                    } else {
                        this.begin_settings_draft(cx);
                        this.ensure_settings_tab_inputs(this.shell.settings_active_tab(), cx);
                        cx.notify();
                    }
                    if cloud_changed
                        && this.cloud_sync.settings().enabled
                        && crate::features::sync::uses_causal_sync(this.cloud_sync.settings())
                        && !this.cloud_sync.job_running()
                    {
                        this.run_cloud_sync_v3_preview(cx);
                    }
                    this.request_settings_panel_refresh(cx);
                }
                Err(error) => {
                    let message = t!("settings.applyFailed", error = error).to_string();
                    this.settings.update_store_status(message.clone(), false);
                    this.shell.set_status(message);
                    this.request_settings_panel_refresh(cx);
                    cx.notify();
                }
            },
            cx,
        );
    }
}
