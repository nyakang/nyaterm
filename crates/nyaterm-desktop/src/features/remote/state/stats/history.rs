use nyaterm_remote_monitor_gpui::history::{
    DiskKey, StatsCharts, StatsHistorySample, history_window,
};
use nyaterm_remote_ops::stats::{RemoteStats, network_stale_after};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_HISTORY_SAMPLES: usize = 256;

#[derive(Default)]
pub(super) struct StatsSessionState {
    pub history: VecDeque<StatsHistorySample>,
    pub charts: StatsCharts,
    pub expanded: bool,
    pub disks_expanded: bool,
    pub selected_disk: Option<DiskKey>,
    pub last_success_at: Option<Instant>,
    pub failures: u8,
    interval: Duration,
}

impl StatsSessionState {
    pub fn record(&mut self, stats: &RemoteStats, interface: Option<&str>) {
        let sampled_at = stats
            .network_sample_time
            .sampled_at
            .unwrap_or_else(Instant::now);
        let interval = stats.network_sample_time.interval;
        let sample = StatsHistorySample {
            sampled_at,
            cpu: stats.cpu.usage.filter(|v| (0.0..=100.0).contains(v)),
            memory: stats.memory.usage_percent(),
            disks: stats
                .disks
                .iter()
                .filter_map(|disk| Some((DiskKey::from(disk), disk.usage_percent()?)))
                .collect(),
            summary: stats.network_traffic(),
            interfaces: stats
                .networks
                .iter()
                .filter_map(|network| Some((network.nic.clone(), network.traffic()?)))
                .collect(),
            break_before: self.last_success_at.is_some_and(|previous| {
                sampled_at.saturating_duration_since(previous)
                    > network_stale_after(interval.max(self.interval))
            }),
        };
        if !self
            .selected_disk
            .as_ref()
            .is_some_and(|key| stats.disks.iter().any(|disk| key.matches(disk)))
        {
            self.selected_disk = stats
                .disks
                .iter()
                .find(|disk| disk.mount == "/")
                .or_else(|| stats.disks.first())
                .map(DiskKey::from);
        }
        self.last_success_at = Some(sampled_at);
        self.interval = interval;
        self.failures = 0;
        self.push(sample, interface);
    }

    pub fn fail(&mut self, now: Instant, interface: Option<&str>) {
        self.failures = self.failures.saturating_add(1);
        if self.failures == 1 {
            self.push(
                StatsHistorySample {
                    sampled_at: now,
                    cpu: None,
                    memory: None,
                    disks: Default::default(),
                    summary: None,
                    interfaces: Default::default(),
                    break_before: false,
                },
                interface,
            );
        }
    }

    fn push(&mut self, sample: StatsHistorySample, interface: Option<&str>) {
        let window = history_window(self.interval);
        while self
            .history
            .front()
            .is_some_and(|old| sample.sampled_at.saturating_duration_since(old.sampled_at) > window)
            || self.history.len() >= MAX_HISTORY_SAMPLES
        {
            self.history.pop_front();
        }
        self.history.push_back(sample);
        self.charts = StatsCharts::new(&self.history, interface, self.selected_disk.as_ref());
    }

    pub fn select(&mut self, interface: Option<&str>) {
        self.charts.select_network(&self.history, interface);
    }

    #[cfg(test)]
    fn scale(&self, now: Instant) -> nyaterm_remote_monitor_gpui::network::NetworkChartScale {
        self.charts
            .network
            .scale(self.charts.x_range(now, history_window(self.interval)))
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_HISTORY_SAMPLES, StatsSessionState};
    use nyaterm_remote_ops::stats::{
        NetworkInfo, NetworkRateStatus, NetworkSampleTime, NetworkSummaryInfo, RemoteStats,
    };
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn stats(at: Instant, status: NetworkRateStatus, rx: f64, tx: f64) -> RemoteStats {
        RemoteStats {
            network_sample_time: NetworkSampleTime {
                sampled_at: Some(at),
                interval: Duration::from_secs(3),
            },
            networks: vec![NetworkInfo {
                nic: "eth0".into(),
                state: "up".into(),
                rate_status: status,
                rx_bytes_per_sec: rx,
                tx_bytes_per_sec: tx,
            }],
            network_summary: NetworkSummaryInfo {
                rx_bytes_per_sec: rx,
                tx_bytes_per_sec: tx,
            },
            ..Default::default()
        }
    }

    #[test]
    fn time_window_scales_with_interval_and_shrinks_on_next_sample() {
        use super::history_window;
        for (interval, seconds) in [(1, 60), (3, 60), (5, 60), (10, 120), (30, 360), (60, 720)] {
            assert_eq!(
                history_window(Duration::from_secs(interval)),
                Duration::from_secs(seconds)
            );
        }
        let now = Instant::now();
        let mut state = StatsSessionState::default();
        let mut data = stats(now, NetworkRateStatus::Unavailable, 0., 0.);
        data.network_sample_time.interval = Duration::from_secs(60);
        data.memory.available = 100;
        for i in 0..14 {
            data.network_sample_time.sampled_at = Some(now + Duration::from_secs(i * 60));
            state.record(&data, None);
        }
        assert_eq!(state.history.len(), 13);
        assert_eq!(state.charts.memory[0].value, Some(0.));
        assert_eq!(state.charts.cpu[0].value, None);
        assert_eq!(state.charts.network.rx[0].value, None);
        assert_eq!(
            state.scale(now + Duration::from_secs(780)).x_range,
            [-720., 0.]
        );
        data.network_sample_time.interval = Duration::from_secs(3);
        data.network_sample_time.sampled_at = Some(now + Duration::from_secs(783));
        state.record(&data, None);
        assert_eq!(state.history.len(), 2);
        state.fail(now + Duration::from_secs(786), None);
        assert_eq!(state.charts.memory[2].value, None);
    }

