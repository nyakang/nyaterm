//! TFTP configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::Context;
use nyaterm_core::models::networktools::{DEFAULT_TFTP_BIND_ADDRESS, TftpSettings};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::NetworkToolKind;

use crate::features::networktools::common::ids;
use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Tftp;

pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NetworkToolConfigPanel {
    fn tftp_draft_mut(&mut self) -> &mut TftpSettings {
        let NetworkToolDraft::Tftp(draft) = &mut self.draft else {
            unreachable!("service-specific form")
        };
        draft
    }

    fn reset_tftp_config_draft(&mut self, cx: &mut Context<Self>) {
        let mut defaults = TftpSettings::default();
        if let Some(directory) = super::default_networktools_share_dir() {
            defaults.root_dir = directory.display().to_string();
        }
        self.reset_draft(NetworkToolDraft::Tftp(defaults.clone()));
        self.reset_text_input(&config_input_id("port"), &defaults.port.to_string(), cx);
        self.reset_text_input(&config_input_id("root"), &defaults.root_dir, cx);
        self.reset_text_input(
            &config_input_id("block-size"),
            &defaults.block_size.to_string(),
            cx,
        );
        self.reset_text_input(
            &config_input_id("timeout"),
            &defaults.timeout_secs.to_string(),
            cx,
        );
        self.reset_text_input(
            &config_input_id("concurrency"),
            &defaults.max_concurrency.to_string(),
            cx,
        );
        self.status.message = None;
        cx.notify();
    }

    fn save_tftp_config(&mut self, cx: &mut Context<Self>) {
        if self.status.busy || self.closed {
            return;
        }
        let mut draft = self.tftp_draft_mut().clone();
        let port_value = self.config_input_value("port", cx).unwrap_or_default();
        let root_value = self.config_input_value("root", cx).unwrap_or_default();
        let block_value = self
            .config_input_value("block-size", cx)
            .unwrap_or_default();
        let timeout_value = self.config_input_value("timeout", cx).unwrap_or_default();
        let concurrency_value = self
            .config_input_value("concurrency", cx)
            .unwrap_or_default();
        // Render-time validation has already disabled Save for pure parse
        // errors; repeat it here because the button state can lag behind the
        // latest keystroke.
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &block_value,
            &timeout_value,
            &concurrency_value,
            None,
        );
        if errors.any() {
            cx.notify();
            return;
        }

        let root = root_value.trim().to_string();
        let (Ok(port), Ok(block_size), Ok(timeout_secs), Ok(max_concurrency)) = (
            port_value.trim().parse::<u16>(),
            block_value.trim().parse::<u16>(),
            timeout_value.trim().parse::<u8>(),
            concurrency_value.trim().parse::<u16>(),
        ) else {
            cx.notify();
            return;
        };
        draft.bind_address = if draft.bind_address.trim().is_empty() {
            DEFAULT_TFTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.root_dir = root;
        draft.port = port;
        draft.block_size = block_size;
        draft.timeout_secs = timeout_secs;
        draft.max_concurrency = max_concurrency;

        let result = draft.validate().map_err(|error| {
            t!(
                "networktools.common.error.invalid",
                message = error.to_string()
            )
            .to_string()
        });

        if let Err(message) = result {
            self.validation_message = Some(message);
            cx.notify();
            return;
        }
        self.submit(NetworkToolDraft::Tftp(draft), None, cx);
    }
}
#[cfg(test)]
mod tests {
    use std::net::UdpSocket;
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{NetworkToolsSettings, TftpSettings};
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
                return;
            }
            assert!(
                Instant::now() < deadline,
                "network tools operation did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn start(cx: &mut TestAppContext, dir: &TestTempDir) -> Entity<NyaTermApp> {
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-save");
        let port = UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        cx.update_entity(&app, |app, cx| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                tftp: TftpSettings {
                    bind_address: "127.0.0.1".into(),
                    port,
                    root_dir: dir.path().display().to_string(),
                    ..TftpSettings::default()
                },
                ..NetworkToolsSettings::default()
            });
            app.toggle_networktools_service(KIND, cx);
        });
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, cx| {
            assert!(app.networktools.is_running(KIND));
            app.start_networktool_editor(KIND, cx).unwrap();
        });
        app
    }

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: TftpSettings) {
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
                            store.update_networktools_settings(|settings| settings.tftp = draft)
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
    fn failed_save_preserves_saved_settings_the_running_service_and_the_window(
        cx: &mut TestAppContext,
    ) {
        let dir = TestTempDir::new("nyaterm-networktools-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.tftp.clone();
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
    fn restart_failure_keeps_the_saved_config_and_open_window_and_releases_old_listener(
        cx: &mut TestAppContext,
    ) {
        let dir = TestTempDir::new("nyaterm-networktools-restart-failure");
        let app = start(cx, &dir);
        let occupied = UdpSocket::bind("127.0.0.1:0").unwrap();
        let new_port = occupied.local_addr().unwrap().port();
        let mut draft = cx.update_entity(&app, |app, _| app.networktools.settings().tftp.clone());
        let old_port = draft.port;
        draft.port = new_port;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert_eq!(app.networktools.settings().tftp.port, new_port);
            assert!(!app.networktools.is_running(KIND));
            assert!(app.networktools.is_config_open(KIND));
            assert!(app.networktools.status_message(KIND).is_some());
        });
        assert!(UdpSocket::bind(("127.0.0.1", old_port)).is_ok());
        shutdown(cx, &app);
    }
}
