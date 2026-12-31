use gpui::{
    App, Bounds, ClickEvent, CursorStyle, MouseButton, Pixels, Window, div, point, prelude::*, px,
    rgb, size,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, ThemePalette};
use std::collections::HashSet;
const TOOLBAR_WIDTH: f32 = 280.;
const TOOLBAR_HEIGHT: f32 = 64.;
const REVEAL_HEIGHT: f32 = 8.;

pub struct FullscreenToolbarState {
    pub visible: bool,
    pub hovered: bool,
    generation: u64,
    pub local_buttons: HashSet<MouseButton>,
}

impl Default for FullscreenToolbarState {
    fn default() -> Self {
        Self {
            visible: true,
            hovered: false,
            generation: 0,
            local_buttons: HashSet::new(),
        }
    }
}

impl FullscreenToolbarState {
    /// Returns a hover transition. A drag must not reveal the hidden toolbar.
    pub fn pointer(&mut self, inside: bool, dragging: bool) -> Option<bool> {
        let hovered = inside && (self.visible || !dragging);
        if self.hovered == hovered {
            return None;
        }
        self.hovered = hovered;
        self.generation += 1;
        if hovered {
            self.visible = true;
        }
        Some(hovered)
    }

    pub fn hide_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    pub fn hide(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.hovered || !self.local_buttons.is_empty() {
            return false;
        }
        std::mem::replace(&mut self.visible, false)
    }

    pub fn bounds(&self, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        let width = viewport.size.width.min(px(TOOLBAR_WIDTH));
        Bounds::new(
            point(
                viewport.origin.x + (viewport.size.width - width) / 2.,
                viewport.origin.y,
            ),
            size(
                width,
                px(if self.visible {
                    TOOLBAR_HEIGHT
                } else {
                    REVEAL_HEIGHT
                }),
            ),
        )
    }
}

impl FullscreenToolbarState {
    pub fn render(
        &self,
        palette: ThemePalette,
        bounds: Bounds<Pixels>,
        exit_shortcut: String,
        tooltip: String,
        exit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        let shell = div()
            .absolute()
            .left(bounds.origin.x)
            .top_0()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .overflow_hidden();
        if !self.visible {
            // No occluding hitbox here: remote drags can cross the reveal area.
            return shell
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(40.))
                        .h(px(3.))
                        .rounded_b_md()
                        .bg(rgb(palette.text_muted)),
                )
                .into_any_element();
        }
        let mut toolbar = shell
            .id("rdp-fullscreen-toolbar")
            .debug_selector(|| "rdp-fullscreen-toolbar".into())
            .occlude()
            .cursor(CursorStyle::Arrow)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .px_2()
            .rounded_b_md()
            .bg(rgb(palette.surface))
            .border_1()
            .border_color(rgb(palette.border))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                NyaButton::new("rdp-fullscreen-exit", t!("remoteDesktop.exitFullscreen"))
                    .icon("icons/session/exit-fullscreen.svg")
                    .small()
                    .full_width()
                    .tooltip(tooltip)
                    .on_click(exit),
            )
            .when(!exit_shortcut.is_empty(), |toolbar| {
                toolbar.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(exit_shortcut),
                )
            });
        toolbar
            .interactivity()
            .on_any_mouse_up(|_, _, cx| cx.stop_propagation());
        toolbar.into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::FullscreenToolbarState;
    #[test]
    fn a_stale_timer_cannot_hide_a_reentered_toolbar() {
        let mut state = FullscreenToolbarState::default();
        let old = state.hide_generation();
        assert_eq!(state.pointer(true, false), Some(true));
        assert_eq!(state.pointer(false, false), Some(false));
        assert!(!state.hide(old));
        let current = state.hide_generation();
        assert!(state.hide(current));
        assert_eq!(state.pointer(true, true), None);
        assert!(!state.visible);
    }
}
