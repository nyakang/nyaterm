//! Stateless presentation helpers. Applications supply labels and actions.
pub mod actions;
mod fitted_menu;
pub mod forms;
pub use fitted_menu::FittedMenuRows;
use fitted_menu::{ICON_SLOT, ITEM_GAP, ITEM_ICON, ITEM_TEXT};
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, SharedString, TextOverflow, Window, div,
    prelude::*, px, rems, rgb, rgba, svg,
};

use crate::sizing::UiMetrics;
use crate::theme::ThemePalette;
use crate::typography::{UI_CAPTION_REMS, UI_MICRO_REMS, UI_WEIGHT_ACTIVE, UI_WEIGHT_HEADING};

/// Tauri EmptyWorkspaceState row: action label (primary) + shortcut key chips.
pub fn shortcut_action(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    shortcut: impl Into<String>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    shortcut_action_body(palette, label.into(), shortcut.into()).on_click(on_click)
}

#[inline(never)]
fn shortcut_action_body(
    palette: ThemePalette,
    label: SharedString,
    shortcut: String,
) -> gpui::Stateful<gpui::Div> {
    // Tauri EmptyWorkspaceState: primary label left, Kbd chips right with "+" separators.
    let parts: Vec<String> = shortcut
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    let mut keys = div().flex().flex_wrap().items_center().gap_1();
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            keys = keys.child(
                div()
                    .text_size(UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child("+"),
            );
        }
        keys = keys.child(
            div()
                .h(rems(1.5))
                .min_w(rems(1.75))
                .px_1p5()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_b_2()
                .border_color(rgba(palette.card_border_rgba()))
                .bg(rgb(palette.surface_elevated))
                .text_size(UI_CAPTION_REMS)
                .font_weight(UI_WEIGHT_ACTIVE)
                .text_color(rgb(palette.text))
                .child(part),
        );
    }

    // Tauri: grid-cols-[max-content_auto] gap-x-4 gap-y-3; label primary, kbd chips right.
    div()
        .id(SharedString::from(format!("empty-action-{label}")))
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .w_full()
        .max_w(rems(30.))
        .cursor_pointer()
        .child(
            div()
                .min_w(px(160.))
                .text_sm()
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.primary))
                .hover(|this| this.text_color(rgb(palette.text)))
                .child(label),
        )
        .child(keys)
}

pub fn action_button(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let detail: SharedString = detail.into();
    action_button_enabled(palette, id, label, detail, true, on_click)
}

pub fn action_button_enabled(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    action_button_body(palette, id.into(), label.into(), detail.into(), enabled)
        .when(enabled, |this| this.on_click(on_click))
}

