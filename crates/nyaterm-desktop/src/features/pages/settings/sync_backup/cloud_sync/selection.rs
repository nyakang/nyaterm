use super::settings_switch_with_enabled;
use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_preference_section_with_action;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use nyaterm_i18n::t;
use nyaterm_ui::NyaTooltip;
use nyaterm_ui::icons::mono_icon;
use nyaterm_ui::visual::radius;

fn label_key(category: CloudSyncCategory) -> &'static str {
    match category {
        CloudSyncCategory::Connections => "settings.syncCategoryConnections",
        CloudSyncCategory::Proxies => "settings.syncCategoryProxies",
        CloudSyncCategory::Tunnels => "settings.syncCategoryTunnels",
        CloudSyncCategory::Commands => "settings.syncCategoryCommands",
        CloudSyncCategory::Notes => "settings.syncCategoryNotes",
        CloudSyncCategory::Themes => "settings.syncCategoryThemes",
        CloudSyncCategory::Credentials => "settings.syncCategoryCredentials",
        CloudSyncCategory::SshKeys => "settings.syncCategorySshKeys",
        CloudSyncCategory::Totp => "settings.syncCategoryTotp",
        CloudSyncCategory::AiConfiguration => "settings.syncCategoryAiConfiguration",
        CloudSyncCategory::AiSecrets => "settings.syncCategoryAiSecrets",
        CloudSyncCategory::Keybindings => "settings.syncCategoryKeybindings",
        CloudSyncCategory::Monitoring => "settings.syncCategoryMonitoring",
    }
}

fn is_secret_category(category: CloudSyncCategory) -> bool {
    matches!(
        category,
        CloudSyncCategory::Credentials
            | CloudSyncCategory::SshKeys
            | CloudSyncCategory::Totp
            | CloudSyncCategory::AiSecrets
    )
}

pub(in crate::features) fn label(category: CloudSyncCategory) -> SharedString {
    t!(label_key(category)).into()
}

impl SettingsPanel {
    pub(super) fn cloud_sync_selection_section(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let cloud = self.cloud_sync_view();
        let total_count = CloudSyncCategory::ALL.len();
        let selected_count = CloudSyncCategory::ALL
            .into_iter()
            .filter(|category| cloud.selection.enabled(*category))
            .count();
        let count_badge = div()
            .px_2()
            .py(px(2.))
            .rounded(radius::SMALL)
            .border_1()
            .border_color(rgba(palette.card_border_rgba()))
            .bg(rgb(palette.surface_elevated))
            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
            .font_weight(FontWeight(500.))
            .text_color(rgb(palette.text_muted))
            .child(t!(
                "settings.syncSelectedCount",
                selected = selected_count,
                total = total_count
            ))
            .into_any_element();
        let secret_hint = SharedString::from(t!("settings.syncSecretCategoryHint"));
        let mut grid = div()
            .py_1()
            .grid()
            .grid_cols(if self.content_width >= 560. { 2 } else { 1 })
            .gap_2();
        for category in CloudSyncCategory::ALL {
            let checked = cloud.selection.enabled(category);
            let secret = is_secret_category(category);
            let hint = secret_hint.clone();
            let tile = div()
                .min_w_0()
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(if checked {
                    rgba((palette.primary << 8) | 0x44)
                } else {
                    rgba(palette.card_border_rgba())
                })
                .bg(rgb(palette.surface_elevated))
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .when(!enabled, |tile| tile.opacity(0.55))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .text_color(if checked {
                                    rgb(palette.text)
                                } else {
                                    rgb(palette.text_muted)
                                })
                                .child(label(category)),
                        )
                        .when(secret, |row| {
                            row.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "sync-category-secret-{}",
                                        category.key()
                                    )))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .child(mono_icon(
                                        "icons/lock.svg",
                                        rgb(palette.text_dimmed).into(),
                                        12.,
                                    ))
                                    .tooltip(move |window, cx| {
                                        NyaTooltip::new(hint.clone()).build(window, cx)
                                    }),
                            )
                        }),
                )
                .child(div().flex_none().child(settings_switch_with_enabled(
                    palette,
                    format!("sync-category-{}", category.key()),
                    checked,
                    enabled,
                    cx.listener(move |this, _, _, cx| {
                        this.with_app(cx, |app, cx| app.toggle_cloud_sync_category(category, cx));
                    }),
                )));
            grid = grid.child(settings_search_item(
                label_key(category),
                tile.into_any_element(),
                cx,
            ));
        }
        settings_search_item(
            "settings.syncSelectionTitle",
            settings_preference_section_with_action(
                palette,
                Some(t!("settings.syncSelectionTitle")),
                Some(
                    if cloud.selection.enabled(CloudSyncCategory::Connections)
                        && [
                            CloudSyncCategory::Credentials,
                            CloudSyncCategory::SshKeys,
                            CloudSyncCategory::Totp,
                        ]
                        .into_iter()
                        .any(|kind| !cloud.selection.enabled(kind))
                    {
                        format!(
                            "{} {}",
                            t!("settings.syncSelectionDescription"),
                            t!("settings.syncCredentialHint")
                        )
                        .into()
                    } else {
                        t!("settings.syncSelectionDescription")
                    },
                ),
                Some(count_badge),
                grid,
            )
            .into_any_element(),
            cx,
        )
        .into_any_element()
    }
}
