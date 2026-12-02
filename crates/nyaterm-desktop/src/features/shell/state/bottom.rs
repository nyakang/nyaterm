use super::ShellFeatureState;
use crate::models::{BottomPanelMode, BottomPanelResizeState};
use gpui::Pixels;

pub(in crate::features::shell) struct ShellBottomPanelState {
    pub(in crate::features::shell) mode: BottomPanelMode,
    pub(in crate::features::shell) command_bar_visible: bool,
    pub(in crate::features::shell) quick_commands_height: f32,
    pub(in crate::features::shell) command_send_height: f32,
    pub(in crate::features::shell) resize: Option<BottomPanelResizeState>,
}
impl ShellBottomPanelState {
    const QUICK_COMMANDS_HEIGHT_MIN: f32 = 36.;
    const COMMAND_SEND_HEIGHT_MIN: f32 = 120.;
    const HEIGHT_MAX: f32 = 520.;

    pub(in crate::features::shell) fn toggle_quick_commands(&mut self) {
        self.mode = match self.mode {
            BottomPanelMode::QuickCommands => BottomPanelMode::Hidden,
            BottomPanelMode::CommandSend | BottomPanelMode::Hidden => {
                BottomPanelMode::QuickCommands
            }
        };
    }

    pub(in crate::features::shell) fn clamp_command_send_height(height: f32) -> f32 {
        height.clamp(Self::COMMAND_SEND_HEIGHT_MIN, Self::HEIGHT_MAX)
    }

    pub(in crate::features) fn start_resize(&mut self, start_y: Pixels) -> bool {
        let start_height = match self.mode {
            BottomPanelMode::QuickCommands => self.quick_commands_height,
            BottomPanelMode::CommandSend => self.command_send_height,
            BottomPanelMode::Hidden => return false,
        };
        self.resize = Some(BottomPanelResizeState {
            mode: self.mode,
            start_y,
            start_height: gpui::px(start_height),
        });
        true
    }

    pub(in crate::features) fn update_resize(&mut self, current_y: Pixels) -> Option<f32> {
        let state = self.resize?;
        let delta = f32::from(current_y - state.start_y);
        let minimum = match state.mode {
            BottomPanelMode::QuickCommands => Self::QUICK_COMMANDS_HEIGHT_MIN,
            BottomPanelMode::CommandSend => Self::COMMAND_SEND_HEIGHT_MIN,
            BottomPanelMode::Hidden => return None,
        };
        let next = (f32::from(state.start_height) - delta).clamp(minimum, Self::HEIGHT_MAX);
        match state.mode {
            BottomPanelMode::QuickCommands => self.quick_commands_height = next,
            BottomPanelMode::CommandSend => self.command_send_height = next,
            BottomPanelMode::Hidden => return None,
        }
        Some(next)
    }

    pub(in crate::features) fn finish_resize(&mut self) -> bool {
        self.resize.take().is_some()
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn bottom_panel_mode(&self) -> BottomPanelMode {
        self.bottom_panel.mode
    }

    pub(in crate::features) fn set_bottom_panel_mode_silent(&mut self, mode: BottomPanelMode) {
        self.bottom_panel.mode = mode;
    }

    pub(in crate::features) fn command_bar_visible(&self) -> bool {
        self.bottom_panel.command_bar_visible
    }

    pub(in crate::features) fn set_command_bar_visible(&mut self, visible: bool) -> bool {
        let changed = self.bottom_panel.command_bar_visible != visible;
        self.bottom_panel.command_bar_visible = visible;
        changed
    }

    pub(in crate::features) fn quick_commands_height(&self) -> f32 {
        self.bottom_panel.quick_commands_height
    }

    pub(in crate::features) fn command_send_height(&self) -> f32 {
        self.bottom_panel.command_send_height
    }
}
