use super::ShellFeatureState;
use crate::models::{
    NavItem, PanelOpenMode, PanelResizeSide, PanelResizeState, PanelSide, PanelStackResizeState,
    RightFocus,
};
use gpui::{Pixels, Point};
use std::collections::HashMap;

pub(in crate::features::shell) const PANEL_STACK_MIN_HEIGHT: f32 = 48.;
pub(in crate::features::shell) const FLOATING_PANEL_CLICK_SLOP: f32 = 4.;
/// A left-button press that started outside every open floating panel.
///
/// Both panel identities are snapshotted so a click that toggles a panel (the
/// activity bar) invalidates the record instead of dismissing a panel the same
/// gesture opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::features) struct FloatingOutsidePress {
    pub(in crate::features::shell) panels: [Option<NavItem>; 2],
    pub(in crate::features::shell) position: Point<Pixels>,
}

impl FloatingOutsidePress {
    pub(in crate::features::shell) fn is_click_at(self, position: Point<Pixels>) -> bool {
        let dx = f32::from(position.x - self.position.x);
        let dy = f32::from(position.y - self.position.y);
        dx.abs().max(dy.abs()) <= FLOATING_PANEL_CLICK_SLOP
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features::shell) enum FloatingPressSource {
    NativePending,
    Gpui,
}

pub(super) struct FloatingPanelPress {
    pub(super) id: u64,
    pub(super) source: FloatingPressSource,
    // None still records an observed press: closing its popup must not let
    // the subsequent GPUI capture arm a dismissal for the same gesture.
    pub(super) candidate: Option<FloatingOutsidePress>,
}

/// Side-panel selection, stack layout and resize interaction state.
pub(in crate::features) struct ShellPanelState {
    pub(in crate::features) active_left: Option<NavItem>,
    pub(in crate::features) active_right: Option<NavItem>,
    pub(in crate::features::shell) left_open: Vec<String>,
    pub(in crate::features::shell) right_open: Vec<String>,
    pub(in crate::features::shell) stack_sizes: HashMap<String, f32>,
    /// Docked versus floating presentation. Multi-open is independent.
    pub(in crate::features::shell) open_mode: PanelOpenMode,
    pub(in crate::features::shell) multi_open: bool,
    /// Floating selections are transient and deliberately never persisted.
    pub(in crate::features::shell) floating_left: Option<NavItem>,
    pub(in crate::features::shell) floating_right: Option<NavItem>,
    pub(in crate::features::shell) last_floating_side: Option<PanelSide>,
    /// One authoritative gesture record, handed from native observation to
    /// GPUI capture when the owner also receives the press. Never persisted.
    pub(super) floating_press: Option<FloatingPanelPress>,
    /// Deferred work must not consume a newer gesture, even at the same point.
    pub(super) floating_press_serial: u64,
    pub(in crate::features::shell) right_focus: RightFocus,
    pub(in crate::features) left_collapsed: bool,
    pub(in crate::features) right_collapsed: bool,
    pub(in crate::features::shell) mobile_left_open: bool,
    pub(in crate::features::shell) mobile_right_open: bool,
    pub(in crate::features::shell) left_width: f32,
    pub(in crate::features::shell) right_width: f32,
    pub(in crate::features::shell) resize: Option<PanelResizeState>,
    pub(in crate::features::shell) stack_resize: Option<PanelStackResizeState>,
}
impl ShellPanelState {
    const LEFT_WIDTH_MIN: f32 = 160.;

    pub(in crate::features) fn set_open_mode(&mut self, mode: PanelOpenMode) {
        self.open_mode = mode;
    }

    pub(in crate::features) fn floating_panel(&self, side: PanelSide) -> Option<NavItem> {
        match side {
            PanelSide::Left => self.floating_left,
            PanelSide::Right => self.floating_right,
        }
    }

    pub(in crate::features) fn set_floating_panel(
        &mut self,
        side: PanelSide,
        panel: Option<NavItem>,
    ) {
        // Any state change invalidates a press from the gesture that caused it,
        // so an opening/toggling click cannot dismiss what it just opened.
        self.clear_floating_outside_press();
        match side {
            PanelSide::Left => self.floating_left = panel,
            PanelSide::Right => self.floating_right = panel,
        }
        if panel.is_some() {
            self.last_floating_side = Some(side);
        } else if self.last_floating_side == Some(side) {
            self.last_floating_side = match (self.floating_left, self.floating_right) {
                (Some(_), _) => Some(PanelSide::Left),
                (_, Some(_)) => Some(PanelSide::Right),
                _ => None,
            };
        }
    }

    pub(in crate::features) fn clear_floating(&mut self) {
        self.floating_left = None;
        self.floating_right = None;
        self.last_floating_side = None;
        self.clear_floating_outside_press();
    }

