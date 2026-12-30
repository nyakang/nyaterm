pub(super) mod work;

use gpui::{AppContext as _, Context, Window};
use nyaterm_core::{SecretString, SshKey};
use nyaterm_i18n::t;
use nyaterm_transport::ssh_keys::SshPrivateKeyFormat;
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInputKind, NyaInputState};
use std::sync::{Arc, atomic::AtomicBool};

use super::jobs::SecurityStoreLocation;
use crate::features::{
    NyaTermApp, runtime_jobs::await_blocking_job, settings::key_tools::KeyTools,
};
use crate::models::SecurityUnlockAction;
use work::{Failure, Operation, Outcome, Request};

impl NyaTermApp {
    pub(in crate::features) fn open_key_export(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.require_security_secrets_unlocked(
            window,
            cx,
            Some(SecurityUnlockAction::ExportKey(id.clone())),
        ) {
            return;
        }
        if let Some(key) = self
            .security
            .ssh_keys()
            .iter()
            .find(|k| k.id == id)
            .cloned()
        {
            self.open_key_export_dialog(key, window, cx);
        }
    }

    fn open_key_export_dialog(
        &mut self,
        target: SshKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .security
            .key_tools
            .as_ref()
            .is_some_and(|s| s.dialog.is_active())
        {
            return;
        }
        let password = cx.new(|cx| NyaInputState::new(cx, "").kind(NyaInputKind::Secret));
        let active = Arc::new(AtomicBool::new(true));
        let identity = active.clone();
        let title = t!("securityAuth.exportKey");
        let content =
            self.reactive_dialog_content(|app, window, cx| app.key_tools_view(window, cx), cx);
        let app = cx.entity().downgrade();
        let dialog = window.open_tracked_nya_dialog(cx, move |dialog, window, _| {
            let submit = app.clone();
            let app = app.clone();
            let identity = identity.clone();
            dialog
                .title(title.clone())
                .width((f32::from(window.viewport_size().width) - 24.).clamp(1., 560.))
                .overlay_closable(false)
                .content(content.clone())
                .on_ok(move |_, window, cx| {
                    let _ = submit.update(cx, |app, cx| {
                        if let Some(state) = &app.security.key_tools
                            && let Some((public, _)) = &state.retry
                        {
                            app.submit_key_tools(*public, window, cx);
                        }
                    });
                    false
                })
                .on_close(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app
                            .security
                            .key_tools
                            .as_ref()
                            .is_some_and(|s| Arc::ptr_eq(&s.active, &identity))
                        {
                            app.security.key_tools = None;
                            cx.notify();
                        }
                    });
                })
        });
        self.security.key_tools = Some(KeyTools {
            dialog,
            active,
            password,
            format: SshPrivateKeyFormat::Original,
            busy: false,
            error: None,
            exported: false,
            target,
            retry: None,
        });
        cx.notify();
    }

    pub(in crate::features) fn submit_key_tools(
        &mut self,
        public: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.security.key_tools.as_mut() else {
            return;
        };
        if state.busy || !state.dialog.is_top(window, cx) {
            return;
        }
        let password = SecretString::from(state.password.read(cx).value(cx));
        let request = Request {
            operation: Operation::Export {
                snapshot: state.target.clone(),
                public,
            },
            password,
            format: state.format,
        };
        state.set_busy(true, cx);
        state.error = None;
        state.exported = false;
        let active = state.active.clone();
        let retry = state
            .retry
            .take()
            .filter(|(was_public, _)| *was_public == public)
            .map(|(_, path)| path);
        let picker = retry.is_none().then(|| {
            cx.prompt_for_new_path(self.runtime.config_dir(), Some(&state.file_name(public)))
        });
        let location = SecurityStoreLocation::new(self.store_blocking_client());
        let scheduler = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker {
                Some(picker) => match picker.await {
                    Ok(Ok(Some(path))) => Some(path),
                    other => {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(state) = this
                                .security
                                .key_tools
                                .as_mut()
                                .filter(|s| Arc::ptr_eq(&s.active, &active))
                            {
                                state.set_busy(false, cx);
                                if !matches!(other, Ok(Ok(None))) {
                                    state.error =
                                        Some(t!("securityAuth.keyFileFailed").into_owned());
                                }
                                cx.notify();
                            }
                        });
                        return;
                    }
                },
                None => retry,
            };
            let retry_path = path.clone();
            let token = active.clone();
            let task = scheduler.submit_task("ssh-key-tools", move |_| {
                request.run(
                    location.open().map_err(|_| Failure::Generate)?,
                    path.as_deref(),
                    &token,
                )
            });
            let result = await_blocking_job(task)
                .await
                .unwrap_or(Err(Failure::Generate));
            let _ = this.update(cx, |this, cx| {
                if let Some(state) = this
                    .security
                    .key_tools
                    .as_mut()
                    .filter(|s| Arc::ptr_eq(&s.active, &active) && s.dialog.is_active())
                {
                    if matches!(result, Err(Failure::Password)) {
                        state.retry = retry_path.map(|path| (public, path));
                    }
                    state.finish(result, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl KeyTools {
    fn set_busy(&mut self, busy: bool, cx: &mut Context<NyaTermApp>) {
        self.busy = busy;
        self.password
            .update(cx, |input, cx| input.set_disabled(busy, cx));
    }

    fn finish(&mut self, result: Result<Outcome, Failure>, cx: &mut Context<NyaTermApp>) {
        self.set_busy(false, cx);
        let file = result.and_then(|out| out.file);
        self.password
            .update(cx, |input, cx| input.discard_content(cx));

        match file {
            Ok(saved) => self.exported = saved,
            Err(error) => self.error = Some(t!(error.message()).into_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::settings::security_state::SecurityCatalogState;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div};
    use nyaterm_core::{SshKey, test_support::TestTempDir};
    use nyaterm_ui::nya_root;
    use std::sync::atomic::Ordering;

    struct Workspace;
    impl Render for Workspace {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn key_export_dialog_invalidates_active_token_on_lock(cx: &mut TestAppContext) {
        let root = TestTempDir::new("nyaterm-export-key");
        let app = app_with_visible_local_session(cx, &root, "key-export");
        app.update(cx, |app, cx| {
            let mut summary = app.settings.summary().clone();
            summary.has_master_password = true;
            app.settings.replace_summary(summary);
            app.sync_component_theme(cx);
            app.security
                .replace_catalog_state(SecurityCatalogState::new(
                    vec![SshKey {
                        id: "saved-key".into(),
                        name: "Saved Key".into(),
                        sort_order: 0,
                        key: None,
                        cert: None,
                        passphrase: None,
                        key_file_path: None,
                        cert_file_path: None,
                        has_key_data: true,
                        has_cert_data: false,
                    }],
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                ));
        });
        let (_, ref mut cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|_| Workspace);
            nya_root(workspace, window, cx)
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_key_export("saved-key".into(), window, cx)
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                let state = app.security.key_tools.as_ref().unwrap();
                assert!(state.password.read(cx).is_masked());
                let active = state.active.clone();
                app.lock_security_secrets(window, cx);
                assert!(app.security.key_tools.is_none());
                assert!(!active.load(Ordering::Acquire));
            });
        });
    }
}
