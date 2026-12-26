use gpui_kit::component::Size;
use std::collections::HashMap;

/// Standard height for ordinary single-line form controls.
pub const NYA_FORM_CONTROL_HEIGHT_PX: f32 = 32.;

/// Density belongs to a window's presentation, never to the application theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiDensity {
    #[default]
    Standard,
    Compact,
}

/// Immutable metrics shared by painting, hit testing and list measurement.
///
/// These values only change surrounding chrome. Text styles and editor metrics
/// continue to come from their existing owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiMetrics {
    pub density: UiDensity,
    ui_font_size: u16,
}

impl Default for UiMetrics {
    fn default() -> Self {
        Self::new(UiDensity::Standard)
    }
}

impl UiMetrics {
    pub const fn new(density: UiDensity) -> Self {
        Self {
            density,
            ui_font_size: 16,
        }
    }

    /// Readable controls must grow with the user's UI font. Carry the same hint
    /// to parents and virtualized rows so their geometry agrees with children.
    pub const fn with_ui_font_size(mut self, size: u16) -> Self {
        self.ui_font_size = size;
        self
    }

    pub const fn ui_font_size(self) -> u16 {
        self.ui_font_size
    }

    /// Scales a baseline pixel measurement proportionally to `ui_font_size / 16`.
    pub fn scale_px(self, base_at_16: f32) -> f32 {
        base_at_16 * (self.ui_font_size as f32 / 16.0)
    }

    /// Grow fixed-height text regions in step with their line boxes. The
    /// baseline includes the normal padding and any icon hit target.
    pub const fn text_height(self, baseline: f32, lines: u16) -> f32 {
        if self.ui_font_size > 16 {
            baseline + (((self.ui_font_size - 16) as u32) * 3).div_ceil(2) as f32 * lines as f32
        } else {
            baseline
        }
    }

    pub const fn choose(self, standard: f32, compact: f32) -> f32 {
        match self.density {
            UiDensity::Standard => standard,
            UiDensity::Compact => compact,
        }
    }

    pub const fn activity_bar_width(self, show_labels: bool) -> f32 {
        if show_labels {
            self.choose(56., 54.)
                + (((self.ui_font_size.saturating_sub(16) as u32) * 5).div_ceil(2)) as f32
        } else {
            self.choose(40., 32.)
        }
    }

    pub const fn activity_icon_size(self) -> f32 {
        self.choose(18., 16.)
    }
    pub const fn activity_item_height(self, show_labels: bool) -> f32 {
        if show_labels {
            self.text_height(self.choose(48., 44.), 1)
        } else {
            self.choose(36., 32.)
        }
    }
    pub const fn tab_height(self) -> f32 {
        self.text_height(self.choose(36., 28.), 1)
    }
    pub const fn form_control_height(self) -> f32 {
        self.text_height(self.choose(32., 28.), 1)
    }
    pub const fn panel_header_height(self) -> f32 {
        self.text_height(self.choose(36., 32.), 1)
    }
    pub const fn panel_action_size(self) -> f32 {
        self.choose(28., 24.)
    }
    pub const fn toolbar_height(self) -> f32 {
        self.form_control_height()
    }
    pub const fn padding(self) -> f32 {
        self.choose(8., 4.)
    }
    pub const fn gap(self) -> f32 {
        self.choose(8., 4.)
    }
    pub const fn panel_padding(self) -> f32 {
        self.choose(12., 8.)
    }
    pub const fn connection_row_height(self) -> f32 {
        self.text_height(self.choose(34., 30.), 1)
    }
    pub const fn connection_group_height(self) -> f32 {
        self.text_height(28., 1)
    }
    pub const fn tree_input_height(self) -> f32 {
        self.connection_group_height() - 4.
    }
    pub const fn table_header_height(self) -> f32 {
        self.text_height(30., 1)
    }
    pub const fn table_row_height(self) -> f32 {
        self.text_height(28., 1)
    }
    pub const fn file_row_height(self) -> f32 {
        self.text_height(self.choose(30., 28.), 1)
    }
    pub const fn note_row_height(self) -> f32 {
        self.text_height(self.choose(28., 26.), 1)
    }
    pub const fn tree_row_height(self) -> f32 {
        self.text_height(24., 1)
    }
    pub const fn docker_row_height(self) -> f32 {
        self.text_height(self.choose(56., 48.), 2)
    }
    pub const fn process_row_height(self, standard: f32) -> f32 {
        self.text_height(
            self.choose(standard, standard - 4.),
            if standard > 40. { 2 } else { 1 },
        )
    }
    pub const fn port_row_height(self) -> f32 {
        self.text_height(self.choose(52., 48.), 2)
    }
    pub const fn service_row_height(self) -> f32 {
        self.text_height(self.choose(54., 50.), 2)
    }
    pub const fn accelerator_row_height(self) -> f32 {
        self.text_height(self.choose(72., 64.), 2)
    }

