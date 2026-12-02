use super::super::{settings_form_row, settings_preference_rows, settings_preference_section};
use super::super::{settings_preference_row, settings_switch};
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
            .child(settings_preference_toggle_row(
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
            ))
            .child(settings_preference_toggle_row(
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
            ))
            .child(settings_preference_toggle_row(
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
            ))
            .child(settings_preference_toggle_row(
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
            ));
        let fields = settings_preference_rows(palette)
            .child(
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.contextLineLimit"),
                    None,
                    self.existing_number_input_box("ai.number.context-line-limit"),
                )
                .debug_selector(|| "ai-general-context-field".into()),
            )
            .child(
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("ai.timeoutMs"),
                    Some(t!("ai.timeoutHint").into()),
                    self.existing_number_input_box("ai.number.timeout-ms"),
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
            .child(settings_preference_row(
                palette,
                self.content_width,
                t!("ai.proxyMode"),
                Some(t!("ai.proxyDescription").into()),
                proxy_mode,
            ))
            .when(settings.proxy.mode == AiProxyMode::Custom, |fields| {
                fields
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyProtocol"),
                        None,
                        proxy_protocol,
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyHost"),
                        None,
                        self.existing_text_input_box("ai.input.proxy-host", false),
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyPort"),
                        None,
                        self.existing_text_input_box("ai.input.proxy-port", false),
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyUsername"),
                        None,
                        self.existing_text_input_box("ai.input.proxy-username", false),
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyPassword"),
                        Some(t!("ai.proxyPasswordDescription").into()),
                        self.existing_text_input_box("ai.input.proxy-password", true),
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("ai.proxyBypass"),
                        Some(t!("ai.proxyBypassDescription").into()),
                        self.existing_text_input_box("ai.input.proxy-bypass", false),
                    ))
            });
        let general = settings_preference_rows(palette)
            .child(switches)
            .child(settings_preference_row(
                palette,
                self.content_width,
                t!("ai.requestUserAgent"),
                None,
                self.existing_text_input_box("ai.input.request-user-agent", false),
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
            .child(settings_preference_row(
                palette,
                self.content_width,
                t!("ai.agentMaxSteps"),
                None,
                self.existing_number_input_box("ai.number.agent-steps"),
            ))
            .child(settings_preference_row(
                palette,
                self.content_width,
                t!("ai.agentStepTimeout"),
                None,
                self.existing_number_input_box("ai.number.agent-step-timeout-ms"),
            ))
            .child(settings_preference_row(
                palette,
                self.content_width,
                t!("ai.terminalOutputLines"),
                None,
                self.existing_number_input_box("ai.number.terminal-output-lines"),
            ));
        let agent = settings_preference_rows(palette)
            .child(settings_preference_row(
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
                                NyaTooltip::new(t!("ai.smartAutoExecuteRiskHelp")).build(window, cx)
                            }),
                    ),
            ))
            .child(params)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.terminalOutputLinesDesc")),
            );
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_preference_section(
                palette,
                Some(t!("ai.general")),
                None,
                general,
            ))
            .child(settings_preference_section(
                palette,
                Some(t!("ai.agentSettings")),
                None,
                agent,
            ))
    }
}
