use rust_i18n::t;

use gpui::{Context, Window};

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::models::SecurityAuthTab;

use super::jobs::{SecurityStoreLocation, load_security_catalog};

impl NyaTermApp {
    pub(in crate::features) fn open_security_delete_dialog(
        &mut self,
        kind: SecurityAuthTab,
        id: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == SecurityAuthTab::KnownHosts {
            self.request_delete_security_known_host(id, label, window, cx);
            return;
        }
        let (title_key, description_key) = match kind {
            SecurityAuthTab::Keys => ("settings.deleteKey", "settings.deleteKeyConfirm"),
            SecurityAuthTab::Passwords => (
                "passwordManager.deleteTitle",
                "passwordManager.deleteConfirm",
            ),
            SecurityAuthTab::Credentials => (
                "credentialManager.deleteTitle",
                "credentialManager.deleteConfirm",
            ),
            SecurityAuthTab::Otp => ("otpManager.deleteTitle", "otpManager.deleteConfirm"),
            SecurityAuthTab::KnownHosts => (
                "securityAuth.deleteKnownHost",
                "securityAuth.deleteKnownHostConfirm",
            ),
        };
        let mut message = t!(description_key, name = label).to_string();
        if kind == SecurityAuthTab::Passwords {
            let mut references = self
                .connection_state
                .connections()
                .iter()
                .filter(|connection| {
                    connection.auth.as_ref().is_some_and(|auth| {
                        auth.account_id.as_deref() == Some(id.as_str())
                            || auth.password_id.as_deref() == Some(id.as_str())
                    })
                })
                .map(|connection| connection.name.as_str())
                .collect::<Vec<_>>();
            references.extend(
                self.security
                    .credentials()
                    .iter()
                    .filter(|credential| {
                        credential.auth_source
                            == nyaterm_core::models::credentials::CredentialAuthSource::Account
                            && credential.account_id.as_deref() == Some(id.as_str())
                    })
                    .map(|credential| credential.name.as_str()),
            );

            if !references.is_empty() {
                message.push_str("\n\n");
                message.push_str(&t!(
                    "passwordManager.referencedBy",
                    names = references.join("\n")
                ));
            }
        }
        self.open_confirm_dialog(
            (
                t!(title_key).to_string(),
                message,
                t!("common.delete").to_string(),
                true,
                move |app, window, cx| {
                    app.delete_security_item(kind, id.clone(), label.clone(), window, cx)
                },
            ),
            window,
            cx,
        );
    }

    fn delete_security_item(
        &mut self,
        kind: SecurityAuthTab,
        id: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let request_item_id = id.clone();
        let request_id = self.security.begin_delete_request(id.clone());
        let scheduler = self.blocking_jobs.clone();
        let origin_window = Some(window.window_handle());
        cx.spawn_in(window, async move |this, cx| {
            let task = scheduler.submit_task("security-item-delete", move |_| {
                let store = location.open()?;
                match kind {
                    SecurityAuthTab::Keys => store.delete_ssh_key(&id),
                    SecurityAuthTab::Passwords => store.delete_password(&id),
                    SecurityAuthTab::Credentials => store.delete_credential(&id),
                    SecurityAuthTab::Otp => store.delete_otp_entry(&id),
                    SecurityAuthTab::KnownHosts => store.delete_known_host(&id),
                }
                .map_err(|error| error.to_string())?;
                load_security_catalog(&store)
            });
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if !this
                    .security
                    .finish_delete_request(request_id, &request_item_id)
                {
                    return;
                }
                match result {
                    Ok(catalog) => {
                        let released_username = (kind == SecurityAuthTab::Passwords)
                            .then(|| this.editor_account_username_if_following(&request_item_id))
                            .flatten();
                        this.security
                            .clear_revealed_for_deleted(kind, &request_item_id);
                        this.security.replace_catalog_state(catalog);
                        if let Some(username) = released_username {
                            this.adopt_released_account_username(&username, cx);
                        }
                        this.reconcile_open_editor_password_source();
                        this.request_shared_state_refresh(
                            crate::app_shell::SharedStateDomain::Security,
                            cx,
                        );
                        let status = format!("{label} deleted");
                        this.security.set_status(status.clone());
                        this.shell.set_status(status);
                        this.notify_operation_at(
                            origin_window,
                            "security-delete",
                            nyaterm_ui::notification::NyaNotificationKind::Success,
                            t!("common.deletingSuccess").to_string(),
                            cx,
                        );
                    }
                    Err(error) => {
                        this.security.set_status(error);
                        this.notify_operation_at(
                            origin_window,
                            "security-delete",
                            nyaterm_ui::notification::NyaNotificationKind::Error,
                            t!("common.operationFailed").to_string(),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}