// Keep the element tree and its unwind paths shared across callback types,
// including when ThinLTO optimizes callers in other crates.
#[inline(never)]
fn action_button_body(
    palette: ThemePalette,
    id: String,
    label: SharedString,
    detail: SharedString,
    enabled: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .min_h(px(46.))
        .rounded(px(crate::tokens::RADIUS_CONTROL))
        .border_1()
        .border_color(rgba(palette.card_border_rgba()))
        .bg(rgb(palette.surface))
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .opacity(if enabled { 1.0 } else { 0.45 })
        .when(enabled, |this| {
            this.cursor_pointer().hover(|this| {
                this.bg(rgb(palette.hover))
                    .border_color(rgb(palette.primary))
            })
        })
        .child(
            div()
                .text_xs()
                .font_weight(UI_WEIGHT_HEADING)
                .text_color(if enabled {
                    rgb(palette.text)
                } else {
                    rgb(palette.text_dimmed)
                })
                .child(label),
        )
        .child(
            div()
                .text_size(UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(detail),
        )
}

/// Linear completion progress bar (`0.0..=1.0`) for downloads and tasks.
pub fn progress_bar(palette: ThemePalette, ratio: f64) -> impl IntoElement {
    let clamped = ratio.clamp(0., 1.) as f32;
    styled_progress_bar(palette, ratio, completion_progress_color(palette, clamped))
}

/// Resource utilization meter (`0.0..=1.0`) with warning and critical load thresholds.
pub fn resource_progress_bar(palette: ThemePalette, ratio: f64) -> impl IntoElement {
    let clamped = ratio.clamp(0., 1.) as f32;
    styled_progress_bar(palette, ratio, resource_progress_color(palette, clamped))
}

fn completion_progress_color(palette: ThemePalette, _ratio: f32) -> u32 {
    palette.primary
}

fn resource_progress_color(palette: ThemePalette, ratio: f32) -> u32 {
    if ratio >= 0.9_f32 {
        0xfb7185
    } else if ratio >= 0.7_f32 {
        palette.warning
    } else {
        palette.primary
    }
}

fn styled_progress_bar(palette: ThemePalette, ratio: f64, fill: u32) -> gpui::Div {
    let ratio = ratio.clamp(0., 1.) as f32;
    div()
        .h(px(5.))
        .w_full()
        .overflow_hidden()
        .rounded_sm()
        .bg(rgb(palette.border))
        .child(
            div()
                .h(px(5.))
                .w(gpui::relative(ratio))
                .rounded_sm()
                .bg(rgb(fill)),
        )
}

pub fn menu_item(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<String>,
    icon_path: Option<&'static str>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_item_with_shortcut_inner(palette, id, label, None, icon_path, enabled, on_click)
}

pub fn menu_item_single_line(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<String>,
    icon_path: Option<&'static str>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_item_body(
        palette,
        id.into(),
        label.into().into(),
        None,
        icon_path,
        enabled,
        true,
    )
    .when(enabled, |this| this.on_click(on_click))
}

pub fn menu_item_with_shortcut(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<String>,
    shortcut: impl Into<String>,
    icon_path: Option<&'static str>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_item_with_shortcut_inner(
        palette,
        id,
        label,
        Some(shortcut.into()),
        icon_path,
        enabled,
        on_click,
    )
}

fn menu_item_with_shortcut_inner(
    palette: ThemePalette,
    id: impl Into<String>,
    label: impl Into<String>,
    shortcut: Option<String>,
    icon_path: Option<&'static str>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_item_body(
        palette,
        id.into(),
        label.into().into(),
        shortcut,
        icon_path,
        enabled,
        false,
    )
    .when(enabled, |this| this.on_click(on_click))
}

