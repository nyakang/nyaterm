//! Shared chrome metrics in logical pixels, independent of the user's rem size.
use crate::sizing::UiMetrics;
use crate::theme::{ThemePalette, contrast_ratio, ensure_contrast};
use gpui::{
    Div, InteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px, rgb, rgba,
};
use std::cell::Cell;

/// Read-only projection for ephemeral views created by the component kit,
/// including previews which outlive the initiating pointer event.
#[derive(Clone, Copy)]
pub struct FloatingColors {
    pub surface: SurfaceColors,
    pub hover: u32,
    pub border: u32,
    pub accent: u32,
}
impl gpui::Global for FloatingColors {}
impl FloatingColors {
    pub fn for_palette(p: ThemePalette) -> Self {
        let surface = p.surface_colors(SurfaceRole::Floating);
        Self {
            surface,
            hover: p.row_style_on(surface.background).hover,
            border: p.control_border_rgb(),
            accent: ensure_contrast(p.link, surface.background, 3.),
        }
    }
    pub fn current(cx: &gpui::App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::for_palette(crate::theme_palette("github-dark")))
    }
}

pub mod radius {
    pub const XS: gpui::Pixels = gpui::px(3.);
    pub const SMALL: gpui::Pixels = gpui::px(4.);
    pub const CONTROL: gpui::Pixels = gpui::px(6.);
    pub const CARD: gpui::Pixels = gpui::px(8.);
    pub const FLOATING: gpui::Pixels = gpui::px(10.);
    pub const DIALOG: gpui::Pixels = gpui::px(12.);
}

/// Small state transitions never change list measurements or tab geometry.
pub const REVEAL_DURATION: std::time::Duration = std::time::Duration::from_millis(120);

pub mod space {
    pub const TIGHT: f32 = 2.;
    pub const ICON: f32 = 4.;
    pub const LABEL: f32 = 6.;
    pub const ACTION: f32 = 8.;
    pub const GROUP: f32 = 12.;
    pub const FIELD: f32 = 16.;
    pub const DIALOG: f32 = 20.;
    pub const SECTION: f32 = 24.;
}

