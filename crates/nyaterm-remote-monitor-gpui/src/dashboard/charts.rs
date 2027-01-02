use super::{
    Arc, MAX_HISTORY, MonitoringSample, NyaLinePlot, NyaLinePoint, NyaLineSeries, ThemePalette,
    div, format_percent, gpui_code_font_family, monitoring_rate, nice_network_scale_kib, px, rgb,
    rgba, t,
};
use gpui::prelude::*;
use nyaterm_ui::visual::radius;
fn fixed_time_points(
    history: &[MonitoringSample],
    extract: impl Fn(&MonitoringSample) -> Option<f64>,
) -> (Arc<[NyaLinePoint]>, bool) {
    let len = history.len();
    let points: Vec<NyaLinePoint> = history
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            // Anchor newest point at x = 0 and older samples into negative slots
            // so the horizontal time scale never stretches as samples arrive.
            let x = (index as isize - len.saturating_sub(1) as isize) as f64;
            NyaLinePoint {
                x,
                value: extract(sample),
            }
        })
        .collect();
    let has_segment = points
        .windows(2)
        .any(|pair| pair[0].value.is_some() && pair[1].value.is_some());
    (points.into(), has_segment)
}

pub(super) fn render_load_trend_chart(
    palette: ThemePalette,
    connection_id: &str,
    history: &[MonitoringSample],
    latest: Option<&MonitoringSample>,
    window_label: &str,
) -> gpui::Div {
    let x_domain = [-((MAX_HISTORY.saturating_sub(1)) as f64), 0.];
    let (cpu_points, cpu_line) = fixed_time_points(history, |s| s.cpu);
    let (mem_points, mem_line) = fixed_time_points(history, |s| s.memory);
    let has_line = cpu_line || mem_line;

    let plot = NyaLinePlot::new(
        format!("monitoring-load-{connection_id}"),
        vec![
            NyaLineSeries {
                points: cpu_points,
                color: rgb(palette.primary).into(),
            },
            NyaLineSeries {
                points: mem_points,
                color: rgb(palette.accent).into(),
            },
        ],
        rgba(palette.hairline_border_rgba()).into(),
    )
    .x_range(x_domain)
    .y_max(100.);

    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(div().child(t!("monitoring.loadTrend")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(series_legend_dot(
                            palette,
                            palette.primary,
                            format!(
                                "{} {}",
                                t!("monitoring.cpu"),
                                format_percent(latest.and_then(|s| s.cpu))
                            ),
                        ))
                        .child(series_legend_dot(
                            palette,
                            palette.accent,
                            format!(
                                "{} {}",
                                t!("monitoring.memory"),
                                format_percent(latest.and_then(|s| s.memory))
                            ),
                        ))
                        .child(
                            div()
                                .font_family(gpui_code_font_family())
                                .text_color(rgb(palette.text_dimmed))
                                .child(window_label.to_string()),
                        ),
                ),
        )
        .child(chart_box(palette, plot, has_line))
}

pub(super) fn render_network_trend_chart(
    palette: ThemePalette,
    connection_id: &str,
    history: &[MonitoringSample],
    latest: Option<&MonitoringSample>,
) -> gpui::Div {
    let x_domain = [-((MAX_HISTORY.saturating_sub(1)) as f64), 0.];
    let (rx_points, rx_line) = fixed_time_points(history, |s| Some(s.rx / 1024.));
    let (tx_points, tx_line) = fixed_time_points(history, |s| Some(s.tx / 1024.));
    let has_line = rx_line || tx_line;

    let peak_kib = history
        .iter()
        .map(|s| s.rx.max(s.tx) / 1024.)
        .fold(0.0_f64, f64::max);
    let scale_kib = nice_network_scale_kib(peak_kib);

    let plot = NyaLinePlot::new(
        format!("monitoring-net-{connection_id}"),
        vec![
            NyaLineSeries {
                points: rx_points,
                color: rgb(palette.primary).into(),
            },
            NyaLineSeries {
                points: tx_points,
                color: rgb(palette.success).into(),
            },
        ],
        rgba(palette.hairline_border_rgba()).into(),
    )
    .x_range(x_domain)
    .y_max(scale_kib);

    let rx_now = monitoring_rate(latest.map_or(0., |s| s.rx));
    let tx_now = monitoring_rate(latest.map_or(0., |s| s.tx));
    let scale_label = monitoring_rate(scale_kib * 1024.);

    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(div().child(t!("monitoring.network")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_family(gpui_code_font_family())
                        .child(
                            div()
                                .text_color(rgb(palette.primary))
                                .child(format!("↓ {rx_now}")),
                        )
                        .child(
                            div()
                                .text_color(rgb(palette.success))
                                .child(format!("↑ {tx_now}")),
                        )
                        .child(
                            div()
                                .text_color(rgb(palette.text_dimmed))
                                .child(t!("monitoring.scalePeak", value = scale_label)),
                        ),
                ),
        )
        .child(chart_box(palette, plot, has_line))
}

fn series_legend_dot(palette: ThemePalette, color: u32, text: String) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .font_family(gpui_code_font_family())
        .text_color(rgb(palette.text_muted))
        .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
        .child(text)
}

fn chart_box(palette: ThemePalette, plot: NyaLinePlot, has_line: bool) -> gpui::Div {
    div()
        .relative()
        .h(px(56.))
        .w_full()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .child(plot)
        .when(!has_line, |frame| {
            frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(t!("monitoring.collecting")),
            )
        })
}
