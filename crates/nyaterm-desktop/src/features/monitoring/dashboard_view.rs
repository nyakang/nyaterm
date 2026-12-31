use super::{LOCAL_TARGET_ID, MonitoringFeatureState, sample_key};
use crate::features::{NyaTermApp, formatting::format_history_timestamp_ms};
use gpui::{AnyElement, Context};
use nyaterm_core::{MonitoringDashboardTarget, SavedConnection};
use nyaterm_i18n::t;
use nyaterm_remote_monitor_gpui::dashboard::{
    self,
    actions::{DashboardAction, DashboardActions},
    models::{DashboardSnapshot, DashboardTargetPresentation},
};
use nyaterm_ui::icons::resolve_connection_icon;
use std::rc::Rc;
pub(super) fn render_workspace(
    state: &MonitoringFeatureState,
    app: &NyaTermApp,
    cx: &mut Context<NyaTermApp>,
    include_start_padding: bool,
) -> AnyElement {
    let palette = app.theme_palette();

    let dashboard = state.selected_with_runtime_targets();
    let running = dashboard.as_ref().is_some_and(|d| state.is_running(&d.id));
    let mut targets = std::collections::HashMap::new();
    if let Some(d) = &dashboard {
        for target in &d.targets {
            let id = &target.connection_id;
            let conn = app.connection_state.connection_by_id(id);
            targets.insert(
                id.clone(),
                DashboardTargetPresentation {
                    name: monitoring_target_name(conn, target),
                    endpoint: monitoring_target_endpoint(conn, id),
                    icon: conn.map(|c| resolve_connection_icon(c.icon.as_deref(), c.kind_label())),
                    custom_icon: conn
                        .and_then(|c| c.icon.as_ref())
                        .and_then(|i| app.connection_state.custom_icons.images.get(i))
                        .cloned(),
                    sample: state.latest_sample(&d.id, id).cloned(),
                    history: state
                        .histories
                        .get(&sample_key(&d.id, id))
                        .cloned()
                        .unwrap_or_default(),
                    hovered: state.is_target_hovered(id),
                },
            );
        }
    }
    let id = dashboard.as_ref().map(|d| d.id.clone());
    let background = app.shell_background();
    let snapshot = Rc::new(DashboardSnapshot {
        palette,
        dashboard,
        running,
        targets,
        dashboard_select: state.dashboard_select.clone(),
        columns: state.card_columns(),
        sort: state.sort(),
        vertical: state.list_scroll().clone(),
        horizontal: state.table_horizontal_scroll().clone(),
        surface_color: Box::new(move |color| background.surface_color(color)),
        timestamp: format_history_timestamp_ms,
    });
    let weak = cx.weak_entity();
    let actions = DashboardActions(Rc::new(move |action, window, cx| {
        let _ = weak.update(cx, |app, cx| {
            use DashboardAction as A;
            if app.monitoring.selected().map(|d| &d.id) != id.as_ref() {
                return;
            }
            if let A::Open(target) | A::Retry(target) = &action
                && !app
                    .monitoring
                    .selected_with_runtime_targets()
                    .is_some_and(|d| d.targets.iter().any(|t| &t.connection_id == target))
            {
                return;
            }
            match action {
                A::New => {
                    if let Some(window) = window {
                        app.open_new_monitoring_dashboard_dialog(window, cx);
                    }
                }
                A::Edit => {
                    if let Some(window) = window {
                        app.open_edit_monitoring_dashboard_dialog(window, cx);
                    }
                }
                A::Delete => {
                    if let Some(window) = window {
                        app.confirm_delete_monitoring_dashboard(window, cx);
                    }
                }
                A::Clear => {
                    app.monitoring.clear_history();
                    app.shell
                        .set_status(t!("monitoring.historyCleared").to_string());
                    cx.notify();
                }
                A::SetRunning(true) => app.start_monitoring_dashboard(cx),
                A::SetRunning(false) => app.stop_monitoring_dashboard(cx),
                A::Layout(layout) => app.set_monitoring_dashboard_layout(layout, cx),
                A::Columns(columns) => {
                    if app.monitoring.set_card_columns(columns) {
                        cx.notify()
                    }
                }
                A::Hover(id, hovered) => {
                    if app.monitoring.set_target_hovered(&id, hovered) {
                        cx.notify()
                    }
                }
                A::Open(id) => {
                    if let Some(window) = window {
                        app.open_monitoring_target_terminal(&id, window, cx);
                    }
                }
                A::Retry(id) => app.retry_monitoring_target(&id, cx),
                A::Sort(key) => {
                    app.monitoring.cycle_sort(key);
                    cx.notify();
                }
            }
        });
    }));
    dashboard::render_workspace(&snapshot, &actions, include_start_padding)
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
