mod assets;
mod empty;
mod menus;
mod sync_tab;
use nyaterm_workspace_gpui::tab_motion;
mod tabs;

mod editor_tabs;

use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn workspace_tab_height(&self) -> f32 {
        if self.workspace_title_tabs_integrated() {
            // Fill the title bar's content height, excluding its bottom border.
            self.workspace_title_bar_height() - 1.
        } else {
            self.effective_ui_metrics().tab_height()
        }
    }
}
