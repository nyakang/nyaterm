use nyaterm_ui::visual::radius;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, canvas,
    div, prelude::FluentBuilder as _, px, rgb, rgba, svg, uniform_list,
};
use nyaterm_core::{MonitoringDashboard, MonitoringDashboardLayout, MonitoringDashboardTarget};
use nyaterm_i18n::t;

use nyaterm_ui::plot::{NyaLinePlot, NyaLinePoint, NyaLineSeries};
use nyaterm_ui::presentation::{gpui_code_font_family, resource_progress_bar};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaHorizontalScrollbar, NyaIconButton,
    NyaMenuAnchor, NyaMenuItem, NyaSelect, NyaTooltip, NyaUniformListScrollbar, ThemePalette,
};

use std::rc::Rc;
pub mod actions;
pub mod editor;
pub mod models;
use self::actions::{DashboardAction, DashboardActions};
use self::models::{
    DashboardSnapshot, DashboardTargetPresentation, LOCAL_TARGET_ID, MAX_HISTORY, MonitoringSample,
    MonitoringSortDirection, MonitoringSortKey,
};
use nyaterm_ui::icons::connection_type_icon;

const MONITORING_CARD_MIN_WIDTH: f32 = 344.;
const MONITORING_CARD_GAP: f32 = 12.;
const MONITORING_CARD_HORIZONTAL_PADDING: f32 = 32.;
#[derive(Clone, Copy)]
struct MonitoringRowFills {
    stripe: u32,
    hover: u32,
}

fn monitoring_row_fills(palette: ThemePalette) -> MonitoringRowFills {
    if !palette.is_dark() {
        return MonitoringRowFills {
            stripe: palette.surface,
            hover: palette.surface_elevated,
        };
    }
    let mix = |from: u32, to: u32, ratio: f32| -> u32 {
        let ch = |shift: u32| {
            let a = ((from >> shift) & 0xff) as f32;
            let b = ((to >> shift) & 0xff) as f32;
            (a + (b - a) * ratio).round().clamp(0., 255.) as u32
        };
        (ch(16) << 16) | (ch(8) << 8) | ch(0)
    };
    let stripe = mix(palette.bg, palette.text, 0.035);
    let hover = mix(palette.bg, palette.text, 0.075);
    MonitoringRowFills { stripe, hover }
}

pub(super) fn responsive_monitoring_card_columns(viewport_width: f32) -> usize {
    if !viewport_width.is_finite() || viewport_width <= 0. {
        return 1;
    }
    let available = (viewport_width - MONITORING_CARD_HORIZONTAL_PADDING).max(0.);
    (((available + MONITORING_CARD_GAP) / (MONITORING_CARD_MIN_WIDTH + MONITORING_CARD_GAP)).floor()
        as usize)
        .clamp(1, 4)
}

pub(super) fn usage_text_color(palette: ThemePalette, percent: Option<f64>) -> u32 {
    let Some(value) = percent.filter(|v| v.is_finite()) else {
        return palette.text_dimmed;
    };
    if value >= 90. {
        0xfb7185
    } else if value >= 70. {
        palette.warning
    } else {
        palette.text
    }
}

pub fn render_workspace(
    state: &Rc<DashboardSnapshot>,
    actions: &DashboardActions,
    include_start_padding: bool,
) -> AnyElement {
    let palette = state.palette;
    let dashboard = state.dashboard.clone();

    let body = if let Some(dashboard) = dashboard {
        let running = state.running;
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(render_control_bar(state, &dashboard, running, actions))
            .child(render_dashboard_body(state, dashboard, running, actions))
            .into_any_element()
    } else {
        render_zero_dashboards_empty_state(palette, actions)
    };

    div()
        .id("monitoring-workspace")
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .when(include_start_padding, |view| view.pt(px(54.)))
        .bg(rgb(palette.bg))
        .text_color(rgb(palette.text))
        .child(body)
        .into_any_element()
}

