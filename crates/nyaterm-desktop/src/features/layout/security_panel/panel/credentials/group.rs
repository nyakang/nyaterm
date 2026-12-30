use gpui::{Context, div, prelude::*, rgb};
use nyaterm_core::{SavedCredential, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaIconButton, NyaSwitch};

use super::super::drag::security_drag_handle;
use crate::features::NyaTermApp;
use crate::models::SecurityAuthTab;
use crate::theme::ThemePalette;

impl NyaTermApp {
    pub(super) fn security_credential_group_row(
        &mut self,
        entry: &SavedCredential,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let id = entry.id.clone();
        let edit_id = id.clone();
        let delete_id = id.clone();
        let toggle_id = id.clone();
        let expanded = self.security.credential_group_expanded(&id);
        let members = entry.prompt_candidates(self.security.passwords());
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(security_drag_handle(
                SecurityAuthTab::Credentials,
                id.clone(),
                entry.name.clone(),
                palette,
            ))
            .child(
                div().flex_1().min_w_0().child(
                    NyaButton::new(
                        format!("credential-group-{id}"),
                        format!(
                            "{} · {}",
                            entry.name,
                            t!("credentialManager.selectedAccounts", count = members.len())
                        ),
                    )
                    .icon(if expanded {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/menu/chevron-right.svg"
                    })
                    .full_width()
                    .label_left()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.security.toggle_credential_group_expanded(&id);
                        cx.notify();
                    })),
                ),
            )
            .child(
                NyaSwitch::new(format!("credential-group-enabled-{}", entry.id))
                    .checked(entry.enabled)
                    .tooltip(t!("credentialManager.enabled"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_security_credential_list_enabled(toggle_id.clone(), window, cx);
                    })),
            )
            .child(
                NyaIconButton::new(
                    format!("credential-group-edit-{}", entry.id),
                    "icons/edit.svg",
                )
                .tooltip(t!("common.edit"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_security_credential_editor(Some(edit_id.clone()), window, cx);
                })),
            )
            .child(
                NyaIconButton::new(
                    format!("credential-group-delete-{}", entry.id),
                    "icons/delete.svg",
                )
                .tooltip(t!("common.delete"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.request_delete_security_credential(delete_id.clone(), window, cx);
                })),
            );
        let mut row = div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .flex()
            .flex_col()
            .gap_2()
            .child(header);
        if expanded {
            for member in &members {
                let key = member.candidate_key();
                let reveal_key = key.clone();
                let copy_key = key.clone();
                let username_key = key.clone();
                let ui_key = key.ui_key();
                let revealed = self.security.revealed_credential(&key).map(str::to_owned);
                let mut name = member
                    .account_name
                    .clone()
                    .unwrap_or_else(|| t!("credentialManager.accountMissing").to_string());
                if members
                    .iter()
                    .filter(|other| {
                        other.account_name == member.account_name
                            && other.username == member.username
                    })
                    .count()
                    > 1
                {
                    name.push_str(&format!(
                        " · {}",
                        member.account_id.as_deref().unwrap_or_default()
                    ));
                }
                let mut details = div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().child(truncate_preview(&name, 48)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(truncate_preview(&member.username, 32)),
                    );
                if !member.has_password {
                    details =
                        details.child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                            t!(if member.account_name.is_none() {
                                "credentialManager.accountMissing"
                            } else {
                                "credentialManager.accountNoPassword"
                            }),
                        ));
                }
                if let Some(value) = &revealed {
                    details =
                        details.child(div().text_xs().whitespace_normal().child(value.clone()));
                }
                row = row.child(
                    div()
                        .id(format!("credential-member-{ui_key}"))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(details)
                        .child(
                            NyaIconButton::new(
                                format!("credential-member-user-{ui_key}"),
                                "icons/copy.svg",
                            )
                            .tooltip(t!("credentialManager.usernameLabel"))
                            .disabled(member.username.is_empty())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.copy_security_credential_username(username_key.clone(), cx)
                                },
                            )),
                        )
                        .child(
                            NyaIconButton::new(
                                format!("credential-member-show-{ui_key}"),
                                if revealed.is_some() {
                                    "icons/eye-off.svg"
                                } else {
                                    "icons/eye.svg"
                                },
                            )
                            .tooltip(t!(if revealed.is_some() {
                                "credentialManager.hidePassword"
                            } else {
                                "credentialManager.showPassword"
                            }))
                            .disabled(!member.has_password)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.reveal_security_credential_password(
                                        reveal_key.clone(),
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            NyaIconButton::new(
                                format!("credential-member-copy-{ui_key}"),
                                "icons/copy.svg",
                            )
                            .tooltip(t!("credentialManager.passwordLabel"))
                            .disabled(!member.has_password)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.copy_security_credential_password(
                                        copy_key.clone(),
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        ),
                );
            }
        }
        row
    }
}
