//! Service-neutral form widgets shared by every network tool window.

use std::net::IpAddr;
use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_core::models::networktools::DEFAULT_TFTP_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaIconButton, NyaScrollable, NyaSwitch, NyaTooltip, ThemePalette,
};

/// Pure interface address snapshot supplied by the host application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceAddressView {
    pub interface: String,
    pub address: IpAddr,
    pub up: bool,
}

/// One selectable bind address. `value` is both the address the listener binds
/// and the option label shown on the left; the interface name or role is the
/// subtitle rendered on the right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindOption {
    pub value: String,
    pub subtitle: String,
}

/// Build the bind-address options from one interface snapshot.
pub fn bind_options(interfaces: &[InterfaceAddressView], saved: &str) -> Vec<BindOption> {
    let mut options = vec![
        BindOption {
            value: DEFAULT_TFTP_BIND_ADDRESS.to_string(),
            subtitle: t!("networktools.common.bind.allInterfaces").to_string(),
        },
        BindOption {
            value: "127.0.0.1".to_string(),
            subtitle: t!("networktools.common.bind.loopback").to_string(),
        },
        BindOption {
            value: "::".to_string(),
            subtitle: t!("networktools.common.bind.allInterfaces").to_string(),
        },
        BindOption {
            value: "::1".to_string(),
            subtitle: t!("networktools.common.bind.loopback").to_string(),
        },
    ];
    for interface in interfaces {
        if !interface.up
            || matches!(interface.address, IpAddr::V6(address) if address.is_unicast_link_local())
            || interface.address.is_loopback()
            || interface.address.is_unspecified()
        {
            continue;
        }
        let value = interface.address.to_string();
        if options.iter().any(|option| option.value == value) {
            continue;
        }
        options.push(BindOption {
            value,
            subtitle: interface.interface.clone(),
        });
    }
    let saved = saved.trim();
    if !saved.is_empty() && !options.iter().any(|option| option.value == saved) {
        options.push(BindOption {
            value: saved.to_string(),
            subtitle: t!("networktools.common.bind.savedUnavailable").to_string(),
        });
    }
    options
}

pub fn section(title: String, palette: ThemePalette, children: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div().flex().items_center().gap_2().child(
                div()
                    .text_sm()
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.text))
                    .child(title),
            ),
        )
        .children(children)
        .into_any_element()
}

pub fn switch_row(label: AnyElement, switch: NyaSwitch) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(div().min_w_0().flex_1().child(label))
        .child(switch)
        .into_any_element()
}

/// A field caption with an info icon whose tooltip carries the hint.
pub fn caption_row(label: String, hint: String, id: String, palette: ThemePalette) -> AnyElement {
    let tooltip_id = SharedString::from(format!("{id}.info-tooltip"));
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .id(tooltip_id)
                .flex()
                .tooltip(move |window, cx| {
                    let hint = hint.clone();
                    NyaTooltip::element(move |_, _| {
                        div()
                            .max_w(px(320.))
                            .flex()
                            .flex_col()
                            .children(hint.split('\n').map(|line| div().child(line.to_string())))
                    })
                    .build(window, cx)
                })
                .child(
                    NyaIconButton::new(id, "icons/info.svg")
                        .size(px(16.))
                        .icon_size(px(12.)),
                ),
        )
        .into_any_element()
}

pub fn plain_caption(label: String, palette: ThemePalette) -> AnyElement {
    div()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(label)
        .into_any_element()
}

pub fn field_with_error(
    field: AnyElement,
    error: Option<String>,
    palette: ThemePalette,
) -> AnyElement {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(field)
        .when_some(error, |this, message| {
            this.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.danger))
                    .child(message),
            )
        })
        .into_any_element()
}

pub fn field_with_caption(
    caption: AnyElement,
    input: AnyElement,
    error: Option<String>,
    palette: ThemePalette,
) -> AnyElement {
    field_with_error(
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(caption)
            .child(input)
            .into_any_element(),
        error,
        palette,
    )
}

pub fn config_element_id(service_log_name: &str, element: &str) -> String {
    format!("networktools.{service_log_name}.config.{element}")
}

pub type ConfigWindowAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct ConfigWindowFooterProps {
    pub service_log_name: &'static str,
    pub palette: ThemePalette,
    pub running: bool,
    pub save_disabled: bool,
    pub on_reset: ConfigWindowAction,
    pub on_cancel: ConfigWindowAction,
    pub on_save: ConfigWindowAction,
}

