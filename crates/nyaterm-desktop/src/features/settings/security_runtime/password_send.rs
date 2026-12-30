use gpui::{Context, Window};
use nyaterm_core::SecretString;
use nyaterm_core::models::credentials::DecryptedSavedPassword;
use nyaterm_i18n::t;
use nyaterm_transport::SessionKind;

use crate::features::NyaTermApp;
use crate::models::SecurityUnlockAction;
use crate::models::security::SecurityPasswordSendRequest;

use super::passwords::SecurityPasswordLoadAction;

impl NyaTermApp {
    fn password_send_target_available(&self, session_id: &str) -> bool {
        !self.security.screen_locked()
            && !self.active_terminal_input_blocked()
            && self.session.active_id() == Some(session_id)
            && self.session.input_instance(session_id).is_some()
            && self.ensure_terminal_input_allowed(session_id).is_ok()
            && self.session.metadata(session_id).is_some_and(|metadata| {
                metadata.ssh_runtime_mode()
                    != Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp)
            })
            && self
                .session
                .session_info(session_id)
                .is_some_and(|session| {
                    matches!(
                        session.kind,
                        SessionKind::Ssh
                            | SessionKind::LocalPty
                            | SessionKind::Mosh
                            | SessionKind::Et
                            | SessionKind::Telnet
                            | SessionKind::RawTcp
                            | SessionKind::Serial
                            | SessionKind::AdbShell
                    )
                })
    }

    fn begin_security_password_send(
        &mut self,
        password_id: String,
    ) -> Option<SecurityPasswordSendRequest> {
        let session_id = self.session.active_id_owned()?;
        if !self.password_send_target_available(&session_id) {
            return None;
        }
        Some(SecurityPasswordSendRequest {
            request_id: self.security.begin_password_send(),
            password_id,
            input_instance: self.session.input_instance(&session_id)?,
            session_id,
            selection_generation: self.session.selection_generation(),
            access_stamp: self.credential_access_stamp(),
        })
    }

    pub(in crate::features) fn send_security_password_to_session(
        &mut self,
        password_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.begin_security_password_send(password_id) else {
            self.security
                .set_status(t!("passwordManager.sendUnavailable"));
            cx.notify();
            return;
        };
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::SendPassword(request.clone())),
        ) {
            return;
        }
        self.resume_security_password_send(request, cx);
    }

    fn password_send_is_authorized(&self, request: &SecurityPasswordSendRequest) -> bool {
        self.security.password_send_is_current(request.request_id)
            && self.security.secrets_unlocked()
            && self.credential_access_stamp() == request.access_stamp
            && self.session.selection_generation() == request.selection_generation
            && self.session.input_instance(&request.session_id) == Some(request.input_instance)
            && self.password_send_target_available(&request.session_id)
    }

    fn cancel_security_password_send(
        &mut self,
        request: &SecurityPasswordSendRequest,
        cx: &mut Context<Self>,
    ) {
        // An obsolete completion must not consume a newer click's authorization.
        self.security.finish_password_send(request.request_id);
        self.security
            .set_status(t!("passwordManager.sendCancelled"));
        cx.notify();
    }

    pub(super) fn resume_security_password_send(
        &mut self,
        request: SecurityPasswordSendRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.password_send_is_authorized(&request) {
            self.cancel_security_password_send(&request, cx);
            return;
        }
        if let Some(value) = self
            .security
            .revealed_password(&request.password_id)
            .map(SecretString::from)
        {
            self.send_security_password_value(&request, value, cx);
        } else {
            self.load_security_password(
                request.password_id.clone(),
                SecurityPasswordLoadAction::Send(request),
                cx,
            );
        }
    }

    pub(super) fn finish_security_password_load(
        &mut self,
        request: &SecurityPasswordSendRequest,
        result: Result<Option<DecryptedSavedPassword>, String>,
        cx: &mut Context<Self>,
    ) {
        if !self.password_send_is_authorized(request) {
            self.cancel_security_password_send(request, cx);
            return;
        }
        match result {
            Ok(Some(entry)) => {
                self.send_security_password_value(request, entry.password.unwrap_or_default(), cx);
            }
            _ => {
                self.security.finish_password_send(request.request_id);
                self.security.set_status(t!("passwordManager.sendFailed"));
                cx.notify();
            }
        }
    }

    fn send_security_password_value(
        &mut self,
        request: &SecurityPasswordSendRequest,
        value: SecretString,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.password_send_is_authorized(request) {
            self.cancel_security_password_send(request, cx);
            return false;
        }
        // Consume before writing: errors and repeated callbacks must never retry a secret.
        self.security.finish_password_send(request.request_id);
        if value.expose_secret().is_empty() {
            self.security.set_status(t!("secretUnlock.emptySecret"));
            cx.notify();
            return false;
        }
        // This path excludes sync fanout, recording, history and suggestion tracking,
        // even when the terminal's prompt has not been recognized as sensitive.
        let sent = self.send_sensitive_input_to_session(
            &request.session_id,
            value.expose_secret().as_bytes(),
            cx,
        );
        if sent {
            self.security
                .set_status(t!("passwordManager.sendSucceeded"));
        } else {
            self.security.set_status(t!("passwordManager.sendFailed"));
        }
        cx.notify();
        sent
    }
}

#[cfg(test)]
mod tests;
