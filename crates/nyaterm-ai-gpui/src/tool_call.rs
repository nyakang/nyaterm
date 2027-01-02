//! One visual frame for every tool call: agent steps, terminal commands, and
//! command cards share the border, padding, and status color.

use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Div, IntoElement, RenderOnce, SharedString,
    Transformation, Window, div, prelude::*, px, rgb, svg, turns,
};
use nyaterm_core::ai::RiskLevel;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use crate::presentation::AiAgentStepView;
use crate::presentation::AiCommandPhase;
use nyaterm_ui::chat::running_indicator;
use nyaterm_ui::notification::{NyaNotificationKind, NyaNotificationWindowExt as _};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaIconButton, NyaMenuAnchor, NyaMenuItem,
    ThemePalette,
};

pub const COMMAND_PREVIEW_LINES: usize = 6;
const COMMAND_LINE_HEIGHT: gpui::Rems = nyaterm_ui::typography::UI_CAPTION_LINE;

/// Chrome title for a terminal tool call, e.g. `Terminal · production-ssh`.
pub fn tool_call_title(target: &str) -> String {
    let kind = t!("ai.terminalCommand");
    if target.trim().is_empty() {
        kind.to_string()
    } else {
        format!("{kind} · {}", target.trim())
    }
}

/// What a tool call looks like, independent of where its data came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiToolCallView {
    pub phase: AiCommandPhase,
}

impl AiToolCallView {
    pub fn from_phase(phase: AiCommandPhase) -> Self {
        Self { phase }
    }

    pub fn from_step(step: &AiAgentStepView) -> Self {
        Self {
            phase: AiCommandPhase::from_step(step),
        }
    }

    pub fn status_color(self, palette: ThemePalette) -> u32 {
        match self.phase {
            AiCommandPhase::NeedsApproval => palette.warning,
            AiCommandPhase::Failed => palette.danger,
            AiCommandPhase::Running | AiCommandPhase::Preparing => palette.link,
            AiCommandPhase::Completed => palette.success,
            _ => palette.text_muted,
        }
    }

    /// An approval is a decision, so its frame is the only one that is tinted.
    fn border_color(self, palette: ThemePalette) -> u32 {
        if self.phase == AiCommandPhase::NeedsApproval {
            palette.warning
        } else {
            palette.border
        }
    }

    pub fn frame(self, palette: ThemePalette) -> Div {
        self.apply_frame(div(), palette)
    }

    pub fn apply_frame<E: Styled>(self, element: E, palette: ThemePalette) -> E {
        element
            .min_w_0()
            .w_full()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(self.border_color(palette)))
            .bg(rgb(palette.surface))
            .p_2()
    }
}

/// The target and selectable payload follow this header as caller-owned slots.
pub struct ToolCallHeader {
    pub id: String,
    pub title: SharedString,
    pub icon: &'static str,
    pub phase: AiCommandPhase,
    pub risk: Option<RiskLevel>,
    /// Commands retain an explicit unrated badge; unrelated tools omit risk.
    pub show_risk: bool,
    pub palette: ThemePalette,
}

