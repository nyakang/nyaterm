use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, canvas,
    div, prelude::FluentBuilder as _, px, rgb, rgba, svg, uniform_list,
};
use nyaterm_core::{
    MonitoringDashboard, MonitoringDashboardLayout, MonitoringDashboardTarget, SavedConnection,
};
use nyaterm_ui::icons::resolve_connection_icon;
use nyaterm_ui::plot::{NyaLinePlot, NyaLinePoint, NyaLineSeries};
use nyaterm_ui::presentation::{gpui_code_font_family, resource_progress_bar};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaHorizontalScrollbar, NyaIconButton,
    NyaMenuAnchor, NyaMenuItem, NyaScrollable, NyaSelect, NyaTooltip, NyaUniformListScrollbar,
    ThemePalette,
};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::formatting::format_history_timestamp_ms;
use crate::features::monitoring::{
    LOCAL_TARGET_ID, MAX_HISTORY, MonitoringFeatureState, MonitoringSample,
    MonitoringSortDirection, MonitoringSortKey, format_percent, monitoring_rate,
    nice_network_scale_kib, sample_key,
};
use crate::features::view_widgets::connection_type_icon;

const MONITORING_CARD_MIN_WIDTH: f32 = 344.;
const MONITORING_CARD_GAP: f32 = 12.;
const MONITORING_CARD_HORIZONTAL_PADDING: f32 = 32.;
const MONITORING_TABLE_ROW_HEIGHT: f32 = 54.;
const MONITORING_SCROLLBAR_TRACK_WIDTH: f32 = 12.;

const COL_HOST_WIDTH: f32 = 264.;
const COL_STATUS_WIDTH: f32 = 104.;
const COL_METRIC_WIDTH: f32 = 112.;
const COL_NETWORK_WIDTH: f32 = 148.;
const COL_UPDATED_WIDTH: f32 = 116.;
const COL_ACTIONS_WIDTH: f32 = 84.;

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

pub(super) fn render_workspace(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
    include_start_padding: bool,
) -> AnyElement {
    let palette = app.theme_palette();
    let dashboard = state.selected_with_runtime_targets();

    let body = if let Some(dashboard) = dashboard {
        let running = state.is_running(&dashboard.id);
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(render_control_bar(state, app, &dashboard, running, cx))
            .child(render_dashboard_body(state, app, dashboard, running, cx))
            .into_any_element()
    } else {
        render_zero_dashboards_empty_state(app, cx)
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
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let ssh_count = app.ssh_connection_count();
    let (badge_bg, badge_border, badge_fg) = palette.tinted_surface(palette.primary, 0.14);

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
                .max_w(px(460.))
                .flex()
                .flex_col()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .size(px(56.))
                        .rounded_xl()
                        .border_1()
                        .border_color(rgb(badge_border))
                        .bg(rgb(badge_bg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/settings/dashboard.svg")
                                .size(px(26.))
                                .text_color(rgb(badge_fg)),
                        ),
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
                                .max_w(px(390.))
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
                    div()
                        .pt_1()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .items_center()
                        .gap_2()
                        .child(
                            NyaButton::new("monitoring-empty-new", t!("monitoring.new"))
                                .variant(NyaButtonVariant::Primary)
                                .icon("icons/plus.svg")
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.open_new_monitoring_dashboard_dialog(false, window, cx);
                                })),
                        )
                        .when(ssh_count > 0, |actions| {
                            actions.child(
                                NyaButton::new(
                                    "monitoring-empty-quick-all",
                                    t!("monitoring.quickCreateAll", count = ssh_count),
                                )
                                .icon("icons/conn/flash.svg")
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.open_new_monitoring_dashboard_dialog(true, window, cx);
                                    },
                                )),
                            )
                        }),
                ),
        )
        .into_any_element()
}

