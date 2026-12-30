use crate::presentation::{AiAgentStepKind, AiAgentStepView};
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, IntoElement, RenderOnce, SharedString, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard};
use nyaterm_i18n::t;
use nyaterm_ui::chat::{NyaDisclosure, NyaShimmerText, running_indicator};
use nyaterm_ui::notification::{NyaNotificationKind, NyaNotificationWindowExt as _};
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaIconButton, ThemePalette};
pub fn disclosure(
    id: String,
    label: impl Into<SharedString>,
    open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selector = id.clone();
    let content_selector = format!("{id}-content");
    div()
        .debug_selector(move || selector.clone())
        .flex()
        .justify_start()
        .items_center()
        .child(
            div()
                .flex_none()
                .debug_selector(move || content_selector.clone())
                .child(NyaDisclosure::new(id, label, open).on_click(on_click)),
        )
        .into_any_element()
}

pub fn secondary(
    id: String,
    label: impl Into<SharedString>,
    variant: NyaButtonVariant,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selector = id.clone();
    div()
        .debug_selector(move || selector.clone())
        .child(
            NyaButton::new(id, label)
                .small()
                .compact()
                .height(px(24.))
                .variant(variant)
                .on_click(on_click),
        )
        .into_any_element()
}

pub fn message_footer(
    action: Option<AnyElement>,
    id: &str,
    text: &str,
    timestamp: Option<String>,
    palette: ThemePalette,
) -> AnyElement {
    MessageFooter {
        action,
        id: id.into(),
        text: text.into(),
        timestamp,
        palette,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct MessageFooter {
    action: Option<AnyElement>,
    id: String,
    text: String,
    timestamp: Option<String>,
    palette: ThemePalette,
}

impl RenderOnce for MessageFooter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let footer_id = SharedString::from(format!("ai-message-footer-{}", self.id));
        let focus_handle = window
            .use_keyed_state(footer_id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let focused = window.last_input_was_keyboard() && focus_handle.contains_focused(window, cx);
        div()
            .id(footer_id)
            .track_focus(&focus_handle)
            // Reserve the footer's space and keep keyboard copy reachable while hidden.
            .when(!focused, |row| row.opacity(0.))
            .group_hover(format!("ai-message-hover-{}", self.id), |style| {
                style.opacity(1.)
            })
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .when_some(self.timestamp, |row, timestamp| {
                row.child(
                    div()
                        .relative()
                        // A glyph's optical center sits above its line-box center,
                        // so nudge it down to meet the icon's middle.
                        .top(px(2.))
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        // Match the 20px copy button height so the glyphs share
                        // its vertical center instead of hanging near the top.
                        .line_height(gpui::rems(1.25))
                        // Main text at reduced alpha: a middle step between the
                        // theme's muted and dimmed tiers that follows the theme.
                        .text_color(rgb(self.palette.text).opacity(0.8))
                        .child(timestamp),
                )
            })
            .child(copy_message_button(&self.id, &self.text, self.palette))
            .children(self.action)
    }
}

pub fn copy_message_button(id: &str, text: &str, palette: ThemePalette) -> AnyElement {
    let content = text.to_string();
    let selector = format!("ai-copy-{id}");
    div()
        .debug_selector(move || selector.clone())
        .child(
            NyaIconButton::new(format!("ai-copy-{id}"), "icons/copy.svg")
                .icon_size(px(12.))
                .size(px(20.))
                .color(rgb(palette.text).opacity(0.8))
                .tooltip(t!("ai.copy"))
                .on_click(move |_, window, cx| {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        ClipboardItem::new_string(content.clone()),
                    );
                    window.notify_operation(
                        "copy-ai-message",
                        NyaNotificationKind::Success,
                        t!("common.copied").to_string(),
                        cx,
                    );
                }),
        )
        .into_any_element()
}

