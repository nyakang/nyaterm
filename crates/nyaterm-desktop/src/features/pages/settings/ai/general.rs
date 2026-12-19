use super::super::{settings_form_row, settings_preference_rows, settings_preference_section};
use super::super::{settings_preference_row, settings_switch};
use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_preference_toggle_row;
use gpui::{Context, IntoElement, div, prelude::*, px, rgb, svg};
use nyaterm_ui::{NyaSelectOption, NyaTooltip};
use rust_i18n::t;

impl SettingsPanel {
    pub(super) fn ai_general_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme_palette();
        let settings = self.ai.settings_config().clone();
        let switches = settings_preference_rows(palette)
            .child(settings_search_item(
                "ai.enabled",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("ai.enabled"),
                    None,
                    settings_switch(
                        palette,
                        "ai-enabled",
                        settings.enabled,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_enabled(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.redaction",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("ai.redaction"),
                    None,
                    settings_switch(
                        palette,
                        "ai-redaction-toggle",
                        settings.redaction_enabled,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_redaction(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.allowSave",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("ai.allowSave"),
                    None,
                    settings_switch(
                        palette,
                        "ai-save-command-toggle",
                        settings.allow_save_command,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_allow_save_command(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "skills.autoMatch",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("skills.autoMatch"),
                    Some(t!("skills.autoHint").into()),
                    settings_switch(
                        palette,
                        "ai-skills-toggle",
                        settings.agent_auto_match_skills,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_agent_auto_match_skills(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.recordHistory",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("ai.recordHistory"),
                    None,
                    settings_switch(
                        palette,
                        "ai-history-toggle",
                        settings.record_history,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_record_history(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.terminalErrorDetection",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("ai.terminalErrorDetection"),
                    Some(t!("ai.terminalErrorDetectionDesc").into()),
                    settings_switch(
                        palette,
                        "ai-terminal-error-detection-toggle",
                        settings.terminal_error_detection_enabled,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_terminal_error_detection(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ));
        let fields = settings_preference_rows(palette)
            .child(
                settings_search_item(
                    "ai.contextLineLimit",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("ai.contextLineLimit"),
                        None,
                        self.existing_number_input_box("ai.number.context-line-limit"),
                    )
                    .into_any_element(),
                    cx,
                )
                .debug_selector(|| "ai-general-context-field".into()),
            )
            .child(
                settings_search_item(
                    "ai.timeoutMs",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("ai.timeoutMs"),
                        Some(t!("ai.timeoutHint").into()),
                        self.existing_number_input_box("ai.number.timeout-ms"),
                    )
                    .into_any_element(),
                    cx,
                )
                .debug_selector(|| "ai-general-timeout-field".into()),
            );
        use nyaterm_core::ai::proxy::{AiProxyMode, AiProxyProtocol};
        let proxy_mode = self.form_select_control(
            "ai-proxy-mode",
            [
                ("system", "ai.proxySystem"),
                ("direct", "ai.proxyDirect"),
                ("custom", "ai.proxyCustom"),
            ]
            .into_iter()
            .map(|(value, label)| NyaSelectOption::new(value, t!(label)))
            .collect(),
            Some(
                match settings.proxy.mode {
                    AiProxyMode::System => "system",
                    AiProxyMode::Direct => "direct",
                    AiProxyMode::Custom => "custom",
                }
                .into(),
            ),
            false,
            cx,
        );
        let proxy_protocol = self.form_select_control(
            "ai-proxy-protocol",
            vec![
                NyaSelectOption::new("http", "HTTP"),
                NyaSelectOption::new("socks5", "SOCKS5"),
            ],
            Some(
                if settings.proxy.protocol == AiProxyProtocol::Http {
                    "http"
                } else {
                    "socks5"
                }
                .into(),
            ),
            false,
            cx,
        );
        let proxy_fields = div()
            .flex()
            .flex_col()
            .gap_0()
            .child(settings_search_item(
                "ai.proxyMode",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.proxyMode"),
                    Some(t!("ai.proxyDescription").into()),
                    proxy_mode,
                )
                .into_any_element(),
                cx,
            ))
            .when(settings.proxy.mode == AiProxyMode::Custom, |fields| {
                fields
                    .child(settings_search_item(
                        "ai.proxyProtocol",
                        settings_form_row(palette, t!("ai.proxyProtocol"), None, proxy_protocol)
                            .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "ai.proxyHost",
                        settings_form_row(
                            palette,
                            t!("ai.proxyHost"),
                            None,
                            self.existing_text_input_box("ai.input.proxy-host", false),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "ai.proxyPort",
                        settings_form_row(
                            palette,
                            t!("ai.proxyPort"),
                            None,
                            self.existing_text_input_box("ai.input.proxy-port", false),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "ai.proxyUsername",
                        settings_form_row(
                            palette,
                            t!("ai.proxyUsername"),
                            None,
                            self.existing_text_input_box("ai.input.proxy-username", false),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "ai.proxyPassword",
                        settings_form_row(
                            palette,
                            t!("ai.proxyPassword"),
                            Some(t!("ai.proxyPasswordDescription").into()),
                            self.existing_text_input_box("ai.input.proxy-password", true),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "ai.proxyBypass",
                        settings_form_row(
                            palette,
                            t!("ai.proxyBypass"),
                            Some(t!("ai.proxyBypassDescription").into()),
                            self.existing_text_input_box("ai.input.proxy-bypass", false),
                        )
                        .into_any_element(),
                        cx,
                    ))
            });
        let general = settings_preference_rows(palette)
            .child(switches)
            .child(settings_search_item(
                "ai.requestUserAgent",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.requestUserAgent"),
                    None,
                    self.existing_text_input_box("ai.input.request-user-agent", false),
                )
                .into_any_element(),
                cx,
            ))
            .child(fields)
            .child(proxy_fields);
        let risk = match settings.agent_smart_auto_execute_max_risk {
            nyaterm_core::RiskLevel::Low => "low",
            nyaterm_core::RiskLevel::Medium => "medium",
            nyaterm_core::RiskLevel::High => "high",
            nyaterm_core::RiskLevel::Critical => "critical",
        };
        let risk = self.form_select_control(
            "ai-smart-risk",
            [
                ("low", "ai.riskLow"),
                ("medium", "ai.riskMedium"),
                ("high", "ai.riskHigh"),
                ("critical", "ai.riskCritical"),
            ]
            .into_iter()
            .map(|(value, label)| NyaSelectOption::new(value, t!(label)))
            .collect(),
            Some(risk.into()),
            false,
            cx,
        );
        let params = settings_preference_rows(palette)
            .child(settings_search_item(
                "ai.agentMaxSteps",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.agentMaxSteps"),
                    None,
                    self.existing_number_input_box("ai.number.agent-steps"),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.agentStepTimeout",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.agentStepTimeout"),
                    None,
                    self.existing_number_input_box("ai.number.agent-step-timeout-ms"),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.terminalOutputLines",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.terminalOutputLines"),
                    None,
                    self.existing_number_input_box("ai.number.terminal-output-lines"),
                )
                .into_any_element(),
                cx,
            ));
        let agent = settings_preference_rows(palette)
            .child(settings_search_item(
                "ai.smartAutoExecuteMaxRisk",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.smartAutoExecuteMaxRisk"),
                    Some(t!("ai.smartAutoExecuteMaxRiskDesc").into()),
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(risk))
                        .child(
                            div()
                                .id("ai-smart-risk-help")
                                .flex()
                                .items_center()
                                .child(
                                    svg()
                                        .size(px(14.))
                                        .path("icons/menu/info.svg")
                                        .text_color(rgb(palette.text_dimmed)),
                                )
                                .tooltip(|window, cx| {
                                    NyaTooltip::new(t!("ai.smartAutoExecuteRiskHelp"))
                                        .build(window, cx)
                                }),
                        ),
                )
                .into_any_element(),
                cx,
            ))
            .child(params)
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.terminalOutputLinesDesc")),
            )
            .child(settings_search_item(
                "ai.agentCustomInstructions",
                div()
                    .min_w_0()
                    .w_full()
                    .py(px(8.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .text_color(rgb(palette.text))
                            .child(t!("ai.agentCustomInstructions")),
                    )
                    .child(div().w_full().min_w_0().child(
                        self.existing_text_input_box("ai.input.agent-custom-instructions", true),
                    ))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("ai.agentCustomInstructionsDesc")),
                    )
                    .into_any_element(),
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_search_item(
                "ai.general",
                settings_preference_section(palette, Some(t!("ai.general")), None, general)
                    .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "ai.agentSettings",
                settings_preference_section(palette, Some(t!("ai.agentSettings")), None, agent)
                    .into_any_element(),
                cx,
            ))
    }
}
