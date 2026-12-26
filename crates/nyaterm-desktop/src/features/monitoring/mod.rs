//! Explicit, multi-connection resource monitoring dashboards.
//!
//! Dashboard definitions are persisted by the store.  Runtime state in this
//! module is intentionally ephemeral.  Starting a dashboard creates collectors
//! and stopping it only cancels those collectors, so an application restart can
//! never unexpectedly open SSH connections.

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::stream::StreamExt as _;
use gpui::{AppContext as _, Context, Entity, Subscription, Window, div, prelude::*, px, rgb};
use nyaterm_core::{
    ConnectionType, MONITORING_DASHBOARD_DEFAULT_INTERVAL_SECS, MonitoringDashboard,
    MonitoringDashboardLayout, MonitoringDashboardTarget, MonitoringDashboardsDocument,
};
use nyaterm_remote_ops::{
    ascend_npu::RemoteNpuService,
    gpu::RemoteGpuService,
    host::HostTarget,
    stats::{RemoteStats, RemoteStatsOptions, RemoteStatsService},
};
use nyaterm_store::StoreDomain;
use nyaterm_ui::plot::{NyaLinePlot, NyaLinePoint, NyaLineSeries};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaConfirmDialog, NyaDialogFooter,
    NyaDialogWindowExt, NyaInput, NyaInputEvent, NyaInputState, NyaNumberInput,
    NyaNumberInputEvent, NyaNumberInputOptions, NyaNumberInputState, NyaScrollable, NyaSearchInput,
    NyaSelect, NyaSelectEvent, NyaSelectOption, NyaSelectState,
};
use rust_i18n::t;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

mod tab;

const MAX_HISTORY: usize = 60;
const LOCAL_TARGET_ID: &str = "__nyaterm_current_local__";

#[derive(Clone, Debug)]
struct MonitoringSample {
    cpu: Option<f64>,
    memory: Option<f64>,
    disk: Option<f64>,
    gpu: Option<f64>,
    npu: Option<f64>,
    rx: f64,
    tx: f64,
    updated_at_ms: u64,
    error: Option<String>,
}

impl MonitoringSample {
    fn from_stats(stats: RemoteStats) -> Self {
        let memory = stats.memory.usage_percent();
        let disk = stats
            .disks
            .iter()
            .filter_map(|disk| disk.usage_percent())
            .reduce(f64::max);
        let network = stats.network_traffic().unwrap_or_default();
        Self {
            cpu: stats.cpu.usage,
            memory,
            disk,
            gpu: None,
            npu: None,
            rx: network.rx_bytes_per_sec,
            tx: network.tx_bytes_per_sec,
            updated_at_ms: now_ms(),
            error: None,
        }
    }

    fn error(message: String, previous: Option<&Self>) -> Self {
        let mut sample = previous.cloned().unwrap_or(Self {
            cpu: None,
            memory: None,
            disk: None,
            gpu: None,
            npu: None,
            rx: 0.,
            tx: 0.,
            updated_at_ms: now_ms(),
            error: None,
        });
        sample.updated_at_ms = now_ms();
        sample.error = Some(message);
        sample
    }
}

#[derive(Clone, Debug)]
struct MonitoringEvent {
    dashboard_id: String,
    connection_id: String,
    sample: MonitoringSample,
}

#[derive(Clone, Debug)]
struct MonitoringDraft {
    id: Option<String>,
    name: String,
    targets: Vec<MonitoringDashboardTarget>,
    layout: MonitoringDashboardLayout,
    gpu: bool,
    npu: bool,
    interval_secs: u32,
}

impl MonitoringDraft {
    fn from_dashboard(dashboard: &MonitoringDashboard) -> Self {
        Self {
            id: Some(dashboard.id.clone()),
            name: dashboard.name.clone(),
            targets: dashboard.targets.clone(),
            layout: dashboard.layout,
            gpu: dashboard.metrics.gpu,
            npu: dashboard.metrics.npu,
            interval_secs: dashboard.interval_secs,
        }
    }

    fn blank() -> Self {
        Self {
            id: None,
            name: String::new(),
            targets: Vec::new(),
            layout: MonitoringDashboardLayout::Cards,
            gpu: false,
            npu: false,
            interval_secs: MONITORING_DASHBOARD_DEFAULT_INTERVAL_SECS,
        }
    }

    fn build(self) -> MonitoringDashboard {
        MonitoringDashboard {
            id: self.id.unwrap_or_else(nyaterm_core::uuid),
            name: self.name,
            targets: self.targets,
            layout: self.layout,
            metrics: nyaterm_core::MonitoringDashboardMetrics {
                gpu: self.gpu,
                npu: self.npu,
                ..Default::default()
            },
            interval_secs: self.interval_secs,
            ..Default::default()
        }
    }
}

pub(in crate::features) struct MonitoringFeatureState {
    document: MonitoringDashboardsDocument,
    selected_id: Option<String>,
    draft: Option<MonitoringDraft>,
    name_input: Entity<NyaInputState>,
    interval_input: Entity<NyaNumberInputState>,
    target_search_input: Entity<NyaInputState>,
    target_query: String,
    show_selected_targets: bool,
    dashboard_select: Entity<NyaSelectState>,
    _name_subscription: Subscription,
    _interval_subscription: Subscription,
    _target_search_subscription: Subscription,
    _dashboard_subscription: Subscription,
    running: HashMap<String, CancellationToken>,
    histories: HashMap<String, Vec<MonitoringSample>>,
    latest: HashMap<String, MonitoringSample>,
    ephemeral_local_targets: HashMap<String, MonitoringDashboardTarget>,
    target_cancellations: HashMap<String, CancellationToken>,
    event_tx: UnboundedSender<MonitoringEvent>,
    event_rx: Option<UnboundedReceiver<MonitoringEvent>>,
}

