//! A save dialog with a per-mount footer and a one-shot completion.
use std::rc::Rc;

use gpui::{AnyView, App, AppContext as _, Context, IntoElement, Render, Window};

use super::{NyaDialogFooter, NyaDialogHandle, NyaDialogWindowExt as _};

pub type FormSaveCompletion = Box<dyn FnOnce(bool, &mut App)>;

pub struct AsyncForm {
    pub title: String,
    pub width: f32,
    pub action: String,
    pub cancel: String,
    pub content: AnyView,
}

struct SaveFooter {
    action: String,
    cancel: String,
    dialog: Option<NyaDialogHandle>,
    pending: bool,
    generation: u64,
}

impl Render for SaveFooter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        NyaDialogFooter::new(self.cancel.clone(), self.action.clone())
            .disabled(self.pending)
            .action_disabled(self.pending)
            .loading(self.pending)
    }
}

impl AsyncForm {
    /// Returning false rejects this attempt immediately. Successful saves may
    /// close only the same dialog, and only while it is still on top.
    pub fn open(
        self,
        window: &mut Window,
        cx: &mut App,
        submit: impl Fn(FormSaveCompletion, &mut App) -> bool + 'static,
        cancel: impl Fn(&mut App) + 'static,
    ) -> NyaDialogHandle {
        let footer = cx.new(|_| SaveFooter {
            action: self.action.clone(),
            cancel: self.cancel.clone(),
            dialog: None,
            pending: false,
            generation: 0,
        });
        let buttons = footer.clone();
        let submit = Rc::new(submit);
        let cancel = Rc::new(cancel);
        let handle = window.open_tracked_nya_dialog(cx, move |dialog, _, _| {
            let submit = submit.clone();
            let cancel = cancel.clone();
            let save_footer = buttons.clone();
            let cancel_footer = buttons.clone();
            dialog
                .title(self.title.clone())
                .width(self.width)
                .close_button(false)
                .confirm_with_footer(
                    NyaDialogFooter::new(self.cancel.clone(), self.action.clone()),
                    buttons.clone(),
                )
                .content(self.content.clone())
                .on_ok(move |_, window, cx| {
                    if save_footer.read(cx).pending {
                        return false;
                    }
                    let generation = save_footer.update(cx, |footer, cx| {
                        footer.generation += 1;
                        footer.pending = true;
                        cx.notify();
                        footer.generation
                    });
                    let weak = save_footer.downgrade();
                    let origin = window.window_handle();
                    let done: FormSaveCompletion = Box::new(move |saved, cx| {
                        // Closing may call back into the submitter. Release its borrow first.
                        cx.defer(move |cx| {
                            let _ = origin.update(cx, |_, window, cx| {
                                let close = weak.update(cx, |footer, cx| {
                                    if !footer.pending || footer.generation != generation {
                                        return false;
                                    }
                                    footer.pending = false;
                                    cx.notify();
                                    saved
                                        && footer
                                            .dialog
                                            .as_ref()
                                            .is_some_and(|id| id.is_top(window, cx))
                                });
                                if matches!(close, Ok(true)) {
                                    window.close_nya_dialog(cx);
                                }
                            });
                        });
                    });
                    if !submit(done, cx) {
                        save_footer.update(cx, |footer, cx| {
                            footer.pending = false;
                            cx.notify();
                        });
                    }
                    false
                })
                .on_cancel(move |_, _, cx| {
                    if cancel_footer.read(cx).pending {
                        return false;
                    }
                    cancel(cx);
                    true
                })
        });
        footer.update(cx, |footer, _| footer.dialog = Some(handle.clone()));
        handle
    }
}
