use super::panels::{PanelChrome, RemoteMonitorKind, RemoteMonitorPanel};
use super::process::usage_color;
use crate::actions::RemoteMonitorAction;
use crate::presentation::{
    ACCELERATOR_PROCESS_VIEWPORT_ROWS, GpuPresentationState, NpuPresentationState,
    StatsPresentationState, max_list_offset,
};
use gpui::{
    Context, Entity, FontWeight, IntoElement, ScrollDelta, ScrollEvent, SharedString, div,
    prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::truncate_preview;
use nyaterm_remote_ops::ascend_npu::{RemoteNpu, RemoteNpuOverview, RemoteNpuProcess};
use nyaterm_remote_ops::gpu::{RemoteGpu, RemoteGpuOverview, RemoteGpuProcess};
use nyaterm_remote_ops::stats::{CpuCoreUsage, MemoryInfo};
use nyaterm_ui::plot::NyaRingGauge;
use nyaterm_ui::presentation::{gpui_code_font_family, resource_progress_bar};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaInputState, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement,
    NyaScrollable, NyaSearchInput, NyaSelectState, NyaTooltip,
};
use rust_i18n::t;
use std::sync::Arc;

mod network;
pub(crate) use network::NetworkCardPresentation;
use network::resource_network_card;

#[derive(Clone, Copy)]
struct ResourceRowPosition {
    first: bool,
    last: bool,
}

/// The Stats panel, rendered from a snapshot.
///
/// Takes no `NyaTermApp`. GPUI records every entity read during a view's render as a
/// dependency of that view, so a single app read here would re-dirty this panel on every
/// unrelated `app.notify()` -- which is exactly what the snapshot exists to prevent.
fn stats_empty_panel(
    text: impl Into<SharedString>,
    palette: nyaterm_ui::ThemePalette,
) -> impl IntoElement {
    nyaterm_ui::empty_panel_with_icon(text, palette, "icons/resources.svg")
}

fn gpu_empty_panel(
    text: impl Into<SharedString>,
    palette: nyaterm_ui::ThemePalette,
) -> impl IntoElement {
    nyaterm_ui::empty_panel_with_icon(text, palette, "icons/gpu.svg")
}

fn npu_empty_panel(
    text: impl Into<SharedString>,
    palette: nyaterm_ui::ThemePalette,
) -> impl IntoElement {
    nyaterm_ui::empty_panel_with_icon(text, palette, "icons/npu.svg")
}
pub(crate) fn stats_panel(
    chrome: PanelChrome,
    has_session: bool,
    show_users: bool,
    stats_state: StatsPresentationState,
    network_select: Entity<NyaSelectState>,
    network_presentation: NetworkCardPresentation,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::AnyElement {
    let palette = chrome.palette;
    if !has_session {
        return div()
            .size_full()
            .bg(chrome.transparent_surface)
            .child(stats_empty_panel(
                t!("panel.resourceMonitorNoSession"),
                palette,
            ))
            .into_any_element();
    }
    let Some(stats) = stats_state.data.as_ref() else {
        let message = if stats_state.pending {
            t!("common.loading")
        } else if stats_state.error {
            t!("panel.resourceMonitorError")
        } else {
            t!("common.loading")
        };
        return div()
            .size_full()
            .bg(chrome.transparent_surface)
            .child(stats_empty_panel(message, palette))
            .into_any_element();
    };

    let memory_total = stats.memory.used.saturating_add(stats.memory.available);
    let memory_percent = if memory_total > 0 {
        stats.memory.used as f64 / memory_total as f64 * 100.
    } else {
        0.
    };
    let cpu_usage = stats.cpu.usage;
    let system_label = t!("resourceMonitor.system").to_string();
    let hostname_label = t!("resourceMonitor.hostname").to_string();
    let arch_label = t!("resourceMonitor.arch").to_string();
    let os_label = t!("resourceMonitor.os").to_string();
    let uptime_label = t!("resourceMonitor.uptime").to_string();
    let cpu_label = t!("resourceMonitor.cpu").to_string();
    let cpu_average_label = t!("resourceMonitor.cpuAvgUsage").to_string();
    let load_1_label = t!("resourceMonitor.Load1").to_string();
    let load_5_label = t!("resourceMonitor.Load5").to_string();
    let load_15_label = t!("resourceMonitor.Load15").to_string();
    let memory_label = t!("resourceMonitor.memory").to_string();
    let available_label = t!("resourceMonitor.available").to_string();
    let cached_label = t!("resourceMonitor.cached").to_string();
    let disk_label = t!("resourceMonitor.disk").to_string();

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
                disk.use_percent,
                available_label.clone(),
                ResourceRowPosition {
                    first: index == 0,
                    last: index + 1 == total,
                },
            ));
        }
    }

    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(chrome.transparent_surface)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .p(px(10.))
                .flex()
                .flex_col()
                .gap_2()
                .when(stats_state.error, |body| body.child(div().text_size(px(11.)).text_color(rgb(palette.text_muted)).child(t!("resourceMonitor.networkRefreshFailed"))))
                    .child(resource_section_card_with_action(
                        palette,
                        "icons/conn/server.svg",
                        system_label,
                        show_users.then(|| login_users_action(stats, palette)),
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap_x_3()
                            .gap_y_1()
                            .child(resource_info_cell(
                                palette,
                                hostname_label,
                                if stats.system.hostname.trim().is_empty() {
                                    "remote".to_string()
                                } else {
                                    stats.system.hostname.clone()
                                },
                            ))
                            .child(
                                resource_info_cell(
                                    palette,
                                    arch_label,
                                    stats.system.arch.clone(),
                                )
                                .text_right(),
                            )
                            .child(resource_info_cell(palette, os_label, stats.system.os.clone()))
                            .child(
                                resource_info_cell(
                                    palette,
                                    uptime_label,
                                    format_resource_uptime(stats.system.uptime_sec),
                                )
                                .text_right(),
                            ),
                    ))
                    .child(resource_section_card_with_action(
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
                            ).into_any_element()
                        }),
                        div()
                            .debug_selector(|| "stats-cpu-body".to_string())
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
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
                                                            .text_size(px(11.))
                                                            .text_color(rgb(palette.text_muted))
                                                            .child(cpu_average_label),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(
                                                                gpui_code_font_family(),
                                                            )
                                                            .text_size(px(13.))
                                                            .font_weight(FontWeight(700.))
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
                                                    .text_size(px(10.))
                                                    .text_color(rgb(palette.text_dimmed))
                                                    .child(if cpu_usage.is_some() { format!("{}C", stats.cpu.cores) } else { t!("resourceMonitor.sampling").to_string() }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .grid()
                                    .grid_cols(3)
                                    .gap_1()
                                    .child(resource_load_badge(
                                        palette,
                                        load_1_label,
                                        stats.load.load1,
                                    ))
                                    .child(resource_load_badge(
                                        palette,
                                        load_5_label,
                                        stats.load.load5,
                                    ))
                                    .child(resource_load_badge(
                                        palette,
                                        load_15_label,
                                        stats.load.load15,
                                    )),
                            )
                            .when(stats_state.cpu_expanded && !stats.cpu.per_core.is_empty(), |this| {
                                this.child(cpu_core_details(palette, &stats.cpu.per_core))
                            }),
                    ))
                    .child(resource_section_card_with_action(
                        palette,
                        "icons/processes.svg",
                        memory_label,
                        Some(resource_details_toggle(
                            palette,
                            "stats-memory-toggle",
                            t!("resourceMonitor.memoryDetails").to_string(),
                            stats_state.memory_expanded,
                            || RemoteMonitorAction::ToggleMemory,
                            cx,
                        ).into_any_element()),
                        div()
                            .debug_selector(|| "stats-memory-body".to_string())
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(resource_ring_gauge(
                                        palette,
                                        "stats-memory-ring",
                                        Some(memory_percent),
                                        format!("{memory_percent:.0}%"),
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
                                                            .text_size(px(11.))
                                                            .text_color(rgb(palette.text_muted))
                                                            .child("RAM"),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(
                                                                nyaterm_ui::presentation::gpui_code_font_family(),
                                                            )
                                                            .text_size(px(13.))
                                                            .font_weight(FontWeight(700.))
                                                            .text_color(usage_color(
                                                                palette,
                                                                memory_percent / 100.,
                                                            ))
                                                            .child(format!("{memory_percent:.0}%")),
                                                    ),
                                            )
                                            .child(resource_progress_bar(
                                                palette,
                                                memory_percent / 100.,
                                            ))
                                            .child(
                                                div()
                                                    .font_family(
                                                        nyaterm_ui::presentation::gpui_code_font_family(),
                                                    )
                                                    .text_size(px(10.))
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
                            .when(stats_state.memory_expanded, |this| {
                                this.child(memory_details(palette, &stats.memory))
                            }),
                    ))
                .child(resource_network_card(palette, &stats_state, &network_select, &network_presentation, cx))
                .child(resource_section_card(palette, "icons/file/storage.svg", disk_label, disk_rows))
                .overflow_y_scrollbar()
                .id(SharedString::from("stats-scroll")),
            )
            .into_any_element()
}

