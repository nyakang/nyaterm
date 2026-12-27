//! Explicit, multi-connection resource monitoring dashboards.
//!
//! Dashboard definitions are persisted by the store. Runtime state in this
//! module is intentionally ephemeral. Starting a dashboard creates collectors
//! and stopping it only cancels those collectors, so an application restart can
//! never unexpectedly open SSH connections.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::stream::StreamExt as _;
use gpui::{
    AppContext as _, Context, Entity, ScrollHandle, Subscription, UniformListScrollHandle, Window,
    div, prelude::*,
};
use nyaterm_core::{
    ConnectionType, Group, MONITORING_DASHBOARD_DEFAULT_INTERVAL_SECS, MonitoringDashboard,
    MonitoringDashboardLayout, MonitoringDashboardTarget, MonitoringDashboardsDocument,
    build_group_path, natural_compare,
};
use nyaterm_remote_ops::{
    ascend_npu::RemoteNpuService,
    gpu::RemoteGpuService,
    host::HostTarget,
    stats::{RemoteStats, RemoteStatsOptions, RemoteStatsService},
};
use nyaterm_store::StoreDomain;
use nyaterm_ui::{
    NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaInputEvent, NyaInputState,
    NyaNumberInputEvent, NyaNumberInputOptions, NyaNumberInputState, NyaSelectEvent,
    NyaSelectOption, NyaSelectState,
};
use rust_i18n::t;
use tokio_util::sync::CancellationToken;

mod dashboard_view;
mod editor;
mod tab;

pub(super) const MAX_HISTORY: usize = 60;
pub(super) const LOCAL_TARGET_ID: &str = "__nyaterm_current_local__";
pub(super) const UNGROUPED_FILTER_VALUE: &str = "__nyaterm_ungrouped__";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MonitoringSortKey {
    Host,
    Status,
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
}