impl MonitoringFeatureState {
    pub(in crate::features) fn new(
        document: MonitoringDashboardsDocument,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) -> Self {
        let selected_id = document
            .dashboards
            .first()
            .map(|dashboard| dashboard.id.clone());
        let options = dashboard_options(&document);
        let name_input = cx.new(|cx| NyaInputState::new(cx, ""));
        let interval_input = cx.new(|cx| {
            NyaNumberInputState::new(
                cx,
                "3",
                NyaNumberInputOptions::default()
                    .range(1., 60.)
                    .step(1.)
                    .suffix("s"),
            )
        });
        let target_search_input =
            cx.new(|cx| NyaInputState::new(cx, "").placeholder(t!("monitoring.searchHosts")));
        let dashboard_select = cx.new(|cx| {
            NyaSelectState::new(cx, options, selected_id.clone())
                .placeholder(t!("monitoring.selectPlaceholder"))
                .searchable(true)
        });
        let name_subscription = cx.subscribe(&name_input, |app, _, event: &NyaInputEvent, cx| {
            if let NyaInputEvent::Changed(value) | NyaInputEvent::Submitted(value) = event {
                if let Some(draft) = app.monitoring.draft.as_mut() {
                    draft.name = value.clone();
                }
                cx.notify();
            }
        });
        let interval_subscription = cx.subscribe(
            &interval_input,
            |app, _, event: &NyaNumberInputEvent, cx| {
                if let NyaNumberInputEvent::Changed(value) | NyaNumberInputEvent::Submitted(value) =
                    event
                {
                    if let Some(draft) = app.monitoring.draft.as_mut() {
                        draft.interval_secs = value.parse::<u32>().unwrap_or(3).clamp(1, 60);
                    }
                    cx.notify();
                }
            },
        );
        let target_search_subscription =
            cx.subscribe(&target_search_input, |app, _, event: &NyaInputEvent, cx| {
                if let NyaInputEvent::Changed(value) | NyaInputEvent::Submitted(value) = event {
                    app.monitoring.target_query = value.clone();
                    cx.notify();
                }
            });
        let dashboard_subscription =
            cx.subscribe(&dashboard_select, |app, _, event: &NyaSelectEvent, cx| {
                let NyaSelectEvent::Changed(value) = event;
                app.monitoring.selected_id = value.clone();
                app.monitoring.draft = None;
                cx.notify();
            });
        let (event_tx, event_rx) = unbounded();
        Self {
            document,
            selected_id,
            draft: None,
            name_input,
            interval_input,
            target_search_input,
            target_query: String::new(),
            show_selected_targets: false,
            dashboard_select,
            _name_subscription: name_subscription,
            _interval_subscription: interval_subscription,
            _target_search_subscription: target_search_subscription,
            _dashboard_subscription: dashboard_subscription,
            running: HashMap::new(),
            histories: HashMap::new(),
            latest: HashMap::new(),
            ephemeral_local_targets: HashMap::new(),
            target_cancellations: HashMap::new(),
            event_tx,
            event_rx: Some(event_rx),
        }
    }

