use super::ShellFeatureState;
use gpui::SharedString;
use std::time::Duration;

pub(in crate::features) const RESIZE_HANDLE_HOVER_DELAY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(in crate::features) struct ResizeHandleHoverState {
    pub(super) pending_id: Option<SharedString>,
    pub(super) active_id: Option<SharedString>,
    pub(super) generation: u64,
}
impl ResizeHandleHoverState {
    pub(in crate::features) fn begin(&mut self, id: SharedString) -> Option<u64> {
        if self.pending_id.as_ref() == Some(&id) || self.active_id.as_ref() == Some(&id) {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending_id = Some(id);
        self.active_id = None;
        Some(self.generation)
    }

    pub(in crate::features) fn activate(&mut self, id: &SharedString, generation: u64) -> bool {
        if self.generation != generation || self.pending_id.as_ref() != Some(id) {
            return false;
        }
        self.pending_id = None;
        self.active_id = Some(id.clone());
        true
    }

    pub(in crate::features) fn activate_immediately(&mut self, id: SharedString) {
        self.generation = self.generation.wrapping_add(1);
        self.pending_id = None;
        self.active_id = Some(id);
    }

    pub(in crate::features) fn leave(&mut self, id: &SharedString) -> bool {
        let pending = self.pending_id.as_ref() == Some(id);
        let active = self.active_id.as_ref() == Some(id);
        if pending {
            self.generation = self.generation.wrapping_add(1);
            self.pending_id = None;
        }
        if active {
            self.active_id = None;
        }
        active
    }

    pub(in crate::features) fn is_highlighted(&self, id: &SharedString) -> bool {
        self.active_id.as_ref() == Some(id)
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn begin_resize_handle_hover(
        &mut self,
        id: SharedString,
    ) -> Option<u64> {
        self.resize_handle_hover.begin(id)
    }

    pub(in crate::features) fn activate_resize_handle_hover(
        &mut self,
        id: &SharedString,
        generation: u64,
    ) -> bool {
        self.resize_handle_hover.activate(id, generation)
    }

    pub(in crate::features) fn activate_resize_handle_immediately(&mut self, id: SharedString) {
        self.resize_handle_hover.activate_immediately(id);
    }

    pub(in crate::features) fn leave_resize_handle_hover(&mut self, id: &SharedString) -> bool {
        self.resize_handle_hover.leave(id)
    }

    pub(in crate::features) fn resize_handle_is_highlighted(&self, id: &SharedString) -> bool {
        self.resize_handle_hover.is_highlighted(id)
    }
}
