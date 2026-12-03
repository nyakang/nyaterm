use crate::models::{NavItem, PanelSide, RightFocus};
use nyaterm_core::models::workspace_layout::{WorkspaceLayoutProfile, WorkspaceLayoutProfiles};

/// The active panel state lives in `ShellPanelState`. These are saved profiles
/// and the suspended base layout while a temporary focus presentation is active.
#[derive(Default)]
pub(in crate::features) struct ShellLayoutState {
    pub(in crate::features) profiles: Option<WorkspaceLayoutProfiles>,
    pub(in crate::features) focus_base: Option<WorkspaceLayoutProfile>,
    pub(in crate::features) focus_pinned: [bool; 2],
    pub(in crate::features) suspended_panels: Option<SuspendedPanelPresentation>,
}

pub(in crate::features) struct SuspendedPanelPresentation {
    pub(in crate::features) floating: [Option<NavItem>; 2],
    pub(in crate::features) last_floating_side: Option<PanelSide>,
    pub(in crate::features) mobile_open: [bool; 2],
    pub(in crate::features) right_focus: RightFocus,
}
