use rust_i18n::t;

use std::borrow::Cow;

use gpui::{Context, IntoElement, KeyDownEvent, div, prelude::*, px, rgb};
use nyaterm_core::models::credentials::CredentialAuthSource;
use nyaterm_core::validate_prompt_regex;
use nyaterm_ui::NyaSelectOption;

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::SecurityCredentialEditorState;

use super::super::view_helpers::security_editor_field;

impl NyaTermApp {
    pub(in crate::features) fn security_credential_editor_view(
        &mut self,
        editor: SecurityCredentialEditorState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        // A stored secret is never shown, so the box says so in its
        // placeholder rather than standing a row of bullets in for it.
        let password_placeholder = if editor.has_password {
            t!("credentialManager.passwordUnchanged")
        } else {
            Cow::Borrowed("")
        };
        let username_regex_valid = editor.username_prompt_regex.trim().is_empty()
            || validate_prompt_regex(&editor.username_prompt_regex);
        let password_regex_valid = editor.password_prompt_regex.trim().is_empty()
            || validate_prompt_regex(&editor.password_prompt_regex);
        let source_options = vec![
            NyaSelectOption::new("direct", t!("credentialManager.sourceDirect").to_string()),
            NyaSelectOption::new("account", t!("credentialManager.sourceAccount").to_string()),
        ];
        let source_value = match &editor.auth_source {
            CredentialAuthSource::Direct => "direct",
            CredentialAuthSource::Account => "account",
            CredentialAuthSource::Unsupported(_) => "unsupported",
        };
        let auth_fields = if editor.auth_source.is_direct() {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(security_editor_field(
                    self,
                    "cred-user",
                    t!("credentialManager.usernameLabel"),
                    editor.username.clone(),
                    TextInputSetup::default(),
                    cx,
                ))
                .child(security_editor_field(
                    self,
                    "cred-pass",
                    t!("credentialManager.passwordLabel"),
                    editor.password.expose_secret().to_owned(),
                    TextInputSetup {
                        placeholder: password_placeholder.into(),
                        masked: true,
                        kind: nyaterm_ui::NyaInputKind::NewPassword,
                        multi_line: false,
                        submit_on_enter: false,
                        code: false,
                    },
                    cx,
                ))
        } else {
            let account = self
                .security
                .passwords()
                .iter()
                .find(|entry| Some(&entry.id) == editor.account_id.as_ref());
            let username = account
                .map(|entry| entry.username.clone())
                .unwrap_or_default();
            let status = if matches!(editor.auth_source, CredentialAuthSource::Unsupported(_)) {
                t!("credentialManager.sourceUnsupported")
            } else if account.is_none() {
                t!("credentialManager.accountMissing")
            } else if account.is_some_and(|entry| !entry.has_password) {
                t!("credentialManager.accountNoPassword")
            } else {
                t!("credentialManager.accountFollows")
            }
            .to_string();
            let mut accounts = self
                .security
                .passwords()
                .iter()
                .map(|entry| {
                    NyaSelectOption::new(
                        entry.id.clone(),
                        format!("{} · {}", entry.name, entry.username),
                    )
                })
                .collect::<Vec<_>>();
            if account.is_none()
                && let Some(id) = &editor.account_id
            {
                accounts.push(NyaSelectOption::new(
                    id.clone(),
                    t!("credentialManager.accountMissing").to_string(),
                ));
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_xs().child(t!("credentialManager.linkedAccount")))
                .child(div().w_full().child(self.form_select_control(
                    "security-credential-account",
                    accounts,
                    editor.account_id.clone(),
                    self.security.editor_busy(),
                    cx,
                )))
                .child(div().text_xs().child(format!(
                    "{}: {}",
                    t!("credentialManager.usernameLabel"),
                    username
                )))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(status),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .track_focus(self.security.credential_editor_focus())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_security_credential_editor_key_down(event, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().flex_1().child(t!("credentialManager.enabled")))
                    .child(
                        nyaterm_ui::NyaSwitch::new("security-cred-enabled")
                            .checked(editor.enabled)
                            .disabled(self.security.editor_busy())
                            .tooltip(t!("credentialManager.enabled"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_security_credential_enabled(cx);
                            })),
                    ),
            )
            .child(security_editor_field(
                self,
                "cred-name",
                t!("credentialManager.nameLabel"),
                editor.name.clone(),
                TextInputSetup::default(),
                cx,
            ))
            .child(div().text_xs().child(t!("credentialManager.authSource")))
            .child(div().w_full().child(self.form_select_control(
                "security-credential-source",
                source_options,
                Some(source_value.to_string()),
                self.security.editor_busy(),
                cx,
            )))
            .child(auth_fields)
            .child(security_editor_field(
                self,
                "cred-user-re",
                t!("credentialManager.promptRegexLabel"),
                editor.username_prompt_regex.clone(),
                TextInputSetup::default(),
                cx,
            ))
            .when(!username_regex_valid, |this| {
                this.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.danger))
                        .child(t!("credentialManager.invalidRegex")),
                )
            })
            .child(security_editor_field(
                self,
                "cred-pass-re",
                t!("credentialManager.passwordRegexLabel"),
                editor.password_prompt_regex.clone(),
                TextInputSetup::default(),
                cx,
            ))
            .when(!password_regex_valid, |this| {
                this.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.danger))
                        .child(t!("credentialManager.invalidRegex")),
                )
            })
            .when_some(editor.error.clone(), |this, error| {
                this.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.danger))
                        .child(error),
                )
            })
    }
}
