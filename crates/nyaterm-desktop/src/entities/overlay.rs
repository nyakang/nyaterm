use gpui::Entity;
use nyaterm_ui::NyaCommandState;

#[derive(Clone, Default)]
pub struct QuickSwitchState {
    command_state: Option<Entity<NyaCommandState>>,
    view: Option<gpui::AnyView>,
}

impl QuickSwitchState {
    pub fn is_open(&self) -> bool {
        self.command_state.is_some()
    }

    pub(crate) fn view(&self) -> Option<gpui::AnyView> {
        self.view.clone()
    }

    pub fn command_state(&self) -> Option<Entity<NyaCommandState>> {
        self.command_state.clone()
    }
}

#[derive(Default)]
pub struct OverlayStore {
    quick_switch: QuickSwitchState,
}

impl OverlayStore {
    pub fn quick_switch(&self) -> &QuickSwitchState {
        &self.quick_switch
    }

    pub fn open_quick_switch(&mut self, command_state: Entity<NyaCommandState>) -> bool {
        self.quick_switch.command_state = Some(command_state);
        true
    }

    pub(crate) fn set_quick_switch_view(&mut self, view: gpui::AnyView) {
        self.quick_switch.view = Some(view);
    }

    pub fn close_quick_switch(&mut self) -> bool {
        if self.quick_switch.command_state.take().is_none() {
            return false;
        }
        self.quick_switch.view = None;
        true
    }
}
