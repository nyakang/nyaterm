use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use rust_i18n::t;

use std::borrow::Cow;

use gpui::{
    App, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px,
    rgb, svg,
};
use nyaterm_ui::{NyaSelectOption, NyaTooltip};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::theme::ThemePalette;

use super::super::{
    settings_preference_row, settings_preference_section, settings_switch,
    settings_switch_with_enabled,
};

impl SettingsPanel {
    pub(in crate::features) fn terminal_general_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let raw_encoding = self.settings.summary().interaction_default_encoding.clone();
        let encoding = nyaterm_core::character_encoding::CharacterEncoding::parse(&raw_encoding)
            .map(|encoding| encoding.label().to_string())
            .unwrap_or(raw_encoding);
        let x11_display_input = self
            .existing_text_input_box("settings.terminal.x11-display", false)
            .into_any_element();
        let timestamp_format_input = self
            .existing_text_input_box("settings.terminal.timestamp-format", false)
            .into_any_element();
        let action_links_enabled = self.settings.summary().terminal_action_links_enabled;
        let keep_alive_description = match self.settings.summary().terminal_keep_alive_mode.as_str()
        {
            "strict" => t!("settings.keepAliveModeStrictDescription"),
            "disabled" => t!("settings.keepAliveModeDisabledDescription"),
            _ => t!("settings.keepAliveModeCompatibleDescription"),
        };

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(self.local_shell_settings_section(cx))
            .child(settings_search_item(
                "settings.sessionBehavior",
                settings_preference_section(
                    palette,
                    Some(t!("settings.sessionBehavior")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.scrollbackLines",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.scrollbackLines"),
                                Some(SharedString::from(t!("settings.scrollbackLinesDesc"))),
                                self.existing_number_input_box(
                                    "settings.number.terminal-scrollback-lines",
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.terminalBell",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.terminalBell"),
                                Some(SharedString::from(t!("settings.terminalBellDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-bell",
                                    self.settings.summary().terminal_bell_enabled,
                                    cx.listener(|this, _, _, cx| this.toggle_terminal_bell(cx)),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.terminalTabBell",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.terminalTabBell"),
                                Some(SharedString::from(t!("settings.terminalTabBellDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-tab-bell",
                                    self.settings.summary().terminal_tab_bell_enabled,
                                    cx.listener(|this, _, _, cx| this.toggle_terminal_tab_bell(cx)),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.terminalTabActivity",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.terminalTabActivity"),
                                Some(SharedString::from(t!("settings.terminalTabActivityDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-tab-activity",
                                    self.settings.summary().terminal_tab_activity_enabled,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_tab_activity(cx)
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(cfg!(windows), |this| {
                            this.child(settings_search_item(
                                "settings.terminalTaskbarFlash",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.terminalTaskbarFlash"),
                                    Some(SharedString::from(t!(
                                        "settings.terminalTaskbarFlashDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "terminal-taskbar-flash",
                                        self.settings.summary().terminal_taskbar_flash_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_terminal_taskbar_flash(cx)
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                        })
                        .child(settings_search_item(
                            "settings.keepAliveMode",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.keepAliveMode"),
                                Some(SharedString::from(keep_alive_description)),
                                self.settings_select_control(
                                    "settings.terminal.keep-alive-mode",
                                    vec![
                                        NyaSelectOption::new(
                                            "compatible",
                                            t!("settings.keepAliveModeCompatible"),
                                        ),
                                        NyaSelectOption::new(
                                            "strict",
                                            t!("settings.keepAliveModeStrict"),
                                        ),
                                        NyaSelectOption::new(
                                            "disabled",
                                            t!("settings.keepAliveModeDisabled"),
                                        ),
                                    ],
                                    self.settings.summary().terminal_keep_alive_mode.clone(),
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.keepAliveInterval",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.keepAliveInterval"),
                                Some(SharedString::from(t!("settings.keepAliveIntervalDesc"))),
                                self.existing_number_input_box(
                                    "settings.number.terminal-keep-alive-interval",
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "x11.mode",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("x11.mode"),
                                Some(SharedString::from(t!("x11.sharedDescription"))),
                                self.settings_select_control(
                                    "settings.terminal.x11-mode",
                                    {
                                        let mut modes = vec![
                                            NyaSelectOption::new("auto", t!("x11.auto")),
                                            NyaSelectOption::new("external", t!("x11.external")),
                                        ];
                                        if cfg!(all(windows, target_arch = "x86_64")) {
                                            modes.push(NyaSelectOption::new(
                                                "managed",
                                                t!("x11.managed"),
                                            ));
                                        }
                                        modes
                                    },
                                    self.settings.summary().x11_mode.as_str().to_owned(),
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(cfg!(all(windows, target_arch = "x86_64")), |this| {
                            this.child(settings_search_item(
                                "x11.clipboard",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("x11.clipboard"),
                                    Some(SharedString::from(t!("x11.clipboardDescription"))),
                                    settings_switch(
                                        palette,
                                        "x11-clipboard",
                                        self.settings.summary().x11_clipboard,
                                        cx.listener(|this, _, _, cx| this.toggle_x11_clipboard(cx)),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(settings_search_item(
                                    "settings.x11Display",
                                    terminal_settings_field_meta(
                                        palette,
                                        "settings-x11-display-help",
                                        t!("settings.x11Display"),
                                        t!("settings.x11DisplayDesc"),
                                        t!("settings.x11DisplayHelp"),
                                    )
                                    .into_any_element(),
                                    cx,
                                ))
                                .child(div().w_full().max_w(px(520.)).child(x11_display_input)),
                        )
                        .child(settings_search_item(
                            "settings.zebraStripes",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.zebraStripes"),
                                Some(SharedString::from(t!("settings.zebraStripesDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-zebra-stripes",
                                    self.settings.summary().terminal_zebra_stripes_enabled,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_zebra_stripes(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(
                            self.settings.summary().terminal_zebra_stripes_enabled,
                            |this| {
                                this.child(
                                    div()
                                        .pl_4()
                                        .debug_selector(|| "terminal-row-stripes-setting".into())
                                        .child(settings_search_item(
                                            "settings.zebraStripesByRow",
                                            settings_preference_toggle_row(
                                                palette,
                                                self.content_width,
                                                t!("settings.zebraStripesByRow"),
                                                None,
                                                settings_switch(
                                                    palette,
                                                    "terminal-zebra-stripes-by-row",
                                                    self.settings
                                                        .summary()
                                                        .terminal_zebra_stripes_by_row,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.toggle_terminal_zebra_stripes_by_row(
                                                            cx,
                                                        );
                                                    }),
                                                ),
                                            )
                                            .into_any_element(),
                                            cx,
                                        )),
                                )
                            },
                        )
                        .child(settings_search_item(
                            "settings.terminalWrapMode",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.terminalWrapMode"),
                                Some(SharedString::from(t!("settings.terminalWrapModeDesc"))),
                                self.settings_select_control(
                                    "settings.terminal.wrap-mode",
                                    vec![
                                        NyaSelectOption::new(
                                            "character",
                                            t!("settings.terminalWrapCharacter"),
                                        ),
                                        NyaSelectOption::new(
                                            "none",
                                            t!("settings.terminalWrapNone"),
                                        ),
                                    ],
                                    self.settings
                                        .summary()
                                        .terminal_wrap_mode
                                        .compat_value()
                                        .to_string(),
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(settings_search_item(
                                    "settings.timestampFormat",
                                    terminal_settings_field_meta(
                                        palette,
                                        "settings-timestamp-format-help",
                                        t!("settings.timestampFormat"),
                                        t!("settings.timestampFormatDesc"),
                                        t!("settings.timestampFormatHelp"),
                                    )
                                    .into_any_element(),
                                    cx,
                                ))
                                .child(
                                    div().w_full().max_w(px(520.)).child(timestamp_format_input),
                                ),
                        )
                        .child(settings_search_item(
                            "terminal.showMultiLinePasteDialog",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("terminal.showMultiLinePasteDialog"),
                                Some(SharedString::from(t!(
                                    "terminal.showMultiLinePasteDialogDesc"
                                ))),
                                settings_switch(
                                    palette,
                                    "terminal-multi-line-paste",
                                    self.settings
                                        .summary()
                                        .terminal_show_multi_line_paste_dialog,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_multi_line_paste_dialog(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "terminal.pasteImageAsPath",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("terminal.pasteImageAsPath"),
                                Some(SharedString::from(t!("terminal.pasteImageAsPathDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-paste-image-path",
                                    self.settings.summary().terminal_paste_image_as_path,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_paste_image_as_path(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.reconnectRestoreCwd",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.reconnectRestoreCwd"),
                                Some(SharedString::from(t!("settings.reconnectRestoreCwdDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-reconnect-restore-cwd",
                                    self.settings.summary().terminal_reconnect_restore_cwd,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_reconnect_restore_cwd(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.duplicateInheritCwd",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.duplicateInheritCwd"),
                                Some(SharedString::from(t!("settings.duplicateInheritCwdDesc"))),
                                settings_switch(
                                    palette,
                                    "terminal-duplicate-inherit-cwd",
                                    self.settings.summary().terminal_duplicate_inherit_cwd,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_duplicate_inherit_cwd(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.serialReconnectEnter",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.serialReconnectEnter"),
                                None,
                                settings_switch(
                                    palette,
                                    "terminal-serial-reconnect-send-enter",
                                    self.settings.summary().terminal_serial_reconnect_send_enter,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_serial_reconnect_send_enter(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "settings.interactionEncoding",
                settings_preference_section(
                    palette,
                    Some(t!("settings.interactionEncoding")),
                    None,
                    settings_search_item(
                        "settings.defaultEncoding",
                        self.settings_select_field(
                            "settings.interaction.default-encoding",
                            t!("settings.defaultEncoding"),
                            None,
                            (
                                nyaterm_core::character_encoding::CharacterEncoding::ALL
                                    .into_iter()
                                    .map(|encoding| {
                                        NyaSelectOption::new(encoding.label(), encoding.label())
                                    })
                                    .collect(),
                                encoding,
                                false,
                            ),
                            cx,
                        )
                        .into_any_element(),
                        cx,
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(
                gpui::div().min_w_0().child(
                    settings_preference_section(
                        palette,
                        Some(t!("settings.actionLinks")),
                        None,
                        settings_preference_rows(palette)
                            .child(settings_search_item(
                                "settings.actionLinks",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.actionLinks"),
                                    Some(SharedString::from(t!("settings.actionLinksDesc"))),
                                    settings_switch(
                                        palette,
                                        "terminal-action-links",
                                        action_links_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_terminal_action_links(cx);
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                            .child(settings_search_item(
                                "settings.actionLinksInsertCommands",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.actionLinksInsertCommands"),
                                    Some(SharedString::from(t!(
                                        "settings.actionLinksInsertCommandsDesc"
                                    ))),
                                    settings_switch_with_enabled(
                                        palette,
                                        "terminal-action-links-insert-commands",
                                        self.settings
                                            .summary()
                                            .terminal_action_links_insert_commands,
                                        action_links_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_terminal_action_links_insert_commands(cx);
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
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
                                    .child(settings_search_item(
                                        "settings.actionLinksMatcherMac",
                                        terminal_action_matcher_row(
                                            palette,
                                            TerminalActionMatcherPresentation {
                                                id: "terminal-action-links-mac",
                                                label: t!("settings.actionLinksMatcherMac"),
                                                example: Cow::Borrowed("AA:BB:CC:DD:EE:FF"),
                                                description: t!(
                                                    "settings.actionLinksMatcherMacDesc"
                                                ),
                                                checked: self
                                                    .settings
                                                    .summary()
                                                    .terminal_action_links_matchers
                                                    .mac,
                                                enabled: action_links_enabled,
                                            },
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_terminal_action_links_matcher(
                                                    "mac", cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                        cx,
                                    ))
                                    .child(settings_search_item(
                                        "settings.actionLinksMatcherIpv4",
                                        terminal_action_matcher_row(
                                            palette,
                                            TerminalActionMatcherPresentation {
                                                id: "terminal-action-links-ipv4",
                                                label: t!("settings.actionLinksMatcherIpv4"),
                                                example: Cow::Borrowed("192.168.1.1"),
                                                description: t!(
                                                    "settings.actionLinksMatcherIpv4Desc"
                                                ),
                                                checked: self
                                                    .settings
                                                    .summary()
                                                    .terminal_action_links_matchers
                                                    .ipv4,
                                                enabled: action_links_enabled,
                                            },
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_terminal_action_links_matcher(
                                                    "ipv4", cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                        cx,
                                    ))
                                    .child(settings_search_item(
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
                                                checked: self
                                                    .settings
                                                    .summary()
                                                    .terminal_action_links_matchers
                                                    .host_port,
                                                enabled: action_links_enabled,
                                            },
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_terminal_action_links_matcher(
                                                    "host_port",
                                                    cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                        cx,
                                    ))
                                    .child(settings_search_item(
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
                                                checked: self
                                                    .settings
                                                    .summary()
                                                    .terminal_action_links_matchers
                                                    .archive,
                                                enabled: action_links_enabled,
                                            },
                                            cx.listener(|this, _, _, cx| {
                                                this.toggle_terminal_action_links_matcher(
                                                    "archive", cx,
                                                );
                                            }),
                                        )
                                        .into_any_element(),
                                        cx,
                                    )),
                            ),
                    )
                    .into_any_element(),
                ),
            )
            .child(
                self.keyword_highlights_settings_section(cx)
                    .into_any_element(),
            )
            .child(self.recording_settings_section(cx))
    }
}

fn terminal_settings_field_meta(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    help: impl Into<SharedString>,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let desc: SharedString = desc.into();
    let help: SharedString = help.into();
    div()
        .min_w_0()
        .child(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.text))
                .child(label)
                .child(
                    svg()
                        .size(px(13.))
                        .path("icons/menu/info.svg")
                        .text_color(rgb(palette.text_dimmed)),
                )
                .tooltip(move |window, cx| NyaTooltip::new(help.clone()).build(window, cx)),
        )
        .child(
            div()
                .mt_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(desc),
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
