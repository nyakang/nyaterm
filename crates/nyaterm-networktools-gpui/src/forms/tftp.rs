use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSwitch, ThemePalette};

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::validation::tftp::TftpFieldErrors;

const SERVICE: &str = "tftp";

pub struct TftpFormInputs {
    pub bind_select: AnyElement,
    pub port_input: AnyElement,
    pub root_input: AnyElement,
    pub block_input: AnyElement,
    pub timeout_input: AnyElement,
    pub concurrency_input: AnyElement,
}

pub enum TftpFormAction {
    BrowseRootDir,
    SetAllowUpload(bool),
    SetAllowOverwrite(bool),
    Reset,
    Cancel,
    Save,
}

pub type TftpFormHandler = Rc<dyn Fn(TftpFormAction, &mut Window, &mut App)>;

pub struct TftpFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub allow_upload: bool,
    pub allow_overwrite: bool,
    pub running: bool,
    pub busy: bool,
    pub errors: TftpFieldErrors,
    pub inputs: TftpFormInputs,
    pub on_action: TftpFormHandler,
}

pub fn render_tftp_config_form(props: TftpFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_browse = props.on_action.clone();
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
            .on_click(move |_, window, cx| on_browse(TftpFormAction::BrowseRootDir, window, cx)),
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
            errors.common.bind.clone(),
            palette,
        )))
        .child(div().w(px(120.)).flex_none().child(field_with_caption(
            caption_row(
                t!("networktools.common.field.port").to_string(),
                t!("networktools.common.hint.firewall").to_string(),
                config_element_id(SERVICE, "info.port"),
                palette,
            ),
            inputs.port_input,
            errors.common.port.clone(),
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
                errors.common.root.clone(),
                palette,
            ),
        ],
    );

    let limits_section = section(
        t!("networktools.common.section.limits").to_string(),
        palette,
        vec![
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(div().flex_1().min_w_0().child(field_with_caption(
                    caption_row(
                        t!("networktools.tftp.field.blockSize").to_string(),
                        t!("networktools.tftp.hint.blockSize").to_string(),
                        config_element_id(SERVICE, "info.block-size"),
                        palette,
                    ),
                    inputs.block_input,
                    errors.block.clone(),
                    palette,
                )))
                .child(div().flex_1().min_w_0().child(field_with_error(
                    inputs.timeout_input,
                    errors.common.timeout.clone(),
                    palette,
                )))
                .child(div().flex_1().min_w_0().child(field_with_error(
                    inputs.concurrency_input,
                    errors.common.concurrency.clone(),
                    palette,
                )))
                .into_any_element(),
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
                on_upload(TftpFormAction::SetAllowUpload(*value), window, cx)
            }),
    );
    let overwrite_row = switch_row(
        div()
            .text_sm()
            .text_color(rgb(palette.text))
            .child(t!("networktools.tftp.field.allowOverwrite").to_string())
            .into_any_element(),
        NyaSwitch::new(config_element_id(SERVICE, "overwrite"))
            .checked(props.allow_overwrite)
            .on_click(move |value: &bool, window, cx| {
                on_overwrite(TftpFormAction::SetAllowOverwrite(*value), window, cx)
            }),
    );
    let permissions_section = section(
        t!("networktools.common.section.permissions").to_string(),
        palette,
        vec![upload_row, overwrite_row],
    );

    config_window_shell(
        props.status_message,
        vec![basic_section, limits_section, permissions_section],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(TftpFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(TftpFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(TftpFormAction::Save, window, cx)),
        },
    )
}