    pub(in crate::features::shell) fn begin_floating_press(
        &mut self,
        position: Point<Pixels>,
        eligible: bool,
        source: FloatingPressSource,
    ) -> u64 {
        self.floating_press_serial = self.floating_press_serial.wrapping_add(1);
        let id = self.floating_press_serial;
        self.floating_press = Some(FloatingPanelPress {
            id,
            source,
            candidate: eligible.then_some(FloatingOutsidePress {
                panels: [self.floating_left, self.floating_right],
                position,
            }),
        });
        id
    }

    pub(in crate::features::shell) fn handoff_native_floating_press(&mut self) -> bool {
        if let Some(press) = self.floating_press.as_mut()
            && press.source == FloatingPressSource::NativePending
        {
            press.source = FloatingPressSource::Gpui;
            return true;
        }
        false
    }

    pub(in crate::features::shell) fn floating_press_id(&self) -> Option<u64> {
        self.floating_press.as_ref().map(|press| press.id)
    }

    pub(in crate::features::shell) fn take_floating_outside_press(
        &mut self,
        id: u64,
        source: FloatingPressSource,
    ) -> Option<FloatingOutsidePress> {
        self.floating_press
            .take_if(|press| press.id == id && press.source == source)
            .and_then(|press| press.candidate)
    }

    pub(in crate::features) fn clear_floating_outside_press(&mut self) {
        self.floating_press = None;
    }

    pub(in crate::features) fn cancel_floating_outside_drag(&mut self, position: Point<Pixels>) {
        if self
            .floating_press
            .as_ref()
            .and_then(|press| press.candidate)
            .is_some_and(|press| !press.is_click_at(position))
        {
            self.clear_floating_outside_press();
        }
    }

    const LEFT_WIDTH_MAX: f32 = 720.;
    const RIGHT_WIDTH_MIN: f32 = 200.;
    const RIGHT_WIDTH_MAX: f32 = 720.;

    pub(in crate::features) fn start_resize(&mut self, side: PanelResizeSide, start_x: Pixels) {
        let start_width = match side {
            PanelResizeSide::Left => self.left_width,
            PanelResizeSide::Right => self.right_width,
        };
        self.resize = Some(PanelResizeState {
            side,
            start_x,
            start_width: gpui::px(start_width),
        });
    }

    pub(in crate::features) fn update_resize(
        &mut self,
        current_x: Pixels,
    ) -> Option<(PanelResizeSide, f32)> {
        let state = self.resize?;
        let delta = f32::from(current_x - state.start_x);
        let start = f32::from(state.start_width);
        let width = match state.side {
            PanelResizeSide::Left => {
                self.left_width = (start + delta).clamp(Self::LEFT_WIDTH_MIN, Self::LEFT_WIDTH_MAX);
                self.left_width
            }
            PanelResizeSide::Right => {
                self.right_width =
                    (start - delta).clamp(Self::RIGHT_WIDTH_MIN, Self::RIGHT_WIDTH_MAX);
                self.right_width
            }
        };
        Some((state.side, width))
    }

    pub(in crate::features) fn finish_resize(&mut self) -> bool {
        self.resize.take().is_some()
    }

    pub(in crate::features) fn stack_weight(&self, panel_id: &str) -> f32 {
        self.stack_sizes
            .get(panel_id)
            .copied()
            .filter(|value| value.is_finite() && *value > 0.)
            .unwrap_or(1.)
    }

    pub(in crate::features) fn start_stack_resize(
        &mut self,
        side: PanelSide,
        above_id: String,
        below_id: String,
        start_y: Pixels,
        panel_heights: &[(String, f32)],
    ) -> bool {
        self.stack_resize = None;
        if !f32::from(start_y).is_finite() || above_id == below_id {
            return false;
        }
        let mut total_height = 0_f64;
        let mut total_weight = 0_f64;
        for (id, height) in panel_heights {
            if !height.is_finite() || *height <= 0. {
                return false;
            }
            total_height += f64::from(*height);
            total_weight += f64::from(self.stack_weight(id));
        }
        let height_for = |id: &str| {
            panel_heights
                .iter()
                .find(|(panel_id, _)| panel_id == id)
                .map(|(_, height)| f64::from(*height))
        };
        let (Some(above_height), Some(below_height)) =
            (height_for(&above_id), height_for(&below_id))
        else {
            return false;
        };
        // Flex may have clamped historical weights to the minimum height.
        // Rebase every visible weight on its measured size so starting a drag
        // neither jumps the divider nor redistributes unrelated panels.
        let weights: Vec<(String, f32)> = panel_heights
            .iter()
            .map(|(id, height)| {
                (
                    id.clone(),
                    (f64::from(*height) / total_height * total_weight) as f32,
                )
            })
            .collect();
        if weights
            .iter()
            .any(|(_, weight)| !weight.is_finite() || *weight <= 0.)
        {
            return false;
        }
        self.stack_sizes.extend(weights);
        self.stack_resize = Some(PanelStackResizeState {
            side,
            above_weight: self.stack_weight(&above_id),
            below_weight: self.stack_weight(&below_id),
            above_id,
            below_id,
            start_y,
            pair_height: above_height + below_height,
        });
        true
    }

