use crate::shortcuts::{SHORTCUT_REGISTRY, format_hotkey_for_display, shortcut_keys_for};
use nyaterm_core::AppSettingsSummary;
#[cfg(test)]
pub(super) use nyaterm_settings_gpui::global_search::catalog::{DEFINITIONS, TABS};
pub(super) use nyaterm_settings_gpui::global_search::catalog::{
    SearchEntry, SettingsItemId, ShortcutSearchDescriptor, fallback_chain, find,
};

pub(super) fn build_index(locale: &str, settings: &AppSettingsSummary) -> Vec<SearchEntry> {
    let shortcuts: Vec<ShortcutSearchDescriptor> = SHORTCUT_REGISTRY
        .iter()
        .map(|shortcut| {
            let keys = shortcut_keys_for(shortcut.id.as_str(), &settings.keybindings)
                .unwrap_or_else(|| shortcut.default_keys());
            let disabled =
                keys.is_empty() && settings.keybindings.contains_key(shortcut.id.as_str());
            let display_keys = if disabled {
                String::new()
            } else {
                format_hotkey_for_display(&keys)
            };
            ShortcutSearchDescriptor {
                label_key: shortcut.label_key,
                keys,
                display_keys,
                disabled,
            }
        })
        .collect();
    nyaterm_settings_gpui::global_search::catalog::build_index(locale, &shortcuts)
}
