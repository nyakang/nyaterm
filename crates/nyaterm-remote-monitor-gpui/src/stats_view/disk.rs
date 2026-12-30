use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_ops::stats::RemoteStats;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::presentation::resource_progress_bar;

use super::history_chart::{TimeAxis, percent_chart};
use super::{
    ResourceRowPosition, format_resource_bytes, format_resource_percent, resource_details_toggle,
    resource_empty_value, resource_metric_chip, resource_section_card,
    resource_section_card_with_action, usage_color,
};
use crate::actions::RemoteMonitorAction;
use crate::panels::RemoteMonitorPanel;
use crate::presentation::StatsPresentationState;
use gpui::Entity;
use nyaterm_core::truncate_preview;
use nyaterm_ui::{NYA_FORM_CONTROL_HEIGHT_PX, NyaCollapsible, NyaSelect, NyaSelectState};

pub(super) fn card(
    palette: ThemePalette,
    stats: &RemoteStats,
    state: &StatsPresentationState,
    axis: TimeAxis,
    select: &Entity<NyaSelectState>,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::Div {
    let title = t!("resourceMonitor.disk").to_string();
    let icon = "icons/file/storage.svg";
    let Some(disk) = state.selected_disk_info().filter(|_| state.is_trend()) else {
        return resource_section_card(palette, icon, title, rows(palette, stats));
    };
    let action = div()
        .w(px(120.))
        .min_w_0()
        .h(px(NYA_FORM_CONTROL_HEIGHT_PX))
        .child(NyaSelect::new(select).appearance(false))
        .into_any_element();
    let chart = percent_chart(
        palette,
        axis,
        "disk",
        &state.charts.disk,
        disk.usage_percent(),
        format!(
            "{} · {} {}",
            format_resource_bytes(disk.total),
            t!("resourceMonitor.available"),
            format_resource_bytes(disk.available)
        ),
        palette.accent,
    );
    let details = NyaCollapsible::new()
        .open(state.disks_expanded)
        .w_full()
        .gap_1()
        .child(resource_details_toggle(
            palette,
            "stats-disks-toggle",
            t!("resourceMonitor.mountPoints", count = stats.disks.len()).to_string(),
            state.disks_expanded,
            || RemoteMonitorAction::ToggleDisks,
            cx,
        ))
        .when(state.disks_expanded, |details| {
            details.content(rows(palette, stats))
        });
    resource_section_card_with_action(
        palette,
        icon,
        title,
        Some(action),
        div().flex().flex_col().gap_2().child(chart).child(details),
    )
}

fn rows(palette: ThemePalette, stats: &RemoteStats) -> gpui::Div {
    let available_label = t!("resourceMonitor.available").to_string();
    let mut disk_rows = div().flex().flex_col();
    if stats.disks.is_empty() {
        disk_rows = disk_rows.child(resource_empty_value(palette));
    } else {
        let total = stats.disks.len();
        for (index, disk) in stats.disks.iter().enumerate() {
            disk_rows = disk_rows.child(resource_disk_row(
                palette,
                &disk.mount,
                disk.total,
                disk.available,
                disk.usage_percent(),
                available_label.clone(),
                ResourceRowPosition {
                    first: index == 0,
                    last: index + 1 == total,
                },
            ));
        }
    }

    disk_rows
}

fn resource_disk_row(
    palette: nyaterm_ui::ThemePalette,
    mount: &str,
    total: u64,
    available: u64,
    use_percent: Option<f64>,
    available_label: String,
    position: ResourceRowPosition,
) -> gpui::Div {
    let ResourceRowPosition { first, last } = position;
    let ratio = use_percent.unwrap_or_default() / 100.;
    div()
        .when(!first, |this| this.pt_2())
        .when(!last, |this| {
            this.pb_2().border_b_1().border_color(rgb(palette.border))
        })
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
                        .min_w_0()
                        .flex_1()
                        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .overflow_hidden()
                        .child(truncate_preview(mount, 42)),
                )
                .child(
                    div()
                        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(usage_color(palette, ratio))
                        .child(format_resource_percent(use_percent)),
                ),
        )
        .child(resource_progress_bar(palette, ratio))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .gap_y_1()
                .child(
                    div()
                        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(format_resource_bytes(total)),
                )
                .child(resource_metric_chip(
                    palette,
                    available_label,
                    format_resource_bytes(available),
                )),
        )
}