    pub(in crate::features) fn update_stack_resize(&mut self, current_y: Pixels) -> bool {
        let Some(state) = self.stack_resize.as_ref() else {
            return false;
        };
        // Calculate in f64 so finite f32 pointer coordinates and weights cannot
        // overflow during subtraction, summation or conversion to pixels.
        let delta_px = f64::from(f32::from(current_y)) - f64::from(f32::from(state.start_y));
        let pair = f64::from(state.above_weight) + f64::from(state.below_weight);
        if !delta_px.is_finite()
            || !pair.is_finite()
            || pair <= 0.
            || !state.pair_height.is_finite()
            || state.pair_height <= 0.
        {
            return false;
        }
        let px_per_weight = state.pair_height / pair;
        // No absolute weight floor: legacy settings can contain a pair whose
        // entire weight is smaller than 0.05. The bounds must stay ordered.
        let min_weight = (f64::from(PANEL_STACK_MIN_HEIGHT) / px_per_weight).min(pair / 2.);
        let next_above = (f64::from(state.above_weight) + delta_px / px_per_weight)
            .clamp(min_weight, pair - min_weight);
        let next_below = (pair - next_above) as f32;
        let next_above = next_above as f32;
        if !next_above.is_finite()
            || next_above <= 0.
            || !next_below.is_finite()
            || next_below <= 0.
        {
            return false;
        }
        self.stack_sizes.insert(state.above_id.clone(), next_above);
        self.stack_sizes.insert(state.below_id.clone(), next_below);
        true
    }

    pub(in crate::features) fn finish_stack_resize(&mut self) -> bool {
        self.stack_resize.take().is_some()
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn active_left_panel(&self) -> Option<NavItem> {
        self.panels.active_left
    }

    pub(in crate::features) fn active_right_panel(&self) -> Option<NavItem> {
        self.panels.active_right
    }

    pub(in crate::features) fn left_panel_width(&self) -> f32 {
        self.panels.left_width
    }

    #[cfg(test)]
    pub(in crate::features) fn set_left_panel_width_for_test(&mut self, width: f32) {
        self.panels.left_width = width;
    }

    /// Set the stored right-panel width. Test-only: the real writers are the resize
    /// drag and the settings load.
    #[cfg(test)]
    pub(in crate::features) fn set_right_panel_width_for_test(&mut self, width: f32) {
        self.panels.right_width = width;
    }

    pub(in crate::features) fn right_panel_width(&self) -> f32 {
        self.panels.right_width
    }

    pub(in crate::features) fn panel_resize_active(&self) -> bool {
        self.panels.resize.is_some() || self.panels.stack_resize.is_some()
    }

    pub(in crate::features) fn panel_multi_open(&self) -> bool {
        self.panels.multi_open
    }

    pub(in crate::features) fn panel_open_mode(&self) -> PanelOpenMode {
        self.panels.open_mode
    }

    pub(in crate::features) fn left_panel_collapsed(&self) -> bool {
        self.panels.left_collapsed
    }

    pub(in crate::features) fn right_panel_collapsed(&self) -> bool {
        self.panels.right_collapsed
    }

    pub(in crate::features) fn left_open_panels(&self) -> &[String] {
        &self.panels.left_open
    }

    pub(in crate::features) fn right_open_panels(&self) -> &[String] {
        &self.panels.right_open
    }

    pub(in crate::features) fn panel_stack_sizes(&self) -> &HashMap<String, f32> {
        &self.panels.stack_sizes
    }

    pub(in crate::features) fn panel_is_floating(&self) -> bool {
        self.panels.open_mode.is_floating()
    }

    pub(in crate::features) fn floating_panel(&self, side: PanelSide) -> Option<NavItem> {
        self.panels.floating_panel(side)
    }

    pub(in crate::features) fn mobile_left_panel_open(&self) -> bool {
        self.panels.mobile_left_open
    }

    pub(in crate::features) fn mobile_right_panel_open(&self) -> bool {
        self.panels.mobile_right_open
    }

    pub(in crate::features) fn close_mobile_panels(&mut self) -> bool {
        let changed = self.panels.mobile_left_open || self.panels.mobile_right_open;
        self.panels.mobile_left_open = false;
        self.panels.mobile_right_open = false;
        changed
    }

    pub(in crate::features) fn close_mobile_panel(&mut self, side: PanelSide) -> bool {
        match side {
            PanelSide::Left => std::mem::take(&mut self.panels.mobile_left_open),
            PanelSide::Right => std::mem::take(&mut self.panels.mobile_right_open),
        }
    }

    pub(in crate::features) fn set_right_focus(&mut self, focus: RightFocus) {
        self.panels.right_focus = focus;
    }
}
