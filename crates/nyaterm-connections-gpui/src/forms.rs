use gpui::{FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_ui::{NYA_FORM_CONTROL_HEIGHT_PX, NyaSelect, NyaSwitch, ThemePalette};
use std::borrow::Cow;
pub const EDITOR_CONTROL_HEIGHT_PX: f32 = NYA_FORM_CONTROL_HEIGHT_PX;
/// A field's caption, and whether it carries the required marker.
#[derive(Clone, Default)]
pub struct FieldLabel {
    text: SharedString,
    required: bool,
}

impl FieldLabel {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

impl From<&'static str> for FieldLabel {
    fn from(text: &'static str) -> Self {
        Self {
            text: SharedString::from(text),
            required: false,
        }
    }
}

impl From<String> for FieldLabel {
    fn from(text: String) -> Self {
        Self {
            text: SharedString::from(text),
            required: false,
        }
    }
}

impl<'a> From<Cow<'a, str>> for FieldLabel {
    fn from(text: Cow<'a, str>) -> Self {
        Self {
            text: SharedString::from(text),
            required: false,
        }
    }
}

impl From<SharedString> for FieldLabel {
    fn from(text: SharedString) -> Self {
        Self {
            text,
            required: false,
        }
    }
}

/// Mark a caption as required, so it renders with the red asterisk.
pub fn required(label: impl Into<FieldLabel>) -> FieldLabel {
    let mut label = label.into();
    label.required = true;
    label
}

/// The caption above an input or a select.
pub fn field_caption(palette: ThemePalette, label: &FieldLabel) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(label.text.clone())
        .when(label.required, |this| {
            this.child(div().text_color(rgb(palette.danger)).child("*"))
        })
}

pub fn connection_tree_indent_px(depth: usize) -> f32 {
    if depth == 0 {
        8.
    } else {
        8. + depth as f32 * 16. + 16.
    }
}
pub fn editor_switch_row(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let control = NyaSwitch::new(id)
        .checked(checked)
        .tooltip(label.clone())
        .on_click(on_click);
    editor_switch_row_body(palette, label, control)
}

#[inline(never)]
fn editor_switch_row_body(
    palette: ThemePalette,
    label: SharedString,
    control: NyaSwitch,
) -> gpui::Div {
    div()
        .w_full()
        .min_h(px(EDITOR_CONTROL_HEIGHT_PX))
        .flex_shrink_0()
        .py_1()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .text_xs()
        .text_color(rgb(palette.text))
        .child(div().min_w_0().flex_1().child(label))
        .child(div().flex_shrink_0().child(control))
}
pub fn icon_action_button(
    palette: ThemePalette,
    id: impl Into<String>,
    label: &'static str,
    tooltip: impl Into<String>,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    icon_action_button_styled(palette, id, label, tooltip, None, false, on_click)
}
pub fn icon_action_button_styled(
    palette: ThemePalette,
    id: impl Into<String>,
    label: &'static str,
    tooltip: impl Into<String>,
    tint: Option<u32>,
    flip_vertical: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    // label may be a glyph fallback or an icons/*.svg path.
    let is_svg = label.starts_with("icons/") && label.ends_with(".svg");
    let tooltip = tooltip.into();
    let id = SharedString::from(id.into());
    let base_color = tint.unwrap_or(palette.text_muted);
    let hover_color = tint.unwrap_or(palette.text);
    // `svg()` takes its tint from its *own* computed style — GPUI starts every
    // element from `Style::default()`, so a glyph with no `text_color` of its own
    // resolves to `None` and is skipped entirely at paint time. The parent's
    // `text_color` only reaches real text. Hence the explicit color here, and the
    // group so hover still brightens the icon rather than only the background.
    div()
        .id(id.clone())
        .group(id.clone())
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(base_color))
        .cursor_pointer()
        .hover(move |this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(hover_color))
        })
        .on_click(on_click)
        .tooltip(move |window, cx| nyaterm_ui::NyaTooltip::new(tooltip.clone()).build(window, cx))
        .when(is_svg, |this| {
            let mut icon = svg()
                .size(px(14.))
                .flex_none()
                .path(label)
                .text_color(rgb(base_color))
                .group_hover(id.clone(), move |this| this.text_color(rgb(hover_color)));
            if flip_vertical {
                icon = icon.with_transformation(gpui::Transformation::scale(gpui::size(1., -1.)));
            }
            this.child(icon)
        })
        .when(!is_svg, |this| this.child(label))
}

