use crate::models::{NetworkProxyEditorField, NetworkTunnelEditorField};
use gpui::{AnyElement, Entity, SharedString, div, prelude::*, px};
use nyaterm_ui::{
    NyaInputShell, NyaInputState, NyaNumberInputState, NyaSelect, NyaSelectState, ThemePalette,
    presentation::number_input_box_from_state_with_metrics, sizing::UiMetrics,
};

impl NetworkTunnelEditorField {
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "network.tunnel-editor.name",
            Self::BindAddress => "network.tunnel-editor.bind-address",
            Self::ListenPort => "network.tunnel-editor.listen-port",
            Self::TargetHost => "network.tunnel-editor.target-host",
            Self::TargetPort => "network.tunnel-editor.target-port",
        }
    }
}
impl NetworkProxyEditorField {
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "network.proxy-editor.name",
            Self::Host => "network.proxy-editor.host",
            Self::Port => "network.proxy-editor.port",
            Self::Command => "network.proxy-editor.command",
            Self::Username => "network.proxy-editor.username",
            Self::Password => "network.proxy-editor.password",
        }
    }
}

pub(crate) struct Controls(pub ThemePalette, pub UiMetrics);

impl Controls {
    fn labeled(&self, label: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
        nyaterm_ui::presentation::forms::field(self.0, label.into(), control).into_any_element()
    }

    pub(crate) fn input(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        input: &Entity<NyaInputState>,
    ) -> AnyElement {
        let shell = NyaInputShell::new(id, input).metrics(self.1);
        self.labeled(
            label,
            if id == NetworkProxyEditorField::Command.id() {
                shell.multi_line()
            } else {
                shell
            },
        )
    }

    pub(crate) fn port(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        field: &Entity<NyaNumberInputState>,
    ) -> AnyElement {
        self.labeled(
            label,
            number_input_box_from_state_with_metrics(id.into(), self.0, field.clone(), self.1),
        )
    }

    pub(crate) fn select(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        field: &Entity<NyaSelectState>,
    ) -> AnyElement {
        self.labeled(
            label,
            div()
                .id(id)
                .w_full()
                .h(px(self.1.form_control_height()))
                .child(NyaSelect::new(field)),
        )
    }
}
