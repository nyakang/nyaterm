use std::cell::Cell;
use std::rc::Rc;

use crate::presentation::actions::{
    import_source_card, quick_command_toolbar_button, transfer_toolbar_button,
    transfer_toolbar_button_active, transfer_toolbar_button_enabled,
};
use crate::theme::theme_palette;
use gpui::{
    Context, IntoElement, Render, Styled, TestAppContext, Window, div, prelude::*, px, rgb,
};

#[test]
fn transfer_variants_preserve_distinct_background_and_disabled_opacity() {
    let palette = theme_palette("github-dark");
    let mut plain =
        transfer_toolbar_button(palette, "plain".into(), "icons/copy.svg", "Copy".into());
    let mut enabled = transfer_toolbar_button_enabled(
        palette,
        "enabled".into(),
        "icons/copy.svg",
        "Copy".into(),
        true,
    );
    let mut disabled = transfer_toolbar_button_enabled(
        palette,
        "disabled".into(),
        "icons/copy.svg",
        "Copy".into(),
        false,
    );
    let mut active = transfer_toolbar_button_active(
        palette,
        "active".into(),
        "icons/copy.svg",
        "Copy".into(),
        true,
    );
    let mut inactive = transfer_toolbar_button_active(
        palette,
        "inactive".into(),
        "icons/copy.svg",
        "Copy".into(),
        false,
    );
    assert!(plain.style().background.is_none());
    assert!(enabled.style().background.is_none());
    assert_eq!(enabled.style().opacity, Some(1.0));
    assert_eq!(disabled.style().opacity, Some(0.45));
    let style = palette.row_style();
    assert_eq!(active.style().background, Some(rgb(style.selected).into()));
    assert_ne!(style.selected, style.hover);
    assert_ne!(style.hover_for(true), style.hover_for(false));
    assert_eq!(
        inactive.style().background,
        Some(rgb(palette.surface).into())
    );
}

struct ActionsFixture(Rc<Cell<usize>>);
impl Render for ActionsFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_palette("github-dark");
        let quick_clicks = self.0.clone();
        let card_clicks = self.0.clone();
        div()
            .w(px(300.))
            .flex()
            .flex_col()
            .child(
                quick_command_toolbar_button(
                    palette,
                    "quick-action",
                    "icons/copy.svg",
                    true,
                    "Copy".into(),
                )
                .on_click(move |_, _, _| quick_clicks.set(quick_clicks.get() + 1)),
            )
            .child(
                import_source_card(
                    palette,
                    "import-card",
                    "icons/copy.svg",
                    "Import".into(),
                    ".json".into(),
                )
                .debug_selector(|| "import-card".into())
                .on_click(move |_, _, _| card_clicks.set(card_clicks.get() + 1)),
            )
    }
}

#[gpui::test]
fn shared_action_visuals_keep_bounds_and_accept_independent_handlers(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::apply_component_theme(
            theme_palette("github-dark"),
            gpui::font("Segoe UI"),
            px(16.),
            cx,
        )
    });
    let clicks = Rc::new(Cell::new(0));
    let (_, ref mut cx) = cx.add_window_view(|_, _| ActionsFixture(clicks.clone()));
    cx.run_until_parked();
    let quick = cx.debug_bounds("quick-action").unwrap();
    assert_eq!(quick.size.width, px(24.));
    assert_eq!(quick.size.height, px(24.));
    cx.simulate_click(quick.center(), Default::default());
    assert_eq!(clicks.get(), 1);
    let card = cx.debug_bounds("import-card").unwrap();
    assert!(card.size.height >= px(128.));
    cx.simulate_click(card.center(), Default::default());
    assert_eq!(clicks.get(), 2);
}
