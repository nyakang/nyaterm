use gpui::{AnyElement, App, IntoElement, div, prelude::*, rgb};
use nyaterm_core::capabilities::AgentApprovalDecision;
use nyaterm_i18n::t;
use nyaterm_mcp_protocol::tool;
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette, presentation::gpui_code_font_family};
use std::rc::Rc;
pub struct ApprovalView {
    pub request_id: String,
    pub capability: String,
    pub risk_level: String,
    pub destructive: bool,
    pub allow_session: bool,
    pub has_target: bool,
    pub has_command: bool,
}
pub type ApprovalDecisionHandler = Rc<dyn Fn(AgentApprovalDecision, &mut App)>;
pub type AcpApprovalDecisionHandler = Rc<dyn Fn(bool, &mut App)>;

pub fn acp_approval_card(
    palette: ThemePalette,
    agent: String,
    request: nyaterm_core::ai::external_agents::AcpPermissionView,
    on_decision: AcpApprovalDecisionHandler,
) -> impl IntoElement {
    let deny = on_decision.clone();
    let actions = div()
        .flex()
        .flex_wrap()
        .gap_2()
        .child(
            div().debug_selector(|| "acp-approval-deny".into()).child(
                NyaButton::new(format!("acp-deny-{}", request.id), t!("ai.mcp.deny"))
                    .small()
                    .on_click(move |_, _, cx| deny(false, cx)),
            ),
        )
        .child(
            div().debug_selector(|| "acp-approval-once".into()).child(
                NyaButton::new(format!("acp-allow-{}", request.id), t!("ai.mcp.allowOnce"))
                    .small()
                    .variant(NyaButtonVariant::Primary)
                    .disabled(!request.allow_once)
                    .on_click(move |_, _, cx| on_decision(true, cx)),
            ),
        );
    let (card_bg, card_border, _) = palette.tinted_surface(palette.warning, 0.08);
    div()
        .id(format!("acp-approval-{}", request.id))
        .debug_selector(|| "acp-approval".into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(gpui::px(nyaterm_ui::tokens::RADIUS_POPOVER))
        .border_1()
        .border_color(rgb(card_border))
        .bg(rgb(card_bg))
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .child(
            div()
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.warning))
                .child(t!("ai.acp.permissionTitle", agent = agent)),
        )
        .child(request.title)
        .child(div().whitespace_normal().child(request.details))
        .child(
            div()
                .text_color(rgb(palette.text_muted))
                .child(t!("ai.acp.permissionHint")),
        )
        .child(actions)
}

pub fn native_approval_card(
    palette: ThemePalette,
    request: ApprovalView,
    target: Option<AnyElement>,
    content: AnyElement,
    on_decision: ApprovalDecisionHandler,
) -> impl IntoElement {
    let capability = match request.capability.as_str() {
        tool::TERMINAL_EXECUTE => t!("ai.terminalCommand"),
        tool::SFTP_READ_TEXT => t!("ai.activityReadFile"),
        tool::SFTP_LIST => t!("ai.activityListFiles"),
        tool::SFTP_STAT => t!("ai.activityFileInfo"),
        tool::SESSION_GET => t!("ai.activitySession"),
        _ => request.capability.clone().into(),
    };
    let accent = if request.destructive {
        palette.danger
    } else {
        palette.warning
    };
    let (card_bg, card_border, _) = palette.tinted_surface(accent, 0.08);
    let mut card = div()
        .id(format!("ai-native-approval-{}", request.request_id))
        .debug_selector(|| "ai-native-approval".into())
        .w_full()
        .min_w_0()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(gpui::px(nyaterm_ui::tokens::RADIUS_POPOVER))
        .border_1()
        .border_color(rgb(card_border))
        .bg(rgb(card_bg))
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .child(
            div()
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(accent))
                .child(t!("ai.harness.approvalTitle")),
        )
        .child(div().child(format!("{}: {}", t!("ai.mcp.capability"), capability)))
        .when_some(request.has_target.then_some(()), |card, _target| {
            // The target is optional at the presentation boundary. A stale
            // approval snapshot can outlive its target projection while the
            // request is being reconciled, so keep the card renderable instead
            // of panicking on the UI thread.
            if let Some(target) = target {
                card.child(div().child(target))
            } else {
                card
            }
        });
    if request.has_command {
        card = card.child(
            div()
                .debug_selector(|| "ai-native-approval-command".into())
                .w_full()
                .min_w_0()
                .font_family(gpui_code_font_family())
                .child(content),
        );
    } else {
        card = card.child(div().min_w_0().child(content));
    }
    let risk = match request.risk_level.as_str() {
        "low" => t!("ai.riskLow"),
        "medium" => t!("ai.riskMedium"),
        "high" => t!("ai.riskHigh"),
        "critical" => t!("ai.riskCritical"),
        _ => request.risk_level.clone().into(),
    };
    card = card
        .child(div().child(format!("{}: {risk}", t!("ai.mcp.risk"))))
        .when(request.destructive, |card| {
            card.child(
                div()
                    .text_color(rgb(palette.danger))
                    .child(t!("ai.mcp.destructiveWarning")),
            )
        });
    let mut actions = div().flex().flex_wrap().items_center().gap_2();
    let mut choices = vec![
        (
            "deny",
            t!("ai.mcp.deny"),
            AgentApprovalDecision::Deny,
            NyaButtonVariant::Secondary,
        ),
        (
            "once",
            t!("ai.mcp.allowOnce"),
            AgentApprovalDecision::AllowOnce,
            NyaButtonVariant::Primary,
        ),
    ];
    if request.allow_session {
        choices.push((
            "run",
            t!("ai.harness.allowRun"),
            AgentApprovalDecision::AllowSession,
            NyaButtonVariant::Secondary,
        ));
    }
    for (key, label, decision, variant) in choices {
        let on_decision = on_decision.clone();
        actions = actions.child(
            div()
                .debug_selector(move || format!("ai-native-approval-{key}"))
                .child(
                    NyaButton::new(
                        format!("ai-native-approval-{key}-{}", request.request_id),
                        label,
                    )
                    .small()
                    .variant(variant)
                    .when(key == "run", |button| {
                        button.tooltip(t!("ai.harness.allowRunDescription"))
                    })
                    .on_click(move |_, _, cx| on_decision(decision, cx)),
                ),
        );
    }
    card.child(actions)
}