fn render_zero_dashboards_empty_state(
    palette: ThemePalette,
    actions: &DashboardActions,
) -> AnyElement {
    let capability_tags = [
        ("icons/resources.svg", t!("monitoring.cpu")),
        ("icons/stats-gauge.svg", t!("monitoring.memory")),
        ("icons/file/storage.svg", t!("monitoring.disk")),
        ("icons/network.svg", t!("monitoring.network")),
        ("icons/gpu.svg", t!("monitoring.gpu")),
        ("icons/npu.svg", t!("monitoring.npu")),
    ];

    div()
        .id("monitoring-empty-state")
        .flex_1()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .max_w(px(480.))
                .flex()
                .flex_col()
                .items_center()
                .gap_3p5()
                .child(
                    svg()
                        .path("icons/resources.svg")
                        .size(px(32.))
                        .text_color(rgb(palette.text_dimmed)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_TITLE_REMS)
                                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                                .text_color(rgb(palette.text))
                                .child(t!("monitoring.emptyTitle")),
                        )
                        .child(
                            div()
                                .max_w(px(460.))
                                .text_center()
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("monitoring.emptyDescription")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_1p5()
                        .children(capability_tags.into_iter().map(|(icon, label)| {
                            div()
                                .h(px(24.))
                                .px_2p5()
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.surface))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(
                                    svg()
                                        .path(icon)
                                        .size(px(12.))
                                        .text_color(rgb(palette.primary)),
                                )
                                .child(label)
                        })),
                )
                .child(
                    div().pt_1().child(
                        NyaButton::new("monitoring-empty-new", t!("monitoring.new"))
                            .variant(NyaButtonVariant::Primary)
                            .icon("icons/plus.svg")
                            .on_click(actions.click(DashboardAction::New)),
                    ),
                ),
        )
        .into_any_element()
}

fn render_control_bar(
    state: &Rc<DashboardSnapshot>,

    dashboard: &MonitoringDashboard,
    running: bool,
    actions: &DashboardActions,
) -> AnyElement {
    let palette = state.palette;
    let total_hosts = dashboard.targets.len();
    let mut online = 0usize;
    let mut errors = 0usize;
    let mut connecting = 0usize;
    for target in &dashboard.targets {
        let sample = state.targets[&target.connection_id].sample.as_ref();
        if sample.is_some_and(|sample| sample.error.is_some()) {
            errors += 1;
        } else if sample.is_some() {
            online += 1;
        } else if running {
            connecting += 1;
        }
    }

    let more_menu = NyaDropdownMenu::new("monitoring-more-actions")
        .icon("icons/conn/more.svg")
        .tooltip(t!("monitoring.moreActions"))
        .anchor(NyaMenuAnchor::TopRight)
        .items(vec![
            NyaMenuItem::action(t!("monitoring.manageHosts"))
                .icon("icons/connections.svg")
                .on_click(actions.click(DashboardAction::Edit)),
            NyaMenuItem::action(t!("monitoring.clearHistory"))
                .icon("icons/history.svg")
                .on_click(actions.click(DashboardAction::Clear)),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("common.delete"))
                .icon("icons/trash.svg")
                .danger()
                .on_click(actions.click(DashboardAction::Delete)),
        ]);

    let online_accent = if !running {
        0x64748b
    } else if online > 0 {
        0x22c55e
    } else {
        palette.primary
    };

    div()
        .id("monitoring-control-bar")
        .flex_none()
        .px_5()
        .py_2p5()
        .border_b_1()
        .border_color(rgb(palette.border))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .w(px(220.))
                .min_w(px(180.))
                .child(NyaSelect::new(&state.dashboard_select)),
        )
        .child(
            NyaButton::new("monitoring-new", t!("monitoring.new"))
                .small()
                .icon("icons/plus.svg")
                .on_click(actions.click(DashboardAction::New)),
        )
        .child(div().h(px(18.)).w(px(1.)).mx_0p5().bg(rgb(palette.border)))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .child(inline_metric_pill(
                    palette,
                    Some(online_accent),
                    None,
                    t!(
                        "monitoring.onlineSummary",
                        online = online,
                        total = total_hosts
                    ),
                ))
                .when(connecting > 0, |row| {
                    row.child(inline_metric_pill(
                        palette,
                        Some(0xf59e0b),
                        None,
                        format!("{} {connecting}", t!("monitoring.connecting")),
                    ))
                })
                .when(errors > 0, |row| {
                    row.child(inline_metric_pill(
                        palette,
                        Some(0xef4444),
                        None,
                        format!("{} {errors}", t!("monitoring.errors")),
                    ))
                })
                .child(inline_metric_pill(
                    palette,
                    None,
                    Some("icons/clock.svg"),
                    t!("monitoring.secondsValue", value = dashboard.interval_secs),
                )),
        )
        .child(
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(render_layout_switcher(palette, dashboard.layout, actions))
                .child(
                    NyaButton::new(
                        if running {
                            "monitoring-stop"
                        } else {
                            "monitoring-start"
                        },
                        if running {
                            t!("monitoring.stop")
                        } else {
                            t!("monitoring.start")
                        },
                    )
                    .small()
                    .icon(if running {
                        "icons/stop.svg"
                    } else {
                        "icons/play.svg"
                    })
                    .variant(if running {
                        NyaButtonVariant::Secondary
                    } else {
                        NyaButtonVariant::Primary
                    })
                    .disabled(total_hosts == 0 && !running)
                    .on_click(actions.click(DashboardAction::SetRunning(!running))),
                )
                .child(
                    NyaButton::new("monitoring-edit", t!("common.edit"))
                        .small()
                        .icon("icons/edit.svg")
                        .on_click(actions.click(DashboardAction::Edit)),
                )
                .child(more_menu),
        )
        .into_any_element()
}

