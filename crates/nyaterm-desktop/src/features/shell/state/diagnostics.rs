use super::ShellFeatureState;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(in crate::features::shell) struct ShellDiagnosticState {
    pub(super) renderer: Option<gpui::GpuSpecs>,
    pub(super) renderer_probed: bool,
    pub(super) last_log_at: HashMap<&'static str, Instant>,
}
impl ShellDiagnosticState {
    pub(in crate::features) fn should_log(
        &mut self,
        key: &'static str,
        now: Instant,
        throttle: Duration,
    ) -> bool {
        if self.last_log_at.get(key).is_some_and(|last| {
            now.checked_duration_since(*last)
                .is_some_and(|elapsed| elapsed < throttle)
        }) {
            return false;
        }
        self.last_log_at.insert(key, now);
        true
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn capture_renderer(&mut self, window: &gpui::Window) {
        if !self.diagnostics.renderer_probed {
            self.diagnostics.renderer = window.gpu_specs();
            self.diagnostics.renderer_probed = true;
        }
    }

    pub(in crate::features) fn renderer(&self) -> Option<&gpui::GpuSpecs> {
        self.diagnostics.renderer.as_ref()
    }
}
