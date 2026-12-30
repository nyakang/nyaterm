use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_TFTP_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::tftp::{
    TftpFormAction, TftpFormInputs, TftpFormProps, render_tftp_config_form,
};
use nyaterm_ui::NyaSelectOption;

use crate::features::NyaTermApp;
use crate::features::text_inputs::TextInputSetup;

use super::{KIND, config_input_id, validation};

impl NyaTermApp {
    pub(in crate::features) fn tftp_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let draft = self.networktools.tftp_draft();
        let status_message = self.networktools.status_message(KIND).map(str::to_string);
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
        let root_probe = self.networktools.root_dir_probe(KIND, root_value.trim());
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &block_value,
            &timeout_value,
            &concurrency_value,
            root_probe,
        );

        let bind_options = self.networktools.bind_options(KIND).to_vec();
        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_TFTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = TftpFormInputs {
            bind_select: self
                .form_select_control(
                    config_input_id("bind"),
                    bind_options
                        .iter()
                        .map(|option| {
                            NyaSelectOption::new(option.value.clone(), option.value.clone())
                                .subtitle(option.subtitle.clone())
                        })
                        .collect(),
                    Some(selected_bind),
                    false,
                    cx,
                )
                .into_any_element(),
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

        let app = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TftpFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| match action {
                    TftpFormAction::BrowseRootDir => this.prompt_tftp_root_dir(cx),
                    TftpFormAction::SetAllowUpload(value) => {
                        this.networktools.tftp_draft_mut().allow_upload = value;
                        cx.notify();
                    }
                    TftpFormAction::SetAllowOverwrite(value) => {
                        this.networktools.tftp_draft_mut().allow_overwrite = value;
                        cx.notify();
                    }
                    TftpFormAction::Reset => this.reset_tftp_config_draft(cx),
                    TftpFormAction::Cancel => this.end_networktools_config_session(KIND, true, cx),
                    TftpFormAction::Save => this.save_networktools_config(KIND, cx),
                });
            },
        );

        render_tftp_config_form(TftpFormProps {
            palette,
            status_message,
            allow_upload: draft.allow_upload,
            allow_overwrite: draft.allow_overwrite,
            running: self.networktools.is_running(KIND),
            busy: self.networktools.is_busy(KIND),
            errors,
            inputs,
            on_action,
        })
    }
}
