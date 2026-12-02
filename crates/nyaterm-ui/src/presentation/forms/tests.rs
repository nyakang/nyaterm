use crate::presentation::forms::settings_form_row_body;
use crate::theme::theme_palette;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};

struct FormFixture;
impl Render for FormFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_palette("github-dark");
        div()
            .flex()
            .flex_col()
            .children([(640., "wide", false), (300., "narrow", true)].map(
                |(width, id, description)| {
                    div().w(px(width)).child(settings_form_row_body(
                        palette,
                        "Field".into(),
                        description.then(|| "Description".into()),
                        div()
                            .w_full()
                            .h(px(32.))
                            .debug_selector(move || id.into())
                            .into_any_element(),
                        260.,
                    ))
                },
            ))
    }
}

#[gpui::test]
fn form_control_width_survives_description_and_narrow_row_wrapping(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| FormFixture);
    cx.run_until_parked();
    let wide = cx.debug_bounds("wide").unwrap();
    let narrow = cx.debug_bounds("narrow").unwrap();
    assert_eq!(wide.size.width, px(260.));
    assert_eq!(narrow.size.width, px(260.));
    assert_eq!(wide.size.height, px(32.));
    assert_eq!(narrow.size.height, px(32.));
    assert!(narrow.origin.y > wide.bottom());
    assert!(narrow.right() <= px(300.));
}