pub fn thinking_indicator(id: &str, label: impl Into<SharedString>) -> AnyElement {
    let selector = format!("ai-thinking-{id}");
    div()
        .debug_selector({
            let selector = selector.clone();
            move || selector.clone()
        })
        .child(
            NyaShimmerText::new(label)
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .line_height(gpui::rems(1.0625))
                .id(selector)
                .duration(std::time::Duration::from_secs(2)),
        )
        .into_any_element()
}

/// Bounded, Unicode-safe text for previews; the original payload remains expandable.
pub fn text_preview(text: &str, lines: usize, characters: usize) -> String {
    let content = text.trim_end();
    let mut preview = String::new();
    let mut used_characters = 0usize;
    let mut truncated = false;

    'lines: for (line_index, line) in content.lines().enumerate() {
        if line_index >= lines {
            truncated = true;
            break;
        }
        if line_index > 0 {
            if used_characters >= characters {
                truncated = true;
                break;
            }
            preview.push('\n');
            used_characters += 1;
        }
        for character in line.chars() {
            if used_characters >= characters {
                truncated = true;
                break 'lines;
            }
            preview.push(character);
            used_characters += 1;
        }
    }

    if truncated {
        preview.push('…');
    }
    preview
}

pub fn command_heading(card: &AiCommandCard) -> String {
    let title = card.title.trim();
    if !matches!(title, "" | "Agent Command") {
        return text_preview(title, 1, 80);
    }
    let explanation = card.explanation.trim();
    if explanation.is_empty() {
        return t!("ai.terminalCommand").to_string();
    }
    let clause = explanation
        .split(['\n', '，', '。', ',', ';', '；'])
        .next()
        .unwrap_or(explanation);
    text_preview(clause, 1, 80)
}

pub fn step_heading(step: &AiAgentStepView) -> String {
    match step.kind {
        AiAgentStepKind::Planning => t!("ai.thinking").to_string(),
        AiAgentStepKind::ToolProgress => {
            let name = tool_step_name(step);
            let key = match name {
                "get_environment" => "ai.activityEnvironment",
                "session_get" => "ai.activitySession",
                "terminal_execute" | "execute_command" => "ai.terminalCommand",
                "terminal_recent_output" => "ai.activityTerminalOutput",
                "sftp_list" => "ai.activityListFiles",
                "sftp_stat" => "ai.activityFileInfo",
                "sftp_read_text" => "ai.activityReadFile",
                "tool_output_read" => "ai.activityToolOutput",
                "request_user_input" => "ai.harness.waitingForUser",
                "update_plan" => "ai.harness.plan",
                _ if !internal_tool_label(name) => return text_preview(name, 1, 80),
                _ if step.status == AiAgentStepStatus::Tool => "ai.preparingNextCommand",
                _ => "ai.workingOnStep",
            };
            t!(key).to_string()
        }
        _ => text_preview(&step.title, 1, 80),
    }
}

fn tool_step_name(step: &AiAgentStepView) -> &str {
    let title = step.title.trim();
    title.strip_prefix("Tool ").unwrap_or(title).trim()
}

fn internal_tool_label(name: &str) -> bool {
    // These labels originate in orchestration, never in the reasoning payload.
    matches!(
        name,
        "" | "tool" | "result" | "Auto Execute" | "Needs Approval" | "Waiting for user"
    )
}

pub fn agent_identity_header(palette: ThemePalette, name: &str, agent_mode: bool) -> gpui::Div {
    let title = if agent_mode {
        format!("{name} {}", t!("ai.modeAgent"))
    } else {
        name.to_string()
    };
    div()
        .debug_selector(|| "ai-agent-turn".to_string())
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(title),
        )
}

pub fn agent_turn_header(
    palette: ThemePalette,
    name: &str,
    agent_mode: bool,
    live: bool,
) -> AnyElement {
    let status = if live {
        t!("ai.activity.running")
    } else {
        t!("ai.activity.completed")
    };
    agent_identity_header(palette, name, agent_mode)
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if live {
                    palette.link
                } else {
                    palette.text_muted
                }))
                .child(status),
        )
        .into_any_element()
}

