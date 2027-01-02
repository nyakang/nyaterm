use crate::history::group_ai_sessions_by_date;
use gpui::{
    App, ClickEvent, FontWeight, IntoElement, MouseButton, RenderImage, Rgba, ScrollHandle,
    SharedString, Window, div, img, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::{
    AiAgentKind, AiModelConfigItem, AiProviderKind, AiSession, AiSessionScopeType, truncate_preview,
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaScrollable, NyaSearchInput, NyaTooltip, ThemePalette, small_button, svg_icon_button,
};
use std::{rc::Rc, sync::Arc};
#[derive(Clone, Copy)]
pub struct AiPanelChrome {
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub palette: ThemePalette,
    pub transparent_surface: Rgba,
    pub surface: Rgba,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

#[derive(Clone)]
pub struct AiModelChoice {
    pub model: AiModelConfigItem,
    pub provider_label: String,
    pub provider_kind: Option<AiProviderKind>,
    pub provider_icon: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
pub struct AiMentionCandidate {
    pub session_id: String,
    pub label: String,
    pub kind: String,
    pub selected: bool,
}

#[derive(Clone, Copy)]
pub enum ErrorAction {
    Analyze,
    Dismiss,
}
#[derive(Clone)]
pub enum ModelAction {
    ModelSettings,
    Model(usize, String),
}
#[derive(Clone)]
pub enum HistoryAction {
    ClearQuery,
    Open(String),
    Delete(String),
    ClearHistory,
    NewFromHistory,
}
pub type Handler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;
fn click<T: Clone + 'static>(
    handler: &Handler<T>,
    action: T,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<T> {
    let handler = handler.clone();
    move |_, window, cx| handler(action.clone(), window, cx)
}
pub struct AiHistoryPresentation<'a> {
    pub chrome: AiPanelChrome,
    pub history_sessions: &'a [AiSession],
    pub history_query: &'a str,
    pub history_pending: bool,
    pub history_actions_disabled: bool,
    pub history_error: Option<&'a str>,
    pub running: bool,
    pub history_running_ids: &'a [String],
    pub current_ai_session_id: &'a str,
    pub agent_choices: &'a [(AiAgentKind, String, bool)],
    pub owner_connection_id: Option<String>,
    pub owner_terminal_id: Option<String>,
    pub history_search_input: Option<&'a gpui::Entity<nyaterm_ui::NyaInputState>>,
    pub show_new: bool,
}
pub struct AiModelMenuPresentation<'a> {
    pub chrome: AiPanelChrome,
    pub no_models: bool,
    pub model_choices: &'a [AiModelChoice],
    pub discovery_index: usize,
    pub reasoning: Option<gpui::AnyElement>,
    pub picker_height: gpui::Pixels,
}
pub fn ai_detected_error_banner(
    palette: ThemePalette,
    session_label: String,
    handler: Handler<ErrorAction>,
) -> impl IntoElement {
    div()
        .flex_none()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.tinted_surface(palette.warning, 0.10).0))
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.status_on(
                            nyaterm_ui::visual::StatusTone::Warning,
                            palette.tinted_surface(palette.warning, 0.10).0,
                        )))
                        .child(t!("ai.errorDetected")),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(format!("session {}", session_label)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(small_button(
                    palette,
                    "ai-detected-error-analyze",
                    t!("ai.analyze"),
                    click(&handler, ErrorAction::Analyze),
                ))
                .child(small_button(
                    palette,
                    "ai-detected-error-close",
                    t!("common.close"),
                    click(&handler, ErrorAction::Dismiss),
                )),
        )
}

pub fn ai_quote_bar(
    palette: ThemePalette,
    quoted_text: String,
    handler: Handler<()>,
) -> impl IntoElement {
    div()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.link))
        .bg(rgb(palette.hover))
        .flex()
        .items_center()
        .gap_2()
        .overflow_hidden()
        .child(div().w(px(3.)).h(px(28.)).flex_none().bg(rgb(palette.link)))
        .child(
            div()
                .flex_none()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.link))
                .child(t!("ai.quote")),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .py_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .overflow_hidden()
                .child(truncate_preview(quoted_text.trim(), 140)),
        )
        .child(
            div()
                .id(SharedString::from("ai-quote-clear"))
                .size(px(20.))
                .mr_1()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SMALL)
                .text_color(rgb(palette.text_muted))
                .cursor_pointer()
                .hover(move |this| {
                    this.bg(rgb(palette.surface_elevated))
                        .text_color(rgb(palette.text))
                })
                .on_click(click(&handler, ()))
                .child(
                    svg()
                        .size(px(13.))
                        .path("icons/window/close.svg")
                        .text_color(rgb(palette.text_muted)),
                ),
        )
}

