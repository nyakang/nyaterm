//! Opt-in aggregate counters; no device identity, pixel data, or input is retained.
use std::sync::OnceLock;
use std::time::Instant;

pub(super) enum DroppedFrame {
    Hidden,
    Stale,
    Replaced,
    Failed,
    Format,
}

#[derive(Default)]
struct Totals {
    uploaded: u64,
    bytes: u64,
    failed: u64,
    dropped: [u64; 5],
    receipt_us: u64,
    receipt_max_us: u64,
    upload_us: u64,
}

pub(super) struct PresentationMetrics(Option<Totals>);

impl Default for PresentationMetrics {
    fn default() -> Self {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        Self(
            ENABLED
                .get_or_init(|| std::env::var("NYATERM_REMOTE_PERF").is_ok_and(|v| v == "1"))
                .then(Totals::default),
        )
    }
}

impl PresentationMetrics {
    pub(super) fn dropped(&mut self, reason: DroppedFrame) {
        if let Some(totals) = &mut self.0 {
            totals.dropped[reason as usize] += 1;
        }
    }

    pub(super) fn upload(
        &mut self,
        bytes: usize,
        received: Instant,
        started: Instant,
        success: bool,
    ) {
        let Some(totals) = &mut self.0 else { return };
        if !success {
            totals.failed += 1;
            return;
        }
        totals.uploaded += 1;
        totals.bytes += bytes as u64;
        let elapsed = received.elapsed().as_micros() as u64;
        totals.receipt_us += elapsed;
        totals.receipt_max_us = totals.receipt_max_us.max(elapsed);
        totals.upload_us += started.elapsed().as_micros() as u64;
        if totals.uploaded.is_multiple_of(120) {
            // GPU completion is asynchronous: these are submission timings.
            tracing::info!(target: "nyaterm::remote_perf", pipeline = "android",
                uploaded = totals.uploaded, bytes = totals.bytes, failed = totals.failed,
                hidden_drops = totals.dropped[0], stale_drops = totals.dropped[1],
                replaced_drops = totals.dropped[2], failed_drops = totals.dropped[3],
                format_drops = totals.dropped[4],
                receipt_to_submit_mean_us = totals.receipt_us / totals.uploaded,
                receipt_to_submit_max_us = totals.receipt_max_us,
                upload_submit_mean_us = totals.upload_us / totals.uploaded,
                "presentation counters");
        }
    }
}
