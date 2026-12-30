use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px};
use nyaterm_core::models::networktools::{
    NTP_BURST_LIMIT, NTP_DISPERSION_LIMIT_MS, NTP_MAX_OFFSET_LIMIT_MS, NTP_MAX_REQUESTS_LIMIT,
    NTP_PRECISION_MAX, NTP_PRECISION_MIN, NTP_ROOT_DISTANCE_LIMIT_MS, NTP_STRATUM_MAX,
    NTP_UPSTREAM_LIMIT,
};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, plain_caption, section,
};
use crate::validation::ntp::NtpFieldErrors;

const SERVICE: &str = "ntp";

pub struct NtpFormInputs {
    pub bind_select: AnyElement,
    pub sync_select: AnyElement,
    pub unsynchronized_select: AnyElement,
    pub port_input: AnyElement,
    pub upstreams_input: AnyElement,
    pub min_poll_input: AnyElement,
    pub max_poll_input: AnyElement,
    pub timeout_input: AnyElement,
    pub stratum_input: AnyElement,
    pub reference_input: AnyElement,
    pub precision_input: AnyElement,
    pub rate_input: AnyElement,
    pub burst_input: AnyElement,
    pub distance_input: AnyElement,
    pub offset_input: AnyElement,
    pub dispersion_input: AnyElement,
}

pub enum NtpFormAction {
    Reset,
    Cancel,
    Save,
}

pub type NtpFormHandler = Rc<dyn Fn(NtpFormAction, &mut Window, &mut App)>;

pub struct NtpFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub running: bool,
    pub busy: bool,
    pub errors: NtpFieldErrors,
    pub inputs: NtpFormInputs,
    pub on_action: NtpFormHandler,
}

pub fn render_ntp_config_form(props: NtpFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_reset = props.on_action.clone();
    let on_cancel = props.on_action.clone();
    let on_save = props.on_action;

    let address_row = div()
        .flex()
        .items_start()
        .gap_3()
        .child(div().flex_1().min_w_0().child(field_with_caption(
            plain_caption(
                t!("networktools.common.field.bindAddress").to_string(),
                palette,
            ),
            inputs.bind_select,
            errors.bind.clone(),
            palette,
        )))
        .child(div().w(px(120.)).flex_none().child(field_with_caption(
            caption_row(
                t!("networktools.common.field.port").to_string(),
                t!("networktools.ntp.hint.port").to_string(),
                config_element_id(SERVICE, "info.port"),
                palette,
            ),
            inputs.port_input,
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
            config_element_id(SERVICE, "info.upstreams"),
            palette,
        ),
        inputs.upstreams_input,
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
                config_element_id(SERVICE, "info.min-poll"),
                palette,
            ),
            inputs.min_poll_input,
            None,
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_caption(
            caption_row(
                t!("networktools.ntp.field.upstreamMaxPoll").to_string(),
                t!("networktools.ntp.hint.upstreamPoll").to_string(),
                config_element_id(SERVICE, "info.max-poll"),
                palette,
            ),
            inputs.max_poll_input,
            errors.poll.clone(),
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_caption(
            plain_caption(
                t!("networktools.ntp.field.upstreamTimeout").to_string(),
                palette,
            ),
            inputs.timeout_input,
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
                    config_element_id(SERVICE, "info.sync-mode"),
                    palette,
                ),
                inputs.sync_select,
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
                config_element_id(SERVICE, "info.stratum"),
                palette,
            ),
            inputs.stratum_input,
            errors.stratum.clone(),
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_caption(
            caption_row(
                t!("networktools.ntp.field.referenceId").to_string(),
                t!("networktools.ntp.hint.referenceId").to_string(),
                config_element_id(SERVICE, "info.reference-id"),
                palette,
            ),
            inputs.reference_input,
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
                    config_element_id(SERVICE, "info.precision"),
                    palette,
                ),
                inputs.precision_input,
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
                    config_element_id(SERVICE, "info.rate"),
                    palette,
                ),
                inputs.rate_input,
                errors.rate_limit.clone(),
                palette,
            )),
        )
        .child(div().flex_1().min_w_0().child(field_with_caption(
            caption_row(
                t!("networktools.ntp.field.burst").to_string(),
                t!("networktools.ntp.hint.burst", max = NTP_BURST_LIMIT).to_string(),
                config_element_id(SERVICE, "info.burst"),
                palette,
            ),
            inputs.burst_input,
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
                    config_element_id(SERVICE, "info.root-distance"),
                    palette,
                ),
                inputs.distance_input,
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
                    config_element_id(SERVICE, "info.max-offset"),
                    palette,
                ),
                inputs.offset_input,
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
                    config_element_id(SERVICE, "info.dispersion"),
                    palette,
                ),
                inputs.dispersion_input,
                errors.dispersion.clone(),
                palette,
            )),
        )
        .into_any_element();
    let unsynchronized_field = field_with_caption(
        caption_row(
            t!("networktools.ntp.field.unsynchronized").to_string(),
            t!("networktools.ntp.hint.unsynchronized").to_string(),
            config_element_id(SERVICE, "info.unsynchronized"),
            palette,
        ),
        inputs.unsynchronized_select,
        None,
        palette,
    );
    let validation_section = section(
        t!("networktools.ntp.section.validation").to_string(),
        palette,
        vec![validation_row, unsynchronized_field],
    );

    config_window_shell(
        props.status_message,
        vec![
            basic_section,
            sync_section,
            advertisement_section,
            limits_section,
            validation_section,
        ],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(NtpFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(NtpFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(NtpFormAction::Save, window, cx)),
        },
    )
}