pub fn ai_mention_popover(
    chrome: AiPanelChrome,
    candidates: &[AiMentionCandidate],
    selected: usize,
    scroll: &ScrollHandle,
    handler: Handler<(usize, String)>,
) -> impl IntoElement {
    let palette = chrome.palette;
    let popover = div()
        .absolute()
        .bottom(gpui::relative(1.))
        .mb_1()
        .left_0()
        .right_0()
        .overflow_hidden()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(chrome.surface)
        .shadow_lg()
        .flex()
        .flex_col()
        .p_1();
    if candidates.is_empty() {
        return popover
            .child(
                div()
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.noSessions")),
            )
            .into_any_element();
    }
    let mut rows = div()
        .id("ai-mention-list")
        .max_h(px(192.))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .flex()
        .flex_col();
    for (index, candidate) in candidates.iter().enumerate() {
        let focused = index == selected;

        let note_id = candidate.session_id.clone();
        let candidate = candidate.clone();
        rows =
            rows.child(
                div()
                    .id(SharedString::from(format!(
                        "ai-mention-session-{}",
                        candidate.session_id
                    )))
                    .debug_selector(move || format!("ai-mention-row-{index}"))
                    .h(px(30.))
                    .flex_none()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::SMALL)
                    .bg(if focused || candidate.selected {
                        rgb(palette.hover)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(palette.hover)))
                    .on_click(click(&handler, (index, note_id)))
                    .child(div().size(px(7.)).rounded_full().flex_none().bg(
                        if candidate.selected {
                            rgb(palette.link)
                        } else {
                            rgb(palette.text_dimmed)
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(truncate_preview(&candidate.label, 34)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(candidate.kind),
                    ),
            );
    }
    popover
        .child(div().relative().child(rows).vertical_scrollbar(scroll))
        .into_any_element()
}

pub fn ai_model_selector(
    chrome: AiPanelChrome,
    model_label: String,
    handler: Handler<()>,
) -> impl IntoElement {
    let palette = chrome.palette;
    let control_height = chrome.metrics.text_height(28., 1);
    let muted = palette.muted_text_on(palette.input_surface());
    let content = div()
        .min_w_0()
        .max_w_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap_1()
        .child(div().min_w_0().truncate().child(model_label.clone()))
        .child(
            svg()
                .size(px(11.))
                .flex_none()
                .path("icons/chevron-down.svg")
                .text_color(rgb(muted)),
        );
    div().ml_auto().min_w_0().max_w(px(240.)).child(
        div()
            .debug_selector(|| "ai-model-control".to_string())
            .h(px(control_height))
            .min_w_0()
            .rounded(radius::CONTROL)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                nyaterm_ui::NyaButton::new("ai-model-selector", model_label.clone())
                    .metrics(chrome.metrics)
                    .variant(nyaterm_ui::NyaButtonVariant::Ghost)
                    .small()
                    .height(px(control_height))
                    .radius(px(6.))
                    .compact()
                    .cursor_pointer()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text))
                    .rich_label(content)
                    .tooltip(model_label.clone())
                    .on_click(click(&handler, ())),
            ),
    )
}

