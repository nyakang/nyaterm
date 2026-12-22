//! The SSH configuration window layout.
//!
//! Renders from draft snapshots only; the only IO is the deferred directory
//! picker (in the parent module) and the store save submitted on confirmation.

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::models::networktools::DEFAULT_SSH_BIND_ADDRESS;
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
        let root_input = self
            .text_input_box(
                config_input_id("root"),
                &draft.root_dir,
                TextInputSetup::placeholder(t!("networktools.common.field.rootDir")),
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
        // A stored password is never read back into the box: an empty box keeps
        // the digest and a typed value replaces it.
        let password_input = self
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
            .into_any_element();
        let keys_input = self
            .text_input_box(
                config_input_id("keys"),
                &draft.authorized_keys_path,
                TextInputSetup::placeholder(t!("networktools.ssh.hint.authorizedKeys")),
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
        let timeout_input = self
            .text_input_field(
                config_input_id("timeout"),
                t!("networktools.common.field.timeout"),
                &draft.io_timeout_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let idle_input = self
            .text_input_field(
                config_input_id("idle-timeout"),
                t!("networktools.ssh.field.idleTimeout"),
                &draft.idle_timeout_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let connections_input = self
            .text_input_field(
                config_input_id("connections"),
                t!("networktools.ssh.field.connections"),
                &draft.max_connections.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let keepalive_input = self
            .text_input_field(
                config_input_id("keepalive"),
                t!("networktools.ssh.field.keepalive"),
                &draft.keepalive_interval_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let attempts_input = self
            .text_input_field(
                config_input_id("auth-attempts"),
                t!("networktools.ssh.field.authAttempts"),
                &draft.max_auth_attempts.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();

        let root_picker = div()
            .flex()
            .items_end()
            .gap_2()
            .child(div().flex_1().min_w_0().child(root_input))
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "browse"),
                    t!("networktools.common.action.browse"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt_ssh_root_dir(cx);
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
                    t!("networktools.ssh.hint.firewall").to_string(),
                    ids::config_element(KIND, "info.port"),
                    palette,
                ),
                port_input,
                errors.port.clone(),
                palette,
            )));

        let mut basic_rows = vec![address_row.into_any_element()];
        if let Some(fingerprint) = host_key {
            basic_rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("networktools.ssh.field.hostKey").to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_xs()
                            .text_color(rgb(palette.text))
                            .child(fingerprint),
                    )
                    .into_any_element(),
            );
        }
        let basic_section = section(
            t!("networktools.common.section.basic").to_string(),
            palette,
            basic_rows,
        );

        let login_section = section(
            t!("networktools.ssh.section.login").to_string(),
            palette,
            vec![
                field_with_caption(
                    caption_row(
                        t!("networktools.ssh.field.username").to_string(),
                        t!("networktools.ssh.hint.username").to_string(),
                        ids::config_element(KIND, "info.username"),
                        palette,
                    ),
                    username_input,
                    None,
                    palette,
                ),
                field_with_caption(
                    caption_row(
                        t!("networktools.ssh.field.password").to_string(),
                        t!("networktools.ssh.hint.password").to_string(),
                        ids::config_element(KIND, "info.password"),
                        palette,
                    ),
                    password_input,
                    errors.login.clone(),
                    palette,
                ),
                field_with_caption(
                    plain_caption(
                        t!("networktools.ssh.field.authorizedKeys").to_string(),
                        palette,
                    ),
                    keys_input,
                    None,
                    palette,
                ),
            ],
        );

        let shell_label = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text))
                    .child(t!("networktools.ssh.field.allowShell").to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.ssh.hint.shell").to_string()),
            )
            .into_any_element();
        let shell_row = switch_row(
            shell_label,
            NyaSwitch::new(ids::config_element(KIND, "shell"))
                .checked(draft.allow_shell)
                .on_click(cx.listener(|this, value: &bool, _, cx| {
                    this.networktools.ssh_draft_mut().allow_shell = *value;
                    cx.notify();
                })),
        );
        let sftp_row = switch_row(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("networktools.ssh.field.allowSftp").to_string()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.ssh.hint.sftp").to_string()),
                )
                .into_any_element(),
            NyaSwitch::new(ids::config_element(KIND, "sftp"))
                .checked(draft.allow_sftp)
                .on_click(cx.listener(|this, value: &bool, _, cx| {
                    this.networktools.ssh_draft_mut().allow_sftp = *value;
                    cx.notify();
                })),
        );
        let root_row = field_with_caption(
            caption_row(
                t!("networktools.common.field.rootDir").to_string(),
                t!("networktools.common.hint.security").to_string(),
                ids::config_element(KIND, "info.root"),
                palette,
            ),
            root_picker.into_any_element(),
            errors.root.clone(),
            palette,
        );
        let shell_program_row = field_with_caption(
            caption_row(
                t!("networktools.ssh.field.shellProgram").to_string(),
                t!("networktools.ssh.hint.shell").to_string(),
                ids::config_element(KIND, "info.shell"),
                palette,
            ),
            shell_input,
            None,
            palette,
        );
        let capability_section = section(
            t!("networktools.ssh.section.capabilities").to_string(),
            palette,
            vec![
                shell_row,
                shell_program_row,
                sftp_row,
                root_row,
                if let Some(message) = errors.capability.clone() {
                    div()
                        .text_xs()
                        .text_color(rgb(palette.danger))
                        .child(message)
                        .into_any_element()
                } else {
                    div().into_any_element()
                },
            ],
        );

        let upload_row = switch_row(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("networktools.tftp.field.allowUpload").to_string()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("networktools.tftp.hint.upload").to_string()),
                )
                .into_any_element(),
            NyaSwitch::new(ids::config_element(KIND, "upload"))
                .disabled(!draft.allow_sftp)
                .checked(draft.allow_sftp && draft.allow_upload)
                .on_click(cx.listener(|this, value: &bool, _, cx| {
                    let draft = this.networktools.ssh_draft_mut();
                    draft.allow_upload = *value;
                    if !*value {
                        draft.allow_overwrite = false;
                    }
                    cx.notify();
                })),
        );
        let overwrite_row = switch_row(
            div()
                .text_sm()
                .text_color(rgb(palette.text))
                .child(t!("networktools.tftp.field.allowOverwrite").to_string())
                .into_any_element(),
            NyaSwitch::new(ids::config_element(KIND, "overwrite"))
                .disabled(!draft.allow_sftp || !draft.allow_upload)
                .checked(draft.allow_sftp && draft.allow_upload && draft.allow_overwrite)
                .on_click(cx.listener(|this, value: &bool, _, cx| {
                    this.networktools.ssh_draft_mut().allow_overwrite = *value;
                    cx.notify();
                })),
        );
        let permissions_section = section(
            t!("networktools.common.section.permissions").to_string(),
            palette,
            vec![upload_row, overwrite_row],
        );

        let limits_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_error(
                timeout_input,
                errors.io_timeout.clone(),
                palette,
            )))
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
        body.push(capability_section);
        body.push(permissions_section);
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
                    this.reset_ssh_config_draft(cx);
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
