use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSwitch, ThemePalette};

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::validation::ssh::SshFieldErrors;

const SERVICE: &str = "ssh";

pub struct SshFormInputs {
    pub bind_select: AnyElement,
    pub port_input: AnyElement,
    pub root_input: AnyElement,
    pub username_input: AnyElement,
    pub password_input: AnyElement,
    pub keys_input: AnyElement,
    pub shell_input: AnyElement,
    pub timeout_input: AnyElement,
    pub idle_input: AnyElement,
    pub connections_input: AnyElement,
    pub keepalive_input: AnyElement,
    pub attempts_input: AnyElement,
}

pub enum SshFormAction {
    BrowseRootDir,
    SetAllowShell(bool),
    SetAllowSftp(bool),
    SetAllowUpload(bool),
    SetAllowOverwrite(bool),
    Reset,
    Cancel,
    Save,
}

pub type SshFormHandler = Rc<dyn Fn(SshFormAction, &mut Window, &mut App)>;

pub struct SshFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub host_key: Option<String>,
    pub allow_shell: bool,
    pub allow_sftp: bool,
    pub allow_upload: bool,
    pub allow_overwrite: bool,
    pub running: bool,
    pub busy: bool,
    pub errors: SshFieldErrors,
    pub inputs: SshFormInputs,
    pub on_action: SshFormHandler,
}

pub fn render_ssh_config_form(props: SshFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_browse = props.on_action.clone();
    let on_shell = props.on_action.clone();
    let on_sftp = props.on_action.clone();
    let on_upload = props.on_action.clone();
    let on_overwrite = props.on_action.clone();
    let on_reset = props.on_action.clone();
    let on_cancel = props.on_action.clone();
    let on_save = props.on_action;

    let root_picker = div()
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
            .on_click(move |_, window, cx| on_browse(SshFormAction::BrowseRootDir, window, cx)),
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
                t!("networktools.ssh.hint.firewall").to_string(),
                config_element_id(SERVICE, "info.port"),
                palette,
            ),
            inputs.port_input,
            errors.port.clone(),
            palette,
        )));

    let mut basic_rows = vec![address_row.into_any_element()];
    if let Some(fingerprint) = props.host_key {
        basic_rows.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.ssh.field.hostKey").to_string()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(rgb(palette.text))
                        .child(fingerprint),
                )
                .into_any_element(),
        );
    }
    let basic_section = section(
        t!("networktools.common.section.basic").to_string(),
        palette,
        basic_rows,
    );

    let login_section = section(
        t!("networktools.ssh.section.login").to_string(),
        palette,
        vec![
            field_with_caption(
                caption_row(
                    t!("networktools.ssh.field.username").to_string(),
                    t!("networktools.ssh.hint.username").to_string(),
                    config_element_id(SERVICE, "info.username"),
                    palette,
                ),
                inputs.username_input,
                None,
                palette,
            ),
            field_with_caption(
                caption_row(
                    t!("networktools.ssh.field.password").to_string(),
                    t!("networktools.ssh.hint.password").to_string(),
                    config_element_id(SERVICE, "info.password"),
                    palette,
                ),
                inputs.password_input,
                errors.login.clone(),
                palette,
            ),
            field_with_caption(
                plain_caption(
                    t!("networktools.ssh.field.authorizedKeys").to_string(),
                    palette,
                ),
                inputs.keys_input,
                None,
                palette,
            ),
        ],
    );

    let shell_label = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.text))
                .child(t!("networktools.ssh.field.allowShell").to_string()),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("networktools.ssh.hint.shell").to_string()),
        )
        .into_any_element();
    let shell_row = switch_row(
        shell_label,
        NyaSwitch::new(config_element_id(SERVICE, "shell"))
            .checked(props.allow_shell)
            .on_click(move |value: &bool, window, cx| {
                on_shell(SshFormAction::SetAllowShell(*value), window, cx)
            }),
    );
    let sftp_row = switch_row(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text))
                    .child(t!("networktools.ssh.field.allowSftp").to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.ssh.hint.sftp").to_string()),
            )
            .into_any_element(),
        NyaSwitch::new(config_element_id(SERVICE, "sftp"))
            .checked(props.allow_sftp)
            .on_click(move |value: &bool, window, cx| {
                on_sftp(SshFormAction::SetAllowSftp(*value), window, cx)
            }),
    );
    let root_row = field_with_caption(
        caption_row(
            t!("networktools.common.field.rootDir").to_string(),
            t!("networktools.common.hint.security").to_string(),
            config_element_id(SERVICE, "info.root"),
            palette,
        ),
        root_picker.into_any_element(),
        errors.root.clone(),
        palette,
    );
    let shell_program_row = field_with_caption(
        caption_row(
            t!("networktools.ssh.field.shellProgram").to_string(),
            t!("networktools.ssh.hint.shell").to_string(),
            config_element_id(SERVICE, "info.shell"),
            palette,
        ),
        inputs.shell_input,
        None,
        palette,
    );
    let capability_section = section(
        t!("networktools.ssh.section.capabilities").to_string(),
        palette,
        vec![
            shell_row,
            shell_program_row,
            sftp_row,
            root_row,
            if let Some(message) = errors.capability.clone() {
                div()
                    .text_xs()
                    .text_color(rgb(palette.danger))
                    .child(message)
                    .into_any_element()
            } else {
                div().into_any_element()
            },
        ],
    );

    let upload_row = switch_row(
        div()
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
            .into_any_element(),
        NyaSwitch::new(config_element_id(SERVICE, "upload"))
            .disabled(!props.allow_sftp)
            .checked(props.allow_sftp && props.allow_upload)
            .on_click(move |value: &bool, window, cx| {
                on_upload(SshFormAction::SetAllowUpload(*value), window, cx)
            }),
    );
    let overwrite_row = switch_row(
        div()
            .text_sm()
            .text_color(rgb(palette.text))
            .child(t!("networktools.tftp.field.allowOverwrite").to_string())
            .into_any_element(),
        NyaSwitch::new(config_element_id(SERVICE, "overwrite"))
            .disabled(!props.allow_sftp || !props.allow_upload)
            .checked(props.allow_sftp && props.allow_upload && props.allow_overwrite)
            .on_click(move |value: &bool, window, cx| {
                on_overwrite(SshFormAction::SetAllowOverwrite(*value), window, cx)
            }),
    );
    let permissions_section = section(
        t!("networktools.common.section.permissions").to_string(),
        palette,
        vec![upload_row, overwrite_row],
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
    let auth_row = div()
        .flex()
        .items_start()
        .gap_3()
        .child(div().flex_1().min_w_0().child(field_with_error(
            inputs.keepalive_input,
            errors.keepalive.clone(),
            palette,
        )))
        .child(div().flex_1().min_w_0().child(field_with_error(
            inputs.attempts_input,
            errors.auth_attempts.clone(),
            palette,
        )))
        .into_any_element();
    let limits_section = section(
        t!("networktools.common.section.limits").to_string(),
        palette,
        vec![limits_row, auth_row],
    );

    config_window_shell(
        props.status_message,
        vec![
            basic_section,
            login_section,
            capability_section,
            permissions_section,
            limits_section,
        ],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(SshFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(SshFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(SshFormAction::Save, window, cx)),
        },
    )
}
