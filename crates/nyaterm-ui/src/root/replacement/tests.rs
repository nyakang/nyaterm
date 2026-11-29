use std::{cell::Cell, rc::Rc};

use super::{RootReplacement, install};
use crate::{NyaDialogWindowExt as _, NyaInput, NyaInputState, nya_root};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

struct Content {
    input: Entity<NyaInputState>,
    renders: Rc<Cell<usize>>,
}
impl Render for Content {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .size_full()
            .debug_selector(|| "private-content".into())
            .child(
                div()
                    .w(px(300.))
                    .h(px(40.))
                    .child(NyaInput::new(&self.input)),
            )
    }
}
struct Guard {
    active: bool,
    focus: FocusHandle,
}
impl RootReplacement for Guard {
    fn active(&self, _: &App) -> bool {
        self.active
    }
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active {
            window.focus(&self.focus, cx);
        }
    }
}
impl Render for Guard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .debug_selector(|| "replacement".into())
    }
}
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

#[gpui::test]
fn replacement_unmounts_content_and_dialogs_without_discarding_the_editor(cx: &mut TestAppContext) {
    cx.update(crate::init_components);
    let renders = Rc::new(Cell::new(0));
    let count = renders.clone();
    let input = cx.new(|cx| NyaInputState::new(cx, "private draft"));
    let content_input = input.clone();
    let guard = cx.new(|cx| Guard {
        active: false,
        focus: cx.focus_handle(),
    });
    let root_guard = guard.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(|_| Content {
            input: content_input,
            renders: count,
        });
        let root = nya_root(content, window, cx);
        install(&root, root_guard, cx);
        root
    });
    draw(cx);
    assert!(cx.debug_bounds("private-content").is_some());
    cx.update(|window, cx| {
        use gpui_kit::component::{WindowExt as _, notification::Notification};
        window.push_notification(
            Notification::new()
                .message("private notification")
                .bg(gpui::rgb(0x1379ab))
                .autohide(false),
            cx,
        );
        window.focus(&input.read(cx).component_focus_handle(cx), cx);
        window.open_nya_dialog(cx, |dialog, _, _| {
            dialog.title("Private").content(
                div()
                    .debug_selector(|| "private-dialog".into())
                    .child("Sensitive"),
            )
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("private-dialog").is_some());
    guard.update(cx, |guard, cx| {
        guard.active = true;
        cx.notify();
    });
    draw(cx);
    let before = renders.get();
    assert!(cx.debug_bounds("replacement").is_some());
    assert!(cx.debug_bounds("private-content").is_none());
    assert!(cx.debug_bounds("private-dialog").is_none());
    cx.update(|window, _| {
        assert!(
            !window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == gpui::rgb(0x1379ab).into())
        )
    });
    cx.simulate_keystrokes("tab ctrl-a backspace ctrl-v");
    draw(cx);
    assert_eq!(renders.get(), before, "hidden content must not render");
    cx.update(|window, cx| {
        assert_eq!(input.read(cx).value(cx), "private draft");
        let late =
            window.open_tracked_nya_dialog(cx, |_, _, _| panic!("locked dialog must not build"));
        assert!(!late.is_active());
        window.close_all_nya_dialogs(cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("private-dialog").is_none(),
        "exit animations are hidden too"
    );
    guard.update(cx, |guard, cx| {
        guard.active = false;
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("private-content").is_some());
    cx.update(|_, cx| assert_eq!(input.read(cx).value(cx), "private draft"));
}

#[gpui::test]
fn initially_active_replacement_never_renders_the_original_view(cx: &mut TestAppContext) {
    cx.update(crate::init_components);
    let renders = Rc::new(Cell::new(0));
    let count = renders.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let input = cx.new(|cx| NyaInputState::new(cx, "secret"));
        let content = cx.new(|_| Content {
            input,
            renders: count,
        });
        let guard = cx.new(|cx| Guard {
            active: true,
            focus: cx.focus_handle(),
        });
        let root = nya_root(content, window, cx);
        install(&root, guard, cx);
        root
    });
    draw(cx);
    assert_eq!(renders.get(), 0);
    assert!(cx.debug_bounds("replacement").is_some());
}