/// The GPU panel, rendered from a snapshot. See `stats_panel` on why there is no app.
pub(crate) fn gpu_panel(
    chrome: PanelChrome,
    has_session: bool,
    gpu_state: GpuPresentationState,
    processes: Arc<[RemoteGpuProcess]>,
    search: Entity<NyaInputState>,
    panel_width: f32,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::AnyElement {
    let palette = chrome.palette;
    // Built from the handle the snapshot carries. Reading that entity here is wanted:
    // typing notifies it, which invalidates this panel and nothing else.
    let gpu_search_input = NyaSearchInput::new("remote.gpu.filter", &search)
        .metrics(chrome.metrics)
        .into_any_element();
    if !has_session {
        return div()
            .size_full()
            .bg(chrome.transparent_surface)
            .child(gpu_empty_panel(t!("gpuMonitor.noSession"), palette))
            .into_any_element();
    }
    let content = match gpu_state.data.as_ref() {
        Some(overview) if overview.available && !overview.gpus.is_empty() => rich_gpu_panel(
            chrome,
            panel_width,
            overview,
            &gpu_state,
            processes,
            gpu_search_input,
            cx,
        ),
        Some(overview) if !overview.available => {
            gpu_empty_panel(t!("gpuMonitor.unavailable"), palette).into_any_element()
        }
        Some(_) => gpu_empty_panel(t!("gpuMonitor.noGpus"), palette).into_any_element(),
        None => {
            let message = if gpu_state.pending || !gpu_state.status.contains("failed") {
                t!("common.loading")
            } else {
                t!("gpuMonitor.error")
            };
            gpu_empty_panel(message, palette).into_any_element()
        }
    };
    div()
        .size_full()
        .overflow_hidden()
        .bg(chrome.transparent_surface)
        .child(content)
        .into_any_element()
}

/// The NPU panel, rendered from a snapshot. See `stats_panel` on why there is no app.
pub(crate) fn npu_panel(
    chrome: PanelChrome,
    has_session: bool,
    npu_state: NpuPresentationState,
    processes: Arc<[RemoteNpuProcess]>,
    search: Entity<NyaInputState>,
    panel_width: f32,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::AnyElement {
    let palette = chrome.palette;
    let npu_search_input = NyaSearchInput::new("remote.npu.filter", &search)
        .metrics(chrome.metrics)
        .into_any_element();
    if !has_session {
        return div()
            .size_full()
            .bg(chrome.transparent_surface)
            .child(npu_empty_panel(t!("ascendNpuMonitor.noSession"), palette))
            .into_any_element();
    }
    let content = match npu_state.data.as_ref() {
        Some(overview) if overview.available && !overview.npus.is_empty() => rich_npu_panel(
            chrome,
            panel_width,
            overview,
            &npu_state,
            processes,
            npu_search_input,
            cx,
        ),
        Some(overview) if !overview.available => {
            npu_empty_panel(t!("ascendNpuMonitor.unavailable"), palette).into_any_element()
        }
        Some(_) => npu_empty_panel(t!("ascendNpuMonitor.noNpus"), palette).into_any_element(),
        None => {
            let message = if npu_state.pending || !npu_state.status.contains("failed") {
                t!("common.loading")
            } else {
                t!("ascendNpuMonitor.error")
            };
            npu_empty_panel(message, palette).into_any_element()
        }
    };
    div()
        .size_full()
        .overflow_hidden()
        .bg(chrome.transparent_surface)
        .child(content)
        .into_any_element()
}

#[cfg(test)]
const ACCELERATOR_PROCESS_ROW_HEIGHT_PX: f32 = 72.;

#[derive(Clone)]
struct GpuSummary {
    count: usize,
    max_utilization: f64,
    max_temperature: Option<f64>,
    memory_total_mb: u64,
    memory_used_mb: u64,
}

#[derive(Clone)]
struct NpuSummary {
    count: usize,
    max_aicore: Option<f64>,
    max_temperature: Option<f64>,
    memory_total_mb: u64,
    memory_used_mb: u64,
}

fn rich_gpu_panel(
    chrome: PanelChrome,
    panel_width: f32,
    overview: &RemoteGpuOverview,
    state: &GpuPresentationState,
    processes: Arc<[RemoteGpuProcess]>,
    search_input: gpui::AnyElement,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::AnyElement {
    let palette = chrome.palette;
    let metrics = chrome.metrics;
    let summary = build_gpu_summary(overview);
    let normalized_query = state.search_draft.trim().to_ascii_lowercase();
    // Filtered, sorted and offset-clamped by `RemoteOpsFeatureState`, which reconciles
    // them when the overview or the query changes. This pass only reads them.
    let total_processes = processes.len();
    let offset = state.process_list_offset;
    let visible_processes = accelerator_visible_window(&processes, offset);
    let list_height = accelerator_process_list_height(total_processes, metrics);

    let mut cards = div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2();
    for gpu in &overview.gpus {
        let key = gpu_device_key(gpu.index, &gpu.uuid);
        cards = cards.child(gpu_card(
            palette,
            panel_width,
            gpu,
            state.expanded_devices.contains(&key),
            key,
            cx,
        ));
    }

    div()
        .id(SharedString::from("gpu-monitor-scroll"))
        .size_full()
        .overflow_x_hidden()
        .overflow_y_scrollbar()
        .p(px(10.))
        .flex()
        .flex_col()
        .gap_2()
        .child(accelerator_summary_grid(
            palette,
            panel_width,
            vec![
                (&t!("gpuMonitor.gpus"), summary.count.to_string()),
                (
                    &t!("gpuMonitor.maxUtilization"),
                    format_percent(summary.max_utilization),
                ),
                (
                    &t!("gpuMonitor.memory"),
                    format!(
                        "{} / {}",
                        format_memory_mb(summary.memory_used_mb),
                        format_memory_mb(summary.memory_total_mb)
                    ),
                ),
                (
                    &t!("gpuMonitor.maxTemperature"),
                    format_temperature(summary.max_temperature),
                ),
            ],
        ))
        .child(cards)
        .child(accelerator_process_section(
            palette,
            metrics,
            search_input,
            total_processes,
            AcceleratorProcessWindow {
                rows: visible_processes
                    .into_iter()
                    .map(|process| gpu_process_row(palette, &process, metrics))
                    .collect(),
                list_height,
            },
            if normalized_query.is_empty() {
                t!("gpuMonitor.noProcesses")
            } else {
                t!("gpuMonitor.noMatches")
            },
            cx.listener(move |panel, event: &ScrollEvent, _, cx| {
                handle_accelerator_process_scroll(
                    event,
                    total_processes,
                    offset,
                    RemoteMonitorKind::Gpu,
                    panel,
                    cx,
                );
            }),
        ))
        .into_any_element()
}

fn rich_npu_panel(
    chrome: PanelChrome,
    panel_width: f32,
    overview: &RemoteNpuOverview,
    state: &NpuPresentationState,
    processes: Arc<[RemoteNpuProcess]>,
    search_input: gpui::AnyElement,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::AnyElement {
    let palette = chrome.palette;
    let metrics = chrome.metrics;
    let summary = build_npu_summary(overview);
    let normalized_query = state.search_draft.trim().to_ascii_lowercase();
    // Filtered, sorted and offset-clamped by `RemoteOpsFeatureState`, which reconciles
    // them when the overview or the query changes. This pass only reads them.
    let total_processes = processes.len();
    let offset = state.process_list_offset;
    let visible_processes = accelerator_visible_window(&processes, offset);
    let list_height = accelerator_process_list_height(total_processes, metrics);

    let mut cards = div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2();
    for npu in &overview.npus {
        let key = npu.device_key.clone();
        cards = cards.child(npu_card(
            palette,
            panel_width,
            npu,
            state.expanded_devices.contains(&key),
            key,
            cx,
        ));
    }

    div()
        .id(SharedString::from("npu-monitor-scroll"))
        .size_full()
        .overflow_x_hidden()
        .overflow_y_scrollbar()
        .p(px(10.))
        .flex()
        .flex_col()
        .gap_2()
        .child(accelerator_summary_grid(
            palette,
            panel_width,
            vec![
                (&t!("ascendNpuMonitor.npus"), summary.count.to_string()),
                (
                    &t!("ascendNpuMonitor.maxAicore"),
                    format_optional_percent(summary.max_aicore),
                ),
                (
                    &t!("ascendNpuMonitor.memory"),
                    format!(
                        "{} / {}",
                        format_memory_mb(summary.memory_used_mb),
                        format_memory_mb(summary.memory_total_mb)
                    ),
                ),
                (
                    &t!("ascendNpuMonitor.maxTemperature"),
                    format_temperature(summary.max_temperature),
                ),
            ],
        ))
        .child(cards)
        .child(accelerator_process_section(
            palette,
            metrics,
            search_input,
            total_processes,
            AcceleratorProcessWindow {
                rows: visible_processes
                    .into_iter()
                    .map(|process| npu_process_row(palette, &process, metrics))
                    .collect(),
                list_height,
            },
            if normalized_query.is_empty() {
                t!("ascendNpuMonitor.noProcesses")
            } else {
                t!("ascendNpuMonitor.noMatches")
            },
            cx.listener(move |panel, event: &ScrollEvent, _, cx| {
                handle_accelerator_process_scroll(
                    event,
                    total_processes,
                    offset,
                    RemoteMonitorKind::Npu,
                    panel,
                    cx,
                );
            }),
        ))
        .into_any_element()
}

fn accelerator_summary_grid(
    palette: nyaterm_ui::ThemePalette,
    panel_width: f32,
    items: Vec<(&str, String)>,
) -> gpui::Div {
    let mut grid = div()
        .flex_none()
        .w_full()
        .min_w_0()
        .grid()
        .grid_cols(if panel_width < 360. { 1 } else { 2 })
        .gap_2();
    for (label, value) in items {
        grid = grid.child(
            div()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgba((palette.surface_elevated << 8) | 0x33))
                .px_2()
                .py_2()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.text_muted))
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .mt_1()
                        .min_w_0()
                        .overflow_hidden()
                        .font_family(gpui_code_font_family())
                        .text_size(px(14.))
                        .font_weight(FontWeight(700.))
                        .text_color(rgb(palette.text))
                        .whitespace_normal()
                        .child(value),
                ),
        );
    }
    grid
}

