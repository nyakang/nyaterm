//! Telnet configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::{App, Context, PathPromptOptions, SharedString};
use nyaterm_core::models::networktools::{DEFAULT_TELNET_BIND_ADDRESS, TelnetSettings};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::NetworkToolKind;

use crate::features::NyaTermApp;
use crate::features::networktools::common::ids;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Telnet;

/// Input ids are namespaced by service so two configuration windows can use the
/// shared text input registry without sharing field state.
pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NyaTermApp {
    fn prompt_telnet_working_dir(&mut self, cx: &mut Context<Self>) {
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
                this.networktools.telnet_draft_mut().working_dir = path.clone();
                this.reset_text_input(&config_input_id("working-dir"), &path, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reset_telnet_config_draft(&mut self, cx: &mut Context<Self>) {
        let defaults = TelnetSettings::default();
        self.networktools.set_telnet_draft(defaults.clone());
        self.reset_text_input(&config_input_id("port"), &defaults.port.to_string(), cx);
        self.reset_text_input(&config_input_id("working-dir"), &defaults.working_dir, cx);
        self.reset_text_input(&config_input_id("username"), &defaults.username, cx);
        self.reset_text_input(&config_input_id("password"), "", cx);
        self.reset_text_input(
            &config_input_id("shell-program"),
            &defaults.shell_program,
            cx,
        );
        self.reset_text_input(&config_input_id("term"), &defaults.term, cx);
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
        self.reset_text_input(
            &config_input_id("keepalive"),
            &defaults.keepalive_interval_secs.to_string(),
            cx,
        );
        self.reset_text_input(
            &config_input_id("auth-attempts"),
            &defaults.max_auth_attempts.to_string(),
            cx,
        );
        self.networktools.set_status_message(KIND, None);
        cx.notify();
    }

    pub(in crate::features) fn save_telnet_config(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);
        if self.networktools.is_busy(KIND) || !self.networktools.is_config_open(KIND) {
            return;
        }
        let mut draft = self.networktools.telnet_draft();
        let port_value = self
            .telnet_config_input_value("port", cx)
            .unwrap_or_default();
        let directory_value = self
            .telnet_config_input_value("working-dir", cx)
            .unwrap_or_default();
        let username_value = self
            .telnet_config_input_value("username", cx)
            .unwrap_or_default();
        let password_value = zeroize::Zeroizing::new(
            self.telnet_config_input_value("password", cx)
                .unwrap_or_default(),
        );
        let shell_value = self
            .telnet_config_input_value("shell-program", cx)
            .unwrap_or_default();
        let term_value = self
            .telnet_config_input_value("term", cx)
            .unwrap_or_default();
        let idle_value = self
            .telnet_config_input_value("idle-timeout", cx)
            .unwrap_or_default();
        let connections_value = self
            .telnet_config_input_value("connections", cx)
            .unwrap_or_default();
        let keepalive_value = self
            .telnet_config_input_value("keepalive", cx)
            .unwrap_or_default();
        let attempts_value = self
            .telnet_config_input_value("auth-attempts", cx)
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
            &directory_value,
            &username_value,
            password_configured,
            draft.allow_anonymous,
            &idle_value,
            &connections_value,
            &keepalive_value,
            &attempts_value,
            None,
        );
        if errors.any() {
            cx.notify();
            return;
        }

        let (
            Ok(port),
            Ok(idle_timeout_secs),
            Ok(max_connections),
            Ok(keepalive_interval_secs),
            Ok(max_auth_attempts),
        ) = (
            port_value.trim().parse::<u16>(),
            idle_value.trim().parse::<u16>(),
            connections_value.trim().parse::<u16>(),
            keepalive_value.trim().parse::<u16>(),
            attempts_value.trim().parse::<u8>(),
        )
        else {
            cx.notify();
            return;
        };
        draft.bind_address = if draft.bind_address.trim().is_empty() {
            DEFAULT_TELNET_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.port = port;
        draft.working_dir = directory_value.trim().to_string();
        draft.username = username_value.trim().to_string();
        draft.shell_program = shell_value.trim().to_string();
        draft.term = term_value.trim().to_string();
        draft.idle_timeout_secs = idle_timeout_secs;
        draft.max_connections = max_connections;
        draft.keepalive_interval_secs = keepalive_interval_secs;
        draft.max_auth_attempts = max_auth_attempts;
        if !self.networktools.begin_operation(KIND) {
            return;
        }
        let revision = self.networktools.config_revision(KIND);
        let was_running = self.networktools.is_running(KIND);
        let probe = cx.background_executor().spawn(async move {
            let usable =
                draft.working_dir.is_empty() || std::fs::read_dir(&draft.working_dir).is_ok();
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
                    .set_root_dir_probe(KIND, draft.working_dir.clone(), usable);
                if !usable {
                    this.networktools.finish_operation(KIND);
                    cx.notify();
                    return;
                }
                this.persist_networktools_config(
                    NetworkToolDraft::Telnet(draft),
                    revision,
                    was_running,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    fn telnet_config_input_value(&self, field: &str, cx: &App) -> Option<String> {
        self.existing_text_input(config_input_id(field))
            .map(|input| input.read(cx).value(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{NetworkToolsSettings, TelnetSettings};
    use nyaterm_core::test_support::TestTempDir;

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
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-telnet-save");
        let mut telnet = TelnetSettings {
            bind_address: "127.0.0.1".into(),
            username: "nyaterm".into(),
            ..TelnetSettings::default()
        };
        telnet.set_password("secret");
        cx.update_entity(&app, |app, _| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                telnet,
                ..NetworkToolsSettings::default()
            });
            app.networktools.begin_window_open(KIND);
            app.networktools.begin_config_edit(KIND);
        });
        app
    }

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: TelnetSettings) {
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
                            store.update_networktools_settings(|settings| settings.telnet = draft)
                        },
                    ),
                )
                .unwrap();
            (task, revision)
        });
        let event = futures::executor::block_on(task);
        cx.update_entity(app, |app, cx| {
            app.apply_networktools_save_result(KIND, event.outcome, revision, false, cx)
        });
    }

    fn shutdown(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
        let cleanup = cx.update_entity(app, |app, cx| app.shutdown_blocking_jobs(cx));
        cleanup.detach();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn saving_telnet_settings_keeps_every_other_service_intact(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-telnet-save");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut draft = before.telnet.clone();
        draft.port = 2323;
        draft.max_connections = 2;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            let settings = app.networktools.settings();
            assert_eq!(settings.telnet.port, 2323);
            assert_eq!(settings.telnet.max_connections, 2);
            assert_eq!(settings.ftp, before.ftp);
            assert_eq!(settings.ssh, before.ssh);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn a_failed_save_preserves_saved_telnet_settings_and_the_window(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-telnet-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.telnet.clone();
        invalid.port = 0;
        complete_save(cx, &app, invalid);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert_eq!(app.networktools.settings(), &before);
            assert!(app.networktools.is_config_open(KIND));
            assert!(app.networktools.status_message(KIND).is_some());
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn cancelling_a_draft_restores_the_saved_telnet_settings(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-telnet-cancel");
        let app = start(cx, &dir);
        let saved = cx.update_entity(&app, |app, _| app.networktools.settings().telnet.clone());
        cx.update_entity(&app, |app, _| {
            app.networktools.telnet_draft_mut().port = 2323;
            app.networktools.telnet_draft_mut().allow_anonymous = true;
            assert_eq!(app.networktools.telnet_draft().port, 2323);
            app.networktools.discard_config_edits(KIND);
            assert_eq!(app.networktools.telnet_draft(), saved);
        });
        shutdown(cx, &app);
    }
}
