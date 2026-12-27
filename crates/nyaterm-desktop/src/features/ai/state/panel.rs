use super::AiFeatureState;
use crate::models::{AiDetectedErrorState, AiInputField};
use gpui::Pixels;
use nyaterm_core::AiAgentKind;
use std::collections::HashMap;
use std::time::Instant;

/// Panel chrome: status line, focus routing and the detected-error banner.
pub(super) struct AiPanelState {
    pub(super) execution_menu_open: bool,
    pub(super) permission_edit: Option<super::PermissionEdit>,
    pub(super) reasoning_menu_open: bool,
    /// Agent runtime restored when the composer switches from Ask back to
    /// Agent. Ask persists `Nyaterm` as the default kind, so this choice is
    /// remembered for the process lifetime only.
    pub(super) last_agent_kind: AiAgentKind,
    pub(super) status: String,
    pub(super) focused_field: AiInputField,
    pub(super) detected_error: Option<AiDetectedErrorState>,
    pub(super) error_notice_at: HashMap<String, Instant>,
    pub(super) panel_refresh_requested: bool,
    pub(super) stream_refresh_generation: u64,
    pub(super) stream_refresh_pending: bool,
    /// Manual floor for the composer prompt box. `0` leaves the content-driven
    /// auto-grow untouched, which also doubles as the resize's lower bound.
    pub(super) composer_min_height: f32,
    pub(super) composer_resize: Option<AiComposerResize>,
}

/// Pointer-driven composer height drag. `start_height` is the box's measured
/// height at press so the floor tracks the visible top edge, not a stale floor.
#[derive(Clone, Copy)]
pub(super) struct AiComposerResize {
    pub(super) start_y: Pixels,
    pub(super) start_height: Pixels,
    pub(super) start_floor: f32,
}
impl AiPanelState {
    pub(super) fn start_composer_resize(&mut self, start_y: Pixels, start_height: Pixels) {
        self.composer_resize = Some(AiComposerResize {
            start_y,
            start_height,
            start_floor: self.composer_min_height,
        });
    }

    pub(super) fn update_composer_resize(
        &mut self,
        current_y: Pixels,
        natural_height: Pixels,
        maximum_height: Pixels,
    ) -> Option<f32> {
        let state = self.composer_resize?;
        let delta = f32::from(state.start_y - current_y);
        let maximum = maximum_height
            .max(gpui::px(0.))
            .min(crate::features::ai::panel::layout::COMPOSER_HEIGHT_MAX);
        let floor = (f32::from(state.start_height) + delta).min(f32::from(maximum));
        // A click or an upward drag already at the ceiling must not overwrite
        // a taller runtime preference hidden by the current panel size.
        self.composer_min_height =
            if delta == 0. || (delta > 0. && floor <= f32::from(state.start_height)) {
                state.start_floor
            } else if delta < 0. && floor <= f32::from(natural_height.min(maximum)) {
                0.
            } else {
                floor
            };
        Some(self.composer_min_height)
    }

    pub(super) fn finish_composer_resize(&mut self) -> bool {
        self.composer_resize.take().is_some()
    }

    pub(in crate::features) fn dismiss_detected_error(&mut self) {
        self.detected_error = None;
        self.status = "terminal error notice dismissed".to_string();
    }
}
impl AiFeatureState {
    pub(in crate::features) fn request_panel_refresh(&mut self) -> bool {
        if self.panel.panel_refresh_requested {
            return false;
        }
        self.panel.panel_refresh_requested = true;
        true
    }

    pub(in crate::features) fn take_panel_refresh_request(&mut self) -> bool {
        std::mem::take(&mut self.panel.panel_refresh_requested)
    }

    pub(in crate::features) fn clear_panel_refresh_request(&mut self) {
        self.panel.panel_refresh_requested = false;
        self.panel.stream_refresh_generation = self.panel.stream_refresh_generation.wrapping_add(1);
        self.panel.stream_refresh_pending = false;
    }