// This tree is identical for every action; only callback binding is generic.
#[inline(never)]
fn menu_item_body(
    palette: ThemePalette,
    id: String,
    label: SharedString,
    shortcut: Option<String>,
    icon_path: Option<&'static str>,
    enabled: bool,
    single_line: bool,
) -> gpui::Stateful<gpui::Div> {
    let text_color = rgb(palette.text);
    let icon_color = rgb(palette.text_muted);
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .min_h(FittedMenuRows::ROW_HEIGHT)
        .py_0p5()
        .flex_none()
        .px(ITEM_GAP)
        .flex()
        .items_center()
        .gap(ITEM_GAP)
        .rounded(px(5.))
        .text_size(ITEM_TEXT)
        .text_color(text_color)
        .opacity(if enabled { 1. } else { 0.5 })
        .when(enabled, |this| {
            this.cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
        })
        .when_some(icon_path, |this, icon_path| {
            this.child(
                div()
                    .w(ICON_SLOT)
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(svg().size(ITEM_ICON).path(icon_path).text_color(icon_color)),
            )
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .when(single_line || shortcut.is_some(), |label| label.truncate())
                .child(label),
        )
        .when_some(shortcut, |this, shortcut| {
            this.child(
                div()
                    .flex_none()
                    .pl_1()
                    .whitespace_nowrap()
                    .text_size(UI_CAPTION_REMS)
                    .text_color(icon_color)
                    .child(shortcut),
            )
        })
}

pub fn menu_separator(palette: ThemePalette) -> impl IntoElement {
    div()
        .h(px(1.))
        .flex_none()
        .my(FittedMenuRows::PADDING)
        .bg(rgba(palette.divider_border_rgba()))
}

/// Subtle vertical separator between logical button groups inside dense toolbars.
pub fn toolbar_divider(palette: ThemePalette) -> impl IntoElement {
    div()
        .w(px(1.))
        .h(px(14.))
        .mx(px(3.))
        .flex_none()
        .rounded_full()
        .bg(rgba(palette.divider_border_rgba()))
}

/// Consistent count badge used in sidebar category rows, connection groups, and headers.
pub fn count_pill(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    selected: bool,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let host = palette.modern_island_surface();
    div()
        .flex_none()
        .rounded(px(crate::tokens::RADIUS_CHIP))
        .px(px(6.))
        .py(px(1.5))
        .bg(if selected {
            rgba(palette.selection_bg_rgba())
        } else {
            rgba((palette.surface_elevated << 8) | if palette.is_dark() { 0xb8 } else { 0xcc })
        })
        .text_size(UI_MICRO_REMS)
        .line_height(gpui::rems(0.875))
        .font_weight(if selected {
            UI_WEIGHT_ACTIVE
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(if selected {
            palette.selection_foreground(host)
        } else {
            palette.text_muted
        }))
        .child(label)
}

/// Structured empty state with a soft icon medallion, title, optional subtitle,
/// and optional call-to-action control.
pub fn empty_state_view(
    palette: ThemePalette,
    icon_path: &'static str,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    action: Option<AnyElement>,
) -> impl IntoElement {
    empty_state_view_body(palette, icon_path, title.into(), description, action)
}

#[inline(never)]
fn empty_state_view_body(
    palette: ThemePalette,
    icon_path: &'static str,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<AnyElement>,
) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .px_4()
        .py_6()
        .text_center()
        .child(
            div()
                .size(px(36.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(rgba(palette.divider_border_rgba()))
                .bg(rgba(
                    (palette.surface_elevated << 8) | if palette.is_dark() { 0x99 } else { 0xb8 },
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .size(px(17.))
                        .flex_none()
                        .path(icon_path)
                        .text_color(rgb(palette.text_muted)),
                ),
        )
        .child(
            div()
                .text_size(crate::typography::UI_COMPACT_REMS)
                .font_weight(UI_WEIGHT_ACTIVE)
                .line_height(crate::typography::UI_COMPACT_LINE)
                .text_color(rgb(palette.text_muted))
                .child(title),
        )
        .when_some(description, |this, description| {
            this.child(
                div()
                    .max_w(px(260.))
                    .text_size(UI_CAPTION_REMS)
                    .line_height(crate::typography::UI_CAPTION_LINE)
                    .text_color(rgb(palette.text_dimmed))
                    .child(description),
            )
        })
        .when_some(action, |this, action| {
            this.child(div().pt_1().child(action))
        })
}

/// Compact panel-header control. Disabled controls retain their click handler
/// but suppress the supplied action, matching the panel's event routing.
pub fn panel_header_icon_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    icon_color: Option<u32>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    panel_header_icon_button_with_metrics(
        palette,
        id,
        icon_path,
        tooltip,
        icon_color,
        enabled,
        UiMetrics::default(),
        on_click,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn panel_header_icon_button_with_metrics(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    icon_color: Option<u32>,
    enabled: bool,
    metrics: UiMetrics,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    panel_header_icon_button_body(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
        icon_color,
        enabled,
        metrics,
    )
    .on_click(move |event, window, cx| {
        if enabled {
            on_click(event, window, cx);
        }
    })
}

#[inline(never)]
fn panel_header_icon_button_body(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: String,
    icon_color: Option<u32>,
    enabled: bool,
    metrics: UiMetrics,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .size(px(metrics.panel_action_size()))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(rgb(if enabled {
            icon_color.unwrap_or(palette.text_muted)
        } else {
            palette.text_dimmed
        }))
        .when(enabled, |this| {
            this.cursor_pointer().hover(|this| {
                this.bg(rgb(palette.surface_elevated))
                    .text_color(rgb(palette.text))
            })
        })
        .when(!enabled, |this| this.opacity(0.45))
        .when(!tooltip.is_empty(), |this| {
            this.tooltip(move |window, cx| {
                crate::NyaTooltip::new(tooltip.clone()).build(window, cx)
            })
        })
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path(icon_path)
                .text_color(rgb(if enabled {
                    icon_color.unwrap_or(palette.text_muted)
                } else {
                    palette.text_dimmed
                })),
        )
}

pub fn panel_header_with_actions(
    title: impl Into<SharedString>,
    meta: impl Into<SharedString>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
) -> impl IntoElement {
    panel_header_with_actions_with_metrics(
        title,
        meta,
        palette,
        background,
        actions,
        UiMetrics::default(),
    )
}

pub fn panel_header_with_actions_with_metrics(
    title: impl Into<SharedString>,
    meta: impl Into<SharedString>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
) -> impl IntoElement {
    let meta = meta.into();
    panel_header_with_meta_element(
        title.into(),
        (!meta.is_empty()).then(|| meta.into_any_element()),
        palette,
        background,
        actions,
        metrics,
    )
}

/// A panel may update its own count independently of the workspace.
#[inline(never)]
pub fn panel_header_with_meta_element(
    title: SharedString,
    meta: Option<AnyElement>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
) -> gpui::Div {
    panel_header_with_meta_styled(title, meta, palette, background, actions, metrics, false)
}

/// Calm sentence-case panel header variant for the Modern framed layout.
#[inline(never)]
pub fn panel_header_with_meta_modern(
    title: SharedString,
    meta: Option<AnyElement>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
) -> gpui::Div {
    panel_header_with_meta_styled(title, meta, palette, background, actions, metrics, true)
}

#[inline(never)]
fn panel_header_with_meta_styled(
    title: SharedString,
    meta: Option<AnyElement>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
    modern: bool,
) -> gpui::Div {
    let heading = div()
        .min_w_0()
        .flex_1()
        .overflow_hidden()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(UI_CAPTION_REMS)
                .font_weight(if modern {
                    FontWeight::MEDIUM
                } else {
                    UI_WEIGHT_HEADING
                })
                .text_color(rgb(if modern {
                    palette.text
                } else {
                    palette.text_muted
                }))
                .child(if modern {
                    title
                } else {
                    SharedString::from(title.to_uppercase())
                }),
        )
        .when_some(meta, |this, meta| {
            this.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .opacity(0.85)
                    .child(meta),
            )
        });
    panel_header_shell(
        heading.into_any_element(),
        palette,
        background,
        actions,
        metrics,
        modern,
    )
}
pub fn conversation_panel_header_with_actions(
    title: impl Into<SharedString>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
) -> impl IntoElement {
    conversation_panel_header_with_actions_with_metrics(
        title,
        palette,
        background,
        actions,
        UiMetrics::default(),
    )
}

pub fn conversation_panel_header_with_actions_with_metrics(
    title: impl Into<SharedString>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
) -> impl IntoElement {
    conversation_panel_header_with_actions_body(
        title.into(),
        palette,
        background,
        actions,
        metrics,
        false,
    )
}

pub fn conversation_panel_header_with_actions_modern(
    title: impl Into<SharedString>,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
) -> impl IntoElement {
    conversation_panel_header_with_actions_body(
        title.into(),
        palette,
        background,
        actions,
        metrics,
        true,
    )
}

// Share the visual tree and unwind paths across input types.
#[inline(never)]
fn conversation_panel_header_with_actions_body(
    title: SharedString,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
    modern: bool,
) -> gpui::Div {
    let heading = div()
        .debug_selector(|| "ai-conversation-title".into())
        .min_w_0()
        .flex_1()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_overflow(TextOverflow::Truncate("…".into()))
        .text_size(UI_CAPTION_REMS)
        .font_weight(if modern {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(if modern {
            palette.text
        } else {
            palette.text_muted
        }))
        .child(title);
    panel_header_shell(
        heading.into_any_element(),
        palette,
        background,
        actions,
        metrics,
        modern,
    )
    // Keep the conversation actions and floating close control on one row at 160px.
    .px(px(8.))
    .gap_x(px(4.))
}
#[inline(never)]
fn panel_header_shell(
    heading: AnyElement,
    palette: ThemePalette,
    background: gpui::Rgba,
    actions: Option<AnyElement>,
    metrics: UiMetrics,
    modern: bool,
) -> gpui::Div {
    // Keep controls in flow; narrow panels may need another row for actions.
    div()
        .min_h(px(metrics.panel_header_height()))
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(metrics.panel_padding()))
        .px(px(metrics.panel_padding()))
        .py(px(3.))
        .when(!modern, |this| {
            this.border_b_1().border_color(rgb(palette.border))
        })
        .bg(background)
        .child(heading)
        .when_some(actions, |this, actions| {
            this.child(
                div()
                    .flex_none()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(actions),
            )
        })
}

pub fn number_input_box_from_state(
    id: SharedString,
    palette: crate::ThemePalette,
    field: Entity<NyaNumberInputState>,
) -> impl IntoElement {
    number_input_box_from_state_with_metrics(id, palette, field, UiMetrics::default())
}

pub fn number_input_box_from_state_with_metrics(
    id: SharedString,
    palette: crate::ThemePalette,
    field: Entity<NyaNumberInputState>,
    metrics: UiMetrics,
) -> impl IntoElement {
    div()
        .id(id)
        // The form or toolbar owns the width, just as for text inputs and selects.
        .w_full()
        .h(px(metrics.form_control_height()))
        .min_w_0()
        .flex()
        .items_center()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_xs()
                .text_color(rgb(palette.text))
                .child(NyaNumberInput::new(&field).metrics(metrics)),
        )
}

pub fn format_file_size(size: Option<u64>) -> String {
    let Some(size) = size else {
        return String::new();
    };
    if size >= 1024 * 1024 {
        format!("{:.1} MiB", size as f64 / 1024. / 1024.)
    } else if size >= 1024 {
        format!("{:.1} KiB", size as f64 / 1024.)
    } else {
        format!("{size} B")
    }
}

pub fn gpui_code_font_family() -> &'static str {
    if cfg!(target_os = "windows") {
        "Consolas"
    } else {
        "JetBrains Mono"
    }
}

