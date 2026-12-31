//! NTP configuration actions: draft reset and save/restart.
//!
//! Layout lives in [`form`]; field rules live in [`validation`]. NTP serves no
//! files, so saving has no directory probe and no credential handling.

mod form;
mod validation;

use gpui::Context;
use nyaterm_core::models::networktools::{
    DEFAULT_NTP_BIND_ADDRESS, NtpSettings, NtpSyncMode, NtpUnsynchronized,
};
use nyaterm_transport::networktools::NetworkToolKind;

use crate::features::networktools::common::ids;
use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::networktools::state::NetworkToolDraft;

const KIND: NetworkToolKind = NetworkToolKind::Ntp;

pub(super) fn config_input_id(field: &str) -> String {
    ids::config_input(KIND, field)
}

impl NetworkToolConfigPanel {
    fn ntp_draft_mut(&mut self) -> &mut NtpSettings {
        let NetworkToolDraft::Ntp(draft) = &mut self.draft else {
            unreachable!("service-specific form")
        };
        draft
    }

    fn reset_ntp_config_draft(&mut self, cx: &mut Context<Self>) {
        let defaults = NtpSettings::default();
        self.reset_draft(NetworkToolDraft::Ntp(defaults.clone()));
        for (field, value) in [
            ("port", defaults.port.to_string()),
            ("upstreams", defaults.upstreams.join(" ")),
            ("min-poll", defaults.upstream_min_poll_secs.to_string()),
            ("max-poll", defaults.upstream_max_poll_secs.to_string()),
            ("timeout", defaults.upstream_timeout_ms.to_string()),
            ("stratum", defaults.stratum.to_string()),
            ("reference-id", defaults.reference_id.clone()),
            ("precision", defaults.precision_exponent.to_string()),
            ("rate", defaults.max_requests_per_second.to_string()),
            ("burst", defaults.burst.to_string()),
            ("root-distance", defaults.max_root_distance_ms.to_string()),
            ("max-offset", defaults.max_offset_ms.to_string()),
            ("dispersion", defaults.max_dispersion_ms.to_string()),
        ] {
            self.reset_text_input(&config_input_id(field), &value, cx);
        }
        self.status.message = None;
        cx.notify();
    }

    fn save_ntp_config(&mut self, cx: &mut Context<Self>) {
        if self.status.busy || self.closed {
            return;
        }
        let mut draft = self.ntp_draft_mut().clone();
        let port_value = self.config_input_value("port", cx).unwrap_or_default();
        let upstreams_value = self
            .config_input_value("upstreams", cx)
            .unwrap_or_else(|| draft.upstreams.join(" "));
        let min_poll_value = self.config_input_value("min-poll", cx).unwrap_or_default();
        let max_poll_value = self.config_input_value("max-poll", cx).unwrap_or_default();
        let timeout_value = self.config_input_value("timeout", cx).unwrap_or_default();
        let stratum_value = self.config_input_value("stratum", cx).unwrap_or_default();
        let reference_value = self
            .config_input_value("reference-id", cx)
            .unwrap_or_default();
        let precision_value = self.config_input_value("precision", cx).unwrap_or_default();
        let rate_value = self.config_input_value("rate", cx).unwrap_or_default();
        let burst_value = self.config_input_value("burst", cx).unwrap_or_default();
        let distance_value = self
            .config_input_value("root-distance", cx)
            .unwrap_or_default();
        let offset_value = self
            .config_input_value("max-offset", cx)
            .unwrap_or_default();
        let dispersion_value = self
            .config_input_value("dispersion", cx)
            .unwrap_or_default();
        // Render-time validation has already disabled Save for pure parse
        // errors; repeat it here because the button state can lag behind the
        // latest keystroke.
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            draft.sync_mode,
            &upstreams_value,
            &min_poll_value,
            &max_poll_value,
            &timeout_value,
            &stratum_value,
            &reference_value,
            &precision_value,
            &rate_value,
            &burst_value,
            &distance_value,
            &offset_value,
            &dispersion_value,
        );
        if errors.any() {
            cx.notify();
            return;
        }

        let (
            Ok(port),
            Ok(min_poll),
            Ok(max_poll),
            Ok(timeout),
            Ok(stratum),
            Ok(precision),
            Ok(rate),
            Ok(burst),
            Ok(distance),
            Ok(offset),
            Ok(dispersion),
        ) = (
            port_value.trim().parse::<u16>(),
            min_poll_value.trim().parse::<u16>(),
            max_poll_value.trim().parse::<u16>(),
            timeout_value.trim().parse::<u16>(),
            stratum_value.trim().parse::<u8>(),
            precision_value.trim().parse::<i8>(),
            rate_value.trim().parse::<u16>(),
            burst_value.trim().parse::<u16>(),
            distance_value.trim().parse::<u32>(),
            offset_value.trim().parse::<u32>(),
            dispersion_value.trim().parse::<u32>(),
        )
        else {
            cx.notify();
            return;
        };
        draft.bind_address = if draft.bind_address.trim().is_empty() {
            DEFAULT_NTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        draft.port = port;
        draft.upstreams = validation::upstream_entries(&upstreams_value);
        draft.upstream_min_poll_secs = min_poll;
        draft.upstream_max_poll_secs = max_poll;
        draft.upstream_timeout_ms = timeout;
        draft.stratum = stratum;
        draft.reference_id = reference_value.trim().to_string();
        draft.precision_exponent = precision;
        draft.max_requests_per_second = rate;
        draft.burst = burst;
        draft.max_root_distance_ms = distance;
        draft.max_offset_ms = offset;
        draft.max_dispersion_ms = dispersion;
        self.submit(NetworkToolDraft::Ntp(draft), None, cx);
    }
}
impl NetworkToolConfigPanel {
    fn set_ntp_sync_mode(&mut self, value: &str) {
        self.ntp_draft_mut().sync_mode = match value {
            "upstream" => NtpSyncMode::Upstream,
            _ => NtpSyncMode::Local,
        };
    }

