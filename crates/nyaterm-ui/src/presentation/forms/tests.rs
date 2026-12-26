use crate::presentation::forms::{caption_with_help, settings_form_row_body};
use crate::theme::theme_palette;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, size};

#[gpui::test]
fn field_help_is_accessible_without_hovering_or_expanding_the_caption(cx: &mut TestAppContext) {
    const HELP: &str = "The interval is capped at 32767 seconds. SSH jump hosts use SSH keepalive.";
    struct HelpFixture;
    impl Render for HelpFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = theme_palette("github-dark");
            div()
                .w(px(180.))
                .child(
                    caption_with_help(palette, "interval", "Interval", HELP)
                        .debug_selector(|| "interval".into()),
                )
                .child(
                    caption_with_help(palette, "short", "Interval", "In seconds")
                        .debug_selector(|| "short".into()),
                )
        }
    }
    let (_, ref mut cx) = cx.add_window_view(|_, _| HelpFixture);
    assert!(cx.activate_accessibility());
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let tree = window.last_a11y_tree_update().expect("accessibility tree");
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.label() == Some("Interval") && node.description() == Some(HELP)
        }));
    });
    assert_eq!(
        cx.debug_bounds("interval").unwrap().size,
        cx.debug_bounds("short").unwrap().size
    );
}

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
    let (fixture, ref mut cx) = cx.add_window_view(|_, _| FormFixture {
        width: 900.,
        switch: false,
        description: false,
    });
    cx.simulate_resize(size(px(1200.), px(900.)));
    for width in [760., 556., 555., 300., 220.] {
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
                if width >= 556. {
                    assert_eq!(control.right(), row.right());
                } else {
                    assert_eq!(control.right() - row.left(), px(width.min(260.)));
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

struct PreferenceFixture {
    width: f32,
    switch: bool,
}

impl Render for PreferenceFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use crate::presentation::forms::{
            SettingsSectionStyle, settings_preference_row_body, settings_preference_rows,
            settings_section_body,
        };
        let palette = theme_palette("github-dark");
        let row = settings_preference_row_body(
            palette, self.width - 34.,
            "Long preference label / 偏好设置".into(),
            Some("A long explanation remains fully visible at every width, including translated text. 说明文字随容器换行，不省略重要设置含义。".into()),
            div().when(self.switch, |control| control.w(px(28.)))
                .when(!self.switch, |control| control.w_full()).h(px(32.))
                .debug_selector(|| "preference-control".into()).into_any_element(),
            if self.switch { 0. } else { 260. },
        ).debug_selector(|| "preference-row".into());
        div().w(px(self.width)).child(settings_section_body(
            palette,
            None,
            None,
            None,
            settings_preference_rows(palette)
                .child(row)
                .into_any_element(),
            SettingsSectionStyle::Grouped,
        ))
    }
}

#[gpui::test]
fn preference_controls_align_right_and_stack_without_clipping(cx: &mut TestAppContext) {
    let (fixture, ref mut cx) = cx.add_window_view(|_, _| PreferenceFixture {
        width: 760.,
        switch: false,
    });
    cx.simulate_resize(size(px(1200.), px(1000.)));
    for width in [760., 498., 497., 300., 270., 269., 220.] {
        for switch in [false, true] {
            fixture.update(cx, |fixture, cx| {
                fixture.width = width;
                fixture.switch = switch;
                cx.notify();
            });
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
            cx.run_until_parked();
            let row = cx.debug_bounds("preference-row").unwrap();
            let control = cx.debug_bounds("preference-control").unwrap();
            assert_eq!(row.size.width, px(width - 34.));
            assert_eq!(
                control.size.width,
                px(if switch { 28. } else { (width - 34.).min(260.) })
            );
            assert!(row.size.height >= px(60.));
            assert!(control.bottom() <= row.bottom());
            if width >= if switch { 270. } else { 498. } {
                assert_eq!(control.right(), row.right());
            } else {
                assert_eq!(control.left(), row.left());
                assert!(control.top() > row.top() + px(32.));
            }
        }
    }
}