pub fn select_field(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<FieldLabel>,
    anchor: Option<gpui::ScrollAnchor>,
    control: NyaSelect,
) -> impl IntoElement {
    let label = label.into();
    div()
        .id(SharedString::from(id))
        .anchor_scroll(anchor)
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .when(!label.is_empty(), |this| {
            this.child(field_caption(palette, &label))
        })
        .child(
            div()
                .id(SharedString::from(format!("{id}-container")))
                .h(px(EDITOR_CONTROL_HEIGHT_PX))
                .min_w_0()
                .child(control),
        )
}

#[inline(never)]
pub fn rdp_switch_row_body(
    palette: ThemePalette,
    label: SharedString,
    description: Option<SharedString>,
    control: NyaSwitch,
) -> gpui::Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .px_3()
        .py_2()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().text_xs().font_weight(FontWeight(500.)).child(label))
                .when_some(description, |this, description| {
                    this.child(
                        div()
                            .mt_1()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(description),
                    )
                }),
        )
        .child(control)
}

#[inline(never)]
pub fn telnet_switch_row_body(
    palette: ThemePalette,
    label: SharedString,
    description: SharedString,
    enabled: bool,
    control: NyaSwitch,
) -> gpui::Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .px_3()
        .py_2()
        .opacity(if enabled { 1.0 } else { 0.55 })
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight(500.))
                        .text_color(rgb(palette.text))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(div().mt(px(2.)).flex_none().child(control))
}

#[inline(never)]
pub fn vnc_switch_row_body(
    palette: ThemePalette,
    label: SharedString,
    description: SharedString,
    control: NyaSwitch,
) -> gpui::Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .px_3()
        .py_2()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().text_xs().font_weight(FontWeight(500.)).child(label))
                .child(
                    div()
                        .mt_1()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(control)
}

#[cfg(test)]
mod tests {
    use super::{
        editor_switch_row, rdp_switch_row_body, telnet_switch_row_body, vnc_switch_row_body,
    };
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
    use nyaterm_ui::{NyaSwitch, theme_palette};
    use std::cell::Cell;
    use std::rc::Rc;

    struct SwitchRowsFixture(Rc<Cell<usize>>);
    impl Render for SwitchRowsFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = theme_palette("github-dark");
            let mut rows = div().w(px(420.)).flex().flex_col();
            for (id, kind) in [
                ("rdp", 0),
                ("telnet", 1),
                ("telnet-disabled", 2),
                ("vnc", 3),
                ("general", 4),
            ] {
                let count = self.0.clone();
                let control = NyaSwitch::new(id)
                    .checked(false)
                    .disabled(kind == 2)
                    .on_click(move |_, _, _| count.set(count.get() + 1));
                let element = match kind {
                    0 => {
                        rdp_switch_row_body(palette, "RDP".into(), None, control).into_any_element()
                    }
                    1 | 2 => telnet_switch_row_body(
                        palette,
                        "Telnet".into(),
                        "Compatibility".into(),
                        kind != 2,
                        control,
                    )
                    .into_any_element(),
                    3 => vnc_switch_row_body(palette, "VNC".into(), "Clipboard".into(), control)
                        .into_any_element(),
                    _ => {
                        let count = self.0.clone();
                        editor_switch_row(palette, id, "General", false, move |_, _, _| {
                            count.set(count.get() + 1)
                        })
                        .into_any_element()
                    }
                };
                rows = rows.child(div().debug_selector(move || id.into()).child(element));
            }
            div().child(rows)
        }
    }

    #[gpui::test]
    fn switch_rows_keep_controls_interactive_and_disabled_switch_inert(cx: &mut TestAppContext) {
        cx.update(|cx| {
            nyaterm_ui::apply_component_theme(
                theme_palette("github-dark"),
                gpui::font("Segoe UI"),
                px(16.),
                cx,
            )
        });
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| SwitchRowsFixture(clicks.clone()));
        cx.run_until_parked();
        for (id, expected) in [
            ("rdp", 1),
            ("telnet", 2),
            ("telnet-disabled", 2),
            ("vnc", 3),
            ("general", 4),
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.width, px(420.));
            // Switches are right aligned; use the top control row rather than the description's midpoint.
            cx.simulate_click(
                gpui::point(bounds.right() - px(24.), bounds.top() + px(18.)),
                Default::default(),
            );
            assert_eq!(clicks.get(), expected, "{id}");
        }
    }
}