    pub(in crate::features) fn start_event_drain(
        &mut self,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let Some(mut events) = self.event_rx.take() else {
            return;
        };
        cx.spawn(async move |app, cx| {
            while let Some(event) = events.next().await {
                if app
                    .update(cx, |app, cx| {
                        app.monitoring.apply_event(event);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_event(&mut self, event: MonitoringEvent) {
        let key = sample_key(&event.dashboard_id, &event.connection_id);
        let history = self.histories.entry(key.clone()).or_default();
        history.push(event.sample.clone());
        if history.len() > MAX_HISTORY {
            let remove = history.len() - MAX_HISTORY;
            history.drain(..remove);
        }
        self.latest.insert(key, event.sample);
    }

    fn selected(&self) -> Option<&MonitoringDashboard> {
        self.selected_id.as_deref().and_then(|id| {
            self.document
                .dashboards
                .iter()
                .find(|dashboard| dashboard.id == id)
        })
    }

    fn selected_with_runtime_targets(&self) -> Option<MonitoringDashboard> {
        let mut dashboard = self.selected()?.clone();
        if let Some(target) = self.ephemeral_local_targets.get(&dashboard.id)
            && !dashboard
                .targets
                .iter()
                .any(|item| item.connection_id == LOCAL_TARGET_ID)
        {
            dashboard.targets.push(target.clone());
        }
        Some(dashboard)
    }

    pub(in crate::features) fn replace_document(
        &mut self,
        document: MonitoringDashboardsDocument,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        if self.document == document {
            return;
        }
        for token in self.running.drain().map(|(_, token)| token) {
            token.cancel();
        }
        self.target_cancellations.clear();
        self.document = document;
        self.ephemeral_local_targets.retain(|dashboard_id, _| {
            self.document
                .dashboards
                .iter()
                .any(|dashboard| dashboard.id == *dashboard_id)
        });
        let dashboard_ids: HashSet<&str> = self
            .document
            .dashboards
            .iter()
            .map(|dashboard| dashboard.id.as_str())
            .collect();
        self.histories.retain(|key, _| {
            key.split_once('\0')
                .is_some_and(|(dashboard_id, _)| dashboard_ids.contains(dashboard_id))
        });
        self.latest.retain(|key, _| {
            key.split_once('\0')
                .is_some_and(|(dashboard_id, _)| dashboard_ids.contains(dashboard_id))
        });
        if self.selected_id.as_deref().is_none_or(|id| {
            !self
                .document
                .dashboards
                .iter()
                .any(|dashboard| dashboard.id == id)
        }) {
            self.selected_id = self
                .document
                .dashboards
                .first()
                .map(|dashboard| dashboard.id.clone());
        }
        self.draft = None;
        self.set_dashboard_options(cx);
        cx.notify();
    }

    fn set_dashboard_options(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        self.dashboard_select.update(cx, |select, cx| {
            select.set_options(dashboard_options(&self.document), cx);
            select.set_selected_value(self.selected_id.clone(), cx);
        });
    }

    fn begin_new(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        let draft = MonitoringDraft::blank();
        self.name_input
            .update(cx, |input, cx| input.set_content("", cx));
        self.interval_input
            .update(cx, |input, cx| input.set_content("3", cx));
        self.target_search_input
            .update(cx, |input, cx| input.set_content("", cx));
        self.target_query.clear();
        self.show_selected_targets = false;
        self.draft = Some(draft);
        cx.notify();
    }

    fn begin_edit(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        let Some(dashboard) = self.selected_with_runtime_targets() else {
            return;
        };
        let draft = MonitoringDraft::from_dashboard(&dashboard);
        self.name_input
            .update(cx, |input, cx| input.set_content(&draft.name, cx));
        self.interval_input.update(cx, |input, cx| {
            input.set_content(&draft.interval_secs.to_string(), cx)
        });
        self.target_search_input
            .update(cx, |input, cx| input.set_content("", cx));
        self.target_query.clear();
        self.show_selected_targets = false;
        self.draft = Some(draft);
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        self.draft = None;
        self.target_query.clear();
        self.show_selected_targets = false;
        cx.notify();
    }

    fn set_target_selection(&mut self, targets: &[(String, String)], selected: bool) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if selected {
            for (id, name) in targets {
                if draft
                    .targets
                    .iter()
                    .any(|target| target.connection_id == *id)
                {
                    continue;
                }
                draft
                    .targets
                    .push(MonitoringDashboardTarget::new(id.clone(), name.clone()));
            }
        } else {
            draft
                .targets
                .retain(|target| !targets.iter().any(|(id, _)| id == &target.connection_id));
        }
    }

    fn toggle_selected_target_filter(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        self.show_selected_targets = !self.show_selected_targets;
        cx.notify();
    }

    fn stop_selected(&mut self) {
        if let Some(id) = self.selected_id.as_deref() {
            if let Some(token) = self.running.remove(id) {
                token.cancel();
            }
            let prefix = format!("{id}\0");
            let keys = self
                .target_cancellations
                .keys()
                .filter(|key| key.starts_with(prefix.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            for key in keys {
                if let Some(token) = self.target_cancellations.remove(&key) {
                    token.cancel();
                }
            }
        }
    }

    fn save_draft(
        &mut self,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) -> Option<MonitoringDashboard> {
        let mut dashboard = self.draft.take()?.build();
        let local_target = dashboard
            .targets
            .iter()
            .find(|target| target.connection_id == LOCAL_TARGET_ID)
            .cloned();
        dashboard
            .targets
            .retain(|target| target.connection_id != LOCAL_TARGET_ID);
        if let Some(target) = local_target {
            self.ephemeral_local_targets
                .insert(dashboard.id.clone(), target);
        } else {
            self.ephemeral_local_targets.remove(&dashboard.id);
        }
        let was_running = self.running.contains_key(&dashboard.id);
        let changed_configuration = self
            .document
            .dashboards
            .iter()
            .find(|item| item.id == dashboard.id)
            .is_some_and(|existing| {
                existing.targets != dashboard.targets
                    || existing.metrics != dashboard.metrics
                    || existing.interval_secs != dashboard.interval_secs
            });
        if was_running && changed_configuration {
            self.stop_selected();
        }
        if changed_configuration {
            let mut affected = self
                .document
                .dashboards
                .iter()
                .find(|item| item.id == dashboard.id)
                .map(|existing| {
                    existing
                        .targets
                        .iter()
                        .map(|target| target.connection_id.clone())
                        .collect::<HashSet<_>>()
                })
                .unwrap_or_default();
            affected.extend(
                dashboard
                    .targets
                    .iter()
                    .map(|target| target.connection_id.clone()),
            );
            for connection_id in affected {
                let key = sample_key(&dashboard.id, &connection_id);
                self.histories.remove(&key);
                self.latest.remove(&key);
            }
        }
        if let Some(existing) = self
            .document
            .dashboards
            .iter_mut()
            .find(|item| item.id == dashboard.id)
        {
            *existing = dashboard.clone();
        } else {
            self.document.dashboards.push(dashboard.clone());
        }
        self.selected_id = Some(dashboard.id.clone());
        self.set_dashboard_options(cx);
        cx.notify();
        Some(dashboard)
    }

    pub(in crate::features) fn delete_selected(
        &mut self,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        self.stop_selected();
        self.document
            .dashboards
            .retain(|dashboard| dashboard.id != id);
        self.ephemeral_local_targets.remove(&id);
        let prefix = format!("{id}\0");
        self.histories
            .retain(|key, _| !key.starts_with(prefix.as_str()));
        self.latest
            .retain(|key, _| !key.starts_with(prefix.as_str()));
        self.selected_id = self
            .document
            .dashboards
            .first()
            .map(|dashboard| dashboard.id.clone());
        self.draft = None;
        self.set_dashboard_options(cx);
        cx.notify();
    }

    pub(in crate::features) fn clear_history(&mut self) {
        let Some(dashboard) = self.selected_with_runtime_targets() else {
            return;
        };
        for target in &dashboard.targets {
            let key = sample_key(&dashboard.id, &target.connection_id);
            self.histories.remove(&key);
            self.latest.remove(&key);
        }
    }

    fn start_selected_runtime(
        &mut self,
        dashboard: MonitoringDashboard,
        tx: UnboundedSender<MonitoringEvent>,
        sampler: Arc<nyaterm_remote_ops::stats::RemoteStatsSampler>,
        targets: Vec<(String, Result<MonitoringTargetRuntime, String>)>,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let cancel = CancellationToken::new();
        self.running.insert(dashboard.id.clone(), cancel.clone());
        for (connection_id, target_runtime) in targets {
            let target_cancel = cancel.child_token();
            self.target_cancellations.insert(
                sample_key(&dashboard.id, &connection_id),
                target_cancel.clone(),
            );
            spawn_monitoring_target(
                dashboard.id.clone(),
                connection_id,
                target_runtime,
                target_cancel,
                sampler.clone(),
                dashboard.interval_secs,
                dashboard.metrics.gpu,
                dashboard.metrics.npu,
                tx.clone(),
            );
        }
        cx.notify();
    }

    pub(in crate::features) fn render(
        &self,
        app: &crate::features::NyaTermApp,
        cx: &mut Context<crate::features::NyaTermApp>,
        include_start_padding: bool,
    ) -> gpui::AnyElement {
        let palette = app.theme_palette();
        let dashboard = self.selected_with_runtime_targets();
        let running = dashboard
            .as_ref()
            .is_some_and(|dashboard| self.running.contains_key(&dashboard.id));
        let title = dashboard
            .as_ref()
            .map(|dashboard| dashboard.name.clone())
            .unwrap_or_else(|| t!("monitoring.title").to_string());
        let toolbar = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .min_w(px(220.))
                    .w(px(260.))
                    .child(NyaSelect::new(&self.dashboard_select)),
            )
            .child(
                NyaButton::new("monitoring-new", t!("monitoring.new"))
                    .small()
                    .icon("icons/plus.svg")
                    .on_click(cx.listener(|app, _, _, cx| app.monitoring.begin_new(cx))),
            )
            .when(dashboard.is_some(), |bar| {
                bar.child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(
                            NyaButton::new("monitoring-edit", t!("common.edit"))
                                .small()
                                .icon("icons/edit.svg")
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.monitoring.begin_edit(cx)),
                                ),
                        )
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
                            .variant(NyaButtonVariant::Primary)
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if running {
                                        app.stop_monitoring_dashboard(cx);
                                    } else {
                                        app.start_monitoring_dashboard(cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            NyaButton::new("monitoring-clear", t!("monitoring.clearHistory"))
                                .small()
                                .icon("icons/history.svg")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.monitoring.clear_history();
                                    app.shell
                                        .set_status(t!("monitoring.historyCleared").to_string());
                                    cx.notify();
                                })),
                        )
                        .child(
                            NyaButton::new("monitoring-delete", t!("common.delete"))
                                .small()
                                .icon("icons/trash.svg")
                                .variant(NyaButtonVariant::Danger)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.confirm_delete_monitoring_dashboard(window, cx)
                                })),
                        ),
                )
            });
        let body = if let Some(draft) = self.draft.clone() {
            self.render_editor(app, draft, cx)
        } else if let Some(dashboard) = dashboard {
            self.render_dashboard(app, dashboard, running, cx)
        } else {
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
                        .max_w(px(520.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .p_8()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.surface))
                        .child(div().child(gpui::svg().size(px(44.)).path("icons/resources.svg")))
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_TITLE_REMS)
                                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                                .text_color(rgb(palette.text))
                                .child(t!("monitoring.emptyTitle")),
                        )
                        .child(
                            div()
                                .text_center()
                                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("monitoring.emptyDescription")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_center()
                                .gap_2()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .child(t!("monitoring.emptyCapabilities")),
                        )
                        .child(
                            NyaButton::new("monitoring-empty-new", t!("monitoring.new"))
                                .variant(NyaButtonVariant::Primary)
                                .icon("icons/plus.svg")
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.monitoring.begin_new(cx)),
                                ),
                        ),
                )
                .into_any_element()
        };
        div()
            .id("monitoring-workspace")
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(include_start_padding, |view| view.pt(px(54.)))
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .child(toolbar)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(title),
            )
            .child(body)
            .into_any_element()
    }

    fn render_editor(
        &self,
        app: &crate::features::NyaTermApp,
        draft: MonitoringDraft,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) -> gpui::AnyElement {
        let palette = app.theme_palette();
        let ids: HashSet<&str> = draft
            .targets
            .iter()
            .map(|target| target.connection_id.as_str())
            .collect();
        let local_checked = ids.contains(LOCAL_TARGET_ID);
        let local_available = app.session.active_is_local_pty();
        let query = self.target_query.trim().to_lowercase();
        let groups = app.connection_state.groups();
        let ssh_connections = app
            .connection_state
            .connections()
            .iter()
            .filter(|connection| matches!(connection.config, ConnectionType::Ssh { .. }))
            .collect::<Vec<_>>();
        let matching_connections = ssh_connections
            .iter()
            .filter(|connection| {
                let group = nyaterm_core::group_path_label(
                    groups,
                    connection.group_id.as_deref(),
                    &t!("monitoring.ungrouped"),
                );
                let search_text = format!(
                    "{} {} {} {}",
                    connection.name,
                    connection.endpoint(),
                    group,
                    connection.description.clone().unwrap_or_default()
                )
                .to_lowercase();
                (!self.show_selected_targets || ids.contains(connection.id.as_str()))
                    && (query.is_empty() || search_text.contains(&query))
            })
            .collect::<Vec<_>>();
        let matching_ids = matching_connections
            .iter()
            .map(|connection| connection.id.clone())
            .collect::<Vec<_>>();
        let matching_targets = matching_connections
            .iter()
            .map(|connection| (connection.id.clone(), connection.name.clone()))
            .collect::<Vec<_>>();
        let all_matching_selected =
            !matching_ids.is_empty() && matching_ids.iter().all(|id| ids.contains(id.as_str()));
        let selected_count = draft.targets.len();
        let available_ids = ssh_connections
            .iter()
            .map(|connection| connection.id.as_str())
            .collect::<HashSet<_>>();
        let missing_rows = draft
            .targets
            .iter()
            .filter(|target| {
                target.connection_id != LOCAL_TARGET_ID
                    && !available_ids.contains(target.connection_id.as_str())
            })
            .map(|target| {
                let id = target.connection_id.clone();
                let label = if target.name_hint.trim().is_empty() {
                    id.clone()
                } else {
                    target.name_hint.clone()
                };
                NyaCheckbox::new(format!("monitor-target-missing-{id}"))
                    .label(label)
                    .detail(t!("monitoring.connectionDeleted"))
                    .checked(true)
                    .on_click(cx.listener(move |app, checked: &bool, _, cx| {
                        if !*checked {
                            if let Some(draft) = app.monitoring.draft.as_mut() {
                                draft.targets.retain(|target| target.connection_id != id);
                            }
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let rows = matching_connections
            .iter()
            .map(|connection| {
                let checked = ids.contains(connection.id.as_str());
                let id = connection.id.clone();
                let name = connection.name.clone();
                let endpoint = connection.endpoint();
                let group = nyaterm_core::group_path_label(
                    groups,
                    connection.group_id.as_deref(),
                    &t!("monitoring.ungrouped"),
                );
                let detail = if group.is_empty() {
                    endpoint
                } else {
                    format!("{group} · {endpoint}")
                };
                NyaCheckbox::new(format!("monitor-target-{id}"))
                    .label(name.clone())
                    .detail(detail)
                    .truncate_label()
                    .checked(checked)
                    .on_click(cx.listener(move |app, checked: &bool, _, cx| {
                        if let Some(draft) = app.monitoring.draft.as_mut() {
                            if *checked {
                                if !draft
                                    .targets
                                    .iter()
                                    .any(|target| target.connection_id == id)
                                {
                                    draft.targets.push(MonitoringDashboardTarget::new(
                                        id.clone(),
                                        name.clone(),
                                    ));
                                }
                            } else {
                                draft.targets.retain(|target| target.connection_id != id);
                            }
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let local_row = NyaCheckbox::new("monitor-target-local")
            .label(t!("monitoring.localShell"))
            .detail(if local_available {
                t!("monitoring.localAvailable")
            } else {
                t!("monitoring.localUnavailable")
            })
            .checked(local_checked)
            .disabled(!local_available)
            .on_click(cx.listener(|app, checked, _, cx| {
                if let Some(draft) = app.monitoring.draft.as_mut() {
                    if *checked {
                        if !draft
                            .targets
                            .iter()
                            .any(|target| target.connection_id == LOCAL_TARGET_ID)
                        {
                            draft.targets.push(MonitoringDashboardTarget::new(
                                LOCAL_TARGET_ID,
                                t!("monitoring.localShell"),
                            ));
                        }
                    } else {
                        draft
                            .targets
                            .retain(|target| target.connection_id != LOCAL_TARGET_ID);
                    }
                }
                cx.notify();
            }));
        let select_targets = matching_targets.clone();
        let clear_targets = matching_targets;
        let left = div()
            .flex_1()
            .min_w(px(300.))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_TITLE_REMS)
                    .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                    .child(if draft.id.is_some() {
                        t!("monitoring.editTitle")
                    } else {
                        t!("monitoring.newTitle")
                    }),
            )
            .child(editor_field(
                palette,
                t!("monitoring.dashboardName"),
                t!("monitoring.dashboardNamePlaceholder"),
                div()
                    .h(px(36.))
                    .w_full()
                    .child(NyaInput::new(&self.name_input)),
            ))
            .child(editor_field(
                palette,
                t!("monitoring.samplingInterval"),
                t!("monitoring.samplingIntervalHint"),
                div()
                    .h(px(36.))
                    .w(px(170.))
                    .child(NyaNumberInput::new(&self.interval_input)),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .text_color(rgb(palette.text))
                            .child(t!("monitoring.layout")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                NyaButton::new("monitor-layout-cards", t!("monitoring.cards"))
                                    .small()
                                    .icon("icons/view-grid.svg")
                                    .selected(draft.layout == MonitoringDashboardLayout::Cards)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(draft) = app.monitoring.draft.as_mut() {
                                            draft.layout = MonitoringDashboardLayout::Cards;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                NyaButton::new("monitor-layout-list", t!("monitoring.list"))
                                    .small()
                                    .icon("icons/view-list.svg")
                                    .selected(draft.layout == MonitoringDashboardLayout::List)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(draft) = app.monitoring.draft.as_mut() {
                                            draft.layout = MonitoringDashboardLayout::List;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .child(t!("monitoring.optionalMetrics")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(
                                NyaCheckbox::new("monitor-gpu")
                                    .label(t!("monitoring.gpu"))
                                    .checked(draft.gpu)
                                    .on_click(cx.listener(|app, checked, _, cx| {
                                        if let Some(draft) = app.monitoring.draft.as_mut() {
                                            draft.gpu = *checked;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                NyaCheckbox::new("monitor-npu")
                                    .label(t!("monitoring.npu"))
                                    .checked(draft.npu)
                                    .on_click(cx.listener(|app, checked, _, cx| {
                                        if let Some(draft) = app.monitoring.draft.as_mut() {
                                            draft.npu = *checked;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("monitoring.baseMetricsHint")),
            );
        let right = div()
            .flex_1()
            .min_w(px(360.))
            .min_h(px(360.))
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                            .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                            .child(t!("monitoring.hosts")),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("monitoring.targetsSelected", count = selected_count)),
                    ),
            )
            .child(div().h(px(36.)).w_full().child(NyaSearchInput::new(
                "monitoring-target-search",
                &self.target_search_input,
            )))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        NyaButton::new("monitoring-target-select-all", t!("monitoring.selectAll"))
                            .small()
                            .disabled(matching_ids.is_empty() || all_matching_selected)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.monitoring.set_target_selection(&select_targets, true);
                                cx.notify();
                            })),
                    )
                    .child(
                        NyaButton::new(
                            "monitoring-target-clear-all",
                            t!("monitoring.clearSelection"),
                        )
                        .small()
                        .disabled(matching_ids.is_empty())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.monitoring.set_target_selection(&clear_targets, false);
                            cx.notify();
                        })),
                    )
                    .child(
                        NyaButton::new(
                            "monitoring-target-selected-only",
                            t!("monitoring.selectedOnly"),
                        )
                        .small()
                        .variant(NyaButtonVariant::Ghost)
                        .selected(self.show_selected_targets)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.monitoring.toggle_selected_target_filter(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(180.))
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows)
                    .children(missing_rows)
                    .child(local_row),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(if matching_ids.is_empty() {
                        t!("monitoring.noHostsFound")
                    } else {
                        t!("monitoring.hostsVisible", count = matching_ids.len())
                    }),
            );
        div()
            .id("monitoring-editor")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_4()
            .flex()
            .flex_wrap()
            .items_start()
            .gap_4()
            .child(left)
            .child(right)
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        NyaButton::new("monitor-cancel", t!("common.cancel"))
                            .on_click(cx.listener(|app, _, _, cx| app.monitoring.cancel_edit(cx))),
                    )
                    .child(
                        NyaButton::new("monitor-save", t!("monitoring.save"))
                            .variant(NyaButtonVariant::Primary)
                            .on_click(
                                cx.listener(|app, _, _, cx| app.save_monitoring_dashboard(cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_dashboard(
        &self,
        app: &crate::features::NyaTermApp,
        dashboard: MonitoringDashboard,
        running: bool,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) -> gpui::AnyElement {
        let palette = app.theme_palette();
        let mut online = 0usize;
        let mut errors = 0usize;
        let mut connecting = 0usize;
        for target in &dashboard.targets {
            let sample = self
                .latest
                .get(&sample_key(&dashboard.id, &target.connection_id));
            if sample.is_some_and(|sample| sample.error.is_some()) {
                errors += 1;
            } else if sample.is_some() {
                online += 1;
            } else if running {
                connecting += 1;
            }
        }
        let summary = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.bg))
            .child(summary_stat(
                palette,
                t!("monitoring.hosts"),
                dashboard.targets.len().to_string(),
            ))
            .child(summary_stat(
                palette,
                t!("monitoring.online"),
                online.to_string(),
            ))
            .child(summary_stat(
                palette,
                t!("monitoring.connecting"),
                connecting.to_string(),
            ))
            .child(summary_stat(
                palette,
                t!("monitoring.errors"),
                errors.to_string(),
            ))
            .child(summary_stat(
                palette,
                t!("monitoring.interval"),
                t!("monitoring.secondsValue", value = dashboard.interval_secs),
            ));
        let content = if dashboard.targets.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(palette.text_muted))
                .child(t!("monitoring.noHosts"))
                .into_any_element()
        } else if dashboard.layout == MonitoringDashboardLayout::Cards {
            let cards = dashboard.targets.iter().map(|target| {
                monitoring_target_card(self, app, &dashboard, target, running, palette, cx)
            });
            div()
                .id("monitoring-dashboard-cards")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .flex()
                .flex_wrap()
                .content_start()
                .gap_3()
                .children(cards)
                .into_any_element()
        } else {
            let rows = dashboard.targets.iter().map(|target| {
                monitoring_target_row(self, app, &dashboard, target, running, palette, cx)
            });
            div()
                .id("monitoring-dashboard-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .flex()
                .flex_col()
                .gap_1()
                .child(monitoring_list_header(palette))
                .children(rows)
                .into_any_element()
        };
        div()
            .id("monitoring-dashboard-content")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(summary)
            .child(content)
            .into_any_element()
    }
}

fn editor_field(
    palette: nyaterm_ui::ThemePalette,
    label: impl Into<gpui::SharedString>,
    hint: impl Into<gpui::SharedString>,
    input: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                .text_color(rgb(palette.text))
                .child(label.into()),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(hint.into()),
        )
        .child(input)
}

fn summary_stat(
    palette: nyaterm_ui::ThemePalette,
    label: impl Into<gpui::SharedString>,
    value: impl Into<gpui::SharedString>,
) -> gpui::Div {
    div()
        .min_w(px(108.))
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(label.into()),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(value.into()),
        )
}

fn monitoring_status(
    sample: Option<&MonitoringSample>,
    running: bool,
) -> (gpui::SharedString, u32) {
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

fn monitoring_status_pill(
    palette: nyaterm_ui::ThemePalette,
    label: gpui::SharedString,
    accent: u32,
) -> gpui::Div {
    let (background, border, text) = palette.tinted_surface(accent, 0.14);
    div()
        .rounded_full()
        .px_2()
        .py_1()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(background))
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(text))
        .child(label)
}

fn monitoring_metric(
    label: impl Into<gpui::SharedString>,
    value: Option<f64>,
    palette: nyaterm_ui::ThemePalette,
    accent: u32,
) -> gpui::Div {
    let label = label.into();
    let value_label = value
        .filter(|value| value.is_finite())
        .map(|value| format!("{value:.1}%"))
        .unwrap_or_else(|| "—".into());
    let ratio = value.unwrap_or_default().clamp(0., 100.) / 100.;
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .child(label)
                .child(value_label),
        )
        .child(
            div()
                .h(px(5.))
                .w_full()
                .rounded_full()
                .bg(rgb(palette.border))
                .child(
                    div()
                        .h(px(5.))
                        .w(gpui::relative(ratio as f32))
                        .rounded_full()
                        .bg(rgb(accent)),
                ),
        )
}

fn monitoring_target_name(
    app: &crate::features::NyaTermApp,
    target: &MonitoringDashboardTarget,
) -> String {
    app.connection_state
        .connection_by_id(&target.connection_id)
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

fn monitoring_target_card(
    state: &MonitoringFeatureState,
    app: &crate::features::NyaTermApp,
    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    palette: nyaterm_ui::ThemePalette,
    cx: &mut Context<crate::features::NyaTermApp>,
) -> gpui::Div {
    let key = sample_key(&dashboard.id, &target.connection_id);
    let sample = state.latest.get(&key);
    let history = state.histories.get(&key).cloned().unwrap_or_default();
    let (status, status_color) = monitoring_status(sample, running);
    let name = monitoring_target_name(app, target);
    let endpoint = app
        .connection_state
        .connection_by_id(&target.connection_id)
        .map(|connection| connection.endpoint());
    let retry_id = target.connection_id.clone();
    let error = sample.and_then(|sample| sample.error.as_deref());
    let mut card = div()
        .w(px(340.))
        .min_w(px(280.))
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                                .child(name),
                        )
                        .when_some(endpoint, |view, endpoint| {
                            view.child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(endpoint),
                            )
                        }),
                )
                .child(monitoring_status_pill(palette, status, status_color)),
        )
        .child(monitoring_metric(
            t!("monitoring.cpu"),
            sample.and_then(|sample| sample.cpu),
            palette,
            palette.primary,
        ))
        .child(monitoring_metric(
            t!("monitoring.memory"),
            sample.and_then(|sample| sample.memory),
            palette,
            palette.accent,
        ))
        .child(monitoring_metric(
            t!("monitoring.disk"),
            sample.and_then(|sample| sample.disk),
            palette,
            palette.warning,
        ));
    if dashboard.metrics.gpu {
        card = card.child(monitoring_metric(
            t!("monitoring.gpu"),
            sample.and_then(|sample| sample.gpu),
            palette,
            palette.success,
        ));
    }
    if dashboard.metrics.npu {
        card = card.child(monitoring_metric(
            t!("monitoring.npu"),
            sample.and_then(|sample| sample.npu),
            palette,
            palette.link,
        ));
    }
    card = card
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(format!(
                    "↓ {} · ↑ {}",
                    monitoring_rate(sample.map_or(0., |sample| sample.rx)),
                    monitoring_rate(sample.map_or(0., |sample| sample.tx))
                ))
                .child(t!("monitoring.samplesValue", count = history.len())),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("monitoring.cpu")),
        )
        .child(monitoring_chart(
            &format!("monitoring-cpu-{}", target.connection_id),
            &history,
            |sample| sample.cpu,
            palette.primary,
            Some(100.),
            palette.border,
        ))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("monitoring.network")),
        )
        .child(monitoring_chart(
            &format!("monitoring-network-{}", target.connection_id),
            &history,
            |sample| Some((sample.rx + sample.tx) / 1024.),
            palette.success,
            None,
            palette.border,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(
                    error
                        .map(|error| format!("{}: {error}", t!("monitoring.error")))
                        .unwrap_or_else(|| {
                            sample
                                .map(|sample| {
                                    format!(
                                        "{} {}",
                                        t!("monitoring.updated"),
                                        crate::features::formatting::format_history_timestamp_ms(
                                            sample.updated_at_ms,
                                        )
                                    )
                                })
                                .unwrap_or_else(|| t!("monitoring.waiting").to_string())
                        }),
                )
                .when(error.is_some() && running, |view| {
                    view.child(
                        NyaButton::new(format!("monitoring-retry-{retry_id}"), t!("common.retry"))
                            .small()
                            .icon("icons/refresh.svg")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.retry_monitoring_target(&retry_id, cx);
                            })),
                    )
                }),
        );
    card
}

