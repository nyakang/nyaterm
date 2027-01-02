use std::borrow::Cow;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, Window, div, prelude::*,
    px, rgb,
};
use nyaterm_core::AppSettingsSummary;
use nyaterm_i18n::t;
use nyaterm_ui::presentation::forms::caption_with_help;
use nyaterm_ui::{NyaSelectOption, ThemePalette};

use crate::forms::{
    settings_input_control, settings_preference_row, settings_preference_rows,
    settings_preference_section, settings_preference_toggle_row, settings_switch,
    settings_switch_with_enabled,
};
use crate::models::{SettingsControlHost, SettingsSelect};

pub enum TerminalGeneralAction {
    ToggleBell,
    ToggleDockerRelay,
    ToggleTabBell,
    ToggleTabActivity,
    ToggleTaskbarFlash,
    ToggleX11Clipboard,
    ToggleZebraStripes,
    ToggleZebraStripesByRow,
    ToggleMultiLinePasteDialog,
    TogglePasteImageAsPath,
    ToggleReconnectRestoreCwd,
    ToggleDuplicateInheritCwd,
    ToggleSerialReconnectSendEnter,
    ToggleActionLinks,
    ToggleActionLinksInsertCommands,
    ToggleActionLinksMatcher(&'static str),
}

pub type TerminalGeneralHandler = Rc<dyn Fn(TerminalGeneralAction, &mut Window, &mut App)>;

pub struct TerminalGeneralSlots {
    pub local_shell: AnyElement,
    pub keyword_highlights: AnyElement,
    pub recording: AnyElement,
}

pub fn render_terminal_general_settings_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    slots: TerminalGeneralSlots,
    host: &mut dyn SettingsControlHost,
    on_action: TerminalGeneralHandler,
) -> AnyElement {
    let behavior_section =
        render_session_behavior_section(palette, content_width, summary, host, &on_action);
    let encoding_section = render_encoding_section(palette, content_width, summary, host);
    let action_links_section =
        render_action_links_section(palette, content_width, summary, host, &on_action);

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(slots.local_shell)
        .child(behavior_section)
        .child(render_docker_relay_section(
            palette,
            content_width,
            summary,
            host,
            on_action,
        ))
        .child(encoding_section)
        .child(action_links_section)
        .child(slots.keyword_highlights)
        .child(slots.recording)
        .into_any_element()
}

fn render_docker_relay_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: TerminalGeneralHandler,
) -> AnyElement {
    let proxy = host.text_input_box("settings.docker-relay.proxy", false);
    let rows = settings_preference_rows(palette)
        .child(
            host.wrap_search_item(
                "settings.dockerRelayEnable",
                settings_preference_toggle_row(
                    palette,
                    content_width,
                    t!("settings.dockerRelayEnable"),
                    None,
                    settings_switch(
                        palette,
                        "general-docker-relay-enable",
                        summary.docker_relay.enabled,
                        move |_, window, cx| {
                            on_action(TerminalGeneralAction::ToggleDockerRelay, window, cx)
                        },
                    ),
                )
                .into_any_element(),
            ),
        )
        .child(
            host.wrap_search_item(
                "settings.dockerRelayProxy",
                settings_preference_row(
                    palette,
                    content_width,
                    t!("settings.dockerRelayProxy"),
                    None,
                    settings_input_control(proxy),
                )
                .into_any_element(),
            ),
        );
    host.wrap_search_item(
        "settings.dockerRelay",
        settings_preference_section(
            palette,
            Some(t!("settings.dockerRelay")),
            Some(t!("settings.dockerRelayDesc")),
            rows,
        )
        .into_any_element(),
    )
}

