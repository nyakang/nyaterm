use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_ai_gpui::messages::secondary;
use nyaterm_ai_gpui::tool_call::{
    AiToolCallView, ToolCallActions, ToolCallHeader, command_surface, output_disclosure,
    tool_call_header,
};
use nyaterm_core::ai::AiCommandCard;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaMenuItem};

use crate::features::ai::panel::components::ai_command_target_label;
use crate::features::ai::panel::messages::disclosure;
use crate::features::ai::panel::texts::TextOwner;
use crate::features::ai::panel::transcript::AiTranscriptRow;
use crate::features::ai::panel::{AiPanel, AiPanelSnapshot};
use crate::features::ai::presentation::AiCommandPhase;
use crate::features::shell::gpui_code_font_family;

impl AiPanel {
    pub(in crate::features::ai::panel) fn ai_command_card_view(
        &self,
        snapshot: &AiPanelSnapshot,
        card: AiCommandCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_command_card(snapshot, card, false, cx)
    }

    pub(in crate::features::ai::panel) fn ai_execution_command_view(
        &self,
        snapshot: &AiPanelSnapshot,
        card: AiCommandCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_command_card(snapshot, card, true, cx)
    }

    fn render_command_card(
        &self,
        snapshot: &AiPanelSnapshot,
        card: AiCommandCard,
        activity: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = snapshot.chrome.palette;
        let phase = snapshot.command_phase(&card);
        let key = card.id.clone();
        let owner = TextOwner::Command(key.clone());
        let group = format!("ai-tool-hover-{key}");
        let tool = AiToolCallView::from_phase(phase);
        let color = tool.status_color(palette);
        let script_open =
            phase.offers_approval() || snapshot.expanded_command_scripts.contains(&key);
        let long_command = script_open || self.command_preview_overflows(&owner, cx);
        let details_open = snapshot.expanded_command_details.contains(&key);
        let mut block = tool
            .frame(palette)
            .id(format!("ai-command-card-{key}"))
            .debug_selector({
                let key = key.clone();
                move || format!("ai-command-{key}")
            })
            .group(group.clone())
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .line_height(gpui::rems(1.125))
            .text_color(rgb(palette.text))
            .child(tool_call_header(ToolCallHeader {
                id: format!("ai-command-header-{key}"),
                title: t!("ai.terminalCommand").into(),
                icon: "icons/conn/terminal.svg",
                phase,
                risk: card.risk_level.clone(),
                show_risk: true,
                palette,
            }));
        if !ai_command_target_label(&card).is_empty() {
            block = block.child(
                div()
                    .min_w_0()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(self.selectable_text(owner.clone(), "target-label", false, cx)),
            );
        }
        if phase.offers_approval() {
            block = block.child(
                div()
                    .text_color(rgb(palette.warning))
                    .child(self.selectable_text(owner.clone(), "risk-reason", false, cx)),
            );
        }
        if long_command && !phase.offers_approval() {
            let id = key.clone();
            block = block.child(disclosure(
                format!("ai-command-script-{key}"),
                if script_open {
                    t!("ai.collapseCommand")
                } else {
                    t!("ai.expandCommand")
                },
                script_open,
                cx.listener(move |panel, _, _, cx| {
                    if !script_open {
                        let anchor = panel.transcript_rows.iter().position(|row| match row {
                            AiTranscriptRow::Command { id: card_id, .. }
                            | AiTranscriptRow::PendingCommand { id: card_id, .. } => card_id == &id,
                            AiTranscriptRow::ActivityMessage { index, .. }
                            | AiTranscriptRow::Message { index, .. }
                            | AiTranscriptRow::FinalMessage { index, .. } => {
                                panel.panel().is_some_and(|snapshot| {
                                    snapshot.messages[*index]
                                        .command_cards
                                        .iter()
                                        .any(|card| card.id == id)
                                })
                            }
                            _ => false,
                        });
                        if let Some(index) = anchor {
                            panel
                                .transcript_scroll
                                .update(cx, |scroll, cx| scroll.scroll_to_item(index, cx));
                        }
                    }
                    let id = id.clone();
                    panel.with_app(cx, move |app, cx| {
                        app.ai.toggle_command_script(id);
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                }),
            ));
        }
        block = block.child(
            command_surface(palette, script_open)
                .debug_selector({
                    let key = key.clone();
                    move || format!("ai-command-body-{key}")
                })
                .font_family(gpui_code_font_family())
                .child(self.selectable_command_text(owner.clone(), script_open, cx)),
        );
        let linked = snapshot.command_step(&key);
        if let Some(presentation) = linked {
            let step = &presentation.step;
            if matches!(
                phase,
                AiCommandPhase::Failed | AiCommandPhase::Rejected | AiCommandPhase::Cancelled
            ) && step
                .observation
                .as_deref()
                .is_none_or(|output| output.trim().is_empty())
                && !step.detail.trim().is_empty()
            {
                block = block.child(div().text_color(rgb(color)).child(self.selectable_text(
                    owner.clone(),
                    "detail",
                    false,
                    cx,
                )));
            }
            if step.exit_code.is_some_and(|code| code != 0) {
                block = block.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(self.selectable_text(owner.clone(), "exit-code", false, cx)),
                );
            }
        }
        let mut menu_items = Vec::new();
        if phase.offers_reuse() {
            let id = key.clone();
            menu_items.push(
                NyaMenuItem::action(t!("ai.insertCommand")).on_click(cx.listener(
                    move |panel, _, _, cx| {
                        let id = id.clone();
                        panel.with_app(cx, move |app, cx| app.insert_ai_command_card_by_id(id, cx));
                    },
                )),
            );
            let id = key.clone();
            menu_items.push(
                NyaMenuItem::action(t!("ai.saveCommand")).on_click(cx.listener(
                    move |panel, _, _, cx| {
                        let id = id.clone();
                        panel.with_app(cx, move |app, cx| app.save_ai_command_card_by_id(id, cx));
                    },
                )),
            );
        }
        let id = key.clone();
        menu_items.push(
            NyaMenuItem::action(t!("ai.commandDetails"))
                .checked(details_open)
                .on_click(cx.listener(move |panel, _, _, cx| {
                    let id = id.clone();
                    panel.with_app(cx, move |app, cx| {
                        app.ai.toggle_command_details(id);
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                })),
        );
        let mut footer = div().min_w_0().w_full().flex().items_center().gap_1();
        if let Some(presentation) = linked
            && let Some(output) = presentation
                .step
                .observation
                .as_deref()
                .filter(|output| !output.trim().is_empty())
        {
            let index = presentation.step.step_index;
            footer = footer.child(div().min_w_0().flex_1().child(output_disclosure(
                format!("ai-command-output-{key}"),
                output,
                presentation.output_open,
                palette,
                cx.listener(move |panel, _, _, cx| {
                    panel.with_app(cx, move |app, cx| {
                        app.toggle_ai_agent_output_expanded(index, cx)
                    });
                }),
            )));
        } else {
            footer = footer.child(div().flex_1());
        }
        footer = footer.child(div().flex_none().child(ToolCallActions {
            id: key.clone(),
            group: group.into(),
            palette,
            copy_text: card.command.clone(),
            menu_items,
        }));
        block = block.child(footer);
        if let Some(presentation) = linked
            && presentation.output_open
            && presentation
                .step
                .observation
                .as_deref()
                .is_some_and(|output| !output.trim().is_empty())
        {
            block = block.child(
                command_surface(palette, true)
                    .debug_selector({
                        let key = key.clone();
                        move || format!("ai-command-output-body-{key}")
                    })
                    .font_family(gpui_code_font_family())
                    .child(self.selectable_text(owner.clone(), "output", false, cx)),
            );
        }
        if details_open {
            let mut details = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .line_height(gpui::rems(1.0))
                .text_color(rgb(palette.text_muted));
            for purpose in [
                "explanation",
                "target-session",
                "host",
                "risk-reason",
                "expected-effect",
                "rollback",
            ] {
                if (purpose == "risk-reason" && phase.offers_approval())
                    || (purpose == "explanation" && activity)
                {
                    continue;
                }
                details = details.child(self.selectable_text(owner.clone(), purpose, false, cx));
            }
            block = block.child(details);
        }
        let mut decisions = div().flex().flex_wrap().items_center().gap_1();
        if phase.offers_approval() || phase.offers_run() {
            let id = key.clone();
            decisions = decisions.child(
                div()
                    .debug_selector({
                        let key = key.clone();
                        move || format!("ai-command-run-{key}")
                    })
                    .child(
                        NyaButton::new(
                            format!("ai-command-run-{key}"),
                            if phase.offers_approval() {
                                t!("ai.approveCommand")
                            } else {
                                t!("ai.runCommand")
                            },
                        )
                        .small()
                        .variant(NyaButtonVariant::Primary)
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            let id = id.clone();
                            panel
                                .with_app(cx, move |app, cx| app.run_ai_command_card_by_id(id, cx));
                        })),
                    ),
            );
        }
        if phase.offers_approval() {
            let id = key.clone();
            decisions = decisions.child(secondary(
                format!("ai-command-reject-{key}"),
                t!("ai.rejectCommand"),
                NyaButtonVariant::Secondary,
                cx.listener(move |panel, _, _, cx| {
                    let id = id.clone();
                    panel.with_app(cx, move |app, cx| {
                        app.reject_ai_agent_command_card_by_id(id, cx)
                    });
                }),
            ));
        }
        if phase.offers_approval() || phase.offers_run() {
            block = block.child(decisions);
        }
        let mut row = div()
            .debug_selector(move || format!("ai-tool-call-{key}"))
            .min_w_0()
            .w_full()
            .flex()
            .flex_col()
            .gap_2();
        if let Some(presentation) = linked
            && self.step_has_thought(snapshot, &presentation.step)
        {
            let index = presentation.step.step_index;
            row = row.child(disclosure(
                format!("ai-command-thought-{}", card.id),
                t!("ai.thoughtProcess"),
                presentation.thought_open,
                cx.listener(move |panel, _, _, cx| {
                    panel.with_app(cx, move |app, cx| {
                        app.toggle_ai_agent_thought_expanded(index, cx)
                    });
                }),
            ));
            if presentation.thought_open {
                row = row.child(
                    div()
                        .pl_2()
                        .border_l_1()
                        .border_color(rgb(palette.border))
                        .child(self.selectable_text(owner, "thought", false, cx)),
                );
            }
        }
        row.child(block).into_any_element()
    }
}
