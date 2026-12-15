//! FTP configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::{App, Context, PathPromptOptions, SharedString};
use nyaterm_core::models::networktools::{DEFAULT_FTP_BIND_ADDRESS, FtpSettings};
use nyaterm_transport::networktools::NetworkToolKind;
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
        let defaults = FtpSettings::default();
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
        let password_value = zeroize::Zeroizing::new(
            self.ftp_config_input_value("password", cx)
                .unwrap_or_default(),
        );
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
        draft.allow_overwrite &= draft.allow_upload;
        if !self.networktools.begin_operation(KIND) {
            return;
        }
        let revision = self.networktools.config_revision(KIND);
        let was_running = self.networktools.is_running(KIND);
        let probe = cx.background_executor().spawn(async move {
            let usable = std::fs::read_dir(&draft.root_dir).is_ok();
            if draft.username.is_empty() {
                draft.set_password("");
            } else if usable && !password_value.trim().is_empty() {
                draft.set_password(&password_value);
            }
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
                this.persist_networktools_config(
                    NetworkToolDraft::Ftp(draft),
                    revision,
                    was_running,
                    cx,
                );
            });
        })
        .detach();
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
    use nyaterm_transport::networktools::NetworkToolEvent;

    use super::KIND;
    use crate::features::NyaTermApp;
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
            let task = app
                .store_ui
                .try_submit(
                    0,
                    nyaterm_store::store_mutation(
                        nyaterm_store::StoreDomain::Settings,
                        move |store| {
                            store.update_networktools_settings(|settings| settings.ftp = draft)
                        },
                    ),
                )
                .unwrap();
            (task, revision)
        });
        let event = futures::executor::block_on(task);
        cx.update_entity(app, |app, cx| {
            app.apply_networktools_save_result(KIND, event.outcome, revision, true, cx)
        });
    }

    fn shutdown(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
        let cleanup = cx.update_entity(app, |app, cx| app.shutdown_blocking_jobs(cx));
        cleanup.detach();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn delayed_listener_events_preserve_a_newer_save_error(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ftp-late-events");
        let app = app_with_visible_local_session(cx, dir.path(), "ftp-late-events");
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .set_status_message(KIND, Some("save failed".into()));
            for event in [
                NetworkToolEvent::Started {
                    kind: KIND,
                    generation: 1,
                    addr: "127.0.0.1:2121".parse().unwrap(),
                },
                NetworkToolEvent::Stopped {
                    kind: KIND,
                    generation: 1,
                },
            ] {
                app.apply_networktools_event(event, cx);
                assert_eq!(app.networktools.status_message(KIND), Some("save failed"));
            }
        });
        shutdown(cx, &app);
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