fn render_control_bar(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    dashboard: &MonitoringDashboard,
    running: bool,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let total_hosts = dashboard.targets.len();
    let mut online = 0usize;
    let mut errors = 0usize;
    let mut connecting = 0usize;
    for target in &dashboard.targets {
        let sample = state.latest_sample(&dashboard.id, &target.connection_id);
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
                .on_click(cx.listener(|app, _, window, cx| {
                    app.open_edit_monitoring_dashboard_dialog(window, cx);
                })),
            NyaMenuItem::action(t!("monitoring.clearHistory"))
                .icon("icons/history.svg")
                .on_click(cx.listener(|app, _, _, cx| {
                    app.monitoring.clear_history();
                    app.shell
                        .set_status(t!("monitoring.historyCleared").to_string());
                    cx.notify();
                })),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("common.delete"))
                .icon("icons/trash.svg")
                .danger()
                .on_click(cx.listener(|app, _, window, cx| {
                    app.confirm_delete_monitoring_dashboard(window, cx);
                })),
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
                .on_click(cx.listener(|app, _, window, cx| {
                    app.open_new_monitoring_dashboard_dialog(false, window, cx);
                })),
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
                .child(render_layout_switcher(palette, dashboard.layout, cx))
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
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if running {
                            app.stop_monitoring_dashboard(cx);
                        } else {
                            app.start_monitoring_dashboard(cx);
                        }
                    })),
                )
                .child(
                    NyaButton::new("monitoring-edit", t!("common.edit"))
                        .small()
                        .icon("icons/edit.svg")
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.open_edit_monitoring_dashboard_dialog(window, cx);
                        })),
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
    cx: &mut Context<NyaTermApp>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id("monitoring-view-switcher")
        .h(px(28.))
        .p(px(2.))
        .rounded_md()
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
            cx,
        ))
        .child(layout_segment_button(
            palette,
            "monitoring-view-cards",
            "icons/view-grid.svg",
            t!("monitoring.cards"),
            current == MonitoringDashboardLayout::Cards,
            MonitoringDashboardLayout::Cards,
            cx,
        ))
}

fn layout_segment_button(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    target_layout: MonitoringDashboardLayout,
    cx: &mut Context<NyaTermApp>,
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
        .rounded(px(4.))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .font_weight(FontWeight(if active { 600. } else { 500. }))
        .text_color(rgb(fg))
        .when(active, |btn| btn.bg(rgb(palette.hover)))
        .hover(|btn| btn.bg(rgb(palette.hover)))
        .on_click(cx.listener(move |app, _, _, cx| {
            app.set_monitoring_dashboard_layout(target_layout, cx);
        }))
        .child(svg().path(icon).size(px(13.)).text_color(rgb(fg)))
        .child(label.into())
}

fn render_dashboard_body(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    dashboard: MonitoringDashboard,
    running: bool,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    if dashboard.targets.is_empty() {
        let (badge_bg, badge_border, badge_fg) = palette.tinted_surface(palette.primary, 0.12);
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
                    .gap_3()
                    .child(
                        div()
                            .size(px(48.))
                            .rounded_xl()
                            .border_1()
                            .border_color(rgb(badge_border))
                            .bg(rgb(badge_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path("icons/connections.svg")
                                    .size(px(22.))
                                    .text_color(rgb(badge_fg)),
                            ),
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
                        NyaButton::new("monitoring-add-hosts-cta", t!("monitoring.manageHosts"))
                            .variant(NyaButtonVariant::Primary)
                            .icon("icons/plus.svg")
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.open_edit_monitoring_dashboard_dialog(window, cx);
                            })),
                    ),
            )
            .into_any_element();
    }

    let ordered_targets = state.sorted_targets(app, &dashboard, running);
    match dashboard.layout {
        MonitoringDashboardLayout::Cards => {
            render_cards_grid(state, app, dashboard, ordered_targets, running, cx)
        }
        MonitoringDashboardLayout::List => {
            render_list_table(state, app, dashboard, ordered_targets, running, cx)
        }
    }
}