pub fn tool_call_header(view: ToolCallHeader) -> AnyElement {
    let palette = view.palette;
    let color = AiToolCallView::from_phase(view.phase).status_color(palette);
    let status_selector = format!("{}-status", view.id);
    let risk_selector = format!("{}-risk", view.id);
    let mut title = div()
        // Leave room for the icon and badge before moving status to another line.
        .min_w(px(120.))
        .flex_1()
        .flex()
        .items_center()
        .gap_2()
        .child(
            svg()
                .path(view.icon)
                .size(px(14.))
                .flex_none()
                .text_color(rgb(palette.text_muted)),
        )
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .line_height(gpui::rems(1.1875))
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(view.title),
        );
    if view.show_risk {
        let (label, color) = match view.risk {
            Some(RiskLevel::Low) => (t!("ai.riskLow"), palette.success),
            Some(RiskLevel::Medium) => (t!("ai.riskMedium"), palette.warning),
            Some(RiskLevel::High) => (t!("ai.riskHigh"), palette.danger),
            Some(RiskLevel::Critical) => (t!("ai.riskCritical"), palette.danger),
            None => (t!("ai.riskUnrated"), palette.text_muted),
        };
        title = title.child(
            div()
                .debug_selector(move || risk_selector.clone())
                .flex_none()
                .px_1()
                .rounded(radius::SMALL)
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .line_height(gpui::rems(1.))
                .text_color(rgb(color))
                .bg(rgb(color).opacity(0.12))
                .child(label),
        );
    }
    let status_icon = if matches!(
        view.phase,
        AiCommandPhase::Preparing | AiCommandPhase::Running
    ) {
        let selector = view
            .id
            .strip_prefix("ai-command-header-")
            .map(|id| {
                if view.phase == AiCommandPhase::Running {
                    format!("ai-running-{id}")
                } else {
                    format!("ai-preparing-{id}")
                }
            })
            .unwrap_or_else(|| format!("{}-running", view.id));
        div()
            .debug_selector(move || selector.clone())
            .flex_none()
            .child(running_indicator(
                format!("{}-running", view.id),
                rgb(color),
            ))
            .into_any_element()
    } else {
        svg()
            .path(match view.phase {
                AiCommandPhase::Completed | AiCommandPhase::Observed => "icons/check.svg",
                AiCommandPhase::Failed
                | AiCommandPhase::Rejected
                | AiCommandPhase::NeedsApproval => "icons/warning.svg",
                AiCommandPhase::Cancelled => "icons/close.svg",
                _ => "icons/info.svg",
            })
            .size(px(12.))
            .flex_none()
            .text_color(rgb(color))
            .into_any_element()
    };
    div()
        .debug_selector(move || view.id.clone())
        .min_w_0()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(title)
        .child(
            div()
                .debug_selector(move || status_selector.clone())
                .min_w_0()
                .max_w_full()
                .ml_auto()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .line_height(gpui::rems(1.))
                .text_color(rgb(color))
                .child(status_icon)
                .child(div().min_w_0().child(t!(view.phase.label_key()))),
        )
        .into_any_element()
}

/// The full text remains owned by the caller even when the preview is clipped.
pub fn command_surface(palette: ThemePalette, expanded: bool) -> Div {
    div()
        .min_w_0()
        .w_full()
        .rounded(radius::SMALL)
        .px_2()
        .py_1()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .line_height(COMMAND_LINE_HEIGHT)
        .text_color(rgb(palette.text))
        .bg(rgb(palette.input_surface()))
        .when(!expanded, |surface| {
            // py_1 reserves a quarter rem on each side.
            surface
                .max_h(gpui::rems(
                    COMMAND_LINE_HEIGHT.0 * COMMAND_PREVIEW_LINES as f32 + 0.5,
                ))
                .overflow_hidden()
        })
}

/// A small excerpt is sufficient for the collapsed row; full output is never copied here.
pub fn output_excerpt(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut characters = line.chars();
    let mut excerpt: String = characters.by_ref().take(160).collect();
    if characters.next().is_some() {
        excerpt.push('…');
    }
    Some(excerpt)
}

pub fn output_disclosure(
    id: String,
    output: &str,
    open: bool,
    palette: ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selector = id.clone();
    let content_selector = format!("{id}-content");
    let summary_selector = format!("{id}-summary");
    let label = t!("ai.executionOutput");
    let content = div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .line_height(gpui::rems(1.0625))
        .text_color(rgb(palette.text_muted))
        .child(
            svg()
                .path("icons/menu/caret.svg")
                .size(px(10.))
                .flex_none()
                .text_color(rgb(palette.text_muted))
                .with_transformation(Transformation::rotate(turns(if open { 0.25 } else { 0. }))),
        )
        .child(div().flex_none().child(label.clone()))
        .when_some(
            (!open).then(|| output_excerpt(output)).flatten(),
            |row, summary| {
                row.child(
                    div()
                        .debug_selector(move || summary_selector.clone())
                        .min_w_0()
                        .flex_1()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .overflow_hidden()
                        .text_color(rgb(palette.text_dimmed))
                        .child(summary),
                )
            },
        );
    div()
        .debug_selector(move || selector.clone())
        .min_w_0()
        .w_full()
        .child(
            div()
                .debug_selector(move || content_selector.clone())
                .min_w_0()
                .w_full()
                .child(
                    NyaButton::new(id, label)
                        .small()
                        .compact()
                        .full_width()
                        .height(px(20.))
                        .variant(NyaButtonVariant::Ghost)
                        .label_left()
                        .rich_label(content)
                        .on_click(on_click),
                ),
        )
        .into_any_element()
}

/// A reserved action footprint revealed by its tool card or keyboard focus.
#[derive(IntoElement)]
pub struct HoverActions {
    pub id: SharedString,
    pub group: SharedString,
    /// Keeps actions visible while a caller-owned popup is open.
    pub reveal: bool,
    pub content: AnyElement,
}

