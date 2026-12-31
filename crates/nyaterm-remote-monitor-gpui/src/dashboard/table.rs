use super::{
    AnyElement, Arc, DashboardAction, DashboardActions, DashboardSnapshot, FontWeight,
    LOCAL_TARGET_ID, MonitoringDashboard, MonitoringDashboardTarget, MonitoringSortDirection,
    MonitoringSortKey, MouseButton, NyaHorizontalScrollbar, NyaIconButton, NyaTooltip,
    NyaUniformListScrollbar, Rc, SharedString, ThemePalette, div, format_percent,
    gpui_code_font_family, monitoring_rate, monitoring_row_fills, monitoring_status,
    monitoring_status_pill, px, resource_progress_bar, rgb, t, target_icon_badge, uniform_list,
    usage_text_color,
};
use gpui::prelude::*;
const MONITORING_TABLE_ROW_HEIGHT: f32 = 54.;
const MONITORING_SCROLLBAR_TRACK_WIDTH: f32 = 12.;

const COL_HOST_WIDTH: f32 = 264.;
const COL_STATUS_WIDTH: f32 = 104.;
const COL_METRIC_WIDTH: f32 = 112.;
const COL_NETWORK_WIDTH: f32 = 148.;
const COL_UPDATED_WIDTH: f32 = 116.;
const COL_ACTIONS_WIDTH: f32 = 84.;

pub(super) fn render_list_table(
    state: &Rc<DashboardSnapshot>,

    dashboard: MonitoringDashboard,
    targets: Vec<MonitoringDashboardTarget>,
    running: bool,
    actions: &DashboardActions,
) -> AnyElement {
    let palette = state.palette;
    let show_gpu = dashboard.metrics.gpu;
    let show_npu = dashboard.metrics.npu;
    let extra_cols = usize::from(show_gpu) + usize::from(show_npu);
    let min_table_width = COL_HOST_WIDTH
        + COL_STATUS_WIDTH
        + COL_METRIC_WIDTH * (3 + extra_cols) as f32
        + COL_NETWORK_WIDTH
        + COL_UPDATED_WIDTH
        + COL_ACTIONS_WIDTH;

    let horizontal_scroll = state.horizontal.clone();
    let vertical_scroll = state.vertical.clone();

    let mut header = div()
        .h(px(34.))
        .w_full()
        .min_w(px(min_table_width))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.section_header))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Host,
            t!("monitoring.host"),
            COL_HOST_WIDTH,
            false,
            actions,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Status,
            t!("monitoring.status"),
            COL_STATUS_WIDTH,
            false,
            actions,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Cpu,
            t!("monitoring.cpu"),
            COL_METRIC_WIDTH,
            false,
            actions,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Memory,
            t!("monitoring.memory"),
            COL_METRIC_WIDTH,
            false,
            actions,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Disk,
            t!("monitoring.disk"),
            COL_METRIC_WIDTH,
            false,
            actions,
        ));
    if show_gpu {
        header = header.child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Gpu,
            t!("monitoring.gpu"),
            COL_METRIC_WIDTH,
            false,
            actions,
        ));
    }
    if show_npu {
        header = header.child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Npu,
            t!("monitoring.npu"),
            COL_METRIC_WIDTH,
            false,
            actions,
        ));
    }
    header = header
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Network,
            t!("monitoring.network"),
            COL_NETWORK_WIDTH,
            false,
            actions,
        ))
        .child(
            div()
                .w(px(COL_UPDATED_WIDTH))
                .flex_none()
                .px_3()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.text_muted))
                .child(t!("monitoring.updated")),
        )
        .child(
            div()
                .ml_auto()
                .w(px(COL_ACTIONS_WIDTH))
                .flex_none()
                .pr_4()
                .text_right()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.text_muted))
                .child(t!("monitoring.actions")),
        );

    let targets: Arc<[MonitoringDashboardTarget]> = targets.into();
    let row_targets = targets.clone();
    let state = state.clone();
    let actions = actions.clone();
    let list = uniform_list(
        "monitoring-dashboard-table-rows",
        row_targets.len(),
        move |range: std::ops::Range<usize>, _, _| {
            range
                .filter_map(|index| row_targets.get(index).map(|target| (index, target)))
                .map(|(index, target)| {
                    render_table_row(
                        &state,
                        index,
                        &dashboard,
                        target,
                        running,
                        min_table_width,
                        &actions,
                    )
                })
                .collect::<Vec<_>>()
        },
    )
    .w_full()
    .flex_1()
    .min_h_0()
    .track_scroll(&vertical_scroll);

    let scrolling_table = div()
        .w_full()
        .min_w(px(min_table_width))
        .h_full()
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(list),
        );

    div()
        .id("monitoring-dashboard-list")
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .id("monitoring-table-horizontal-viewport")
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&horizontal_scroll)
                .child(scrolling_table),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(px(MONITORING_SCROLLBAR_TRACK_WIDTH))
                .bottom_0()
                .child(NyaHorizontalScrollbar::new(
                    "monitoring-table-horizontal-scrollbar",
                    &horizontal_scroll,
                )),
        )
        .child(
            div()
                .absolute()
                .top(px(34.))
                .left_0()
                .right_0()
                .bottom_0()
                .child(NyaUniformListScrollbar::new(
                    "monitoring-table-vertical-scrollbar",
                    &vertical_scroll,
                )),
        )
        .into_any_element()
}

