use std::sync::Arc;

use gpui::{Context, IntoElement as _, KeyDownEvent, PathPromptOptions, SharedString, Window};
use nyaterm_core::SshKey;
use nyaterm_transport::ssh_keys::{SshKeyAlgorithm, SshPrivateKeyFormat};
use nyaterm_ui::{NyaDialog, NyaDialogFooter, NyaDialogWindowExt as _};
use rust_i18n::t;

use crate::features::{
    NyaTermApp, formatting::compact_id, runtime_jobs::await_blocking_job,
    text_inputs::TextInputSetup,
};
use crate::models::{
    ConnectionEditorSelect, SecurityAuthTab, SecurityKeyEditorState, SecurityKeyGeneratedSummary,
    SecurityKeySourceMode,
};

use super::jobs::{SecurityStoreLocation, load_security_catalog};
use super::key_tools::work;

impl NyaTermApp {
    pub(in crate::features) fn open_connection_key_editor(
        &mut self,
        key_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_new = key_id.is_none();
        self.open_security_key_editor(key_id, window, cx);
        if is_new {
            let origin = self.connection_state.editor_token();
            if let Some(editor) = self.security.key_editor_mut() {
                editor.connection_origin = origin;
            }
        }
    }

    pub(in crate::features) fn open_security_key_editor(
        &mut self,
        key_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Editing an existing key reveals the same secrets as the private-key viewer.
        if let Some(id) = key_id.as_ref()
            && !self.require_security_secrets_unlocked(
                window,
                cx,
                Some(crate::models::SecurityUnlockAction::OpenKeyEditor(
                    id.clone(),
                )),
            )
        {
            return;
        }
        self.forget_text_inputs("security.editor.key-");
        let editor = if let Some(key_id) = key_id {
            let Some(key) = self
                .security
                .ssh_keys()
                .iter()
                .find(|key| key.id == key_id)
                .cloned()
            else {
                self.security.set_status("SSH key is no longer available");
                cx.notify();
                return;
            };
            SecurityKeyEditorState::from_saved(key)
        } else {
            SecurityKeyEditorState::new_draft()
        };
        let is_editing = editor.id.is_some();
        let initial_name = editor.name.clone();
        self.security
            .open_key_editor(editor, "SSH key editor opened".to_string());

        let name_input = self.text_input(
            "security.editor.key-name",
            &initial_name,
            TextInputSetup::placeholder(t!("settings.keyNamePlaceholder")),
            cx,
        );
        if is_editing {
            window.focus(self.security.key_editor_focus(), cx);
        } else {
            window.focus(&name_input.read(cx).focus_handle(), cx);
        }

        let title = if is_editing {
            t!("securityAuth.editKeyTitle")
        } else {
            t!("securityAuth.newKeyTitle")
        }
        .to_string();
        let content = self
            .reactive_dialog_content(|app, _, cx| app.security_key_editor_modal_view(cx), cx);
        let footer = self
            .reactive_dialog_content(|app, _, cx| app.security_key_editor_footer_view(cx), cx);
        let app = cx.entity();
        let cancel_label = t!("common.cancel").to_string();
        let save_label = t!("common.save").to_string();
        window.open_tracked_nya_dialog(cx, move |dialog, window, _| {
            let submit_app = app.clone();
            let cancel_app = app.clone();
            let dialog_width = (f32::from(window.viewport_size().width) - 24.).clamp(1., 620.);
            NyaDialog::confirm_with_footer(
                dialog
                    .title(title.clone())
                    .width(dialog_width)
                    .overlay_closable(false)
                    .close_button(false),
                NyaDialogFooter::new(cancel_label.clone(), save_label.clone()),
                footer.clone(),
            )
            .content(content.clone())
            .on_ok(move |_, window, cx| {
                submit_app.update(cx, |app, cx| {
                    if app.security.editor_busy() {
                        false
                    } else {
                        app.submit_security_key_editor(window, cx)
                    }
                })
            })
            .on_cancel(move |_, window, cx| {
                cancel_app.update(cx, |app, cx| {
                    if app.security.editor_busy() {
                        false
                    } else {
                        app.dismiss_security_key_editor(window, cx);
                        true
                    }
                })
            })
        });

        if let Some(key_id) = self
            .security
            .key_editor()
            .and_then(|editor| editor.id.clone())
        {
            self.load_security_key_editor_secrets(key_id, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn close_security_key_editor(&mut self, cx: &mut Context<Self>) {
        if self.security.editor_busy() || self.security.key_editor().is_none() {
            return;
        }
        self.forget_text_inputs("security.editor.key-");
        self.security.close_key_editor();
        self.session.prompt_restore_credential_focus();
        cx.notify();
    }

    pub(in crate::features) fn dismiss_security_key_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        let origin = self
            .security
            .key_editor()
            .filter(|editor| editor.generated.is_some())
            .and_then(|editor| editor.connection_origin);
        self.close_security_key_editor(cx);
        if origin.is_some() && self.connection_state.editor_token() == origin {
            self.connection_state.set_editor_credential_overlay(None);
            self.focus_connection_editor_select(ConnectionEditorSelect::SshKey, window, cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn select_security_key_source_mode(
        &mut self,
        mode: SecurityKeySourceMode,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        let reset_input = if let Some(editor) = self.security.key_editor_mut() {
            if editor.id.is_some() && mode == SecurityKeySourceMode::Generate {
                return;
            }
            editor.source_mode = mode;
            editor.error = None;
            match mode {
                SecurityKeySourceMode::Content => {
                    editor.key_file_path.clear();
                    Some("security.editor.key-path")
                }
                SecurityKeySourceMode::File => {
                    editor.key_data.expose_secret_mut().clear();
                    Some("security.editor.key-data")
                }
                SecurityKeySourceMode::Generate => None,
            }
        } else {
            return;
        };
        if let Some(input_id) = reset_input {
            self.reset_text_input(input_id, "", cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_key_cert_content_mode(
        &mut self,
        content_mode: bool,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        let reset_input = if let Some(editor) = self.security.key_editor_mut() {
            editor.cert_content_mode = content_mode;
            editor.error = None;
            if content_mode {
                editor.cert_file_path.clear();
                "security.editor.key-cert-path"
            } else {
                editor.cert_data.expose_secret_mut().clear();
                "security.editor.key-cert-data"
            }
        } else {
            return;
        };
        self.reset_text_input(reset_input, "", cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_key_certificate(&mut self, cx: &mut Context<Self>) {
        if self.security.editor_busy() {
            return;
        }
        let mut collapsed_draft = false;
        if let Some(editor) = self.security.key_editor_mut() {
            if editor.cert_expanded && editor.id.is_some() && editor.has_cert_data {
                return;
            }
            editor.cert_expanded = !editor.cert_expanded;
            if !editor.cert_expanded && editor.id.is_none() {
                editor.cert_file_path.clear();
                editor.cert_data.expose_secret_mut().clear();
                editor.has_cert_data = false;
                collapsed_draft = true;
            }
        }
        if collapsed_draft {
            self.reset_text_input("security.editor.key-cert-path", "", cx);
            self.reset_text_input("security.editor.key-cert-data", "", cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn set_security_key_algorithm(
        &mut self,
        algorithm: SshKeyAlgorithm,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        if let Some(editor) = self.security.key_editor_mut() {
            editor.algorithm = algorithm;
            editor.error = None;
        }
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_key_remember_passphrase(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        if let Some(editor) = self.security.key_editor_mut() {
            editor.remember_passphrase = !editor.remember_passphrase;
            editor.error = None;
        }
        cx.notify();
    }

    pub(in crate::features) fn toggle_security_key_save_file(&mut self, cx: &mut Context<Self>) {
        if self.security.editor_busy() {
            return;
        }
        if let Some(editor) = self.security.key_editor_mut() {
            editor.save_file = !editor.save_file;
            editor.error = None;
        }
        cx.notify();
    }

    pub(in crate::features) fn set_security_key_export_format(
        &mut self,
        format: SshPrivateKeyFormat,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        let mut clear_unlock = false;
        if let Some(editor) = self.security.key_editor_mut() {
            editor.export_format = format;
            editor.error = None;
            if let Some(summary) = editor.generated.as_mut() {
                summary.exported = false;
                if summary.retry.take().is_some() {
                    editor.generate_passphrase.expose_secret_mut().clear();
                    clear_unlock = true;
                }
            }
        }
        if clear_unlock {
            self.forget_text_inputs("security.editor.key-unlock-passphrase");
        }
        cx.notify();
    }

    pub(in crate::features) fn handle_security_key_editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return;
        }
        // The boxes own the text; the editor owns the keys that close or save
        // it, which the boxes leave unconsumed.
        match keystroke.key.as_str() {
            "escape" => {
                if !self.security.editor_busy() {
                    self.dismiss_security_key_editor(window, cx);
                }
            }
            "enter" => {
                if !self.security.editor_busy()
                    && self.submit_security_key_editor(window, cx)
                {
                    window.close_nya_dialog(cx);
                }
            }
            _ => {}
        }
    }

    pub(in crate::features) fn submit_security_key_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.security.key_editor().cloned() else {
            return false;
        };
        if let Some(summary) = &editor.generated {
            if let Some((public, _)) = &summary.retry {
                self.export_generated_security_key(*public, window, cx);
                false
            } else {
                self.dismiss_security_key_editor(window, cx);
                true
            }
        } else if editor.is_generating() {
            self.generate_security_key_from_editor(window, cx);
            false
        } else {
            self.save_security_key_editor(window, cx);
            false
        }
    }

    pub(in crate::features) fn save_security_key_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.security.key_editor().cloned() else {
            return;
        };
        let name = editor.name.trim().to_string();
        if name.is_empty() {
            if let Some(editor) = self.security.key_editor_mut() {
                editor.error = Some(t!("securityAuth.keyNameRequired").to_string());
            }
            let _ = self.focus_text_input_if_present("security.editor.key-name", window, cx);
            cx.notify();
            return;
        }
        if editor.id.is_none()
            && editor.key_file_path.trim().is_empty()
            && editor.key_data.trim().is_empty()
            && !editor.has_key_data
        {
            let message = if editor.key_content_mode() {
                t!("securityAuth.privateKeyContentRequired").to_string()
            } else {
                t!("securityAuth.privateKeyFileRequired").to_string()
            };
            let focus_id = if editor.key_content_mode() {
                "security.editor.key-data"
            } else {
                "security.editor.key-path"
            };
            if let Some(editor) = self.security.key_editor_mut() {
                editor.error = Some(message);
            }
            let _ = self.focus_text_input_if_present(focus_id, window, cx);
            cx.notify();
            return;
        }

        let is_new = editor.id.is_none();
        let origin = editor.connection_origin;
        let key = SshKey {
            sort_order: 0,
            id: editor.id.clone().unwrap_or_default(),
            name,
            key: (!editor.key_data.trim().is_empty()).then_some(editor.key_data),
            cert: (!editor.cert_data.trim().is_empty()).then_some(editor.cert_data),
            passphrase: if editor.passphrase.is_empty() {
                None
            } else {
                Some(editor.passphrase.clone())
            },
            key_file_path: if editor.key_file_path.trim().is_empty() {
                None
            } else {
                Some(editor.key_file_path.trim().to_string())
            },
            cert_file_path: if editor.cert_file_path.trim().is_empty() {
                None
            } else {
                Some(editor.cert_file_path.trim().to_string())
            },
            has_key_data: false,
            has_cert_data: false,
        };
        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let task = scheduler.submit_task("ssh-key-save", move |_| {
                let store = location.open()?;
                let id = store.save_ssh_key(key).map_err(|error| error.to_string())?;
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
                        this.forget_text_inputs("security.editor.key-");
                        this.security.replace_catalog_state(catalog);
                        this.request_shared_state_refresh(
                            crate::app_shell::SharedStateDomain::Security,
                            cx,
                        );
                        this.security
                            .finish_key_editor(format!("SSH key saved ({})", compact_id(&id)));
                        if is_new
                            && origin.is_some()
                            && this.connection_state.editor_token() == origin
                        {
                            this.set_connection_editor_select_value(
                                ConnectionEditorSelect::SshKey,
                                Some(&id),
                                cx,
                            );
                            this.connection_state.set_editor_credential_overlay(None);
                        }
                        this.shell.set_status("SSH key saved".to_string());
                        this.session.prompt_restore_credential_focus();
                        close = true;
                    }
                    Err(error) => {
                        if let Some(editor) = this.security.key_editor_mut() {
                            editor.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
            if close {
                let _ = cx.update(|window, cx| {
                    window.close_nya_dialog(cx);
                    let _ = this.update(cx, |this, cx| {
                        if is_new
                            && origin.is_some()
                            && this.connection_state.editor_token() == origin
                        {
                            this.focus_connection_editor_select(
                                ConnectionEditorSelect::SshKey,
                                window,
                                cx,
                            );
                        }
                    });
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn generate_security_key_from_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.security.key_editor().cloned() else {
            return;
        };
        let name = editor.name.trim().to_string();
        if name.is_empty() {
            if let Some(editor) = self.security.key_editor_mut() {
                editor.error = Some(t!("securityAuth.keyNameRequired").to_string());
            }
            let _ = self.focus_text_input_if_present("security.editor.key-name", window, cx);
            cx.notify();
            return;
        }
        if let Err(failure) = work::validate(
            &name,
            &editor.comment,
            editor.generate_passphrase.expose_secret(),
            editor.confirm_passphrase.expose_secret(),
        ) {
            if let Some(editor) = self.security.key_editor_mut() {
                editor.error = Some(t!(failure.message()).to_string());
            }
            let focus_id = match failure {
                work::Failure::Mismatch => "security.editor.key-gen-confirm",
                _ => "security.editor.key-comment",
            };
            let _ = self.focus_text_input_if_present(focus_id, window, cx);
            cx.notify();
            return;
        }

        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let active = self.security.key_editor_active();
        let origin = editor.connection_origin;
        let picker = editor
            .save_file
            .then(|| cx.prompt_for_new_path(self.runtime.config_dir(), Some(&editor.file_name(false))));
        let request = work::Request {
            operation: work::Operation::Generate {
                name,
                comment: editor.comment.clone(),
                algorithm: editor.algorithm,
                remember: editor.remember_passphrase,
            },
            password: editor.generate_passphrase.clone(),
            format: editor.export_format,
        };
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker {
                Some(picker) => match picker.await {
                    Ok(Ok(Some(path))) => Some(path),
                    other => {
                        let _ = this.update(cx, |this, cx| {
                            if !this.security.finish_editor_request(request_id) {
                                return;
                            }
                            if !matches!(other, Ok(Ok(None)))
                                && let Some(editor) = this.security.key_editor_mut()
                            {
                                editor.error =
                                    Some(t!("securityAuth.keyFileFailed").to_string());
                            }
                            cx.notify();
                        });
                        return;
                    }
                },
                None => None,
            };
            let token = active.clone();
            let task = scheduler.submit_task("ssh-key-generate", move |_| {
                let store = location.open().map_err(|_| work::Failure::Generate)?;
                let outcome = request.run(store, path.as_deref(), &token)?;
                let catalog_store = location.open().map_err(|_| work::Failure::Generate)?;
                let catalog =
                    load_security_catalog(&catalog_store).map_err(|_| work::Failure::Generate)?;
                Ok::<_, work::Failure>((outcome, catalog))
            });
            let result = await_blocking_job(task)
                .await
                .unwrap_or(Err(work::Failure::Generate));
            let _ = this.update(cx, |this, cx| {
                let outcome_result = match result {
                    Ok((outcome, catalog)) => {
                        let generated_id = outcome
                            .generated
                            .as_ref()
                            .and_then(|(snapshot, _)| snapshot.as_ref().map(|key| key.id.clone()));
                        this.security.replace_catalog_state(catalog);
                        this.request_shared_state_refresh(
                            crate::app_shell::SharedStateDomain::Security,
                            cx,
                        );
                        if let Some(id) = generated_id.as_deref() {
                            this.shell
                                .set_status(format!("SSH key generated ({})", compact_id(id)));
                            if origin.is_some() && this.connection_state.editor_token() == origin {
                                this.set_connection_editor_select_value(
                                    ConnectionEditorSelect::SshKey,
                                    Some(id),
                                    cx,
                                );
                            }
                        }
                        Ok(outcome)
                    }
                    Err(err) => Err(err),
                };
                if !this.security.finish_editor_request(request_id)
                    || !Arc::ptr_eq(&this.security.key_editor_active(), &active)
                {
                    return;
                }
                this.forget_text_inputs("security.editor.key-gen-");
                if let Some(editor) = this.security.key_editor_mut() {
                    editor.generate_passphrase.expose_secret_mut().clear();
                    editor.confirm_passphrase.expose_secret_mut().clear();
                    match outcome_result {
                        Ok(outcome) => {
                            if let Some((snapshot, summary)) = outcome.generated {
                                let key_id = snapshot
                                    .as_ref()
                                    .map(|key| key.id.clone())
                                    .unwrap_or_default();
                                let (exported, error) = match outcome.file {
                                    Ok(saved) => (saved, None),
                                    Err(err) => (false, Some(t!(err.message()).to_string())),
                                };
                                editor.export_format = SshPrivateKeyFormat::Original;
                                editor.error = error;
                                editor.generated = Some(SecurityKeyGeneratedSummary {
                                    key_id,
                                    name: summary.name,
                                    public_key: summary.public,
                                    fingerprint: summary.fingerprint,
                                    snapshot,
                                    exported,
                                    retry: None,
                                });
                            }
                        }
                        Err(err) => {
                            editor.error = Some(t!(err.message()).to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn export_generated_security_key(
        &mut self,
        public: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.security.key_editor().cloned() else {
            return;
        };
        let Some(summary) = editor.generated.as_ref() else {
            return;
        };
        let operation = if public {
            work::Operation::SavePublic(summary.public_key.clone())
        } else if let Some(snapshot) = summary.snapshot.clone() {
            work::Operation::Export {
                snapshot,
                public: false,
            }
        } else {
            if let Some(editor) = self.security.key_editor_mut() {
                editor.error = Some(t!("securityAuth.keyChanged").to_string());
            }
            cx.notify();
            return;
        };

        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let active = self.security.key_editor_active();
        let retry = if let Some(editor) = self.security.key_editor_mut() {
            editor.error = None;
            if let Some(summary) = editor.generated.as_mut() {
                summary.exported = false;
                summary
                    .retry
                    .take()
                    .filter(|(was_public, _)| *was_public == public)
                    .map(|(_, path)| path)
            } else {
                None
            }
        } else {
            None
        };
        let request = work::Request {
            operation,
            password: editor.generate_passphrase.clone(),
            format: editor.export_format,
        };
        let picker = retry
            .is_none()
            .then(|| cx.prompt_for_new_path(self.runtime.config_dir(), Some(&editor.file_name(public))));
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker {
                Some(picker) => match picker.await {
                    Ok(Ok(Some(path))) => Some(path),
                    other => {
                        let _ = this.update(cx, |this, cx| {
                            if !this.security.finish_editor_request(request_id) {
                                return;
                            }
                            if !matches!(other, Ok(Ok(None)))
                                && let Some(editor) = this.security.key_editor_mut()
                            {
                                editor.error =
                                    Some(t!("securityAuth.keyFileFailed").to_string());
                            }
                            cx.notify();
                        });
                        return;
                    }
                },
                None => retry,
            };
            let retry_path = path.clone();
            let token = active.clone();
            let task = scheduler.submit_task("ssh-key-export", move |_| {
                request.run(
                    location.open().map_err(|_| work::Failure::Generate)?,
                    path.as_deref(),
                    &token,
                )
            });
            let result = await_blocking_job(task)
                .await
                .unwrap_or(Err(work::Failure::Generate));
            let _ = this.update(cx, |this, cx| {
                if !this.security.finish_editor_request(request_id)
                    || !Arc::ptr_eq(&this.security.key_editor_active(), &active)
                {
                    return;
                }
                this.forget_text_inputs("security.editor.key-unlock-passphrase");
                if let Some(editor) = this.security.key_editor_mut() {
                    editor.generate_passphrase.expose_secret_mut().clear();
                    match result.and_then(|out| out.file) {
                        Ok(saved) => {
                            editor.error = None;
                            if let Some(summary) = editor.generated.as_mut() {
                                summary.exported = saved;
                            }
                        }
                        Err(err) => {
                            if matches!(err, work::Failure::Password)
                                && let Some(summary) = editor.generated.as_mut()
                            {
                                summary.retry = retry_path.map(|path| (public, path));
                            }
                            editor.error = Some(t!(err.message()).to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn request_delete_security_key(
        &mut self,
        key_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = self
            .security
            .ssh_keys()
            .iter()
            .find(|key| key.id == key_id)
            .map(|key| key.name.clone())
            .unwrap_or_else(|| key_id.clone());
        self.open_security_delete_dialog(SecurityAuthTab::Keys, key_id, label, window, cx);
        cx.notify();
    }

    pub(in crate::features) fn pick_security_key_file(
        &mut self,
        is_cert: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(if is_cert {
                "Select certificate file"
            } else {
                "Select private key file"
            })),
        };
        let receiver = cx.prompt_for_paths(options);
        self.security.set_status(if is_cert {
            "selecting certificate file"
        } else {
            "selecting private key file"
        });
        cx.spawn(async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(raw_path) = selected {
                    let suggested_name = (!is_cert)
                        .then(|| {
                            raw_path
                                .file_stem()
                                .and_then(|stem| stem.to_str())
                                .map(str::trim)
                                .filter(|stem| !stem.is_empty())
                                .map(str::to_owned)
                        })
                        .flatten();
                    let path = raw_path.display().to_string();
                    let mut auto_named = None;
                    let input_id;
                    if let Some(editor) = this.security.key_editor_mut() {
                        if is_cert {
                            editor.cert_file_path = path.clone();
                            editor.cert_data.expose_secret_mut().clear();
                            editor.has_cert_data = true;
                            input_id = "security.editor.key-cert-path";
                        } else {
                            editor.key_file_path = path.clone();
                            editor.key_data.expose_secret_mut().clear();
                            editor.has_key_data = true;
                            if editor.name.trim().is_empty()
                                && let Some(stem) = suggested_name
                            {
                                editor.name = stem.clone();
                                auto_named = Some(stem);
                            }
                            input_id = "security.editor.key-path";
                        }
                        editor.error = None;
                        this.reset_text_input(input_id, &path, cx);
                        if let Some(stem) = auto_named {
                            this.reset_text_input("security.editor.key-name", &stem, cx);
                        }
                        this.security.set_status("key file selected");
                    }
                } else {
                    this.security.set_status("key file selection cancelled");
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn view_security_private_key(
        &mut self,
        key_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(crate::models::SecurityUnlockAction::ViewPrivateKey(
                key_id.clone(),
            )),
        ) {
            return;
        }
        let Some(name) = self
            .security
            .ssh_keys()
            .iter()
            .find(|key| key.id == key_id)
            .map(|key| key.name.clone())
        else {
            self.security.set_status("SSH key is no longer available");
            cx.notify();
            return;
        };
        let request_id = self.security.begin_private_key_view(name);
        self.open_content_dialog(
            t!("settings.privateKeyDialogTitle").to_string(),
            720.,
            |app, _, cx| app.security_private_key_view(cx).into_any_element(),
            |app, cx| app.close_security_private_key_view(cx),
            window,
            cx,
        );

        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("private-key-view", move |_| {
                let store = location.open()?;
                store
                    .load_decrypted_ssh_key_by_id(&key_id)
                    .map_err(|error| error.to_string())
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                let value = match result {
                    Ok(Some(key)) => key
                        .key_data
                        .filter(|value| !value.is_empty())
                        .map(nyaterm_core::SecretString::into_secret)
                        .ok_or_else(|| t!("settings.privateKeyEmpty").to_string()),
                    Ok(None) => Err(t!("settings.privateKeyEmpty").to_string()),
                    Err(error) => Err(format!("{}: {error}", t!("settings.privateKeyLoadFailed"))),
                };
                if this.security.finish_private_key_view(request_id, value) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::features) fn copy_security_private_key(&mut self, cx: &mut Context<Self>) {
        if let Some((_, value, None)) = self.security.private_key_view()
            && !value.is_empty()
        {
            self.copy_text_with_feedback("copy-private-key", value.to_string(), cx);
            self.security.set_status(t!("common.copied").to_string());
            cx.notify();
        } else {
            self.copy_text_with_feedback("copy-private-key", String::new(), cx);
        }
    }

    pub(in crate::features) fn close_security_private_key_view(&mut self, cx: &mut Context<Self>) {
        self.security.close_private_key_view();
        cx.notify();
    }

    fn load_security_key_editor_secrets(&mut self, key_id: String, cx: &mut Context<Self>) {
        let Some(request_id) = self.security.begin_editor_request() else {
            return;
        };
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("ssh-key-editor-secret", move |_| {
                let store = location.open()?;
                store
                    .load_decrypted_ssh_key_by_id(&key_id)
                    .map_err(|error| error.to_string())
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if !this.security.finish_editor_request(request_id) {
                    return;
                }
                let mut loaded_secrets = None;
                if let Some(editor) = this.security.key_editor_mut() {
                    match result {
                        Ok(Some(key)) => {
                            let key_data = key.key_data.unwrap_or_default();
                            let cert_data = key.cert_data.unwrap_or_default();
                            let passphrase = key.passphrase.unwrap_or_default();
                            loaded_secrets = Some((
                                key_data.expose_secret().to_owned(),
                                cert_data.expose_secret().to_owned(),
                                passphrase.expose_secret().to_owned(),
                            ));
                            editor.key_data = key_data;
                            editor.cert_data = cert_data;
                            editor.passphrase = passphrase;
                            editor.source_mode = SecurityKeySourceMode::Content;
                            editor.cert_content_mode = true;
                        }
                        Ok(None) => editor.error = Some("SSH key not found".to_string()),
                        Err(error) => editor.error = Some(error),
                    }
                }
                if let Some((key_data, cert_data, passphrase)) = loaded_secrets {
                    this.reset_text_input("security.editor.key-data", &key_data, cx);
                    this.reset_text_input("security.editor.key-cert-data", &cert_data, cx);
                    this.reset_text_input("security.editor.key-passphrase", &passphrase, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorCredentialOverlay, SecurityKeySourceMode};
    use crate::test_support::TestAppCleanup;

    struct Workspace;
    impl Render for Workspace {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn unified_key_editor_generation_validates_passphrase_and_invalidates_on_lock(
        cx: &mut TestAppContext,
    ) {
        let root = TestTempDir::new("nyaterm-unified-key-gen-lock");
        let app = app_with_visible_local_session(cx, &root, "unified-key-gen");
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|_| Workspace);
            nya_root(workspace, window, cx)
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_security_key_editor(None, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                app.select_security_key_source_mode(SecurityKeySourceMode::Generate, cx);
                assert!(app.security.key_editor().unwrap().is_generating());
                let active = app.security.key_editor_active();
                assert!(active.load(Ordering::Acquire));

                // Missing name is rejected synchronously.
                assert!(!app.submit_security_key_editor(window, cx));
                assert!(app.security.key_editor().unwrap().error.is_some());

                // Typing a passphrase enables remember/confirm; clearing it resets both.
                app.apply_security_editor_input("key-name", "Prod Key".into(), cx);
                assert!(app.security.key_editor().unwrap().error.is_none());
                app.apply_security_editor_input("key-gen-passphrase", "secret-1".into(), cx);
                app.toggle_security_key_remember_passphrase(cx);
                app.apply_security_editor_input("key-gen-confirm", "mismatch".into(), cx);
                assert!(app.security.key_editor().unwrap().remember_passphrase);
                assert!(!app.submit_security_key_editor(window, cx));
                assert!(app.security.key_editor().unwrap().error.is_some());

                app.apply_security_editor_input("key-gen-passphrase", String::new(), cx);
                let editor = app.security.key_editor().unwrap();
                assert!(!editor.remember_passphrase);
                assert!(editor.confirm_passphrase.is_empty());

                app.lock_security_secrets(window, cx);
                assert!(app.security.key_editor().is_none());
                assert!(!active.load(Ordering::Acquire));
            });
        });
    }

    #[test]
    fn connection_key_editor_generation_transitions_to_summary_and_selects_new_key() {
        let root = TestTempDir::new("nyaterm-conn-key-gen");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, &root, "conn-key-gen");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|_| Workspace);
            nya_root(workspace, window, cx)
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_connection_editor(None, None, false, window, cx);
                app.set_connection_editor_credential_overlay(
                    Some(ConnectionEditorCredentialOverlay::Keys),
                    cx,
                );
                app.open_connection_key_editor(None, window, cx);
                app.select_security_key_source_mode(SecurityKeySourceMode::Generate, cx);
                app.apply_security_editor_input("key-name", "Generated Conn Key".into(), cx);
                app.apply_security_editor_input("key-comment", "ops@nyaterm".into(), cx);
                assert!(!app.submit_security_key_editor(window, cx));
            });
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while app.read_with(cx, |app, _| app.security.editor_busy()) {
            assert!(Instant::now() < deadline, "timed out generating SSH key");
            std::thread::sleep(Duration::from_millis(5));
            cx.run_until_parked();
        }
        cx.run_until_parked();

        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                // Dialog remains open on the generated summary step so the user can copy the public key.
                assert!(window.has_active_nya_dialog(cx));
                let editor = app.security.key_editor().expect("summary state remains open");
                let summary = editor.generated.as_ref().expect("generated summary populated");
                assert_eq!(summary.name, "Generated Conn Key");
                assert!(summary.public_key.contains("ops@nyaterm"));
                assert!(summary.fingerprint.starts_with("SHA256:"));
                assert_eq!(app.security.ssh_keys().len(), 1);
                assert_eq!(
                    app.connection_state
                        .active_editor_draft()
                        .and_then(|draft| draft.key_id)
                        .as_deref(),
                    Some(summary.key_id.as_str())
                );

                // Completing the summary dialog closes both the dialog and the credential overlay.
                assert!(app.submit_security_key_editor(window, cx));
                window.close_nya_dialog(cx);
                assert!(app.security.key_editor().is_none());
                assert_eq!(app.connection_state.editor_credential_overlay(), None);
            });
        });
    }
}
