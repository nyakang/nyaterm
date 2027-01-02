use super::charts::{render_load_trend_chart, render_network_trend_chart};
use super::{
    AnyElement, Bounds, DashboardAction, DashboardActions, DashboardSnapshot, FontWeight,
    LOCAL_TARGET_ID, MAX_HISTORY, MonitoringDashboard, MonitoringDashboardTarget, MonitoringSample,
    MouseButton, NyaButton, NyaIconButton, Pixels, Rc, SharedString, ThemePalette, canvas,
    card_metric_tile, div, gpui_code_font_family, monitoring_status, monitoring_status_pill, px,
    responsive_monitoring_card_columns, rgb, t, target_icon_badge,
};
use gpui::prelude::*;
use nyaterm_ui::NyaScrollable;
use nyaterm_ui::visual::radius;
fn render_card_footer(
    state: &DashboardSnapshot,
    sample: Option<&MonitoringSample>,
    error: Option<&str>,
    running: bool,
    interval_secs: u32,
    retry_id: String,
    actions: &DashboardActions,
) -> gpui::Div {
    let palette = state.palette;
    let format_history_timestamp_ms = state.timestamp;
    if let Some(err_msg) = error {
        let (err_bg, err_border, err_fg) = palette.tinted_surface(0xef4444, 0.12);
        return div()
            .px_2p5()
            .py_1p5()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(err_border))
            .bg(rgb(err_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(err_fg))
                    .child(err_msg.to_string()),
            )
            .when(running, |bar| {
                bar.child(
                    div()
                        .flex_none()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NyaButton::new(
                                format!("monitoring-retry-{retry_id}"),
                                t!("common.retry"),
                            )
                            .small()
                            .icon("icons/fe/refresh.svg")
                            .on_click(actions.click(DashboardAction::Retry(retry_id))),
                        ),
                )
            });
    }

    let status_text = match sample {
        Some(sample) => format!(
            "{} {}",
            t!("monitoring.updated"),
            format_history_timestamp_ms(sample.updated_at_ms)
        ),
        None if running => t!("monitoring.waiting").to_string(),
        None => t!("monitoring.stopped").to_string(),
    };

    div()
        .pt_0p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_dimmed))
        .child(
            div()
                .font_family(gpui_code_font_family())
                .child(status_text),
        )
        .child(
            div()
                .font_family(gpui_code_font_family())
                .child(t!("monitoring.secondsValue", value = interval_secs)),
        )
}

pub(super) fn render_cards_grid(
    state: &Rc<DashboardSnapshot>,

    dashboard: MonitoringDashboard,
    targets: Vec<MonitoringDashboardTarget>,
    running: bool,
    actions: &DashboardActions,
) -> AnyElement {
    let palette = state.palette;
    let columns = state.columns.max(1);
    let dispatch = actions.0.clone();
    let width_tracker = canvas(
        move |bounds: Bounds<Pixels>, _window, cx| {
            let next_columns = responsive_monitoring_card_columns(f32::from(bounds.size.width));
            if columns != next_columns {
                let dispatch = dispatch.clone();
                cx.defer(move |cx| dispatch(DashboardAction::Columns(next_columns), None, cx));
            }
        },
        |_bounds, _state, _window, _cx| {},
    )
    .absolute()
    .inset_0()
    .size_full();

    let mut rows = Vec::new();
    for chunk in targets.chunks(columns) {
        let mut grid_row = div().w_full().grid().grid_cols(columns as u16).gap_3();
        for target in chunk {
            grid_row = grid_row.child(render_target_card(
                state, &dashboard, target, running, palette, actions,
            ));
        }
        for _ in chunk.len()..columns {
            grid_row = grid_row.child(div().w_full().min_w_0());
        }
        rows.push(grid_row);
    }

    div()
        .id("monitoring-dashboard-cards-shell")
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(width_tracker)
        .child(
            div()
                .id("monitoring-dashboard-cards")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .children(rows),
        )
        .into_any_element()
}

