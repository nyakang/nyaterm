use super::{format_resource_percent, usage_color};
use gpui::{FontWeight, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::plot::{NyaLinePlot, NyaLinePoint, NyaLineSeries};
use nyaterm_ui::presentation::gpui_code_font_family;
use nyaterm_ui::visual::radius;
use std::sync::Arc;
use std::time::Duration;

const AXIS_WIDTH: f32 = 28.;

#[derive(Clone, Copy)]
pub(super) struct TimeAxis {
    pub range: [f64; 2],
    pub window: Duration,
}

impl TimeAxis {
    fn tick(self, divisor: u64) -> String {
        let seconds = self.window.as_secs() / divisor;
        if seconds > 60 && seconds.is_multiple_of(60) {
            format!("-{}m", seconds / 60)
        } else {
            t!("resourceMonitor.networkSecondsAgo", count = seconds).to_string()
        }
    }

    pub fn recent(self) -> String {
        let seconds = self.window.as_secs();
        if seconds > 60 && seconds.is_multiple_of(60) {
            t!("resourceMonitor.historyMinutes", count = seconds / 60).to_string()
        } else {
            t!("resourceMonitor.recentSeconds", count = seconds).to_string()
        }
    }
}

pub(super) fn percent_chart(
    palette: ThemePalette,
    axis: TimeAxis,
    id: &'static str,
    points: &Arc<[NyaLinePoint]>,
    current: Option<f64>,
    detail: impl IntoElement,
    color: u32,
) -> gpui::Div {
    let plot = NyaLinePlot::new(
        id,
        vec![NyaLineSeries {
            points: points.clone(),
            color: rgb(color).into(),
        }],
        rgb(palette.border).into(),
    )
    .x_range(axis.range)
    .y_max(100.);
    let text = if id == "cpu" {
        super::format_optional_percent_decimal(current)
    } else {
        format_resource_percent(current)
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_2()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(
                    div()
                        .font_family(gpui_code_font_family())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                        .text_color(usage_color(palette, current.unwrap_or_default() / 100.))
                        .child(text),
                )
                .child(detail),
        )
        .child(chart_frame(
            palette,
            axis,
            id,
            plot,
            ["100%", "50%", "0%"].map(String::from),
            points,
        ))
}

pub(super) fn chart_frame(
    palette: ThemePalette,
    axis: TimeAxis,
    id: &'static str,
    plot: NyaLinePlot,
    labels: [String; 3],
    points: &[NyaLinePoint],
) -> gpui::Div {
    // Two isolated points separated by a failed sample cannot draw a segment.
    let has_line = points.windows(2).any(|pair| {
        pair.iter().all(|point| {
            point.x >= axis.range[0] && point.x <= axis.range[1] && point.value.is_some()
        })
    });
    let y_axis = div()
        .w(px(AXIS_WIDTH))
        .flex_none()
        .h_full()
        .py(px(4.))
        .flex()
        .flex_col()
        .justify_between()
        .font_family(gpui_code_font_family())
        .text_right()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_dimmed))
        .children(labels.into_iter().map(|value| div().child(value)));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .debug_selector(move || format!("stats-{id}-chart-frame"))
                .h(px(84.))
                .w_full()
                .flex()
                .gap(px(4.))
                .rounded(radius::SMALL)
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.surface))
                .child(y_axis)
                .child(
                    div()
                        .debug_selector(move || format!("stats-{id}-chart-plot"))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(plot)
                        .when(!has_line, |chart| {
                            chart.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(t!("resourceMonitor.collectingHistory").to_string()),
                            )
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                // Match the frame's border and axis column; the inner padding
                // matches NyaLinePlot's four-pixel paint inset.
                .px(px(1.))
                .flex()
                .gap(px(4.))
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(div().w(px(AXIS_WIDTH)).flex_none())
                .child(
                    div()
                        .debug_selector(move || format!("stats-{id}-chart-ticks"))
                        .flex_1()
                        .min_w_0()
                        .px(px(4.))
                        .grid()
                        .grid_cols(3)
                        .child(div().child(axis.tick(1)))
                        .child(div().text_center().child(axis.tick(2)))
                        .child(
                            div()
                                .text_right()
                                .child(t!("resourceMonitor.networkNow").to_string()),
                        ),
                ),
        )
}