fn gpu_card(
    palette: nyaterm_ui::ThemePalette,
    panel_width: f32,
    gpu: &RemoteGpu,
    expanded: bool,
    key: String,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    let gpu_utilization = gpu.utilization_gpu_percent.unwrap_or(0.);
    let memory_percent = percent_from_parts(gpu.memory_used_mb, gpu.memory_total_mb);
    let severity = gpu_utilization.max(memory_percent);
    accelerator_device_card(
        palette,
        severity,
        key.clone(),
        "gpu-card",
        cx.listener(move |panel, _, _, cx| {
            let key = key.clone();
            panel.dispatch(RemoteMonitorAction::ToggleGpu(key), cx);
        }),
        AcceleratorDeviceCardContent {
            header: div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(accelerator_badge(
                            palette,
                            format!("GPU #{}", gpu.index),
                            true,
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family(gpui_code_font_family())
                                .font_weight(FontWeight(700.))
                                .text_size(px(13.))
                                .text_color(rgb(palette.text))
                                .whitespace_normal()
                                .child(if gpu.name.trim().is_empty() {
                                    t!("gpuMonitor.unknownGpu").into_owned()
                                } else {
                                    gpu.name.clone()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(accelerator_badge(
                            palette,
                            if gpu.pstate.trim().is_empty() {
                                "-".to_string()
                            } else {
                                gpu.pstate.clone()
                            },
                            false,
                        ))
                        .child(accelerator_chevron(palette, expanded)),
                ),
            metrics: div()
                .mt_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(accelerator_metric_bar(
                    palette,
                    t!("gpuMonitor.gpuUtilization"),
                    gpu_utilization,
                    format_percent(gpu_utilization),
                ))
                .child(accelerator_metric_bar(
                    palette,
                    t!("gpuMonitor.memoryUtilization"),
                    memory_percent,
                    format!(
                        "{} / {}",
                        format_memory_mb(gpu.memory_used_mb),
                        format_memory_mb(gpu.memory_total_mb)
                    ),
                )),
            details: if expanded {
                gpu_details(palette, panel_width, gpu).into_any_element()
            } else {
                div().into_any_element()
            },
        },
    )
}

fn npu_card(
    palette: nyaterm_ui::ThemePalette,
    panel_width: f32,
    npu: &RemoteNpu,
    expanded: bool,
    key: String,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    let aicore_utilization = npu.utilization_aicore_percent.unwrap_or(0.);
    let memory_percent = percent_from_parts(npu.memory_used_mb, npu.memory_total_mb);
    let severity = aicore_utilization.max(memory_percent);
    accelerator_device_card(
        palette,
        severity,
        key.clone(),
        "npu-card",
        cx.listener(move |panel, _, _, cx| {
            let key = key.clone();
            panel.dispatch(RemoteMonitorAction::ToggleNpu(key), cx);
        }),
        AcceleratorDeviceCardContent {
            header: div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(accelerator_badge(
                            palette,
                            format!("NPU #{}:{}", npu.index, npu.chip_id),
                            true,
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family(gpui_code_font_family())
                                .font_weight(FontWeight(700.))
                                .text_size(px(13.))
                                .text_color(rgb(palette.text))
                                .whitespace_normal()
                                .child(if npu.name.trim().is_empty() {
                                    t!("ascendNpuMonitor.unknownNpu").into_owned()
                                } else {
                                    npu.name.clone()
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(accelerator_badge(
                            palette,
                            if npu.health.trim().is_empty() {
                                "-".to_string()
                            } else {
                                npu.health.clone()
                            },
                            false,
                        ))
                        .child(accelerator_chevron(palette, expanded)),
                ),
            metrics: div()
                .mt_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(accelerator_metric_bar(
                    palette,
                    t!("ascendNpuMonitor.aicoreUtilization"),
                    aicore_utilization,
                    format_optional_percent(npu.utilization_aicore_percent),
                ))
                .child(accelerator_metric_bar(
                    palette,
                    t!("ascendNpuMonitor.memoryUtilization"),
                    memory_percent,
                    if npu.memory_total_mb > 0 {
                        format!(
                            "{} / {}",
                            format_memory_mb(npu.memory_used_mb),
                            format_memory_mb(npu.memory_total_mb)
                        )
                    } else {
                        "-".to_string()
                    },
                )),
            details: if expanded {
                npu_details(palette, panel_width, npu).into_any_element()
            } else {
                div().into_any_element()
            },
        },
    )
}

struct AcceleratorDeviceCardContent {
    header: gpui::Div,
    metrics: gpui::Div,
    details: gpui::AnyElement,
}

fn accelerator_device_card(
    palette: nyaterm_ui::ThemePalette,
    severity_percent: f64,
    key: String,
    id_prefix: &'static str,
    on_toggle: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    content: AcceleratorDeviceCardContent,
) -> impl IntoElement {
    let AcceleratorDeviceCardContent {
        header,
        metrics,
        details,
    } = content;
    let accent = accelerator_accent_color(palette, severity_percent);
    div()
        .id(SharedString::from(format!("{id_prefix}-{key}")))
        .w_full()
        .min_w_0()
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(rgb(accent))
        .bg(rgba((palette.surface_elevated << 8) | 0x33))
        .px_3()
        .py_2()
        .cursor_pointer()
        .hover(|this| this.bg(rgb(palette.hover)))
        .on_click(on_toggle)
        .child(header)
        .child(metrics)
        .child(details)
}

fn accelerator_badge(palette: nyaterm_ui::ThemePalette, label: String, primary: bool) -> gpui::Div {
    div()
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(if primary {
            rgba((palette.link << 8) | 0x66)
        } else {
            rgb(palette.border)
        })
        .bg(if primary {
            rgba((palette.link << 8) | 0x1f)
        } else {
            rgba((palette.input << 8) | 0x80)
        })
        .px_1()
        .py(px(2.))
        .font_family(gpui_code_font_family())
        .text_size(px(10.))
        .font_weight(FontWeight(700.))
        .text_color(if primary {
            rgb(palette.link)
        } else {
            rgb(palette.text)
        })
        .child(label)
}

fn accelerator_chevron(palette: nyaterm_ui::ThemePalette, expanded: bool) -> gpui::Svg {
    svg()
        .size(px(16.))
        .path(if expanded {
            "icons/chevron-down.svg"
        } else {
            "icons/fe/forward.svg"
        })
        .text_color(rgb(palette.text_muted))
}

fn accelerator_metric_bar(
    palette: nyaterm_ui::ThemePalette,
    label: impl Into<SharedString>,
    value_percent: f64,
    detail: String,
) -> gpui::Div {
    let label: SharedString = label.into();
    let ratio = (value_percent / 100.).clamp(0., 1.);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap_2()
                .text_size(px(11.))
                .child(
                    div()
                        .text_color(rgb(palette.text_muted))
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .font_family(gpui_code_font_family())
                        .text_color(rgb(palette.text_muted))
                        .min_w_0()
                        .whitespace_normal()
                        .child(detail),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_md()
                .bg(rgb(palette.input))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(ratio as f32))
                        .bg(rgb(accelerator_accent_color(palette, value_percent))),
                ),
        )
}

fn gpu_details(palette: nyaterm_ui::ThemePalette, panel_width: f32, gpu: &RemoteGpu) -> gpui::Div {
    accelerator_detail_grid(
        palette,
        panel_width,
        vec![
            (
                &t!("gpuMonitor.uuid"),
                if gpu.uuid.trim().is_empty() {
                    "-".to_string()
                } else {
                    gpu.uuid.clone()
                },
            ),
            (
                &t!("gpuMonitor.temperature"),
                format_temperature(gpu.temperature_c),
            ),
            (
                &t!("gpuMonitor.power"),
                format_power(gpu.power_draw_w, gpu.power_limit_w),
            ),
            (
                &t!("gpuMonitor.fan"),
                format_optional_percent(gpu.fan_speed_percent),
            ),
            (
                &t!("gpuMonitor.memoryFree"),
                format_memory_mb(gpu.memory_free_mb),
            ),
        ],
    )
}

fn npu_details(palette: nyaterm_ui::ThemePalette, panel_width: f32, npu: &RemoteNpu) -> gpui::Div {
    accelerator_detail_grid(
        palette,
        panel_width,
        vec![
            (
                &t!("ascendNpuMonitor.device"),
                if npu.device_key.trim().is_empty() {
                    "-".to_string()
                } else {
                    npu.device_key.clone()
                },
            ),
            (
                &t!("ascendNpuMonitor.busId"),
                if npu.bus_id.trim().is_empty() {
                    "-".to_string()
                } else {
                    npu.bus_id.clone()
                },
            ),
            (
                &t!("ascendNpuMonitor.physicalId"),
                npu.physical_id
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
            (
                &t!("ascendNpuMonitor.temperature"),
                format_temperature(npu.temperature_c),
            ),
            (
                &t!("ascendNpuMonitor.power"),
                format_watts(npu.power_draw_w),
            ),
            (
                &t!("ascendNpuMonitor.memoryFree"),
                if npu.memory_total_mb > 0 {
                    format_memory_mb(npu.memory_free_mb)
                } else {
                    "-".to_string()
                },
            ),
        ],
    )
}

fn accelerator_detail_grid(
    palette: nyaterm_ui::ThemePalette,
    panel_width: f32,
    items: Vec<(&str, String)>,
) -> gpui::Div {
    let columns = if panel_width < 520. { 1 } else { 2 };
    let mut grid = div()
        .flex_none()
        .w_full()
        .min_w_0()
        .mt_2()
        .grid()
        .grid_cols(columns)
        .gap_2();
    for (index, (label, value)) in items.into_iter().enumerate() {
        grid = grid.child(
            div()
                .min_w_0()
                .when(index == 0, |this| this.col_span(columns))
                .flex()
                .flex_col()
                .gap_1()
                .px_2()
                .py_1()
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.text_muted))
                        .whitespace_normal()
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .debug_selector(move || format!("accelerator-detail-value-{index}"))
                        .min_w_0()
                        .w_full()
                        .whitespace_normal()
                        .font_family(gpui_code_font_family())
                        .text_size(px(11.))
                        .text_color(rgb(palette.text))
                        .child(value),
                ),
        );
    }
    grid
}

struct AcceleratorProcessWindow {
    rows: Vec<gpui::Div>,
    list_height: f32,
}

fn accelerator_process_section(
    palette: nyaterm_ui::ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    search_input: gpui::AnyElement,
    total_processes: usize,
    window: AcceleratorProcessWindow,
    empty_message: impl Into<SharedString>,
    on_scroll: impl Fn(&ScrollEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let AcceleratorProcessWindow { rows, list_height } = window;
    let empty_message: SharedString = empty_message.into();
    let mut list_rows = div().flex().flex_col();
    if total_processes == 0 {
        list_rows = list_rows.child(
            div()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .p_4()
                .text_center()
                .text_size(px(12.))
                .text_color(rgb(palette.text_muted))
                .child(empty_message.to_string()),
        );
    } else {
        for row in rows {
            list_rows = list_rows.child(row);
        }
    }

    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .h(px(32.))
                .w_full()
                .min_w_0()
                .flex_none()
                .child(search_input),
        )
        .child(
            div()
                .h(px(list_height))
                .max_h(px(
                    metrics.accelerator_row_height() * ACCELERATOR_PROCESS_VIEWPORT_ROWS as f32
                ))
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_scroll(on_scroll)
                .child(list_rows),
        )
}

fn gpu_process_row(
    palette: nyaterm_ui::ThemePalette,
    process: &RemoteGpuProcess,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> gpui::Div {
    accelerator_process_row(
        palette,
        metrics,
        if process.process_name.trim().is_empty() {
            "-".to_string()
        } else {
            process.process_name.clone()
        },
        format!(
            "{} {}   {} {}",
            t!("gpuMonitor.pid"),
            process.pid,
            t!("gpuMonitor.gpu"),
            process
                .gpu_index
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string())
        ),
        format_memory_mb(process.used_memory_mb),
    )
}

fn npu_process_row(
    palette: nyaterm_ui::ThemePalette,
    process: &RemoteNpuProcess,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> gpui::Div {
    accelerator_process_row(
        palette,
        metrics,
        if process.process_name.trim().is_empty() {
            "-".to_string()
        } else {
            process.process_name.clone()
        },
        format!(
            "{} {}   {} {}:{}",
            t!("ascendNpuMonitor.pid"),
            process.pid,
            t!("ascendNpuMonitor.npu"),
            process.npu_index,
            process.chip_id
        ),
        format_memory_mb(process.used_memory_mb),
    )
}

fn accelerator_process_row(
    palette: nyaterm_ui::ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    name: String,
    meta: String,
    memory: String,
) -> gpui::Div {
    let full_name = name.clone();
    div()
        .w_full()
        .min_w_0()
        .h(px(metrics.accelerator_row_height()))
        .flex_none()
        .pb_1()
        .child(
            div()
                .size_full()
                .min_w_0()
                .px_2()
                .py_1()
                .flex()
                .flex_col()
                .justify_center()
                .gap_1()
                .border_b_1()
                .border_color(rgb(palette.border))
                .child(
                    div()
                        .id(SharedString::from(format!("accelerator-process-{meta}")))
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(palette.text))
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(full_name.clone()).build(window, cx)
                        })
                        .child(name),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .gap_x_2()
                        .font_family(gpui_code_font_family())
                        .text_size(px(10.))
                        .text_color(rgb(palette.text_muted))
                        .child(meta)
                        .child(memory),
                ),
        )
}

