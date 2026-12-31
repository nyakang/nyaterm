use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_FTP_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::ftp::{
    FtpFormAction, FtpFormInputs, FtpFormProps, render_ftp_config_form,
};

use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::text_inputs::TextInputSetup;

use super::{config_input_id, validation};

impl NetworkToolConfigPanel {
    pub(in crate::features::networktools) fn ftp_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let draft = self.ftp_draft_mut().clone();
        let status_message = self.message();
        let port_value = self
            .config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let root_value = self
            .config_input_value("root", cx)
            .unwrap_or_else(|| draft.root_dir.clone());
        let username_value = self
            .config_input_value("username", cx)
            .unwrap_or_else(|| draft.username.clone());
        let password_value =
            zeroize::Zeroizing::new(self.config_input_value("password", cx).unwrap_or_default());
        let timeout_value = self
            .config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.io_timeout_secs.to_string());
        let idle_value = self
            .config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let passive_min_value = self
            .config_input_value("passive-min", cx)
            .unwrap_or_else(|| draft.passive_port_min.to_string());
        let passive_max_value = self
            .config_input_value("passive-max", cx)
            .unwrap_or_else(|| draft.passive_port_max.to_string());
        let root_probe = self.root_dir_probe(root_value.trim());
        let password_configured =
            !draft.password_hash.trim().is_empty() || !password_value.trim().is_empty();
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &username_value,
            password_configured,
            draft.allow_anonymous,
            &timeout_value,
            &idle_value,
            &connections_value,
            &passive_min_value,
            &passive_max_value,
            root_probe,
        );

        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_FTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = FtpFormInputs {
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
            username_input: self
                .text_input_box(
                    config_input_id("username"),
                    &draft.username,
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            password_input: self
                .text_input_box(
                    config_input_id("password"),
                    "",
                    TextInputSetup {
                        placeholder: if draft.password_hash.is_empty() {
                            t!("networktools.ftp.hint.passwordUnset").to_string().into()
                        } else {
                            t!("networktools.ftp.hint.passwordStored")
                                .to_string()
                                .into()
                        },
                        ..TextInputSetup::new_password()
                    },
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
                    t!("networktools.ftp.field.idleTimeout"),
                    &draft.idle_timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            connections_input: self
                .text_input_field(
                    config_input_id("connections"),
                    t!("networktools.ftp.field.connections"),
                    &draft.max_connections.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            passive_min_input: self
                .text_input_box(
                    config_input_id("passive-min"),
                    &draft.passive_port_min.to_string(),
                    TextInputSetup::placeholder(t!("networktools.ftp.hint.passiveMin")),
                    cx,
                )
                .into_any_element(),
            passive_max_input: self
                .text_input_box(
                    config_input_id("passive-max"),
                    &draft.passive_port_max.to_string(),
                    TextInputSetup::placeholder(t!("networktools.ftp.hint.passiveMax")),
                    cx,
                )
                .into_any_element(),
        };

        let panel = cx.weak_entity();
        let on_action = Rc::new(
            move |action: FtpFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |this, cx| {
                    if this.closed || this.status.busy {
                        return;
                    }
                    match action {
                        FtpFormAction::BrowseRootDir => this.browse(cx),
                        FtpFormAction::SetAllowAnonymous(value) => {
                            this.ftp_draft_mut().allow_anonymous = value;
                            cx.notify();
                        }
                        FtpFormAction::SetAllowUpload(value) => {
                            let draft = this.ftp_draft_mut();
                            draft.allow_upload = value;
                            if !value {
                                draft.allow_overwrite = false;
                            }
                            cx.notify();
                        }
                        FtpFormAction::SetAllowOverwrite(value) => {
                            this.ftp_draft_mut().allow_overwrite = value;
                            cx.notify();
                        }
                        FtpFormAction::Reset => this.reset_ftp_config_draft(cx),
                        FtpFormAction::Cancel => this.close(cx),
                        FtpFormAction::Save => this.save_ftp_config(cx),
                    }
                });
            },
        );

        render_ftp_config_form(FtpFormProps {
            palette,
            status_message,
            allow_anonymous: draft.allow_anonymous,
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