pub fn compact_id(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.chars().count() <= 12 {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed.chars().take(8).collect();
        let suffix: String = trimmed
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("{prefix}..{suffix}")
    }
}

use crate::{NyaNumberInput, NyaNumberInputState};
use gpui::Entity;

#[cfg(test)]
mod tests {
    use super::{
        action_button_enabled, completion_progress_color, menu_item, menu_item_with_shortcut,
        menu_separator, panel_header_icon_button, progress_bar, resource_progress_bar,
        resource_progress_color,
    };
    use crate::theme::theme_palette;
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn completion_and_resource_progress_colors_follow_distinct_semantics() {
        let palette = theme_palette("github-dark");
        for ratio in [0.0, 0.69, 0.70, 0.89, 0.90, 1.0] {
            assert_eq!(completion_progress_color(palette, ratio), palette.primary);
        }
        assert_eq!(resource_progress_color(palette, 0.0), palette.primary);
        assert_eq!(resource_progress_color(palette, 0.69), palette.primary);
        assert_eq!(resource_progress_color(palette, 0.70), palette.warning);
        assert_eq!(resource_progress_color(palette, 0.89), palette.warning);
        assert_eq!(resource_progress_color(palette, 0.90), 0xfb7185);
        assert_eq!(resource_progress_color(palette, 1.0), 0xfb7185);
    }

