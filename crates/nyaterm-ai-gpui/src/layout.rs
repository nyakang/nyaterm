//! Width tiers for the AI panel, measured from the panel's own bounds.

use gpui::{Pixels, px};

pub const COMPOSER_HEIGHT_MAX: Pixels = px(480.);
pub const COMPOSER_PADDING: Pixels = px(8.);
pub const COMPOSER_GAP: Pixels = px(8.);
pub const ACTION_GAP: Pixels = px(4.);
pub const SESSION_GAP: Pixels = px(6.);
pub const SESSION_TRAY_PADDING_Y: Pixels = px(5.);
pub const SESSION_CONTROL_HEIGHT: f32 = 24.;
pub const SEND_SIZE: Pixels = px(28.);

#[derive(Clone, Copy, PartialEq)]
pub struct ComposerToolbar {
    pub container: gpui::Bounds<Pixels>,
    pub actions: gpui::Bounds<Pixels>,
    pub modes: gpui::Bounds<Pixels>,
}

impl ComposerToolbar {
    pub fn bounds(self) -> gpui::Bounds<Pixels> {
        self.container
    }

    /// Both model pages share the right edge just before Send. Permissions
    /// occupy the trailing edge of the session tray row.
    pub fn menu_position(self, execution: bool, max_width: Pixels) -> (Pixels, Pixels, Pixels) {
        let inner_width = self.modes.size.width.max(self.actions.size.width);
        let width = inner_width.min(max_width);
        let (right, top) = if execution {
            (self.modes.right(), self.modes.top())
        } else {
            (
                self.actions.right() - SEND_SIZE - ACTION_GAP,
                self.actions.top(),
            )
        };
        let min_left = (self.modes.left() - self.container.left()).max(px(0.));
        (
            (right - self.container.left() - width).max(min_left),
            self.container.bottom() - top + ACTION_GAP,
            width,
        )
    }
}

/// The permission label has priority over the runtime name. Leave room for
/// the icon, button padding and both gaps even with the narrowest trigger.
pub struct ModeControls {
    pub runtime: Option<Pixels>,
    pub short_permission: bool,
}

impl ModeControls {
    pub fn fit(available: Pixels, metrics: nyaterm_ui::sizing::UiMetrics, label: Pixels) -> Self {
        Self::fit_with_mode(available, metrics, px(metrics.scale_px(94.)), label)
    }

    pub fn fit_with_mode(
        available: Pixels,
        metrics: nyaterm_ui::sizing::UiMetrics,
        mode_width: Pixels,
        label: Pixels,
    ) -> Self {
        let icon_trigger = px(metrics.text_height(SESSION_CONTROL_HEIGHT, 1));
        // Leading 13px icon + trailing 11px chevron + gaps and compact pill padding.
        let chip_chrome = px(40.);
        let full_runtime_room = available - mode_width - SESSION_GAP * 2. - (label + chip_chrome);
        Self {
            runtime: (full_runtime_room >= px(82.)).then_some(full_runtime_room.min(px(160.))),
            short_permission: full_runtime_room < icon_trigger,
        }
    }
}

/// Measured presentation geometry, owned only by the mounted AI panel.
#[derive(Clone, Copy, Default)]
pub struct AiComposerLayout {
    pub panel_height: Pixels,
    pub banner_height: Pixels,
    pub toolbar: Option<ComposerToolbar>,
    pub context_height: Pixels,
    pub prompt_height: Pixels,
}

#[derive(Clone, Copy)]
pub struct AiComposerLimits {
    pub prompt: Pixels,
    pub editable: Pixels,
    pub composer: Pixels,
}

impl AiComposerLayout {
    pub fn footer_height(self) -> Pixels {
        self.toolbar.map_or(px(0.), |toolbar| {
            toolbar.bounds().size.height + COMPOSER_PADDING + COMPOSER_GAP + px(2.)
        })
    }

    pub fn limits(self, single_row: Pixels) -> Option<AiComposerLimits> {
        self.limits_with_metrics(single_row, nyaterm_ui::sizing::UiMetrics::default())
    }

    pub fn limits_with_metrics(
        self,
        single_row: Pixels,
        metrics: nyaterm_ui::sizing::UiMetrics,
    ) -> Option<AiComposerLimits> {
        if self.panel_height <= px(0.) || self.toolbar.is_none() {
            return None;
        }
        // The handle's 5px hit strip overlaps its neighbours by 2px on each
        // side. footer_height includes the card chrome and both action rows.
        let available = (self.panel_height - self.banner_height - px(1.)).max(px(0.));
        let chrome = self.footer_height() + px(metrics.padding()) * 2.;
        let editable_room = (available - chrome).max(px(0.));
        let transcript = (editable_room - self.context_height - single_row).clamp(px(0.), px(80.));
        let editable = (editable_room - transcript).max(px(0.));
        Some(AiComposerLimits {
            // When context alone exceeds the budget, keep one editing row
            // inside the scrolling body while the footer stays outside it.
            prompt: (editable - self.context_height)
                .max(single_row)
                .min(COMPOSER_HEIGHT_MAX),
            editable,
            composer: (available - transcript).max(px(0.)),
        })
    }
}

/// The panel is usually a side panel, so the window viewport says nothing
/// about the room it has. Tiers come from the laid-out panel width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiPanelLayout {
    Compact,
    #[default]
    Standard,
    Wide,
}

impl AiPanelLayout {
    const STANDARD_MIN: Pixels = px(360.);
    const WIDE_MIN: Pixels = px(600.);

    pub fn from_width(width: Pixels) -> Self {
        if width < Self::STANDARD_MIN {
            Self::Compact
        } else if width < Self::WIDE_MIN {
            Self::Standard
        } else {
            Self::Wide
        }
    }

    pub fn is_compact(self) -> bool {
        self == Self::Compact
    }
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::{AiPanelLayout, ModeControls};
    use nyaterm_ui::sizing::UiMetrics;

    #[test]
    fn mode_row_collapses_runtime_before_shortening_permission() {
        let metrics = UiMetrics::default();
        let narrow = ModeControls::fit(px(275.), metrics, px(60.));
        assert!(narrow.runtime.is_none());
        assert!(!narrow.short_permission);
        let long_translation = ModeControls::fit(px(275.), metrics, px(170.));
        assert!(long_translation.runtime.is_none());
        assert!(long_translation.short_permission);
        let standard = ModeControls::fit(px(326.), metrics, px(60.));
        assert!(standard.runtime.is_some());
        assert!(!standard.short_permission);
        let wide = ModeControls::fit(px(450.), metrics, px(60.));
        assert_eq!(wide.runtime, Some(px(160.)));
        assert!(!wide.short_permission);
    }

    #[test]
    fn width_tiers_split_at_360_and_600_pixels() {
        assert_eq!(AiPanelLayout::from_width(px(280.)), AiPanelLayout::Compact);
        assert_eq!(AiPanelLayout::from_width(px(309.)), AiPanelLayout::Compact);
        assert_eq!(AiPanelLayout::from_width(px(359.)), AiPanelLayout::Compact);
        assert_eq!(AiPanelLayout::from_width(px(360.)), AiPanelLayout::Standard);
        assert_eq!(AiPanelLayout::from_width(px(599.)), AiPanelLayout::Standard);
        assert_eq!(AiPanelLayout::from_width(px(600.)), AiPanelLayout::Wide);
    }
}