pub fn ai_model_menu(
    snapshot: AiModelMenuPresentation<'_>,
    selected_id: Option<String>,
    model_search_input: Option<gpui::AnyElement>,
    scroll: &ScrollHandle,
    on_outside: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    on_key: impl Fn(&gpui::KeyDownEvent, &mut Window, &mut App) + 'static,
    handler: Handler<ModelAction>,
) -> impl IntoElement {
    let palette = snapshot.chrome.palette;
    let mut menu = div()
        .id("ai-model-menu")
        .debug_selector(|| "ai-model-menu".to_string())
        .occlude()
        .w_full()
        .max_h(snapshot.picker_height)
        .overflow_hidden()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(snapshot.chrome.surface)
        .shadow_lg()
        .p_1()
        .flex()
        .flex_col()
        .on_mouse_down_out(on_outside)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    if snapshot.no_models {
        return menu
            .child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.noEnabledModels")),
            )
            .child(
                div()
                    .id(SharedString::from("ai-model-open-settings"))
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(radius::SMALL)
                    .cursor_pointer()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.link))
                    .hover(move |this| this.bg(rgb(palette.hover)))
                    .on_click(click(&handler, ModelAction::ModelSettings))
                    .child(t!("ai.models")),
            );
    }
    if let Some(model_search_input) = model_search_input {
        menu = menu.child(div().mb_1().on_key_down(on_key).child(model_search_input));
    }
    let show_reasoning = snapshot.reasoning.is_some();
    if let Some(reasoning) = snapshot.reasoning {
        menu = menu.child(reasoning);
    }
    let mut rows = div()
        .id(SharedString::from("ai-model-choice-list"))
        .min_h_0()
        .max_h((snapshot.picker_height - px(if show_reasoning { 76. } else { 48. })).max(px(28.)))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .flex()
        .flex_col()
        .child(ai_menu_heading(palette, t!("ai.models")));
    if snapshot.model_choices.is_empty() {
        rows = rows.child(
            div()
                .px_2()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("ai.noModelMatches")),
        );
    }
    for (index, choice) in snapshot.model_choices.iter().enumerate() {
        let model = choice.model.clone();
        let provider_label = choice.provider_label.clone();
        let model_id = model.id.clone();
        let is_selected = selected_id.as_deref() == Some(model.id.as_str());
        let choice_index = index;
        let focused = choice_index == snapshot.discovery_index;
        rows = rows.child(
            div()
                .id(SharedString::from(format!("ai-model-choice-{}", model.id)))
                .debug_selector({
                    let model_id = model.id.clone();
                    move || format!("ai-model-choice-{model_id}")
                })
                .h(px(34.))
                .flex_none()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::SMALL)
                .bg(if focused || is_selected {
                    rgb(palette.hover)
                } else {
                    rgba(0x00000000)
                })
                .cursor_pointer()
                .hover(move |this| this.bg(rgb(palette.hover)))
                .on_click(click(&handler, ModelAction::Model(choice_index, model_id)))
                .child(
                    div()
                        .size(px(14.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(palette.link))
                        .when(is_selected, |this| {
                            this.child(
                                svg()
                                    .size(px(13.))
                                    .path("icons/check.svg")
                                    .text_color(rgb(palette.link)),
                            )
                        }),
                )
                .child(ai_model_provider_badge(
                    palette,
                    choice.provider_kind.as_ref(),
                    choice.provider_icon.as_ref(),
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(truncate_preview(&model.name, 32)),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(120.))
                        .overflow_hidden()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(truncate_preview(&provider_label, 24)),
                ),
        );
    }
    menu.child(
        div()
            .relative()
            .min_h_0()
            .child(rows)
            .vertical_scrollbar(scroll),
    )
}

