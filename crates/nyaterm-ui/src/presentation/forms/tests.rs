use crate::presentation::forms::settings_form_row_body;
use crate::theme::theme_palette;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, size};

struct FormFixture {
    width: f32,
    switch: bool,
    description: bool,
}

impl Render for FormFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_palette("github-dark");
        div().w(px(self.width)).child(
            settings_form_row_body(
                palette,
                "A long setting name that should wrap without pushing its control out of the pane".into(),
                self.description.then(|| "说明文字应完整显示。 A longer description wraps naturally and keeps every line readable when the settings pane is narrow.".into()),
                div()
                    .when(self.switch, |control| control.w(px(32.)))
                    .when(!self.switch, |control| control.w_full())
                    .h(px(32.))
                    .debug_selector(|| "control".into())
                    .into_any_element(),
                260.,
            )
            .debug_selector(|| "row".into()),
        )
    }
}

#[gpui::test]
fn settings_rows_align_controls_and_wrap_without_clipping_text(cx: &mut TestAppContext) {
    let (fixture, cx) = cx.add_window_view(|_, _| FormFixture {
        width: 900.,
        switch: false,
        description: false,
    });
    cx.simulate_resize(size(px(1200.), px(900.)));
    for width in [900., 636., 635., 300., 220.] {
        for switch in [false, true] {
            for description in [false, true] {
                fixture.update(cx, |fixture, cx| {
                    fixture.width = width;
                    fixture.switch = switch;
                    fixture.description = description;
                    cx.notify();
                });
                cx.update(|window, cx| {
                    _ = window.draw(cx);
                });
                cx.run_until_parked();
                let row = cx.debug_bounds("row").unwrap();
                let control = cx.debug_bounds("control").unwrap();
                assert_eq!(
                    control.size.width,
                    px(if switch { 32. } else { width.min(260.) })
                );
                assert_eq!(control.size.height, px(32.));
                assert!(control.right() <= row.right());
                assert!(control.bottom() <= row.bottom());
                assert!(row.size.height >= px(if description { 56. } else { 44. }));
                if width >= 636. {
                    assert_eq!(control.left() - row.left(), px(376.));
                } else {
                    assert_eq!(control.left(), row.left());
                    assert!(
                        control.top() >= row.top() + px(32.),
                        "control must move below the label"
                    );
                    assert!(
                        row.size.height > px(64.),
                        "wrapped text must retain its natural height"
                    );
                }
            }
        }
    }
}
