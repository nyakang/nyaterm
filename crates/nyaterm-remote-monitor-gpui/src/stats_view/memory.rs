use gpui::{Context, FontWeight, IntoElement, div, prelude::*, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_ops::stats::RemoteStats;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::presentation::resource_progress_bar;

use super::history_chart::{TimeAxis, percent_chart};
use super::{
    format_resource_bytes, format_resource_percent, memory_details, resource_details_toggle,
    resource_metric_chip, resource_ring_gauge, resource_section_card_with_action, usage_color,
};
use crate::actions::RemoteMonitorAction;
use crate::panels::RemoteMonitorPanel;
use crate::presentation::StatsPresentationState;

pub(super) fn card(
    palette: ThemePalette,
    stats: &RemoteStats,
    stats_state: &StatsPresentationState,
    axis: TimeAxis,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::Div {
    let memory_total = stats.memory.used.saturating_add(stats.memory.available);
    let memory_percent = stats.memory.usage_percent();
    let memory_label = t!("resourceMonitor.memory").to_string();
    let available_label = t!("resourceMonitor.available").to_string();
    let cached_label = t!("resourceMonitor.cached").to_string();
    resource_section_card_with_action(
        palette,
        "icons/processes.svg",
        memory_label,
        Some(
            resource_details_toggle(
                palette,
                "stats-memory-toggle",
                t!("resourceMonitor.memoryDetails").to_string(),
                stats_state.memory_expanded,
                || RemoteMonitorAction::ToggleMemory,
                cx,
            )
            .into_any_element(),
        ),
        div()
            .debug_selector(|| "stats-memory-body".to_string())
            .flex()
            .flex_col()
            .gap_2()
            .when(stats_state.is_trend(), |body| {
                body.child(percent_chart(
                    palette,
                    axis,
                    "memory",
                    &stats_state.charts.memory,
                    memory_percent,
                    format!(
                        "{} / {}",
                        format_resource_bytes(stats.memory.used),
                        format_resource_bytes(memory_total)
                    ),
                    palette.success,
                ))
            })
            .when(!stats_state.is_trend(), |body| {
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(resource_ring_gauge(
                            palette,
                            "stats-memory-ring",
                            memory_percent,
                            format_resource_percent(memory_percent),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child("RAM"),
                                        )
                                        .child(
                                            div()
                                                .font_family(
                                                    nyaterm_ui::presentation::gpui_code_font_family(
                                                    ),
                                                )
                                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(usage_color(
                                                    palette,
                                                    memory_percent.unwrap_or_default() / 100.,
                                                ))
                                                .child(format_resource_percent(memory_percent)),
                                        ),
                                )
                                .child(resource_progress_bar(
                                    palette,
                                    memory_percent.unwrap_or_default() / 100.,
                                ))
                                .child(
                                    div()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .child(format!(
                                            "{} / {}",
                                            format_resource_bytes(stats.memory.used),
                                            format_resource_bytes(memory_total)
                                        )),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_3()
                        .gap_y_1()
                        .child(resource_metric_chip(
                            palette,
                            available_label,
                            format_resource_bytes(stats.memory.available),
                        ))
                        .child(resource_metric_chip(
                            palette,
                            cached_label,
                            format_resource_bytes(stats.memory.cached),
                        )),
                )
            })
            .when(stats_state.memory_expanded, |this| {
                this.child(memory_details(palette, &stats.memory))
            }),
    )
}
