use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Window,
    div, prelude::FluentBuilder as _, px, rgb,
};
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaInput};
use rust_i18n::t;

use super::WindowLock;

impl Render for WindowLock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.read(cx);
        let palette = app.theme_palette();
        let font = app.gpui_ui_font().font();
        let has_password = app.settings.summary().has_master_password;
        let busy = self.pending.is_some();
        let on_close = cx.listener(|this, _, _, cx| {
            this.status = t!("lockScreen.unlock").to_string();
            cx.notify();
        });
        let header = crate::features::view_widgets::child_window_header(
            palette.lock_screen_chrome_palette(),
            "NyaTerm",
            None,
            nyaterm_ui::child_window::shell::ChildWindowChrome::Window,
            window,
            cx,
            on_close,
        );
        div()
            .id("window-lock")
            .debug_selector(|| "window-lock".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.lock_screen_backdrop()))
            .text_color(rgb(palette.lock_screen_on_backdrop_text()))
            .font(font)
            .key_context(crate::shortcuts::SCREEN_LOCKED_KEY_CONTEXT)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, window, cx| {
                let modifiers = event.keystroke.modifiers;
                if event.keystroke.key == "tab"
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                {
                    if modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter"
                    || (event.keystroke.key == "escape"
                        && !this.app.read(cx).settings.summary().has_master_password)
                {
                    this.submit(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(368.))
                            .max_w_full()
                            .p_6()
                            .rounded_lg()
                            .bg(rgb(palette.lock_screen_card()))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(div().text_lg().child(t!("lockScreen.title").to_string()))
                            .when(has_password, |view| {
                                view.child(
                                    div().w_full().h(px(44.)).child(NyaInput::new(&self.input)),
                                )
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(palette.lock_screen_danger()))
                                    .child(if has_password {
                                        self.status.clone()
                                    } else {
                                        t!("settings.masterPasswordRequired").to_string()
                                    }),
                            )
                            .child(
                                NyaButton::new("window-unlock", t!("lockScreen.unlock"))
                                    .variant(NyaButtonVariant::Primary)
                                    .full_width()
                                    .height(px(44.))
                                    .disabled(busy)
                                    .loading(busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
