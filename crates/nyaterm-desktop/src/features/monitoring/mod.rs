//! Explicit, multi-connection resource monitoring dashboards.
//!
//! Dashboard definitions are persisted by the store.  Runtime state in this
//! module is intentionally ephemeral.  Starting a dashboard creates collectors
//! and stopping it only cancels those collectors, so an application restart can
//! never unexpectedly open SSH connections.

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::stream::StreamExt as _;
use gpui::{AppContext as _, Context, Entity, Subscription, div, prelude::*, px, rgb};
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
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaInput, NyaInputEvent, NyaInputState,
    NyaScrollable, NyaSelect, NyaSelectEvent, NyaSelectOption, NyaSelectState,
};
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
            layout: MonitoringDashboardLayout::List,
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
    interval_input: Entity<NyaInputState>,
    dashboard_select: Entity<NyaSelectState>,
    _name_subscription: Subscription,
    _interval_subscription: Subscription,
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
        let interval_input = cx.new(|cx| NyaInputState::new(cx, "3"));
        let dashboard_select = cx.new(|cx| {
            NyaSelectState::new(cx, options, selected_id.clone())
                .placeholder("Select a monitoring dashboard")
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
        let interval_subscription =
            cx.subscribe(&interval_input, |app, _, event: &NyaInputEvent, cx| {
                if let NyaInputEvent::Changed(value) | NyaInputEvent::Submitted(value) = event {
                    if let Some(draft) = app.monitoring.draft.as_mut() {
                        draft.interval_secs = value.parse::<u32>().unwrap_or(3).clamp(1, 60);
                    }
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
            dashboard_select,
            _name_subscription: name_subscription,
            _interval_subscription: interval_subscription,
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
        self.stop_selected();
        let draft = MonitoringDraft::blank();
        self.name_input
            .update(cx, |input, cx| input.set_content("", cx));
        self.interval_input
            .update(cx, |input, cx| input.set_content("3", cx));
        self.draft = Some(draft);
        cx.notify();
    }

    fn begin_edit(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        let Some(dashboard) = self.selected_with_runtime_targets() else {
            return;
        };
        self.stop_selected();
        let draft = MonitoringDraft::from_dashboard(&dashboard);
        self.name_input
            .update(cx, |input, cx| input.set_content(&draft.name, cx));
        self.interval_input.update(cx, |input, cx| {
            input.set_content(&draft.interval_secs.to_string(), cx)
        });
        self.draft = Some(draft);
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        self.draft = None;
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
        let old_id = self.selected_id.clone();
        if let Some(old_id) = old_id.as_deref() {
            if old_id != dashboard.id {
                self.running.remove(old_id).map(|token| token.cancel());
            }
        }
        let changed_targets_or_metrics = self
            .document
            .dashboards
            .iter()
            .find(|item| item.id == dashboard.id)
            .is_some_and(|existing| {
                existing.targets != dashboard.targets || existing.metrics != dashboard.metrics
            });
        if changed_targets_or_metrics {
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
    ) -> gpui::AnyElement {
        let palette = app.theme_palette();
        let dashboard = self.selected_with_runtime_targets();
        let running = dashboard
            .as_ref()
            .is_some_and(|dashboard| self.running.contains_key(&dashboard.id));
        let toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(palette.border))
            .child(
                div()
                    .w(px(240.))
                    .child(NyaSelect::new(&self.dashboard_select)),
            )
            .child(
                NyaButton::new("monitoring-new", "New dashboard")
                    .small()
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.monitoring.begin_new(cx);
                    })),
            )
            .when(dashboard.is_some(), |bar| {
                bar.child(
                    NyaButton::new("monitoring-edit", "Edit")
                        .small()
                        .on_click(cx.listener(|app, _, _, cx| app.monitoring.begin_edit(cx))),
                )
                .child(
                    NyaButton::new("monitoring-delete", "Delete")
                        .small()
                        .variant(NyaButtonVariant::Danger)
                        .on_click(cx.listener(|app, _, _, cx| app.delete_monitoring_dashboard(cx))),
                )
                .child(
                    NyaButton::new(
                        if running {
                            "monitoring-stop"
                        } else {
                            "monitoring-start"
                        },
                        if running {
                            "Stop monitoring"
                        } else {
                            "Start monitoring"
                        },
                    )
                    .small()
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if running {
                            app.stop_monitoring_dashboard(cx);
                        } else {
                            app.start_monitoring_dashboard(cx);
                        }
                    })),
                )
                .child(
                    NyaButton::new("monitoring-clear", "Clear history")
                        .small()
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.monitoring.clear_history();
                            cx.notify();
                        })),
                )
            });
        let body = if let Some(draft) = self.draft.clone() {
            self.render_editor(app, draft, cx)
        } else if let Some(dashboard) = dashboard {
            self.render_dashboard(app, dashboard, running, cx)
        } else {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .child("Create a monitoring dashboard to begin")
                        .child(
                            NyaButton::new("monitoring-empty-new", "New dashboard")
                                .variant(NyaButtonVariant::Primary)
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
            .flex()
            .flex_col()
            .bg(rgb(palette.bg))
            .child(toolbar)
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
        let available_ssh_ids: HashSet<String> = app
            .connection_state
            .connections()
            .iter()
            .filter(|connection| matches!(connection.config, ConnectionType::Ssh { .. }))
            .map(|connection| connection.id.clone())
            .collect();
        let rows = app
            .connection_state
            .connections()
            .iter()
            .filter(|connection| matches!(connection.config, ConnectionType::Ssh { .. }))
            .map(|connection| {
                let checked = ids.contains(connection.id.as_str());
                let id = connection.id.clone();
                let name = connection.name.clone();
                NyaCheckbox::new(format!("monitor-target-{id}"))
                    .label(name.clone())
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
            });
        let missing_rows = draft
            .targets
            .iter()
            .filter(|target| {
                target.connection_id != LOCAL_TARGET_ID
                    && !available_ssh_ids.contains(&target.connection_id)
            })
            .map(|target| {
                let id = target.connection_id.clone();
                let name = if target.name_hint.trim().is_empty() {
                    format!("{id} (connection deleted)")
                } else {
                    format!("{} (connection deleted)", target.name_hint)
                };
                NyaCheckbox::new(format!("monitor-target-missing-{id}"))
                    .label(name)
                    .checked(true)
                    .on_click(cx.listener(move |app, checked: &bool, _, cx| {
                        if !*checked {
                            if let Some(draft) = app.monitoring.draft.as_mut() {
                                draft.targets.retain(|target| target.connection_id != id);
                            }
                            cx.notify();
                        }
                    }))
            });
        div()
            .flex_1()
            .overflow_y_scrollbar()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_size(px(16.)).child(if draft.id.is_some() {
                "Edit monitoring dashboard"
            } else {
                "New monitoring dashboard"
            }))
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child("Dashboard name"),
            )
            .child(
                div()
                    .h(px(36.))
                    .w(px(420.))
                    .child(NyaInput::new(&self.name_input)),
            )
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child("Sampling interval (seconds, 1–60)"),
            )
            .child(
                div()
                    .h(px(36.))
                    .w(px(140.))
                    .child(NyaInput::new(&self.interval_input)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        NyaCheckbox::new("monitor-layout-cards")
                            .label("Card layout")
                            .checked(draft.layout == MonitoringDashboardLayout::Cards)
                            .on_click(cx.listener(|app, checked, _, cx| {
                                if let Some(draft) = app.monitoring.draft.as_mut() {
                                    draft.layout = if *checked {
                                        MonitoringDashboardLayout::Cards
                                    } else {
                                        MonitoringDashboardLayout::List
                                    };
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        NyaCheckbox::new("monitor-gpu")
                            .label("GPU")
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
                            .label("NPU")
                            .checked(draft.npu)
                            .on_click(cx.listener(|app, checked, _, cx| {
                                if let Some(draft) = app.monitoring.draft.as_mut() {
                                    draft.npu = *checked;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child("SSH connections"),
            )
            .children(rows)
            .children(missing_rows)
            .child(
                NyaCheckbox::new("monitor-target-local")
                    .label(if local_available {
                        "Current local shell"
                    } else {
                        "Current local shell (unavailable)"
                    })
                    .checked(local_checked)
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
                                        "Current local shell",
                                    ));
                                }
                            } else {
                                draft
                                    .targets
                                    .retain(|target| target.connection_id != LOCAL_TARGET_ID);
                            }
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        NyaButton::new("monitor-save", "Save")
                            .variant(NyaButtonVariant::Primary)
                            .on_click(
                                cx.listener(|app, _, _, cx| app.save_monitoring_dashboard(cx)),
                            ),
                    )
                    .child(
                        NyaButton::new("monitor-cancel", "Cancel")
                            .on_click(cx.listener(|app, _, _, cx| app.monitoring.cancel_edit(cx))),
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
        let cards = dashboard.targets.iter().map(|target| {
            let name = app
                .connection_state
                .connection_by_id(&target.connection_id)
                .map(|connection| connection.name.clone())
                .unwrap_or_else(|| format!("{} (connection deleted)", target.name_hint));
            let key = sample_key(&dashboard.id, &target.connection_id);
            let sample = self.latest.get(&key);
            let history = self.histories.get(&key).cloned().unwrap_or_default();
            let cpu = sample
                .and_then(|sample| sample.cpu)
                .map(|value| format!("{value:.1}%"))
                .unwrap_or_else(|| "—".into());
            let memory = sample
                .and_then(|sample| sample.memory)
                .map(|value| format!("{value:.1}%"))
                .unwrap_or_else(|| "—".into());
            let disk = sample
                .and_then(|sample| sample.disk)
                .map(|value| format!("{value:.1}%"))
                .unwrap_or_else(|| "—".into());
            let network = sample
                .map(|sample| {
                    format!(
                        "↓ {:.1} KB/s · ↑ {:.1} KB/s",
                        sample.rx / 1024.,
                        sample.tx / 1024.
                    )
                })
                .unwrap_or_else(|| "—".into());
            let gpu = sample
                .and_then(|sample| sample.gpu)
                .map(|value| format!("GPU {value:.1}%"))
                .unwrap_or_else(|| "GPU —".into());
            let npu = sample
                .and_then(|sample| sample.npu)
                .map(|value| format!("NPU {value:.1}%"))
                .unwrap_or_else(|| "NPU —".into());
            let updated = sample
                .map(|sample| format!("Updated {}", format_sample_time(sample.updated_at_ms)))
                .unwrap_or_else(|| "Updated —".into());
            let status = if !running {
                "Stopped"
            } else if sample.is_some_and(|sample| sample.error.is_some()) {
                "Error"
            } else if sample.is_some() {
                "Online"
            } else {
                "Connecting"
            };
            let retry_id = target.connection_id.clone();
            let has_error = sample.is_some_and(|sample| sample.error.is_some());
            let body = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.surface))
                .child(div().flex().justify_between().child(name).child(status))
                .child(format!("CPU  {cpu}   Memory  {memory}   Disk  {disk}"))
                .child(network)
                .child(updated)
                .when(dashboard.metrics.gpu, |view| view.child(gpu))
                .when(dashboard.metrics.npu, |view| view.child(npu))
                .child(format!("{} samples", history.len()))
                .when(has_error && running, |view| {
                    view.child(
                        NyaButton::new("monitoring-retry-target", "Retry")
                            .small()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.retry_monitoring_target(&retry_id, cx);
                            })),
                    )
                });
            if dashboard.layout == MonitoringDashboardLayout::Cards {
                div()
                    .w(px(340.))
                    .child(body)
                    .child(monitoring_chart(
                        &format!("monitoring-cpu-{}", target.connection_id),
                        &history,
                        |sample| sample.cpu,
                        palette.primary,
                        Some(100.),
                    ))
                    .child(monitoring_chart(
                        &format!("monitoring-memory-{}", target.connection_id),
                        &history,
                        |sample| sample.memory,
                        palette.accent,
                        Some(100.),
                    ))
                    .child(monitoring_chart(
                        &format!("monitoring-network-{}", target.connection_id),
                        &history,
                        |sample| Some((sample.rx + sample.tx) / 1024.),
                        palette.success,
                        None,
                    ))
            } else {
                div().w_full().child(body)
            }
        });
        div()
            .id("monitoring-dashboard-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_4()
            .flex()
            .flex_wrap()
            .gap_3()
            .when(dashboard.layout == MonitoringDashboardLayout::List, |view| {
                view.child(
                    div()
                        .w_full()
                        .px_3()
                        .py_2()
                        .text_color(rgb(palette.text_muted))
                        .child("Target        CPU        Memory        Disk        Network        Status"),
                )
            })
            .children(cards)
            .into_any_element()
    }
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

fn format_sample_time(timestamp_ms: u64) -> String {
    let total_seconds = timestamp_ms / 1_000 % (24 * 60 * 60);
    format!(
        "{:02}:{:02}:{:02}",
        total_seconds / 3_600,
        total_seconds / 60 % 60,
        total_seconds % 60
    )
}

fn sample_key(dashboard_id: &str, connection_id: &str) -> String {
    format!("{dashboard_id}\0{connection_id}")
}

fn monitoring_chart(
    id: &str,
    history: &[MonitoringSample],
    value: impl Fn(&MonitoringSample) -> Option<f64>,
    color: u32,
    max_value: Option<f64>,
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
        rgb(0x334155).into(),
    );
    let plot = match max_value {
        Some(maximum) => plot.y_max(maximum),
        None => plot,
    };
    div()
        .h(px(58.))
        .w_full()
        .rounded_sm()
        .border_1()
        .border_color(rgb(0x334155))
        .child(plot)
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
    pub(in crate::features) fn save_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.monitoring.draft.as_ref() else {
            return;
        };
        let name = draft.name.trim();
        if name.is_empty() {
            self.shell.set_status("enter a dashboard name".to_string());
            cx.notify();
            return;
        }
        if self.monitoring.document.dashboards.iter().any(|dashboard| {
            dashboard.id != draft.id.clone().unwrap_or_default()
                && dashboard.name.trim().eq_ignore_ascii_case(name)
        }) {
            self.shell
                .set_status("a dashboard with this name already exists".to_string());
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
                        .set_status(format!("monitoring dashboard save failed: {error}"));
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
                        .set_status(format!("monitoring dashboard delete failed: {error}"));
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
        self.shell.set_status("monitoring stopped".to_string());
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
        self.shell
            .set_status("retrying monitoring target".to_string());
        cx.notify();
    }

    pub(in crate::features) fn start_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        let Some(dashboard) = self.monitoring.selected_with_runtime_targets() else {
            return;
        };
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
                    None => Err("saved SSH connection was deleted".to_string()),
                    Some(config) if matches!(config, ConnectionType::Ssh { .. }) => {
                        monitoring_target(self, &target.connection_id)
                    }
                    Some(_) => Err("connection type does not support resource monitoring".into()),
                };
                (target.connection_id.clone(), runtime)
            })
            .collect::<Vec<_>>();
        let tx = self.monitoring.event_tx.clone();
        let sampler = self.remote_ops.stats_sampler();
        self.monitoring
            .start_selected_runtime(dashboard, tx, sampler, targets, cx);
        self.shell.set_status("monitoring started".to_string());
        cx.notify();
    }
}
