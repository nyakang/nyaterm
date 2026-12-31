//! Local device and baud fields for a single start or reconnect.
use super::SERIAL_PROMPT_CUSTOM_PORT;
use crate::features::{
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px};
use nyaterm_connections_gpui::serial_prompt::{self, Controls, Presentation};
use nyaterm_core::models::connection::serial_prompt::{
    Draft, SelectionError, SerialConnectSelection,
};
use nyaterm_i18n::t;
use nyaterm_transport::SerialPortInfo;
use nyaterm_ui::{NyaInputShell, NyaSelect, NyaSelectOption};
use std::{collections::HashSet, sync::Arc};

fn manual_device_field_visible(device_count: usize, custom_port: bool) -> bool {
    device_count == 0 || custom_port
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
                .search_text(port.search_text())
        })
        .collect::<Vec<_>>();
    options.push(NyaSelectOption::new(
        SERIAL_PROMPT_CUSTOM_PORT,
        custom_label.to_string(),
    ));
    options
}

pub(in crate::features::session) struct SerialPromptPanel {
    pub(in crate::features::session) draft: Draft,
    pub(in crate::features::session) error: Option<&'static str>,
    connection_name: String,
    appearance: FormAppearance,
    controls: LocalForm,
    devices: Arc<[NyaSelectOption]>,
    loading: bool,
    load_error: Option<String>,
    reconnect_error: Option<String>,
}

impl SerialPromptPanel {
    pub(super) fn new(draft: Draft, connection_name: String, appearance: FormAppearance) -> Self {
        Self {
            draft,
            connection_name,
            appearance,
            controls: Default::default(),
            devices: Arc::default(),
            loading: false,
            load_error: None,
            reconnect_error: None,
            error: None,
        }
    }

    pub(super) fn sync(&mut self, snapshot: Snapshot<'_>, cx: &mut Context<Self>) {
        if self.draft.refresh(
            snapshot.ports.iter().map(|port| port.port_name.as_str()),
            &snapshot.in_use,
        ) {
            self.controls.remove_input("serial-prompt.port-path", cx);
        }
        self.appearance = snapshot.appearance;
        self.devices = serial_prompt_device_options(
            snapshot.ports,
            &snapshot.in_use,
            t!("dialog.serialPortInUse").as_ref(),
            t!("serialPrompt.customPort").as_ref(),
        )
        .into();
        self.loading = snapshot.loading;
        self.load_error = snapshot.load_error.map(str::to_owned);
        self.reconnect_error = snapshot.reconnect_error.map(str::to_owned);
        cx.notify();
    }

    pub(super) fn validate(
        &mut self,
        in_use: &HashSet<String>,
        cx: &mut Context<Self>,
    ) -> Option<SerialConnectSelection> {
        match self.draft.selection(in_use) {
            Ok(selection) => Some(selection),
            Err(error) => {
                self.error = Some(match error {
                    SelectionError::MissingPort => "serialPrompt.portRequired",
                    SelectionError::InvalidBaud => "serialPrompt.baudRateInvalid",
                    SelectionError::Busy => "dialog.serialPortInUse",
                });
                cx.notify();
                None
            }
        }
    }

    pub(in crate::features::session) fn edit_port(&mut self, value: &str, cx: &mut Context<Self>) {
        self.draft.set_port_text(value);
        if self.error.take().is_some() {
            cx.notify();
        }
    }
    pub(in crate::features::session) fn edit_baud(&mut self, value: &str, cx: &mut Context<Self>) {
        self.draft.set_baud_text(value);
        if self.error.take().is_some() {
            cx.notify();
        }
    }
    pub(in crate::features::session) fn select_port(
        &mut self,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.draft
            .select_port((value != SERIAL_PROMPT_CUSTOM_PORT).then_some(value));
        self.controls.remove_input("serial-prompt.port-path", cx);
        self.error = None;
        cx.notify();
    }
    #[cfg(test)]
    pub(in crate::features::session) fn manual_field(
        &self,
    ) -> gpui::Entity<nyaterm_ui::NyaInputState> {
        self.controls
            .field("serial-prompt.port-path")
            .expect("manual port input")
    }

    pub(super) fn discard(&mut self, cx: &mut Context<Self>) {
        self.controls.discard(cx);
    }
}

pub(super) struct Snapshot<'a> {
    pub appearance: FormAppearance,
    pub ports: &'a [SerialPortInfo],
    pub in_use: HashSet<String>,
    pub loading: bool,
    pub load_error: Option<&'a str>,
    pub reconnect_error: Option<&'a str>,
}

impl Render for SerialPromptPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = self.appearance.metrics;
        // The last option is the custom-device action.
        let count = self.devices.len().saturating_sub(1);
        let device = (self.draft.questions.port && count > 0).then(|| {
            let selected = if self.draft.custom_port() {
                SERIAL_PROMPT_CUSTOM_PORT
            } else {
                self.draft.port_name()
            };
            let select = self.controls.select_shared(
                "serial-prompt.port".into(),
                self.devices.clone(),
                Some(selected.to_owned()),
                Self::select_port,
                cx,
            );
            select.update(cx, |select, cx| {
                select.set_searchable(true, cx);
                select.set_search_placeholder(Some(t!("serialPrompt.searchPorts")), cx);
            });
            div()
                .id("serial-prompt.port")
                .w_full()
                .h(px(metrics.form_control_height()))
                .child(NyaSelect::new(&select))
                .into_any_element()
        });
        let manual = (self.draft.questions.port
            && manual_device_field_visible(count, self.draft.custom_port()))
        .then(|| {
            let id = "serial-prompt.port-path";
            let field = self.controls.input(
                id.into(),
                self.draft.port_name(),
                TextInputSetup::placeholder(t!("serialPrompt.portPathPlaceholder")),
                Self::edit_port,
                cx,
            );
            NyaInputShell::new(id, &field)
                .metrics(metrics)
                .into_any_element()
        });
        let baud = self.draft.questions.baud_rate.then(|| {
            let id = "serial-prompt.baud";
            let field = self.controls.input(
                id.into(),
                self.draft.baud_rate(),
                TextInputSetup::placeholder(t!("serialPrompt.baudRatePlaceholder")),
                Self::edit_baud,
                cx,
            );
            NyaInputShell::new(id, &field)
                .metrics(metrics)
                .into_any_element()
        });
        serial_prompt::render(
            self.appearance.palette,
            Presentation {
                connection_name: self.connection_name.clone(),
                height: metrics.form_control_height(),
                loading: self.loading,
                load_error: self.load_error.clone(),
                reconnect_error: self.reconnect_error.clone(),
                error: self.error,
            },
            Controls {
                device,
                manual,
                baud,
            },
        )
    }
}
#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nyaterm_transport::{SerialPortInfo, SerialPortTransport};
    use nyaterm_ui::NyaSelectOption;

    use super::{manual_device_field_visible, serial_prompt_device_options};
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
                .search_text(ports[0].search_text())
        );
        assert_eq!(
            options[1],
            NyaSelectOption::new("COM9", "COM9 · USB 0403:6001 · in use")
                .disabled(true)
                .search_text(ports[1].search_text())
        );
        assert_eq!(
            options[2],
            NyaSelectOption::new(SERIAL_PROMPT_CUSTOM_PORT, "Custom device")
        );
    }
}
