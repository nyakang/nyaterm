use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{AppContext as _, Context, Render, TestAppContext, Window, div};
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInput, NyaInputState, nya_root};

use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};
use nyaterm_ui::dialog::async_form::{AsyncForm, FormSaveCompletion};

struct InputBody(gpui::Entity<NyaInputState>);
impl Render for InputBody {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        NyaInput::new(&self.0)
    }
}

struct Host;
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
    }
}

#[test]
fn async_form_waits_for_save_rejects_duplicates_and_closes_on_success() {
    let root = TestConfigDir::new("nyaterm-async-form");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "async-form");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let host = cx.new(|_| Host);
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
    let input = cx.new(|cx| NyaInputState::new(cx, "draft"));
    let completion = Rc::new(RefCell::new(None::<FormSaveCompletion>));
    let calls = Rc::new(Cell::new(0));
    let valid = Rc::new(Cell::new(false));
    cx.update(|window, cx| {
        let completion = completion.clone();
        let calls = calls.clone();
        let valid = valid.clone();
        AsyncForm {
            title: "Save".into(),
            width: 320.,
            action: "Save".into(),
            cancel: "Cancel".into(),
            content: cx.new(|_| InputBody(input)).into(),
        }
        .open(
            window,
            cx,
            move |done, _| {
                calls.set(calls.get() + 1);
                if !valid.get() {
                    return false;
                }
                *completion.borrow_mut() = Some(done);
                true
            },
            |_| {},
        );
    });
    cx.run_until_parked_with_frame();
    let _observation = cx.update(|_, cx| {
        cx.observe(&app, |_, _| {
            panic!("dialog busy state notified the workspace")
        })
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(calls.get(), 1);
    assert!(completion.borrow().is_none());
    valid.set(true);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("escape");
    for selector in ["nya-dialog-action-button", "nya-dialog-cancel-button"] {
        let button = cx.debug_bounds(selector).expect("mounted footer button");
        cx.simulate_click(button.center(), gpui::Modifiers::default());
    }
    assert_eq!(calls.get(), 2, "pending saves must not be submitted twice");
    cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    let failed = completion.borrow_mut().take().unwrap();
    app.update(cx, |_, cx| failed(false, cx));
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    cx.simulate_keystrokes("enter");
    assert_eq!(calls.get(), 3, "failed saves must allow retry");
    let saved = completion.borrow_mut().take().unwrap();
    app.update(cx, |_, cx| saved(true, cx));
    cx.run_until_parked();
    cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
}

#[test]
fn confirmation_default_focus_selects_the_requested_action_without_changing_cancel() {
    use crate::features::view_widgets::dialogs::ConfirmationOptions;
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};

    let root = TestConfigDir::new("nyaterm-confirmation-focus");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "confirmation-focus");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let host = cx.new(|_| Host);
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let confirmed = Rc::new(Cell::new(0));
    let cancelled = Rc::new(Cell::new(0));
    for focus_action in [false, true] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let confirmed = confirmed.clone();
                let cancelled = cancelled.clone();
                let options = if focus_action {
                    ConfirmationOptions::default_action(true)
                } else {
                    true.into()
                };
                app.open_confirm_dialog_with_cancel(
                    (
                        "Delete?".into(),
                        "Selected file".into(),
                        "Delete".into(),
                        options,
                        move |_, _, _| {
                            confirmed.set(confirmed.get() + 1);
                            true
                        },
                        move |_, _| cancelled.set(cancelled.get() + 1),
                    ),
                    window,
                    cx,
                );
            });
        });
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let key = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: key.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke: key });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(!window.has_active_nya_dialog(cx));
        });
        assert_eq!(cancelled.get(), 1);
        assert_eq!(confirmed.get(), usize::from(focus_action));
    }
}