    pub(in crate::features) fn request_stream_refresh(&mut self) -> Option<u64> {
        if self.panel.stream_refresh_pending {
            return None;
        }
        self.panel.stream_refresh_pending = true;
        Some(self.panel.stream_refresh_generation)
    }

    pub(in crate::features) fn take_stream_refresh(&mut self, generation: u64) -> bool {
        if generation != self.panel.stream_refresh_generation {
            return false;
        }
        std::mem::take(&mut self.panel.stream_refresh_pending)
    }

    pub(in crate::features) fn panel_status(&self) -> &str {
        &self.panel.status
    }

    pub(in crate::features) fn set_panel_status(&mut self, status: impl Into<String>) {
        self.panel.status = status.into();
    }

    pub(in crate::features) fn reasoning_menu_is_open(&self) -> bool {
        self.panel.reasoning_menu_open
    }

    pub(in crate::features) fn toggle_reasoning_menu(&mut self) -> bool {
        let open = !self.panel.reasoning_menu_open;
        self.close_transient_menus();
        self.panel.reasoning_menu_open = open;
        open
    }

    pub(in crate::features) fn panel_execution_menu_is_open(&self) -> bool {
        self.panel.execution_menu_open
    }

    pub(in crate::features) fn composer_min_height(&self) -> f32 {
        self.panel.composer_min_height
    }

    pub(in crate::features) fn composer_is_resizing(&self) -> bool {
        self.panel.composer_resize.is_some()
    }

    pub(in crate::features) fn start_composer_resize(
        &mut self,
        start_y: Pixels,
        start_height: Pixels,
    ) {
        self.panel.start_composer_resize(start_y, start_height);
    }

    pub(in crate::features) fn update_composer_resize(
        &mut self,
        current_y: Pixels,
        natural_height: Pixels,
        maximum_height: Pixels,
    ) -> Option<f32> {
        self.panel
            .update_composer_resize(current_y, natural_height, maximum_height)
    }

    pub(in crate::features) fn finish_composer_resize(&mut self) -> bool {
        self.panel.finish_composer_resize()
    }

    pub(in crate::features) fn toggle_execution_menu(&mut self) -> bool {
        self.history.open = false;
        self.history.query.clear();
        self.panel.reasoning_menu_open = false;
        self.panel.permission_edit = None;
        self.panel.execution_menu_open = !self.panel.execution_menu_open;
        if self.panel.execution_menu_open {
            self.discovery.menu_open = false;
        }
        self.panel.execution_menu_open
    }

    pub(in crate::features) fn close_execution_menu(&mut self) {
        self.panel.execution_menu_open = false;
        self.panel.permission_edit = None;
    }

    pub(in crate::features) fn panel_detected_error(&self) -> Option<&AiDetectedErrorState> {
        self.panel.detected_error.as_ref()
    }

    pub(in crate::features) fn dismiss_detected_error(&mut self) {
        self.panel.dismiss_detected_error();
    }

    pub(in crate::features) fn clear_detected_error(&mut self) {
        self.panel.detected_error = None;
    }

    pub(in crate::features) fn note_detected_error(
        &mut self,
        session_id: String,
        output: String,
        now: Instant,
    ) -> bool {
        if self
            .panel
            .error_notice_at
            .get(&session_id)
            .is_some_and(|last| now.duration_since(*last) < std::time::Duration::from_secs(30))
        {
            return false;
        }
        self.panel.error_notice_at.insert(session_id.clone(), now);
        self.panel.detected_error = Some(AiDetectedErrorState { session_id, output });
        self.panel.status = "terminal error detected".to_string();
        true
    }

    pub(in crate::features) fn close_transient_menus(&mut self) {
        self.history.open = false;
        self.discovery.menu_open = false;
        self.panel.execution_menu_open = false;
        self.panel.permission_edit = None;
        self.panel.reasoning_menu_open = false;
    }

    pub(in crate::features) fn transient_menus_are_open(&self) -> bool {
        self.history.open
            || self.discovery.menu_open
            || self.panel.execution_menu_open
            || self.panel.reasoning_menu_open
    }
}