fn inline_metric_pill(
    palette: ThemePalette,
    dot_accent: Option<u32>,
    icon_path: Option<&'static str>,
    label: impl Into<SharedString>,
) -> gpui::Div {
    let (bg, border, fg) = match dot_accent {
        Some(accent) if accent == 0xef4444 || accent == 0xf59e0b => {
            palette.tinted_surface(accent, 0.14)
        }
        _ => (palette.surface, palette.border, palette.text_muted),
    };
    div()
        .h(px(26.))
        .px_2p5()
        .rounded_full()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(fg))
        .when_some(dot_accent, |pill, accent| {
            pill.child(div().size(px(6.)).rounded_full().bg(rgb(accent)))
        })
        .when_some(icon_path, |pill, path| {
            pill.child(svg().path(path).size(px(12.)).text_color(rgb(fg)))
        })
        .child(label.into())
}

fn render_layout_switcher(
    palette: ThemePalette,
    current: MonitoringDashboardLayout,
    actions: &DashboardActions,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id("monitoring-view-switcher")
        .h(px(28.))
        .p(px(2.))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .flex()
        .items_center()
        .gap_0p5()
        .child(layout_segment_button(
            palette,
            "monitoring-view-list",
            "icons/view-list.svg",
            t!("monitoring.list"),
            current == MonitoringDashboardLayout::List,
            MonitoringDashboardLayout::List,
            actions,
        ))
        .child(layout_segment_button(
            palette,
            "monitoring-view-cards",
            "icons/view-grid.svg",
            t!("monitoring.cards"),
            current == MonitoringDashboardLayout::Cards,
            MonitoringDashboardLayout::Cards,
            actions,
        ))
}

fn layout_segment_button(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    target_layout: MonitoringDashboardLayout,
    actions: &DashboardActions,
) -> gpui::Stateful<gpui::Div> {
    let fg = if active {
        palette.primary
    } else {
        palette.text_muted
    };
    div()
        .id(id)
        .h_full()
        .px_2p5()
        .rounded(radius::SMALL)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .font_weight(FontWeight(if active { 600. } else { 500. }))
        .text_color(rgb(fg))
        .when(active, |btn| btn.bg(rgb(palette.hover)))
        .hover(|btn| btn.bg(rgb(palette.hover)))
        .on_click(actions.click(DashboardAction::Layout(target_layout)))
        .child(svg().path(icon).size(px(13.)).text_color(rgb(fg)))
        .child(label.into())
}

fn render_dashboard_body(
    state: &Rc<DashboardSnapshot>,

    dashboard: MonitoringDashboard,
    running: bool,
    actions: &DashboardActions,
) -> AnyElement {
    let palette = state.palette;
    if dashboard.targets.is_empty() {
        return div()
            .id("monitoring-dashboard-no-hosts")
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .max_w(px(380.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .child(
                        svg()
                            .path("icons/connections.svg")
                            .size(px(28.))
                            .text_color(rgb(palette.text_dimmed)),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                            .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                            .text_color(rgb(palette.text))
                            .child(t!("monitoring.noHostsTitle")),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("monitoring.noHosts")),
                    )
                    .child(
                        div().pt_1().child(
                            NyaButton::new(
                                "monitoring-add-hosts-cta",
                                t!("monitoring.manageHosts"),
                            )
                            .variant(NyaButtonVariant::Primary)
                            .icon("icons/plus.svg")
                            .on_click(actions.click(DashboardAction::Edit)),
                        ),
                    ),
            )
            .into_any_element();
    }

    let ordered_targets = state.sorted_targets(&dashboard, running);
    match dashboard.layout {
        MonitoringDashboardLayout::Cards => {
            render_cards_grid(state, dashboard, ordered_targets, running, actions)
        }
        MonitoringDashboardLayout::List => {
            render_list_table(state, dashboard, ordered_targets, running, actions)
        }
    }
}

fn target_icon_badge(
    row: &DashboardTargetPresentation,
    palette: ThemePalette,
    connection_id: &str,
) -> gpui::Div {
    let custom_icon = row.custom_icon.clone();
    div()
        .size(px(30.))
        .flex_none()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .flex()
        .items_center()
        .justify_center()
        .child(if let Some(image) = custom_icon {
            gpui::img(image).size(px(17.)).into_any_element()
        } else if let Some(icon_def) = row.icon {
            connection_type_icon(palette, icon_def, false, 17.).into_any_element()
        } else if connection_id == LOCAL_TARGET_ID {
            svg()
                .path("icons/conn/terminal.svg")
                .size(px(16.))
                .text_color(rgb(palette.primary))
                .into_any_element()
        } else {
            svg()
                .path("icons/conn/server.svg")
                .size(px(16.))
                .text_color(rgb(palette.text_muted))
                .into_any_element()
        })
}

