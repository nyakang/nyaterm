use gpui::{Context, FontWeight, IntoElement, div, prelude::*, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_ops::stats::RemoteStats;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::presentation::resource_progress_bar;

use super::history_chart::{TimeAxis, percent_chart};
use super::{
    cpu_core_details, format_optional_percent_decimal, format_resource_percent,
    resource_details_toggle, resource_load_badge, resource_ring_gauge,
    resource_section_card_with_action, usage_color,
};
use crate::actions::RemoteMonitorAction;
use crate::panels::RemoteMonitorPanel;
use crate::presentation::StatsPresentationState;
use nyaterm_ui::presentation::gpui_code_font_family;

pub(super) fn card(
    palette: ThemePalette,
    stats: &RemoteStats,
    stats_state: &StatsPresentationState,
    axis: TimeAxis,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::Div {
    let cpu_usage = stats.cpu.usage;
    let cpu_label = t!("resourceMonitor.cpu").to_string();
    let cpu_average_label = t!("resourceMonitor.cpuAvgUsage").to_string();
    let load_1_label = t!("resourceMonitor.Load1").to_string();
    let load_5_label = t!("resourceMonitor.Load5").to_string();
    let load_15_label = t!("resourceMonitor.Load15").to_string();
    resource_section_card_with_action(
        palette,
        "icons/resources.svg",
        cpu_label.clone(),
        (!stats.cpu.per_core.is_empty()).then(|| {
            resource_details_toggle(
                palette,
                "stats-cpu-cores-toggle",
                format!("{} {cpu_label}", stats.cpu.per_core.len()),
                stats_state.cpu_expanded,
                || RemoteMonitorAction::ToggleCpu,
                cx,
            )
            .into_any_element()
        }),
        div()
            .debug_selector(|| "stats-cpu-body".to_string())
            .flex()
            .flex_col()
            .gap_2()
            .when(stats_state.is_trend(), |body| {
                body.child(percent_chart(
                    palette,
                    axis,
                    "cpu",
                    &stats_state.charts.cpu,
                    cpu_usage,
                    format!(
                        "{:.2} {} · {:.2} {} · {:.2} {}",
                        stats.load.load1,
                        load_1_label,
                        stats.load.load5,
                        load_5_label,
                        stats.load.load15,
                        load_15_label
                    ),
                    palette.primary,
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
                            "stats-cpu-ring",
                            stats.cpu.usage,
                            format_resource_percent(cpu_usage),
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
                                                .child(cpu_average_label),
                                        )
                                        .child(
                                            div()
                                                .font_family(gpui_code_font_family())
                                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(usage_color(
                                                    palette,
                                                    cpu_usage.unwrap_or(0.) / 100.,
                                                ))
                                                .child(format_optional_percent_decimal(cpu_usage)),
                                        ),
                                )
                                .child(resource_progress_bar(
                                    palette,
                                    cpu_usage.unwrap_or(0.) / 100.,
                                ))
                                .child(
                                    div()
                                        .text_right()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_dimmed))
                                        .child(if cpu_usage.is_some() {
                                            format!("{}C", stats.cpu.cores)
                                        } else {
                                            t!("resourceMonitor.sampling").to_string()
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .grid()
                        .grid_cols(3)
                        .gap_1()
                        .child(resource_load_badge(palette, load_1_label, stats.load.load1))
                        .child(resource_load_badge(palette, load_5_label, stats.load.load5))
                        .child(resource_load_badge(
                            palette,
                            load_15_label,
                            stats.load.load15,
                        )),
                )
            })
            .when(
                stats_state.cpu_expanded && !stats.cpu.per_core.is_empty(),
                |this| this.child(cpu_core_details(palette, &stats.cpu.per_core)),
            ),
    )
}
