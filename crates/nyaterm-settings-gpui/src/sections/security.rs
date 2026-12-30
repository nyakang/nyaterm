use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, SharedString, Window, div, prelude::*, rgb};
use nyaterm_core::AppSettingsSummary;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectOption, NyaTooltip, ThemePalette};

use crate::forms::{
    settings_input_control, settings_preference_row, settings_preference_rows,
    settings_preference_section, settings_preference_toggle_row, settings_switch,
    settings_switch_with_enabled,
};
use crate::models::{MasterPasswordPresentation, SettingsControlHost};

pub enum SecuritySectionAction {
    ToggleMasterPassword,
    ToggleStartupLock,
    ToggleIdleLock,
}

pub type SecuritySectionHandler = Rc<dyn Fn(SecuritySectionAction, &mut Window, &mut App)>;

pub fn render_security_settings_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    master_password: &MasterPasswordPresentation,
    cloud_sync_enabled: bool,
    host: &mut dyn SettingsControlHost,
    on_action: SecuritySectionHandler,
) -> AnyElement {
    let master_password_draft_empty = master_password.draft.expose_secret().is_empty();
    let master_password_enabled = master_password.enabled;
    let master_password_input = host.text_input_box("settings.security.master-password", false);
    let master_password_switch_enabled = !cloud_sync_enabled;
    let has_stored_master_password = summary.has_master_password;
    let host_key_policy = match summary.host_key_policy.as_str() {
        "strict" | "reject" => "strict",
        "accept" | "accept_new" => "accept",
        _ => "prompt",
    };

    let master_section_label = t!("settings.masterPasswordSection");
    let master_switch_label = t!("settings.masterPasswordSwitch");
    let master_switch_desc = t!("settings.masterPasswordSwitchDesc");
    let master_locked_desc = t!("settings.masterPasswordLockedByCloudSync");
    let master_set_label = t!("settings.masterPasswordIsSet");
    let master_input_label = t!(if has_stored_master_password {
        "settings.masterPasswordNew"
    } else {
        "settings.masterPassword"
    });
    let session_security_label = t!("settings.sessionSecurity");
    let startup_lock_label = t!("settings.enableStartupLock");
    let idle_lock_switch_label = t!("settings.enableIdleLock");
    let idle_lock_label = t!("settings.idleLockMinutes");
    let idle_lock_desc = t!("settings.idleLockMinutesDesc");
    let host_key_label = t!("settings.hostKeyPolicy");
    let host_key_desc = t!("settings.hostKeyPolicyDesc");

    let on_master = on_action.clone();
    let on_startup = on_action.clone();
    let on_idle = on_action;

    let idle_lock_input = summary
        .enable_idle_lock
        .then(|| host.number_input_box("settings.number.idle-lock-minutes"));
    let host_key_select = host.form_select_control(
        "settings.security.host-key-policy",
        vec![
            NyaSelectOption::new("strict", t!("settings.hostKeyStrict")),
            NyaSelectOption::new("prompt", t!("settings.hostKeyPrompt")),
            NyaSelectOption::new("accept", t!("settings.hostKeyAccept")),
        ],
        host_key_policy,
        false,
    );

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            host.wrap_search_item(
                "settings.masterPasswordSection",
                settings_preference_section(
                    palette,
                    Some(master_section_label),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.masterPasswordSwitch",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    master_switch_label,
                                    Some(SharedString::from(master_switch_desc)),
                                    div()
                                        .id("settings-master-password-switch-wrap")
                                        .when(!master_password_switch_enabled, |this| {
                                            this.tooltip(move |window, cx| {
                                                NyaTooltip::new(master_locked_desc.clone())
                                                    .build(window, cx)
                                            })
                                        })
                                        .child(settings_switch_with_enabled(
                                            palette,
                                            "settings-master-password-enabled",
                                            master_password_enabled,
                                            master_password_switch_enabled,
                                            move |_, window, cx| {
                                                on_master(
                                                    SecuritySectionAction::ToggleMasterPassword,
                                                    window,
                                                    cx,
                                                )
                                            },
                                        )),
                                )
                                .into_any_element(),
                            ),
                        )
                        .when(
                            has_stored_master_password && master_password_draft_empty,
                            |this| {
                                this.child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .child(master_set_label),
                                )
                            },
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.masterPassword",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    master_input_label,
                                    None,
                                    settings_input_control(master_password_input)
                                        .opacity(if master_password_enabled { 1.0 } else { 0.45 }),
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
                "settings.sessionSecurity",
                settings_preference_section(
                    palette,
                    Some(session_security_label),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.enableStartupLock",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    startup_lock_label,
                                    None,
                                    settings_switch(
                                        palette,
                                        "settings-startup-lock-enabled",
                                        summary.enable_startup_lock,
                                        move |_, window, cx| {
                                            on_startup(
                                                SecuritySectionAction::ToggleStartupLock,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.enableIdleLock",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    idle_lock_switch_label,
                                    None,
                                    settings_switch(
                                        palette,
                                        "settings-idle-lock-enabled",
                                        summary.enable_idle_lock,
                                        move |_, window, cx| {
                                            on_idle(
                                                SecuritySectionAction::ToggleIdleLock,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .when_some(idle_lock_input, |this, input| {
                            this.child(
                                host.wrap_search_item(
                                    "settings.idleLockMinutes",
                                    settings_preference_row(
                                        palette,
                                        content_width,
                                        idle_lock_label,
                                        Some(SharedString::from(idle_lock_desc)),
                                        input,
                                    )
                                    .into_any_element(),
                                ),
                            )
                        }),
                )
                .into_any_element(),
            ),
        )
        .child(
            host.wrap_search_item(
                "settings.hostVerification",
                settings_preference_section(
                    palette,
                    Some(t!("settings.hostVerification")),
                    None,
                    host.wrap_search_item(
                        "settings.hostKeyPolicy",
                        settings_preference_row(
                            palette,
                            content_width,
                            host_key_label,
                            Some(SharedString::from(host_key_desc)),
                            host_key_select,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            ),
        )
        .into_any_element()
}
