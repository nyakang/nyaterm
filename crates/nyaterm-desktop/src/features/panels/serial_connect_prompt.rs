//! Presentation for the saved-connection serial parameter prompt.

use std::collections::HashSet;

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_transport::{SerialPortInfo, SerialPortTransport};
use nyaterm_ui::NyaSelectOption;

use crate::features::NyaTermApp;
use crate::features::session::serial_connect_prompt::SERIAL_PROMPT_CUSTOM_PORT;
use crate::features::text_inputs::TextInputSetup;

fn manual_device_field_visible(device_count: usize, custom_port: bool) -> bool {
    device_count == 0 || custom_port
}

/// Everything a user might recognise a device by, whether or not the label has
/// room to show it: name, USB strings, ids in both hex and decimal, serial
/// number, and the bus. The dropdown's search box matches this text.
fn serial_port_search_text(port: &SerialPortInfo) -> String {
    let mut parts = vec![port.port_name.clone()];
    if let Some(product) = &port.product {
        parts.push(product.clone());
    }
    if let Some(manufacturer) = &port.manufacturer {
        parts.push(manufacturer.clone());
    }
    if let (Some(vid), Some(pid)) = (port.usb_vid, port.usb_pid) {
        parts.push(format!("{vid:04x}:{pid:04x}"));
    }
    if let Some(vid) = port.usb_vid {
        parts.push(format!("{vid:04x}"));
        parts.push(vid.to_string());
    }
    if let Some(pid) = port.usb_pid {
        parts.push(format!("{pid:04x}"));
        parts.push(pid.to_string());
    }
    if let Some(serial) = &port.usb_serial {
        parts.push(serial.clone());
    }
    match port.transport {
        SerialPortTransport::Usb => parts.push("USB".to_string()),
        SerialPortTransport::Pci => parts.push("PCI".to_string()),
        SerialPortTransport::Bluetooth => parts.push("Bluetooth".to_string()),
        SerialPortTransport::Unknown => {}
    }
    parts.join(" ")
}

/// Rows of the device dropdown: devices first (a busy one stays visible but
/// cannot be picked), then the free-text escape hatch. Search text is attached
/// here so fields the label omits are still searchable.
fn serial_prompt_device_options(
    ports: &[SerialPortInfo],
    in_use: &HashSet<String>,
    in_use_label: &str,
    custom_label: &str,
) -> Vec<NyaSelectOption> {
    let mut options = ports
        .iter()
        .map(|port| {
            let busy = in_use.contains(&port.port_name);
            let label = match port.detail() {
                Some(detail) if busy => {
                    format!("{} · {detail} · {in_use_label}", port.port_name)
                }
                Some(detail) => format!("{} · {detail}", port.port_name),
                None if busy => format!("{} · {in_use_label}", port.port_name),
                None => port.port_name.clone(),
            };
            NyaSelectOption::new(port.port_name.clone(), label)
                .disabled(busy)
                .search_text(serial_port_search_text(port))
        })
        .collect::<Vec<_>>();
    options.push(NyaSelectOption::new(
        SERIAL_PROMPT_CUSTOM_PORT,
        custom_label.to_string(),
    ));
    options
}

impl NyaTermApp {
    pub(in crate::features) fn serial_connect_prompt_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(state) = self.session.serial_connect_prompt() else {
            return div().into_any_element();
        };
        let connection_name = state.connection_name.clone();
        let ask_port = state.ask_port;
        let ask_baud_rate = state.ask_baud_rate;
        let custom_port = state.custom_port;
        let port_name = state.port_name.clone();
        let baud_rate = state.baud_rate.clone();
        let error_key = state.error;
        let in_use = self.session.serial_ports_in_use(
            state.continuation.reconnect_session_id(),
            state.continuation.request_id(),
        );
        let loading = self.connection_state.serial_ports_loading();
        let load_error = self
            .connection_state
            .serial_ports_error()
            .map(str::to_string);
        let reconnect_error = state
            .continuation
            .reconnect_session_id()
            .and_then(|id| self.session.start_reconnect_failure(id))
            .map(str::to_string);
        let serial_ports = self.connection_state.serial_ports().to_vec();

        let device_options = serial_prompt_device_options(
            &serial_ports,
            &in_use,
            t!("dialog.serialPortInUse").as_ref(),
            t!("serialPrompt.customPort").as_ref(),
        );

