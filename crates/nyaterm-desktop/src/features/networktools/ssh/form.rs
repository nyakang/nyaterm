use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_SSH_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::ssh::{
    SshFormAction, SshFormInputs, SshFormProps, render_ssh_config_form,
};

use crate::features::networktools::config::NetworkToolConfigPanel;
use crate::features::text_inputs::TextInputSetup;

use super::{config_input_id, validation};

impl NetworkToolConfigPanel {
    pub(in crate::features::networktools) fn ssh_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let draft = self.ssh_draft_mut().clone();
        let status_message = self.message();
        let host_key = self.status.fingerprint.clone();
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
        let keys_value = self
            .config_input_value("keys", cx)
            .unwrap_or_else(|| draft.authorized_keys_path.clone());
        let timeout_value = self
            .config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.io_timeout_secs.to_string());
        let idle_value = self
            .config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let keepalive_value = self
            .config_input_value("keepalive", cx)
            .unwrap_or_else(|| draft.keepalive_interval_secs.to_string());
        let attempts_value = self
            .config_input_value("auth-attempts", cx)
            .unwrap_or_else(|| draft.max_auth_attempts.to_string());
        let root_probe = self.root_dir_probe(root_value.trim());
        let password_configured =
            !draft.password_hash.trim().is_empty() || !password_value.trim().is_empty();
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &username_value,
            password_configured,
            &keys_value,
            draft.allow_shell,
            draft.allow_sftp,
            &timeout_value,
            &idle_value,
            &connections_value,
            &keepalive_value,
            &attempts_value,
            root_probe,
        );

        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_SSH_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = SshFormInputs {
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
                    TextInputSetup::placeholder(t!("networktools.common.field.rootDir")),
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
                            t!("networktools.ssh.hint.passwordUnset").to_string().into()
                        } else {
                            t!("networktools.ssh.hint.passwordStored")
                                .to_string()
                                .into()
                        },
                        ..TextInputSetup::new_password()
                    },
                    cx,
                )
                .into_any_element(),
            keys_input: self
                .text_input_box(
                    config_input_id("keys"),
                    &draft.authorized_keys_path,
                    TextInputSetup::placeholder(t!("networktools.ssh.hint.authorizedKeys")),
                    cx,
                )
                .into_any_element(),
            shell_input: self
                .text_input_box(
                    config_input_id("shell-program"),
                    &draft.shell_program,
                    TextInputSetup::placeholder(t!("networktools.common.hint.security")),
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
                    t!("networktools.ssh.field.idleTimeout"),
                    &draft.idle_timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            connections_input: self
                .text_input_field(
                    config_input_id("connections"),
                    t!("networktools.ssh.field.connections"),
                    &draft.max_connections.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            keepalive_input: self
                .text_input_field(
                    config_input_id("keepalive"),
                    t!("networktools.ssh.field.keepalive"),
                    &draft.keepalive_interval_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            attempts_input: self
                .text_input_field(
                    config_input_id("auth-attempts"),
                    t!("networktools.ssh.field.authAttempts"),
                    &draft.max_auth_attempts.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
        };

        let panel = cx.weak_entity();
        let on_action = Rc::new(
            move |action: SshFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |this, cx| {
                    if this.closed || this.status.busy {
                        return;
                    }
                    match action {
                        SshFormAction::BrowseRootDir => this.browse(cx),
                        SshFormAction::SetAllowShell(value) => {
                            this.ssh_draft_mut().allow_shell = value;
                            cx.notify();
                        }
                        SshFormAction::SetAllowSftp(value) => {
                            this.ssh_draft_mut().allow_sftp = value;
                            cx.notify();
                        }
                        SshFormAction::SetAllowUpload(value) => {
                            let draft = this.ssh_draft_mut();
                            draft.allow_upload = value;
                            if !value {
                                draft.allow_overwrite = false;
                            }
                            cx.notify();
                        }
                        SshFormAction::SetAllowOverwrite(value) => {
                            this.ssh_draft_mut().allow_overwrite = value;
                            cx.notify();
                        }
                        SshFormAction::Reset => this.reset_ssh_config_draft(cx),
                        SshFormAction::Cancel => this.close(cx),
                        SshFormAction::Save => this.save_ssh_config(cx),
                    }
                });
            },
        );

        render_ssh_config_form(SshFormProps {
            palette,
            status_message,
            host_key,
            allow_shell: draft.allow_shell,
            allow_sftp: draft.allow_sftp,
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
