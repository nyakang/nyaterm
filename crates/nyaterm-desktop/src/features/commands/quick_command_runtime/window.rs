use crate::features::{
    NyaTermApp,
    local_form::{FormPanel, FormWindow},
    panels::quick_command_editor_overlay::QuickCommandEditorPanel,
    view_widgets::ChildWindowSpec,
};
use crate::models::QuickCommandEditorState;
use gpui::{Context, Window};
use nyaterm_ui::activate_child_window;

impl NyaTermApp {
    pub(super) fn show_quick_editor(
        &mut self,
        draft: QuickCommandEditorState,
        status: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.commands.quick_editor() {
            if let Some(handle) = self.commands.quick_editor_window() {
                activate_child_window(
                    &cx.entity(),
                    handle,
                    |app: &mut NyaTermApp| Some(app.commands.quick_editor_window_slot()),
                    cx,
                );
            } else if self.commands.quick_editor_is_inline() {
                let focus = panel.read(cx).state.quick_editor_focus().clone();
                if !focus.contains_focused(window, cx) {
                    window.focus(&focus, cx);
                }
            }
            return;
        }

        let panel = self.start_quick_editor(draft, true, cx);
        self.commands.request_quick_editor_window();
        self.shell.set_status(status.to_owned());
        cx.notify();
        let owner = cx.entity();
        cx.defer(move |cx| {
            let commands = &owner.read(cx).commands;
            if commands.quick_editor() != Some(&panel) || !commands.quick_editor_window_is_pending()
            {
                return;
            }
            let spec = ChildWindowSpec::modal_editor(panel.read(cx).title(), 540., 720.)
                .min_size(420., 560.);
            let result = FormWindow::open(
                &owner,
                panel.clone(),
                spec,
                QuickCommandEditorPanel::close,
                cx,
            );
            owner.update(cx, |app, cx| {
                if app.commands.quick_editor() != Some(&panel) {
                    return;
                }
                match result {
                    Ok(handle) => app.commands.finish_quick_editor_window_open(Some(handle)),
                    Err(error) => {
                        app.commands.finish_quick_editor_window_open(None);
                        app.shell
                            .set_status(format!("failed to open quick command window: {error}"));
                        panel.update(cx, |panel, cx| {
                            panel.native = false;
                            cx.notify();
                        });
                        if let Some(parent) = app.shell.main_window() {
                            let focus = panel.read(cx).state.quick_editor_focus().clone();
                            cx.defer(move |cx| {
                                let _ = parent.update(cx, |_, window, cx| window.focus(&focus, cx));
                            });
                        }
                    }
                }
                cx.notify();
            });
        });
    }
}