/// Shared scrollable body + action footer for all six service config windows.
pub fn config_window_shell(
    status_message: Option<String>,
    sections: Vec<AnyElement>,
    footer: ConfigWindowFooterProps,
) -> AnyElement {
    let palette = footer.palette;
    let service = footer.service_log_name;
    let mut body = Vec::with_capacity(sections.len() + 1);
    if let Some(message) = status_message {
        body.push(
            div()
                .text_xs()
                .text_color(rgb(palette.danger))
                .child(message)
                .into_any_element(),
        );
    }
    body.extend(sections);

    let on_reset = footer.on_reset;
    let on_cancel = footer.on_cancel;
    let on_save = footer.on_save;
    let footer_bar = div()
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
                config_element_id(service, "reset"),
                t!("networktools.common.action.reset"),
            )
            .form_control()
            .on_click(move |_, window, cx| on_reset(window, cx)),
        )
        .child(
            NyaButton::new(config_element_id(service, "cancel"), t!("common.cancel"))
                .form_control()
                .on_click(move |_, window, cx| on_cancel(window, cx)),
        )
        .child(
            NyaButton::new(
                config_element_id(service, "save"),
                if footer.running {
                    t!("networktools.common.status.saveAndRestart")
                } else {
                    t!("common.save")
                },
            )
            .form_control()
            .variant(NyaButtonVariant::Primary)
            .disabled(footer.save_disabled)
            .on_click(move |_, window, cx| on_save(window, cx)),
        );

    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div().flex_1().min_h_0().child(
                div()
                    .id(config_element_id(service, "scroll"))
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children(body),
            ),
        )
        .child(footer_bar)
        .into_any_element()
}

#[cfg(test)]
mod bind_option_tests {
    use crate::common::form::{BindOption, InterfaceAddressView, bind_options};

    fn preload() {
        nyaterm_i18n::preload().expect("catalog");
    }

    fn interface_address(interface: &str, address: &str, up: bool) -> InterfaceAddressView {
        InterfaceAddressView {
            interface: interface.to_string(),
            address: address.parse().expect("parse test address"),
            up,
        }
    }

    fn values(options: &[BindOption]) -> Vec<&str> {
        options.iter().map(|option| option.value.as_str()).collect()
    }

    #[test]
    fn fixed_entries_come_first_and_unusable_addresses_are_skipped() {
        preload();
        let interfaces = vec![
            interface_address("lo", "127.0.0.1", true),
            interface_address("lo", "::1", true),
            interface_address("any", "0.0.0.0", true),
            interface_address("eth1", "10.0.0.5", false),
            interface_address("eth0", "192.168.1.10", true),
        ];
        let options = bind_options(&interfaces, "");
        assert_eq!(
            values(&options),
            ["0.0.0.0", "127.0.0.1", "::", "::1", "192.168.1.10"]
        );
        assert_eq!(options[4].subtitle, "eth0");
    }

    #[test]
    fn every_address_on_a_multi_address_interface_is_listed_once() {
        preload();
        let interfaces = vec![
            interface_address("eth0", "192.168.1.10", true),
            interface_address("eth0", "10.0.0.10", true),
            interface_address("wlan0", "192.168.1.10", true),
        ];
        let options = bind_options(&interfaces, "");
        assert_eq!(
            values(&options),
            [
                "0.0.0.0",
                "127.0.0.1",
                "::",
                "::1",
                "192.168.1.10",
                "10.0.0.10"
            ]
        );
        assert_eq!(options[4].subtitle, "eth0");
        assert_eq!(options[5].subtitle, "eth0");
    }

    #[test]
    fn global_ipv6_addresses_are_offered_without_unscoped_link_local_addresses() {
        preload();
        let interfaces = vec![
            interface_address("lo", "::1", true),
            interface_address("any", "::", true),
            interface_address("eth0", "2001:db8::1", true),
            interface_address("eth0", "fe80::1", true),
            interface_address("eth0", "192.168.1.10", true),
        ];
        let options = bind_options(&interfaces, "");
        assert_eq!(
            values(&options),
            [
                "0.0.0.0",
                "127.0.0.1",
                "::",
                "::1",
                "2001:db8::1",
                "192.168.1.10"
            ]
        );
    }

    #[test]
    fn a_saved_address_missing_from_this_machine_is_kept_selectable() {
        preload();
        let interfaces = vec![interface_address("eth0", "192.168.1.10", true)];

        let missing = bind_options(&interfaces, " 192.168.50.7 ");
        assert_eq!(
            values(&missing),
            [
                "0.0.0.0",
                "127.0.0.1",
                "::",
                "::1",
                "192.168.1.10",
                "192.168.50.7"
            ]
        );
        assert!(!missing[5].subtitle.is_empty());

        let present = bind_options(&interfaces, "192.168.1.10");
        assert_eq!(
            values(&present),
            ["0.0.0.0", "127.0.0.1", "::", "::1", "192.168.1.10"]
        );

        let legacy_ipv6 = bind_options(&interfaces, "::1");
        assert_eq!(
            values(&legacy_ipv6),
            ["0.0.0.0", "127.0.0.1", "::", "::1", "192.168.1.10"]
        );
    }
}