    fn set_ntp_unsynchronized(&mut self, value: &str) {
        self.ntp_draft_mut().unsynchronized = match value {
            "drop" => NtpUnsynchronized::Drop,
            _ => NtpUnsynchronized::Answer,
        };
    }
}

// Keep the text field list close to the reset code; the form renders the same
// names, so a new field must be added in both places.

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{AppContext as _, Entity, TestAppContext};
    use nyaterm_core::models::networktools::{NetworkToolsSettings, NtpSettings};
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
        let app = app_with_visible_local_session(cx, dir.path(), "networktools-ntp-save");
        cx.update_entity(&app, |app, cx| {
            app.networktools.apply_saved_settings(NetworkToolsSettings {
                ntp: NtpSettings::default(),
                ..NetworkToolsSettings::default()
            });
            app.start_networktool_editor(KIND, cx).unwrap();
        });
        app
    }

    fn complete_save(cx: &mut TestAppContext, app: &Entity<NyaTermApp>, draft: NtpSettings) {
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
                            store.update_networktools_settings(|settings| settings.ntp = draft)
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
    fn form_selects_update_only_the_active_draft_and_expire_on_close(cx: &mut TestAppContext) {
        use super::config_input_id;
        use nyaterm_core::models::networktools::{NtpSyncMode, NtpUnsynchronized};
        use nyaterm_ui::NyaSelectEvent;

        let dir = TestTempDir::new("nyaterm-networktools-ntp-select");
        let app = start(cx, &dir);
        cx.update_entity(&app, |app, cx| app.sync_component_theme(cx));
        let render = |app: &mut NyaTermApp, cx: &mut gpui::Context<NyaTermApp>| {
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, cx| {
                    let _ = panel.ntp_config_window_view(cx);
                    ["bind", "sync-mode", "unsynchronized"].map(|name| {
                        panel
                            .controls
                            .selects
                            .field(&config_input_id(name).into())
                            .unwrap()
                    })
                })
        };
        let fields = cx.update_entity(&app, render);
        assert_eq!(fields, cx.update_entity(&app, render));
        for (field, value) in fields.iter().zip(["127.0.0.1", "upstream", "drop"]) {
            cx.update_entity(field, |_, cx| {
                cx.emit(NyaSelectEvent::Changed(Some(value.into())))
            });
        }
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, cx| {
                    let draft = panel.ntp_draft_mut();
                    assert_eq!(draft.bind_address, "127.0.0.1");
                    assert_eq!(draft.sync_mode, NtpSyncMode::Upstream);
                    assert_eq!(draft.unsynchronized, NtpUnsynchronized::Drop);
                    panel.reset_ntp_config_draft(cx);
                    assert_eq!(*panel.ntp_draft_mut(), NtpSettings::default());
                });
            app.end_networktools_config_session(KIND, cx);
            app.start_networktool_editor(KIND, cx).unwrap();
        });
        assert_ne!(fields, cx.update_entity(&app, render));
        cx.update_entity(&fields[0], |_, cx| {
            cx.emit(NyaSelectEvent::Changed(Some("old".into())))
        });
        cx.update_entity(&app, |app, cx| {
            let expected = &app.networktools.settings().ntp;
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, _| assert_eq!(panel.ntp_draft_mut(), expected));
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn saving_ntp_settings_keeps_every_other_service_intact(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ntp-save");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut draft = before.ntp.clone();
        draft.port = 1123;
        draft.stratum = 3;
        complete_save(cx, &app, draft);
        wait_for_operation(cx, &app);
        cx.update_entity(&app, |app, _| {
            let settings = app.networktools.settings();
            assert_eq!(settings.ntp.port, 1123);
            assert_eq!(settings.ntp.stratum, 3);
            assert_eq!(settings.telnet, before.telnet);
            assert_eq!(settings.ssh, before.ssh);
        });
        shutdown(cx, &app);
    }

    #[gpui::test]
    fn a_failed_save_preserves_saved_ntp_settings_and_the_window(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ntp-save-failure");
        let app = start(cx, &dir);
        let before = cx.update_entity(&app, |app, _| app.networktools.settings().clone());
        let mut invalid = before.ntp.clone();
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
    fn cancelling_a_draft_restores_the_saved_ntp_settings(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-ntp-cancel");
        let app = start(cx, &dir);
        let saved = cx.update_entity(&app, |app, _| app.networktools.settings().ntp.clone());
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .editor(KIND)
                .unwrap()
                .clone()
                .update(cx, |panel, _| {
                    panel.ntp_draft_mut().port = 1123;
                    panel.ntp_draft_mut().reference_id = "TEST".into();
                    assert_eq!(panel.ntp_draft_mut().port, 1123);
                });
            app.end_networktools_config_session(KIND, cx);
            assert_eq!(app.networktools.settings().ntp, saved);
        });
        shutdown(cx, &app);
    }
}