fn handle_accelerator_process_scroll(
    event: &ScrollEvent,
    total: usize,
    current: usize,
    kind: RemoteMonitorKind,
    panel: &RemoteMonitorPanel,
    cx: &mut Context<RemoteMonitorPanel>,
) {
    let max_offset = max_list_offset(total, ACCELERATOR_PROCESS_VIEWPORT_ROWS);
    if max_offset == 0 {
        return;
    }
    let delta_rows = match event.delta {
        ScrollDelta::Lines(delta) => delta.y,
        ScrollDelta::Pixels(delta) => {
            f32::from(delta.y)
                / panel
                    .snapshot_key()
                    .map_or_else(nyaterm_ui::sizing::UiMetrics::default, |key| {
                        key.chrome.metrics
                    })
                    .accelerator_row_height()
        }
    };
    let next = (current as f32 - delta_rows)
        .round()
        .clamp(0., max_offset as f32) as usize;
    // The offset write and the snapshot flush happen on the event, not in render.
    let moved = { panel.dispatch(RemoteMonitorAction::ProcessOffset(kind, next), cx) };
    if moved {
        cx.stop_propagation();
    }
}

fn accelerator_visible_window<T: Clone>(items: &[T], offset: usize) -> Vec<T> {
    // This is a manually advanced viewport, not a translated scroll container.
    // Render only the visible slice; leading spacer rows would hide it below the clip.
    let start = offset.min(max_list_offset(
        items.len(),
        ACCELERATOR_PROCESS_VIEWPORT_ROWS,
    ));
    let end = (start + ACCELERATOR_PROCESS_VIEWPORT_ROWS).min(items.len());
    items[start..end].to_vec()
}

