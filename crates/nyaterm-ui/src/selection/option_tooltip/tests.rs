use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, point, px,
};
use gpui_kit::component::tooltip::Tooltip;

use super::OptionTooltip;
use crate::selection::{NyaSelect, NyaSelectOption, NyaSelectState};

struct Selector {
    state: Entity<NyaSelectState>,
    width: f32,
}

impl Render for Selector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Match the production root's typography and rem-size projection.
        let typography = crate::theme_bridge::component_typography(cx);
        window.set_rem_size(typography.font_size);
        div()
            .font(typography.font)
            .w(px(self.width))
            .h(px(32.))
            .child(NyaSelect::new(&self.state))
    }
}

fn hover(visual: &mut VisualTestContext, target: &'static str) {
    let bounds = visual.debug_bounds(target).expect("tooltip hit target");
    visual.simulate_mouse_move(bounds.center(), None, Default::default());
    visual.advance_clock(Duration::from_secs(1));
    visual.run_until_parked_with_frame();
}

fn leave(visual: &mut VisualTestContext) {
    visual.simulate_mouse_move(point(px(700.), px(500.)), None, Default::default());
    visual.run_until_parked_with_frame();
}

fn clipped_option_shows_both_tooltips(cx: &mut TestAppContext, option: NyaSelectOption) {
    let shown = Rc::new(Cell::new(0));
    let count = shown.clone();
    let _observer = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.observe_new::<Tooltip>(move |_, _, _| count.set(count.get() + 1))
    });
    let (_, ref mut visual) = cx.add_window_view(|_, cx| {
        let value = option.value().to_string();
        let state = cx.new(|cx| NyaSelectState::new(cx, vec![option], Some(value)));
        Selector { state, width: 180. }
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 1, "closed selector");
    leave(visual);
    visual.simulate_click(point(px(12.), px(12.)), Default::default());
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-menu-tooltip-target");
    assert_eq!(shown.get(), 2, "menu row");
}

#[gpui::test]
fn clipped_ascii_below_old_threshold_shows_tooltips_in_both_places(cx: &mut TestAppContext) {
    clipped_option_shows_both_tooltips(
        cx,
        NyaSelectOption::new("wide", "WWWWWWWWWWWWWWWWWWWWWWWW"),
    );
}

#[gpui::test]
fn clipped_subtitle_shows_tooltips_in_both_places(cx: &mut TestAppContext) {
    clipped_option_shows_both_tooltips(
        cx,
        NyaSelectOption::new("serial", "COM12").subtitle("USB-SERIAL CH340 · USB 1a86:7523"),
    );
}

#[gpui::test]
fn resizing_uses_current_width_and_text_without_reusing_stale_hover(cx: &mut TestAppContext) {
    let shown = Rc::new(Cell::new(0));
    let count = shown.clone();
    let _observer = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.observe_new::<Tooltip>(move |_, _, _| count.set(count.get() + 1))
    });
    let (fixture, ref mut visual) = cx.add_window_view(|_, cx| {
        let state = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![NyaSelectOption::new("value", "WWWWWWWWWWWWWWWWWWWW")],
                Some("value".into()),
            )
        });
        Selector { state, width: 600. }
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 0, "long text fits a wide selector");
    leave(visual);
    fixture.update(visual, |fixture, cx| {
        fixture.width = 116.;
        cx.notify();
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 1, "same text clips in a narrow selector");
    leave(visual);
    fixture.update(visual, |fixture, cx| {
        fixture.width = 600.;
        cx.notify();
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 1, "widening removes automatic tooltip");
    leave(visual);
    fixture.update(visual, |fixture, cx| {
        fixture.state.update(cx, |state, cx| {
            state.set_options(
                vec![NyaSelectOption::new("value", "Short").tooltip("Explicit hint")],
                cx,
            )
        });
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 2, "explicit hints override width filtering");
    fixture.update(visual, |fixture, cx| {
        fixture.state.update(cx, |state, cx| {
            state.set_options(
                vec![NyaSelectOption::new("value", "Short").tooltip("Updated hint")],
                cx,
            );
        });
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(
        shown.get(),
        3,
        "changing a hovered hint retires its old tooltip"
    );
}

#[gpui::test]
fn fitting_unicode_labels_stay_silent(cx: &mut TestAppContext) {
    let shown = Rc::new(Cell::new(0));
    let count = shown.clone();
    let _observer = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.observe_new::<Tooltip>(move |_, _, _| count.set(count.get() + 1))
    });
    let (fixture, ref mut visual) = cx.add_window_view(|_, cx| {
        let state = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![NyaSelectOption::new("value", "Initialisation")],
                Some("value".into()),
            )
        });
        Selector { state, width: 600. }
    });
    visual.run_until_parked_with_frame();
    for label in [
        "Démarrage",
        "Производственная среда",
        "生产环境分组",
        "e\u{301}",
    ] {
        leave(visual);
        fixture.update(visual, |fixture, cx| {
            fixture.state.update(cx, |state, cx| {
                state.set_options(vec![NyaSelectOption::new("value", label)], cx)
            });
        });
        visual.run_until_parked_with_frame();
        hover(visual, "nya-select-current-tooltip-target");
        assert_eq!(shown.get(), 0, "{label}");
    }
}

#[gpui::test]
fn increasing_ui_font_size_rechecks_clipping(cx: &mut TestAppContext) {
    let shown = Rc::new(Cell::new(0));
    let count = shown.clone();
    let _observer = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::apply_component_theme(
            crate::theme_palette("github-dark"),
            gpui::font("Noto Sans"),
            px(12.),
            cx,
        );
        cx.observe_new::<Tooltip>(move |_, _, _| count.set(count.get() + 1))
    });
    let (fixture, ref mut visual) = cx.add_window_view(|_, cx| {
        let state = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![NyaSelectOption::new("value", "WWWWWWWWWWWWWWWWWWWW")],
                Some("value".into()),
            )
        });
        Selector { state, width: 260. }
    });
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 0, "small font fits");
    leave(visual);
    visual.update(|_, cx| {
        crate::apply_component_theme(
            crate::theme_palette("github-dark"),
            gpui::font("Noto Sans"),
            px(24.),
            cx,
        )
    });
    fixture.update(visual, |_, cx| cx.notify());
    visual.run_until_parked_with_frame();
    hover(visual, "nya-select-current-tooltip-target");
    assert_eq!(shown.get(), 1, "larger font clips");
}

#[test]
fn derived_tooltip_preserves_text_and_explicit_override() {
    let mut cx = TestAppContext::single();
    for (option, expected) in [
        (
            NyaSelectOption::new("value", "COM12").subtitle("USB-SERIAL CH340"),
            "COM12 · USB-SERIAL CH340",
        ),
        (NyaSelectOption::new("value", "Light").subtitle(""), "Light"),
        (
            NyaSelectOption::new("value", "Production / Tokyo").tooltip("Custom explanation"),
            "Custom explanation",
        ),
    ] {
        let state = cx.new(|cx| NyaSelectState::new(cx, vec![option], None));
        let item = cx.read_entity(&state, |state, _| state.items().remove(0));
        let target = OptionTooltip::new(&item, div().into_any_element(), false);
        assert_eq!(target.tooltip().as_ref(), expected);
    }
}