    #[test]
    fn warmup_is_missing_and_short_irregular_history_keeps_a_sixty_second_domain() {
        let mut state = StatsSessionState::default();
        let now = Instant::now();
        state.record(&stats(now, NetworkRateStatus::WarmingUp, 0., 0.), None);
        assert!(state.charts.network.rx[0].value.is_none());
        assert_eq!(state.scale(now).peak, None);
        state.record(
            &stats(
                now + Duration::from_secs(3),
                NetworkRateStatus::Available,
                100.,
                200.,
            ),
            None,
        );
        state.record(
            &stats(
                now + Duration::from_millis(7500),
                NetworkRateStatus::Available,
                50.,
                75.,
            ),
            None,
        );
        let scale = state.scale(now + Duration::from_millis(7500));
        assert_eq!(scale.x_range, [-60., 0.]);
        assert_eq!(
            state
                .charts
                .network
                .rx
                .iter()
                .map(|point| point.x)
                .collect::<Vec<_>>(),
            vec![-7.5, -4.5, 0.]
        );
        assert_eq!(
            (state.charts.network.rx[2].x - state.charts.network.rx[1].x)
                / (scale.x_range[1] - scale.x_range[0]),
            0.075
        );
        assert_eq!(scale.available_points, 2);
        assert_eq!(
            state
                .charts
                .network
                .rx
                .iter()
                .map(|point| point.x)
                .collect::<Vec<_>>(),
            state
                .charts
                .network
                .tx
                .iter()
                .map(|point| point.x)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn visible_peak_excludes_expired_points_and_has_a_shared_nice_y_axis() {
        let mut state = StatsSessionState::default();
        let now = Instant::now();
        state.record(
            &stats(now, NetworkRateStatus::Available, 90. * 1024., 120. * 1024.),
            None,
        );
        let scale = state.scale(now);
        assert_eq!(scale.peak, Some(120. * 1024.));
        assert_eq!(scale.maximum, 200. * 1024.);
        assert_eq!(scale.unit, "KiB/s");
        assert!(scale.maximum >= scale.peak.unwrap() * 1.15);
        let empty = state.scale(now + Duration::from_secs(61));
        assert_eq!(empty.peak, None);
        assert_eq!(empty.available_points, 0);
        assert_eq!(empty.x_range, [1., 61.]);
        assert_eq!(empty.maximum, 100.);
        state.record(
            &stats(
                now + Duration::from_secs(61),
                NetworkRateStatus::Available,
                0.,
                0.,
            ),
            None,
        );
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.scale(now + Duration::from_secs(61)).peak, Some(0.));
    }

    #[test]
    fn failure_and_long_gaps_break_lines_without_erasing_success_time() {
        let mut state = StatsSessionState::default();
        let now = Instant::now();
        state.record(&stats(now, NetworkRateStatus::Available, 10., 20.), None);
        state.fail(now + Duration::from_secs(3), None);
        let history = state.charts.cpu.clone();
        state.fail(now + Duration::from_secs(6), None);
        assert!(
            Arc::ptr_eq(&history, &state.charts.cpu),
            "consecutive failures must not grow history"
        );
        assert_eq!(state.last_success_at, Some(now));
        state.record(
            &stats(
                now + Duration::from_secs(7),
                NetworkRateStatus::Available,
                30.,
                40.,
            ),
            None,
        );
        assert_eq!(state.failures, 0);
        assert!(
            state.charts.network.rx[1..state.charts.network.rx.len() - 1]
                .iter()
                .any(|point| point.value.is_none())
        );
        state.record(
            &stats(
                now + Duration::from_secs(30),
                NetworkRateStatus::Available,
                30.,
                40.,
            ),
            None,
        );
        assert_eq!(
            state.charts.network.rx[state.charts.network.rx.len() - 2].value,
            None
        );
    }

    #[test]
    fn selection_missing_interfaces_and_bounded_history_preserve_real_zero() {
        let mut state = StatsSessionState::default();
        let now = Instant::now();
        for _ in 0..MAX_HISTORY_SAMPLES + 10 {
            state.record(
                &stats(now, NetworkRateStatus::Available, 0., 0.),
                Some("eth0"),
            );
        }
        assert_eq!(state.history.len(), MAX_HISTORY_SAMPLES);
        assert!(
            state
                .charts
                .network
                .rx
                .iter()
                .all(|point| point.value == Some(0.))
        );
        state.select(Some("missing"));
        assert!(
            state
                .charts
                .network
                .rx
                .iter()
                .all(|point| point.value.is_none())
        );
        state.select(None);
        assert_eq!(state.scale(now).peak, Some(0.));
    }
}
