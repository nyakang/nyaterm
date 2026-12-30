use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSwitch, ThemePalette};

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::validation::telnet::TelnetFieldErrors;

const SERVICE: &str = "telnet";

pub struct TelnetFormInputs {
    pub bind_select: AnyElement,
    pub port_input: AnyElement,
    pub directory_input: AnyElement,
    pub username_input: AnyElement,
    pub password_input: AnyElement,
    pub shell_input: AnyElement,
    pub term_input: AnyElement,
    pub idle_input: AnyElement,
    pub connections_input: AnyElement,
    pub keepalive_input: AnyElement,
    pub attempts_input: AnyElement,
}

pub enum TelnetFormAction {
    BrowseWorkingDir,
    SetAllowAnonymous(bool),
    Reset,
    Cancel,
    Save,
}

pub type TelnetFormHandler = Rc<dyn Fn(TelnetFormAction, &mut Window, &mut App)>;

pub struct TelnetFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub allow_anonymous: bool,
    pub running: bool,
    pub busy: bool,
    pub errors: TelnetFieldErrors,
    pub inputs: TelnetFormInputs,
    pub on_action: TelnetFormHandler,
}

pub fn render_telnet_config_form(props: TelnetFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_browse = props.on_action.clone();
    let on_anon = props.on_action.clone();
    let on_reset = props.on_action.clone();
    let on_cancel = props.on_action.clone();
    let on_save = props.on_action;

    let directory_picker = div()
        .flex()
        .items_end()
        .gap_2()
        .child(div().flex_1().min_w_0().child(inputs.directory_input))
        .child(
            NyaButton::new(
                config_element_id(SERVICE, "browse"),
                t!("networktools.common.action.browse"),
            )
            .form_control()
            .on_click(move |_, window, cx| {
                on_browse(TelnetFormAction::BrowseWorkingDir, window, cx)
            }),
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
                t!("networktools.telnet.hint.port").to_string(),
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

    let plaintext_note = div()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(t!("networktools.telnet.hint.plaintext").to_string())
        .into_any_element();
    let login_section = section(
        t!("networktools.telnet.section.login").to_string(),
        palette,
        vec![
            plaintext_note,
            field_with_caption(
                caption_row(
                    t!("networktools.telnet.field.username").to_string(),
                    t!("networktools.telnet.hint.username").to_string(),
                    config_element_id(SERVICE, "info.username"),
                    palette,
                ),
                inputs.username_input,
                None,
                palette,
            ),
            field_with_caption(
                caption_row(
                    t!("networktools.telnet.field.password").to_string(),
                    t!("networktools.telnet.hint.password").to_string(),
                    config_element_id(SERVICE, "info.password"),
                    palette,
                ),
                inputs.password_input,
                errors.login.clone(),
                palette,
            ),
            switch_row(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.text))
                            .child(t!("networktools.telnet.field.allowAnonymous").to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("networktools.telnet.hint.allowAnonymous").to_string()),
                    )
                    .into_any_element(),
                NyaSwitch::new(config_element_id(SERVICE, "anonymous"))
                    .checked(props.allow_anonymous)
                    .on_click(move |value: &bool, window, cx| {
                        on_anon(TelnetFormAction::SetAllowAnonymous(*value), window, cx)
                    }),
            ),
        ],
    );

    let shell_section = section(
        t!("networktools.telnet.section.shell").to_string(),
        palette,
        vec![
            field_with_caption(
                caption_row(
                    t!("networktools.common.field.rootDir").to_string(),
                    t!("networktools.telnet.hint.workingDir").to_string(),
                    config_element_id(SERVICE, "info.root"),
                    palette,
                ),
                directory_picker.into_any_element(),
                errors.working_dir.clone(),
                palette,
            ),
            field_with_caption(
                caption_row(
                    t!("networktools.telnet.field.shellProgram").to_string(),
                    t!("networktools.telnet.hint.shell").to_string(),
                    config_element_id(SERVICE, "info.shell"),
                    palette,
                ),
                inputs.shell_input,
                None,
                palette,
            ),
            field_with_caption(
                caption_row(
                    t!("networktools.telnet.field.term").to_string(),
                    t!("networktools.telnet.hint.term").to_string(),
                    config_element_id(SERVICE, "info.term"),
                    palette,
                ),
                inputs.term_input,
                None,
                palette,
            ),
        ],
    );

    let limits_row = div()
        .flex()
        .items_start()
        .gap_3()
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
        vec![basic_section, login_section, shell_section, limits_section],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(TelnetFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(TelnetFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(TelnetFormAction::Save, window, cx)),
        },
    )
}
