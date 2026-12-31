//! A single temporary connection draft lives exactly as long as its dialog.
use crate::features::{
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, Render, Window, div, prelude::*, px,
};
use nyaterm_connections_gpui::temporary_link::{self, Controls};
use nyaterm_core::temporary_connection::{
    TemporaryLinkError, TemporaryLinkProtocol as Protocol,
    draft::{Draft, Target},
};
use nyaterm_ui::{NyaInputShell, NyaSelect, NyaSelectOption, NyaSelectState};
use std::sync::Arc;

pub(super) struct ProtocolChanged(pub Protocol);

pub(super) struct TemporaryLinkPanel {
    pub(super) draft: Draft,
    pub(super) appearance: FormAppearance,
    pub(super) devices: Arc<[NyaSelectOption]>,
    pub(super) device_status: Option<String>,
    pub(super) controls: LocalForm,
    pub(super) error: Option<TemporaryLinkError>,
}

impl EventEmitter<ProtocolChanged> for TemporaryLinkPanel {}

impl TemporaryLinkPanel {
    pub(super) fn switch(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        if self.draft.protocol == protocol {
            return;
        }
        self.draft.protocol = protocol;
        self.controls.remove_input("temporary-ssh.link", cx);
        self.devices = Arc::default();
        self.device_status = None;
        self.error = self.draft.live_error();
        cx.emit(ProtocolChanged(protocol));
        cx.notify();
    }

    pub(super) fn edit_link(&mut self, text: &str, cx: &mut Context<Self>) {
        text.clone_into(&mut self.draft.link);
        self.edited(cx);
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        let error = self.draft.live_error();
        if self.error != error || self.draft.protocol == Protocol::Adb {
            self.error = error;
            cx.notify();
        }
    }

    pub(super) fn validate(&mut self, cx: &mut Context<Self>) -> Result<Target, Protocol> {
        self.draft.parse().map_err(|error| {
            self.error = Some(error);
            cx.notify();
            self.draft.protocol
        })
    }

    fn select(&self, id: &'static str, state: Entity<NyaSelectState>) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .h(px(self.appearance.metrics.form_control_height()))
            .child(NyaSelect::new(&state))
            .into_any_element()
    }

    fn device_select(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.devices.is_empty() {
            return None;
        }
        let protocol = self.draft.protocol;
        let (id, selected) = match protocol {
            Protocol::Adb => (
                "temporary-link-adb-device",
                self.devices
                    .iter()
                    .find(|item| item.value() == self.draft.link)
                    .map(|item| item.value().to_owned()),
            ),
            Protocol::Serial => (
                "temporary-link-serial-port",
                (!self.draft.port.is_empty()).then(|| self.draft.port.clone()),
            ),
            _ => return None,
        };
        let state = self.controls.select_shared(
            id.into(),
            self.devices.clone(),
            selected,
            move |panel: &mut Self, value, cx| {
                if panel.draft.protocol != protocol {
                    return;
                }
                if protocol == Protocol::Adb {
                    panel.controls.remove_input("temporary-ssh.link", cx);
                    panel.edit_link(value, cx);
                } else {
                    value.clone_into(&mut panel.draft.port);
                    panel.edited(cx);
                }
            },
            cx,
        );
        Some(self.select(id, state))
    }
}

impl Render for TemporaryLinkPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = self.appearance.metrics;
        let protocol = self.draft.protocol;
        let id = "temporary-link-protocol";
        let picker = self.controls.select(
            id.into(),
            temporary_link::protocols(),
            Some(protocol.as_str().into()),
            false,
            |panel: &mut Self, value, cx| {
                let protocol = match value {
                    "ssh" => Protocol::Ssh,
                    "telnet" => Protocol::Telnet,
                    "serial" => Protocol::Serial,
                    "adb" => Protocol::Adb,
                    "et" => Protocol::Et,
                    "mosh" => Protocol::Mosh,
                    _ => return,
                };
                panel.switch(protocol, cx);
            },
            cx,
        );
        let serial = protocol == Protocol::Serial;
        let id = if serial {
            "temporary-ssh.baud-rate"
        } else {
            "temporary-ssh.link"
        };
        let input = self.controls.input(
            id.into(),
            if serial {
                self.draft.baud()
            } else {
                &self.draft.link
            },
            TextInputSetup::placeholder(temporary_link::placeholder(protocol)),
            move |panel: &mut Self, text, cx| {
                if serial {
                    panel.draft.set_baud(text);
                    panel.edited(cx);
                } else {
                    panel.edit_link(text, cx);
                }
            },
            cx,
        );
        let input = NyaInputShell::new(id, &input)
            .metrics(metrics)
            .into_any_element();
        let devices = self.device_select(cx);
        let (target, extra) = if serial {
            (devices, Some(input))
        } else {
            (Some(input), devices)
        };
        temporary_link::render(
            self.appearance.palette,
            metrics.form_control_height(),
            Controls {
                protocol: self.select("temporary-link-protocol", picker),
                target,
                extra,
                device_status: self.device_status.clone(),
                error: self.error,
            },
        )
    }
}
