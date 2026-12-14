mod work;

use gpui::{AppContext as _, Context, Window};
use nyaterm_core::{SecretString, SshKey};
use nyaterm_transport::ssh_keys::SshPrivateKeyFormat;
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInputEvent, NyaInputKind, NyaInputState};
use rust_i18n::t;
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
            self.open_key_tools(Some(key), window, cx);
        }
    }

    pub(in crate::features) fn open_key_tools(
        &mut self,
        target: Option<SshKey>,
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
        let generating = target.is_none();
        let name = cx.new(|cx| NyaInputState::new(cx, ""));
        let password = cx.new(|cx| NyaInputState::new(cx, "").kind(NyaInputKind::Secret));
        let changes = cx.subscribe(&password, |this, _, event: &NyaInputEvent, cx| {
            if let NyaInputEvent::Changed(value) = event {
                if value.is_empty()
                    && let Some(state) = &mut this.security.key_tools
                {
                    state.remember = false;
                    state
                        .confirm
                        .update(cx, |input, cx| input.discard_content(cx));
                }
                cx.notify();
            }
        });
        let active = Arc::new(AtomicBool::new(true));
        let identity = active.clone();
        let title = if generating {
            t!("securityAuth.generateKey")
        } else {
            t!("securityAuth.exportKey")
        };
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
                            && (state.generating() || state.retry.is_some())
                        {
                            let public = state.retry.as_ref().is_some_and(|(public, _)| *public);
                            app.submit_key_tools(public, window, cx);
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
            name: name.clone(),
            password,
            _changes: changes,
            comment: cx.new(|cx| NyaInputState::new(cx, "")),
            confirm: cx.new(|cx| NyaInputState::new(cx, "").kind(NyaInputKind::Secret)),
            algorithm: Default::default(),
            format: if generating {
                SshPrivateKeyFormat::OpenSsh
            } else {
                SshPrivateKeyFormat::Original
            },
            remember: false,
            save_file: false,
            busy: false,
            error: None,
            exported: false,
            target,
            summary: None,
            retry: None,
        });
        if generating {
            window.focus(&name.read(cx).focus_handle(), cx);
        }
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
        let operation = if public && let Some(summary) = &state.summary {
            Operation::SavePublic(summary.public.clone())
        } else if let Some(target) = &state.target {
            Operation::Export {
                snapshot: target.clone(),
                public,
            }
        } else if state.generating() {
            let name = state.name.read(cx).value(cx).trim().to_owned();
            let comment = state.comment.read(cx).value(cx);
            let confirm = SecretString::from(state.confirm.read(cx).value(cx));
            if let Err(error) = work::validate(&name, &comment, &password, &confirm) {
                state.error = Some(t!(error.message()).into_owned());
                cx.notify();
                return;
            }
            Operation::Generate {
                name,
                comment,
                algorithm: state.algorithm,
                remember: state.remember,
            }
        } else {
            state.error = Some(t!("securityAuth.keyChanged").into_owned());
            cx.notify();
            return;
        };
        let request = Request {
            operation,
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
        let picker = (retry.is_none() && (state.save_file || !state.generating())).then(|| {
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
                if result.as_ref().is_ok_and(|out| out.generated.is_some()) {
                    this.refresh_security_catalog(cx);
                    this.request_shared_state_refresh(
                        crate::app_shell::SharedStateDomain::Security,
                        cx,
                    );
                }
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
        for input in [&self.name, &self.comment, &self.password, &self.confirm] {
            input.update(cx, |input, cx| input.set_disabled(busy, cx));
        }
    }

    fn finish(&mut self, result: Result<Outcome, Failure>, cx: &mut Context<NyaTermApp>) {
        self.set_busy(false, cx);
        let file = result.and_then(|out| {
            if let Some((target, summary)) = out.generated {
                self.target = target;
                self.summary = Some(summary);
            }
            out.file
        });
        if !self.generating() {
            self.password
                .update(cx, |input, cx| input.discard_content(cx));
            self.confirm
                .update(cx, |input, cx| input.discard_content(cx));
        }

        match file {
            Ok(saved) => self.exported = saved,
            Err(error) => self.error = Some(t!(error.message()).into_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::nya_root;
    use std::sync::atomic::Ordering;

    struct Workspace;
    impl Render for Workspace {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn key_tools_validate_before_start_and_invalidate_on_lock(cx: &mut TestAppContext) {
        let root = TestTempDir::new("nyaterm-generate-key");
        let app = app_with_visible_local_session(cx, &root, "key-tools");
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|_| Workspace);
            nya_root(workspace, window, cx)
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_key_tools(None, window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                let state = app.security.key_tools.as_ref().unwrap();
                assert!(state.password.read(cx).is_masked() && state.confirm.read(cx).is_masked());
                assert!(!state.remember && !state.save_file);
                let active = state.active.clone();
                app.submit_key_tools(false, window, cx);
                let state = app.security.key_tools.as_ref().unwrap();
                assert!(state.error.is_some() && !state.busy);
                app.lock_security_secrets(window, cx);
                assert!(app.security.key_tools.is_none());
                assert!(!active.load(Ordering::Acquire));
            });
        });
    }
}
