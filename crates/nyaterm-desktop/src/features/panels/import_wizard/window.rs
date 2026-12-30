//! The import wizard's own native window.
//!
//! The wizard needs either table height for a thousand rows, so it runs in the
//! same kind of child window as the connection editor instead of a fixed-size
//! dialog: the user can resize or maximise it, and the tables keep their
//! virtualised height because the body is a `flex_1` region of a real window.

use std::rc::Rc;

use nyaterm_i18n::t;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, Render, Subscription, Window,
    div, prelude::*, px, rgb,
};
use nyaterm_ui::{NyaWindowHandle, nya_root};

use crate::features::{
    NyaTermApp,
    view_widgets::{
        ChildWindowChrome, ChildWindowCloseHandler, ChildWindowSpec, child_window_header,
        child_window_options, child_window_root, focus_child_window_shell_if_idle,
    },
};

pub(in crate::features::panels) struct ImportWizardWindow {
    app: Entity<NyaTermApp>,
    shell_focus: FocusHandle,
    chrome: ChildWindowChrome,
    _app_subscription: Subscription,
}

impl ImportWizardWindow {
    fn new(app: Entity<NyaTermApp>, chrome: ChildWindowChrome, cx: &mut Context<Self>) -> Self {
        let app_subscription = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            shell_focus: cx.focus_handle(),
            chrome,
            _app_subscription: app_subscription,
        }
    }
}

impl Render for ImportWizardWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The wizard can be discarded from the main window (import entry reused,
        // app shutting down), so a window without a wizard closes itself.
        if self.app.read(cx).connection_state.import_wizard().is_none() {
            self.app.update(cx, |app, cx| {
                app.connection_state.clear_import_wizard_window();
                cx.notify();
            });
            window.defer(cx, |window, _| window.remove_window());
            return div().size_full().into_any_element();
        }

        let (palette, font, font_size, title) = self.app.read_with(cx, |app, _| {
            (
                app.theme_palette(),
                app.gpui_ui_font().font(),
                app.settings.summary().ui_font_size.clamp(12, 24) as f32,
                t!("savedConnections.importWizardTitle").to_string(),
            )
        });
        window.set_window_title(&title);

        let content = self
            .app
            .update(cx, |app, cx| app.import_wizard_surface(window, cx));
        let close_app = self.app.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window: &mut Window, cx: &mut App| {
                close_app.update(cx, |app, cx| app.discard_import_wizard(cx));
                window.remove_window();
            });
        let header_close = on_close.clone();
        focus_child_window_shell_if_idle(&self.shell_focus, window, cx);

        child_window_root(&self.shell_focus, true, on_close)
            .relative()
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .font(font)
            .text_size(px(font_size))
            .child(child_window_header(
                palette,
                title,
                None,
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(content),
            )
            .into_any_element()
    }
}

/// Open the wizard window for a wizard that has already claimed the slot.
pub(in crate::features) fn open_import_wizard_window_now(app: Entity<NyaTermApp>, cx: &mut App) {
    if app.read(cx).connection_state.import_wizard().is_none() {
        app.update(cx, |app, cx| {
            app.connection_state.clear_import_wizard_window();
            cx.notify();
        });
        return;
    }

    let title = t!("savedConnections.importWizardTitle").to_string();
    let spec = ChildWindowSpec::modal_editor(title, 1120., 760.).min_size(720., 480.);
    let chrome = spec.chrome();
    let parent = app.read(cx).shell.main_window();
    let options = child_window_options(&spec, parent, cx);
    let view_app = app.clone();
    let result: anyhow::Result<NyaWindowHandle> =
        cx.open_window_sync(options, move |window, cx| {
            if let Some(parent) = parent {
                nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
            }
            let view = cx.new(|cx| ImportWizardWindow::new(view_app, chrome, cx));
            cx.new(|cx| nya_root(view, window, cx))
        });

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.connection_state
                .finish_import_wizard_window_open(handle);
            cx.notify();
        }
        Err(error) => {
            app.connection_state.fail_import_wizard_window_open();
            app.connection_state.finish_import_path_prompt();
            app.shell.set_status(format!(
                "{}: {error}",
                t!("savedConnections.importCancelled")
            ));
            cx.notify();
        }
    });
}
