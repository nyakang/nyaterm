use std::{cell::Cell, rc::Rc};

use gpui::{
    AppContext as _, Context, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Render,
    TestAppContext, Window, div, px, size,
};

use crate::dialog::confirmation::{ConfirmationBody, ConfirmationItem};
use crate::dialog::{NyaDialogFooter, NyaDialogWindowExt as _};
use crate::root::nya_root;

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn confirmation_actions_fit_their_labels_and_keep_cancel_keyboard_activation(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let confirmed = Rc::new(Cell::new(0));
    let cancelled = Rc::new(Cell::new(0));

    for (activation, expected_cancelled, expected_confirmed) in [
        ("cancel-enter", 1, 0),
        ("confirm-click", 1, 1),
        ("confirm-enter", 1, 2),
        ("escape", 2, 2),
        ("form-enter", 2, 3),
    ] {
        let confirms = confirmed.clone();
        let cancels = cancelled.clone();
        cx.update(|window, cx| {
            window.open_nya_dialog(cx, move |dialog, _, _| {
                let confirms = confirms.clone();
                let cancels = cancels.clone();
                let mut footer = NyaDialogFooter::new("Cancel", "Delete file").danger();
                if activation != "form-enter" {
                    footer = footer.cancel_on_enter();
                }
                dialog
                    .title("Delete file?")
                    .width(480.)
                    .padding(24.)
                    .content(
                        ConfirmationBody::new("This cannot be undone.").item(
                            ConfirmationItem::new("ubuntu-22.04.5-live-server-amd64.iso")
                                .detail("Location", "/root/"),
                        ),
                    )
                    .confirm(footer)
                    .on_ok(move |_, _, _| {
                        confirms.set(confirms.get() + 1);
                        true
                    })
                    .on_cancel(move |_, _, _| {
                        cancels.set(cancels.get() + 1);
                        true
                    })
            });
        });
        cx.run_until_parked();
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        let surface = cx.debug_bounds("dialog-0").unwrap();
        let cancel = cx.debug_bounds("nya-dialog-cancel-button").unwrap();
        let action = cx.debug_bounds("nya-dialog-action-button").unwrap();
        assert!(cancel.size.width >= px(80.) && cancel.size.width < px(150.));
        assert!(action.size.width >= px(80.) && action.size.width < px(150.));
        assert!(cancel.origin.x > surface.center().x);
        assert!(cancel.right() < action.origin.x);
        assert!(action.right() <= surface.right() - px(24.));
        if activation.ends_with("enter") {
            if activation == "confirm-enter" {
                cx.simulate_keystrokes("tab");
            }
            let keystroke = Keystroke::parse("enter").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke });
        } else if activation == "confirm-click" {
            cx.simulate_click(action.center(), Modifiers::default());
        } else {
            cx.simulate_keystrokes("escape");
        }
        assert_eq!(cancelled.get(), expected_cancelled, "{activation}");
        assert_eq!(confirmed.get(), expected_confirmed, "{activation}");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(!window.has_active_nya_dialog(cx));
        });
    }
}
