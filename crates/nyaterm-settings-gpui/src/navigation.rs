use gpui::{App, ClickEvent, IntoElement, Window, div, prelude::*, px, rgb, rgba};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButtonVariant, NyaSettingsLayout, NyaSettingsNavGroup, NyaSettingsNavItem, ThemePalette,
};

use crate::forms::settings_button;
use crate::models::SettingsTab;

pub const SETTINGS_CONTENT_MAX_WIDTH: f32 = 760.;

pub fn settings_nav_groups(
    palette: ThemePalette,
    expanded_groups: &[String],
) -> Vec<NyaSettingsNavGroup> {
    let is_expanded = |group: &str| expanded_groups.iter().any(|item| item == group);
    vec![
        NyaSettingsNavGroup::new(
            "workspace",
            t!("settings.groupWorkspace"),
            "icons/settings/dashboard.svg",
        )
        .accent(palette.link)
        .expanded(is_expanded("workspace"))
        .items([
            settings_nav_item(SettingsTab::General),
            settings_nav_item(SettingsTab::Appearance),
            settings_nav_item(SettingsTab::Interaction),
            settings_nav_item(SettingsTab::Keybindings),
        ]),
        NyaSettingsNavGroup::new(
            "terminal_session",
            t!("settings.groupTerminalSession"),
            "icons/settings/terminal.svg",
        )
        .accent(palette.success)
        .expanded(is_expanded("terminal_session"))
        .items([
            settings_nav_item(SettingsTab::TerminalGeneral),
            settings_nav_item(SettingsTab::Search),
            settings_nav_item(SettingsTab::Translation),
            settings_nav_item(SettingsTab::RemoteMonitoring),
        ]),
        NyaSettingsNavGroup::new("ai_group", t!("ai.title"), "icons/settings/ai.svg")
            .accent(0xbc8cff)
            .expanded(is_expanded("ai_group"))
            .items([
                settings_nav_item(SettingsTab::AiGeneral),
                settings_nav_item(SettingsTab::AiModels),
                settings_nav_item(SettingsTab::AiAgents),
                settings_nav_item(SettingsTab::AiRules),
            ]),
        NyaSettingsNavGroup::standalone([
            settings_nav_item(SettingsTab::Transfer),
            settings_nav_item(SettingsTab::Security),
            settings_nav_item(SettingsTab::SyncBackup),
        ]),
    ]
}

pub fn settings_nav_item(tab: SettingsTab) -> NyaSettingsNavItem {
    NyaSettingsNavItem::new(
        settings_tab_nav_id(tab),
        t!(tab.i18n_key()),
        tab.icon_path(),
    )
}

pub fn settings_tab_nav_id(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "settings-tab-general",
        SettingsTab::Appearance => "settings-tab-appearance",
        SettingsTab::Interaction => "settings-tab-interaction",
        SettingsTab::Keybindings => "settings-tab-keybindings",
        SettingsTab::TerminalGeneral => "settings-tab-terminal-general",
        SettingsTab::RemoteMonitoring => "settings-tab-remote-monitoring",
        SettingsTab::Search => "settings-tab-search",
        SettingsTab::Translation => "settings-tab-translation",
        SettingsTab::AiGeneral => "settings-tab-ai-general",
        SettingsTab::AiModels => "settings-tab-ai-models",
        SettingsTab::AiRules => "settings-tab-ai-rules",
        SettingsTab::AiAgents => "settings-tab-ai-agents",
        SettingsTab::Transfer => "settings-tab-transfer",
        SettingsTab::Security => "settings-tab-security",
        SettingsTab::SyncBackup => "settings-tab-sync-backup",
    }
}

