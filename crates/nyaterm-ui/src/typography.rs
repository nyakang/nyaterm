//! Shared UI typographic scale and CJK-friendly font weights.
//!
//! `apply_component_theme` sets the window's `1rem` base to `ui_font_size`
//! (persisted default `16px`). Expressing chrome, form, list, and menu text in
//! [`gpui::Rems`] keeps every surface on a single proportional ruler when the
//! user changes `ui_font_size` or works under fractional Windows DPI scaling.

use gpui::{FontWeight, Pixels, Rems, Window, rems};

/// `10px` at the `16px` baseline. Compact activity-rail icon captions.
pub const UI_RAIL_LABEL_REMS: Rems = rems(0.625);

/// `11px` at the `16px` baseline. Reserved for dense numeric badges, counters,
/// and chart axis ticks; never use for primary readable copy.
pub const UI_MICRO_REMS: Rems = rems(0.6875);

/// `12px` at the `16px` baseline. Secondary descriptions, shortcut keycaps,
/// metadata columns, timestamps, and compact tooltips.
pub const UI_CAPTION_REMS: Rems = rems(0.75);

/// `13px` at the `16px` baseline. Top menu bar triggers, popup menus, workspace
/// tabs, nested navigation rows, and dense tree/table primary labels.
pub const UI_COMPACT_REMS: Rems = rems(0.8125);

/// `14px` at the `16px` baseline. Standard form labels, primary navigation,
/// inputs, selects, buttons, and dialog body copy.
pub const UI_BODY_REMS: Rems = rems(0.875);

/// `15px` at the `16px` baseline. Prominent card headers and editor frame titles.
pub const UI_SUBTITLE_REMS: Rems = rems(0.9375);

/// `16px` at the `16px` baseline. Sidebar titles and major section headings.
pub const UI_TITLE_REMS: Rems = rems(1.0);

/// `20px` at the `16px` baseline. Top-level settings page active heading.
pub const UI_PAGE_TITLE_REMS: Rems = rems(1.25);

/// Line heights at the 16px baseline, independent of platform DPI.
pub const UI_RAIL_LABEL_LINE: Rems = rems(0.8125);
pub const UI_MICRO_LINE: Rems = rems(1.);
pub const UI_CAPTION_LINE: Rems = rems(1.125);
pub const UI_COMPACT_LINE: Rems = rems(1.25);
pub const UI_READING_LINE: Rems = rems(1.375);
pub const UI_SUBTITLE_LINE: Rems = rems(1.5);
pub const UI_HEADING_LINE: Rems = rems(1.75);

/// Active tab and selected navigation weight. `500` stays crisp on CJK fonts
/// like `Microsoft YaHei UI` under `125%` fractional DPI where `700` muddies strokes.
pub const UI_WEIGHT_ACTIVE: FontWeight = FontWeight::MEDIUM;

/// Section and dialog heading weight.
pub const UI_WEIGHT_HEADING: FontWeight = FontWeight::SEMIBOLD;

/// Resolves a semantic [`Rems`] token against the window's active `rem_size`.
#[inline]
pub fn resolve_rems(token: Rems, window: &Window) -> Pixels {
    token.to_pixels(window.rem_size())
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use crate::sizing::{UiDensity, UiMetrics};
    use crate::theme::theme_palette;
    use crate::typography::{
        UI_BODY_REMS, UI_CAPTION_REMS, UI_COMPACT_REMS, UI_MICRO_REMS, UI_PAGE_TITLE_REMS,
        UI_RAIL_LABEL_REMS, UI_TITLE_REMS,
    };

    #[test]
    fn typography_tokens_scale_in_lockstep_with_menu_and_control_metrics() {
        for ui_font_size in [12_u16, 14, 16, 18, 20, 24] {
            let rem = px(ui_font_size as f32);
            let metrics = UiMetrics::new(UiDensity::Standard).with_ui_font_size(ui_font_size);

            assert_eq!(
                UI_COMPACT_REMS.to_pixels(rem),
                px(metrics.menu_font_size()),
                "menu bar trigger and popup menu items must share one font size at {ui_font_size}px"
            );
            assert!(UI_RAIL_LABEL_REMS.to_pixels(rem) < UI_MICRO_REMS.to_pixels(rem));
            assert!(UI_MICRO_REMS.to_pixels(rem) < UI_CAPTION_REMS.to_pixels(rem));
            assert!(UI_CAPTION_REMS.to_pixels(rem) < UI_COMPACT_REMS.to_pixels(rem));
            assert!(UI_COMPACT_REMS.to_pixels(rem) < UI_BODY_REMS.to_pixels(rem));
            assert!(UI_BODY_REMS.to_pixels(rem) < UI_TITLE_REMS.to_pixels(rem));
            assert!(UI_TITLE_REMS.to_pixels(rem) < UI_PAGE_TITLE_REMS.to_pixels(rem));
            assert!(
                metrics.menu_row_height() >= metrics.menu_font_size() + 12.,
                "menu rows must retain vertical breathing room at {ui_font_size}px"
            );
        }
    }

    #[test]
    fn light_border_softening_preserves_high_contrast_palettes() {
        let github_light = theme_palette("github-light");
        assert!(!github_light.is_high_contrast());
        assert_ne!(github_light.control_border_rgb(), github_light.border);
        assert_eq!(github_light.hairline_border_rgba() & 0xff, 0x78);

        let hc_white = theme_palette("nya-high-contrast-white");
        assert!(hc_white.is_high_contrast());
        assert_eq!(hc_white.control_border_rgb(), hc_white.border);
        assert_eq!(hc_white.hairline_border_rgba() & 0xff, 0xff);
    }
}
