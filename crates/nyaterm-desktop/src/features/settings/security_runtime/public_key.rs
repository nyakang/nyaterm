use gpui::{AppContext, Context, Window};
use nyaterm_core::SecretString;
use nyaterm_i18n::t;
use nyaterm_transport::ssh_keys::{PublicKeyCopyError, derive_public_key_for_copy};
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInputState};

use super::jobs::SecurityStoreLocation;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::models::SecurityUnlockAction;

impl NyaTermApp {
    pub(in crate::features) fn copy_security_public_key(
        &mut self,
        key_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::CopyPublicKey(key_id.clone())),
        ) {
            return;
        }
        let request_id = self.security.begin_public_key_request(key_id.clone());
        self.run_public_key_copy(request_id, key_id, None, None, window, cx);
    }

    fn run_public_key_copy(
        &mut self,
        request_id: u64,
        key_id: String,
        passphrase: Option<SecretString>,
        expected_revision: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        let origin = window.window_handle();
        let request_key_id = key_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let task = scheduler.submit_task("ssh-public-key-copy", move |_| {
                let store = location.open()?;
                let revision = store
                    .ssh_key_revision()
                    .map_err(|_| t!("securityAuth.publicKeyCopyFailed").to_string())?;
                if expected_revision.is_some_and(|expected| expected != revision) {
                    return Err(t!("securityAuth.publicKeyCopyChanged").to_string());
                }
                let key = store
                    .load_decrypted_ssh_key_by_id(&key_id)
                    .map_err(|_| t!("securityAuth.publicKeyCopyFailed").to_string())?
                    .ok_or_else(|| t!("settings.privateKeyEmpty").to_string())?;
                let data = key
                    .key_data
                    .ok_or_else(|| t!("settings.privateKeyEmpty").to_string())?;
                let passphrase = passphrase
                    .as_ref()
                    .or(key.passphrase.as_ref())
                    .map(SecretString::expose_secret);
                let result = derive_public_key_for_copy(data.expose_secret(), passphrase);
                if store
                    .ssh_key_revision()
                    .map_err(|_| t!("securityAuth.publicKeyCopyFailed").to_string())?
                    != revision
                {
                    return Err(t!("securityAuth.publicKeyCopyChanged").to_string());
                }
                Ok((revision, result))
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            // Updating the originating window also discards completion after it closes.
            let _ = cx.update_window(origin, |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.finish_public_key_copy(request_id, request_key_id, result, window, cx);
                })
            });
        })
        .detach();
    }

    fn finish_public_key_copy(
        &mut self,
        request_id: u64,
        key_id: String,
        result: Result<(u64, Result<String, PublicKeyCopyError>), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = window.window_handle();
        if !self
            .security
            .public_key_request_matches(request_id, &key_id)
        {
            return;
        }
        if self
            .security
            .public_key_prompt()
            .and_then(|prompt| prompt.dialog.as_ref())
            .is_some_and(|dialog| !dialog.is_active())
        {
            self.security.invalidate_public_key_copy();
            return;
        }
        if self
            .security
            .public_key_prompt()
            .and_then(|prompt| prompt.dialog.as_ref())
            .is_some_and(|dialog| !dialog.is_top(window, cx))
        {
            // Do not close or steal focus from a newer modal above this prompt.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(50))
                    .await;
                let _ = cx.update_window(origin, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.finish_public_key_copy(request_id, key_id, result, window, cx);
                    })
                });
            })
            .detach();
            return;
        }
        match result {
            Ok((
                revision,
                Err(
                    error @ (PublicKeyCopyError::PassphraseRequired
                    | PublicKeyCopyError::DecryptionFailed),
                ),
            )) => {
                let error = (error == PublicKeyCopyError::DecryptionFailed)
                    .then(|| t!("securityAuth.publicKeyPassphraseRejected").to_string());
                if let Some(prompt) = self.security.public_key_prompt_mut() {
                    prompt.busy = false;
                    prompt.error = error;
                    prompt
                        .input
                        .update(cx, |input, cx| input.set_disabled(false, cx));
                    window.focus(&prompt.input.read(cx).focus_handle(), cx);
                } else {
                    self.open_public_key_passphrase(
                        request_id, key_id, revision, error, window, cx,
                    );
                }
            }
            result => {
                let close = self
                    .security
                    .public_key_prompt()
                    .and_then(|prompt| prompt.dialog.as_ref())
                    .is_some_and(|dialog| dialog.is_top(window, cx));
                self.security.finish_public_key_request(request_id, &key_id);
                self.security.invalidate_public_key_copy();
                if close {
                    window.close_nya_dialog(cx);
                }
                match result {
                    Ok((_, Ok(public))) => {
                        self.copy_text_with_feedback_at(
                            Some(origin),
                            "copy-public-key",
                            public,
                            cx,
                        );
                        self.security.set_status(t!("common.copied").to_string());
                    }
                    error => {
                        let message = match error {
                            Err(message) => message,
                            _ => t!("securityAuth.publicKeyCopyFailed").to_string(),
                        };
                        self.security.set_status(message);
                        self.notify_operation_at(
                            Some(origin),
                            "copy-public-key",
                            nyaterm_ui::notification::NyaNotificationKind::Error,
                            t!("common.copyFailed").to_string(),
                            cx,
                        );
                    }
                }
            }
        }
        cx.notify();
    }

    fn open_public_key_passphrase(
        &mut self,
        request_id: u64,
        key_id: String,
        revision: u64,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| NyaInputState::new(cx, "").masked(true));
        self.security.show_public_key_prompt(
            request_id,
            key_id.clone(),
            revision,
            input.clone(),
            error,
        );
        let cancel_key_id = key_id.clone();
        let dialog = self.open_cancellable_form_dialog(
            (
                t!("securityAuth.publicKeyPassphraseTitle").to_string(),
                420.,
                t!("securityAuth.copyPublicKey").to_string(),
                move |app, _, cx| app.public_key_passphrase_view(request_id, cx),
                move |app, window, cx| {
                    if app.security.public_key_request_matches(request_id, &key_id) {
                        app.submit_public_key_passphrase(window, cx);
                    }
                    false
                },
                move |app, cx| {
                    if app
                        .security
                        .public_key_request_matches(request_id, &cancel_key_id)
                    {
                        app.security.invalidate_public_key_copy();
                        cx.notify();
                    }
                },
                move |app| {
                    app.security
                        .public_key_prompt()
                        .is_none_or(|prompt| prompt.request_id != request_id || prompt.busy)
                },
            ),
            window,
            cx,
        );
        if let Some(prompt) = self.security.public_key_prompt_mut() {
            prompt.dialog = Some(dialog);
        }
        window.focus(&input.read(cx).focus_handle(), cx);
        cx.notify();
    }

    pub(in crate::features) fn submit_public_key_passphrase(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.security.public_key_prompt_mut() else {
            return;
        };
        if prompt.busy {
            return;
        }
        let passphrase: SecretString = prompt.input.read(cx).value(cx).into();
        prompt.input.update(cx, |input, cx| {
            input.set_content("", cx);
            input.set_disabled(true, cx);
        });
        prompt.busy = true;
        prompt.error = None;
        let (request_id, key_id, revision) =
            (prompt.request_id, prompt.key_id.clone(), prompt.revision);
        self.run_public_key_copy(
            request_id,
            key_id,
            Some(passphrase),
            Some(revision),
            window,
            cx,
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