fn monitoring_target_row(
    state: &MonitoringFeatureState,
    app: &crate::features::NyaTermApp,
    dashboard: &MonitoringDashboard,
    target: &MonitoringDashboardTarget,
    running: bool,
    palette: nyaterm_ui::ThemePalette,
    cx: &mut Context<crate::features::NyaTermApp>,
) -> gpui::Div {
    let key = sample_key(&dashboard.id, &target.connection_id);
    let sample = state.latest.get(&key);
    let (status, status_color) = monitoring_status(sample, running);
    let name = monitoring_target_name(app, target);
    let endpoint = app
        .connection_state
        .connection_by_id(&target.connection_id)
        .map(|connection| connection.endpoint())
        .unwrap_or_default();
    let retry_id = target.connection_id.clone();
    let history_count = state.histories.get(&key).map_or(0, Vec::len);
    let error = sample.and_then(|sample| sample.error.as_deref());
    let mut row =
        div()
            .w_full()
            .min_w(px(700.))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(div().w(px(220.)).min_w_0().child(name))
            .child(
                div()
                    .w(px(170.))
                    .text_color(rgb(palette.text_muted))
                    .child(endpoint),
            )
            .child(
                div()
                    .w(px(72.))
                    .child(format_percent(sample.and_then(|sample| sample.cpu))),
            )
            .child(
                div()
                    .w(px(72.))
                    .child(format_percent(sample.and_then(|sample| sample.memory))),
            )
            .child(
                div()
                    .w(px(72.))
                    .child(format_percent(sample.and_then(|sample| sample.disk))),
            )
            .child(
                div()
                    .w(px(150.))
                    .text_color(rgb(palette.text_muted))
                    .child(format!(
                        "↓ {} · ↑ {}",
                        monitoring_rate(sample.map_or(0., |sample| sample.rx)),
                        monitoring_rate(sample.map_or(0., |sample| sample.tx))
                    )),
            )
            .child(
                div()
                    .w(px(72.))
                    .child(format_percent(sample.and_then(|sample| sample.gpu))),
            )
            .child(
                div()
                    .w(px(72.))
                    .child(format_percent(sample.and_then(|sample| sample.npu))),
            )
            .child(
                div()
                    .w(px(100.))
                    .child(monitoring_status_pill(palette, status, status_color)),
            )
            .child(div().w(px(110.)).text_color(rgb(palette.text_muted)).child(
                if error.is_some() {
                    t!("monitoring.error").to_string()
                } else if let Some(sample) = sample {
                    crate::features::formatting::format_history_timestamp_ms(sample.updated_at_ms)
                } else {
                    t!("monitoring.waiting").to_string()
                },
            ))
            .child(
                div()
                    .w(px(70.))
                    .text_color(rgb(palette.text_muted))
                    .child(history_count.to_string()),
            );
    if error.is_some() && running {
        row = row.child(
            NyaButton::new(
                format!("monitoring-retry-row-{retry_id}"),
                t!("common.retry"),
            )
            .small()
            .on_click(cx.listener(move |app, _, _, cx| {
                app.retry_monitoring_target(&retry_id, cx);
            })),
        );
    }
    row
}

