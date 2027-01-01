use super::settings_switch_with_enabled;
use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_preference_toggle_row;
use crate::features::pages::settings::{settings_preference_rows, settings_preference_section};
use gpui::{AnyElement, Context, IntoElement, SharedString, prelude::*};
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use nyaterm_i18n::t;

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

pub(super) fn label(category: CloudSyncCategory) -> SharedString {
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
        let mut rows = settings_preference_rows(palette);
        for category in CloudSyncCategory::ALL {
            rows = rows.child(settings_search_item(
                label_key(category),
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    label(category),
                    None,
                    settings_switch_with_enabled(
                        palette,
                        format!("sync-category-{}", category.key()),
                        cloud.selection.enabled(category),
                        enabled,
                        cx.listener(move |this, _, _, cx| {
                            this.with_app(cx, |app, cx| {
                                app.toggle_cloud_sync_category(category, cx)
                            });
                        }),
                    ),
                )
                .into_any_element(),
                cx,
            ));
        }
        settings_search_item(
            "settings.syncSelectionTitle",
            settings_preference_section(
                palette,
                Some(t!("settings.syncSelectionTitle")),
                Some(t!("settings.syncSelectionDescription")),
                rows,
            )
            .into_any_element(),
            cx,
        )
        .into_any_element()
    }
}