fn accelerator_process_list_height(total: usize, metrics: nyaterm_ui::sizing::UiMetrics) -> f32 {
    let row_height = metrics.accelerator_row_height();
    (total as f32 * row_height)
        .min(row_height * ACCELERATOR_PROCESS_VIEWPORT_ROWS as f32)
        .max(if total == 0 { row_height } else { 0. })
}

fn build_gpu_summary(overview: &RemoteGpuOverview) -> GpuSummary {
    let temperatures = overview
        .gpus
        .iter()
        .filter_map(|gpu| gpu.temperature_c)
        .collect::<Vec<_>>();
    GpuSummary {
        count: overview.gpus.len(),
        max_utilization: overview
            .gpus
            .iter()
            .filter_map(|gpu| gpu.utilization_gpu_percent)
            .fold(0., f64::max),
        max_temperature: temperatures.into_iter().reduce(f64::max),
        memory_total_mb: overview.gpus.iter().map(|gpu| gpu.memory_total_mb).sum(),
        memory_used_mb: overview.gpus.iter().map(|gpu| gpu.memory_used_mb).sum(),
    }
}

fn build_npu_summary(overview: &RemoteNpuOverview) -> NpuSummary {
    let temperatures = overview
        .npus
        .iter()
        .filter_map(|npu| npu.temperature_c)
        .collect::<Vec<_>>();
    let aicore_values = overview
        .npus
        .iter()
        .filter_map(|npu| npu.utilization_aicore_percent)
        .collect::<Vec<_>>();
    NpuSummary {
        count: overview.npus.len(),
        max_aicore: aicore_values.into_iter().reduce(f64::max),
        max_temperature: temperatures.into_iter().reduce(f64::max),
        memory_total_mb: overview.npus.iter().map(|npu| npu.memory_total_mb).sum(),
        memory_used_mb: overview.npus.iter().map(|npu| npu.memory_used_mb).sum(),
    }
}

fn gpu_device_key(index: u32, uuid: &str) -> String {
    let uuid = uuid.trim();
    if uuid.is_empty() {
        index.to_string()
    } else {
        uuid.to_string()
    }
}

fn accelerator_accent_color(palette: nyaterm_ui::ThemePalette, value_percent: f64) -> u32 {
    if value_percent >= 90. {
        palette.danger
    } else if value_percent >= 70. {
        palette.warning
    } else {
        palette.success
    }
}

fn percent_from_parts(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.
    } else {
        used as f64 / total as f64 * 100.
    }
}

fn format_percent(value: f64) -> String {
    format!("{:.0}%", value.clamp(0., 100.))
}

fn format_optional_percent(value: Option<f64>) -> String {
    value.map(format_percent).unwrap_or_else(|| "-".to_string())
}

fn format_memory_mb(value: u64) -> String {
    if value >= 1024 {
        let gib = value as f64 / 1024.;
        if gib < 10. {
            format!("{gib:.1} GiB")
        } else {
            format!("{:.0} GiB", gib)
        }
    } else {
        format!("{value} MiB")
    }
}

fn format_temperature(value: Option<f64>) -> String {
    value
        .map(|value| format!("{:.0} C", value))
        .unwrap_or_else(|| "-".to_string())
}

fn format_power(draw: Option<f64>, limit: Option<f64>) -> String {
    match (draw, limit) {
        (None, None) => "-".to_string(),
        (None, Some(limit)) => format!("- / {}", format_watts(Some(limit))),
        (Some(draw), None) => format_watts(Some(draw)),
        (Some(draw), Some(limit)) => {
            format!(
                "{} / {}",
                format_watts(Some(draw)),
                format_watts(Some(limit))
            )
        }
    }
}

fn format_watts(value: Option<f64>) -> String {
    value
        .map(|value| {
            if value < 100. {
                format!("{value:.1} W")
            } else {
                format!("{value:.0} W")
            }
        })
        .unwrap_or_else(|| "-".to_string())
}