/// Prepared content slots keep selectable-text entities and transcript caches with the caller.
pub struct MessageBubble {
    pub id: String,
    pub palette: ThemePalette,
    pub is_user: bool,
    pub activity: bool,
    pub show_thought: bool,
    pub thought_open: bool,
    pub thinking: Option<SharedString>,
    pub header: Option<AnyElement>,
    pub thought: Option<AnyElement>,
    pub answer: Option<AnyElement>,
    pub details: Vec<AnyElement>,
    pub footer_action: Option<AnyElement>,
    pub copy_text: Option<String>,
    pub timestamp: Option<String>,
}

pub fn show_message_answer(
    message: &nyaterm_core::ai::AiMessage,
    display: &str,
    reasoning_only: bool,
) -> bool {
    // Suppress only exact native-call explanation duplicates; persisted text is untouched.
    let duplicate = message.role != nyaterm_core::ai::AiMessageRole::User
        && !message.command_cards.is_empty()
        && message.command_cards.iter().all(|card| {
            !card.explanation.trim().is_empty() && card.explanation.trim() == display.trim()
        });
    !reasoning_only && !display.is_empty() && !duplicate
}

/// One source per visible thought block, shared by rendering and text selection order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityThoughtPart {
    Reasoning,
    Narration,
    CommandExplanation(String),
}

pub fn activity_thought_parts(
    message: &nyaterm_core::ai::AiMessage,
    display: &str,
    reasoning: Option<&str>,
    reasoning_only: bool,
) -> Vec<ActivityThoughtPart> {
    let mut parts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(reasoning) = reasoning.filter(|text| !text.trim().is_empty()) {
        seen.insert(reasoning.trim());
        parts.push(ActivityThoughtPart::Reasoning);
    }
    if !reasoning_only {
        if !display.trim().is_empty() && seen.insert(display.trim()) {
            parts.push(ActivityThoughtPart::Narration);
        }
        let mut cards = std::collections::HashSet::new();
        for card in &message.command_cards {
            if cards.insert(card.id.as_str())
                && !card.explanation.trim().is_empty()
                && seen.insert(card.explanation.trim())
            {
                parts.push(ActivityThoughtPart::CommandExplanation(card.id.clone()));
            }
        }
    }
    parts
}

/// Internal phase updates and successful plan updates already have an activity summary.
pub fn show_activity_step(step: &AiAgentStepView) -> bool {
    if matches!(
        step.status,
        AiAgentStepStatus::Failed
            | AiAgentStepStatus::Rejected
            | AiAgentStepStatus::Cancelled
            | AiAgentStepStatus::NeedsApproval
    ) {
        return true;
    }
    if step.kind == AiAgentStepKind::Planning {
        return false;
    }
    if step.kind == AiAgentStepKind::ToolProgress {
        let name = tool_step_name(step);
        return name != "update_plan"
            && (!internal_tool_label(name)
                || [&step.command, &step.observation, &step.thought]
                    .into_iter()
                    .any(|text| text.as_deref().is_some_and(|text| !text.trim().is_empty())));
    }
    true
}