    pub const fn menu_row_height(self) -> f32 {
        self.text_height(self.choose(30., 26.), 1)
    }

    pub fn menu_font_size(self) -> f32 {
        f32::from(crate::typography::UI_COMPACT_REMS.to_pixels(gpui::px(self.ui_font_size as f32)))
    }

    pub fn menu_icon_size(self) -> f32 {
        if self.ui_font_size > 16 {
            self.scale_px(16.).round()
        } else {
            16.
        }
    }

    pub fn menu_default_width(self, base_width: f32) -> f32 {
        if self.ui_font_size > 16 {
            self.scale_px(base_width).round()
        } else {
            base_width
        }
    }

    /// Larger user fonts take precedence over the density's baseline height.
    pub fn form_control_height_for_line(self, line_height: f32) -> f32 {
        self.form_control_height()
            .max(line_height.ceil() + self.choose(8., 4.))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowMetricSource {
    Owner(UiMetrics),
    Parent(gpui::WindowId),
}

#[derive(Default)]
struct WindowMetrics(HashMap<gpui::WindowId, WindowMetricSource>);

impl WindowMetrics {
    fn resolve(&self, mut id: gpui::WindowId) -> UiMetrics {
        // Invalid or cyclic parent links cannot leave a render stuck forever.
        for _ in 0..=self.0.len() {
            match self.0.get(&id) {
                Some(WindowMetricSource::Owner(metrics)) => return *metrics,
                Some(WindowMetricSource::Parent(parent)) => id = *parent,
                None => break,
            }
        }
        UiMetrics::default()
    }
}

impl gpui::Global for WindowMetrics {}

fn ensure_window_metrics(cx: &mut gpui::App) {
    if !cx.has_global::<WindowMetrics>() {
        cx.set_global(WindowMetrics::default());
        cx.on_window_closed(|cx, id| remove_window_metrics(id, cx))
            .detach();
    }
}

/// Publish the owner's resolved projection without changing the global theme.
/// Closed windows are pruned; inherited child windows redraw only on changes.
pub fn publish_window_metrics(window: &gpui::Window, metrics: UiMetrics, cx: &mut gpui::App) {
    publish_window_metrics_for_handle(window.window_handle(), metrics, cx);
}

/// Update a workspace projection even when its window is hidden or minimized.
pub fn publish_window_metrics_for_handle(
    owner: gpui::AnyWindowHandle,
    metrics: UiMetrics,
    cx: &mut gpui::App,
) {
    ensure_window_metrics(cx);
    let windows = cx.windows();
    let entries = &mut cx.default_global::<WindowMetrics>().0;
    entries.retain(|id, _| windows.iter().any(|window| window.window_id() == *id));
    let id = owner.window_id();
    let source = WindowMetricSource::Owner(metrics);
    let changed = entries.insert(id, source) != Some(source);
    // Descendant windows resolve the parent dynamically; redraw them when that
    // projection changes, including settings and ordinary native child windows.
    if changed
        && entries
            .values()
            .any(|source| matches!(source, WindowMetricSource::Parent(_)))
    {
        cx.refresh_windows();
    }
}

pub fn window_ui_metrics(window: &gpui::Window, cx: &gpui::App) -> UiMetrics {
    cx.try_global::<WindowMetrics>()
        .map(|entries| entries.resolve(window.window_handle().window_id()))
        .unwrap_or_default()
}

pub fn inherit_window_metrics(
    owner: gpui::AnyWindowHandle,
    window: &gpui::Window,
    cx: &mut gpui::App,
) {
    ensure_window_metrics(cx);
    let id = window.window_handle().window_id();
    if id != owner.window_id() {
        cx.default_global::<WindowMetrics>()
            .0
            .insert(id, WindowMetricSource::Parent(owner.window_id()));
    }
}

pub fn remove_window_metrics(window_id: gpui::WindowId, cx: &mut gpui::App) {
    if cx.has_global::<WindowMetrics>()
        && cx
            .global_mut::<WindowMetrics>()
            .0
            .remove(&window_id)
            .is_some()
    {
        cx.refresh_windows();
    }
}

pub(crate) fn form_control_size() -> Size {
    Size::Medium
}

#[cfg(test)]
mod tests {
    use super::{UiDensity, UiMetrics};

    #[test]
    fn dense_rows_fit_their_text_at_every_supported_size() {
        for density in [UiDensity::Standard, UiDensity::Compact] {
            for size in 12..=24 {
                let m = UiMetrics::new(density).with_ui_font_size(size);
                let line = m.menu_font_size() * 1.5;
                assert!(line <= m.tree_input_height() - 2.);
                assert!(m.tree_input_height() < m.connection_group_height());
                assert!(m.connection_group_height() <= m.connection_row_height());
                assert!(m.table_row_height() >= line && m.table_header_height() >= line);
                assert!((54.0..=76.0).contains(&m.activity_bar_width(true)));
                assert_eq!(m.activity_bar_width(false), m.choose(40., 32.));
            }
        }
    }

    #[test]
    fn compact_geometry_keeps_labels_and_large_text_inside_controls() {
        let metrics = UiMetrics::new(UiDensity::Compact);
        assert_eq!(metrics.activity_bar_width(false), 32.);
        assert_eq!(metrics.activity_bar_width(true), 54.);
        assert_eq!(UiMetrics::default().activity_bar_width(true), 56.);
        assert_eq!(metrics.form_control_height_for_line(36.), 40.);
        assert!(metrics.connection_row_height() >= 24. + 2.);
        assert!(metrics.panel_header_height() >= metrics.panel_action_size() + 6.);
        assert_eq!(metrics.with_ui_font_size(24).form_control_height(), 40.);
        assert_eq!(
            UiMetrics::default()
                .with_ui_font_size(24)
                .form_control_height(),
            44.
        );
    }

    #[gpui::test]
    fn window_density_is_isolated_and_child_windows_follow_later_parent_changes(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_, ref mut first) = cx.add_window_view(|_, _| gpui::EmptyView);
        let parent = first.update(|window, cx| {
            super::publish_window_metrics(window, UiMetrics::new(UiDensity::Compact), cx);
            window.window_handle()
        });
        let independent = first.add_window(|_, _| gpui::EmptyView);
        let mut independent = gpui::VisualTestContext::from_window(independent.into(), first);
        independent.update(|window, cx| {
            assert_eq!(super::window_ui_metrics(window, cx), UiMetrics::default());
        });
        let child = first.add_window(|window, cx| {
            super::inherit_window_metrics(parent, window, cx);
            gpui::EmptyView
        });
        let mut child = gpui::VisualTestContext::from_window(child.into(), first);
        child.update(|window, cx| {
            assert_eq!(
                super::window_ui_metrics(window, cx).density,
                UiDensity::Compact
            );
        });
        let large = UiMetrics::default().with_ui_font_size(24);
        first.update(|window, cx| super::publish_window_metrics(window, large, cx));
        child.update(|window, cx| assert_eq!(super::window_ui_metrics(window, cx), large));
        independent.update(|window, cx| {
            assert_eq!(super::window_ui_metrics(window, cx), UiMetrics::default());
        });
        first.update(|window, _| window.remove_window());
        first.run_until_parked();
        child.update(|window, cx| {
            assert!(
                !cx.global::<super::WindowMetrics>()
                    .0
                    .contains_key(&parent.window_id())
            );
            assert_eq!(super::window_ui_metrics(window, cx), UiMetrics::default())
        });
    }

    #[gpui::test]
    fn density_changes_resize_controls_without_resetting_input_or_focus(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::{NyaButton, NyaInputShell, NyaInputState, NyaTabItem, NyaTabs};
        use gpui::{
            AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
            ParentElement as _, Render, Styled as _, Window, div, px,
        };

        struct Fixture {
            metrics: UiMetrics,
            field: Entity<NyaInputState>,
        }
        impl Render for Fixture {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                super::publish_window_metrics(window, self.metrics, cx);
                div().flex().flex_col().w(px(320.)).children([
                    NyaInputShell::new("density-input", &self.field).into_any_element(),
                    div()
                        .flex()
                        .child(
                            div()
                                .debug_selector(|| "density-button".into())
                                .child(NyaButton::new("density-action", "Apply").form_control()),
                        )
                        .into_any_element(),
                    div()
                        .flex()
                        .child(
                            div()
                                .debug_selector(|| "density-explicit".into())
                                .child(NyaButton::new("density-fixed", "Fixed").height(px(35.))),
                        )
                        .into_any_element(),
                    div()
                        .flex()
                        .child(
                            div().debug_selector(|| "density-override".into()).child(
                                NyaButton::new("density-standard", "Standard")
                                    .form_control()
                                    .metrics(UiMetrics::default()),
                            ),
                        )
                        .into_any_element(),
                    div()
                        .debug_selector(|| "density-tabs".into())
                        .child(
                            NyaTabs::new("density-choices")
                                .items([NyaTabItem::new("One"), NyaTabItem::new("Two")]),
                        )
                        .into_any_element(),
                ])
            }
        }
        cx.update(gpui_kit::init);
        let (fixture, ref mut cx) = cx.add_window_view(|_, cx| Fixture {
            metrics: UiMetrics::default(),
            field: cx.new(|cx| NyaInputState::new(cx, "preserved draft")),
        });
        let field = fixture.read_with(cx, |fixture, _| fixture.field.clone());
        cx.update(|window, cx| {
            _ = window.draw(cx);
            field.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
        });
        for (metrics, height) in [
            (UiMetrics::default(), 32.),
            (UiMetrics::new(UiDensity::Compact), 28.),
            (
                UiMetrics::new(UiDensity::Compact).with_ui_font_size(24),
                40.,
            ),
            (UiMetrics::default().with_ui_font_size(24), 44.),
        ] {
            fixture.update(cx, |fixture, cx| {
                fixture.metrics = metrics;
                crate::apply_component_theme(
                    crate::theme_palette("github-dark"),
                    gpui::font("monospace"),
                    px(metrics.ui_font_size as f32),
                    cx,
                );
                cx.notify();
            });
            cx.update(|window, cx| {
                window.set_rem_size(px(metrics.ui_font_size as f32));
                _ = window.draw(cx);
                assert_eq!(window.rem_size(), px(metrics.ui_font_size as f32));
            });
            for id in ["density-input", "density-button", "density-tabs"] {
                assert_eq!(
                    cx.debug_bounds(id).expect(id).size.height,
                    px(height),
                    "{id}"
                );
            }
            assert_eq!(
                cx.debug_bounds("density-explicit").unwrap().size.height,
                px(35.)
            );
            assert_eq!(
                cx.debug_bounds("density-override").unwrap().size.height,
                px(32.)
            );
            field.read_with(cx, |field, _| assert!(field.has_focus()));
            field.read_with(cx, |field, cx| {
                assert_eq!(field.value(cx), "preserved draft")
            });
        }
    }
}
