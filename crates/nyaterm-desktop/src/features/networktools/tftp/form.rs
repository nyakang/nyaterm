use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_TFTP_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::tftp::{
    TftpFormAction, TftpFormInputs, TftpFormProps, render_tftp_config_form,
};

use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::text_inputs::TextInputSetup;

use super::{config_input_id, validation};

impl NetworkToolConfigPanel {
    pub(in crate::features::networktools) fn tftp_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let draft = self.tftp_draft_mut().clone();
        let status_message = self.message();
        let port_value = self
            .config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let root_value = self
            .config_input_value("root", cx)
            .unwrap_or_else(|| draft.root_dir.clone());
        let block_value = self
            .config_input_value("block-size", cx)
            .unwrap_or_else(|| draft.block_size.to_string());
        let timeout_value = self
            .config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.timeout_secs.to_string());
        let concurrency_value = self
            .config_input_value("concurrency", cx)
            .unwrap_or_else(|| draft.max_concurrency.to_string());
        let root_probe = self.root_dir_probe(root_value.trim());
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &block_value,
            &timeout_value,
            &concurrency_value,
            root_probe,
        );

        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_TFTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = TftpFormInputs {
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
            block_input: self
                .text_input_box(
                    config_input_id("block-size"),
                    &draft.block_size.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            timeout_input: self
                .text_input_field(
                    config_input_id("timeout"),
                    t!("networktools.common.field.timeout"),
                    &draft.timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            concurrency_input: self
                .text_input_field(
                    config_input_id("concurrency"),
                    t!("networktools.common.field.concurrency"),
                    &draft.max_concurrency.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
        };

        let panel = cx.weak_entity();
        let on_action = Rc::new(
            move |action: TftpFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |this, cx| {
                    if this.closed || this.status.busy {
                        return;
                    }
                    match action {
                        TftpFormAction::BrowseRootDir => this.browse(cx),
                        TftpFormAction::SetAllowUpload(value) => {
                            this.tftp_draft_mut().allow_upload = value;
                            cx.notify();
                        }
                        TftpFormAction::SetAllowOverwrite(value) => {
                            this.tftp_draft_mut().allow_overwrite = value;
                            cx.notify();
                        }
                        TftpFormAction::Reset => this.reset_tftp_config_draft(cx),
                        TftpFormAction::Cancel => this.close(cx),
                        TftpFormAction::Save => this.save_tftp_config(cx),
                    }
                });
            },
        );

        render_tftp_config_form(TftpFormProps {
            palette,
            status_message,
            allow_upload: draft.allow_upload,
            allow_overwrite: draft.allow_overwrite,
            running: self.status.running,
            busy: self.status.busy,
            errors,
            inputs,
            on_action,
        })
    }
}
