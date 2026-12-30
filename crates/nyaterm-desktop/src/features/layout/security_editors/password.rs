use gpui::{Context, FontWeight, IntoElement, KeyDownEvent, div, prelude::*, px, rgb};
use nyaterm_core::models::credentials::PasswordUpdate;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaInputShell, NyaMenuItem};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::SecurityPasswordEditorState;

use super::super::view_helpers::security_editor_field;

impl NyaTermApp {
    pub(in crate::features) fn security_password_editor_header_view(&self) -> impl IntoElement {
        let palette = self.theme_palette();
        let account_id = self
            .security
            .password_editor()
            .and_then(|editor| editor.id.as_deref());
        let mut header = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().child(t!(if account_id.is_some() {
                "passwordManager.editTitle"
            } else {
                "passwordManager.newTitle"
            })));
        if let Some(id) = account_id {
            let mut seen = std::collections::HashSet::new();
            let mut names = self
                .connection_state
                .connections()
                .iter()
                .filter(|connection| {
                    connection.auth.as_ref().is_some_and(|auth| {
                        auth.account_id.as_deref() == Some(id)
                            || auth.password_id.as_deref() == Some(id)
                    }) && seen.insert(connection.id.clone())
                })
                .map(|connection| connection.name.clone())
                .collect::<Vec<_>>();
            names.extend(
                self.security
                    .credentials()
                    .iter()
                    .filter(|credential| credential.references_account(id))
                    .map(|credential| {
                        format!(
                            "{} · {}",
                            t!("credentialManager.linkedCredential"),
                            credential.name
                        )
                    }),
            );
            let reference_text = div()
                .text_xs()
                .font_weight(FontWeight::NORMAL)
                .text_color(rgb(palette.text_muted))
                .child(t!("authForm.references", count = names.len()));
            header = if names.is_empty() {
                header.child(reference_text)
            } else {
                header.child(
                    div().flex_none().max_w_full().child(
                        NyaDropdownMenu::new("account-references")
                            .content(reference_text)
                            .tooltip(t!("authForm.references", count = names.len()))
                            .max_width(px(360.))
                            .max_height(px(240.))
                            .scrollable(true)
                            .items(names.into_iter().map(NyaMenuItem::label)),
                    ),
                )
            };
        }
        header
    }

    pub(in crate::features) fn security_password_editor_view(
        &mut self,
        editor: SecurityPasswordEditorState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let busy = self.security.editor_busy();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .track_focus(self.security.password_editor_focus())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_security_password_editor_key_down(event, window, cx) {
                    cx.stop_propagation();
                }
            }));
        for (id, label, value) in [
            (
                "pw-name",
                t!("authForm.accountName").to_string(),
                editor.name.clone(),
            ),
            (
                "pw-username",
                t!("credentialManager.usernameOptionalLabel").to_string(),
                editor.username.clone(),
            ),
        ] {
            body = body.child(security_editor_field(
                self,
                id,
                label,
                value,
                TextInputSetup::default(),
                cx,
            ));
            if editor.error_field == Some(id) {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.danger))
                        .child(editor.error.clone().unwrap_or_default()),
                );
            }
        }
        let value = match &editor.password_update {
            PasswordUpdate::Replace(value) => value.expose_secret(),
            PasswordUpdate::Keep | PasswordUpdate::Remove => "",
        };
        let input = self.text_input(
            "security.editor.pw-value",
            value,
            TextInputSetup::new_password(),
            cx,
        );
        let placeholder = match &editor.password_update {
            PasswordUpdate::Keep if editor.has_password => "••••••••".to_string(),
            PasswordUpdate::Remove if editor.has_password => {
                t!("authForm.passwordWillRemove").to_string()
            }
            _ => String::new(),
        };
        input.update(cx, |input, cx| {
            input.set_disabled(busy, cx);
            input.set_placeholder(placeholder, cx);
        });
        let submit_app = cx.weak_entity();
        body = body.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("authForm.passwordOptional")),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(self.effective_ui_metrics().form_control_height()))
                        .child(
                            NyaInputShell::new("account-password-input", &input)
                                .height(px(self.effective_ui_metrics().form_control_height()))
                                .metrics(self.effective_ui_metrics())
                                .on_mask_toggle(cx.listener(|this, _, window, cx| {
                                    this.toggle_account_password_visibility(window, cx);
                                }))
                                .on_plain_enter(move |window, cx| {
                                    let _ = submit_app.update(cx, |app, cx| {
                                        app.save_security_password_editor(window, cx);
                                    });
                                }),
                        ),
                ),
        );
        if editor.error_field.is_none()
            && let Some(error) = editor.error
        {
            body = body.child(div().text_xs().text_color(rgb(palette.danger)).child(error));
        }
        body.text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
    }
}