fn monitoring_list_header(palette: nyaterm_ui::ThemePalette) -> gpui::Div {
    let header = div()
        .w_full()
        .min_w(px(700.))
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(div().w(px(220.)).child(t!("monitoring.host")))
        .child(div().w(px(170.)).child(t!("monitoring.endpoint")))
        .child(div().w(px(72.)).child(t!("monitoring.cpu")))
        .child(div().w(px(72.)).child(t!("monitoring.memory")))
        .child(div().w(px(72.)).child(t!("monitoring.disk")))
        .child(div().w(px(150.)).child(t!("monitoring.network")))
        .child(div().w(px(72.)).child(t!("monitoring.gpu")))
        .child(div().w(px(72.)).child(t!("monitoring.npu")))
        .child(div().w(px(100.)).child(t!("monitoring.status")))
        .child(div().w(px(110.)).child(t!("monitoring.updated")))
        .child(div().w(px(70.)).child(t!("monitoring.samples")));
    header
}

fn format_percent(value: Option<f64>) -> String {
    value
        .filter(|value| value.is_finite())
        .map(|value| format!("{value:.1}%"))
        .unwrap_or_else(|| "—".into())
}

fn monitoring_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec >= 1024. * 1024. {
        format!("{:.1} MiB/s", bytes_per_sec / 1024. / 1024.)
    } else if bytes_per_sec >= 1024. {
        format!("{:.1} KiB/s", bytes_per_sec / 1024.)
    } else {
        format!("{bytes_per_sec:.0} B/s")
    }
}

