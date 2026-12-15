//! Immutable projections for the resource panel. The desktop owns retention.
use crate::network::NetworkChart;
use nyaterm_remote_ops::stats::{DiskInfo, NetworkSummaryInfo};
use nyaterm_ui::plot::NyaLinePoint;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn history_window(interval: Duration) -> Duration {
    Duration::from_secs(60).max(interval.saturating_mul(12))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiskKey {
    pub device: String,
    pub mount: String,
}

impl From<&DiskInfo> for DiskKey {
    fn from(disk: &DiskInfo) -> Self {
        Self {
            device: disk.device.clone(),
            mount: disk.mount.clone(),
        }
    }
}

impl DiskKey {
    pub fn matches(&self, disk: &DiskInfo) -> bool {
        self.device == disk.device && self.mount == disk.mount
    }
}

pub struct StatsHistorySample {
    pub sampled_at: Instant,
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disks: HashMap<DiskKey, f64>,
    pub summary: Option<NetworkSummaryInfo>,
    pub interfaces: HashMap<String, NetworkSummaryInfo>,
    pub break_before: bool,
}

impl StatsHistorySample {
    pub fn traffic(&self, interface: Option<&str>) -> Option<NetworkSummaryInfo> {
        match interface {
            Some(nic) => self.interfaces.get(nic).cloned(),
            None => self.summary.clone(),
        }
    }
}

#[derive(Clone, Default)]
pub struct StatsCharts {
    origin: Option<Instant>,
    pub cpu: Arc<[NyaLinePoint]>,
    pub memory: Arc<[NyaLinePoint]>,
    pub disk: Arc<[NyaLinePoint]>,
    pub network: Arc<NetworkChart>,
}

impl StatsCharts {
    pub fn new(
        history: &VecDeque<StatsHistorySample>,
        interface: Option<&str>,
        disk: Option<&DiskKey>,
    ) -> Self {
        let mut charts = Self {
            origin: history.back().map(|sample| sample.sampled_at),
            cpu: project(history, |sample| sample.cpu),
            memory: project(history, |sample| sample.memory),
            ..Self::default()
        };
        charts.select_network(history, interface);
        charts.select_disk(history, disk);
        charts
    }

    pub fn select_network(
        &mut self,
        history: &VecDeque<StatsHistorySample>,
        interface: Option<&str>,
    ) {
        self.network = Arc::new(NetworkChart {
            rx: project(history, |sample| {
                Some(sample.traffic(interface)?.rx_bytes_per_sec)
            }),
            tx: project(history, |sample| {
                Some(sample.traffic(interface)?.tx_bytes_per_sec)
            }),
        });
    }

    pub fn select_disk(&mut self, history: &VecDeque<StatsHistorySample>, disk: Option<&DiskKey>) {
        self.disk = project(history, |sample| sample.disks.get(disk?).copied());
    }

    pub fn x_range(&self, now: Instant, window: Duration) -> [f64; 2] {
        let end = self.origin.map_or(0., |origin| {
            now.saturating_duration_since(origin).as_secs_f64()
        });
        [end - window.as_secs_f64(), end]
    }
}

fn project(
    history: &VecDeque<StatsHistorySample>,
    value: impl Fn(&StatsHistorySample) -> Option<f64>,
) -> Arc<[NyaLinePoint]> {
    let Some(origin) = history.back() else {
        return Arc::from([]);
    };
    let mut points = Vec::with_capacity(history.len());
    for sample in history {
        let x = -origin
            .sampled_at
            .saturating_duration_since(sample.sampled_at)
            .as_secs_f64();
        if sample.break_before {
            points.push(NyaLinePoint { x, value: None });
        }
        points.push(NyaLinePoint {
            x,
            value: value(sample),
        });
    }
    points.into()
}