        let mut content = div().min_w_0().flex().flex_col().gap_3().child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .line_height(gpui::rems(1.0))
                .child(t!(
                    "serialPrompt.description",
                    name = connection_name.as_str()
                )),
        );

        if ask_port {
            let devices = serial_ports.len();
            let mut group = div().flex().flex_col().gap_1().child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("dialog.serialPort")),
            );
            if devices == 0 {
                group = group.child(
                    div()
                        .h(px(self.effective_ui_metrics().form_control_height()))
                        .w_full()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .px_2()
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(rgb(palette.text_dimmed))
                        .child(if loading {
                            t!("dialog.loadingSerialPorts").to_string()
                        } else if load_error.is_some() {
                            t!("dialog.serialPortsLoadFailed").to_string()
                        } else {
                            t!("dialog.noSerialPortsFound").to_string()
                        }),
                );
            } else {
                let choices = device_options;
                let selected = if custom_port {
                    SERIAL_PROMPT_CUSTOM_PORT.to_string()
                } else {
                    port_name.clone()
                };
                group = group.child(self.form_select_control_with_search(
                    "serial-prompt.port",
                    choices,
                    Some(selected),
                    false,
                    Some(t!("serialPrompt.searchPorts").into()),
                    cx,
                ));
            }
            if manual_device_field_visible(devices, custom_port) {
                group = group
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(t!("serialPrompt.manualPortHint")),
                    )
                    .child(self.text_input_box(
                        "serial-prompt.port-path",
                        &port_name,
                        TextInputSetup::placeholder(t!("serialPrompt.portPathPlaceholder")),
                        cx,
                    ));
            }
            content = content.child(group);
        }

        if ask_baud_rate {
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("dialog.baudRate")),
                    )
                    .child(self.text_input_box(
                        "serial-prompt.baud",
                        &baud_rate,
                        TextInputSetup::placeholder(t!("serialPrompt.baudRatePlaceholder")),
                        cx,
                    )),
            );
        }

        content
            .when_some(load_error, |this, error| {
                this.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(format!("{}: {error}", t!("dialog.serialPortsLoadFailed"))),
                )
            })
            .when_some(reconnect_error, |this, error| {
                this.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(error),
                )
            })
            .when_some(error_key, |this, key| {
                this.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(t!(key)),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nyaterm_transport::{SerialPortInfo, SerialPortTransport};
    use nyaterm_ui::NyaSelectOption;

    use super::{
        manual_device_field_visible, serial_port_search_text, serial_prompt_device_options,
    };
    use crate::features::session::serial_connect_prompt::SERIAL_PROMPT_CUSTOM_PORT;

    fn ftdi_port() -> SerialPortInfo {
        SerialPortInfo {
            port_name: "COM3".into(),
            product: Some("FTDI Serial".into()),
            manufacturer: Some("FTDI".into()),
            usb_vid: Some(0x0403),
            usb_pid: Some(0x6001),
            usb_serial: Some("A1B2".into()),
            transport: SerialPortTransport::Usb,
        }
    }

    fn another_port() -> SerialPortInfo {
        SerialPortInfo {
            port_name: "COM9".into(),
            usb_vid: Some(0x0403),
            usb_pid: Some(0x6001),
            transport: SerialPortTransport::Usb,
            ..Default::default()
        }
    }

    /// The free-text field is the fallback when nothing is enumerated, so a
    /// machine without a single device is not a dead end.
    #[test]
    fn the_free_text_field_shows_whenever_there_is_nothing_to_pick() {
        assert!(manual_device_field_visible(0, false));
        assert!(!manual_device_field_visible(3, false));
        assert!(manual_device_field_visible(3, true));
    }

    /// Searching a long list should reach the identifiers the label leaves out.
    #[test]
    fn a_ports_search_text_carries_all_its_identifiers() {
        let text = serial_port_search_text(&ftdi_port());
        for needle in [
            "COM3",
            "FTDI Serial",
            "FTDI",
            "0403:6001",
            "0403",
            "1027",
            "6001",
            "24577",
            "A1B2",
            "USB",
        ] {
            assert!(text.contains(needle), "missing {needle} in {text}");
        }
    }

    /// A busy device is still visible (with the reason), but cannot be chosen,
    /// and the custom entry stays at the end of the filtered list.
    #[test]
    fn prompt_options_keep_busy_visible_and_custom_last() {
        let ports = [ftdi_port(), another_port()];
        let in_use = HashSet::from(["COM9".to_string()]);
        let options = serial_prompt_device_options(&ports, &in_use, "in use", "Custom device");

        assert_eq!(options.len(), 3);
        assert_eq!(
            options[0],
            NyaSelectOption::new("COM3", "COM3 · FTDI Serial · USB 0403:6001")
                .search_text(serial_port_search_text(&ports[0]))
        );
        assert_eq!(
            options[1],
            NyaSelectOption::new("COM9", "COM9 · USB 0403:6001 · in use")
                .disabled(true)
                .search_text(serial_port_search_text(&ports[1]))
        );
        assert_eq!(
            options[2],
            NyaSelectOption::new(SERIAL_PROMPT_CUSTOM_PORT, "Custom device")
        );
    }
}
