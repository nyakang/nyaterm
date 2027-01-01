use std::{cell::Cell, rc::Rc};

use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent,
    Keystroke, Modifiers, ParentElement as _, Render, TestAppContext, Window, div, px, size,
};

use crate::dialog::confirmation::{ConfirmationBody, ConfirmationItem};
use crate::dialog::{NyaDialogFooter, NyaDialogWindowExt as _};
use crate::root::{init_components, nya_root};
use crate::{NyaButton, NyaInput, NyaInputState};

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
        init_components(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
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
        ("cancel-space", 3, 2),
        ("confirm-space", 3, 3),
        ("default-action-enter", 3, 4),
    ] {
        let confirms = confirmed.clone();
        let cancels = cancelled.clone();
        cx.update(|window, cx| {
            window.open_nya_dialog(cx, move |dialog, _, _| {
                let confirms = confirms.clone();
                let cancels = cancels.clone();
                let mut footer = NyaDialogFooter::new("Cancel", "Delete file").danger();
                if activation == "default-action-enter" {
                    footer = footer.focus_action();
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
        if activation.ends_with("enter") || activation.ends_with("space") {
            if matches!(activation, "confirm-enter" | "confirm-space") {
                cx.simulate_keystrokes("tab");
            }
            let key = if activation.ends_with("space") {
                "space"
            } else {
                "enter"
            };
            let keystroke = Keystroke::parse(key).unwrap();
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

fn draw(cx: &mut gpui::VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

fn press(cx: &mut gpui::VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

#[gpui::test]
fn form_enter_submits_from_input_but_cancels_from_cancel_button(cx: &mut TestAppContext) {
    cx.update(|cx| {
        init_components(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    let submitted = Rc::new(Cell::new(0));
    let cancelled = Rc::new(Cell::new(0));
    let input = cx.new(|cx| NyaInputState::new(cx, "new-file.txt"));
    cx.update(|window, cx| {
        let input = input.clone();
        let submitted = submitted.clone();
        let cancelled = cancelled.clone();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let submitted = submitted.clone();
            let cancelled = cancelled.clone();
            dialog
                .title("Create file")
                .content(NyaInput::new(&input))
                .confirm(NyaDialogFooter::new("Cancel", "Create"))
                .on_ok(move |_, _, _| {
                    submitted.set(submitted.get() + 1);
                    false
                })
                .on_cancel(move |_, _, _| {
                    cancelled.set(cancelled.get() + 1);
                    true
                })
        });
    });
    draw(cx);
    cx.update(|window, cx| assert!(input.read(cx).component_focus_handle(cx).is_focused(window)));
    press(cx, "enter");
    assert_eq!(submitted.get(), 1);
    cx.simulate_keystrokes("tab");
    draw(cx);
    press(cx, "enter");
    assert_eq!(submitted.get(), 1, "Cancel must not submit a valid form");
    assert_eq!(cancelled.get(), 1);
}

#[gpui::test]
fn custom_buttons_own_activation_inside_dialogs_and_parent_enter_handlers(cx: &mut TestAppContext) {
    cx.update(|cx| {
        init_components(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    let clicks = Rc::new(Cell::new(0));
    let parent_enters = Rc::new(Cell::new(0));
    let confirmations = Rc::new(Cell::new(0));
    let disabled = Rc::new(Cell::new(false));
    let loading = Rc::new(Cell::new(false));
    cx.update(|window, cx| {
        let clicks = clicks.clone();
        let parent_enters = parent_enters.clone();
        let confirmations = confirmations.clone();
        let disabled = disabled.clone();
        let loading = loading.clone();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let clicks = clicks.clone();
            let parent_enters = parent_enters.clone();
            let confirmations = confirmations.clone();
            dialog
                .title("Custom actions")
                .content(
                    div()
                        .on_key_down(move |event, _, _| {
                            if event.keystroke.key == "enter" {
                                parent_enters.set(parent_enters.get() + 1);
                            }
                        })
                        .child(
                            NyaButton::new("custom-action", "Save")
                                .disabled(disabled.get())
                                .loading(loading.get())
                                .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                        ),
                )
                .on_ok(move |_, _, _| {
                    confirmations.set(confirmations.get() + 1);
                    true
                })
        });
    });
    draw(cx);
    press(cx, "enter");
    press(cx, "space");
    assert_eq!(
        clicks.get(),
        2,
        "each key must activate the focused button exactly once"
    );
    assert_eq!(confirmations.get(), 0);
    assert_eq!(parent_enters.get(), 0);
    disabled.set(true);
    draw(cx);
    press(cx, "enter");
    press(cx, "space");
    assert_eq!(clicks.get(), 2);
    disabled.set(false);
    loading.set(true);
    draw(cx);
    press(cx, "enter");
    press(cx, "space");
    assert_eq!(clicks.get(), 2);
    assert_eq!(confirmations.get(), 0);
    assert_eq!(parent_enters.get(), 0);
    loading.set(false);
    draw(cx);
    press(cx, "enter");
    assert_eq!(clicks.get(), 3);
    cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
}

#[gpui::test]
fn default_action_focus_is_once_per_mount_and_ignores_an_opening_key_release(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        init_components(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    let confirmations = Rc::new(Cell::new(0));
    let cancellations = Rc::new(Cell::new(0));
    let keystroke = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.update(|window, cx| {
        let confirmations = confirmations.clone();
        let cancellations = cancellations.clone();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let confirmations = confirmations.clone();
            let cancellations = cancellations.clone();
            dialog
                .title("Delete?")
                .confirm(
                    NyaDialogFooter::new("Cancel", "Delete")
                        .danger()
                        .focus_action(),
                )
                .on_ok(move |_, _, _| {
                    confirmations.set(confirmations.get() + 1);
                    false
                })
                .on_cancel(move |_, _, _| {
                    cancellations.set(cancellations.get() + 1);
                    true
                })
        });
    });
    draw(cx);
    cx.simulate_event(KeyUpEvent { keystroke });
    assert_eq!(confirmations.get(), 0);
    press(cx, "enter");
    assert_eq!(confirmations.get(), 1);
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    press(cx, "enter");
    assert_eq!(
        confirmations.get(),
        1,
        "redrawing must not steal focus back from Cancel"
    );
    assert_eq!(cancellations.get(), 1);
}

#[gpui::test]
fn late_save_cannot_close_a_replacement_dialog(cx: &mut TestAppContext) {
    use super::async_form::{AsyncForm, FormSaveCompletion};
    use std::cell::RefCell;

    cx.update(|cx| {
        init_components(cx);
        cx.set_reduce_motion(true);
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    let done = Rc::new(RefCell::new(None::<FormSaveCompletion>));
    cx.update(|window, cx| {
        let done = done.clone();
        AsyncForm {
            title: "First".into(),
            width: 300.,
            action: "Save".into(),
            cancel: "Cancel".into(),
            content: cx.new(|_| Host).into(),
        }
        .open(
            window,
            cx,
            move |completion, _| {
                assert!(done.borrow_mut().replace(completion).is_none());
                true
            },
            |_| panic!("pending form cancelled"),
        );
    });
    draw(cx);
    let button = cx.debug_bounds("nya-dialog-action-button").unwrap();
    cx.simulate_click(button.center(), gpui::Modifiers::default());
    assert!(done.borrow().is_some());
    press(cx, "enter");
    press(cx, "escape");
    let replacement = cx.update(|window, cx| {
        window.close_nya_dialog(cx);
        window.open_tracked_nya_dialog(cx, |dialog, _, _| dialog.title("Second"))
    });
    cx.update(|_, cx| done.borrow_mut().take().unwrap()(true, cx));
    draw(cx);
    cx.update(|window, cx| assert!(replacement.is_top(window, cx)));
}
