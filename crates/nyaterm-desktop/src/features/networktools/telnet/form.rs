//! The Telnet configuration window layout.
//!
//! Renders from draft snapshots only; the only IO is the deferred directory
//! picker (in [`super::telnet`]) and the store save submitted on confirmation.

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::models::networktools::DEFAULT_TELNET_BIND_ADDRESS;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaSelectOption, NyaSwitch};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::form::{
    caption_row, field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::features::networktools::common::ids;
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
        let bind_select = self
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
            .into_any_element();
        let port_input = self
            .text_input_box(
                config_input_id("port"),
                &draft.port.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let directory_input = self
            .text_input_box(
                config_input_id("working-dir"),
                &draft.working_dir,
                TextInputSetup::placeholder(t!("networktools.telnet.hint.workingDir")),
                cx,
            )
            .into_any_element();
        let username_input = self
            .text_input_box(
                config_input_id("username"),
                &draft.username,
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        // A stored password is never read back: an empty box keeps the digest
        // and a typed value replaces it.
        let password_input = self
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
            .into_any_element();
        let shell_input = self
            .text_input_box(
                config_input_id("shell-program"),
                &draft.shell_program,
                TextInputSetup::placeholder(t!("networktools.common.hint.security")),
                cx,
            )
            .into_any_element();
        let term_input = self
            .text_input_box(
                config_input_id("term"),
                &draft.term,
                TextInputSetup::placeholder(t!("networktools.telnet.hint.term")),
                cx,
            )
            .into_any_element();
        let idle_input = self
            .text_input_field(
                config_input_id("idle-timeout"),
                t!("networktools.telnet.field.idleTimeout"),
                &draft.idle_timeout_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let connections_input = self
            .text_input_field(
                config_input_id("connections"),
                t!("networktools.telnet.field.connections"),
                &draft.max_connections.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let keepalive_input = self
            .text_input_field(
                config_input_id("keepalive"),
                t!("networktools.telnet.field.keepalive"),
                &draft.keepalive_interval_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let attempts_input = self
            .text_input_field(
                config_input_id("auth-attempts"),
                t!("networktools.telnet.field.authAttempts"),
                &draft.max_auth_attempts.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();

        let directory_picker = div()
            .flex()
            .items_end()
            .gap_2()
            .child(div().flex_1().min_w_0().child(directory_input))
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "browse"),
                    t!("networktools.common.action.browse"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt_telnet_working_dir(cx);
                })),
            );

        let address_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_caption(
                plain_caption(
                    t!("networktools.common.field.bindAddress").to_string(),
                    palette,
                ),
                bind_select,
                errors.bind.clone(),
                palette,
            )))
            .child(div().w(px(120.)).flex_none().child(field_with_caption(
                caption_row(
                    t!("networktools.common.field.port").to_string(),
                    t!("networktools.telnet.hint.port").to_string(),
                    ids::config_element(KIND, "info.port"),
                    palette,
                ),
                port_input,
                errors.port.clone(),
                palette,
            )));
        let basic_section = section(
            t!("networktools.common.section.basic").to_string(),
            palette,
            vec![address_row.into_any_element()],
        );

        let plaintext_note = div()
            .text_xs()
            .text_color(rgb(palette.text_muted))
            .child(t!("networktools.telnet.hint.plaintext").to_string())
            .into_any_element();
        let login_section = section(
            t!("networktools.telnet.section.login").to_string(),
            palette,
            vec![
                plaintext_note,
                field_with_caption(
                    caption_row(
                        t!("networktools.telnet.field.username").to_string(),
                        t!("networktools.telnet.hint.username").to_string(),
                        ids::config_element(KIND, "info.username"),
                        palette,
                    ),
                    username_input,
                    None,
                    palette,
                ),
                field_with_caption(
                    caption_row(
                        t!("networktools.telnet.field.password").to_string(),
                        t!("networktools.telnet.hint.password").to_string(),
                        ids::config_element(KIND, "info.password"),
                        palette,
                    ),
                    password_input,
                    errors.login.clone(),
                    palette,
                ),
                switch_row(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(palette.text))
                                .child(t!("networktools.telnet.field.allowAnonymous").to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("networktools.telnet.hint.allowAnonymous").to_string()),
                        )
                        .into_any_element(),
                    NyaSwitch::new(ids::config_element(KIND, "anonymous"))
                        .checked(draft.allow_anonymous)
                        .on_click(cx.listener(|this, value: &bool, _, cx| {
                            this.networktools.telnet_draft_mut().allow_anonymous = *value;
                            cx.notify();
                        })),
                ),
            ],
        );

        let shell_section = section(
            t!("networktools.telnet.section.shell").to_string(),
            palette,
            vec![
                field_with_caption(
                    caption_row(
                        t!("networktools.common.field.rootDir").to_string(),
                        t!("networktools.telnet.hint.workingDir").to_string(),
                        ids::config_element(KIND, "info.root"),
                        palette,
                    ),
                    directory_picker.into_any_element(),
                    errors.working_dir.clone(),
                    palette,
                ),
                field_with_caption(
                    caption_row(
                        t!("networktools.telnet.field.shellProgram").to_string(),
                        t!("networktools.telnet.hint.shell").to_string(),
                        ids::config_element(KIND, "info.shell"),
                        palette,
                    ),
                    shell_input,
                    None,
                    palette,
                ),
                field_with_caption(
                    caption_row(
                        t!("networktools.telnet.field.term").to_string(),
                        t!("networktools.telnet.hint.term").to_string(),
                        ids::config_element(KIND, "info.term"),
                        palette,
                    ),
                    term_input,
                    None,
                    palette,
                ),
            ],
        );

        let limits_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_error(
                idle_input,
                errors.idle_timeout.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_error(
                connections_input,
                errors.connections.clone(),
                palette,
            )))
            .into_any_element();
        let auth_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_error(
                keepalive_input,
                errors.keepalive.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_error(
                attempts_input,
                errors.auth_attempts.clone(),
                palette,
            )))
            .into_any_element();
        let limits_section = section(
            t!("networktools.common.section.limits").to_string(),
            palette,
            vec![limits_row, auth_row],
        );

        // The running state lives in the panel only; this window shows edits and
        // any validation or start error for this service.
        let mut body = Vec::new();
        if let Some(message) = status_message {
            body.push(
                div()
                    .text_xs()
                    .text_color(rgb(palette.danger))
                    .child(message)
                    .into_any_element(),
            );
        }
        body.push(basic_section);
        body.push(login_section);
        body.push(shell_section);
        body.push(limits_section);

        let footer = div()
            .flex_none()
            .border_t_1()
            .border_color(rgb(palette.border))
            .p_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.common.status.saveHint").to_string()),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "reset"),
                    t!("networktools.common.action.reset"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_telnet_config_draft(cx);
                })),
            )
            .child(
                NyaButton::new(ids::config_element(KIND, "cancel"), t!("common.cancel"))
                    .form_control()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.end_networktools_config_session(KIND, true, cx);
                    })),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "save"),
                    if self.networktools.is_running(KIND) {
                        t!("networktools.common.status.saveAndRestart")
                    } else {
                        t!("common.save")
                    },
                )
                .form_control()
                .variant(NyaButtonVariant::Primary)
                .disabled(errors.any() || self.networktools.is_busy(KIND))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_networktools_config(KIND, cx);
                })),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .id(ids::config_element(KIND, "scroll"))
                        .size_full()
                        .overflow_y_scrollbar()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .children(body),
                ),
            )
            .child(footer)
            .into_any_element()
    }
}
