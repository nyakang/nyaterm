mod assets;
mod empty;
mod menus;
mod sync_tab;
use nyaterm_ui::visual::radius;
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
        self.workspace_tab_height()
    }

    /// Shared container framing for all strip tabs so session, editor, note,
    /// file manager, browser, plugin, settings, assets, and monitoring tabs
    /// stay visually consistent across Classic and Modern chrome.
    pub(in crate::features) fn style_workspace_strip_tab(
        &self,
        tab: gpui::Stateful<gpui::Div>,
        index: usize,
        active: bool,
        active_bg: gpui::Rgba,
        inactive_bg: gpui::Rgba,
    ) -> gpui::Stateful<gpui::Div> {
        let palette = self.theme_palette();
        let integrated = self.workspace_title_tabs_integrated();
        if self.workspace_modern_chrome() {
            if integrated {
                tab.h(px((self.workspace_tab_height() - 6.).max(24.)))
                    .rounded(radius::CONTROL)
                    .when(active, |this| {
                        this.border_1()
                            .border_color(rgba(palette.modern_card_border_rgba()))
                            .bg(active_bg)
                    })
                    .when(!active, |this| this.bg(inactive_bg))
            } else if active {
                // Full strip height with zero top gap; the first tab lets the
                // outer rounded card clip its top-left corner without leaking strip grey.
                tab.h(px(self.workspace_tab_item_height()))
                    .when(index > 0, |this| this.rounded_tl(radius::CONTROL))
                    .rounded_tr(radius::CONTROL)
                    .bg(active_bg)
            } else {
                tab.h(px((self.workspace_tab_item_height() - 6.).max(22.)))
                    .my(px(3.))
                    .when(index == 0, |this| this.ml(px(3.)))
                    .rounded(radius::CONTROL)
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