pub fn ai_empty_transcript(
    palette: ThemePalette,
    enabled: bool,
    has_model: bool,
    handler: Handler<()>,
) -> gpui::AnyElement {
    if !enabled {
        return div()
            .flex_1()
            .min_h(px(192.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .px_3()
            .child(
                svg()
                    .size(px(36.))
                    .path("icons/ai.svg")
                    .text_color(rgb(palette.text_muted)),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.goToSettingsToEnable")),
            )
            .into_any_element();
    }
    if !has_model {
        return div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_2()
            .gap_3()
            .text_center()
            .child(
                svg()
                    .size(px(36.))
                    .flex_none()
                    .path("icons/ai.svg")
                    .text_color(rgb(palette.link)),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(280.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                    .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                    .text_color(rgb(palette.text))
                    .child(t!("ai.setupTitle"))
                    .child(
                        div()
                            .debug_selector(|| "ai-setup-hint".to_string())
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .line_height(nyaterm_ui::typography::UI_COMPACT_LINE)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(palette.muted_text_on(palette.surface)))
                            .child(t!("ai.setupHint")),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "ai-setup-action".to_string())
                    .mt_1()
                    .child(
                        nyaterm_ui::NyaButton::new(
                            "ai-empty-open-settings-setup",
                            t!("ai.setupAction"),
                        )
                        .icon("icons/settings.svg")
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .form_control()
                        .cursor_pointer()
                        .on_click(click(&handler, ())),
                    ),
            )
            .overflow_y_scrollbar()
            .into_any_element();
    }
    div()
        .debug_selector(|| "ai-empty-transcript".to_string())
        .flex_1()
        .min_h(px(180.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .px_3()
        .child(
            svg()
                .size(px(40.))
                .path("icons/ai.svg")
                .text_color(rgb(palette.text_muted)),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("ai.empty")),
        )
        .into_any_element()
}

pub fn ai_background_execution_item(
    palette: ThemePalette,
    enabled: bool,
    handler: Handler<()>,
) -> impl IntoElement {
    div()
        .id(SharedString::from("ai-exec-background"))
        .px_3()
        .py_2()
        .flex()
        .items_start()
        .gap_2()
        .cursor_pointer()
        .hover(move |this| this.bg(rgb(palette.surface_elevated)))
        .on_click(click(&handler, ()))
        .child(
            div()
                .mt(px(1.))
                .size(px(14.))
                .rounded(radius::SMALL)
                .border_1()
                .border_color(if enabled {
                    rgb(palette.link)
                } else {
                    rgb(palette.border)
                })
                .bg(if enabled {
                    rgb(palette.link)
                } else {
                    rgb(palette.input)
                })
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(palette.bg))
                .when(enabled, |this| {
                    this.child(
                        svg()
                            .size(px(11.))
                            .path("icons/check.svg")
                            .text_color(rgb(palette.bg)),
                    )
                }),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_0()
                .child(
                    div()
                        .id("ai-background-execution-help")
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(t!("ai.backgroundAgentExecution"))
                        .child(
                            svg()
                                .size(px(12.))
                                .path("icons/menu/info.svg")
                                .text_color(rgb(palette.text_muted)),
                        )
                        .tooltip(|window, cx| {
                            NyaTooltip::new(t!("ai.backgroundAgentExecutionHelp")).build(window, cx)
                        }),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("ai.backgroundAgentExecutionDesc")),
                ),
        )
}

pub fn ai_history_popover(
    snapshot: AiHistoryPresentation<'_>,
    scroll: &ScrollHandle,
    on_key: impl Fn(&gpui::KeyDownEvent, &mut Window, &mut App) + 'static,
    on_outside: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    handler: Handler<HistoryAction>,
) -> impl IntoElement {
    let palette = snapshot.chrome.palette;
    let query = snapshot.history_query.trim().to_lowercase();
    let filtered: Vec<_> = snapshot
        .history_sessions
        .iter()
        .filter(|session| {
            query.is_empty()
                || session.title.to_lowercase().contains(&query)
                || session.id.to_lowercase().contains(&query)
        })
        .cloned()
        .collect();
    let total_count = snapshot.history_sessions.len();
    let filtered_count = filtered.len();
    let mut grouped = [
        (t!("ai.historyCurrentTerminal"), Vec::new()),
        (t!("ai.historySameConnection"), Vec::new()),
        (t!("ai.historyOtherSessions"), Vec::new()),
    ];
    for session in filtered {
        let group = if session.scope.r#type == AiSessionScopeType::Terminal
            && session.scope.target_id == snapshot.owner_terminal_id
            && snapshot.owner_terminal_id.is_some()
        {
            0
        } else if snapshot
            .owner_connection_id
            .as_ref()
            .is_some_and(|connection_id| {
                session.connection_id.as_ref() == Some(connection_id)
                    || session.scope.connection_ids.contains(connection_id)
            })
        {
            1
        } else {
            2
        };
        grouped[group].1.push(session);
    }
    let mut search_input = snapshot.history_search_input.map(|field| {
        NyaSearchInput::new("ai-history-search", field)
            .metrics(snapshot.chrome.metrics)
            .on_key_down(on_key)
    });
    if !snapshot.history_query.is_empty()
        && let Some(input) = search_input.take()
    {
        search_input = Some(
            input.trailing(
                div()
                    .id(SharedString::from("ai-history-search-clear"))
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::SMALL)
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(move |this| {
                        this.bg(rgb(palette.surface_elevated))
                            .text_color(rgb(palette.text))
                    })
                    .on_click(click(&handler, HistoryAction::ClearQuery))
                    .child(
                        svg()
                            .size(px(13.))
                            .path("icons/window/close.svg")
                            .text_color(rgb(palette.text_muted)),
                    ),
            ),
        );
    }

    let mut rows = div().flex().flex_col().gap_1().p_2();
    if filtered_count == 0 {
        rows = rows.child(
            div()
                .py_4()
                .text_center()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(if snapshot.history_pending {
                    t!("ai.historyLoading")
                } else if total_count == 0 {
                    t!("ai.noHistory")
                } else {
                    t!("ai.noHistoryMatches")
                }),
        );
    } else {
        for (group, sessions) in grouped {
            if sessions.is_empty() {
                continue;
            }
            rows = rows.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_dimmed))
                    .child(group),
            );
            for (date, date_sessions) in group_ai_sessions_by_date(&sessions) {
                rows = rows.child(
                    div()
                        .px_2()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(t!(date.label_key())),
                );
                for session in date_sessions {
                    let session_id = session.id.clone();
                    let delete_id = session.id.clone();
                    let active = snapshot.current_ai_session_id == session.id;
                    let occupied = snapshot
                        .history_running_ids
                        .iter()
                        .any(|id| id == &session.id);
                    let open_disabled = snapshot.history_pending || snapshot.running || occupied;
                    let delete_disabled = snapshot.history_pending || occupied;
                    rows = rows.child(
                        div()
                            .id(SharedString::from(format!("ai-session-{}", session.id)))
                            .debug_selector({
                                let id = session.id.clone();
                                move || format!("ai-history-session-{id}")
                            })
                            .min_h(px(snapshot.chrome.metrics.choose(32., 28.)))
                            .px_2()
                            .rounded(radius::CONTROL)
                            .flex()
                            .items_center()
                            .gap_1()
                            .bg(if active {
                                rgb(palette.hover)
                            } else {
                                rgba(0x00000000)
                            })
                            .hover(move |this| this.bg(rgb(palette.surface_elevated)))
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "ai-session-open-{}",
                                        session.id
                                    )))
                                    .min_w_0()
                                    .flex_1()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text))
                                    .overflow_hidden()
                                    .when(!open_disabled, |this| this.cursor_pointer())
                                    .when(open_disabled, |this| this.opacity(0.5))
                                    .child(truncate_preview(&session.title, 28))
                                    .on_click({
                                        let handler = handler.clone();
                                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                            if !open_disabled {
                                                handler(
                                                    HistoryAction::Open(session_id.clone()),
                                                    window,
                                                    cx,
                                                )
                                            }
                                        }
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(format!(
                                        "{}{}",
                                        agent_kind_label(
                                            &session.agent_kind,
                                            snapshot.agent_choices
                                        ),
                                        if occupied {
                                            t!("ai.historyInUse")
                                        } else if session.backend_metadata.as_ref().is_some_and(
                                            |metadata| metadata.external_binding.is_some()
                                        ) {
                                            t!("ai.historyResume")
                                        } else {
                                            "".into()
                                        }
                                    )),
                            )
                            .child(svg_icon_button(
                                format!("ai-session-delete-{}", session.id),
                                "icons/fe/delete.svg",
                                14.,
                                t!("common.delete").to_string(),
                                palette,
                                {
                                    let handler = handler.clone();
                                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                        if !delete_disabled {
                                            handler(
                                                HistoryAction::Delete(delete_id.clone()),
                                                window,
                                                cx,
                                            )
                                        }
                                    }
                                },
                            )),
                    );
                }
            }
        }
    }

    div()
        .id(SharedString::from("ai-history-popover"))
        .debug_selector(|| "ai-history-popover".to_string())
        .absolute()
        .top(px(4.))
        .left(px(8.))
        .right(px(8.))
        .h(px(if filtered_count == 0 { 156. } else { 352. }))
        .max_h(gpui::relative(0.95))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(snapshot.chrome.surface)
        .shadow_lg()
        .flex()
        .flex_col()
        .overflow_hidden()
        .occlude()
        .on_mouse_down_out(on_outside)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when_some(search_input, |this, search_input| {
            this.child(
                div()
                    .flex_none()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(search_input),
            )
        })
        .child(
            div()
                .h(px(32.))
                .flex_none()
                .px_2()
                .border_b_1()
                .border_color(rgb(palette.border))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.text))
                        .child(if snapshot.history_pending {
                            t!("ai.historyLoading")
                        } else {
                            t!("ai.history")
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from("ai-history-clear-all"))
                        .h(px(22.))
                        .px_2()
                        .rounded(radius::SMALL)
                        .flex()
                        .items_center()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(if snapshot.history_actions_disabled {
                            rgb(palette.border)
                        } else {
                            rgb(palette.text_muted)
                        })
                        .when(!snapshot.history_actions_disabled, |this| {
                            this.cursor_pointer().hover(move |this| {
                                this.bg(rgb(palette.surface_elevated))
                                    .text_color(rgb(palette.text))
                            })
                        })
                        .on_click(click(&handler, HistoryAction::ClearHistory))
                        .child(t!("ai.clearHistory")),
                ),
        )
        .when(snapshot.show_new, |this| {
            this.child(
                div().px_2().py_1().child(
                    nyaterm_ui::NyaButton::new("ai-new-from-history", t!("ai.acp.newFromHistory"))
                        .small()
                        .full_width()
                        .disabled(snapshot.running)
                        .on_click(click(&handler, HistoryAction::NewFromHistory)),
                ),
            )
        })
        .when_some(snapshot.history_error.as_ref(), |this, error| {
            this.child(
                div()
                    .flex_none()
                    .max_h(px(42.))
                    .overflow_hidden()
                    .px_2()
                    .py_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(format!("{}: {error}", t!("ai.historyLoadFailed"))),
            )
        })
        .child(
            div()
                .id(SharedString::from("ai-history-scroll"))
                .debug_selector(|| "ai-history-viewport".to_string())
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    div()
                        .id("ai-history-list")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(rows),
                )
                .vertical_scrollbar(scroll),
        )
}