fn render_cards_grid(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    dashboard: MonitoringDashboard,
    targets: Vec<MonitoringDashboardTarget>,
    running: bool,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let columns = state.card_columns().max(1);
    let tracked_app = cx.weak_entity();
    let width_tracker = canvas(
        move |bounds: Bounds<Pixels>, _window, cx| {
            let next_columns = responsive_monitoring_card_columns(f32::from(bounds.size.width));
            let Some(app) = tracked_app.upgrade() else {
                return;
            };
            if app.read(cx).monitoring.card_columns() == next_columns {
                return;
            }
            cx.defer(move |cx| {
                app.update(cx, |this, cx| {
                    if this.monitoring.set_card_columns(next_columns) {
                        cx.notify();
                    }
                });
            });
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
                state, app, &dashboard, target, running, palette, cx,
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
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let key = sample_key(&dashboard.id, &target.connection_id);
    let sample = state.latest.get(&key);
    let history = state.histories.get(&key).map(Vec::as_slice).unwrap_or(&[]);
    let (status_label, status_color) = monitoring_status(sample, running);
    let connection = app.connection_state.connection_by_id(&target.connection_id);
    let name = monitoring_target_name(connection, target);
    let endpoint = monitoring_target_endpoint(connection, &target.connection_id);
    let hovered = state.is_target_hovered(&target.connection_id);
    let hover_id = target.connection_id.clone();
    let open_id = target.connection_id.clone();
    let dbl_open_id = target.connection_id.clone();
    let retry_id = target.connection_id.clone();
    let can_open_terminal = target.connection_id == LOCAL_TARGET_ID || connection.is_some();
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
        .rounded_lg()
        .border_1()
        .border_color(rgb(border_color))
        .bg(rgb(palette.surface))
        .on_hover(cx.listener(move |app, hovered, _, cx| {
            if app.monitoring.set_target_hovered(&hover_id, *hovered) {
                cx.notify();
            }
        }))
        .on_click(
            cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                if matches!(
                    event,
                    gpui::ClickEvent::Mouse(mouse)
                        if mouse.up.button == MouseButton::Left && event.click_count() == 2
                ) {
                    app.open_monitoring_target_terminal(&dbl_open_id, window, cx);
                }
            }),
        )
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
                        .child(target_icon_badge(
                            app,
                            palette,
                            connection,
                            &target.connection_id,
                        ))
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
                        .when(can_open_terminal, |actions| {
                            actions.child(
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
                                        .on_click(
                                            cx.listener(move |app, _, window, cx| {
                                                cx.stop_propagation();
                                                app.open_monitoring_target_terminal(
                                                    &open_id, window, cx,
                                                );
                                            }),
                                        ),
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
            palette,
            sample,
            error,
            running,
            dashboard.interval_secs,
            retry_id,
            cx,
        ))
        .into_any_element()
}

fn target_icon_badge(
    app: &NyaTermApp,
    palette: ThemePalette,
    connection: Option<&SavedConnection>,
    connection_id: &str,
) -> gpui::Div {
    let custom_icon = connection
        .and_then(|conn| conn.icon.as_ref())
        .and_then(|id| app.connection_state.custom_icons.images.get(id))
        .cloned();
    div()
        .size(px(30.))
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .flex()
        .items_center()
        .justify_center()
        .child(if let Some(image) = custom_icon {
            gpui::img(image).size(px(17.)).into_any_element()
        } else if let Some(conn) = connection {
            let icon_def = resolve_connection_icon(conn.icon.as_deref(), conn.kind_label());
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
        .rounded_md()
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

fn render_load_trend_chart(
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

fn render_network_trend_chart(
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
        .rounded_md()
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

fn render_card_footer(
    palette: ThemePalette,
    sample: Option<&MonitoringSample>,
    error: Option<&str>,
    running: bool,
    interval_secs: u32,
    retry_id: String,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    if let Some(err_msg) = error {
        let (err_bg, err_border, err_fg) = palette.tinted_surface(0xef4444, 0.12);
        return div()
            .px_2p5()
            .py_1p5()
            .rounded_md()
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
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    cx.stop_propagation();
                                    app.retry_monitoring_target(&retry_id, cx);
                                },
                            )),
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

fn render_list_table(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    dashboard: MonitoringDashboard,
    targets: Vec<MonitoringDashboardTarget>,
    running: bool,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let show_gpu = dashboard.metrics.gpu;
    let show_npu = dashboard.metrics.npu;
    let extra_cols = usize::from(show_gpu) + usize::from(show_npu);
    let min_table_width = COL_HOST_WIDTH
        + COL_STATUS_WIDTH
        + COL_METRIC_WIDTH * (3 + extra_cols) as f32
        + COL_NETWORK_WIDTH
        + COL_UPDATED_WIDTH
        + COL_ACTIONS_WIDTH;

    let horizontal_scroll = state.table_horizontal_scroll().clone();
    let vertical_scroll = state.list_scroll().clone();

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
            cx,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Status,
            t!("monitoring.status"),
            COL_STATUS_WIDTH,
            false,
            cx,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Cpu,
            t!("monitoring.cpu"),
            COL_METRIC_WIDTH,
            false,
            cx,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Memory,
            t!("monitoring.memory"),
            COL_METRIC_WIDTH,
            false,
            cx,
        ))
        .child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Disk,
            t!("monitoring.disk"),
            COL_METRIC_WIDTH,
            false,
            cx,
        ));
    if show_gpu {
        header = header.child(sortable_header_cell(
            state,
            palette,
            MonitoringSortKey::Gpu,
            t!("monitoring.gpu"),
            COL_METRIC_WIDTH,
            false,
            cx,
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
            cx,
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
            cx,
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
    let list = uniform_list(
        "monitoring-dashboard-table-rows",
        row_targets.len(),
        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|index| row_targets.get(index).map(|target| (index, target)))
                .map(|(index, target)| {
                    render_table_row(app, index, &dashboard, target, running, min_table_width, cx)
                })
                .collect::<Vec<_>>()
        }),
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
    state: &MonitoringFeatureState,
    palette: ThemePalette,
    sort_key: MonitoringSortKey,
    label: impl Into<SharedString>,
    width: f32,
    align_right: bool,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let current = state.sort().filter(|s| s.key == sort_key);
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
        .on_click(cx.listener(move |app, _, _, cx| {
            app.monitoring.cycle_sort(sort_key);
            cx.notify();
        }))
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
    app: &NyaTermApp,
    index: usize,
    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    min_table_width: f32,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let palette = app.theme_palette();
    let fills = monitoring_row_fills(palette);
    let key = sample_key(&dashboard.id, &target.connection_id);
    let sample = app.monitoring.latest.get(&key);
    let (status_label, status_color) = monitoring_status(sample, running);
    let connection = app.connection_state.connection_by_id(&target.connection_id);
    let name = monitoring_target_name(connection, target);
    let endpoint = monitoring_target_endpoint(connection, &target.connection_id);
    let hovered = app.monitoring.is_target_hovered(&target.connection_id);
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
    let can_open_terminal = target.connection_id == LOCAL_TARGET_ID || connection.is_some();
    let error = sample.and_then(|s| s.error.as_deref()).map(str::to_string);

    let updated_text = if let Some(err) = error.as_ref() {
        err.clone()
    } else if let Some(sample) = sample {
        format_history_timestamp_ms(sample.updated_at_ms)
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
        .bg(app.shell_surface_color(bg_color))
        .on_hover(cx.listener(move |app, hovered, _, cx| {
            if app.monitoring.set_target_hovered(&hover_id, *hovered) {
                cx.notify();
            }
        }))
        .on_click(
            cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                if matches!(
                    event,
                    gpui::ClickEvent::Mouse(mouse)
                        if mouse.up.button == MouseButton::Left && event.click_count() == 2
                ) {
                    app.open_monitoring_target_terminal(&dbl_open_id, window, cx);
                }
            }),
        )
        .child(
            div()
                .w(px(COL_HOST_WIDTH))
                .flex_none()
                .min_w_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2p5()
                .child(target_icon_badge(
                    app,
                    palette,
                    connection,
                    &target.connection_id,
                ))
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
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.retry_monitoring_target(&retry_id, cx);
                        })),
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
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                cx.stop_propagation();
                                app.open_monitoring_target_terminal(&open_id, window, cx);
                            },
                        )),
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

pub(super) fn monitoring_target_name(
    connection: Option<&SavedConnection>,
    target: &MonitoringDashboardTarget,
) -> String {
    if target.connection_id == LOCAL_TARGET_ID {
        return t!("monitoring.localShell").into_owned();
    }
    connection
        .map(|connection| connection.name.clone())
        .unwrap_or_else(|| {
            if target.name_hint.trim().is_empty() {
                target.connection_id.clone()
            } else {
                format!(
                    "{} · {}",
                    target.name_hint,
                    t!("monitoring.connectionDeleted")
                )
            }
        })
}

fn monitoring_target_endpoint(connection: Option<&SavedConnection>, connection_id: &str) -> String {
    if connection_id == LOCAL_TARGET_ID {
        return "local".to_string();
    }
    connection
        .map(SavedConnection::endpoint)
        .unwrap_or_else(|| t!("monitoring.connectionDeleted").into_owned())
}
