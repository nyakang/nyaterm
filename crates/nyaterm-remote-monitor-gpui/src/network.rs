use nyaterm_ui::plot::NyaLinePoint;
use std::sync::Arc;

/// Immutable projected series, rebuilt only on sampling or selection changes.
/// Advancing the viewport changes its domain, not these point allocations.
#[derive(Default)]
pub struct NetworkChart {
    pub rx: Arc<[NyaLinePoint]>,
    pub tx: Arc<[NyaLinePoint]>,
}

pub struct NetworkChartScale {
    pub x_range: [f64; 2],
    pub peak: Option<f64>,
    pub maximum: f64,
    pub unit: &'static str,
    pub divisor: f64,
    pub available_points: usize,
}

impl NetworkChart {
    pub fn scale(&self, x_range: [f64; 2]) -> NetworkChartScale {
        let visible = |point: &&NyaLinePoint| point.x >= x_range[0] && point.x <= x_range[1];
        let peak = self
            .rx
            .iter()
            .chain(self.tx.iter())
            .filter(visible)
            .filter_map(|point| point.value)
            .filter(|value| value.is_finite() && *value >= 0.)
            .reduce(f64::max);
        let available_points = self
            .rx
            .iter()
            .filter(visible)
            .filter(|point| point.value.is_some())
            .count();
        let units = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"];
        let mut unit = 0;
        let mut divisor = 1.;
        while peak.unwrap_or(0.) / divisor >= 1024. && unit + 1 < units.len() {
            divisor *= 1024.;
            unit += 1;
        }
        let maximum = if peak.unwrap_or(0.) == 0. {
            100.
        } else {
            let step = (peak.unwrap() / divisor * 1.15 / 2.).max(0.01);
            let power = 10_f64.powf(step.log10().floor());
            let nice = [1., 2., 2.5, 5., 10.]
                .into_iter()
                .find(|nice| *nice * power >= step)
                .unwrap_or(10.);
            (2. * nice * power * divisor).min(f64::MAX)
        };
        NetworkChartScale {
            x_range,
            peak,
            maximum,
            unit: units[unit],
            divisor,
            available_points,
        }
    }
}