fn format_resource_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit + 1 < UNITS.len() {
        value /= 1024.;
        unit += 1;
    }
    if value < 10. {
        format!("{value:.2} {}", UNITS[unit])
    } else if value < 100. {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

fn format_resource_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0. {
        return "0 B/s".to_string();
    }
    const UNITS: [&str; 4] = ["B/s", "KiB/s", "MiB/s", "GiB/s"];
    let mut value = bytes_per_sec;
    let mut unit = 0;
    while value >= 1024. && unit + 1 < UNITS.len() {
        value /= 1024.;
        unit += 1;
    }
    if value < 10. {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

fn format_resource_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    if days == 0 {
        // Under a day, "0 days" says nothing: show hours and minutes instead.
        crate::formatting::format_uptime(seconds)
    } else if days == 1 {
        t!("resourceMonitor.day", count = days).to_string()
    } else {
        t!("resourceMonitor.days", count = days).to_string()
    }
}

fn format_resource_percent(value: Option<f64>) -> String {
    value
        .map(|value| format!("{:.0}%", value.clamp(0., 100.)))
        .unwrap_or_else(|| "--".to_string())
}

fn format_optional_percent_decimal(value: Option<f64>) -> String {
    value
        .map(|value| format!("{:.1}%", value.clamp(0., 100.)))
        .unwrap_or_else(|| "--".to_string())
}

fn login_session_value(id: String, value: String) -> gpui::Stateful<gpui::Div> {
    let tooltip = value.clone();
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(value)
}

fn login_users_action(
    stats: &nyaterm_remote_ops::stats::RemoteStats,
    palette: nyaterm_ui::ThemePalette,
) -> gpui::AnyElement {
    use nyaterm_remote_ops::stats::LoggedInUsersStatus;
    let available = stats.users_status == LoggedInUsersStatus::Available;
    let summary = if available {
        t!(
            "resourceMonitor.usersSummary",
            accounts = stats.users.len(),
            sessions = stats
                .users
                .iter()
                .map(|user| u64::from(user.sessions))
                .sum::<u64>()
        )
        .to_string()
    } else {
        match stats.users_status {
            LoggedInUsersStatus::NotCollected => t!("resourceMonitor.usersPending"),
            LoggedInUsersStatus::Unavailable => t!("resourceMonitor.usersUnavailable"),
            _ => t!("resourceMonitor.usersFailed"),
        }
        .to_string()
    };
    let trigger = NyaButton::new(
        "stats-login-users-button",
        if available {
            stats.users.len().to_string()
        } else {
            "—".to_string()
        },
    )
    .icon("icons/users.svg")
    .variant(NyaButtonVariant::Ghost)
    .small()
    .compact()
    .height(px(22.))
    .text_size(px(11.))
    .tooltip(summary.clone());
    let (row_count, row_height) = if stats.login_sessions.is_empty() {
        (stats.users.len(), 24.)
    } else {
        (stats.login_sessions.len(), 48.)
    };
    let mut rows = div()
        .id("stats-login-users-list")
        .flex()
        .flex_col()
        .min_h_0()
        // A definite viewport height lets the scrollbar wrapper keep its inner
        // content at natural height rather than also capping it with max_h.
        .h(px((row_count as f32 * row_height).min(240.)));
    for (index, session) in stats
        .login_sessions
        .iter()
        .enumerate()
        .filter(|_| available)
    {
        let login_time = if session.login_time.is_empty() {
            "—".to_string()
        } else {
            session.login_time.clone()
        };
        rows = rows.child(
            div()
                .debug_selector(move || format!("stats-login-session-{index}"))
                .flex_none()
                .h(px(row_height))
                .min_w_0()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.))
                .py(px(6.))
                .line_height(px(16.))
                .when(index > 0, |row| {
                    row.border_t_1().border_color(rgb(palette.border))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .min_w_0()
                        .child(
                            login_session_value(
                                format!("stats-login-name-{index}"),
                                session.name.clone(),
                            )
                            .flex_1()
                            .font_weight(FontWeight(600.)),
                        )
                        .child(
                            login_session_value(
                                format!("stats-login-terminal-{index}"),
                                session.terminal.clone(),
                            )
                            .max_w(px(112.))
                            .text_right()
                            .text_color(rgb(palette.text_muted)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(rgb(palette.text_muted))
                        .child(
                            login_session_value(format!("stats-login-time-{index}"), login_time)
                                .flex_none()
                                .max_w(px(180.)),
                        )
                        .child(div().flex_none().child("·"))
                        .child(
                            login_session_value(
                                format!("stats-login-source-{index}"),
                                session.source.clone().unwrap_or_else(|| "—".to_string()),
                            )
                            .flex_1(),
                        ),
                ),
        );
    }
    // Older snapshots can contain account summaries without session details.
    for user in stats
        .users
        .iter()
        .filter(|_| available && stats.login_sessions.is_empty())
    {
        let name = user.name.clone();
        rows = rows.child(
            div()
                .flex_none()
                .h(px(row_height))
                .line_height(px(16.))
                .py_1()
                .flex()
                .items_center()
                .gap_3()
                .min_w_0()
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "stats-login-user-{}",
                            user.name
                        )))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .tooltip(move |window, cx| NyaTooltip::new(name.clone()).build(window, cx))
                        .child(truncate_preview(&user.name, 64)),
                )
                .child(div().flex_none().child(user.sessions.to_string())),
        );
    }
    let content = div()
        .debug_selector(|| "stats-login-users-popover".to_string())
        .w(px(320.))
        .max_w(px(320.))
        .flex()
        .flex_col()
        .gap_2()
        .text_size(px(12.))
        .text_color(rgb(palette.text))
        .child(
            div()
                .font_weight(FontWeight(700.))
                .child(t!("resourceMonitor.loginSessions").to_string()),
        )
        .child(div().text_color(rgb(palette.text_muted)).child(summary))
        .when(available && stats.users.is_empty(), |this| {
            this.child(t!("resourceMonitor.usersEmpty").to_string())
        })
        .when(available && !stats.users.is_empty(), |this| {
            this.child(rows.overflow_y_scrollbar())
        });
    div()
        .debug_selector(|| "stats-login-users-trigger".to_string())
        .flex_none()
        .child(
            NyaPopover::new("stats-login-users", trigger, content)
                .placement(NyaPopoverPlacement::Bottom)
                .align(NyaPopoverAlign::End),
        )
        .into_any_element()
}

fn resource_section_card(
    palette: nyaterm_ui::ThemePalette,
    icon_path: &'static str,
    title: String,
    child: impl IntoElement,
) -> gpui::Div {
    resource_section_card_with_action(palette, icon_path, title, None, child)
}

fn resource_section_card_with_action(
    palette: nyaterm_ui::ThemePalette,
    icon_path: &'static str,
    title: String,
    action: Option<gpui::AnyElement>,
    child: impl IntoElement,
) -> gpui::Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .px_3()
        .py(px(10.))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(nyaterm_ui::icons::mono_icon(
                    icon_path,
                    rgb(palette.text_muted).into(),
                    14.,
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight(700.))
                        .text_color(rgb(palette.text))
                        .child(title),
                )
                .children(action),
        )
        .child(child)
}

fn resource_info_cell(
    palette: nyaterm_ui::ThemePalette,
    label: String,
    value: impl Into<String>,
) -> gpui::Div {
    div()
        .min_w_0()
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(palette.text_dimmed))
                .child(label),
        )
        .child(
            div()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(12.))
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text))
                .overflow_hidden()
                .child(truncate_preview(&value.into(), 42)),
        )
}

fn resource_ring_gauge(
    palette: nyaterm_ui::ThemePalette,
    id: &'static str,
    percent: Option<f64>,
    label: String,
) -> gpui::Div {
    let ratio = (percent.unwrap_or(0.) / 100.).clamp(0., 1.);
    let track = rgb(palette.border);
    let accent = usage_color(palette, ratio);
    div()
        .relative()
        .size(px(56.))
        .rounded_full()
        .bg(rgb(palette.surface))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .child(NyaRingGauge::new(id, ratio, track.into(), accent))
                .absolute()
                .inset_0(),
        )
        .child(
            div()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(12.))
                .font_weight(FontWeight(700.))
                .text_color(usage_color(palette, ratio))
                .child(label),
        )
}

fn resource_load_badge(palette: nyaterm_ui::ThemePalette, label: String, value: f64) -> gpui::Div {
    div()
        .min_w_0()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.input))
        .px_2()
        .py(px(6.))
        .text_center()
        .child(
            div()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(12.))
                .font_weight(FontWeight(700.))
                .text_color(rgb(palette.text))
                .overflow_hidden()
                .child(format!("{value:.2}")),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(px(9.))
                .text_color(rgb(palette.text_dimmed))
                .overflow_hidden()
                .child(label),
        )
}

fn resource_metric_chip(
    palette: nyaterm_ui::ThemePalette,
    label: String,
    value: String,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(palette.text_dimmed))
                .child(label),
        )
        .child(
            div()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(11.))
                .text_color(rgb(palette.text_muted))
                .child(value),
        )
}

fn resource_disk_row(
    palette: nyaterm_ui::ThemePalette,
    mount: &str,
    total: u64,
    available: u64,
    use_percent: u32,
    available_label: String,
    position: ResourceRowPosition,
) -> gpui::Div {
    let ResourceRowPosition { first, last } = position;
    let ratio = use_percent as f64 / 100.;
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
                        .text_size(px(12.))
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .overflow_hidden()
                        .child(truncate_preview(mount, 42)),
                )
                .child(
                    div()
                        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                        .text_size(px(12.))
                        .font_weight(FontWeight(700.))
                        .text_color(usage_color(palette, ratio))
                        .child(format!("{use_percent}%")),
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
                        .text_size(px(10.))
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

fn resource_empty_value(palette: nyaterm_ui::ThemePalette) -> gpui::Div {
    div()
        .py_2()
        .text_size(px(12.))
        .text_color(rgb(palette.text_dimmed))
        .child("-")
}

fn resource_details_toggle(
    palette: nyaterm_ui::ThemePalette,
    id: &'static str,
    label: String,
    expanded: bool,
    action: fn() -> RemoteMonitorAction,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::Div {
    let button = NyaButton::new(id, label)
        .variant(NyaButtonVariant::Ghost)
        .small()
        .compact()
        .height(px(24.))
        .text_size(px(11.))
        .text_color(rgb(palette.text_muted))
        .icon(if expanded {
            "icons/chevron-down.svg"
        } else {
            "icons/menu/chevron-right.svg"
        })
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.dispatch(action(), cx);
        }));
    div()
        .debug_selector(move || format!("{id}-trigger"))
        .flex()
        .flex_none()
        .child(button)
}

