use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::{
    DEFAULT_NTP_BIND_ADDRESS, NtpSyncMode, NtpUnsynchronized,
};
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::ntp::{
    NtpFormAction, NtpFormInputs, NtpFormProps, render_ntp_config_form,
};
use nyaterm_ui::NyaSelectOption;

use crate::features::NyaTermApp;
use crate::features::text_inputs::TextInputSetup;

use super::{KIND, config_input_id, validation};

impl NyaTermApp {
    pub(in crate::features) fn ntp_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let draft = self.networktools.ntp_draft();
        let status_message = self.networktools.status_message(KIND).map(str::to_string);
        let port_value = self
            .ntp_config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let upstreams_value = self
            .ntp_config_input_value("upstreams", cx)
            .unwrap_or_else(|| draft.upstreams.join(" "));
        let min_poll_value = self
            .ntp_config_input_value("min-poll", cx)
            .unwrap_or_else(|| draft.upstream_min_poll_secs.to_string());
        let max_poll_value = self
            .ntp_config_input_value("max-poll", cx)
            .unwrap_or_else(|| draft.upstream_max_poll_secs.to_string());
        let timeout_value = self
            .ntp_config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.upstream_timeout_ms.to_string());
        let stratum_value = self
            .ntp_config_input_value("stratum", cx)
            .unwrap_or_else(|| draft.stratum.to_string());
        let reference_value = self
            .ntp_config_input_value("reference-id", cx)
            .unwrap_or_else(|| draft.reference_id.clone());
        let precision_value = self
            .ntp_config_input_value("precision", cx)
            .unwrap_or_else(|| draft.precision_exponent.to_string());
        let rate_value = self
            .ntp_config_input_value("rate", cx)
            .unwrap_or_else(|| draft.max_requests_per_second.to_string());
        let burst_value = self
            .ntp_config_input_value("burst", cx)
            .unwrap_or_else(|| draft.burst.to_string());
        let distance_value = self
            .ntp_config_input_value("root-distance", cx)
            .unwrap_or_else(|| draft.max_root_distance_ms.to_string());
        let offset_value = self
            .ntp_config_input_value("max-offset", cx)
            .unwrap_or_else(|| draft.max_offset_ms.to_string());
        let dispersion_value = self
            .ntp_config_input_value("dispersion", cx)
            .unwrap_or_else(|| draft.max_dispersion_ms.to_string());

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

        let bind_options = self.networktools.bind_options(KIND).to_vec();
        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_NTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = NtpFormInputs {
            bind_select: self
                .form_select_control(
                    config_input_id("bind"),
                    bind_options
                        .iter()
                        .map(|option| {
                            NyaSelectOption::new(option.value.clone(), option.value.clone())
                                .subtitle(option.subtitle.clone())
                        })
                        .collect(),
                    Some(selected_bind),
                    false,
                    cx,
                )
                .into_any_element(),
            sync_select: self
                .form_select_control(
                    config_input_id("sync-mode"),
                    vec![
                        NyaSelectOption::new(
                            "local",
                            t!("networktools.ntp.option.local").to_string(),
                        )
                        .subtitle(t!("networktools.ntp.hint.localClock").to_string()),
                        NyaSelectOption::new(
                            "upstream",
                            t!("networktools.ntp.option.upstream").to_string(),
                        )
                        .subtitle(t!("networktools.ntp.hint.noNts").to_string()),
                    ],
                    Some(
                        match draft.sync_mode {
                            NtpSyncMode::Local => "local",
                            NtpSyncMode::Upstream => "upstream",
                        }
                        .to_string(),
                    ),
                    false,
                    cx,
                )
                .into_any_element(),
            unsynchronized_select: self
                .form_select_control(
                    config_input_id("unsynchronized"),
                    vec![
                        NyaSelectOption::new(
                            "answer",
                            t!("networktools.ntp.option.answer").to_string(),
                        ),
                        NyaSelectOption::new(
                            "drop",
                            t!("networktools.ntp.option.drop").to_string(),
                        )
                        .subtitle(t!("networktools.ntp.hint.unsynchronized").to_string()),
                    ],
                    Some(
                        match draft.unsynchronized {
                            NtpUnsynchronized::Answer => "answer",
                            NtpUnsynchronized::Drop => "drop",
                        }
                        .to_string(),
                    ),
                    false,
                    cx,
                )
                .into_any_element(),
            port_input: self
                .text_input_box(
                    config_input_id("port"),
                    &draft.port.to_string(),
                    TextInputSetup::placeholder(t!("networktools.ntp.hint.port")),
                    cx,
                )
                .into_any_element(),
            upstreams_input: self
                .text_input_box(
                    config_input_id("upstreams"),
                    &draft.upstreams.join(" "),
                    TextInputSetup::placeholder(t!("networktools.ntp.hint.upstreams")),
                    cx,
                )
                .into_any_element(),
            min_poll_input: self
                .text_input_box(
                    config_input_id("min-poll"),
                    &draft.upstream_min_poll_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            max_poll_input: self
                .text_input_box(
                    config_input_id("max-poll"),
                    &draft.upstream_max_poll_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            timeout_input: self
                .text_input_box(
                    config_input_id("timeout"),
                    &draft.upstream_timeout_ms.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            stratum_input: self
                .text_input_box(
                    config_input_id("stratum"),
                    &draft.stratum.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            reference_input: self
                .text_input_box(
                    config_input_id("reference-id"),
                    &draft.reference_id,
                    TextInputSetup::placeholder(t!("networktools.ntp.hint.referenceId")),
                    cx,
                )
                .into_any_element(),
            precision_input: self
                .text_input_box(
                    config_input_id("precision"),
                    &draft.precision_exponent.to_string(),
                    TextInputSetup::placeholder(t!("networktools.ntp.hint.precision")),
                    cx,
                )
                .into_any_element(),
            rate_input: self
                .text_input_box(
                    config_input_id("rate"),
                    &draft.max_requests_per_second.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            burst_input: self
                .text_input_box(
                    config_input_id("burst"),
                    &draft.burst.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            distance_input: self
                .text_input_box(
                    config_input_id("root-distance"),
                    &draft.max_root_distance_ms.to_string(),
                    TextInputSetup::placeholder(t!("networktools.ntp.hint.rootDistance")),
                    cx,
                )
                .into_any_element(),
            offset_input: self
                .text_input_box(
                    config_input_id("max-offset"),
                    &draft.max_offset_ms.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            dispersion_input: self
                .text_input_box(
                    config_input_id("dispersion"),
                    &draft.max_dispersion_ms.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
        };

        let app = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: NtpFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| match action {
                    NtpFormAction::Reset => this.reset_ntp_config_draft(cx),
                    NtpFormAction::Cancel => this.end_networktools_config_session(KIND, true, cx),
                    NtpFormAction::Save => this.save_networktools_config(KIND, cx),
                });
            },
        );

        render_ntp_config_form(NtpFormProps {
            palette,
            status_message,
            running: self.networktools.is_running(KIND),
            busy: self.networktools.is_busy(KIND),
            errors,
            inputs,
            on_action,
        })
    }
}
