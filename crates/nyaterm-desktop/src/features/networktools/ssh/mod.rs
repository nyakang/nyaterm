//! SSH configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::Context;
use nyaterm_core::models::networktools::{DEFAULT_SSH_BIND_ADDRESS, SshSettings};
use nyaterm_transport::networktools::NetworkToolKind;

use crate::features::networktools::common::ids;
use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Ssh;

pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NetworkToolConfigPanel {
    fn ssh_draft_mut(&mut self) -> &mut SshSettings {
        let NetworkToolDraft::Ssh(draft) = &mut self.draft else {
            unreachable!("service-specific form")
        };
        draft
    }

    fn reset_ssh_config_draft(&mut self, cx: &mut Context<Self>) {
        let defaults = SshSettings::default();
        self.reset_draft(NetworkToolDraft::Ssh(defaults.clone()));
        self.reset_text_input(&config_input_id("port"), &defaults.port.to_string(), cx);
        self.reset_text_input(&config_input_id("root"), &defaults.root_dir, cx);
        self.reset_text_input(&config_input_id("username"), &defaults.username, cx);
        self.reset_text_input(&config_input_id("password"), "", cx);
        self.reset_text_input(&config_input_id("keys"), &defaults.authorized_keys_path, cx);
        self.reset_text_input(
            &config_input_id("shell-program"),
            &defaults.shell_program,
            cx,
        );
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
        self.status.message = None;
        cx.notify();
    }

    fn save_ssh_config(&mut self, cx: &mut Context<Self>) {
        if self.status.busy || self.closed {
            return;
        }
        let mut draft = self.ssh_draft_mut().clone();
        let port_value = self.config_input_value("port", cx).unwrap_or_default();
        let root_value = self.config_input_value("root", cx).unwrap_or_default();
        let username_value = self.config_input_value("username", cx).unwrap_or_default();
        let password_value =
            zeroize::Zeroizing::new(self.config_input_value("password", cx).unwrap_or_default());
        let keys_value = self.config_input_value("keys", cx).unwrap_or_default();
        let shell_value = self
            .config_input_value("shell-program", cx)
            .unwrap_or_default();
        let timeout_value = self.config_input_value("timeout", cx).unwrap_or_default();
        let idle_value = self
            .config_input_value("idle-timeout", cx)
            .unwrap_or_default();
        let connections_value = self
            .config_input_value("connections", cx)
            .unwrap_or_default();
        let keepalive_value = self.config_input_value("keepalive", cx).unwrap_or_default();
        let attempts_value = self
            .config_input_value("auth-attempts", cx)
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
            &keys_value,
            draft.allow_shell,
            draft.allow_sftp,
            &timeout_value,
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
            Ok(io_timeout_secs),
            Ok(idle_timeout_secs),
            Ok(max_connections),
            Ok(keepalive_interval_secs),
            Ok(max_auth_attempts),
        ) = (
            port_value.trim().parse::<u16>(),
            timeout_value.trim().parse::<u8>(),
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
            DEFAULT_SSH_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.port = port;
        draft.root_dir = root_value.trim().to_string();
        draft.username = username_value.trim().to_string();
        draft.authorized_keys_path = keys_value.trim().to_string();
        draft.shell_program = shell_value.trim().to_string();
        draft.io_timeout_secs = io_timeout_secs;
        draft.idle_timeout_secs = idle_timeout_secs;
        draft.max_connections = max_connections;
        draft.keepalive_interval_secs = keepalive_interval_secs;
        draft.max_auth_attempts = max_auth_attempts;
        draft.allow_overwrite &= draft.allow_upload;
        self.submit(NetworkToolDraft::Ssh(draft), Some(password_value), cx);
    }
}
#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{NetworkToolsSettings, SshSettings};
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
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-ssh-save");
        let mut ssh = SshSettings {
            bind_address: "127.0.0.1".into(),
            root_dir: dir.path().display().to_string(),
            username: "nyaterm".into(),
            ..SshSettings::default()
        };
        ssh.set_password("secret");
        cx.update_entity(&app, |app, cx| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                ssh,
                ..NetworkToolsSettings::default()
            });
            app.start_networktool_editor(KIND, cx).unwrap();
        });
        app
    }

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: SshSettings) {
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
                            store.update_networktools_settings(|settings| settings.ssh = draft)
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
    fn saving_ssh_settings_keeps_the_ftp_service_configuration(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ssh-save");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut draft = before.ssh.clone();
        draft.port = 2222;
        draft.allow_upload = true;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            let settings = app.networktools.settings();
            assert_eq!(settings.ssh.port, 2222);
            assert!(settings.ssh.allow_upload);
            assert_eq!(settings.ftp, before.ftp);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn a_failed_save_preserves_saved_ssh_settings_and_the_window(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ssh-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.ssh.clone();
        invalid.port = 0; // The real store rejects before changing its document.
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
    fn cancelling_a_draft_restores_the_saved_ssh_settings(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ssh-cancel");
        let app = start(cx, &dir);
        let saved = cx.update_entity(&app, |app, _| app.networktools.settings().ssh.clone());
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, _| {
                    panel.ssh_draft_mut().port = 2222;
                    panel.ssh_draft_mut().allow_shell = true;
                    assert_eq!(panel.ssh_draft_mut().port, 2222);
                });
            app.end_networktools_config_session(KIND, cx);
            assert_eq!(app.networktools.settings().ssh, saved);
        });
        shutdown(cx, &app);
    }
}
