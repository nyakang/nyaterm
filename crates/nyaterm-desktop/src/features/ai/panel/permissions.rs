use super::{AiPanel, AiPanelSnapshot};
use crate::features::ai::state::{PermissionEdit, ProfilePolicy};
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::AiPermissionMode;
use nyaterm_core::ai::external_agents::permissions::{AgentPermissions, Operation, Rule};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable};

pub(super) fn preset_label(preset: Option<&AiPermissionMode>) -> String {
    match preset {
        Some(AiPermissionMode::Observer) => t!("ai.permission.observer"),
        Some(AiPermissionMode::Confirm) => t!("ai.permission.confirm"),
        Some(AiPermissionMode::Auto) => t!("ai.tools.smart"),
        Some(AiPermissionMode::FullAccess) => t!("ai.permission.fullAccess"),
        None => t!("ai.tools.custom"),
    }
    .to_string()
}

fn operation_label(op: Operation) -> String {
    match op {
        Operation::Commands => t!("ai.tools.commands"),
        Operation::Output => t!("ai.tools.output"),
        Operation::StopJobs => t!("ai.tools.stopJobs"),
        Operation::OpenSessions => t!("ai.tools.openSessions"),
        Operation::ReadFiles => t!("ai.tools.readFiles"),
        Operation::ChangeFiles => t!("ai.tools.changeFiles"),
        Operation::DeleteFiles => t!("ai.tools.deleteFiles"),
    }
    .to_string()
}

fn rule_label(rule: Rule) -> String {
    match rule {
        Rule::Deny => t!("ai.mcp.deny"),
        Rule::Ask => t!("ai.modeAsk"),
        Rule::Smart => t!("ai.tools.smart"),
        Rule::Allow => t!("ai.tools.allow"),
    }
    .to_string()
}

impl AiPanel {
    pub(super) fn profile_options(
        &self,
        profile: &ProfilePolicy,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let active = profile.current.matching_preset();
        let mut list = div().flex_none().flex().flex_col().child(
            div()
                .px_3()
                .py_1()
                .font_weight(FontWeight::MEDIUM)
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .child(t!("ai.tools.title")),
        );
        for (id, preset, description) in [
            (
                "ai-exec-observer",
                Some(AiPermissionMode::Observer),
                t!("ai.tools.observerDesc"),
            ),
            (
                "ai-exec-confirm",
                Some(AiPermissionMode::Confirm),
                t!("ai.tools.confirmDesc"),
            ),
            (
                "ai-exec-smart",
                Some(AiPermissionMode::Auto),
                t!("ai.tools.smartDesc"),
            ),
            (
                "ai-exec-auto",
                Some(AiPermissionMode::FullAccess),
                t!("ai.tools.fullDesc"),
            ),
            ("ai-exec-custom", None, t!("ai.tools.customDesc")),
        ] {
            let target = profile.clone();
            list = list.child(
                self.execution_option(
                    id,
                    preset_label(preset.as_ref()),
                    description,
                    active == preset,
                )
                .on_click(cx.listener(move |panel, _, window, cx| {
                    let target = target.clone();
                    panel.with_app(cx, |app, cx| {
                        if let Some(mode) = &preset {
                            let next = AgentPermissions::preset(mode);
                            app.select_profile_permissions(
                                PermissionEdit { target, next },
                                window,
                                cx,
                            );
                        } else {
                            app.ai.begin_permission_edit(target);
                            app.defer_ai_panel_snapshot_flush(cx);
                        }
                    });
                })),
            );
        }
        list
    }

    pub(super) fn permission_editor(
        &self,
        edit: &PermissionEdit,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .max_h((self.picker_height() - px(38.)).max(px(32.)))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text))
                    .child(t!("ai.tools.custom")),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.tools.scope")),
            );
        for op in Operation::ALL {
            let mut buttons = div().flex().flex_wrap().items_center().gap_0();
            for &rule in op.rules() {
                let target = edit.target.clone();
                let id = format!("ai-rule-{op:?}-{rule:?}");
                let button = NyaButton::new(id.clone(), rule_label(rule))
                    .metrics(snapshot.chrome.metrics)
                    .small()
                    .compact()
                    .height(px(24.))
                    .variant(NyaButtonVariant::Ghost)
                    .selected(edit.next.rule(op) == rule)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.ai.edit_permission_rule(&target, op, rule);
                            app.defer_ai_panel_snapshot_flush(cx);
                        });
                    }));
                buttons = buttons.child(div().debug_selector(move || id.clone()).child(button));
            }
            rows = rows.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .child(operation_label(op)),
                    )
                    .child(buttons),
            );
        }
        let edit = edit.clone();
        let cancel = NyaButton::new("ai-rules-cancel", t!("common.cancel"))
            .metrics(snapshot.chrome.metrics)
            .small()
            .compact()
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    app.ai.close_execution_menu();
                    app.defer_ai_panel_snapshot_flush(cx);
                    app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                });
            }));
        let apply = NyaButton::new("ai-rules-apply", t!("common.apply"))
            .metrics(snapshot.chrome.metrics)
            .small()
            .compact()
            .variant(NyaButtonVariant::Primary)
            .on_click(cx.listener(move |panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    if app.ai.permission_edit() == Some(&edit) {
                        app.select_profile_permissions(edit.clone(), window, cx);
                    }
                });
            }));
        div()
            .flex()
            .flex_col()
            .child(rows.overflow_y_scrollbar())
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .debug_selector(|| "ai-rules-cancel".to_string())
                            .child(cancel),
                    )
                    .child(
                        div()
                            .debug_selector(|| "ai-rules-apply".to_string())
                            .child(apply),
                    ),
            )
    }
}
