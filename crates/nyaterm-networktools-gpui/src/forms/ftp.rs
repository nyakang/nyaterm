use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSwitch, ThemePalette};

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::validation::ftp::FtpFieldErrors;

const SERVICE: &str = "ftp";

pub struct FtpFormInputs {
    pub bind_select: AnyElement,
    pub port_input: AnyElement,
    pub root_input: AnyElement,
    pub username_input: AnyElement,
    pub password_input: AnyElement,
    pub timeout_input: AnyElement,
    pub idle_input: AnyElement,
    pub connections_input: AnyElement,
    pub passive_min_input: AnyElement,
    pub passive_max_input: AnyElement,
}

pub enum FtpFormAction {
    BrowseRootDir,
    SetAllowAnonymous(bool),
    SetAllowUpload(bool),
    SetAllowOverwrite(bool),
    Reset,
    Cancel,
    Save,
}

pub type FtpFormHandler = Rc<dyn Fn(FtpFormAction, &mut Window, &mut App)>;

pub struct FtpFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub allow_anonymous: bool,
    pub allow_upload: bool,
    pub allow_overwrite: bool,
    pub running: bool,
    pub busy: bool,
    pub errors: FtpFieldErrors,
    pub inputs: FtpFormInputs,
    pub on_action: FtpFormHandler,
}

pub fn render_ftp_config_form(props: FtpFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_browse = props.on_action.clone();
    let on_anon = props.on_action.clone();
    let on_upload = props.on_action.clone();
    let on_overwrite = props.on_action.clone();
    let on_reset = props.on_action.clone();
    let on_cancel = props.on_action.clone();
    let on_save = props.on_action;

    let root_row = div()
        .flex()
        .items_end()
        .gap_2()
        .child(div().flex_1().min_w_0().child(inputs.root_input))
        .child(
            NyaButton::new(
                config_element_id(SERVICE, "browse"),
                t!("networktools.common.action.browse"),
            )
            .form_control()
            .on_click(move |_, window, cx| on_browse(FtpFormAction::BrowseRootDir, window, cx)),
        );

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
                t!("networktools.ftp.hint.firewall").to_string(),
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
        vec![
            address_row.into_any_element(),
            field_with_caption(
                caption_row(
                    t!("networktools.common.field.rootDir").to_string(),
                    t!("networktools.common.hint.security").to_string(),
                    config_element_id(SERVICE, "info.root"),
                    palette,
                ),
                root_row.into_any_element(),
                errors.root.clone(),
                palette,
            ),
        ],
    );

    let anonymous_label = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.text))
                .child(t!("networktools.ftp.field.allowAnonymous").to_string()),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("networktools.ftp.hint.anonymous").to_string()),
        )
        .into_any_element();
    let anonymous_row = switch_row(
        anonymous_label,
        NyaSwitch::new(config_element_id(SERVICE, "anonymous"))
            .checked(props.allow_anonymous)
            .on_click(move |value: &bool, window, cx| {
                on_anon(FtpFormAction::SetAllowAnonymous(*value), window, cx)
            }),
    );
    let login_section = section(
        t!("networktools.ftp.section.login").to_string(),
        palette,
        vec![
            anonymous_row,
            field_with_caption(
                caption_row(
                    t!("networktools.ftp.field.username").to_string(),
                    t!("networktools.ftp.hint.username").to_string(),
                    config_element_id(SERVICE, "info.username"),
                    palette,
                ),
                inputs.username_input,
                None,
                palette,
            ),
            field_with_caption(
                caption_row(
                    t!("networktools.ftp.field.password").to_string(),
                    t!("networktools.ftp.hint.password").to_string(),
                    config_element_id(SERVICE, "info.password"),
                    palette,
                ),
                inputs.password_input,
                errors.login.clone(),
                palette,
            ),
        ],
    );

    let limits_row = div()
        .flex()
        .items_start()
        .gap_3()
        .child(div().flex_1().min_w_0().child(field_with_error(
            inputs.timeout_input,
            errors.io_timeout.clone(),
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_error(
            inputs.idle_input,
            errors.idle_timeout.clone(),
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_error(
            inputs.connections_input,
            errors.connections.clone(),
            palette,
        )))
        .into_any_element();
    let passive_row = div()
        .flex()
        .items_end()
        .gap_2()
        .child(div().flex_1().min_w_0().child(inputs.passive_min_input))
        .child(
            div()
                .flex_none()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child("—"),
        )
        .child(div().flex_1().min_w_0().child(inputs.passive_max_input))
        .into_any_element();
    let limits_section = section(
        t!("networktools.common.section.limits").to_string(),
        palette,
        vec![
            limits_row,
            field_with_caption(
                caption_row(
                    t!("networktools.ftp.field.passivePorts").to_string(),
                    t!("networktools.ftp.hint.passivePorts").to_string(),
                    config_element_id(SERVICE, "info.passive"),
                    palette,
                ),
                passive_row,
                errors.passive.clone(),
                palette,
            ),
        ],
    );

    let upload_label = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.text))
                .child(t!("networktools.tftp.field.allowUpload").to_string()),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("networktools.tftp.hint.upload").to_string()),
        )
        .into_any_element();
    let upload_row = switch_row(
        upload_label,
        NyaSwitch::new(config_element_id(SERVICE, "upload"))
            .checked(props.allow_upload)
            .on_click(move |value: &bool, window, cx| {
                on_upload(FtpFormAction::SetAllowUpload(*value), window, cx)
            }),
    );
    let overwrite_row = switch_row(
        div()
            .text_sm()
            .text_color(rgb(palette.text))
            .child(t!("networktools.tftp.field.allowOverwrite").to_string())
            .into_any_element(),
        NyaSwitch::new(config_element_id(SERVICE, "overwrite"))
            .disabled(!props.allow_upload)
            .checked(props.allow_upload && props.allow_overwrite)
            .on_click(move |value: &bool, window, cx| {
                on_overwrite(FtpFormAction::SetAllowOverwrite(*value), window, cx)
            }),
    );
    let permissions_section = section(
        t!("networktools.common.section.permissions").to_string(),
        palette,
        vec![upload_row, overwrite_row],
    );

    config_window_shell(
        props.status_message,
        vec![
            basic_section,
            login_section,
            limits_section,
            permissions_section,
        ],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(FtpFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(FtpFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(FtpFormAction::Save, window, cx)),
        },
    )
}
