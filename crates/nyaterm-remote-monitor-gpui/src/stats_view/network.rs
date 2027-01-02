use super::history_chart::{TimeAxis, chart_frame};
use crate::actions::RemoteMonitorAction;
use nyaterm_ui::visual::radius;

use gpui::{
    Context, Entity, FontWeight, Hsla, IntoElement, ScrollHandle, div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_remote_ops::stats::{NetworkInfo, NetworkRateStatus};
use nyaterm_ui::plot::{NyaLinePlot, NyaLineSeries};
use nyaterm_ui::{
    NYA_FORM_CONTROL_HEIGHT_PX, NyaCollapsible, NyaScrollable, NyaSelect, NyaSelectState,
    NyaTooltip,
};

use super::{format_resource_rate, resource_section_card_with_action};
use crate::panels::RemoteMonitorPanel;
use crate::presentation::StatsPresentationState;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::icons::mono_icon;
use nyaterm_ui::presentation::gpui_code_font_family;

const NETWORK_INTERFACE_ROW_HEIGHT_PX: f32 = 24.;
const NETWORK_INTERFACE_VISIBLE_ROWS: usize = 5;

pub(super) fn resource_network_card(
    palette: ThemePalette,
    state: &StatsPresentationState,
    select: &Entity<NyaSelectState>,
    scroll: &ScrollHandle,
    axis: TimeAxis,
    cx: &mut Context<RemoteMonitorPanel>,
) -> gpui::Div {
    let has_interfaces = state
        .data
        .as_ref()
        .is_some_and(|stats| !stats.networks.is_empty());
    let action = has_interfaces.then(|| {
        div()
            .w(px(120.))
            .min_w_0()
            .h(px(NYA_FORM_CONTROL_HEIGHT_PX))
            .child(NyaSelect::new(select).appearance(false))
            .into_any_element()
    });
    let rx_color: Hsla = rgb(0x3b82f6).into();
    let tx_color: Hsla = rgb(0x22c55e).into();
    let traffic = state.network_traffic();
    let body = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .debug_selector(|| "stats-network-metrics".to_string())
                .grid()
                .grid_cols(2)
                .gap_2()
                .child(network_metric(
                    palette,
                    t!("resourceMonitor.receiveRx").to_string(),
                    traffic.as_ref().map(|rate| rate.rx_bytes_per_sec),
                    "icons/arrow-down.svg",
                    rx_color,
                ))
                .child(network_metric(
                    palette,
                    t!("resourceMonitor.transmitTx").to_string(),
                    traffic.as_ref().map(|rate| rate.tx_bytes_per_sec),
                    "icons/fe/up.svg",
                    tx_color,
                )),
        )
        .when(state.is_trend(), |body| {
            body.child(network_history_chart(
                palette, state, axis, rx_color, tx_color,
            ))
        })
        .child(network_interfaces(
            palette, state, scroll, axis, rx_color, tx_color, cx,
        ));
    resource_section_card_with_action(
        palette,
        "icons/network.svg",
        t!("resourceMonitor.network").to_string(),
        action,
        body,
    )
}

fn rate_text(value: Option<f64>) -> String {
    value
        .map(format_resource_rate)
        .unwrap_or_else(|| "—".to_string())
}

fn network_metric(
    palette: ThemePalette,
    label: String,
    value: Option<f64>,
    arrow: &'static str,
    color: Hsla,
) -> gpui::Div {
    div()
        .min_w_0()
        .rounded(radius::CONTROL)
        .bg(rgb(palette.surface))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(mono_icon(arrow, color, 11.))
                .child(label),
        )
        .child(
            div()
                .font_family(gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(rate_text(value)),
        )
}

fn network_history_chart(
    palette: ThemePalette,
    state: &StatsPresentationState,
    axis: TimeAxis,
    rx_color: Hsla,
    tx_color: Hsla,
) -> gpui::Div {
    let scale = state.charts.network.scale(axis.range);
    let plot = NyaLinePlot::new(
        "stats-network-lines",
        vec![
            NyaLineSeries {
                points: state.charts.network.rx.clone(),
                color: rx_color,
            },
            NyaLineSeries {
                points: state.charts.network.tx.clone(),
                color: tx_color,
            },
        ],
        rgb(palette.border).into(),
    )
    .x_range(scale.x_range)
    .y_max(scale.maximum);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(network_legend("RX", "icons/arrow-down.svg", rx_color))
                        .child(network_legend("TX", "icons/fe/up.svg", tx_color))
                        .child(scale.unit),
                )
                .child(
                    div()
                        .id("stats-network-peak")
                        .child(
                            t!("resourceMonitor.maxRate", value = rate_text(scale.peak))
                                .to_string(),
                        )
                        .tooltip(|window, cx| {
                            NyaTooltip::new(t!("resourceMonitor.networkPeakHint").to_string())
                                .build(window, cx)
                        }),
                ),
        )
        .child(chart_frame(
            palette,
            axis,
            "network",
            plot,
            [scale.maximum, scale.maximum / 2., 0.].map(|value| axis_number(value / scale.divisor)),
            &state.charts.network.rx,
        ))
}

