//! HTTP configuration actions: directory prompt, draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`].

mod form;
mod validation;

use gpui::Context;
use nyaterm_core::models::networktools::{DEFAULT_HTTP_BIND_ADDRESS, HttpSettings};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::NetworkToolKind;

use crate::features::networktools::common::ids;
use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Http;

pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NetworkToolConfigPanel {
    fn http_draft_mut(&mut self) -> &mut HttpSettings {
        let NetworkToolDraft::Http(draft) = &mut self.draft else {
            unreachable!("service-specific form")
        };
        draft
    }

    fn reset_http_config_draft(&mut self, cx: &mut Context<Self>) {
        let defaults = HttpSettings::default();
        self.reset_draft(NetworkToolDraft::Http(defaults.clone()));
        self.reset_text_input(&config_input_id("port"), &defaults.port.to_string(), cx);
        self.reset_text_input(&config_input_id("root"), &defaults.root_dir, cx);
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
        self.status.message = None;
        cx.notify();
    }

    fn save_http_config(&mut self, cx: &mut Context<Self>) {
        if self.status.busy || self.closed {
            return;
        }
        let mut draft = self.http_draft_mut().clone();
        let port_value = self.config_input_value("port", cx).unwrap_or_default();
        let root_value = self.config_input_value("root", cx).unwrap_or_default();
        let timeout_value = self.config_input_value("timeout", cx).unwrap_or_default();
        let idle_value = self
            .config_input_value("idle-timeout", cx)
            .unwrap_or_default();
        let connections_value = self
            .config_input_value("connections", cx)
            .unwrap_or_default();
        // Render-time validation has already disabled Save for pure parse
        // errors; repeat it here because the button state can lag behind the
        // latest keystroke.
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &timeout_value,
            &idle_value,
            &connections_value,
            None,
        );
        if errors.any() {
            cx.notify();
            return;
        }

        let (Ok(port), Ok(io_timeout_secs), Ok(idle_timeout_secs), Ok(max_connections)) = (
            port_value.trim().parse::<u16>(),
            timeout_value.trim().parse::<u8>(),
            idle_value.trim().parse::<u16>(),
            connections_value.trim().parse::<u16>(),
        ) else {
            cx.notify();
            return;
        };
        draft.bind_address = if draft.bind_address.trim().is_empty() {
            DEFAULT_HTTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.root_dir = root_value.trim().to_string();
        draft.port = port;
        draft.io_timeout_secs = io_timeout_secs;
        draft.idle_timeout_secs = idle_timeout_secs;
        draft.max_connections = max_connections;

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
        self.submit(NetworkToolDraft::Http(draft), None, cx);
    }
}
#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{HttpSettings, NetworkToolsSettings};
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

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn start(cx: &mut TestAppContext, dir: &TestTempDir) -> Entity<NyaTermApp> {
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-http-save");
        let port = free_port();
        cx.update_entity(&app, |app, cx| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                http: HttpSettings {
                    bind_address: "127.0.0.1".into(),
                    port,
                    root_dir: dir.path().display().to_string(),
                    ..HttpSettings::default()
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

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: HttpSettings) {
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
                            store.update_networktools_settings(|settings| settings.http = draft)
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
    fn idle_panel_has_no_timer_and_service_operations_rearm_it(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-pump");
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-pump");
        cx.update_entity(&app, |app, cx| {
            let _ = app.networktools_panel(cx);
            assert!(app.networktools.pump.is_none());
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                http: HttpSettings {
                    bind_address: "127.0.0.1".into(),
                    port: free_port(),
                    root_dir: dir.path().display().to_string(),
                    ..HttpSettings::default()
                },
                ..NetworkToolsSettings::default()
            });
        });
        for running in [true, false, true, false] {
            cx.update_entity(&app, |app, cx| {
                app.toggle_networktools_service(KIND, cx);
                assert!(app.networktools.pump.is_some());
            });
            cx.run_until_parked();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                cx.advance_clock(crate::features::networktools::PUMP_INTERVAL);
                cx.run_until_parked();
                if cx.update_entity(&app, |app, _| !app.networktools.is_busy(KIND)) {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            cx.update_entity(&app, |app, _| {
                assert_eq!(app.networktools.is_running(KIND), running);
                assert_eq!(app.networktools.pump.is_some(), running);
            });
        }
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn a_failed_save_preserves_saved_settings_the_running_service_and_the_window(
        cx: &mut TestAppContext,
    ) {
        let dir = TestTempDir::new("nyaterm-networktools-http-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.http.clone();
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
    fn saving_http_settings_keeps_the_tftp_service_configuration(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-http-save");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut draft = before.http.clone();
        let port = free_port();
        draft.port = port;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            let settings = app.networktools.settings();
            assert_eq!(settings.http.port, port);
            assert_eq!(settings.tftp, before.tftp);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn cancelling_a_draft_restores_the_saved_http_settings(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-http-cancel");
        let app = start(cx, &dir);
        let saved = cx.update_entity(&app, |app, _| app.networktools.settings().http.clone());
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, _| {
                    panel.http_draft_mut().port = 8088;
                    panel.http_draft_mut().directory_listing = true;
                    assert_eq!(panel.http_draft_mut().port, 8088);
                });
            app.end_networktools_config_session(KIND, cx);
            assert_eq!(app.networktools.settings().http, saved);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn stopping_and_restarting_http_moves_through_running_states(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-http-toggle");
        let app = start(cx, &dir);
        let port = cx.update_entity(&app, |app, _| app.networktools.settings().http.port);

        cx.update_entity(&app, |app, cx| {
            app.toggle_networktools_service(KIND, cx);
        });
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert!(!app.networktools.is_running(KIND));
            assert!(app.networktools.status(KIND).addr.is_none());
        });
        TcpListener::bind(("127.0.0.1", port)).expect("the stopped listener releases its port");

        cx.update_entity(&app, |app, cx| {
            app.toggle_networktools_service(KIND, cx);
        });
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            assert!(app.networktools.is_running(KIND));
        });
        shutdown(cx, &app);
    }
}