fn cpu_core_details(palette: nyaterm_ui::ThemePalette, per_core: &[CpuCoreUsage]) -> gpui::Div {
    div()
        .debug_selector(|| "stats-cpu-details".to_string())
        .flex()
        .flex_col()
        .gap_1()
        .pt_1()
        .children(
            per_core
                .iter()
                .map(|core| cpu_core_row(palette, core.id, core.usage)),
        )
}

fn optional_resource_bytes(value: Option<u64>) -> String {
    value
        .map(format_resource_bytes)
        .unwrap_or_else(|| "—".to_string())
}

fn memory_swap_value(memory: &MemoryInfo) -> String {
    if memory.swap_total == Some(0) {
        t!("resourceMonitor.swapDisabled").to_string()
    } else {
        format!(
            "{} / {}",
            optional_resource_bytes(memory.swap_used),
            optional_resource_bytes(memory.swap_total)
        )
    }
}

fn memory_details(palette: nyaterm_ui::ThemePalette, memory: &MemoryInfo) -> gpui::Div {
    let rows = [
        (
            t!("resourceMonitor.memoryFree").to_string(),
            optional_resource_bytes(memory.free),
        ),
        (
            t!("resourceMonitor.memoryBuffers").to_string(),
            optional_resource_bytes(memory.buffers),
        ),
        (
            t!("resourceMonitor.memoryShared").to_string(),
            optional_resource_bytes(memory.shared),
        ),
    ];
    div()
        .debug_selector(|| "stats-memory-details".to_string())
        .flex()
        .flex_col()
        .gap_1()
        .pt_1()
        .children(rows.into_iter().map(|(label, value)| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(px(11.))
                .text_color(rgb(palette.text_muted))
                .child(label)
                .child(
                    div()
                        .font_family(gpui_code_font_family())
                        .text_right()
                        .child(value),
                )
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(11.))
                        .text_color(rgb(palette.text_muted))
                        .child(t!("resourceMonitor.memorySwap").to_string())
                        .child(
                            div()
                                .font_family(gpui_code_font_family())
                                .text_right()
                                .child(memory_swap_value(memory)),
                        ),
                )
                .when_some(
                    memory
                        .swap_total
                        .filter(|total| *total > 0)
                        .zip(memory.swap_used),
                    |this, (total, used)| {
                        this.child(resource_progress_bar(palette, used as f64 / total as f64))
                    },
                ),
        )
}

fn cpu_core_row(palette: nyaterm_ui::ThemePalette, index: u32, usage: f64) -> gpui::Div {
    let ratio = (usage / 100.).clamp(0., 1.);
    div()
        .h(px(22.))
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .w(px(24.))
                .text_right()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(10.))
                .text_color(rgb(palette.text_muted))
                .child(format!("cpu{index}")),
        )
        .child(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(usage_color(palette, ratio)),
        )
        .child(div().flex_1().child(resource_progress_bar(palette, ratio)))
        .child(
            div()
                .w(px(44.))
                .text_right()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(10.))
                .text_color(rgb(palette.text_muted))
                .child(format!("{usage:.1}%")),
        )
}

#[cfg(test)]
mod tests {

    use super::{
        build_gpu_summary, build_npu_summary, format_memory_mb, format_resource_bytes,
        format_resource_percent, format_resource_rate, format_resource_uptime, format_temperature,
        memory_swap_value, optional_resource_bytes,
    };
    use nyaterm_remote_ops::ascend_npu::{RemoteNpu, RemoteNpuOverview};
    use nyaterm_remote_ops::gpu::{RemoteGpu, RemoteGpuOverview};

    #[test]
    fn memory_details_format_unknown_zero_and_swap_separately() {
        use nyaterm_remote_ops::stats::MemoryInfo;

        nyaterm_i18n::preload().unwrap();
        assert_eq!(optional_resource_bytes(None), "—");
        assert_eq!(optional_resource_bytes(Some(0)), format_resource_bytes(0));
        assert_eq!(memory_swap_value(&MemoryInfo::default()), "— / —");
        assert_eq!(
            memory_swap_value(&MemoryInfo {
                swap_total: Some(0),
                swap_used: Some(0),
                ..Default::default()
            }),
            rust_i18n::t!("resourceMonitor.swapDisabled").to_string(),
        );
        assert_eq!(
            memory_swap_value(&MemoryInfo {
                swap_total: Some(4096),
                swap_used: Some(1024),
                ..Default::default()
            }),
            format!(
                "{} / {}",
                format_resource_bytes(1024),
                format_resource_bytes(4096)
            ),
        );
    }

    #[test]
    fn uptime_under_a_day_shows_hours_and_minutes_not_zero_days() {
        assert_eq!(format_resource_uptime(3_900), "1h 5m");
        assert_eq!(format_resource_uptime(600), "10m");
        assert!(!format_resource_uptime(3_900).contains('0'));
    }

    fn gpu(index: u32, used: u64, total: u64, temp: Option<f64>, util: Option<f64>) -> RemoteGpu {
        RemoteGpu {
            index,
            uuid: format!("gpu-{index}"),
            name: format!("GPU {index}"),
            temperature_c: temp,
            utilization_gpu_percent: util,
            utilization_memory_percent: None,
            memory_total_mb: total,
            memory_used_mb: used,
            memory_free_mb: total.saturating_sub(used),
            power_draw_w: None,
            power_limit_w: None,
            fan_speed_percent: None,
            pstate: String::new(),
        }
    }

    fn npu(
        index: u32,
        chip_id: u32,
        used: u64,
        total: u64,
        temp: Option<f64>,
        util: Option<f64>,
    ) -> RemoteNpu {
        RemoteNpu {
            index,
            chip_id,
            physical_id: None,
            device_key: format!("npu-{index}-{chip_id}"),
            name: format!("NPU {index}:{chip_id}"),
            health: String::new(),
            bus_id: String::new(),
            temperature_c: temp,
            utilization_aicore_percent: util,
            utilization_memory_percent: None,
            memory_total_mb: total,
            memory_used_mb: used,
            memory_free_mb: total.saturating_sub(used),
            memory_kind: "HBM".to_string(),
            hbm_total_mb: None,
            hbm_used_mb: None,
            power_draw_w: None,
        }
    }

    #[test]
    fn accelerator_summaries_and_formatters_cover_empty_optional_values() {
        let gpu_summary = build_gpu_summary(&RemoteGpuOverview {
            available: true,
            gpus: vec![
                gpu(0, 1536, 4096, Some(42.), Some(70.)),
                gpu(1, 512, 2048, None, None),
            ],
            ..Default::default()
        });
        assert_eq!(gpu_summary.count, 2);
        assert_eq!(gpu_summary.max_utilization, 70.);
        assert_eq!(gpu_summary.max_temperature, Some(42.));
        assert_eq!(gpu_summary.memory_used_mb, 2048);
        assert_eq!(gpu_summary.memory_total_mb, 6144);

        let npu_summary = build_npu_summary(&RemoteNpuOverview {
            available: true,
            npus: vec![
                npu(0, 0, 1024, 2048, Some(39.), Some(12.)),
                npu(1, 0, 2048, 4096, Some(55.), None),
            ],
            ..Default::default()
        });
        assert_eq!(npu_summary.count, 2);
        assert_eq!(npu_summary.max_aicore, Some(12.));
        assert_eq!(npu_summary.max_temperature, Some(55.));
        assert_eq!(npu_summary.memory_used_mb, 3072);
        assert_eq!(npu_summary.memory_total_mb, 6144);

        assert_eq!(format_memory_mb(512), "512 MiB");
        assert_eq!(format_memory_mb(1536), "1.5 GiB");
        assert_eq!(format_temperature(None), "-");
    }

    #[test]
    fn resource_formatters_match_tauri_precision_and_warmup_placeholders() {
        assert_eq!(format_resource_bytes(0), "0 B");
        assert_eq!(format_resource_bytes(95_596_000_000), "89.0 GiB");
        assert_eq!(format_resource_bytes(135_291_469_824), "126 GiB");
        assert_eq!(format_resource_rate(0.), "0 B/s");
        assert_eq!(format_resource_rate(4.6 * 1024.), "4.6 KiB/s");
        assert_eq!(format_resource_percent(None), "--");
        assert_eq!(format_resource_percent(Some(23.2)), "23%");
    }
}

