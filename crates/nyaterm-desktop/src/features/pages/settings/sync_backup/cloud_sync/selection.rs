use super::settings_switch_with_enabled;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_preference_toggle_row;
use crate::features::pages::settings::{settings_preference_rows, settings_preference_section};
use gpui::{AnyElement, Context, IntoElement, SharedString, prelude::*};
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use rust_i18n::t;

pub(super) fn label(category: CloudSyncCategory) -> SharedString {
    match category {
        CloudSyncCategory::Connections => t!("settings.syncCategoryConnections"),
        CloudSyncCategory::Proxies => t!("settings.syncCategoryProxies"),
        CloudSyncCategory::Tunnels => t!("settings.syncCategoryTunnels"),
        CloudSyncCategory::Commands => t!("settings.syncCategoryCommands"),
        CloudSyncCategory::Notes => t!("settings.syncCategoryNotes"),
        CloudSyncCategory::Themes => t!("settings.syncCategoryThemes"),
        CloudSyncCategory::Credentials => t!("settings.syncCategoryCredentials"),
        CloudSyncCategory::SshKeys => t!("settings.syncCategorySshKeys"),
        CloudSyncCategory::Totp => t!("settings.syncCategoryTotp"),
        CloudSyncCategory::AiConfiguration => t!("settings.syncCategoryAiConfiguration"),
        CloudSyncCategory::AiSecrets => t!("settings.syncCategoryAiSecrets"),
        CloudSyncCategory::Keybindings => t!("settings.syncCategoryKeybindings"),
    }
    .into()
}

impl SettingsPanel {
    pub(super) fn cloud_sync_selection_section(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let mut rows = settings_preference_rows(palette);
        for category in CloudSyncCategory::ALL {
            rows = rows.child(settings_preference_toggle_row(
                palette,
                self.content_width,
                label(category),
                None,
                settings_switch_with_enabled(
                    palette,
                    format!("sync-category-{}", category.key()),
                    self.cloud_sync.settings().selection.enabled(category),
                    enabled,
                    cx.listener(move |this, _, _, cx| {
                        this.with_app(cx, |app, cx| app.toggle_cloud_sync_category(category, cx));
                    }),
                ),
            ));
        }
        settings_preference_section(
            palette,
            Some(t!("settings.syncSelectionTitle")),
            Some(t!("settings.syncSelectionDescription")),
            rows,
        )
        .into_any_element()
    }
}
