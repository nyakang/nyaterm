mod assets;
mod empty;
mod menus;
mod sync_tab;
use nyaterm_workspace_gpui::tab_motion;
mod tabs;

mod editor_tabs;

use gpui::{prelude::*, px, rgba};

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

    pub(in crate::features) fn workspace_tab_item_height(&self) -> f32 {
        if self.workspace_modern_chrome() && !self.workspace_title_tabs_integrated() {
            (self.workspace_tab_height() - 4.).max(24.)
        } else {
            self.workspace_tab_height()
        }
    }

    /// Shared container framing for all strip tabs so session, editor, note,
    /// file manager, browser, plugin, settings, assets, and monitoring tabs
    /// stay visually consistent across Classic and Modern chrome.
    pub(in crate::features) fn style_workspace_strip_tab(
        &self,
        tab: gpui::Stateful<gpui::Div>,
        active: bool,
        active_bg: gpui::Rgba,
        inactive_bg: gpui::Rgba,
    ) -> gpui::Stateful<gpui::Div> {
        let palette = self.theme_palette();
        let integrated = self.workspace_title_tabs_integrated();
        if self.workspace_modern_chrome() {
            if integrated {
                tab.h(px((self.workspace_tab_height() - 6.).max(24.)))
                    .rounded(px(6.))
                    .when(active, |this| {
                        this.border_1()
                            .border_color(rgba(palette.card_border_rgba()))
                            .bg(active_bg)
                    })
                    .when(!active, |this| this.bg(inactive_bg))
            } else if active {
                tab.h(px(self.workspace_tab_item_height()))
                    .rounded_t(px(6.))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .bg(active_bg)
            } else {
                tab.h(px((self.workspace_tab_item_height() - 2.).max(22.)))
                    .mb(px(2.))
                    .rounded(px(6.))
                    .bg(inactive_bg)
            }
        } else {
            tab.h(px(self.workspace_tab_height()))
                .border_r_1()
                .border_color(rgba(palette.hairline_border_rgba()))
                .when(!active && !integrated, |this| this.border_b_1())
                .bg(if active { active_bg } else { inactive_bg })
        }
    }
}