fn monitoring_chart(
    id: &str,
    history: &[MonitoringSample],
    value: impl Fn(&MonitoringSample) -> Option<f64>,
    color: u32,
    max_value: Option<f64>,
    grid_color: u32,
) -> gpui::Div {
    let points: Arc<[NyaLinePoint]> = history
        .iter()
        .enumerate()
        .map(|(index, sample)| NyaLinePoint {
            x: index as f64,
            value: value(sample),
        })
        .collect();
    let plot = NyaLinePlot::new(
        id.to_string(),
        vec![NyaLineSeries {
            points,
            color: rgb(color).into(),
        }],
        rgb(grid_color).into(),
    );
    let plot = match max_value {
        Some(maximum) => plot.y_max(maximum),
        None => plot,
    };
    div()
        .h(px(58.))
        .w_full()
        .rounded_md()
        .border_1()
        .border_color(rgb(grid_color))
        .child(plot)
}

fn dashboard_options(document: &MonitoringDashboardsDocument) -> Vec<NyaSelectOption> {
    document
        .dashboards
        .iter()
        .map(|dashboard| NyaSelectOption::new(dashboard.id.clone(), dashboard.name.clone()))
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn sample_key(dashboard_id: &str, connection_id: &str) -> String {
    format!("{dashboard_id}\0{connection_id}")
}

fn spawn_monitoring_target(
    dashboard_id: String,
    connection_id: String,
    target_runtime: Result<MonitoringTargetRuntime, String>,
    cancel: CancellationToken,
    sampler: Arc<nyaterm_remote_ops::stats::RemoteStatsSampler>,
    interval_secs: u32,
    gpu_enabled: bool,
    npu_enabled: bool,
    tx: UnboundedSender<MonitoringEvent>,
) {
    let interval = interval_secs.clamp(1, 60);
    std::thread::spawn(move || {
        // Keep the pooled lease alive for the whole collector. The multiplex
        // handle is only usable while its lease is held.
        let (target, _background_lease) = match target_runtime {
            Ok(MonitoringTargetRuntime::Active(target)) => (target, None),
            Ok(MonitoringTargetRuntime::Background(background)) => {
                let lease = match background.acquire(
                    &cancel,
                    std::time::Instant::now() + Duration::from_secs(300),
                ) {
                    Ok(lease) => lease,
                    Err(error) => {
                        let _ = tx.unbounded_send(MonitoringEvent {
                            dashboard_id,
                            connection_id,
                            sample: MonitoringSample::error(error.to_string(), None),
                        });
                        return;
                    }
                };
                let target = HostTarget::Ssh {
                    config: lease.config(),
                    multiplex: Some(lease.connection.handle()),
                };
                (target, Some(lease))
            }
            Err(error) => {
                let _ = tx.unbounded_send(MonitoringEvent {
                    dashboard_id,
                    connection_id,
                    sample: MonitoringSample::error(error, None),
                });
                return;
            }
        };
        let session_key = format!("monitoring:{dashboard_id}:{connection_id}");
        let mut last_sample: Option<MonitoringSample> = None;
        while !cancel.is_cancelled() {
            let result = RemoteStatsService::with_target(target.clone()).snapshot_with_options(
                sampler.as_ref(),
                &session_key,
                RemoteStatsOptions {
                    network_interval: Duration::from_secs(interval as u64),
                    collect_logged_in_users: false,
                },
            );
            let mut sample = match result {
                Ok(stats) => MonitoringSample::from_stats(stats),
                Err(error) => MonitoringSample::error(error.to_string(), last_sample.as_ref()),
            };
            if gpu_enabled {
                sample.gpu = RemoteGpuService::with_target(target.clone())
                    .overview()
                    .ok()
                    .and_then(|overview| {
                        let values = overview
                            .gpus
                            .iter()
                            .filter_map(|gpu| gpu.utilization_gpu_percent)
                            .collect::<Vec<_>>();
                        (!values.is_empty())
                            .then(|| values.iter().sum::<f64>() / values.len() as f64)
                    });
            }
            if npu_enabled {
                sample.npu = RemoteNpuService::with_target(target.clone())
                    .overview()
                    .ok()
                    .and_then(|overview| {
                        let values = overview
                            .npus
                            .iter()
                            .filter_map(|npu| npu.utilization_aicore_percent)
                            .collect::<Vec<_>>();
                        (!values.is_empty())
                            .then(|| values.iter().sum::<f64>() / values.len() as f64)
                    });
            }
            if sample.error.is_none() {
                last_sample = Some(sample.clone());
            }
            let _ = tx.unbounded_send(MonitoringEvent {
                dashboard_id: dashboard_id.clone(),
                connection_id: connection_id.clone(),
                sample,
            });
            for _ in 0..interval.saturating_mul(10) {
                if cancel.is_cancelled() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

enum MonitoringTargetRuntime {
    Active(HostTarget),
    Background(crate::features::capability_runtime::BackgroundTarget),
}

fn monitoring_target(
    app: &mut crate::features::NyaTermApp,
    connection_id: &str,
) -> Result<MonitoringTargetRuntime, String> {
    if connection_id == LOCAL_TARGET_ID {
        let context = app.active_ssh_runtime_context("monitoring the current local shell")?;
        return if context.target.is_local() {
            Ok(MonitoringTargetRuntime::Active(context.target))
        } else {
            // A local target is intentionally tied to a local shell, and
            // never falls back to a saved SSH connection.
            Err("open a local shell before monitoring this target".into())
        };
    }
    let active_matches = app.session.active_id_owned().and_then(|session_id| {
        app.session
            .metadata(&session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref())
            .filter(|id| *id == connection_id)
            .map(|_| session_id)
    });
    if active_matches.is_some() {
        if let Ok(context) = app.active_ssh_runtime_context("monitoring") {
            return Ok(MonitoringTargetRuntime::Active(context.target));
        }
    }
    let target = app
        .prepare_background_target(connection_id, false)
        .map_err(|_| "saved SSH connection could not be prepared".to_string())?;
    Ok(MonitoringTargetRuntime::Background(target))
}

impl crate::features::NyaTermApp {
    pub(in crate::features) fn confirm_delete_monitoring_dashboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dashboard) = self.monitoring.selected().cloned() else {
            return;
        };
        let name = dashboard.name.clone();
        let app = cx.weak_entity();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let app = app.clone();
            NyaConfirmDialog::new(
                dialog.title(t!("monitoring.deleteTitle")).width(420.),
                NyaDialogFooter::new(t!("common.cancel"), t!("common.delete")).danger(),
            )
            .content(div().child(t!("monitoring.deleteConfirm", name = name)))
            .on_confirm(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.delete_monitoring_dashboard(cx));
                true
            })
            .on_cancel(|_, _, _| true)
            .into_dialog()
        });
    }

    pub(in crate::features) fn save_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.monitoring.draft.as_ref() else {
            return;
        };
        let name = draft.name.trim();
        if name.is_empty() {
            self.shell
                .set_status(t!("monitoring.nameRequired").to_string());
            cx.notify();
            return;
        }
        if self.monitoring.document.dashboards.iter().any(|dashboard| {
            dashboard.id != draft.id.clone().unwrap_or_default()
                && dashboard.name.trim().eq_ignore_ascii_case(name)
        }) {
            self.shell
                .set_status(t!("monitoring.duplicateName").to_string());
            cx.notify();
            return;
        }
        let Some(_) = self.monitoring.save_draft(cx) else {
            return;
        };
        let document = self.monitoring.document.clone();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.save_monitoring_dashboards(&document)
            }),
            |app, event, cx| {
                if let Err(error) = event.outcome {
                    app.shell
                        .set_status(t!("monitoring.saveFailed", error = error).to_string());
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn delete_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.monitoring.selected_id.clone() else {
            return;
        };
        self.monitoring.delete_selected(cx);
        let document = self.monitoring.document.clone();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.save_monitoring_dashboards(&document)
            }),
            |app, event, cx| {
                if let Err(error) = event.outcome {
                    app.shell
                        .set_status(t!("monitoring.deleteFailed", error = error).to_string());
                }
                cx.notify();
            },
            cx,
        );
        let _ = id;
        cx.notify();
    }

    pub(in crate::features) fn stop_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        self.monitoring.stop_selected();
        self.shell
            .set_status(t!("monitoring.stoppedNotice").to_string());
        cx.notify();
    }

    pub(in crate::features) fn retry_monitoring_target(
        &mut self,
        connection_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(dashboard) = self.monitoring.selected_with_runtime_targets() else {
            return;
        };
        let Some(cancel) = self.monitoring.running.get(&dashboard.id).cloned() else {
            return;
        };
        let key = sample_key(&dashboard.id, connection_id);
        if let Some(previous) = self.monitoring.target_cancellations.remove(&key) {
            previous.cancel();
        }
        let target_cancel = cancel.child_token();
        self.monitoring
            .target_cancellations
            .insert(key, target_cancel.clone());
        let runtime = monitoring_target(self, connection_id);
        spawn_monitoring_target(
            dashboard.id,
            connection_id.to_string(),
            runtime,
            target_cancel,
            self.remote_ops.stats_sampler(),
            dashboard.interval_secs,
            dashboard.metrics.gpu,
            dashboard.metrics.npu,
            self.monitoring.event_tx.clone(),
        );
        self.shell.set_status(t!("monitoring.retrying").to_string());
        cx.notify();
    }

    pub(in crate::features) fn start_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        let Some(dashboard) = self.monitoring.selected_with_runtime_targets() else {
            return;
        };
        if dashboard.targets.is_empty() {
            self.shell.set_status(t!("monitoring.noHosts").to_string());
            cx.notify();
            return;
        }
        self.monitoring.stop_selected();
        let targets = dashboard
            .targets
            .iter()
            .map(|target| {
                let connection_type = self
                    .connection_state
                    .connection_by_id(&target.connection_id)
                    .map(|connection| connection.config.clone());
                let runtime = match connection_type {
                    None => Err(t!("monitoring.connectionDeleted").to_string()),
                    Some(config) if matches!(config, ConnectionType::Ssh { .. }) => {
                        monitoring_target(self, &target.connection_id)
                    }
                    Some(_) => Err(t!("monitoring.unsupportedConnection").to_string()),
                };
                (target.connection_id.clone(), runtime)
            })
            .collect::<Vec<_>>();
        let tx = self.monitoring.event_tx.clone();
        let sampler = self.remote_ops.stats_sampler();
        self.monitoring
            .start_selected_runtime(dashboard, tx, sampler, targets, cx);
        self.shell.set_status(t!("monitoring.started").to_string());
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{MonitoringDraft, MonitoringSample, format_percent, monitoring_rate};
    use nyaterm_core::MonitoringDashboardLayout;

    #[test]
    fn new_dashboard_defaults_to_card_layout_and_default_interval() {
        let draft = MonitoringDraft::blank();
        assert_eq!(draft.layout, MonitoringDashboardLayout::Cards);
        assert_eq!(draft.interval_secs, 3);
    }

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
    fn error_samples_retain_previous_metrics_without_marking_them_as_fresh() {
        let previous = MonitoringSample {
            cpu: Some(42.),
            memory: Some(55.),
            disk: Some(12.),
            gpu: None,
            npu: None,
            rx: 128.,
            tx: 256.,
            updated_at_ms: 1,
            error: None,
        };
        let error = MonitoringSample::error("offline".into(), Some(&previous));
        assert_eq!(error.cpu, previous.cpu);
        assert_eq!(error.memory, previous.memory);
        assert_eq!(error.rx, previous.rx);
        assert_eq!(error.error.as_deref(), Some("offline"));
        assert!(error.updated_at_ms >= previous.updated_at_ms);
    }
}
