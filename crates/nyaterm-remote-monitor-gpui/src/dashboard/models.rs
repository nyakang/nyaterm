use gpui::{Entity, RenderImage, Rgba, ScrollHandle, UniformListScrollHandle};
use nyaterm_core::{MonitoringDashboard, MonitoringDashboardTarget, natural_compare};
use nyaterm_remote_ops::stats::RemoteStats;
use nyaterm_ui::{NyaSelectState, ThemePalette, icons::IconDef};
use std::{cmp::Ordering, collections::HashMap, sync::Arc};
pub const MAX_HISTORY: usize = 60;
pub const LOCAL_TARGET_ID: &str = "__nyaterm_current_local__";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitoringSortKey {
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
    pub const fn as_str(self) -> &'static str {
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

    pub const fn default_direction(self) -> MonitoringSortDirection {
        match self {
            Self::Host | Self::Status => MonitoringSortDirection::Asc,
            Self::Cpu | Self::Memory | Self::Disk | Self::Network | Self::Gpu | Self::Npu => {
                MonitoringSortDirection::Desc
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitoringSortDirection {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitoringSortState {
    pub key: MonitoringSortKey,
    pub direction: MonitoringSortDirection,
}

#[derive(Clone, Debug)]
pub struct MonitoringSample {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
    pub gpu: Option<f64>,
    pub npu: Option<f64>,
    pub rx: f64,
    pub tx: f64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
}

impl MonitoringSample {
    pub fn from_stats(stats: RemoteStats, now: u64) -> Self {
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
            updated_at_ms: now,
            error: None,
        }
    }

    pub fn error(message: String, previous: Option<&Self>, now: u64) -> Self {
        let mut sample = previous.cloned().unwrap_or(Self {
            cpu: None,
            memory: None,
            disk: None,
            gpu: None,
            npu: None,
            rx: 0.,
            tx: 0.,
            updated_at_ms: now,
            error: None,
        });
        sample.updated_at_ms = now;
        sample.error = Some(message);
        sample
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

pub struct DashboardTargetPresentation {
    pub name: String,
    pub endpoint: String,
    pub icon: Option<IconDef>,
    pub custom_icon: Option<Arc<RenderImage>>,
    pub sample: Option<MonitoringSample>,
    pub history: Arc<Vec<MonitoringSample>>,
    pub hovered: bool,
}
pub struct DashboardSnapshot {
    pub palette: ThemePalette,
    pub dashboard: Option<MonitoringDashboard>,
    pub running: bool,
    pub targets: HashMap<String, DashboardTargetPresentation>,
    pub dashboard_select: Entity<NyaSelectState>,
    pub columns: usize,
    pub sort: Option<MonitoringSortState>,
    pub vertical: UniformListScrollHandle,
    pub horizontal: ScrollHandle,
    pub surface_color: Box<dyn Fn(u32) -> Rgba>,
    pub timestamp: fn(u64) -> String,
}
impl DashboardSnapshot {
    pub(super) fn sorted_targets(
        &self,
        dashboard: &MonitoringDashboard,
        running: bool,
    ) -> Vec<MonitoringDashboardTarget> {
        let mut targets = dashboard.targets.clone();
        let Some(sort) = self.sort else {
            return targets;
        };
        targets.sort_by(|left, right| {
            let left = &self.targets[&left.connection_id];
            let right = &self.targets[&right.connection_id];
            let left_sample = left.sample.as_ref();
            let right_sample = right.sample.as_ref();
            let left_name = &left.name;
            let right_name = &right.name;
            let order = match sort.key {
                MonitoringSortKey::Host => natural_compare(left_name, right_name),
                MonitoringSortKey::Status => status_rank(left_sample, running)
                    .cmp(&status_rank(right_sample, running))
                    .then_with(|| natural_compare(left_name, right_name)),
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
            directed.then_with(|| natural_compare(left_name, right_name))
        });
        targets
    }
}
