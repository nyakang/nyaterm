use nyaterm_i18n::t;

use gpui::{Context, IntoElement as _, KeyDownEvent, Window};
use nyaterm_core::models::credentials::{
    CredentialAuthSource, CredentialCandidateKey, PasswordUpdate,
};
use nyaterm_core::{SavedCredential, validate_prompt_regex};
use nyaterm_ui::NyaDialogWindowExt as _;

use crate::features::{
    NyaTermApp, formatting::compact_id, formatting::none_if_blank, runtime_jobs::await_blocking_job,
};
use crate::models::{SecurityAuthTab, SecurityCredentialEditorState, SecurityUnlockAction};

use super::jobs::{SecurityStoreLocation, load_security_catalog};

impl NyaTermApp {
    pub(in crate::features) fn open_security_credential_editor(
        &mut self,
        credential_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_text_inputs("security.editor.cred-");
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::OpenCredentialEditor(
                credential_id.clone(),
            )),
        ) {
            return;
        }
        let editor = if let Some(credential_id) = credential_id {
            let Some(entry) = self
                .security
                .credentials()
                .iter()
                .find(|entry| entry.id == credential_id)
                .cloned()
            else {
                self.security
                    .set_status("credential is no longer available");
                cx.notify();
                return;
            };
            SecurityCredentialEditorState {
                account_ids: entry
                    .referenced_account_ids()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                account_search: String::new(),
                account_picker_open: false,
                id: Some(entry.id),
                name: entry.name,
                username: entry.username,
                auth_source: match entry.auth_source {
                    CredentialAuthSource::AccountGroup => CredentialAuthSource::Account,
                    source => source,
                },

                password: nyaterm_core::SecretString::default(),
                username_prompt_regex: entry.username_prompt_regex.unwrap_or_default(),
                password_prompt_regex: entry.password_prompt_regex.unwrap_or_default(),
                enabled: entry.enabled,
                has_password: entry.has_password,
                error: None,
            }
        } else {
            SecurityCredentialEditorState {
                id: None,
                name: String::new(),
                username: String::new(),
                auth_source: CredentialAuthSource::Direct,
                account_ids: Vec::new(),
                account_search: String::new(),
                account_picker_open: false,
                password: nyaterm_core::SecretString::default(),
                username_prompt_regex: String::new(),
                password_prompt_regex: String::new(),
                enabled: true,
                has_password: false,
                error: None,
            }
        };
        self.security
            .open_credential_editor(editor, "credential editor opened".to_string());
        window.focus(self.security.credential_editor_focus(), cx);
        let title = if self
            .security
            .credential_editor()
            .is_some_and(|editor| editor.id.is_some())
        {
            t!("credentialManager.editTitle")
        } else {
            t!("credentialManager.newTitle")
        }
        .to_string();
        self.open_guarded_form_dialog(
            (
                title,
                640.,
                t!("common.save").to_string(),
                |app, _, cx| {
                    app.security
                        .credential_editor()
                        .cloned()
                        .map(|editor| {
                            app.security_credential_editor_view(editor, cx)
                                .into_any_element()
                        })
                        .unwrap_or_else(|| gpui::div().into_any_element())
                },
                |app, window, cx| {
                    app.save_security_credential_editor(window, cx);
                    app.security.credential_editor().is_none()
                },
                |app, cx| app.close_security_credential_editor(cx),
                |app| app.security.editor_busy(),
            ),
            window,
            cx,
        );
        if let Some(credential_id) = self
            .security
            .credential_editor()
            .filter(|editor| editor.auth_source.is_direct())
            .and_then(|editor| editor.id.clone())
        {
            self.load_security_credential_editor_secret(credential_id, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn create_account_credential(
        &mut self,
        account_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::CreateAccountCredential(
                account_id.clone(),
            )),
        ) {
            return;
        }
        let Some(account) = self
            .security
            .passwords()
            .iter()
            .find(|account| account.id == account_id)
            .cloned()
        else {
            return;
        };
        self.open_security_credential_editor(None, window, cx);
        if let Some(editor) = self.security.credential_editor_mut() {
            editor.auth_source = CredentialAuthSource::Account;
            editor.account_ids = vec![account_id];
            editor.name = account.name;
        }
        self.forget_text_inputs("security.editor.cred-");
        cx.notify();
    }

    pub(in crate::features) fn change_credential_auth_select(
        &mut self,
        id: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if id != "security-credential-source" {
            return false;
        }
        if self.security.editor_busy() {
            return true;
        }
        if let Some(editor) = self.security.credential_editor_mut() {
            let source = match value {
                "direct" => CredentialAuthSource::Direct,
                "account" => CredentialAuthSource::Account,
                _ => return true,
            };
            if source != editor.auth_source {
                editor.auth_source = source;
                editor.account_ids.clear();
                editor.account_search.clear();
                editor.account_picker_open = false;
                editor.username.clear();
                editor.password = Default::default();
                editor.has_password = false;
            }
            editor.error = None;
        }
        self.forget_text_inputs("security.editor.cred-user");
        self.forget_text_inputs("security.editor.cred-pass");
        cx.notify();
        true
    }

    pub(in crate::features) fn close_security_credential_editor(&mut self, cx: &mut Context<Self>) {
        if self.security.editor_busy() {
            return;
        }
        self.forget_text_inputs("security.editor.cred-");
        self.security.close_credential_editor();
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_credential_enabled(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        if let Some(editor) = self.security.credential_editor_mut() {
            editor.enabled = !editor.enabled;
        }
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_credential_list_enabled(
        &mut self,
        credential_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::ToggleCredentialEnabled(
                credential_id.clone(),
            )),
        ) {
            return;
        }
        let Some(entry) = self
            .security
            .credentials()
            .iter()
            .find(|entry| entry.id == credential_id)
            .cloned()
        else {
            self.security.set_status("credential not found");
            cx.notify();
            return;
        };
        let mut next = entry;
        next.enabled = !next.enabled;
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let request_id = self
            .security
            .begin_credential_request(credential_id.clone().into());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("credential-toggle", move |_| {
                let store = location.open()?;
                store
                    .save_credential(next.clone())
                    .map_err(|error| error.to_string())?;
                let catalog = load_security_catalog(&store)?;
                Ok::<_, String>((next.name, next.enabled, catalog))
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if !this.security.finish_credential_request(
                    request_id,
                    &CredentialCandidateKey::direct(&credential_id),
                ) {
                    return;
                }
                match result {
                    Ok((name, enabled, catalog)) => {
                        this.security.replace_catalog_state(catalog);
                        this.request_shared_state_refresh(
                            crate::app_shell::SharedStateDomain::Security,
                            cx,
                        );
                        this.security.set_status(format!(
                            "credential {name} {}",
                            if enabled { "enabled" } else { "disabled" }
                        ));
                    }
                    Err(error) => this.security.set_status(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn handle_security_credential_editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .security
            .credential_editor()
            .is_some_and(|editor| editor.account_picker_open)
        {
            if event.keystroke.key == "escape" {
                self.security
                    .credential_editor_mut()
                    .unwrap()
                    .account_picker_open = false;
                window.focus(self.security.credential_account_trigger_focus(), cx);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self
            .security
            .credential_account_trigger_focus()
            .is_focused(window)
            && matches!(event.keystroke.key.as_str(), "enter" | "space")
        {
            return;
        }
        let source_id = "security-credential-source";
        if self.select_menu_is_focused(source_id, window, cx)
            || (event.keystroke.key == "enter" && self.select_is_focused(source_id, window, cx))
        {
            return;
        }
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return;
        }
        // The boxes own the text; the editor owns the keys that close or save
        // it, which the boxes leave unconsumed.
        match keystroke.key.as_str() {
            "escape" => {
                if !self.security.editor_busy() {
                    self.close_security_credential_editor(cx);
                }
            }
            "enter" => {
                self.save_security_credential_editor(window, cx);
            }
            _ => {}
        }
    }

    pub(in crate::features) fn save_security_credential_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.security.credential_editor().cloned() else {
            return;
        };
        let name = editor.name.trim().to_string();
        if name.is_empty() {
            if let Some(editor) = self.security.credential_editor_mut() {
                editor.error = Some("credential name is required".to_string());
            }
            cx.notify();
            return;
        }
        for (label, pattern) in [
            ("username", editor.username_prompt_regex.trim()),
            ("password", editor.password_prompt_regex.trim()),
        ] {
            if !pattern.is_empty() && !validate_prompt_regex(pattern) {
                if let Some(editor) = self.security.credential_editor_mut() {
                    editor.error = Some(format!("invalid {label} prompt regular expression"));
                }
                cx.notify();
                return;
            }
        }
        if !editor.auth_source.is_direct() && editor.account_ids.is_empty() {
            if let Some(editor) = self.security.credential_editor_mut() {
                editor.error = Some(t!("credentialManager.selectAccountRequired").to_string());
            }
            cx.notify();
            return;
        }
        let entry = SavedCredential {
            auth_source: if editor.auth_source.is_direct() {
                CredentialAuthSource::Direct
            } else if matches!(editor.auth_source, CredentialAuthSource::Unsupported(_)) {
                editor.auth_source.clone()
            } else {
                CredentialAuthSource::AccountGroup
            },
            account_id: None,
            account_ids: editor.account_ids.clone(),
            id: editor.id.clone().unwrap_or_default(),
            sort_order: editor
                .id
                .as_deref()
                .and_then(|id| {
                    self.security
                        .credentials()
                        .iter()
                        .find(|entry| entry.id == id)
                        .map(|entry| entry.sort_order)
                })
                .unwrap_or_default(),
            name,
            username: editor.username.trim().to_string(),
            password: if editor.password.is_empty() {
                None
            } else {
                Some(editor.password.clone())
            },
            username_prompt_regex: none_if_blank(&editor.username_prompt_regex),
            password_prompt_regex: none_if_blank(&editor.password_prompt_regex),
            enabled: editor.enabled,
            has_password: false,
        };
        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let task = scheduler.submit_task("credential-save", move |_| {
                let store = location.open()?;
                let mut entry = entry;
                let update = match entry.password.take() {
                    Some(password) => PasswordUpdate::Replace(password),
                    None => PasswordUpdate::Keep,
                };
                let id = store
                    .save_credential_with_update(entry, update)
                    .map_err(|error| error.to_string())?;
                let catalog = load_security_catalog(&store)?;
                Ok::<_, String>((id, catalog))
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let mut close = false;
            let _ = this.update(cx, |this, cx| {
                if !this.security.finish_editor_request(request_id) {
                    return;
                }
                match result {
                    Ok((id, catalog)) => {
                        this.security.hide_revealed_credential_group(&id);
                        this.security.replace_catalog_state(catalog);
                        this.request_shared_state_refresh(
                            crate::app_shell::SharedStateDomain::Security,
                            cx,
                        );
                        this.security.finish_credential_editor(format!(
                            "credential saved ({})",
                            compact_id(&id)
                        ));
                        this.shell.set_status("credential saved".to_string());
                        close = true;
                    }
                    Err(error) => {
                        if let Some(editor) = this.security.credential_editor_mut() {
                            editor.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
            if close {
                let _ = cx.update(|window, cx| window.close_nya_dialog(cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn request_delete_security_credential(
        &mut self,
        credential_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::DeleteCredential(
                credential_id.clone(),
            )),
        ) {
            return;
        }
        let label = self
            .security
            .credentials()
            .iter()
            .find(|entry| entry.id == credential_id)
            .map(|entry| entry.name.clone())
            .unwrap_or_else(|| credential_id.clone());
        self.open_security_delete_dialog(
            SecurityAuthTab::Credentials,
            credential_id,
            label,
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn reveal_security_credential_password(
        &mut self,
        credential_id: CredentialCandidateKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.hide_revealed_credential(&credential_id) {
            self.security.set_status("credential password hidden");
            cx.notify();
            return;
        }
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::RevealCredential(
                credential_id.clone(),
            )),
        ) {
            return;
        }
        self.load_security_credential_password(credential_id, false, window, cx);
    }

    /// Fetches one credential secret. `copy` is false for a plain reveal: showing
    /// a password must not also put it on the clipboard.
    fn load_security_credential_password(
        &mut self,
        credential_id: CredentialCandidateKey,
        copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let access_stamp = self.credential_access_stamp();
        let request_credential_id = credential_id.clone();
        let request_id = self
            .security
            .begin_credential_request(credential_id.clone());
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        let origin_window = Some(window.window_handle());
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("credential-reveal", move |_| {
                let store = location.open()?;
                store
                    .load_decrypted_credential_candidate(&credential_id)
                    .map_err(|error| error.to_string())
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if !this
                    .security
                    .finish_credential_request(request_id, &request_credential_id)
                    || this.credential_access_stamp() != access_stamp
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some(entry)) => {
                        let value = entry.password.unwrap_or_default().into_secret();
                        if value.is_empty() {
                            this.security.set_status("credential has no password");
                            if copy {
                                this.notify_operation_at(
                                    origin_window,
                                    "copy-credential-password",
                                    nyaterm_ui::notification::NyaNotificationKind::Warning,
                                    nyaterm_i18n::t!("common.nothingToCopy").to_string(),
                                    cx,
                                );
                            }
                        } else {
                            this.security
                                .reveal_credential(request_credential_id.clone(), value.clone());
                            if copy {
                                this.copy_text_with_feedback_at(
                                    origin_window,
                                    "copy-credential-password",
                                    value,
                                    cx,
                                );
                                this.security
                                    .set_status("credential password revealed and copied");
                            } else {
                                this.security.set_status("credential password revealed");
                            }
                        }
                    }
                    Ok(None) => {
                        this.security.set_status("credential not found");
                        this.notify_operation_at(
                            origin_window,
                            "copy-credential-password",
                            nyaterm_ui::notification::NyaNotificationKind::Error,
                            nyaterm_i18n::t!("common.copyFailed").to_string(),
                            cx,
                        );
                    }
                    Err(error) => {
                        this.security.set_status(error);
                        this.notify_operation_at(
                            origin_window,
                            "copy-credential-password",
                            nyaterm_ui::notification::NyaNotificationKind::Error,
                            nyaterm_i18n::t!("common.copyFailed").to_string(),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn copy_security_credential_username(
        &mut self,
        credential_id: CredentialCandidateKey,
        cx: &mut Context<Self>,
    ) {
        if let Some(username) = self
            .security
            .credentials()
            .iter()
            .find(|entry| entry.id == credential_id.credential_id)
            .and_then(|entry| {
                entry
                    .prompt_candidates(self.security.passwords())
                    .into_iter()
                    .find(|candidate| candidate.candidate_key() == credential_id)
            })
            .map(|candidate| candidate.username)
            && !username.is_empty()
        {
            self.copy_text_with_feedback("copy-credential-username", username, cx);
            self.security.set_status(t!("common.copied").to_string());
            cx.notify();
        } else {
            self.copy_text_with_feedback("copy-credential-username", String::new(), cx);
        }
    }

    pub(in crate::features) fn copy_security_credential_password(
        &mut self,
        credential_id: CredentialCandidateKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::CopyCredentialPassword(
                credential_id.clone(),
            )),
        ) {
            return;
        }
        // Resolve again: an account may have changed before its catalog refresh arrives.
        self.load_security_credential_password(credential_id, true, window, cx);
    }

    fn load_security_credential_editor_secret(
        &mut self,
        credential_id: String,
        cx: &mut Context<Self>,
    ) {
        let access_stamp = self.credential_access_stamp();
        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("credential-editor-secret", move |_| {
                let store = location.open()?;
                store
                    .load_decrypted_credential_by_id(&credential_id)
                    .map_err(|error| error.to_string())
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if !this.security.finish_editor_request(request_id) {
                    return;
                }
                if this.credential_access_stamp() != access_stamp {
                    cx.notify();
                    return;
                }
                let Some(editor) = this.security.credential_editor_mut() else {
                    return;
                };
                match result {
                    Ok(Some(entry)) if editor.auth_source.is_direct() => {
                        editor.password = entry.password.unwrap_or_default()
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => editor.error = Some("credential not found".to_string()),
                    Err(error) => editor.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