fn render_target_card(
    state: &Rc<DashboardSnapshot>,

    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    palette: ThemePalette,
    actions: &DashboardActions,
) -> AnyElement {
    let row = &state.targets[&target.connection_id];
    let sample = row.sample.as_ref();
    let history = row.history.as_slice();
    let (status_label, status_color) = monitoring_status(sample, running);
    let name = row.name.clone();
    let endpoint = row.endpoint.clone();
    let hovered = row.hovered;
    let hover_id = target.connection_id.clone();
    let open_id = target.connection_id.clone();
    let dbl_open_id = target.connection_id.clone();
    let retry_id = target.connection_id.clone();
    let can_open_terminal = target.connection_id == LOCAL_TARGET_ID || row.icon.is_some();
    let error = sample.and_then(|sample| sample.error.as_deref());

    let mut metric_tiles = Vec::with_capacity(5);
    metric_tiles.push(card_metric_tile(
        palette,
        t!("monitoring.cpu"),
        sample.and_then(|s| s.cpu),
    ));
    metric_tiles.push(card_metric_tile(
        palette,
        t!("monitoring.memory"),
        sample.and_then(|s| s.memory),
    ));
    metric_tiles.push(card_metric_tile(
        palette,
        t!("monitoring.disk"),
        sample.and_then(|s| s.disk),
    ));
    if dashboard.metrics.gpu {
        metric_tiles.push(card_metric_tile(
            palette,
            t!("monitoring.gpu"),
            sample.and_then(|s| s.gpu),
        ));
    }
    if dashboard.metrics.npu {
        metric_tiles.push(card_metric_tile(
            palette,
            t!("monitoring.npu"),
            sample.and_then(|s| s.npu),
        ));
    }
    let tile_cols = if metric_tiles.len() == 4 { 2 } else { 3 };

    let border_color = if error.is_some() && running {
        let (_, err_border, _) = palette.tinted_surface(0xef4444, 0.35);
        err_border
    } else if hovered {
        palette.primary
    } else {
        palette.border
    };

    let window_secs = (MAX_HISTORY as u32).saturating_mul(dashboard.interval_secs);
    let window_label = if window_secs >= 60 && window_secs.is_multiple_of(60) {
        format!("{}m", window_secs / 60)
    } else {
        format!("{window_secs}s")
    };

    div()
        .id(SharedString::from(format!(
            "monitoring-card-{}",
            target.connection_id
        )))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_3p5()
        .rounded(radius::CARD)
        .border_1()
        .border_color(rgb(border_color))
        .bg(rgb(palette.surface))
        .on_hover(actions.hover(hover_id))
        .on_click(actions.double_click(dbl_open_id))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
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
                                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                        .font_weight(FontWeight(600.))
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
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(monitoring_status_pill(palette, status_label, status_color))
                        .when(can_open_terminal, |buttons| {
                            buttons.child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        NyaIconButton::new(
                                            format!(
                                                "monitoring-card-open-{}",
                                                target.connection_id
                                            ),
                                            "icons/conn/terminal.svg",
                                        )
                                        .icon_size(px(14.))
                                        .tooltip(t!("monitoring.openTerminal"))
                                        .on_click(actions.click(DashboardAction::Open(open_id))),
                                    ),
                            )
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                .grid()
                .grid_cols(tile_cols)
                .gap_2()
                .children(metric_tiles),
        )
        .child(render_load_trend_chart(
            palette,
            &target.connection_id,
            history,
            sample,
            &window_label,
        ))
        .child(render_network_trend_chart(
            palette,
            &target.connection_id,
            history,
            sample,
        ))
        .child(render_card_footer(
            state,
            sample,
            error,
            running,
            dashboard.interval_secs,
            retry_id,
            actions,
        ))
        .into_any_element()
}
