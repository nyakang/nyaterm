//! The NTP configuration window layout.
//!
//! Renders from draft snapshots only; the only IO is the store save submitted
//! on confirmation. NTP serves no files, so there is no directory picker and no
//! probe.

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::models::networktools::{
    DEFAULT_NTP_BIND_ADDRESS, NTP_BURST_LIMIT, NTP_DISPERSION_LIMIT_MS, NTP_MAX_OFFSET_LIMIT_MS,
    NTP_MAX_REQUESTS_LIMIT, NTP_PRECISION_MAX, NTP_PRECISION_MIN, NTP_ROOT_DISTANCE_LIMIT_MS,
    NTP_STRATUM_MAX, NTP_UPSTREAM_LIMIT, NtpSyncMode, NtpUnsynchronized,
};
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaSelectOption};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::form::{
    caption_row, field_with_caption, plain_caption, section,
};
use crate::features::networktools::common::ids;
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
        let bind_select = self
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
            .into_any_element();
        let sync_select = self
            .form_select_control(
                config_input_id("sync-mode"),
                vec![
                    NyaSelectOption::new("local", t!("networktools.ntp.option.local").to_string())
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
            .into_any_element();
        let unsynchronized_select = self
            .form_select_control(
                config_input_id("unsynchronized"),
                vec![
                    NyaSelectOption::new(
                        "answer",
                        t!("networktools.ntp.option.answer").to_string(),
                    ),
                    NyaSelectOption::new("drop", t!("networktools.ntp.option.drop").to_string())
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
            .into_any_element();

        let port_input = self
            .text_input_box(
                config_input_id("port"),
                &draft.port.to_string(),
                TextInputSetup::placeholder(t!("networktools.ntp.hint.port")),
                cx,
            )
            .into_any_element();
        // Every field's label comes from its caption row, so the inputs
        // themselves stay label-free; otherwise the caption and the input's own
        // label would both render.
        let upstreams_input = self
            .text_input_box(
                config_input_id("upstreams"),
                &draft.upstreams.join(" "),
                TextInputSetup::placeholder(t!("networktools.ntp.hint.upstreams")),
                cx,
            )
            .into_any_element();
        let min_poll_input = self
            .text_input_box(
                config_input_id("min-poll"),
                &draft.upstream_min_poll_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let max_poll_input = self
            .text_input_box(
                config_input_id("max-poll"),
                &draft.upstream_max_poll_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let timeout_input = self
            .text_input_box(
                config_input_id("timeout"),
                &draft.upstream_timeout_ms.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let stratum_input = self
            .text_input_box(
                config_input_id("stratum"),
                &draft.stratum.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let reference_input = self
            .text_input_box(
                config_input_id("reference-id"),
                &draft.reference_id,
                TextInputSetup::placeholder(t!("networktools.ntp.hint.referenceId")),
                cx,
            )
            .into_any_element();
        let precision_input = self
            .text_input_box(
                config_input_id("precision"),
                &draft.precision_exponent.to_string(),
                TextInputSetup::placeholder(t!("networktools.ntp.hint.precision")),
                cx,
            )
            .into_any_element();
        let rate_input = self
            .text_input_box(
                config_input_id("rate"),
                &draft.max_requests_per_second.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let burst_input = self
            .text_input_box(
                config_input_id("burst"),
                &draft.burst.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let distance_input = self
            .text_input_box(
                config_input_id("root-distance"),
                &draft.max_root_distance_ms.to_string(),
                TextInputSetup::placeholder(t!("networktools.ntp.hint.rootDistance")),
                cx,
            )
            .into_any_element();
        let offset_input = self
            .text_input_box(
                config_input_id("max-offset"),
                &draft.max_offset_ms.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let dispersion_input = self
            .text_input_box(
                config_input_id("dispersion"),
                &draft.max_dispersion_ms.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();

        let address_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_caption(
                plain_caption(
                    t!("networktools.common.field.bindAddress").to_string(),
                    palette,
                ),
                bind_select,
                errors.bind.clone(),
                palette,
            )))
            .child(div().w(px(120.)).flex_none().child(field_with_caption(
                caption_row(
                    t!("networktools.common.field.port").to_string(),
                    t!("networktools.ntp.hint.port").to_string(),
                    ids::config_element(KIND, "info.port"),
                    palette,
                ),
                port_input,
                errors.port.clone(),
                palette,
            )));
        let basic_section = section(
            t!("networktools.common.section.basic").to_string(),
            palette,
            vec![address_row.into_any_element()],
        );

        let upstreams_field = field_with_caption(
            caption_row(
                t!("networktools.ntp.field.upstreams").to_string(),
                t!("networktools.ntp.hint.upstreams", max = NTP_UPSTREAM_LIMIT).to_string(),
                ids::config_element(KIND, "info.upstreams"),
                palette,
            ),
            upstreams_input,
            errors.upstreams.clone(),
            palette,
        );
        let poll_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_caption(
                caption_row(
                    t!("networktools.ntp.field.upstreamMinPoll").to_string(),
                    t!("networktools.ntp.hint.upstreamPoll").to_string(),
                    ids::config_element(KIND, "info.min-poll"),
                    palette,
                ),
                min_poll_input,
                None,
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_caption(
                caption_row(
                    t!("networktools.ntp.field.upstreamMaxPoll").to_string(),
                    t!("networktools.ntp.hint.upstreamPoll").to_string(),
                    ids::config_element(KIND, "info.max-poll"),
                    palette,
                ),
                max_poll_input,
                errors.poll.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_caption(
                plain_caption(
                    t!("networktools.ntp.field.upstreamTimeout").to_string(),
                    palette,
                ),
                timeout_input,
                errors.timeout.clone(),
                palette,
            )))
            .into_any_element();
        let sync_section = section(
            t!("networktools.ntp.section.sync").to_string(),
            palette,
            vec![
                field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.syncMode").to_string(),
                        t!("networktools.ntp.hint.syncMode").to_string(),
                        ids::config_element(KIND, "info.sync-mode"),
                        palette,
                    ),
                    sync_select,
                    None,
                    palette,
                ),
                upstreams_field,
                poll_row,
            ],
        );

        let advertisement_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_caption(
                caption_row(
                    t!("networktools.ntp.field.stratum").to_string(),
                    t!("networktools.ntp.hint.stratum", max = NTP_STRATUM_MAX).to_string(),
                    ids::config_element(KIND, "info.stratum"),
                    palette,
                ),
                stratum_input,
                errors.stratum.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_caption(
                caption_row(
                    t!("networktools.ntp.field.referenceId").to_string(),
                    t!("networktools.ntp.hint.referenceId").to_string(),
                    ids::config_element(KIND, "info.reference-id"),
                    palette,
                ),
                reference_input,
                errors.reference_id.clone(),
                palette,
            )))
            .child(
                div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.precision").to_string(),
                        t!(
                            "networktools.ntp.hint.precision",
                            min = NTP_PRECISION_MIN,
                            max = NTP_PRECISION_MAX
                        )
                        .to_string(),
                        ids::config_element(KIND, "info.precision"),
                        palette,
                    ),
                    precision_input,
                    errors.precision.clone(),
                    palette,
                )),
            )
            .into_any_element();
        let advertisement_section = section(
            t!("networktools.ntp.section.advertisement").to_string(),
            palette,
            vec![advertisement_row],
        );

        let rate_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.rateLimit").to_string(),
                        t!(
                            "networktools.ntp.hint.rateLimit",
                            max = NTP_MAX_REQUESTS_LIMIT
                        )
                        .to_string(),
                        ids::config_element(KIND, "info.rate"),
                        palette,
                    ),
                    rate_input,
                    errors.rate_limit.clone(),
                    palette,
                )),
            )
            .child(div().flex_1().min_w_0().child(field_with_caption(
                caption_row(
                    t!("networktools.ntp.field.burst").to_string(),
                    t!("networktools.ntp.hint.burst", max = NTP_BURST_LIMIT).to_string(),
                    ids::config_element(KIND, "info.burst"),
                    palette,
                ),
                burst_input,
                errors.burst.clone(),
                palette,
            )))
            .into_any_element();
        let limits_section = section(
            t!("networktools.common.section.limits").to_string(),
            palette,
            vec![rate_row],
        );

        let validation_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.rootDistance").to_string(),
                        t!(
                            "networktools.ntp.hint.rootDistanceLimit",
                            max = NTP_ROOT_DISTANCE_LIMIT_MS
                        )
                        .to_string(),
                        ids::config_element(KIND, "info.root-distance"),
                        palette,
                    ),
                    distance_input,
                    errors.root_distance.clone(),
                    palette,
                )),
            )
            .child(
                div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.maxOffset").to_string(),
                        t!(
                            "networktools.ntp.hint.maxOffset",
                            max = NTP_MAX_OFFSET_LIMIT_MS
                        )
                        .to_string(),
                        ids::config_element(KIND, "info.max-offset"),
                        palette,
                    ),
                    offset_input,
                    errors.max_offset.clone(),
                    palette,
                )),
            )
            .child(
                div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.ntp.field.dispersion").to_string(),
                        t!(
                            "networktools.ntp.hint.dispersion",
                            max = NTP_DISPERSION_LIMIT_MS
                        )
                        .to_string(),
                        ids::config_element(KIND, "info.dispersion"),
                        palette,
                    ),
                    dispersion_input,
                    errors.dispersion.clone(),
                    palette,
                )),
            )
            .into_any_element();
        let unsynchronized_field = field_with_caption(
            caption_row(
                t!("networktools.ntp.field.unsynchronized").to_string(),
                t!("networktools.ntp.hint.unsynchronized").to_string(),
                ids::config_element(KIND, "info.unsynchronized"),
                palette,
            ),
            unsynchronized_select,
            None,
            palette,
        );
        let validation_section = section(
            t!("networktools.ntp.section.validation").to_string(),
            palette,
            vec![validation_row, unsynchronized_field],
        );

        // The running state lives in the panel only; this window shows edits and
        // any validation or start error for this service.
        let mut body = Vec::new();
        if let Some(message) = status_message {
            body.push(
                div()
                    .text_xs()
                    .text_color(rgb(palette.danger))
                    .child(message)
                    .into_any_element(),
            );
        }
        body.push(basic_section);
        body.push(sync_section);
        body.push(advertisement_section);
        body.push(limits_section);
        body.push(validation_section);

        let footer = div()
            .flex_none()
            .border_t_1()
            .border_color(rgb(palette.border))
            .p_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.common.status.saveHint").to_string()),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "reset"),
                    t!("networktools.common.action.reset"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_ntp_config_draft(cx);
                })),
            )
            .child(
                NyaButton::new(ids::config_element(KIND, "cancel"), t!("common.cancel"))
                    .form_control()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.end_networktools_config_session(KIND, true, cx);
                    })),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "save"),
                    if self.networktools.is_running(KIND) {
                        t!("networktools.common.status.saveAndRestart")
                    } else {
                        t!("common.save")
                    },
                )
                .form_control()
                .variant(NyaButtonVariant::Primary)
                .disabled(errors.any() || self.networktools.is_busy(KIND))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_networktools_config(KIND, cx);
                })),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .id(ids::config_element(KIND, "scroll"))
                        .size_full()
                        .overflow_y_scrollbar()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .children(body),
                ),
            )
            .child(footer)
            .into_any_element()
    }
}
