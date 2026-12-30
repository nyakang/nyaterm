use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement};
use nyaterm_core::models::networktools::DEFAULT_TELNET_BIND_ADDRESS;
use nyaterm_i18n::t;
use nyaterm_networktools_gpui::forms::telnet::{
    TelnetFormAction, TelnetFormInputs, TelnetFormProps, render_telnet_config_form,
};
use nyaterm_ui::NyaSelectOption;

use crate::features::NyaTermApp;
use crate::features::text_inputs::TextInputSetup;

use super::{KIND, config_input_id, validation};

impl NyaTermApp {
    pub(in crate::features) fn telnet_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let draft = self.networktools.telnet_draft();
        let status_message = self.networktools.status_message(KIND).map(str::to_string);
        let port_value = self
            .telnet_config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let directory_value = self
            .telnet_config_input_value("working-dir", cx)
            .unwrap_or_else(|| draft.working_dir.clone());
        let username_value = self
            .telnet_config_input_value("username", cx)
            .unwrap_or_else(|| draft.username.clone());
        let password_value = zeroize::Zeroizing::new(
            self.telnet_config_input_value("password", cx)
                .unwrap_or_default(),
        );
        let idle_value = self
            .telnet_config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .telnet_config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let keepalive_value = self
            .telnet_config_input_value("keepalive", cx)
            .unwrap_or_else(|| draft.keepalive_interval_secs.to_string());
        let attempts_value = self
            .telnet_config_input_value("auth-attempts", cx)
            .unwrap_or_else(|| draft.max_auth_attempts.to_string());
        let directory_probe = self
            .networktools
            .root_dir_probe(KIND, directory_value.trim());
        let password_configured =
            !draft.password_hash.trim().is_empty() || !password_value.trim().is_empty();
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &directory_value,
            &username_value,
            password_configured,
            draft.allow_anonymous,
            &idle_value,
            &connections_value,
            &keepalive_value,
            &attempts_value,
            directory_probe,
        );

        let bind_options = self.networktools.bind_options(KIND).to_vec();
        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_TELNET_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let inputs = TelnetFormInputs {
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
            directory_input: self
                .text_input_box(
                    config_input_id("working-dir"),
                    &draft.working_dir,
                    TextInputSetup::placeholder(t!("networktools.telnet.hint.workingDir")),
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
                            t!("networktools.telnet.hint.passwordUnset")
                                .to_string()
                                .into()
                        } else {
                            t!("networktools.telnet.hint.passwordStored")
                                .to_string()
                                .into()
                        },
                        ..TextInputSetup::new_password()
                    },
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
            term_input: self
                .text_input_box(
                    config_input_id("term"),
                    &draft.term,
                    TextInputSetup::placeholder(t!("networktools.telnet.hint.term")),
                    cx,
                )
                .into_any_element(),
            idle_input: self
                .text_input_field(
                    config_input_id("idle-timeout"),
                    t!("networktools.telnet.field.idleTimeout"),
                    &draft.idle_timeout_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            connections_input: self
                .text_input_field(
                    config_input_id("connections"),
                    t!("networktools.telnet.field.connections"),
                    &draft.max_connections.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            keepalive_input: self
                .text_input_field(
                    config_input_id("keepalive"),
                    t!("networktools.telnet.field.keepalive"),
                    &draft.keepalive_interval_secs.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
            attempts_input: self
                .text_input_field(
                    config_input_id("auth-attempts"),
                    t!("networktools.telnet.field.authAttempts"),
                    &draft.max_auth_attempts.to_string(),
                    TextInputSetup::default(),
                    cx,
                )
                .into_any_element(),
        };

        let app = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TelnetFormAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| match action {
                    TelnetFormAction::BrowseWorkingDir => this.prompt_telnet_working_dir(cx),
                    TelnetFormAction::SetAllowAnonymous(value) => {
                        this.networktools.telnet_draft_mut().allow_anonymous = value;
                        cx.notify();
                    }
                    TelnetFormAction::Reset => this.reset_telnet_config_draft(cx),
                    TelnetFormAction::Cancel => {
                        this.end_networktools_config_session(KIND, true, cx)
                    }
                    TelnetFormAction::Save => this.save_networktools_config(KIND, cx),
                });
            },
        );

        render_telnet_config_form(TelnetFormProps {
            palette,
            status_message,
            allow_anonymous: draft.allow_anonymous,
            running: self.networktools.is_running(KIND),
            busy: self.networktools.is_busy(KIND),
            errors,
            inputs,
            on_action,
        })
    }
}