fn agent_kind_label(kind: &AiAgentKind, choices: &[(AiAgentKind, String, bool)]) -> String {
    if let Some((_, name, _)) = choices
        .iter()
        .find(|(candidate, _, _)| nyaterm_core::ai::external_agents::same_agent(kind, candidate))
    {
        return name.clone();
    }
    match kind {
        AiAgentKind::Nyaterm => "NyaTerm",
        AiAgentKind::Acp(id) => return format!("ACP · {}", nyaterm_core::truncate_preview(id, 12)),
        AiAgentKind::Codex => "Codex",
        AiAgentKind::ClaudeCode => "Claude",
    }
    .into()
}

fn ai_menu_heading(palette: ThemePalette, label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .h(px(24.))
        .flex_none()
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_muted))
        .child(label.into())
}

fn ai_model_provider_badge(
    palette: ThemePalette,
    kind: Option<&AiProviderKind>,
    image: Option<&Arc<RenderImage>>,
) -> gpui::AnyElement {
    if let Some(image) = image {
        return img(image.clone())
            .size(px(16.))
            .flex_none()
            .rounded_full()
            .into_any_element();
    }
    let path = match kind {
        Some(AiProviderKind::Openai) => "icons/settings/openai.svg",
        Some(AiProviderKind::Anthropic) => "icons/settings/anthropic.svg",
        Some(AiProviderKind::Gemini) => "icons/settings/gemini.svg",
        Some(AiProviderKind::Deepseek) => "icons/settings/deepseek.svg",
        Some(AiProviderKind::Xai) => "icons/settings/xai.svg",
        Some(AiProviderKind::Zai) => "icons/settings/zai.svg",
        Some(AiProviderKind::Ollama) => "icons/settings/ollama.svg",
        Some(AiProviderKind::Mimo) => "icons/settings/mimo.svg",
        _ => "icons/settings/cloud.svg",
    };
    div()
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(kind == Some(&AiProviderKind::Cohere), |this| {
            this.text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.accent))
                .child("C")
        })
        .when(kind != Some(&AiProviderKind::Cohere), |this| {
            this.child(
                svg()
                    .size(px(14.))
                    .path(path)
                    .text_color(rgb(palette.accent)),
            )
        })
        .into_any_element()
}

pub fn execution_option(
    palette: ThemePalette,
    id: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    let title: SharedString = title.into();
    let detail: SharedString = detail.into();

    div()
        .id(SharedString::from(id))
        .debug_selector(move || id.to_string())
        .px_3()
        .py_2()
        .flex()
        .items_start()
        .gap_2()
        .cursor_pointer()
        .hover(move |this| this.bg(rgb(palette.surface_elevated)))
        .flex_none()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_0()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(if selected {
                            rgb(palette.link)
                        } else {
                            rgb(palette.text)
                        })
                        .child(title),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(detail),
                ),
        )
        .child(
            div()
                .size(px(14.))
                .flex_none()
                .text_color(rgb(palette.link))
                .when(selected, |this| {
                    this.child(
                        svg()
                            .size(px(13.))
                            .path("icons/check.svg")
                            .text_color(rgb(palette.link)),
                    )
                }),
        )
}

pub fn ai_agent_status_badge(palette: ThemePalette, label: String) -> impl IntoElement {
    div()
        .min_w_0()
        .flex_1()
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .rounded(radius::CONTROL)
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(div().min_w_0().text_ellipsis().child(label))
}