fn sortable_header_cell(
    state: &Rc<DashboardSnapshot>,
    palette: ThemePalette,
    sort_key: MonitoringSortKey,
    label: impl Into<SharedString>,
    width: f32,
    align_right: bool,
    actions: &DashboardActions,
) -> AnyElement {
    let current = state.sort.filter(|s| s.key == sort_key);
    let active = current.is_some();
    let indicator = match current.map(|s| s.direction) {
        Some(MonitoringSortDirection::Asc) => " ↑",
        Some(MonitoringSortDirection::Desc) => " ↓",
        None => " ↕",
    };
    let id = format!("monitoring-sort-{}", sort_key.as_str());
    div()
        .id(SharedString::from(id))
        .w(px(width))
        .h_full()
        .flex_none()
        .px_3()
        .flex()
        .items_center()
        .when(align_right, |cell| cell.justify_end())
        .cursor_pointer()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .font_weight(FontWeight(500.))
        .text_color(rgb(if active {
            palette.primary
        } else {
            palette.text_muted
        }))
        .on_click(actions.click(DashboardAction::Sort(sort_key)))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(format!("{}{indicator}", label.into())),
        )
        .into_any_element()
}

fn render_table_row(
    state: &DashboardSnapshot,
    index: usize,
    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    min_table_width: f32,
    actions: &DashboardActions,
) -> AnyElement {
    let palette = state.palette;
    let fills = monitoring_row_fills(palette);
    let row = &state.targets[&target.connection_id];
    let sample = row.sample.as_ref();
    let (status_label, status_color) = monitoring_status(sample, running);
    let name = row.name.clone();
    let endpoint = row.endpoint.clone();
    let hovered = row.hovered;
    let bg_color = if hovered {
        fills.hover
    } else if index % 2 == 1 {
        fills.stripe
    } else {
        palette.bg
    };

    let hover_id = target.connection_id.clone();
    let dbl_open_id = target.connection_id.clone();
    let open_id = target.connection_id.clone();
    let retry_id = target.connection_id.clone();
    let can_open_terminal = target.connection_id == LOCAL_TARGET_ID || row.icon.is_some();
    let error = sample.and_then(|s| s.error.as_deref()).map(str::to_string);

    let updated_text = if let Some(err) = error.as_ref() {
        err.clone()
    } else if let Some(sample) = sample {
        (state.timestamp)(sample.updated_at_ms)
    } else if running {
        t!("monitoring.collecting").to_string()
    } else {
        "—".to_string()
    };

    let mut row = div()
        .id(SharedString::from(format!(
            "monitoring-row-{}",
            target.connection_id
        )))
        .h(px(MONITORING_TABLE_ROW_HEIGHT))
        .w_full()
        .min_w(px(min_table_width))
        .flex_none()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg((state.surface_color)(bg_color))
        .on_hover(actions.hover(hover_id))
        .on_click(actions.double_click(dbl_open_id))
        .child(
            div()
                .w(px(COL_HOST_WIDTH))
                .flex_none()
                .min_w_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2p5()
                .child(target_icon_badge(row, palette, &target.connection_id))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .font_weight(FontWeight(500.))
                                .text_color(rgb(palette.text))
                                .child(name),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(gpui_code_font_family())
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(endpoint),
                        ),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!(
                    "monitoring-row-status-{}",
                    target.connection_id
                )))
                .w(px(COL_STATUS_WIDTH))
                .flex_none()
                .px_3()
                .flex()
                .items_center()
                .when_some(error.clone(), |cell, err| {
                    cell.tooltip(move |window, cx| NyaTooltip::new(err.clone()).build(window, cx))
                })
                .child(monitoring_status_pill(palette, status_label, status_color)),
        )
        .child(table_metric_cell(palette, sample.and_then(|s| s.cpu)))
        .child(table_metric_cell(palette, sample.and_then(|s| s.memory)))
        .child(table_metric_cell(palette, sample.and_then(|s| s.disk)));

    if dashboard.metrics.gpu {
        row = row.child(table_metric_cell(palette, sample.and_then(|s| s.gpu)));
    }
    if dashboard.metrics.npu {
        row = row.child(table_metric_cell(palette, sample.and_then(|s| s.npu)));
    }

    row = row
        .child(
            div()
                .w(px(COL_NETWORK_WIDTH))
                .flex_none()
                .px_3()
                .flex()
                .flex_col()
                .gap_0p5()
                .font_family(gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(rgb(palette.primary))
                        .child(format!(
                            "↓ {}",
                            monitoring_rate(sample.map_or(0., |s| s.rx))
                        )),
                )
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(rgb(palette.success))
                        .child(format!(
                            "↑ {}",
                            monitoring_rate(sample.map_or(0., |s| s.tx))
                        )),
                ),
        )
        .child(
            div()
                .w(px(COL_UPDATED_WIDTH))
                .flex_none()
                .px_3()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if error.is_some() {
                    0xfb7185
                } else {
                    palette.text_muted
                }))
                .child(updated_text),
        )
        .child(
            div()
                .ml_auto()
                .w(px(COL_ACTIONS_WIDTH))
                .flex_none()
                .pr_4()
                .flex()
                .items_center()
                .justify_end()
                .gap_1()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(error.is_some() && running, |cell| {
                    cell.child(
                        NyaIconButton::new(
                            format!("monitoring-retry-row-{retry_id}"),
                            "icons/fe/refresh.svg",
                        )
                        .icon_size(px(14.))
                        .tooltip(t!("common.retry"))
                        .on_click(actions.click(DashboardAction::Retry(retry_id))),
                    )
                })
                .when(can_open_terminal, |cell| {
                    cell.child(
                        NyaIconButton::new(
                            format!("monitoring-open-row-{}", target.connection_id),
                            "icons/conn/terminal.svg",
                        )
                        .icon_size(px(14.))
                        .tooltip(t!("monitoring.openTerminal"))
                        .on_click(actions.click(DashboardAction::Open(open_id))),
                    )
                }),
        );

    row.into_any_element()
}

fn table_metric_cell(palette: ThemePalette, value: Option<f64>) -> gpui::Div {
    let ratio = value.unwrap_or(0.).clamp(0., 100.) / 100.;
    div()
        .w(px(COL_METRIC_WIDTH))
        .flex_none()
        .px_3()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .font_family(gpui_code_font_family())
                .font_weight(FontWeight(500.))
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(usage_text_color(palette, value)))
                .child(format_percent(value)),
        )
        .child(resource_progress_bar(palette, ratio))
}