#[derive(Clone, Copy, Debug)]
pub enum SurfaceRole {
    Canvas,
    Surface,
    Raised,
    Floating,
    Input,
    Terminal,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceColors {
    pub background: u32,
    pub text: u32,
    pub muted: u32,
}

#[derive(Clone, Copy, Debug)]
pub enum StatusTone {
    Success,
    Warning,
    Danger,
    Info,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionPosition {
    #[default]
    Single,
    First,
    Middle,
    Last,
}

impl SelectionPosition {
    pub fn adjacent(before: bool, after: bool) -> Self {
        match (before, after) {
            (false, false) => Self::Single,
            (false, true) => Self::First,
            (true, true) => Self::Middle,
            (true, false) => Self::Last,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RowVisualState {
    pub selected: bool,
    pub inactive: bool,
    pub keyboard: bool,
    pub drop_target: bool,
    pub disabled: bool,
    pub position: SelectionPosition,
}

#[derive(Clone, Copy, Debug)]
pub struct RowStyle {
    pub hover: u32,
    pub pressed: u32,
    pub selected: u32,
    pub selected_hover: u32,
    pub inactive: u32,
    pub text: u32,
    pub muted: u32,
    pub focus: u32,
    pub high_contrast: bool,
}

impl ThemePalette {
    /// An inset highlight keeps adjacent islands apart on tinted dark canvases.
    /// High contrast themes already provide a fully opaque contour.
    pub fn island_shadows(self) -> Vec<gpui::BoxShadow> {
        if self.is_high_contrast() {
            return Vec::new();
        }
        let mut shadows = vec![
            gpui::BoxShadow::new(
                px(0.),
                px(1.),
                gpui::hsla(0., 0., 0., if self.is_dark() { 0.16 } else { 0.06 }),
            )
            .blur_radius(px(3.)),
        ];
        if self.is_dark() {
            shadows
                .push(gpui::BoxShadow::new(px(0.), px(1.), gpui::hsla(0., 0., 1., 0.045)).inset());
        }
        shadows
    }

    pub fn surface_colors(self, role: SurfaceRole) -> SurfaceColors {
        let background = match role {
            SurfaceRole::Canvas => self.modern_shell_canvas(),
            SurfaceRole::Surface => self.surface,
            SurfaceRole::Raised => self.surface_elevated,
            SurfaceRole::Floating => self.floating,
            SurfaceRole::Input => self.input,
            SurfaceRole::Terminal => self.terminal_bg,
        };
        SurfaceColors {
            background,
            text: ensure_contrast(self.text, background, 4.5),
            muted: self.muted_text_on(background),
        }
    }

    pub fn status_on(self, tone: StatusTone, bg: u32) -> u32 {
        let color = match tone {
            StatusTone::Success => self.success,
            StatusTone::Warning => self.warning,
            StatusTone::Danger => self.danger,
            StatusTone::Info => self.link,
        };
        ensure_contrast(color, bg, 4.5)
    }

    pub fn row_style(self) -> RowStyle {
        self.row_style_on(self.surface)
    }

    /// A viewport paints many rows against the same host. Cache just that
    /// combination on the rendering thread, without retaining custom catalogs.
    pub fn row_style_on(self, host: u32) -> RowStyle {
        type Entry = (ThemePalette, u32, RowStyle);
        thread_local! { static LAST: Cell<Option<Entry>> = const { Cell::new(None) }; }
        LAST.with(|last| {
            if let Some((palette, bg, style)) = last.get()
                && palette == self
                && bg == host
            {
                return style;
            }
            let style = RowStyle::resolve(self, host);
            last.set(Some((self, host, style)));
            style
        })
    }
}

impl RowStyle {
    pub fn hover_for(self, selected: bool) -> u32 {
        if selected {
            self.selected_hover
        } else {
            self.hover
        }
    }

    fn resolve(p: ThemePalette, host: u32) -> Self {
        let mix = ThemePalette::blend_color;
        let dark = p.is_dark();
        let high_contrast = p.is_high_contrast();
        let accent = ensure_contrast(p.primary, host, 3.);
        let text_on_host = ensure_contrast(p.text, host, 4.5);
        let hover = if contrast_ratio(p.hover, host) < 1.06 {
            mix(host, text_on_host, 0.10)
        } else {
            p.hover
        };
        // A saturated tint can be distinct at the same luminance as a neutral
        // hover. Require a visible step in either lightness or a color channel.
        let distinct = |a: u32, b: u32| {
            contrast_ratio(a, b) >= 1.10
                || a.to_be_bytes()
                    .into_iter()
                    .zip(b.to_be_bytes())
                    .any(|(x, y)| x.abs_diff(y) >= 20)
        };
        let weight = if dark { 0.20 } else { 0.13 };
        let mut selected = mix(host, accent, weight);
        for step in 1..=4 {
            if distinct(selected, hover) && distinct(selected, host) {
                break;
            }
            selected = mix(host, accent, weight + 0.05 * step as f32);
        }
        // On mid-tone custom surfaces the accent can cross the point at which
        // foreground polarity must flip. Keep one readable foreground throughout.
        let text_on_selection = ensure_contrast(p.text, selected, 4.5);
        let toward =
            if contrast_ratio(0, text_on_selection) > contrast_ratio(0xffffff, text_on_selection) {
                0
            } else {
                0xffffff
            };
        let compatible = |candidate| {
            if contrast_ratio(candidate, text_on_selection) >= 4.5 {
                candidate
            } else {
                mix(selected, toward, 0.08)
            }
        };
        let selected_hover = compatible(mix(selected, accent, if dark { 0.075 } else { 0.06 }));
        let inactive = compatible(mix(host, selected, 0.68));
        let foreground = |color, ratio| {
            let mut fg = color;
            for background in [selected, selected_hover, inactive] {
                fg = ensure_contrast(fg, background, ratio);
            }
            if [selected, selected_hover, inactive]
                .iter()
                .all(|&bg| contrast_ratio(fg, bg) >= ratio)
            {
                fg
            } else {
                text_on_selection
            }
        };
        Self {
            hover,
            pressed: mix(hover, p.text, 0.06),
            selected,
            selected_hover,
            inactive,
            text: text_on_selection,
            muted: foreground(p.text_muted, 4.5),
            focus: foreground(ensure_contrast(p.focus_ring, host, 3.), 3.),
            high_contrast,
        }
    }

    /// Anchor the wash to a horizontally scrolling viewport. Leave the
    /// measured cells and the scroll handle on the full-width content.
    pub fn viewport_background(
        self,
        state: RowVisualState,
        inset: f32,
        scroll: &gpui::ScrollHandle,
        fallback: f32,
    ) -> Div {
        let width = f32::from(scroll.bounds().size.width);
        let width = if width > 0. { width } else { fallback };
        let row = self
            .paint("nya-list-row".into(), state)
            .left(px(inset) - scroll.offset().x);
        if width > 0. {
            row.w(px((width - 2. * inset).max(0.)))
        } else {
            row.right(px(inset))
        }
    }

    /// Paint behind the row without changing hit testing, column positions or
    /// virtual list measurement. Parent must be relative and own the group.
    pub fn background(self, state: RowVisualState, inset: f32) -> Div {
        self.background_in_group("nya-list-row".into(), state, inset)
    }
    pub fn background_in_group(
        self,
        group: gpui::SharedString,
        state: RowVisualState,
        inset: f32,
    ) -> Div {
        self.paint(group, state).left(px(inset)).right(px(inset))
    }
    fn paint(self, group: gpui::SharedString, state: RowVisualState) -> Div {
        let top = matches!(
            state.position,
            SelectionPosition::First | SelectionPosition::Single
        );
        let bottom = matches!(
            state.position,
            SelectionPosition::Last | SelectionPosition::Single
        );
        let fill = if state.drop_target {
            self.selected_hover
        } else if state.inactive {
            self.inactive
        } else {
            self.selected
        };
        let highlighted = state.selected || state.drop_target;
        div()
            .absolute()
            .top(px(if top { 1. } else { 0. }))
            .bottom(px(if bottom { 1. } else { 0. }))
            .when(top, |e| e.rounded_t(radius::CONTROL))
            .when(bottom, |e| e.rounded_b(radius::CONTROL))
            .bg(if highlighted { rgb(fill) } else { rgba(0) })
            .when(state.selected && self.high_contrast, |e| {
                e.border_l_1()
                    .border_r_1()
                    .when(top, |s| s.border_t_1())
                    .when(bottom, |s| s.border_b_1())
                    .border_color(rgb(self.focus))
            })
            .when(state.keyboard || state.drop_target, |e| {
                e.border_1().border_color(rgb(self.focus))
            })
            .when(!state.disabled, |e| {
                e.group_hover(group, move |s| s.bg(rgb(self.hover_for(highlighted))))
            })
    }
}

impl UiMetrics {
    pub const fn row_inset(self) -> f32 {
        self.choose(space::LABEL, space::ICON)
    }
}

#[cfg(test)]
mod tests {
    use super::{SelectionPosition, StatusTone, SurfaceRole};
    use crate::theme::{APPEARANCE_THEME_IDS, contrast_ratio, theme_palette};
    #[test]
    fn row_colors_follow_their_host() {
        for id in APPEARANCE_THEME_IDS {
            let p = theme_palette(id);
            for host in [p.surface, p.modern_island_surface(), p.input, p.bg] {
                let row = p.row_style_on(host);
                assert_ne!(row.selected, row.hover, "{id}");
                assert_ne!(row.selected, row.selected_hover, "{id}");
                for bg in [row.selected, row.selected_hover, row.inactive] {
                    assert!(contrast_ratio(row.text, bg) >= 4.5, "{id} primary");
                    assert!(contrast_ratio(row.muted, bg) >= 4.5, "{id} metadata");
                    assert!(contrast_ratio(row.focus, bg) >= 3., "{id} focus");
                }
                for tone in [
                    StatusTone::Success,
                    StatusTone::Warning,
                    StatusTone::Danger,
                    StatusTone::Info,
                ] {
                    assert!(contrast_ratio(p.status_on(tone, host), host) >= 4.5);
                }
            }
            let popover = p.surface_colors(SurfaceRole::Floating);
            assert!(contrast_ratio(popover.muted, popover.background) >= 4.5);
            if id.starts_with("nya-high-contrast") {
                assert!(p.is_high_contrast())
            }
        }
    }
    #[test]
    fn custom_midtones_keep_foreground_legible_when_hovered_or_unfocused() {
        let mut palette = theme_palette("github-dark");
        for gray in (0..=255).step_by(5) {
            let host = gray * 0x010101;
            palette.bg = host;
            palette.hover = host;
            palette.text = host;
            for accent in [0x000000, 0xffffff, 0x00ff00, 0xff0044, host] {
                palette.primary = accent;
                let row = palette.row_style_on(host);
                for bg in [row.selected, row.hover_for(true), row.inactive] {
                    assert!(contrast_ratio(row.text, bg) >= 4.5);
                    assert!(contrast_ratio(row.muted, bg) >= 4.5);
                    assert!(contrast_ratio(row.focus, bg) >= 3.);
                }
            }
        }
    }

    #[test]
    fn selection_join_is_independent_of_viewport_range() {
        use SelectionPosition::{First, Last, Middle, Single};
        assert_eq!(SelectionPosition::adjacent(false, false), Single);
        assert_eq!(SelectionPosition::adjacent(false, true), First);
        assert_eq!(SelectionPosition::adjacent(true, true), Middle);
        assert_eq!(SelectionPosition::adjacent(true, false), Last);
    }
}