#[cfg(test)]
mod responsive_tests {
    use super::{accelerator_detail_grid, accelerator_summary_grid};
    use crate::test_support::TestAppCleanup;
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, size};

    struct Host;
    impl Render for Host {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let width = f32::from(window.viewport_size().width);
            let palette = nyaterm_ui::theme_palette("dark");
            div()
                .w_full()
                .min_w_0()
                .p(px(10.))
                .flex()
                .flex_col()
                .gap_2()
                .child(accelerator_summary_grid(
                    palette,
                    width,
                    vec![
                        ("Memory", "123456 MiB / 999999 MiB".into()),
                        ("Utilization", "100%".into()),
                    ],
                ))
                .child(accelerator_detail_grid(
                    palette,
                    width,
                    vec![
                        ("UUID", "abcdef0123456789".repeat(32)),
                        ("Power", "400 W / 500 W".into()),
                    ],
                ))
        }
    }

    #[test]
    fn accelerator_process_viewport_reaches_the_last_row_without_spacers() {
        use super::{
            ACCELERATOR_PROCESS_ROW_HEIGHT_PX, ACCELERATOR_PROCESS_VIEWPORT_ROWS,
            accelerator_process_list_height, accelerator_visible_window,
        };
        let items: Vec<_> = (0..100).collect();
        assert_eq!(
            accelerator_visible_window(&items, 0),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert_eq!(
            accelerator_visible_window(&items, 1),
            vec![1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            accelerator_visible_window(&items, usize::MAX),
            vec![94, 95, 96, 97, 98, 99]
        );
        assert_eq!(
            accelerator_process_list_height(items.len(), nyaterm_ui::sizing::UiMetrics::default()),
            ACCELERATOR_PROCESS_ROW_HEIGHT_PX * ACCELERATOR_PROCESS_VIEWPORT_ROWS as f32
        );
        assert!(accelerator_visible_window::<usize>(&[], 10).is_empty());
    }

    #[test]
    fn accelerator_identifiers_wrap_at_narrow_widths_and_scale_factors() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (_, vcx) = cx.add_window_view(|_, _| Host);
        for scale in [1., 1.5, 2.] {
            vcx.simulate_scale_factor_change(scale);
            for width in [
                200., 280., 320., 359., 360., 430., 519., 520., 540., 600., 720.,
            ] {
                vcx.simulate_resize(size(px(width), px(1600.)));
                vcx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                vcx.run_until_parked();
                let value = vcx
                    .debug_bounds("accelerator-detail-value-0")
                    .expect("identifier rendered");
                assert!(
                    value.right() <= px(width),
                    "identifier overflow at {width}/{scale}: {value:?}"
                );
                assert!(value.size.height > px(24.), "identifier must wrap");
            }
        }
    }
}

#[cfg(test)]
mod login_users_view_tests {
    use super::{login_users_action, resource_section_card_with_action};
    use crate::test_support::TestAppCleanup;
    use gpui::{
        Context, IntoElement, Modifiers, Render, ScrollDelta, ScrollEvent, TestAppContext, Window,
        div, point, prelude::*, px, size,
    };
    use nyaterm_remote_ops::stats::{
        LoggedInSession, LoggedInUser, LoggedInUsersStatus, RemoteStats,
    };

    struct Host {
        theme: &'static str,
        users: usize,
        detailed: bool,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = nyaterm_ui::theme_palette(self.theme);
            let stats = RemoteStats {
                users_status: LoggedInUsersStatus::Available,
                users: (0..self.users)
                    .map(|i| LoggedInUser {
                        name: format!("user-{i:04}-{}", "long".repeat(40)),
                        sessions: 2,
                    })
                    .collect(),
                login_sessions: if self.detailed {
                    (0..self.users * 2)
                        .map(|i| LoggedInSession {
                            name: format!("user-{:04}-{}", i / 2, "long".repeat(40)),
                            terminal: format!("pts/{i}-{}", "long".repeat(20)),
                            login_time: if i % 2 == 0 {
                                "2026-11-01 23:37".into()
                            } else {
                                String::new()
                            },
                            source: (i % 2 == 0).then(|| "very-long-hostname.example".repeat(10)),
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                ..Default::default()
            };
            div().size_full().p(px(10.)).child(
                div().w(px(180.)).child(resource_section_card_with_action(
                    palette,
                    "icons/conn/server.svg",
                    "System".into(),
                    Some(login_users_action(&stats, palette)),
                    div()
                        .debug_selector(|| "login-system-body".to_string())
                        .h(px(70.))
                        .child("hostname / architecture / OS / uptime"),
                )),
            )
        }
    }

    #[test]
    fn compact_login_entry_and_popover_fit_narrow_cards_in_both_themes() {
        for theme in ["dark", "light"] {
            for (users, detailed, width, scale) in [
                (0, true, 360., 1.),
                (1, true, 360., 1.),
                (100, true, 360., 1.),
                (1, false, 360., 1.),
                (1, true, 400., 1.5),
                (100, true, 400., 1.5),
                (1, true, 480., 2.),
                (100, true, 480., 2.),
            ] {
                // Fractional DPI can round child edges by a device pixel.
                let tolerance = px(1. / scale);
                let mut cx = TestAppContext::single();
                let _cleanup = TestAppCleanup::new(&cx);
                cx.update(|cx| {
                    nyaterm_ui::apply_component_theme(
                        nyaterm_ui::theme_palette(theme),
                        gpui::font("Arial"),
                        px(12.),
                        cx,
                    )
                });
                let (_, vcx) = cx.add_window_view(|_, _| Host {
                    theme,
                    users,
                    detailed,
                });
                vcx.simulate_scale_factor_change(scale);
                vcx.simulate_resize(size(px(width), px(400.)));
                vcx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                vcx.run_until_parked();
                let trigger = vcx
                    .debug_bounds("stats-login-users-trigger")
                    .expect("users entry");
                assert!(trigger.right() <= px(190.));
                assert!(trigger.size.width <= px(65.));
                vcx.simulate_click(trigger.center(), Modifiers::default());
                vcx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                vcx.run_until_parked();
                let popup = vcx
                    .debug_bounds("stats-login-users-popover")
                    .expect("opened popover");
                assert!(popup.left() + tolerance >= px(0.));
                assert!(popup.right() <= px(width) + tolerance);
                assert!(popup.bottom() <= px(400.) + tolerance);
                assert!(popup.size.height <= px(360.));
                assert_eq!(popup.size.width, px(320.));
                if detailed && users > 0 {
                    let first = vcx.debug_bounds("stats-login-session-0").unwrap();
                    assert!(first.size.height >= px(40.));
                    assert!(first.left() + tolerance >= popup.left());
                    assert!(first.right() <= popup.right() + tolerance);
                    for field in [
                        "stats-login-name-0",
                        "stats-login-terminal-0",
                        "stats-login-time-0",
                        "stats-login-source-0",
                    ] {
                        let bounds = vcx.debug_bounds(field).unwrap();
                        assert!(
                            bounds.left() + tolerance >= first.left(),
                            "{field}: {bounds:?}"
                        );
                        assert!(
                            bounds.right() <= first.right() + tolerance,
                            "{field}: {bounds:?}"
                        );
                    }
                    if users == 100 {
                        let last_before = vcx.debug_bounds("stats-login-session-199").unwrap();
                        assert!(last_before.bottom() > popup.bottom());
                        vcx.simulate_event(ScrollEvent {
                            position: first.center(),
                            delta: ScrollDelta::Pixels(point(px(0.), px(-20_000.))),
                            ..Default::default()
                        });
                        vcx.update(|window, cx| {
                            _ = window.draw(cx);
                        });
                        vcx.run_until_parked();
                        let last_after = vcx.debug_bounds("stats-login-session-199").unwrap();
                        assert!(
                            last_after.top() < last_before.top(),
                            "{last_before:?} -> {last_after:?}"
                        );
                        assert!(last_after.bottom() <= popup.bottom() + tolerance);
                    }
                }
                vcx.simulate_click(point(px(width - 10.), px(390.)), Modifiers::default());
                vcx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                vcx.run_until_parked();
                assert!(vcx.debug_bounds("stats-login-users-popover").is_none());
            }
        }
    }
}
