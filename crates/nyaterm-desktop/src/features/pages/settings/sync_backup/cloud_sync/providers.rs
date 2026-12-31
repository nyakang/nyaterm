use crate::features::pages::settings::global_search::item as settings_search_item;
use nyaterm_i18n::t;

use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, rgb};
use nyaterm_core::truncate_preview;

use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::CloudSyncInputField;

use super::super::super::{settings_form_row, settings_switch_with_enabled};
use super::cloud_sync_action_button;

impl SettingsPanel {
    pub(super) fn cloud_sync_provider_fields(
        &mut self,
        provider: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if provider == "github_gist" {
            return self.cloud_sync_github_provider_fields(cx);
        }
        let grid = nyaterm_settings_gpui::cloud_sync::provider_fields(
            provider,
            self.content_width,
            |field, label| self.cloud_sync_input(label, field),
        );
        if provider != "s3" {
            return grid;
        }
        let palette = self.theme_palette();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(grid)
            .child(settings_search_item(
                "settings.s3VirtualHostStyle",
                settings_form_row(
                    palette,
                    t!("settings.s3VirtualHostStyle"),
                    None,
                    settings_switch_with_enabled(
                        palette,
                        "cloud-s3-url-style",
                        self.cloud_sync.settings().s3.virtual_host_style,
                        self.cloud_sync_form_enabled(),
                        cx.listener(|this, _, _, cx| {
                            this.toggle_s3_virtual_host_style(cx);
                        }),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .into_any_element()
    }

    fn cloud_sync_github_provider_fields(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let pending = self.cloud_sync.github_auth().pending;
        let form_enabled = self.cloud_sync_form_enabled();
        let connected = !self.cloud_sync.secret_draft().github_token.is_empty()
            || self
                .cloud_sync
                .settings()
                .github_gist
                .access_token
                .as_deref()
                .is_some_and(|token| !token.trim().is_empty());
        let auth_label = if connected {
            t!("settings.githubGistReconnect")
        } else {
            t!("settings.githubGistConnect")
        };
        let gist_id = self.cloud_sync.settings().github_gist.gist_id.clone();
        let user_code = self.cloud_sync.github_auth().user_code.clone();
        let verification_uri = self.cloud_sync.github_auth().verification_uri.clone();
        let login = self.cloud_sync.github_auth().login.clone();
        let message = self.cloud_sync.github_auth().message.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .opacity(if pending { 0.55 } else { 1.0 })
                    .child(self.cloud_sync_input(t!("settings.githubGistId"),CloudSyncInputField::GithubGistId)),
            )
            .child(settings_search_item("settings.githubGistAuth", settings_form_row(
                palette,
                t!("settings.githubGistAuth"),
                Some(SharedString::from(t!("settings.githubGistAuthDesc"))),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(cloud_sync_action_button(
                        palette,
                        "cloud-github-connect",
                        auth_label,
                        form_enabled && !pending,
                        cx.listener(|this, _, _, cx| {
                            this.start_github_gist_auth(cx);
                        }),
                    ))
                    .when(pending, |this| {
                        this.child(cloud_sync_action_button(
                            palette,
                            "cloud-github-cancel",
                            t!("common.cancel"),
                            true,
                            cx.listener(|this, _, _, cx| {
                                this.cancel_github_gist_auth(cx);
                            }),
                        ))
                    }),
            ).into_any_element(), cx))
            .when_some(user_code, |this, code| {
                this.child(
                    div()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.input))
                        .px_4()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("settings.githubGistUserCode")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .font_family(crate::features::shell::gpui_code_font_family())
                                        .text_size(nyaterm_ui::typography::UI_TITLE_REMS)
                                        .font_weight(FontWeight(600.))
                                        .text_color(rgb(palette.text))
                                        .child(code),
                                )
                                .child(cloud_sync_action_button(
                                    palette,
                                    "cloud-github-copy-code",
                                    t!("settings.copyGithubGistUserCode"),
                                    true,
                                    cx.listener(|this, _, _, cx| {
                                        this.copy_github_gist_user_code(cx);
                                    }),
                                )),
                        )
                        .when_some(verification_uri.clone(), |this, uri| {
                            this.child(
                                div()
                                    .id("cloud-github-verification-url")
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(rgb(palette.link))
                                    .cursor_pointer()
                                    .hover(|this| this.text_color(rgb(palette.primary_hover)))
                                    .child(uri)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_github_gist_verification_url(cx);
                                    })),
                            )
                        }),
                )
            })
            .when(
                login.is_some() || !gist_id.is_empty() || message.is_some(),
                |this| {
                    this.child(
                        div()
                            .min_w_0()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .px_4()
                            .py_3()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .when_some(login, |this, login| {
                                this.child(
                                    t!("settings.githubGistConnectedAs", login = login),
                                )
                            })
                            .when(!gist_id.is_empty(), |this| {
                                this.child(
                                    t!("settings.githubGistCurrentId", gistId = truncate_preview(&gist_id, 10)),
                                )
                            })
                            .when_some(message, |this, message| this.child(message)),
                    )
                },
            )
            .into_any_element()
    }
}
