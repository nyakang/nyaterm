use crate::forms::settings_button;
use crate::{
    forms::{
        settings_preference_row, settings_preference_rows, settings_preference_section,
        settings_preference_toggle_row, settings_switch,
    },
    models::SettingsControlHost,
};
use gpui::{AnyElement, App, ClickEvent, IntoElement, SharedString, Window, div, prelude::*};
use nyaterm_core::AppSettingsSummary;
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use std::rc::Rc;
#[derive(Clone, Copy)]
pub enum GeneralAction {
    ToggleMinimizeToTray,
    SetLaunchAtLogin,
    ToggleConfirmOnClose,
    ToggleOpenNewConnectionAfterSave,
    RevealLogDir,
    PromptDiagnosticsExport,
}
pub struct GeneralSlots {
    pub language: AnyElement,
    pub header: AnyElement,
    pub level: AnyElement,
    pub retention: AnyElement,
    pub budget: AnyElement,
    pub quake: AnyElement,
    pub connection_types: AnyElement,
    pub startup: AnyElement,
    pub data_directory: AnyElement,
    pub launch_supported: bool,
}
pub type GeneralHandler = Rc<dyn Fn(GeneralAction, &mut App)>;

pub fn render(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    slots: GeneralSlots,
    host: &mut dyn SettingsControlHost,
    dispatch: GeneralHandler,
) -> impl IntoElement + use<> {
    let click = |action| {
        let dispatch = dispatch.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| dispatch(action, cx)
    };
    let browser_tabs = host.number_input_box("settings.number.browser-live-tabs");

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            host.wrap_search_item(
                "settings.basicPreferences",
                settings_preference_section(
                    palette,
                    Some(t!("settings.basicPreferences")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.language",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.language"),
                                    None,
                                    slots.language,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.headerStatus",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.headerStatus"),
                                    None,
                                    slots.header,
                                )
                                .into_any_element(),
                            ),
                        ),
                )
                .into_any_element(),
            ),
        )
        .child(
            host.wrap_search_item(
                "settings.windowConnectionBehavior",
                settings_preference_section(
                    palette,
                    Some(t!("settings.windowConnectionBehavior")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.minimizeToTray",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.minimizeToTray"),
                                    Some(SharedString::from(t!("settings.minimizeToTrayDesc"))),
                                    settings_switch(
                                        palette,
                                        "general-minimize-to-tray",
                                        summary.minimize_to_tray,
                                        click(GeneralAction::ToggleMinimizeToTray),
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(host.wrap_search_item("settings.quakeMode", slots.quake))
                        .when(slots.launch_supported, |this| {
                            this.child(
                                host.wrap_search_item(
                                    "settings.launchAtLogin",
                                    settings_preference_toggle_row(
                                        palette,
                                        content_width,
                                        t!("settings.launchAtLogin"),
                                        None,
                                        settings_switch(
                                            palette,
                                            "general-launch-at-login",
                                            summary.launch_at_login,
                                            click(GeneralAction::SetLaunchAtLogin),
                                        ),
                                    )
                                    .into_any_element(),
                                ),
                            )
                        })
                        .child(
                            host.wrap_search_item(
                                "settings.confirmOnClose",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.confirmOnClose"),
                                    Some(SharedString::from(t!("settings.confirmOnCloseDesc"))),
                                    settings_switch(
                                        palette,
                                        "general-confirm-close",
                                        summary.confirm_on_close,
                                        click(GeneralAction::ToggleConfirmOnClose),
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.openNewConnectionAfterSave",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.openNewConnectionAfterSave"),
                                    None,
                                    settings_switch(
                                        palette,
                                        "general-open-new-connection-after-save",
                                        summary.open_new_connection_after_save,
                                        click(GeneralAction::ToggleOpenNewConnectionAfterSave),
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.browserLiveTabs",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.browserLiveTabs"),
                                    Some(SharedString::from(t!("settings.browserLiveTabsDesc"))),
                                    browser_tabs,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.connectionTypes",
                                slots.connection_types,
                            ),
                        ),
                )
                .into_any_element(),
            ),
        )
        .child(slots.startup)
        .child(slots.data_directory)
        .child(
            host.wrap_search_item(
                "settings.diagnostics",
                settings_preference_section(
                    palette,
                    Some(t!("settings.diagnostics")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.logLevel",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.logLevel"),
                                    None,
                                    slots.level,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.logRetention",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.logRetention"),
                                    None,
                                    slots.retention,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.logShardSize",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.logShardSize"),
                                    None,
                                    slots.budget,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap_2()
                                .child(settings_button(
                                    "general-open-logs",
                                    t!("settings.openLogs"),
                                    click(GeneralAction::RevealLogDir),
                                ))
                                .child(settings_button(
                                    "general-export-diagnostics",
                                    t!("settings.exportDiagnostics"),
                                    click(GeneralAction::PromptDiagnosticsExport),
                                )),
                        ),
                )
                .into_any_element(),
            ),
        )
}