impl RenderOnce for HoverActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            })
            .read(cx)
            .clone();
        let focused = window.last_input_was_keyboard() && focus_handle.contains_focused(window, cx);
        div()
            .id(self.id)
            .track_focus(&focus_handle)
            .min_w_0()
            .when(!self.reveal && !focused, |actions| actions.opacity(0.))
            .group_hover(self.group, |style| style.opacity(1.))
            .child(self.content)
    }
}

/// Clipboard and menu chrome only; desktop supplies authorized menu actions.
#[derive(IntoElement)]
pub struct ToolCallActions {
    pub id: String,
    pub group: SharedString,
    pub palette: ThemePalette,
    pub copy_text: String,
    pub menu_items: Vec<NyaMenuItem>,
}

impl RenderOnce for ToolCallActions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let menu_open = window.use_keyed_state(
            SharedString::from(format!("ai-command-menu-open-{}", self.id)),
            cx,
            |_, _| false,
        );
        let reveal = *menu_open.read(cx);
        let copy_selector = format!("ai-command-copy-{}", self.id);
        let more_selector = format!("ai-command-more-{}", self.id);
        let mut actions = div()
            .min_w_0()
            .w_full()
            .h(px(24.))
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .child(
                div()
                    .debug_selector({
                        let selector = copy_selector.clone();
                        move || selector.clone()
                    })
                    .child(
                        NyaIconButton::new(copy_selector, "icons/copy.svg")
                            .size(px(20.))
                            .icon_size(px(12.))
                            .color(rgb(self.palette.text_muted))
                            .tooltip(t!("ai.copyCommand"))
                            .on_click(move |_, window, cx| {
                                cx.write_clipboard(
                                    gpui::ClipboardKind::Standard,
                                    ClipboardItem::new_string(self.copy_text.clone()),
                                );
                                window.notify_operation(
                                    "copy-ai-command",
                                    NyaNotificationKind::Success,
                                    t!("common.copied").to_string(),
                                    cx,
                                );
                            }),
                    ),
            );
        if !self.menu_items.is_empty() {
            actions = actions.child(
                div()
                    .debug_selector({
                        let selector = more_selector.clone();
                        move || selector.clone()
                    })
                    .child(
                        NyaDropdownMenu::new(more_selector)
                            .icon("icons/session/more.svg")
                            .icon_size(px(12.))
                            .tooltip(t!("common.more"))
                            .anchor(NyaMenuAnchor::TopRight)
                            .items(self.menu_items)
                            .on_open_change(move |open, window, cx| {
                                menu_open.update(cx, |state, _| *state = *open);
                                window.refresh();
                            }),
                    ),
            );
        }
        HoverActions {
            id: format!("ai-command-actions-{}", self.id).into(),
            group: self.group,
            reveal,
            content: actions.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AiToolCallView, output_excerpt};
    use crate::presentation::AiCommandPhase;
    use nyaterm_ui::theme_palette;

    #[test]
    fn tool_call_title_joins_the_kind_and_target() {
        // The shared catalog is initialized on a worker because its generated
        // initializer exceeds the default test-thread stack.
        nyaterm_i18n::preload().expect("catalog");
        let kind = super::tool_call_title("");
        let titled = super::tool_call_title("production-ssh");
        assert_eq!(titled, format!("{kind} · production-ssh"));
        assert_eq!(super::tool_call_title("  "), kind);
    }

    #[test]
    fn only_an_approval_tints_the_tool_call_frame() {
        let palette = theme_palette("github-dark");
        let approval = AiToolCallView::from_phase(AiCommandPhase::NeedsApproval);
        let running = AiToolCallView::from_phase(AiCommandPhase::Running);
        assert_eq!(approval.border_color(palette), palette.warning);
        assert_eq!(running.border_color(palette), palette.border);
        assert_eq!(running.status_color(palette), palette.link);
        assert_eq!(
            AiToolCallView::from_phase(AiCommandPhase::Failed).status_color(palette),
            palette.danger
        );
    }

    #[test]
    fn collapsed_output_uses_the_first_nonempty_line_without_repeating_the_body() {
        assert_eq!(
            output_excerpt(" \n\t\n  first result  \nsecond result"),
            Some("first result".into())
        );
        assert_eq!(output_excerpt(" \n\t\r\n"), None);
    }

    #[test]
    fn collapsed_output_bounds_unicode_without_losing_the_last_complete_character() {
        assert_eq!(output_excerpt(&"😀".repeat(160)), Some("😀".repeat(160)));
        assert_eq!(
            output_excerpt(&"😀".repeat(161)),
            Some(format!("{}…", "😀".repeat(160)))
        );
    }
}