fn render_session_behavior_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: &TerminalGeneralHandler,
) -> AnyElement {
    let x11_display_input = host.text_input_box("settings.terminal.x11-display", false);
    let timestamp_format_input = host.text_input_box("settings.terminal.timestamp-format", false);
    let scrollback_input = host.number_input_box("settings.number.terminal-scrollback-lines");
    let keep_alive_interval_input =
        host.number_input_box("settings.number.terminal-keep-alive-interval");
    let keep_alive_description = match summary.terminal_keep_alive_mode.as_str() {
        "strict" => t!("settings.keepAliveModeStrictDescription"),
        "disabled" => t!("settings.keepAliveModeDisabledDescription"),
        _ => t!("settings.keepAliveModeCompatibleDescription"),
    };
    let keep_alive_select = settings_input_control(host.form_select_control(
        SettingsSelect::KeepAlive,
        vec![
            NyaSelectOption::new("compatible", t!("settings.keepAliveModeCompatible")),
            NyaSelectOption::new("strict", t!("settings.keepAliveModeStrict")),
            NyaSelectOption::new("disabled", t!("settings.keepAliveModeDisabled")),
        ],
        summary.terminal_keep_alive_mode.as_str(),
        false,
    ));
    let x11_mode_select = settings_input_control(host.form_select_control(
        SettingsSelect::X11Mode,
        {
            let mut modes = vec![
                NyaSelectOption::new("auto", t!("x11.auto")),
                NyaSelectOption::new("external", t!("x11.external")),
            ];
            if cfg!(all(windows, target_arch = "x86_64")) {
                modes.push(NyaSelectOption::new("managed", t!("x11.managed")));
            }
            modes
        },
        summary.x11_mode.as_str(),
        false,
    ));
    let wrap_mode_select = settings_input_control(host.form_select_control(
        SettingsSelect::WrapMode,
        vec![
            NyaSelectOption::new("character", t!("settings.terminalWrapCharacter")),
            NyaSelectOption::new("none", t!("settings.terminalWrapNone")),
        ],
        summary.terminal_wrap_mode.compat_value(),
        false,
    ));

    let toggle = |action: TerminalGeneralAction| {
        let on_action = on_action.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_action(
                match action {
                    TerminalGeneralAction::ToggleDockerRelay => {
                        TerminalGeneralAction::ToggleDockerRelay
                    }
                    TerminalGeneralAction::ToggleBell => TerminalGeneralAction::ToggleBell,
                    TerminalGeneralAction::ToggleTabBell => TerminalGeneralAction::ToggleTabBell,
                    TerminalGeneralAction::ToggleTabActivity => {
                        TerminalGeneralAction::ToggleTabActivity
                    }
                    TerminalGeneralAction::ToggleTaskbarFlash => {
                        TerminalGeneralAction::ToggleTaskbarFlash
                    }
                    TerminalGeneralAction::ToggleX11Clipboard => {
                        TerminalGeneralAction::ToggleX11Clipboard
                    }
                    TerminalGeneralAction::ToggleZebraStripes => {
                        TerminalGeneralAction::ToggleZebraStripes
                    }
                    TerminalGeneralAction::ToggleZebraStripesByRow => {
                        TerminalGeneralAction::ToggleZebraStripesByRow
                    }
                    TerminalGeneralAction::ToggleMultiLinePasteDialog => {
                        TerminalGeneralAction::ToggleMultiLinePasteDialog
                    }
                    TerminalGeneralAction::TogglePasteImageAsPath => {
                        TerminalGeneralAction::TogglePasteImageAsPath
                    }
                    TerminalGeneralAction::ToggleReconnectRestoreCwd => {
                        TerminalGeneralAction::ToggleReconnectRestoreCwd
                    }
                    TerminalGeneralAction::ToggleDuplicateInheritCwd => {
                        TerminalGeneralAction::ToggleDuplicateInheritCwd
                    }
                    TerminalGeneralAction::ToggleSerialReconnectSendEnter => {
                        TerminalGeneralAction::ToggleSerialReconnectSendEnter
                    }
                    TerminalGeneralAction::ToggleActionLinks => {
                        TerminalGeneralAction::ToggleActionLinks
                    }
                    TerminalGeneralAction::ToggleActionLinksInsertCommands => {
                        TerminalGeneralAction::ToggleActionLinksInsertCommands
                    }
                    TerminalGeneralAction::ToggleActionLinksMatcher(m) => {
                        TerminalGeneralAction::ToggleActionLinksMatcher(m)
                    }
                },
                window,
                cx,
            )
        }
    };

    host.wrap_search_item(
        "settings.sessionBehavior",
        settings_preference_section(
            palette,
            Some(t!("settings.sessionBehavior")),
            None,
            settings_preference_rows(palette)
                .child(
                    host.wrap_search_item(
                        "settings.scrollbackLines",
                        settings_preference_row(
                            palette,
                            content_width,
                            t!("settings.scrollbackLines"),
                            Some(SharedString::from(t!("settings.scrollbackLinesDesc"))),
                            scrollback_input,
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.terminalBell",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.terminalBell"),
                            Some(SharedString::from(t!("settings.terminalBellDesc"))),
                            settings_switch(
                                palette,
                                "terminal-bell",
                                summary.terminal_bell_enabled,
                                toggle(TerminalGeneralAction::ToggleBell),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.terminalTabBell",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.terminalTabBell"),
                            None,
                            settings_switch(
                                palette,
                                "terminal-tab-bell",
                                summary.terminal_tab_bell_enabled,
                                toggle(TerminalGeneralAction::ToggleTabBell),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.terminalTabActivity",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.terminalTabActivity"),
                            None,
                            settings_switch(
                                palette,
                                "terminal-tab-activity",
                                summary.terminal_tab_activity_enabled,
                                toggle(TerminalGeneralAction::ToggleTabActivity),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .when(cfg!(windows), |this| {
                    this.child(
                        host.wrap_search_item(
                            "settings.terminalTaskbarFlash",
                            settings_preference_toggle_row(
                                palette,
                                content_width,
                                t!("settings.terminalTaskbarFlash"),
                                None,
                                settings_switch(
                                    palette,
                                    "terminal-taskbar-flash",
                                    summary.terminal_taskbar_flash_enabled,
                                    toggle(TerminalGeneralAction::ToggleTaskbarFlash),
                                ),
                            )
                            .into_any_element(),
                        ),
                    )
                })
                .child(
                    host.wrap_search_item(
                        "settings.keepAliveMode",
                        settings_preference_row(
                            palette,
                            content_width,
                            t!("settings.keepAliveMode"),
                            Some(SharedString::from(keep_alive_description)),
                            keep_alive_select,
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.keepAliveInterval",
                        settings_preference_row(
                            palette,
                            content_width,
                            t!("settings.keepAliveInterval"),
                            None,
                            keep_alive_interval_input,
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "x11.mode",
                        settings_preference_row(
                            palette,
                            content_width,
                            t!("x11.mode"),
                            Some(SharedString::from(t!("x11.sharedDescription"))),
                            x11_mode_select,
                        )
                        .into_any_element(),
                    ),
                )
                .when(cfg!(all(windows, target_arch = "x86_64")), |this| {
                    this.child(
                        host.wrap_search_item(
                            "x11.clipboard",
                            settings_preference_toggle_row(
                                palette,
                                content_width,
                                t!("x11.clipboard"),
                                Some(SharedString::from(t!("x11.clipboardDescription"))),
                                settings_switch(
                                    palette,
                                    "x11-clipboard",
                                    summary.x11_clipboard,
                                    toggle(TerminalGeneralAction::ToggleX11Clipboard),
                                ),
                            )
                            .into_any_element(),
                        ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            host.wrap_search_item(
                                "settings.x11Display",
                                terminal_settings_field_meta(
                                    palette,
                                    "settings-x11-display-help",
                                    t!("settings.x11Display"),
                                    t!("settings.x11DisplayHelp"),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(div().w_full().max_w(px(520.)).child(x11_display_input)),
                )
                .child(
                    host.wrap_search_item(
                        "settings.zebraStripes",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.zebraStripes"),
                            Some(SharedString::from(t!("settings.zebraStripesDesc"))),
                            settings_switch(
                                palette,
                                "terminal-zebra-stripes",
                                summary.terminal_zebra_stripes_enabled,
                                toggle(TerminalGeneralAction::ToggleZebraStripes),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .when(summary.terminal_zebra_stripes_enabled, |this| {
                    this.child(
                        div()
                            .pl_4()
                            .debug_selector(|| "terminal-row-stripes-setting".into())
                            .child(
                                host.wrap_search_item(
                                    "settings.zebraStripesByRow",
                                    settings_preference_toggle_row(
                                        palette,
                                        content_width,
                                        t!("settings.zebraStripesByRow"),
                                        None,
                                        settings_switch(
                                            palette,
                                            "terminal-zebra-stripes-by-row",
                                            summary.terminal_zebra_stripes_by_row,
                                            toggle(TerminalGeneralAction::ToggleZebraStripesByRow),
                                        ),
                                    )
                                    .into_any_element(),
                                ),
                            ),
                    )
                })
                .child(
                    host.wrap_search_item(
                        "settings.terminalWrapMode",
                        settings_preference_row(
                            palette,
                            content_width,
                            t!("settings.terminalWrapMode"),
                            Some(SharedString::from(t!("settings.terminalWrapModeDesc"))),
                            wrap_mode_select,
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            host.wrap_search_item(
                                "settings.timestampFormat",
                                terminal_settings_field_meta(
                                    palette,
                                    "settings-timestamp-format-help",
                                    t!("settings.timestampFormat"),
                                    t!("settings.timestampFormatHelp"),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(div().w_full().max_w(px(520.)).child(timestamp_format_input)),
                )
                .child(
                    host.wrap_search_item(
                        "terminal.showMultiLinePasteDialog",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("terminal.showMultiLinePasteDialog"),
                            Some(SharedString::from(t!(
                                "terminal.showMultiLinePasteDialogDesc"
                            ))),
                            settings_switch(
                                palette,
                                "terminal-multi-line-paste",
                                summary.terminal_show_multi_line_paste_dialog,
                                toggle(TerminalGeneralAction::ToggleMultiLinePasteDialog),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "terminal.pasteImageAsPath",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("terminal.pasteImageAsPath"),
                            Some(SharedString::from(t!("terminal.pasteImageAsPathDesc"))),
                            settings_switch(
                                palette,
                                "terminal-paste-image-path",
                                summary.terminal_paste_image_as_path,
                                toggle(TerminalGeneralAction::TogglePasteImageAsPath),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.reconnectRestoreCwd",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.reconnectRestoreCwd"),
                            None,
                            settings_switch(
                                palette,
                                "terminal-reconnect-restore-cwd",
                                summary.terminal_reconnect_restore_cwd,
                                toggle(TerminalGeneralAction::ToggleReconnectRestoreCwd),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.duplicateInheritCwd",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.duplicateInheritCwd"),
                            Some(SharedString::from(t!("settings.duplicateInheritCwdDesc"))),
                            settings_switch(
                                palette,
                                "terminal-duplicate-inherit-cwd",
                                summary.terminal_duplicate_inherit_cwd,
                                toggle(TerminalGeneralAction::ToggleDuplicateInheritCwd),
                            ),
                        )
                        .into_any_element(),
                    ),
                )
                .child(
                    host.wrap_search_item(
                        "settings.serialReconnectEnter",
                        settings_preference_toggle_row(
                            palette,
                            content_width,
                            t!("settings.serialReconnectEnter"),
                            None,
                            settings_switch(
                                palette,
                                "terminal-serial-reconnect-send-enter",
                                summary.terminal_serial_reconnect_send_enter,
                                toggle(TerminalGeneralAction::ToggleSerialReconnectSendEnter),
                            ),
                        )
                        .into_any_element(),
                    ),
                ),
        )
        .into_any_element(),
    )
}

fn render_encoding_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
) -> AnyElement {
    let raw_encoding = summary.interaction_default_encoding.as_str();
    let encoding = nyaterm_core::character_encoding::CharacterEncoding::parse(raw_encoding)
        .map(|encoding| encoding.label())
        .unwrap_or(raw_encoding);
    let encoding_select = host.form_select_control(
        SettingsSelect::Encoding,
        nyaterm_core::character_encoding::CharacterEncoding::ALL
            .into_iter()
            .map(|encoding| NyaSelectOption::new(encoding.label(), encoding.label()))
            .collect(),
        encoding,
        false,
    );
    host.wrap_search_item(
        "settings.interactionEncoding",
        settings_preference_section(
            palette,
            Some(t!("settings.interactionEncoding")),
            None,
            host.wrap_search_item(
                "settings.defaultEncoding",
                settings_preference_row(
                    palette,
                    content_width,
                    t!("settings.defaultEncoding"),
                    None,
                    encoding_select,
                )
                .into_any_element(),
            ),
        )
        .into_any_element(),
    )
}

fn render_action_links_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: &TerminalGeneralHandler,
) -> AnyElement {
    let action_links_enabled = summary.terminal_action_links_enabled;
    let on_links = on_action.clone();
    let on_insert = on_action.clone();
    let on_mac = on_action.clone();
    let on_ipv4 = on_action.clone();
    let on_host_port = on_action.clone();
    let on_archive = on_action.clone();

    div()
        .min_w_0()
        .child(
            settings_preference_section(
                palette,
                None,
                None,
                settings_preference_rows(palette)
                    .child(
                        host.wrap_search_item(
                            "settings.actionLinks",
                            settings_preference_toggle_row(
                                palette,
                                content_width,
                                t!("settings.actionLinks"),
                                Some(SharedString::from(t!("settings.actionLinksDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-action-links",
                                    action_links_enabled,
                                    move |_, window, cx| {
                                        on_links(
                                            TerminalGeneralAction::ToggleActionLinks,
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
                            "settings.actionLinksInsertCommands",
                            settings_preference_toggle_row(
                                palette,
                                content_width,
                                t!("settings.actionLinksInsertCommands"),
                                Some(SharedString::from(t!(
                                    "settings.actionLinksInsertCommandsDesc"
                                ))),
                                settings_switch_with_enabled(
                                    palette,
                                    "terminal-action-links-insert-commands",
                                    summary.terminal_action_links_insert_commands,
                                    action_links_enabled,
                                    move |_, window, cx| {
                                        on_insert(
                                            TerminalGeneralAction::ToggleActionLinksInsertCommands,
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
                        div()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .font_weight(FontWeight(500.))
                            .text_color(rgb(palette.text))
                            .child(t!("settings.actionLinksMatchers")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                host.wrap_search_item(
                                    "settings.actionLinksMatcherMac",
                                    terminal_action_matcher_row(
                                        palette,
                                        TerminalActionMatcherPresentation {
                                            id: "terminal-action-links-mac",
                                            label: t!("settings.actionLinksMatcherMac"),
                                            example: Cow::Borrowed("AA:BB:CC:DD:EE:FF"),
                                            description: t!("settings.actionLinksMatcherMacDesc"),
                                            checked: summary.terminal_action_links_matchers.mac,
                                            enabled: action_links_enabled,
                                        },
                                        move |_, window, cx| {
                                            on_mac(
                                                TerminalGeneralAction::ToggleActionLinksMatcher(
                                                    "mac",
                                                ),
                                                window,
                                                cx,
                                            )
                                        },
                                    )
                                    .into_any_element(),
                                ),
                            )
                            .child(
                                host.wrap_search_item(
                                    "settings.actionLinksMatcherIpv4",
                                    terminal_action_matcher_row(
                                        palette,
                                        TerminalActionMatcherPresentation {
                                            id: "terminal-action-links-ipv4",
                                            label: t!("settings.actionLinksMatcherIpv4"),
                                            example: Cow::Borrowed("192.168.1.1"),
                                            description: t!("settings.actionLinksMatcherIpv4Desc"),
                                            checked: summary.terminal_action_links_matchers.ipv4,
                                            enabled: action_links_enabled,
                                        },
                                        move |_, window, cx| {
                                            on_ipv4(
                                                TerminalGeneralAction::ToggleActionLinksMatcher(
                                                    "ipv4",
                                                ),
                                                window,
                                                cx,
                                            )
                                        },
                                    )
                                    .into_any_element(),
                                ),
                            )
                            .child(
                                host.wrap_search_item(
                                    "settings.actionLinksMatcherHostPort",
                                    terminal_action_matcher_row(
                                        palette,
                                        TerminalActionMatcherPresentation {
                                            id: "terminal-action-links-host-port",
                                            label: t!("settings.actionLinksMatcherHostPort"),
                                            example: Cow::Borrowed("localhost:8080"),
                                            description: t!(
                                                "settings.actionLinksMatcherHostPortDesc"
                                            ),
                                            checked: summary
                                                .terminal_action_links_matchers
                                                .host_port,
                                            enabled: action_links_enabled,
                                        },
                                        move |_, window, cx| {
                                            on_host_port(
                                                TerminalGeneralAction::ToggleActionLinksMatcher(
                                                    "host_port",
                                                ),
                                                window,
                                                cx,
                                            )
                                        },
                                    )
                                    .into_any_element(),
                                ),
                            )
                            .child(
                                host.wrap_search_item(
                                    "settings.actionLinksMatcherArchive",
                                    terminal_action_matcher_row(
                                        palette,
                                        TerminalActionMatcherPresentation {
                                            id: "terminal-action-links-archive",
                                            label: t!("settings.actionLinksMatcherArchive"),
                                            example: Cow::Borrowed("backup.tar.gz"),
                                            description: t!(
                                                "settings.actionLinksMatcherArchiveDesc"
                                            ),
                                            checked: summary.terminal_action_links_matchers.archive,
                                            enabled: action_links_enabled,
                                        },
                                        move |_, window, cx| {
                                            on_archive(
                                                TerminalGeneralAction::ToggleActionLinksMatcher(
                                                    "archive",
                                                ),
                                                window,
                                                cx,
                                            )
                                        },
                                    )
                                    .into_any_element(),
                                ),
                            ),
                    ),
            )
            .into_any_element(),
        )
        .into_any_element()
}

fn terminal_settings_field_meta(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    help: impl Into<SharedString>,
) -> impl IntoElement {
    div().min_w_0().child(
        caption_with_help(palette, id, label, help)
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .font_weight(FontWeight(500.))
            .text_color(rgb(palette.text)),
    )
}

fn terminal_action_matcher_row(
    palette: ThemePalette,
    presentation: TerminalActionMatcherPresentation,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let TerminalActionMatcherPresentation {
        id,
        label,
        example,
        description,
        checked,
        enabled,
    } = presentation;

    let control = settings_switch_with_enabled(palette, id, checked, enabled, on_click);
    nyaterm_ui::presentation::forms::terminal_action_matcher_row_body(
        palette,
        label.into(),
        example.into(),
        description.into(),
        control.into_any_element(),
    )
}

struct TerminalActionMatcherPresentation {
    id: &'static str,
    label: Cow<'static, str>,
    example: Cow<'static, str>,
    description: Cow<'static, str>,
    checked: bool,
    enabled: bool,
}