    struct MenuFixture(Rc<Cell<usize>>);
    impl Render for MenuFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = theme_palette("github-dark");
            let mut menu = div().w(px(200.)).flex().flex_col();
            for (id, enabled, icon) in [
                ("enabled", true, Some("icons/copy.svg")),
                ("disabled", false, None),
            ] {
                let clicks = self.0.clone();
                menu = menu.child(menu_item(palette, id, id, icon, enabled, move |_, _, _| {
                    clicks.set(clicks.get() + 1)
                }));
            }
            let shortcut_clicks = self.0.clone();
            menu.child(menu_item_with_shortcut(
                palette,
                "shortcut",
                "Shortcut",
                "Ctrl+Shift+Alt+F11",
                None,
                true,
                move |_, _, _| shortcut_clicks.set(shortcut_clicks.get() + 1),
            ))
            .child(menu_separator(palette))
            .child(progress_bar(palette, 0.95))
            .child(resource_progress_bar(palette, 0.95))
        }
    }

    #[gpui::test]
    fn menu_ids_height_and_disabled_clicks_remain_stable(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let (_, ref mut vcx) = cx.add_window_view(|_, _| MenuFixture(clicks.clone()));
        vcx.run_until_parked();
        for (id, expected_clicks) in [("enabled", 1), ("disabled", 1), ("shortcut", 2)] {
            let bounds = vcx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.height, px(30.));
            vcx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected_clicks);
        }
    }

    struct ButtonFixture(Rc<Cell<usize>>);

    impl Render for ButtonFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = theme_palette("github-dark");
            let mut buttons = div().w(px(200.)).flex().flex_col();
            for (id, enabled) in [("action-enabled", true), ("action-disabled", false)] {
                let clicks = self.0.clone();
                buttons = buttons.child(div().debug_selector(move || id.into()).child(
                    action_button_enabled(
                        palette,
                        id,
                        "Action",
                        "Detail",
                        enabled,
                        move |_, _, _| clicks.set(clicks.get() + 1),
                    ),
                ));
            }
            for (id, enabled, color, tooltip) in [
                ("icon-enabled", true, None, "Action"),
                ("icon-colored", true, Some(palette.primary), ""),
                ("icon-disabled", false, Some(palette.primary), "Unavailable"),
            ] {
                let clicks = self.0.clone();
                buttons = buttons.child(panel_header_icon_button(
                    palette,
                    id,
                    "icons/copy.svg",
                    tooltip,
                    color,
                    enabled,
                    move |_, _, _| clicks.set(clicks.get() + 1),
                ));
            }
            buttons
        }
    }

    #[gpui::test]
    fn action_and_header_buttons_preserve_geometry_and_disabled_actions(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::apply_component_theme(
                theme_palette("github-dark"),
                gpui::font("Segoe UI"),
                px(16.),
                cx,
            );
        });
        let clicks = Rc::new(Cell::new(0));
        let (_, ref mut vcx) = cx.add_window_view(|_, _| ButtonFixture(clicks.clone()));
        vcx.run_until_parked();
        for (id, expected_clicks) in [("action-enabled", 1), ("action-disabled", 1)] {
            let bounds = vcx.debug_bounds(id).unwrap();
            assert!(bounds.size.height >= px(46.));
            vcx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected_clicks);
        }
        for (id, expected_clicks) in [
            ("icon-enabled", 2),
            ("icon-colored", 3),
            ("icon-disabled", 3),
        ] {
            let bounds = vcx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.width, px(28.));
            assert_eq!(bounds.size.height, px(28.));
            vcx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected_clicks);
        }
    }
}

#[cfg(test)]
mod shared_shortcut_tests {
    use crate::presentation::shortcut_action;
    use crate::theme::theme_palette;
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use std::cell::Cell;
    use std::rc::Rc;

    struct ShortcutsFixture(Rc<Cell<usize>>);
    impl Render for ShortcutsFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().w(px(480.)).flex().flex_col();
            for (id, shortcut) in [
                ("shortcut-keys", "Ctrl + + Shift + T"),
                ("shortcut-empty", ""),
            ] {
                let clicks = self.0.clone();
                root = root.child(
                    shortcut_action(
                        theme_palette("github-dark"),
                        id,
                        shortcut,
                        move |_, _, _| clicks.set(clicks.get() + 1),
                    )
                    .debug_selector(move || id.into()),
                );
            }
            root
        }
    }

    #[gpui::test]
    fn shortcuts_accept_empty_and_spaced_key_sequences_and_keep_actions(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let (_, ref mut cx) = cx.add_window_view(|_, _| ShortcutsFixture(clicks.clone()));
        cx.run_until_parked();
        for (id, expected) in [("shortcut-keys", 1), ("shortcut-empty", 2)] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.width, px(480.));
            assert!(bounds.size.height > px(0.));
            cx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected);
        }
    }
}