pub fn message_bubble(
    view: MessageBubble,
    on_toggle_thought: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = view.palette;
    let selector_id = view.id.clone();
    let hover_group = SharedString::from(format!("ai-message-hover-{}", view.id));
    let mut body = div()
        .id(SharedString::from(format!("ai-msg-{}", view.id)))
        .debug_selector(move || format!("ai-message-{selector_id}"))
        .min_w_0()
        .when(!view.is_user, |body| {
            body.w_full().group(hover_group.clone())
        })
        .flex()
        .flex_col()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .line_height(gpui::rems(1.25))
        .text_color(rgb(palette.text))
        .when(view.is_user, |body| {
            body.max_w(gpui::relative(0.85))
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.hover))
                .p_2()
        });
    if let Some(header) = view.header {
        body = body.child(header);
    }
    if view.show_thought {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(rgb(palette.text_muted))
                .when(view.activity && view.thinking.is_some(), |header| {
                    header.child(running_indicator(
                        format!("ai-thinking-{}", view.id),
                        rgb(palette.link),
                    ))
                })
                .child(disclosure(
                    format!("ai-thought-toggle-{}", view.id),
                    if view.activity {
                        view.thinking
                            .clone()
                            .unwrap_or_else(|| t!("ai.thoughtProcess").into())
                    } else {
                        t!("ai.thoughtProcess").into()
                    },
                    view.thought_open,
                    on_toggle_thought,
                ))
                .when_some(
                    view.thinking.clone().filter(|_| !view.activity),
                    |header, label| header.child(thinking_indicator(&view.id, label)),
                ),
        );
        if let Some(thought) = view.thought {
            body = body.child(
                div()
                    .min_w_0()
                    .w_full()
                    .when(view.activity, |body| {
                        body.pl_2().border_l_1().border_color(rgb(palette.border))
                    })
                    .text_color(rgb(palette.text_muted))
                    .child(thought),
            );
        }
    } else if !view.activity
        && let Some(label) = view.thinking
    {
        body = body.child(
            div()
                .text_color(rgb(palette.text_muted))
                .child(thinking_indicator(&view.id, label)),
        );
    }
    if let Some(answer) = view.answer {
        body = body.child(if view.is_user {
            answer
        } else {
            let id = view.id.clone();
            div()
                .debug_selector(move || format!("ai-answer-{id}"))
                .min_w_0()
                .w_full()
                .child(answer)
                .into_any_element()
        });
    }
    body = body.children(view.details);
    if view.is_user {
        // User bubbles add spacing beyond the transcript's ordinary row gap.
        let mut row = div()
            .group(hover_group)
            .w_full()
            .min_w_0()
            .pt(px(6.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .child(body);
        if let Some(text) = view.copy_text {
            row = row.child(message_footer(
                view.footer_action,
                &view.id,
                &text,
                view.timestamp,
                palette,
            ));
        }
        return row.into_any_element();
    }
    if let Some(text) = view.copy_text {
        body = body.child(message_footer(
            view.footer_action,
            &view.id,
            &text,
            view.timestamp,
            palette,
        ));
    }
    body.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        ActivityThoughtPart, activity_thought_parts, command_heading, show_activity_step,
        show_message_answer, step_heading, text_preview,
    };
    use crate::presentation::{AiAgentStepKind, AiAgentStepView};
    use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard, AiMessage, AiMessageRole};

    fn message() -> AiMessage {
        AiMessage {
            attachments: Vec::new(),
            id: "message".into(),
            session_id: "session".into(),
            role: AiMessageRole::Assistant,
            content: "Explanation".into(),
            created_at: String::new(),
            reasoning_content: None,
            command_cards: vec![AiCommandCard {
                id: "card".into(),
                title: "List".into(),
                command: "ls".into(),
                explanation: "Explanation".into(),
                risk_level: None,
                risk_reason: None,
                expected_effect: String::new(),
                rollback: None,
                category: None,
                references: vec![],
                target_terminal_session_id: None,
                target: None,
            }],
        }
    }

    #[test]
    fn exact_explanation_duplicates_are_hidden_without_changing_saved_content() {
        let message = message();
        let before = message.clone();
        assert!(!show_message_answer(&message, " Explanation ", false));
        assert!(show_message_answer(
            &message,
            "Explanation with additional details",
            false
        ));
        assert_eq!(message, before);
    }

    #[test]
    fn user_and_cardless_answers_stay_visible_but_reasoning_rows_never_repeat_them() {
        let mut message = message();
        message.role = AiMessageRole::User;
        assert!(show_message_answer(&message, "Explanation", false));
        message.role = AiMessageRole::Assistant;
        message.command_cards.clear();
        assert!(show_message_answer(&message, "Explanation", false));
        assert!(!show_message_answer(&message, "Explanation", true));
        assert!(!show_message_answer(&message, "", false));
    }

    #[test]
    fn thought_sources_deduplicate_explanations_without_changing_saved_messages() {
        let mut message = message();
        let duplicate = message.command_cards[0].clone();
        message.command_cards.push(duplicate);
        let original = message.clone();
        assert_eq!(
            activity_thought_parts(&message, " Explanation ", Some("Explanation\n"), false),
            vec![ActivityThoughtPart::Reasoning],
        );
        assert_eq!(
            activity_thought_parts(&message, "Additional context", Some("Reasoning"), false),
            vec![
                ActivityThoughtPart::Reasoning,
                ActivityThoughtPart::Narration,
                ActivityThoughtPart::CommandExplanation("card".into()),
            ],
        );
        assert_eq!(message, original);
    }

    #[test]
    fn final_reasoning_rows_never_repeat_the_answer_or_command_explanations() {
        let message = message();
        assert_eq!(
            activity_thought_parts(&message, "Final answer", Some("Reasoning"), true),
            vec![ActivityThoughtPart::Reasoning],
        );
        assert!(activity_thought_parts(&message, "Final answer", Some(" \n "), true).is_empty());
    }

    fn progress_step(title: &str) -> AiAgentStepView {
        AiAgentStepView {
            kind: AiAgentStepKind::ToolProgress,
            source_message_id: None,
            command_card_id: None,
            exit_code: None,
            step_index: 0,
            status: AiAgentStepStatus::Completed,
            title: title.into(),
            detail: String::new(),
            thought: None,
            command: None,
            observation: None,
        }
    }

    #[test]
    fn internal_progress_and_successful_plan_updates_do_not_add_activity_cards() {
        for title in [
            "Tool tool",
            "Tool result",
            "update_plan",
            "Tool update_plan",
        ] {
            assert!(!show_activity_step(&progress_step(title)), "{title}");
        }
        let mut planning = progress_step("Planning");
        planning.kind = AiAgentStepKind::Planning;
        planning.status = AiAgentStepStatus::Planning;
        assert!(!show_activity_step(&planning));

        let mut result = progress_step("Tool result");
        result.observation = Some("Read 5 files".into());
        assert!(
            show_activity_step(&result),
            "legacy results retain their payload"
        );
    }

    #[test]
    fn unfamiliar_agent_tools_keep_their_names_and_remain_visible() {
        for name in ["Search project files", "mcp__custom__inspect", "检查文件"] {
            let step = progress_step(&format!("Tool {name}"));
            assert!(show_activity_step(&step));
            assert_eq!(step_heading(&step), name);
        }
    }

    #[test]
    fn model_titles_are_bounded_without_corrupting_unicode() {
        let title = "界".repeat(100);
        assert_eq!(text_preview(&title, 1, 80), format!("{}…", "界".repeat(80)));
        let mut card = message().command_cards[0].clone();
        card.title = title;
        assert_eq!(command_heading(&card).chars().count(), 81);
        assert!(command_heading(&card).ends_with('…'));
    }

    #[test]
    fn multiline_step_titles_use_only_a_bounded_first_line() {
        let step = progress_step(&format!("{}\nsecond line", "x".repeat(100)));
        let heading = step_heading(&step);
        assert_eq!(heading.chars().count(), 81);
        assert!(heading.ends_with('…'));
    }

    #[test]
    fn failed_interrupted_and_pending_decisions_are_never_filtered_as_progress() {
        for status in [
            AiAgentStepStatus::Failed,
            AiAgentStepStatus::Rejected,
            AiAgentStepStatus::Cancelled,
            AiAgentStepStatus::NeedsApproval,
        ] {
            for kind in [AiAgentStepKind::Planning, AiAgentStepKind::ToolProgress] {
                let mut step = progress_step("update_plan");
                step.status = status;
                step.kind = kind;
                assert!(show_activity_step(&step));
            }
        }
    }
}