fn card_metric_tile(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: Option<f64>,
) -> gpui::Div {
    let ratio = value.unwrap_or(0.).clamp(0., 100.) / 100.;
    div()
        .min_w_0()
        .px_2p5()
        .py_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(label.into()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(gpui_code_font_family())
                        .font_weight(FontWeight(600.))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(usage_text_color(palette, value)))
                        .child(format_percent(value)),
                ),
        )
        .child(resource_progress_bar(palette, ratio))
}

pub(super) fn monitoring_status(
    sample: Option<&MonitoringSample>,
    running: bool,
) -> (SharedString, u32) {
    if !running {
        (t!("monitoring.stopped").into_owned().into(), 0x64748b)
    } else if sample.is_some_and(|sample| sample.error.is_some()) {
        (t!("monitoring.error").into_owned().into(), 0xef4444)
    } else if sample.is_some() {
        (t!("monitoring.online").into_owned().into(), 0x22c55e)
    } else {
        (t!("monitoring.connecting").into_owned().into(), 0xf59e0b)
    }
}

fn monitoring_status_pill(palette: ThemePalette, label: SharedString, accent: u32) -> gpui::Div {
    let (background, border, text) = palette.tinted_surface(accent, 0.14);
    div()
        .h(px(22.))
        .rounded_full()
        .px_2()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(background))
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .font_weight(FontWeight(500.))
        .text_color(rgb(text))
        .child(div().size(px(5.)).rounded_full().bg(rgb(accent)))
        .child(label)
}

pub(super) fn format_percent(value: Option<f64>) -> String {
    value
        .filter(|value| value.is_finite())
        .map(|value| format!("{value:.1}%"))
        .unwrap_or_else(|| "—".into())
}

pub(super) fn monitoring_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec >= 1024. * 1024. {
        format!("{:.1} MiB/s", bytes_per_sec / 1024. / 1024.)
    } else if bytes_per_sec >= 1024. {
        format!("{:.1} KiB/s", bytes_per_sec / 1024.)
    } else {
        format!("{bytes_per_sec:.0} B/s")
    }
}

/// Picks a clean Y-axis ceiling (in KiB/s) with a 64 KiB/s floor so idle SSH
/// polling traffic stays flat near zero instead of auto-scaling into giant spikes.
pub(super) fn nice_network_scale_kib(peak_kib: f64) -> f64 {
    const TIERS_KIB: [f64; 13] = [
        64.,
        128.,
        256.,
        512.,
        1024.,
        2. * 1024.,
        5. * 1024.,
        10. * 1024.,
        25. * 1024.,
        50. * 1024.,
        100. * 1024.,
        500. * 1024.,
        1024. * 1024.,
    ];
    if !peak_kib.is_finite() || peak_kib <= TIERS_KIB[0] {
        return TIERS_KIB[0];
    }
    for tier in TIERS_KIB {
        if peak_kib <= tier * 0.92 {
            return tier;
        }
    }
    (peak_kib * 1.15).ceil()
}

#[cfg(test)]
mod tests {
    use super::{
        format_percent, monitoring_rate, nice_network_scale_kib, responsive_monitoring_card_columns,
    };
    #[test]
    fn monitoring_rate_uses_readable_binary_units() {
        assert_eq!(monitoring_rate(512.), "512 B/s");
        assert_eq!(monitoring_rate(2. * 1024.), "2.0 KiB/s");
        assert_eq!(monitoring_rate(2. * 1024. * 1024.), "2.0 MiB/s");
    }

    #[test]
    fn missing_or_invalid_percentages_render_as_placeholders() {
        assert_eq!(format_percent(None), "—");
        assert_eq!(format_percent(Some(f64::NAN)), "—");
        assert_eq!(format_percent(Some(42.25)), "42.2%");
    }

    #[test]
    fn network_scale_enforces_idle_floor_and_steps_smoothly() {
        assert_eq!(nice_network_scale_kib(0.), 64.);
        assert_eq!(nice_network_scale_kib(12.), 64.);
        assert_eq!(nice_network_scale_kib(115.), 128.);
        assert_eq!(nice_network_scale_kib(990.), 2048.);
    }

    #[test]
    fn responsive_card_columns_scale_from_one_to_four() {
        assert_eq!(responsive_monitoring_card_columns(360.), 1);
        assert_eq!(responsive_monitoring_card_columns(760.), 2);
        assert_eq!(responsive_monitoring_card_columns(1120.), 3);
        assert_eq!(responsive_monitoring_card_columns(1600.), 4);
    }
}

mod table;
use table::render_list_table;

mod charts;

mod cards;
use cards::render_cards_grid;