fn axis_number(value: f64) -> String {
    let value = format!("{value:.2}");
    value
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn network_interfaces(
    palette: ThemePalette,
    state: &StatsPresentationState,
    scroll: &ScrollHandle,
    axis: TimeAxis,
    rx_color: Hsla,
    tx_color: Hsla,
    cx: &mut Context<RemoteMonitorPanel>,
) -> NyaCollapsible {
    let count = state.data.as_ref().map_or(0, |stats| stats.networks.len());
    NyaCollapsible::new()
        .open(state.network_interfaces_expanded)
        .w_full()
        .gap_1()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_2()
                .gap_y_1()
                .child(super::resource_details_toggle(
                    palette,
                    "stats-network-interfaces",
                    t!("resourceMonitor.interfaceRates", count = count).to_string(),
                    state.network_interfaces_expanded,
                    || RemoteMonitorAction::ToggleNetworkInterfaces,
                    cx,
                ))
                .when(state.is_trend(), |row| {
                    row.child(
                        div()
                            .debug_selector(|| "stats-network-recent-seconds".to_string())
                            .flex_none()
                            .ml_auto()
                            .whitespace_nowrap()
                            .text_right()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(axis.recent()),
                    )
                }),
        )
        .when(state.network_interfaces_expanded, |collapsible| {
            collapsible.content(network_interface_rates(
                palette, state, scroll, rx_color, tx_color,
            ))
        })
}

fn network_interface_rates(
    palette: ThemePalette,
    state: &StatsPresentationState,
    scroll: &ScrollHandle,
    rx_color: Hsla,
    tx_color: Hsla,
) -> gpui::Div {
    let Some(stats) = state
        .data
        .as_ref()
        .filter(|stats| !stats.networks.is_empty())
    else {
        return div()
            .debug_selector(|| "stats-network-empty".to_string())
            .py_1()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(palette.text_dimmed))
            .child(t!("resourceMonitor.noNetworkInterfaces").to_string());
    };
    let body = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .gap_1()
            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
            .text_color(rgb(palette.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t!("resourceMonitor.networkInterface").to_string()),
            )
            .child(
                div()
                    .w(px(72.))
                    .flex_none()
                    .text_right()
                    .text_color(rx_color)
                    .child("↓ RX"),
            )
            .child(
                div()
                    .w(px(72.))
                    .flex_none()
                    .text_right()
                    .text_color(tx_color)
                    .child("↑ TX"),
            ),
    );
    let rows = div()
        .id("stats-network-interface-rows")
        .w_full()
        .flex()
        .flex_col()
        .children(stats.networks.iter().map(|network| {
            network_interface_row(
                palette,
                network,
                state.selected_network_interface.as_deref(),
                rx_color,
                tx_color,
            )
        }));
    body.child(
        div()
            .debug_selector(|| "stats-network-interface-list".to_string())
            .w_full()
            .map(|viewport| {
                if stats.networks.len() > NETWORK_INTERFACE_VISIBLE_ROWS {
                    viewport
                        .h(px(
                            NETWORK_INTERFACE_VISIBLE_ROWS as f32 * NETWORK_INTERFACE_ROW_HEIGHT_PX
                        ))
                        .child(
                            rows.debug_selector(|| "stats-network-interface-scroll".to_string())
                                .h_full()
                                .overflow_y_scroll()
                                .track_scroll(scroll),
                        )
                        .vertical_scrollbar(scroll)
                } else {
                    viewport.child(rows)
                }
            }),
    )
}

fn network_interface_row(
    palette: ThemePalette,
    network: &NetworkInfo,
    selected: Option<&str>,
    rx_color: Hsla,
    tx_color: Hsla,
) -> gpui::Div {
    let traffic = network.traffic();
    let name = network.nic.clone();
    let hint = match network.rate_status {
        NetworkRateStatus::Available => name.clone(),
        NetworkRateStatus::WarmingUp => format!("{name} · {}", t!("resourceMonitor.sampling")),
        NetworkRateStatus::CounterReset => {
            format!("{name} · {}", t!("resourceMonitor.networkCounterReset"))
        }
        NetworkRateStatus::Interrupted => {
            format!("{name} · {}", t!("resourceMonitor.networkInterrupted"))
        }
        NetworkRateStatus::Unavailable => {
            format!("{name} · {}", t!("resourceMonitor.networkUnavailable"))
        }
    };
    div()
        .debug_selector({
            let name = name.clone();
            move || format!("stats-network-row-{name}")
        })
        .h(px(NETWORK_INTERFACE_ROW_HEIGHT_PX))
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .gap_1()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .rounded(radius::SMALL)
        .when(selected == Some(network.nic.as_str()), |row| {
            row.bg(rgb(palette.surface)).font_weight(FontWeight(600.))
        })
        .child(
            div()
                .id(format!("stats-network-name-{name}"))
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(rgb(palette.text_muted))
                .child(name)
                .tooltip(move |window, cx| NyaTooltip::new(hint.clone()).build(window, cx)),
        )
        .child(
            div()
                .w(px(72.))
                .flex_none()
                .text_right()
                .font_family(gpui_code_font_family())
                .text_color(rx_color)
                .child(rate_text(
                    traffic.as_ref().map(|rate| rate.rx_bytes_per_sec),
                )),
        )
        .child(
            div()
                .w(px(72.))
                .flex_none()
                .text_right()
                .font_family(gpui_code_font_family())
                .text_color(tx_color)
                .child(rate_text(
                    traffic.as_ref().map(|rate| rate.tx_bytes_per_sec),
                )),
        )
}

fn network_legend(label: &'static str, arrow: &'static str, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(mono_icon(arrow, color, 11.))
        .child(label)
}
