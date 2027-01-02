use gpui::{Context, div, prelude::*, px, rgba};
use nyaterm_ui::visual::radius;

use crate::features::NyaTermApp;
use crate::models::BottomPanelMode;

impl NyaTermApp {
    pub(in crate::features) fn bottom_panel_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let modern = self.workspace_modern_chrome();
        let resizable_panel = match self.shell.bottom_panel_mode() {
            BottomPanelMode::QuickCommands if self.commands.quick_view_mode().is_bottom_panel() => {
                Some(
                    div()
                        .h(px(self.shell.quick_commands_height().clamp(36., 520.)))
                        .flex_none()
                        .bg(self.shell_surface_color(if modern {
                            palette.modern_island_surface()
                        } else {
                            palette.surface
                        }))
                        .child(self.quick_commands_panel(cx))
                        .into_any_element(),
                )
            }
            BottomPanelMode::CommandSend => {
                Some(self.bottom_command_send_bar(cx).into_any_element())
            }
            BottomPanelMode::QuickCommands | BottomPanelMode::Hidden => None,
        };
        let command_bar = (self.commands.quick_view_mode().is_command_bar()
            && self.shell.command_bar_visible())
        .then(|| self.quick_command_bar_view(cx).into_any_element());

        let wrap_modern = |element: gpui::AnyElement| {
            if modern {
                div()
                    .flex_none()
                    .w_full()
                    .rounded(radius::CARD)
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgba(palette.modern_card_border_rgba()))
                    .shadow(palette.island_shadows())
                    .bg(self.shell_surface_color(palette.modern_island_surface()))
                    .child(element)
                    .into_any_element()
            } else {
                element
            }
        };

        match (resizable_panel, command_bar) {
            (None, None) => div().into_any_element(),
            (Some(panel), None) => wrap_modern(panel),
            (None, Some(bar)) => wrap_modern(bar),
            (Some(panel), Some(bar)) => wrap_modern(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(panel)
                    .child(bar)
                    .into_any_element(),
            ),
        }
    }
}
