use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_HTTP_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::http::{
    HttpFormAction, HttpFormInputs, HttpFormProps, render_http_config_form,
};

use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::text_inputs::TextInputSetup;

use super::{config_input_id, validation};

impl NetworkToolConfigPanel {
    pub(in crate::features::networktools) fn http_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let draft = self.http_draft_mut().clone();
        let status_message = self.message();
        let port_value = self
            .config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let root_value = self
            .config_input_value("root", cx)
            .unwrap_or_else(|| draft.root_dir.clone());
        let timeout_value = self
            .config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.io_timeout_secs.to_string());
        let idle_value = self
            .config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let root_probe = self.root_dir_probe(root_value.trim());
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &timeout_value,
            &idle_value,
            &connections_value,
            root_probe,
        );

        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_HTTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = HttpFormInputs {
            bind_select: self.bind_address_select(selected_bind, cx),
            port_input: self
                .text_input_box(
                    config_input_id("port"),
                    &draft.port.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            root_input: self
                .text_input_box(
                    config_input_id("root"),
                    &draft.root_dir,
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            timeout_input: self
                .text_input_field(
                    config_input_id("timeout"),
                    t!("networktools.common.field.timeout"),
                    &draft.io_timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            idle_input: self
                .text_input_field(
                    config_input_id("idle-timeout"),
                    t!("networktools.http.field.idleTimeout"),
                    &draft.idle_timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            connections_input: self
                .text_input_field(
                    config_input_id("connections"),
                    t!("networktools.http.field.connections"),
                    &draft.max_connections.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
        };

        let panel = cx.weak_entity();
        let on_action = Rc::new(
            move |action: HttpFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |this, cx| {
                    if this.closed || this.status.busy {
                        return;
                    }
                    match action {
                        HttpFormAction::BrowseRootDir => this.browse(cx),
                        HttpFormAction::SetDirectoryListing(value) => {
                            this.http_draft_mut().directory_listing = value;
                            cx.notify();
                        }
                        HttpFormAction::Reset => this.reset_http_config_draft(cx),
                        HttpFormAction::Cancel => this.close(cx),
                        HttpFormAction::Save => this.save_http_config(cx),
                    }
                });
            },
        );

        render_http_config_form(HttpFormProps {
            palette,
            status_message,
            directory_listing: draft.directory_listing,
            running: self.status.running,
            busy: self.status.busy,
            errors,
            inputs,
            on_action,
        })
    }
}
