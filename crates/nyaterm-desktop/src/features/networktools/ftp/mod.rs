//! FTP configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::{App, Context, PathPromptOptions, SharedString};
use nyaterm_core::models::networktools::{
    DEFAULT_FTP_BIND_ADDRESS, FtpSettings, NetworkToolsSettings,
};
use nyaterm_store::StoreDomain;
use nyaterm_transport::networktools::NetworkToolKind;
use nyaterm_transport::networktools::runtime::RuntimeCommand;
use nyaterm_ui::notification::NyaNotificationKind;
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::ids;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Ftp;

/// Input ids are namespaced by service so two configuration windows can use the
/// shared text input registry without sharing field state.
pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NyaTermApp {
    fn prompt_ftp_root_dir(&mut self, cx: &mut Context<Self>) {
        if !self.networktools.is_config_open(KIND) {
            return;
        }
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("networktools.common.field.rootDir").to_string(),
            )),
        };
        let receiver = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let selected = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                let Some(path) = selected else {
                    return;
                };
                if !this.networktools.is_config_open(KIND) {
                    return;
                }
                let path = path.display().to_string();
                this.networktools.ftp_draft_mut().root_dir = path.clone();
                this.reset_text_input(&config_input_id("root"), &path, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reset_ftp_config_draft(&mut self, cx: &mut Context<Self>) {
        let mut defaults = FtpSettings::default();
        if let Some(directory) = super::default_networktools_share_dir() {
            defaults.root_dir = directory.display().to_string();
        }
        let draft = defaults.clone();
        self.networktools.set_ftp_draft(draft);
        self.reset_text_input(&config_input_id("port"), &defaults.port.to_string(), cx);
        self.reset_text_input(&config_input_id("root"), &defaults.root_dir, cx);
        self.reset_text_input(&config_input_id("username"), &defaults.username, cx);
        self.reset_text_input(&config_input_id("password"), "", cx);
        self.reset_text_input(
            &config_input_id("timeout"),
            &defaults.io_timeout_secs.to_string(),
            cx,
        );
        self.reset_text_input(
            &config_input_id("idle-timeout"),
            &defaults.idle_timeout_secs.to_string(),
            cx,
        );
        self.reset_text_input(
            &config_input_id("connections"),
            &defaults.max_connections.to_string(),
            cx,
        );
        self.reset_text_input(&config_input_id("passive-min"), "0", cx);
        self.reset_text_input(&config_input_id("passive-max"), "0", cx);
        self.networktools.set_status_message(KIND, None);
        cx.notify();
    }

    pub(in crate::features) fn save_ftp_config(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);
        if self.networktools.is_busy(KIND) || !self.networktools.is_config_open(KIND) {
            return;
        }
        let mut draft = self.networktools.ftp_draft();
        let port_value = self.ftp_config_input_value("port", cx).unwrap_or_default();
        let root_value = self.ftp_config_input_value("root", cx).unwrap_or_default();
        let username_value = self
            .ftp_config_input_value("username", cx)
            .unwrap_or_default();
        let password_value = self
            .ftp_config_input_value("password", cx)
            .unwrap_or_default();
        let timeout_value = self
            .ftp_config_input_value("timeout", cx)
            .unwrap_or_default();
        let idle_value = self
            .ftp_config_input_value("idle-timeout", cx)
            .unwrap_or_default();
        let connections_value = self
            .ftp_config_input_value("connections", cx)
            .unwrap_or_default();
        let passive_min_value = self
            .ftp_config_input_value("passive-min", cx)
            .unwrap_or_default();
        let passive_max_value = self
            .ftp_config_input_value("passive-max", cx)
            .unwrap_or_default();
        // A blank password field means "keep the stored digest"; only a typed
        // value replaces it, so editing the port never rewrites the credential.
        let password_configured =
            !draft.password_hash.trim().is_empty() || !password_value.trim().is_empty();
        // Render-time validation has already disabled Save for pure parse
        // errors; repeat it here because the button state can lag behind the
        // latest keystroke.
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &username_value,
            password_configured,
            draft.allow_anonymous,
            &timeout_value,
            &idle_value,
            &connections_value,
            &passive_min_value,
            &passive_max_value,
            None,
        );
        if errors.any() {
            cx.notify();
            return;
        }

        let (
            Ok(port),
            Ok(io_timeout_secs),
            Ok(idle_timeout_secs),
            Ok(max_connections),
            Ok(passive_min),
            Ok(passive_max),
        ) = (
            port_value.trim().parse::<u16>(),
            timeout_value.trim().parse::<u8>(),
            idle_value.trim().parse::<u16>(),
            connections_value.trim().parse::<u16>(),
            passive_min_value.trim().parse::<u16>(),
            passive_max_value.trim().parse::<u16>(),
        )
        else {
            cx.notify();
            return;
        };
        draft.bind_address = if draft.bind_address.trim().is_empty() {
            DEFAULT_FTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.root_dir = root_value.trim().to_string();
        draft.port = port;
        draft.io_timeout_secs = io_timeout_secs;
        draft.idle_timeout_secs = idle_timeout_secs;
        draft.max_connections = max_connections;
        draft.passive_port_min = passive_min;
        draft.passive_port_max = passive_max;
        draft.username = username_value.trim().to_string();
        if draft.username.is_empty() {
            draft.set_password("");
        } else if !password_value.trim().is_empty() {
            draft.set_password(&password_value);
        }

        let result = self
            .networktools
            .settings_with_draft(NetworkToolDraft::Ftp(draft.clone()))
            .validate()
            .map_err(|error| {
                t!(
                    "networktools.common.error.invalid",
                    message = error.to_string()
                )
                .to_string()
            });
        if let Err(message) = result {
            self.networktools.set_status_message(KIND, Some(message));
            cx.notify();
            return;
        }
        if !self.networktools.begin_operation(KIND) {
            return;
        }
        let revision = self.networktools.config_revision(KIND);
        let was_running = self.networktools.is_running(KIND);
        let probe = cx.background_executor().spawn(async move {
            let usable = std::fs::read_dir(&draft.root_dir).is_ok();
            (draft, usable)
        });
        cx.spawn(async move |this, cx| {
            let (draft, usable) = probe.await;
            let _ = this.update(cx, |this, cx| {
                if !this.networktools.config_matches(KIND, revision) {
                    this.networktools.finish_operation(KIND);
                    cx.notify();
                    return;
                }
                this.networktools
                    .set_root_dir_probe(KIND, draft.root_dir.clone(), usable);
                if !usable {
                    this.networktools.finish_operation(KIND);
                    cx.notify();
                    return;
                }
                this.persist_ftp_config(draft, revision, was_running, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn persist_ftp_config(
        &mut self,
        draft: FtpSettings,
        revision: u64,
        was_running: bool,
        cx: &mut Context<Self>,
    ) {
        let settings = self
            .networktools
            .settings_with_draft(NetworkToolDraft::Ftp(draft));
        let queued = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.save_networktools_settings(settings)
            }),
            move |this, event, cx| {
                this.apply_ftp_save_result(event.outcome, revision, was_running, cx)
            },
            cx,
        );
        if !queued {
            self.networktools.finish_operation(KIND);
            self.networktools.set_status_message(
                KIND,
                Some(t!("networktools.common.status.saveFailed").to_string()),
            );
            cx.notify();
        }
    }

    fn apply_ftp_save_result(
        &mut self,
        outcome: Result<NetworkToolsSettings, nyaterm_store::StoreOperationError>,
        revision: u64,
        was_running: bool,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(settings) => {
                let draft = settings.ftp.clone();
                // Persistence succeeds before the draft becomes saved
                // state or a running service is interrupted.
                self.networktools.apply_saved_settings(settings);
                if self.networktools.config_matches(KIND, revision) {
                    self.networktools.set_ftp_draft(draft);
                    self.networktools.commit_config_edits(KIND);
                }
                if was_running {
                    self.networktools.close_on_restart(KIND, revision);
                    let command =
                        RuntimeCommand::Restart(KIND, self.networktools_runtime_settings());
                    if let Err(message) = self.networktools.submit(command) {
                        self.networktools.take_close_on_restart(KIND);
                        self.networktools.finish_operation(KIND);
                        self.networktools_operation_failed(KIND, message, cx);
                    }
                } else {
                    self.networktools.finish_operation(KIND);
                    self.networktools.set_status_message(KIND, None);
                    if self.networktools.config_matches(KIND, revision) {
                        self.end_networktools_config_session(KIND, false, cx);
                    }
                }
            }
            Err(error) => {
                self.networktools.finish_operation(KIND);
                let message = format!("{}: {error}", t!("networktools.common.status.saveFailed"));
                self.networktools
                    .set_status_message(KIND, Some(message.clone()));
                self.notify_background_operation(
                    ids::status_notification(KIND),
                    NyaNotificationKind::Error,
                    message,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn ftp_config_input_value(&self, field: &str, cx: &App) -> Option<String> {
        self.existing_text_input(config_input_id(field))
            .map(|input| input.read(cx).value(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{FtpSettings, NetworkToolsSettings};
    use nyaterm_core::test_support::TestTempDir;

    use super::KIND;
    use crate::features::NyaTermApp;
    use crate::features::networktools::state::NetworkToolDraft;
    use crate::features::test_support::app_with_visible_local_session;

    fn wait_for_operation(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let busy = cx.update_entity(app, |app, cx| {
                app.drain_networktools_events(cx);
                app.networktools.is_busy(KIND)
            });
            if !busy {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "network tools operation did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn start(cx: &mut TestAppContext, dir: &TestTempDir) -> Entity<NyaTermApp> {
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-ftp-save");
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        cx.update_entity(&app, |app, cx| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                ftp: FtpSettings {
                    bind_address: "127.0.0.1".into(),
                    port,
                    root_dir: dir.path().display().to_string(),
                    ..FtpSettings::default()
                },
                ..NetworkToolsSettings::default()
            });
            app.toggle_networktools_service(KIND, cx);
        });
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert!(app.networktools.is_running(KIND));
            app.networktools.begin_window_open(KIND);
            app.networktools.begin_config_edit(KIND);
        });
        app
    }

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: FtpSettings) {
        let (task, revision) = cx.update_entity(app, |app, _| {
            let revision = app.networktools.config_revision(KIND);
            assert!(app.networktools.begin_operation(KIND));
            let settings = app
                .networktools
                .settings_with_draft(NetworkToolDraft::Ftp(draft));
            let task = app
                .store_ui
                .try_submit(
                    0,
                    nyaterm_store::store_mutation(
                        nyaterm_store::StoreDomain::Settings,
                        move |store| store.save_networktools_settings(settings),
                    ),
                )
                .unwrap();
            (task, revision)
        });
        let event = futures::executor::block_on(task);
        cx.update_entity(app, |app, cx| {
            app.apply_ftp_save_result(event.outcome, revision, true, cx)
        });
    }

    fn shutdown(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
        let cleanup = cx.update_entity(app, |app, cx| app.shutdown_blocking_jobs(cx));
        cleanup.detach();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_failed_save_preserves_saved_settings_the_running_service_and_the_window(
        cx: &mut TestAppContext,
    ) {
        let dir = TestTempDir::new("nyaterm-networktools-ftp-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.ftp.clone();
        invalid.port = 0; // The real store rejects before changing its document.
        complete_save(cx, &app, invalid);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert_eq!(app.networktools.settings(), &before);
            assert!(app.networktools.is_running(KIND));
            assert!(app.networktools.is_config_open(KIND));
            assert!(app.networktools.status_message(KIND).is_some());
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn saving_ftp_settings_keeps_the_tftp_service_configuration(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ftp-save");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut draft = before.ftp.clone();
        draft.port = 2121;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            let settings = app.networktools.settings();
            assert_eq!(settings.ftp.port, 2121);
            assert_eq!(settings.tftp, before.tftp);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn cancelling_a_draft_restores_the_saved_ftp_settings(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ftp-cancel");
        let app = start(cx, &dir);
        let saved = cx.update_entity(&app, |app, _| app.networktools.settings().ftp.clone());
        cx.update_entity(&app, |app, _| {
            app.networktools.ftp_draft_mut().port = 2121;
            app.networktools.ftp_draft_mut().allow_upload = true;
            assert_eq!(app.networktools.ftp_draft().port, 2121);
            app.networktools.discard_config_edits(KIND);
            assert_eq!(app.networktools.ftp_draft(), saved);
        });
        shutdown(cx, &app);
    }
}
