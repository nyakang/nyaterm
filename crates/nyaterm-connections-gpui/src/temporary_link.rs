//! Temporary connection controls and protocol-specific layout.
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px, rgb};
use nyaterm_core::temporary_connection::{TemporaryLinkError, TemporaryLinkProtocol as Protocol};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaSelectOption, ThemePalette};

pub fn protocols() -> Vec<NyaSelectOption> {
    vec![
        NyaSelectOption::new("mosh", "Mosh"),
        NyaSelectOption::new("et", "ET"),
        NyaSelectOption::new("ssh", t!("temporarySsh.protocolSsh")),
        NyaSelectOption::new("telnet", t!("temporarySsh.protocolTelnet")),
        NyaSelectOption::new("serial", t!("temporarySsh.protocolSerial")),
        NyaSelectOption::new("adb", "ADB"),
    ]
}

pub fn placeholder(protocol: Protocol) -> String {
    match protocol {
        Protocol::Adb => format!("{} / 192.168.1.2:5555", t!("android.deviceSerial")),
        Protocol::Et => "et://user@host:22".into(),
        Protocol::Mosh => "mosh://user@host:22".into(),
        Protocol::Ssh => t!("temporarySsh.placeholder").into_owned(),
        Protocol::Telnet => t!("temporarySsh.telnetPlaceholder").into_owned(),
        Protocol::Serial => t!("temporarySsh.baudRatePlaceholder").into_owned(),
    }
}

pub struct Controls {
    pub protocol: AnyElement,
    pub target: Option<AnyElement>,
    pub extra: Option<AnyElement>,
    pub device_status: Option<String>,
    pub error: Option<TemporaryLinkError>,
}

pub fn render(palette: ThemePalette, height: f32, controls: Controls) -> AnyElement {
    let target = controls.target.unwrap_or_else(|| {
        div()
            .h(px(height))
            .w_full()
            .rounded(radius::SMALL)
            .border_1()
            .border_color(rgb(palette.border))
            .px_2()
            .flex()
            .items_center()
            .text_xs()
            .text_color(rgb(palette.text_dimmed))
            .child(t!("temporarySsh.noSerialPortsFound"))
            .into_any_element()
    });
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .line_height(gpui::rems(1.0))
                .child(t!("temporarySsh.description")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .child(div().w(px(128.)).child(controls.protocol))
                .child(div().min_w_0().flex_1().child(target)),
        )
        .children(controls.extra)
        .when_some(controls.device_status, |this, status| {
            this.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(status),
            )
        })
        .when_some(controls.error, |this, error| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(t!(error.locale_key())),
            )
        })
        .into_any_element()
}
