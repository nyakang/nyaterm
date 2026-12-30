use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_SSH_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::ssh::{
    SshFormAction, SshFormInputs, SshFormProps, render_ssh_config_form,
};
use nyaterm_ui::NyaSelectOption;

use crate::features::NyaTermApp;
use crate::features::text_inputs::TextInputSetup;

use super::{KIND, config_input_id, validation};

impl NyaTermApp {
    pub(in crate::features) fn ssh_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let draft = self.networktools.ssh_draft();
        let status_message = self.networktools.status_message(KIND).map(str::to_string);
        let host_key = self
            .networktools
            .host_key_fingerprint(KIND)
            .map(str::to_string);
        let port_value = self
            .ssh_config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let root_value = self
            .ssh_config_input_value("root", cx)
            .unwrap_or_else(|| draft.root_dir.clone());
        let username_value = self
            .ssh_config_input_value("username", cx)
            .unwrap_or_else(|| draft.username.clone());
        let password_value = zeroize::Zeroizing::new(
            self.ssh_config_input_value("password", cx)
                .unwrap_or_default(),
        );
        let keys_value = self
            .ssh_config_input_value("keys", cx)
            .unwrap_or_else(|| draft.authorized_keys_path.clone());
        let timeout_value = self
            .ssh_config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.io_timeout_secs.to_string());
        let idle_value = self
            .ssh_config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .ssh_config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let keepalive_value = self
            .ssh_config_input_value("keepalive", cx)
            .unwrap_or_else(|| draft.keepalive_interval_secs.to_string());
        let attempts_value = self
            .ssh_config_input_value("auth-attempts", cx)
            .unwrap_or_else(|| draft.max_auth_attempts.to_string());
        let root_probe = self.networktools.root_dir_probe(KIND, root_value.trim());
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

        let bind_options = self.networktools.bind_options(KIND).to_vec();
        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_SSH_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = SshFormInputs {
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

        let app = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: SshFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| match action {
                    SshFormAction::BrowseRootDir => this.prompt_ssh_root_dir(cx),
                    SshFormAction::SetAllowShell(value) => {
                        this.networktools.ssh_draft_mut().allow_shell = value;
                        cx.notify();
                    }
                    SshFormAction::SetAllowSftp(value) => {
                        this.networktools.ssh_draft_mut().allow_sftp = value;
                        cx.notify();
                    }
                    SshFormAction::SetAllowUpload(value) => {
                        let draft = this.networktools.ssh_draft_mut();
                        draft.allow_upload = value;
                        if !value {
                            draft.allow_overwrite = false;
                        }
                        cx.notify();
                    }
                    SshFormAction::SetAllowOverwrite(value) => {
                        this.networktools.ssh_draft_mut().allow_overwrite = value;
                        cx.notify();
                    }
                    SshFormAction::Reset => this.reset_ssh_config_draft(cx),
                    SshFormAction::Cancel => this.end_networktools_config_session(KIND, true, cx),
                    SshFormAction::Save => this.save_networktools_config(KIND, cx),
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
            running: self.networktools.is_running(KIND),
            busy: self.networktools.is_busy(KIND),
            errors,
            inputs,
            on_action,
        })
    }
}