impl MonitoringSortKey {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Status => "status",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Disk => "disk",
            Self::Network => "network",
            Self::Gpu => "gpu",
            Self::Npu => "npu",
        }
    }

    const fn default_direction(self) -> MonitoringSortDirection {
        match self {
            Self::Host | Self::Status => MonitoringSortDirection::Asc,
            Self::Cpu | Self::Memory | Self::Disk | Self::Network | Self::Gpu | Self::Npu => {
                MonitoringSortDirection::Desc
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MonitoringSortDirection {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MonitoringSortState {
    pub(super) key: MonitoringSortKey,
    pub(super) direction: MonitoringSortDirection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MonitoringNameValidation {
    Valid,
    Empty,
    Duplicate,
}

#[derive(Clone, Debug)]
pub(super) struct MonitoringSample {
    pub(super) cpu: Option<f64>,
    pub(super) memory: Option<f64>,
    pub(super) disk: Option<f64>,
    pub(super) gpu: Option<f64>,
    pub(super) npu: Option<f64>,
    pub(super) rx: f64,
    pub(super) tx: f64,
    pub(super) updated_at_ms: u64,
    pub(super) error: Option<String>,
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
pub(super) struct MonitoringDraft {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) targets: Vec<MonitoringDashboardTarget>,
    pub(super) layout: MonitoringDashboardLayout,
    pub(super) gpu: bool,
    pub(super) npu: bool,
    pub(super) interval_secs: u32,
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
            name: self.name.trim().to_string(),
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
    pub(super) draft: Option<MonitoringDraft>,
    pub(super) name_validation_attempted: bool,
    pub(super) name_input: Entity<NyaInputState>,
    pub(super) interval_input: Entity<NyaNumberInputState>,
    pub(super) target_search_input: Entity<NyaInputState>,
    pub(super) target_query: String,
    pub(super) show_selected_targets: bool,
    pub(super) group_filter_select: Entity<NyaSelectState>,
    pub(super) selected_group_filter: Option<String>,
    collapsed_groups: HashSet<String>,
    pub(super) dashboard_select: Entity<NyaSelectState>,
    _name_subscription: Subscription,
    _interval_subscription: Subscription,
    _target_search_subscription: Subscription,
    _group_filter_subscription: Subscription,
    _dashboard_subscription: Subscription,
    running: HashMap<String, CancellationToken>,
    pub(super) histories: HashMap<String, Vec<MonitoringSample>>,
    pub(super) latest: HashMap<String, MonitoringSample>,
    ephemeral_local_targets: HashMap<String, MonitoringDashboardTarget>,
    target_cancellations: HashMap<String, CancellationToken>,
    card_columns: usize,
    hovered_target_id: Option<String>,
    sort: Option<MonitoringSortState>,
    list_scroll: UniformListScrollHandle,
    table_horizontal_scroll: ScrollHandle,
    pub(super) editor_host_scroll: UniformListScrollHandle,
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
        let name_input = cx.new(|cx| {
            NyaInputState::new(cx, "").placeholder(t!("monitoring.dashboardNameInputPlaceholder"))
        });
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
        let group_filter_select = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![NyaSelectOption::new("", t!("monitoring.allGroups"))],
                Some(String::new()),
            )
            .placeholder(t!("monitoring.allGroups"))
            .searchable(true)
        });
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
        let group_filter_subscription = cx.subscribe(
            &group_filter_select,
            |app, _, event: &NyaSelectEvent, cx| {
                let NyaSelectEvent::Changed(value) = event;
                app.monitoring.selected_group_filter =
                    value.clone().filter(|value| !value.is_empty());
                cx.notify();
            },
        );
        let dashboard_subscription =
            cx.subscribe(&dashboard_select, |app, _, event: &NyaSelectEvent, cx| {
                let NyaSelectEvent::Changed(value) = event;
                app.monitoring.selected_id = value.clone();
                cx.notify();
            });
        let (event_tx, event_rx) = unbounded();
        Self {
            document,
            selected_id,
            draft: None,
            name_validation_attempted: false,
            name_input,
            interval_input,
            target_search_input,
            target_query: String::new(),
            show_selected_targets: false,
            group_filter_select,
            selected_group_filter: None,
            collapsed_groups: HashSet::new(),
            dashboard_select,
            _name_subscription: name_subscription,
            _interval_subscription: interval_subscription,
            _target_search_subscription: target_search_subscription,
            _group_filter_subscription: group_filter_subscription,
            _dashboard_subscription: dashboard_subscription,
            running: HashMap::new(),
            histories: HashMap::new(),
            latest: HashMap::new(),
            ephemeral_local_targets: HashMap::new(),
            target_cancellations: HashMap::new(),
            card_columns: 3,
            hovered_target_id: None,
            sort: None,
            list_scroll: UniformListScrollHandle::new(),
            table_horizontal_scroll: ScrollHandle::new(),
            editor_host_scroll: UniformListScrollHandle::new(),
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

    pub(super) fn is_running(&self, dashboard_id: &str) -> bool {
        self.running.contains_key(dashboard_id)
    }

    pub(super) fn latest_sample(
        &self,
        dashboard_id: &str,
        connection_id: &str,
    ) -> Option<&MonitoringSample> {
        self.latest.get(&sample_key(dashboard_id, connection_id))
    }

    pub(super) fn card_columns(&self) -> usize {
        self.card_columns
    }

    pub(super) fn set_card_columns(&mut self, columns: usize) -> bool {
        let clamped = columns.clamp(1, 4);
        if self.card_columns == clamped {
            false
        } else {
            self.card_columns = clamped;
            true
        }
    }

    pub(super) fn list_scroll(&self) -> &UniformListScrollHandle {
        &self.list_scroll
    }

    pub(super) fn table_horizontal_scroll(&self) -> &ScrollHandle {
        &self.table_horizontal_scroll
    }

    pub(super) fn is_target_hovered(&self, connection_id: &str) -> bool {
        self.hovered_target_id.as_deref() == Some(connection_id)
    }

    pub(super) fn set_target_hovered(&mut self, connection_id: &str, hovered: bool) -> bool {
        if hovered {
            if self.is_target_hovered(connection_id) {
                return false;
            }
            self.hovered_target_id = Some(connection_id.to_string());
            true
        } else if self.is_target_hovered(connection_id) {
            self.hovered_target_id = None;
            true
        } else {
            false
        }
    }

    pub(super) fn sort(&self) -> Option<MonitoringSortState> {
        self.sort
    }

    pub(super) fn cycle_sort(&mut self, key: MonitoringSortKey) {
        let default_dir = key.default_direction();
        self.sort = match self.sort {
            Some(current) if current.key == key => {
                if current.direction == default_dir {
                    Some(MonitoringSortState {
                        key,
                        direction: match default_dir {
                            MonitoringSortDirection::Asc => MonitoringSortDirection::Desc,
                            MonitoringSortDirection::Desc => MonitoringSortDirection::Asc,
                        },
                    })
                } else {
                    None
                }
            }
            _ => Some(MonitoringSortState {
                key,
                direction: default_dir,
            }),
        };
    }

    pub(super) fn sorted_targets(
        &self,
        app: &crate::features::NyaTermApp,
        dashboard: &MonitoringDashboard,
        running: bool,
    ) -> Vec<MonitoringDashboardTarget> {
        let mut targets = dashboard.targets.clone();
        let Some(sort) = self.sort else {
            return targets;
        };
        targets.sort_by(|left, right| {
            let left_sample = self.latest_sample(&dashboard.id, &left.connection_id);
            let right_sample = self.latest_sample(&dashboard.id, &right.connection_id);
            let left_name = dashboard_view::monitoring_target_name(
                app.connection_state.connection_by_id(&left.connection_id),
                left,
            );
            let right_name = dashboard_view::monitoring_target_name(
                app.connection_state.connection_by_id(&right.connection_id),
                right,
            );
            let order = match sort.key {
                MonitoringSortKey::Host => natural_compare(&left_name, &right_name),
                MonitoringSortKey::Status => status_rank(left_sample, running)
                    .cmp(&status_rank(right_sample, running))
                    .then_with(|| natural_compare(&left_name, &right_name)),
                MonitoringSortKey::Cpu => compare_optional_metric(
                    left_sample.and_then(|s| s.cpu),
                    right_sample.and_then(|s| s.cpu),
                ),
                MonitoringSortKey::Memory => compare_optional_metric(
                    left_sample.and_then(|s| s.memory),
                    right_sample.and_then(|s| s.memory),
                ),
                MonitoringSortKey::Disk => compare_optional_metric(
                    left_sample.and_then(|s| s.disk),
                    right_sample.and_then(|s| s.disk),
                ),
                MonitoringSortKey::Network => compare_optional_metric(
                    left_sample.map(|s| s.rx + s.tx),
                    right_sample.map(|s| s.rx + s.tx),
                ),
                MonitoringSortKey::Gpu => compare_optional_metric(
                    left_sample.and_then(|s| s.gpu),
                    right_sample.and_then(|s| s.gpu),
                ),
                MonitoringSortKey::Npu => compare_optional_metric(
                    left_sample.and_then(|s| s.npu),
                    right_sample.and_then(|s| s.npu),
                ),
            };
            let directed = match sort.direction {
                MonitoringSortDirection::Asc => order,
                MonitoringSortDirection::Desc => order.reverse(),
            };
            directed.then_with(|| natural_compare(&left_name, &right_name))
        });
        targets
    }

    fn selected(&self) -> Option<&MonitoringDashboard> {
        self.selected_id.as_deref().and_then(|id| {
            self.document
                .dashboards
                .iter()
                .find(|dashboard| dashboard.id == id)
        })
    }

    pub(super) fn selected_with_runtime_targets(&self) -> Option<MonitoringDashboard> {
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

    fn sync_editor_group_options(
        &mut self,
        groups: &[Group],
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let mut options = vec![NyaSelectOption::new("", t!("monitoring.allGroups"))];
        let mut group_entries: Vec<(String, String)> = groups
            .iter()
            .filter(|g| !g.id.trim().is_empty())
            .map(|g| {
                let label = connection_group_label(groups, Some(g.id.as_str()), "");
                (g.id.clone(), label)
            })
            .filter(|(_, label)| !label.is_empty())
            .collect();
        group_entries.sort_by(|left, right| natural_compare(&left.1, &right.1));
        for (id, path) in group_entries {
            options.push(NyaSelectOption::new(id, path.clone()).search_text(path.to_lowercase()));
        }
        options.push(NyaSelectOption::new(
            UNGROUPED_FILTER_VALUE,
            t!("monitoring.ungrouped"),
        ));
        self.selected_group_filter = None;
        self.group_filter_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected_value(Some(String::new()), cx);
        });
    }

    pub(super) fn unique_default_dashboard_name(&self, base: &str) -> String {
        let exists = |candidate: &str| {
            self.document
                .dashboards
                .iter()
                .any(|d| d.name.trim().eq_ignore_ascii_case(candidate))
        };
        if !exists(base) {
            return base.to_string();
        }
        for index in 2..=999 {
            let candidate = format!("{base} {index}");
            if !exists(&candidate) {
                return candidate;
            }
        }
        format!("{base} {}", nyaterm_core::uuid())
    }

    pub(super) fn begin_new_with(
        &mut self,
        initial_name: String,
        initial_targets: Vec<MonitoringDashboardTarget>,
        groups: &[Group],
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let mut draft = MonitoringDraft::blank();
        if let Some(current) = self.selected() {
            draft.layout = current.layout;
        }
        draft.name = initial_name.clone();
        draft.targets = initial_targets;
        self.name_validation_attempted = false;
        self.name_input.update(cx, |input, cx| {
            input.set_placeholder(t!("monitoring.dashboardNameInputPlaceholder"), cx);
            input.set_content(&initial_name, cx);
        });
        self.interval_input
            .update(cx, |input, cx| input.set_content("3", cx));
        self.target_search_input.update(cx, |input, cx| {
            input.set_placeholder(t!("monitoring.searchHosts"), cx);
            input.set_content("", cx);
        });
        self.target_query.clear();
        self.show_selected_targets = false;
        self.collapsed_groups.clear();
        self.sync_editor_group_options(groups, cx);
        self.draft = Some(draft);
        cx.notify();
    }

    pub(super) fn begin_edit(
        &mut self,
        groups: &[Group],
        cx: &mut Context<crate::features::NyaTermApp>,
    ) -> bool {
        let Some(dashboard) = self.selected_with_runtime_targets() else {
            return false;
        };
        let draft = MonitoringDraft::from_dashboard(&dashboard);
        self.name_validation_attempted = false;
        self.name_input.update(cx, |input, cx| {
            input.set_placeholder(t!("monitoring.dashboardNameInputPlaceholder"), cx);
            input.set_content(&draft.name, cx);
        });
        self.interval_input.update(cx, |input, cx| {
            input.set_content(&draft.interval_secs.to_string(), cx);
        });
        self.target_search_input.update(cx, |input, cx| {
            input.set_placeholder(t!("monitoring.searchHosts"), cx);
            input.set_content("", cx);
        });
        self.target_query.clear();
        self.show_selected_targets = false;
        self.collapsed_groups.clear();
        self.sync_editor_group_options(groups, cx);
        self.draft = Some(draft);
        cx.notify();
        true
    }

    pub(super) fn cancel_edit(&mut self, cx: &mut Context<crate::features::NyaTermApp>) {
        self.draft = None;
        self.name_validation_attempted = false;
        self.target_query.clear();
        self.show_selected_targets = false;
        self.selected_group_filter = None;
        self.collapsed_groups.clear();
        cx.notify();
    }

    pub(super) fn set_draft_interval(
        &mut self,
        secs: u32,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        let clamped = secs.clamp(1, 60);
        if let Some(draft) = self.draft.as_mut() {
            draft.interval_secs = clamped;
        }
        self.interval_input
            .update(cx, |input, cx| input.set_content(&clamped.to_string(), cx));
        cx.notify();
    }

    pub(super) fn validate_draft_name(&self, draft: &MonitoringDraft) -> MonitoringNameValidation {
        validate_dashboard_name(&self.document, draft.id.as_deref(), &draft.name)
    }

    pub(super) fn is_group_collapsed(&self, group_key: &str) -> bool {
        self.collapsed_groups.contains(group_key)
    }

    pub(super) fn toggle_group_collapsed(&mut self, group_key: &str) {
        if !self.collapsed_groups.remove(group_key) {
            self.collapsed_groups.insert(group_key.to_string());
        }
    }

    pub(super) fn set_single_target(&mut self, id: &str, name: &str, selected: bool) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if selected {
            if !draft
                .targets
                .iter()
                .any(|target| target.connection_id == id)
            {
                draft.targets.push(MonitoringDashboardTarget::new(
                    id.to_string(),
                    name.to_string(),
                ));
            }
        } else {
            draft.targets.retain(|target| target.connection_id != id);
        }
    }

    pub(super) fn toggle_local_target(&mut self, selected: bool) {
        self.set_single_target(LOCAL_TARGET_ID, &t!("monitoring.localShell"), selected);
    }

    pub(super) fn remove_target(&mut self, id: &str) {
        if let Some(draft) = self.draft.as_mut() {
            draft.targets.retain(|target| target.connection_id != id);
        }
    }

    pub(super) fn set_target_selection(&mut self, targets: &[(String, String)], selected: bool) {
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

    pub(super) fn toggle_selected_target_filter(
        &mut self,
        cx: &mut Context<crate::features::NyaTermApp>,
    ) {
        self.show_selected_targets = !self.show_selected_targets;
        cx.notify();
    }

    fn set_selected_layout(&mut self, layout: MonitoringDashboardLayout) -> bool {
        let Some(id) = self.selected_id.as_deref() else {
            return false;
        };
        let Some(dashboard) = self
            .document
            .dashboards
            .iter_mut()
            .find(|dashboard| dashboard.id == id)
        else {
            return false;
        };
        if dashboard.layout == layout {
            return false;
        }
        dashboard.layout = layout;
        true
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
        self.name_validation_attempted = false;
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
        if let Some(old_id) = old_id.as_deref()
            && old_id != dashboard.id
            && let Some(token) = self.running.remove(old_id)
        {
            token.cancel();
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
            spawn_monitoring_target(MonitoringTargetSpawn {
                dashboard_id: dashboard.id.clone(),
                connection_id,
                target_runtime,
                cancel: target_cancel,
                sampler: sampler.clone(),
                interval_secs: dashboard.interval_secs,
                gpu_enabled: dashboard.metrics.gpu,
                npu_enabled: dashboard.metrics.npu,
                tx: tx.clone(),
            });
        }
        cx.notify();
    }

    pub(in crate::features) fn render(
        &self,
        app: &crate::features::NyaTermApp,
        cx: &mut Context<crate::features::NyaTermApp>,
        include_start_padding: bool,
    ) -> gpui::AnyElement {
        dashboard_view::render_workspace(self, app, cx, include_start_padding)
    }
}

pub(super) fn validate_dashboard_name(
    document: &MonitoringDashboardsDocument,
    editing_id: Option<&str>,
    name: &str,
) -> MonitoringNameValidation {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return MonitoringNameValidation::Empty;
    }
    let current_id = editing_id.unwrap_or_default();
    if document.dashboards.iter().any(|dashboard| {
        dashboard.id != current_id && dashboard.name.trim().eq_ignore_ascii_case(trimmed)
    }) {
        return MonitoringNameValidation::Duplicate;
    }
    MonitoringNameValidation::Valid
}

/// Resolves a connection's group breadcrumb without prepending any synthetic
/// root label. Returns `ungrouped_label` only when the connection has no valid
/// group.
pub(super) fn connection_group_label(
    groups: &[Group],
    group_id: Option<&str>,
    ungrouped_label: &str,
) -> String {
    let segments: Vec<String> = build_group_path(groups, group_id)
        .into_iter()
        .filter(|segment| segment.id.is_some())
        .map(|segment| segment.name)
        .collect();
    if segments.is_empty() {
        ungrouped_label.to_string()
    } else {
        segments.join(" / ")
    }
}

fn status_rank(sample: Option<&MonitoringSample>, running: bool) -> u8 {
    if !running {
        3
    } else if sample.is_some_and(|s| s.error.is_some()) {
        0
    } else if sample.is_none() {
        1
    } else {
        2
    }
}

fn compare_optional_metric(left: Option<f64>, right: Option<f64>) -> Ordering {
    match (
        left.filter(|v| v.is_finite()),
        right.filter(|v| v.is_finite()),
    ) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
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

pub(super) fn sample_key(dashboard_id: &str, connection_id: &str) -> String {
    format!("{dashboard_id}\0{connection_id}")
}

struct MonitoringTargetSpawn {
    dashboard_id: String,
    connection_id: String,
    target_runtime: Result<MonitoringTargetRuntime, String>,
    cancel: CancellationToken,
    sampler: Arc<nyaterm_remote_ops::stats::RemoteStatsSampler>,
    interval_secs: u32,
    gpu_enabled: bool,
    npu_enabled: bool,
    tx: UnboundedSender<MonitoringEvent>,
}

fn spawn_monitoring_target(config: MonitoringTargetSpawn) {
    let MonitoringTargetSpawn {
        dashboard_id,
        connection_id,
        target_runtime,
        cancel,
        sampler,
        interval_secs,
        gpu_enabled,
        npu_enabled,
        tx,
    } = config;
    let interval = interval_secs.clamp(1, 60);
    std::thread::spawn(move || {
        // Keep the pooled lease alive for the whole collector. The multiplex
        // handle is only usable while its lease is held.
        let (target, _background_lease) = match target_runtime {
            Ok(MonitoringTargetRuntime::Active(target)) => (*target, None),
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
    Active(Box<HostTarget>),
    Background(Box<crate::features::capability_runtime::BackgroundTarget>),
}

fn monitoring_target(
    app: &mut crate::features::NyaTermApp,
    connection_id: &str,
) -> Result<MonitoringTargetRuntime, String> {
    if connection_id == LOCAL_TARGET_ID {
        let context = app.active_ssh_runtime_context("monitoring the current local shell")?;
        return if context.target.is_local() {
            Ok(MonitoringTargetRuntime::Active(Box::new(context.target)))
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
    if active_matches.is_some()
        && let Ok(context) = app.active_ssh_runtime_context("monitoring")
    {
        return Ok(MonitoringTargetRuntime::Active(Box::new(context.target)));
    }
    let target = app
        .prepare_background_target(connection_id, false)
        .map_err(|_| "saved SSH connection could not be prepared".to_string())?;
    Ok(MonitoringTargetRuntime::Background(Box::new(target)))
}

impl crate::features::NyaTermApp {
    pub(super) fn ssh_connection_count(&self) -> usize {
        self.connection_state
            .connections()
            .iter()
            .filter(|conn| matches!(conn.config, ConnectionType::Ssh { .. }))
            .count()
    }

    pub(in crate::features) fn open_monitoring_target_terminal(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if connection_id == LOCAL_TARGET_ID {
            self.start_local_session(window, cx);
            return;
        }
        if self
            .connection_state
            .connection_by_id(connection_id)
            .is_some()
        {
            let id = connection_id.to_string();
            self.start_saved_connections_by_ids(std::slice::from_ref(&id), window, cx);
        }
    }

    pub(in crate::features) fn set_monitoring_dashboard_layout(
        &mut self,
        layout: MonitoringDashboardLayout,
        cx: &mut Context<Self>,
    ) {
        if !self.monitoring.set_selected_layout(layout) {
            return;
        }
        self.persist_monitoring_dashboards(cx);
        cx.notify();
    }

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

    pub(super) fn try_submit_monitoring_dashboard(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(draft) = self.monitoring.draft.as_ref() else {
            return true;
        };
        self.monitoring.name_validation_attempted = true;
        match self.monitoring.validate_draft_name(draft) {
            MonitoringNameValidation::Empty => {
                self.shell
                    .set_status(t!("monitoring.nameRequired").to_string());
                cx.notify();
                false
            }
            MonitoringNameValidation::Duplicate => {
                self.shell
                    .set_status(t!("monitoring.duplicateName").to_string());
                cx.notify();
                false
            }
            MonitoringNameValidation::Valid => {
                let Some(_) = self.monitoring.save_draft(cx) else {
                    return true;
                };
                self.persist_monitoring_dashboards(cx);
                cx.notify();
                true
            }
        }
    }

    fn persist_monitoring_dashboards(&mut self, cx: &mut Context<Self>) {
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
    }

    pub(in crate::features) fn delete_monitoring_dashboard(&mut self, cx: &mut Context<Self>) {
        if self.monitoring.selected_id.is_none() {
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
        spawn_monitoring_target(MonitoringTargetSpawn {
            dashboard_id: dashboard.id,
            connection_id: connection_id.to_string(),
            target_runtime: runtime,
            cancel: target_cancel,
            sampler: self.remote_ops.stats_sampler(),
            interval_secs: dashboard.interval_secs,
            gpu_enabled: dashboard.metrics.gpu,
            npu_enabled: dashboard.metrics.npu,
            tx: self.monitoring.event_tx.clone(),
        });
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
                if target.connection_id == LOCAL_TARGET_ID {
                    return (
                        target.connection_id.clone(),
                        monitoring_target(self, LOCAL_TARGET_ID),
                    );
                }
                let connection_type = self
                    .connection_state
                    .connection_by_id(&target.connection_id)
                    .map(|connection| connection.config.clone());
                let runtime = match connection_type {
                    None => Err(t!("monitoring.connectionDeleted").to_string()),
                    Some(ConnectionType::Ssh { .. }) => {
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
    use nyaterm_core::{
        Group, MonitoringDashboard, MonitoringDashboardLayout, MonitoringDashboardsDocument,
    };

    use crate::features::monitoring::dashboard_view::responsive_monitoring_card_columns;
    use crate::features::monitoring::{
        MonitoringDraft, MonitoringNameValidation, MonitoringSample, connection_group_label,
        format_percent, monitoring_rate, nice_network_scale_kib, validate_dashboard_name,
    };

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

    #[test]
    fn connection_group_label_never_prefixes_named_groups_with_ungrouped() {
        let groups = vec![
            Group {
                id: "prod".into(),
                name: "Production".into(),
                parent_id: None,
                ..Default::default()
            },
            Group {
                id: "k8s".into(),
                name: "K8s".into(),
                parent_id: Some("prod".into()),
                ..Default::default()
            },
        ];
        assert_eq!(
            connection_group_label(&groups, Some("k8s"), "Ungrouped"),
            "Production / K8s"
        );
        assert_eq!(
            connection_group_label(&groups, None, "Ungrouped"),
            "Ungrouped"
        );
        assert_eq!(
            connection_group_label(&groups, Some("deleted"), "Ungrouped"),
            "Ungrouped"
        );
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

    #[test]
    fn validate_dashboard_name_checks_empty_and_case_insensitive_duplicates() {
        let document = MonitoringDashboardsDocument {
            dashboards: vec![MonitoringDashboard {
                id: "d1".into(),
                name: "Cluster A".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            validate_dashboard_name(&document, None, "   "),
            MonitoringNameValidation::Empty
        );
        assert_eq!(
            validate_dashboard_name(&document, None, "cluster a"),
            MonitoringNameValidation::Duplicate
        );
        assert_eq!(
            validate_dashboard_name(&document, Some("d1"), "Cluster A"),
            MonitoringNameValidation::Valid
        );
    }
}
