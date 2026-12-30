use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSwitch, ThemePalette};

use crate::common::form::{
    ConfigWindowFooterProps, caption_row, config_element_id, config_window_shell,
    field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::validation::http::HttpFieldErrors;

const SERVICE: &str = "http";

pub struct HttpFormInputs {
    pub bind_select: AnyElement,
    pub port_input: AnyElement,
    pub root_input: AnyElement,
    pub timeout_input: AnyElement,
    pub idle_input: AnyElement,
    pub connections_input: AnyElement,
}

pub enum HttpFormAction {
    BrowseRootDir,
    SetDirectoryListing(bool),
    Reset,
    Cancel,
    Save,
}

pub type HttpFormHandler = Rc<dyn Fn(HttpFormAction, &mut Window, &mut App)>;

pub struct HttpFormProps {
    pub palette: ThemePalette,
    pub status_message: Option<String>,
    pub directory_listing: bool,
    pub running: bool,
    pub busy: bool,
    pub errors: HttpFieldErrors,
    pub inputs: HttpFormInputs,
    pub on_action: HttpFormHandler,
}

pub fn render_http_config_form(props: HttpFormProps) -> AnyElement {
    let palette = props.palette;
    let errors = props.errors;
    let inputs = props.inputs;
    let on_browse = props.on_action.clone();
    let on_listing = props.on_action.clone();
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
            .on_click(move |_, window, cx| on_browse(HttpFormAction::BrowseRootDir, window, cx)),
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
                t!("networktools.http.hint.firewall").to_string(),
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
    let limits_section = section(
        t!("networktools.common.section.limits").to_string(),
        palette,
        vec![limits_row],
    );

    let listing_label = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.text))
                .child(t!("networktools.http.field.directoryListing").to_string()),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("networktools.http.hint.directoryListing").to_string()),
        )
        .into_any_element();
    let listing_row = switch_row(
        listing_label,
        NyaSwitch::new(config_element_id(SERVICE, "directory-listing"))
            .checked(props.directory_listing)
            .on_click(move |value: &bool, window, cx| {
                on_listing(HttpFormAction::SetDirectoryListing(*value), window, cx)
            }),
    );
    let options_section = section(
        t!("networktools.http.section.options").to_string(),
        palette,
        vec![listing_row],
    );

    config_window_shell(
        props.status_message,
        vec![basic_section, limits_section, options_section],
        ConfigWindowFooterProps {
            service_log_name: SERVICE,
            palette,
            running: props.running,
            save_disabled: errors.any() || props.busy,
            on_reset: Rc::new(move |window, cx| on_reset(HttpFormAction::Reset, window, cx)),
            on_cancel: Rc::new(move |window, cx| on_cancel(HttpFormAction::Cancel, window, cx)),
            on_save: Rc::new(move |window, cx| on_save(HttpFormAction::Save, window, cx)),
        },
    )
}
