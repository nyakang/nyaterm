mod group;

use rust_i18n::t;

use gpui::{Context, FontWeight, div, prelude::*, px, rgb};
use nyaterm_core::truncate_preview;

use crate::features::NyaTermApp;
use crate::theme::ThemePalette;
use crate::widgets::empty_panel;

use super::drag::{security_drag_handle, security_sortable_row};
use super::security_auth_body_base;
use crate::models::SecurityAuthTab;

impl NyaTermApp {
    pub(super) fn security_credentials_body(
        &mut self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let compact = self.security_list_compact();
        let mut body = security_auth_body_base("security-credentials-body");
        let entries =
            self.filtered_security_entries(self.security.credentials(), cx, |entry, matches| {
                matches(&entry.name)
                    || entry
                        .prompt_candidates(self.security.passwords())
                        .iter()
                        .any(|candidate| {
                            matches(&candidate.username)
                                || candidate.account_name.as_deref().is_some_and(matches)
                        })
            });
        if entries.is_empty() {
            return body.child(empty_panel(
                if self.security.credentials().is_empty() {
                    t!("credentialManager.noCredentials")
                } else {
                    t!("securityAuth.noMatches")
                },
                palette,
            ));
        }
        {
            let entry_count = entries.len();
            let mut rows = div()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .overflow_hidden();
            for (index, entry) in entries.into_iter().enumerate() {
                if entry.auth_source
                    == nyaterm_core::models::credentials::CredentialAuthSource::AccountGroup
                {
                    let row = self.security_credential_group_row(&entry, palette, cx);
                    rows = rows.child(security_sortable_row(
                        row,
                        SecurityAuthTab::Credentials,
                        entry.id.clone(),
                        palette,
                        self,
                        cx,
                    ));
                    continue;
                }
                let metadata = entry.prompt_metadata(self.security.passwords());
                let key = metadata.candidate_key();
                let id = entry.id.clone();
                let edit_id = entry.id.clone();
                let delete_id = entry.id.clone();
                let reveal_id = key.clone();
                let is_revealed = self.security.revealed_credential(&key).is_some();
                let secret = self
                    .security
                    .revealed_credential(&key)
                    .map(str::to_string)
                    .unwrap_or_default();
                let username_copy_id = key.clone();
                let password_copy_id = key.clone();
                rows = rows.child(security_sortable_row(
                    div()
                        .min_h(px(48.))
                        .when(index + 1 < entry_count, |this| {
                            this.border_b_1().border_color(rgb(palette.border))
                        })
                        .px_3()
                        .py_2()
                        .flex()
                        .when(compact, |this| this.flex_col().items_stretch())
                        .when(!compact, |this| this.items_center())
                        .gap_2()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    security_drag_handle(SecurityAuthTab::Credentials, entry.id.clone(), entry.name.clone(), palette),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .text_xs()
                                                        .font_weight(FontWeight(600.))
                                                        .text_color(rgb(palette.text))
                                                        .overflow_hidden()
                                                        .child(truncate_preview(&entry.name, 24)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                        .text_color(if entry.enabled {
                                                            rgb(palette.success)
                                                        } else {
                                                            rgb(palette.text_muted)
                                                        })
                                                        .child(t!(if entry.enabled {
                                                            "credentialManager.enabled"
                                                        } else {
                                                            "credentialManager.disabled"
                                                        })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                        .text_color(rgb(palette.text_dimmed))
                                                        .overflow_hidden()
                                                        .child(truncate_preview(&metadata.username, 28)),
                                                )
                                                .when(!metadata.username.is_empty(), |this| {
                                                    this.child(
                                                        nyaterm_ui::NyaIconButton::new(
                                                            format!(
                                                                "security-cred-user-copy-{id}"
                                                            ),
                                                            "icons/copy.svg",
                                                        )
                                                        .icon_size(px(11.))
                                                        .tooltip(
                                                            t!("common.copyToClipboard"),
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.copy_security_credential_username(
                                                                    username_copy_id.clone(),
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                    )
                                                }),
                                        )
                                        .when(entry.auth_source == nyaterm_core::models::credentials::CredentialAuthSource::Account, |this| {
                                            let account = self.security.passwords().iter().find(|account| Some(&account.id) == entry.account_id.as_ref());
                                            let label = match account {
                                                Some(account) => format!("{}: {}{}", t!("credentialManager.linkedAccount"), account.name,
                                                    if account.has_password { String::new() } else { format!(" · {}", t!("credentialManager.accountNoPassword")) }),
                                                None => t!("credentialManager.accountMissing").to_string(),
                                            };
                                            this.child(div().text_xs().text_color(rgb(palette.text_muted)).child(label))
                                        })
                                        .when(is_revealed, |this| {
                                            this.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .font_family(
                                                                crate::features::shell::gpui_code_font_family(),
                                                            )
                                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                            .text_color(rgb(palette.text_muted))
                                                            .child(truncate_preview(&secret, 28)),
                                                    )
                                                    .when(!secret.is_empty(), |this| {
                                                        this.child(
                                                            nyaterm_ui::NyaIconButton::new(
                                                                format!(
                                                                    "security-cred-pass-copy-{id}"
                                                                ),
                                                                "icons/copy.svg",
                                                            )
                                                            .icon_size(px(11.))
                                                            .tooltip(
                                                                t!("common.copyToClipboard"),
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.copy_security_credential_password(
                                                                        password_copy_id.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                        )
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .when(compact, |this| this.w_full().justify_end().pt_1())
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    nyaterm_ui::NyaIconButton::new(
                                        format!("security-cred-show-{id}"),
                                        if is_revealed {
                                            "icons/eye-off.svg"
                                        } else {
                                            "icons/eye.svg"
                                        },
                                    )
                                    .tooltip(t!(if is_revealed {
                                        "credentialManager.hidePassword"
                                    } else {
                                        "credentialManager.showPassword"
                                    }))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.reveal_security_credential_password(
                                                reveal_id.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    nyaterm_ui::NyaIconButton::new(
                                        format!("security-cred-edit-{id}"),
                                        "icons/edit.svg",
                                    )
                                    .tooltip(t!("common.edit"))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.open_security_credential_editor(
                                                Some(edit_id.clone()),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    nyaterm_ui::NyaIconButton::new(
                                        format!("security-cred-del-{id}"),
                                        "icons/delete.svg",
                                    )
                                    .tooltip(t!("common.delete"))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.request_delete_security_credential(
                                                delete_id.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                        ,
                    SecurityAuthTab::Credentials, entry.id.clone(), palette, self, cx,
                ));
            }
            body = body.child(rows);
        }
        body
    }
}