pub fn settings_tab_from_nav_id(id: &str) -> Option<SettingsTab> {
    match id {
        "settings-tab-general" => Some(SettingsTab::General),
        "settings-tab-appearance" => Some(SettingsTab::Appearance),
        "settings-tab-interaction" => Some(SettingsTab::Interaction),
        "settings-tab-keybindings" => Some(SettingsTab::Keybindings),
        "settings-tab-terminal-general" => Some(SettingsTab::TerminalGeneral),
        "settings-tab-remote-monitoring" => Some(SettingsTab::RemoteMonitoring),
        "settings-tab-search" => Some(SettingsTab::Search),
        "settings-tab-translation" => Some(SettingsTab::Translation),
        "settings-tab-ai-general" => Some(SettingsTab::AiGeneral),
        "settings-tab-ai-models" => Some(SettingsTab::AiModels),
        "settings-tab-ai-rules" => Some(SettingsTab::AiRules),
        "settings-tab-ai-agents" => Some(SettingsTab::AiAgents),
        "settings-tab-transfer" => Some(SettingsTab::Transfer),
        "settings-tab-security" => Some(SettingsTab::Security),
        "settings-tab-sync-backup" => Some(SettingsTab::SyncBackup),
        _ => None,
    }
}

pub fn settings_action_footer(
    pane_width: f32,
    palette: ThemePalette,
    dirty: bool,
    validation_error: Option<String>,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_apply: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    // Keep save actions reachable while the status below explains validation
    // errors. The runtime rejects invalid drafts and keeps settings open.
    let apply_disabled = !dirty;
    let status = validation_error.clone().unwrap_or_else(|| {
        if dirty {
            t!("settings.unappliedChanges").to_string()
        } else {
            String::new()
        }
    });
    let cancel_label = t!("common.cancel");
    let apply_label = t!("common.apply");
    let confirm_label = t!("common.confirm");

    let content = div()
        .debug_selector(|| "settings-footer-content".into())
        .min_h(px(48.))
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .gap_2()
        .when(pane_width < 640. && !status.is_empty(), |this| {
            this.flex_col().items_stretch()
        })
        .py_2()
        .when(!status.is_empty(), |this| {
            this.child(
                div()
                    .debug_selector(|| "settings-footer-status".into())
                    .min_w_0()
                    .flex_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(if validation_error.is_some() {
                        rgb(palette.warning)
                    } else {
                        rgb(palette.text_muted)
                    })
                    .child(status),
            )
        })
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .flex_wrap()
                .justify_end()
                .child(settings_button("settings-cancel", cancel_label, on_cancel))
                .child(
                    div().debug_selector(|| "settings-apply".into()).child(
                        settings_button("settings-apply", apply_label, on_apply)
                            .disabled(apply_disabled),
                    ),
                )
                .child(
                    div().debug_selector(|| "settings-confirm".into()).child(
                        settings_button("settings-confirm", confirm_label, on_confirm)
                            .variant(NyaButtonVariant::Primary),
                    ),
                ),
        );
    NyaSettingsLayout::aligned_footer(pane_width, SETTINGS_CONTENT_MAX_WIDTH, content)
        .debug_selector(|| "settings-footer".into())
        .flex_none()
        .border_t_1()
        .border_color(rgba((palette.border << 8) | 0x66))
}

#[cfg(test)]
mod tests {
    use crate::models::SettingsTab;
    use crate::navigation::{settings_tab_from_nav_id, settings_tab_nav_id};

    #[test]
    fn settings_tab_nav_ids_round_trip() {
        let all = [
            SettingsTab::General,
            SettingsTab::Appearance,
            SettingsTab::Interaction,
            SettingsTab::Keybindings,
            SettingsTab::TerminalGeneral,
            SettingsTab::RemoteMonitoring,
            SettingsTab::Search,
            SettingsTab::Translation,
            SettingsTab::AiGeneral,
            SettingsTab::AiModels,
            SettingsTab::AiRules,
            SettingsTab::AiAgents,
            SettingsTab::Transfer,
            SettingsTab::Security,
            SettingsTab::SyncBackup,
        ];
        for tab in all {
            assert_eq!(
                settings_tab_from_nav_id(settings_tab_nav_id(tab)),
                Some(tab)
            );
        }
        assert_eq!(settings_tab_from_nav_id("unknown"), None);
    }
}
