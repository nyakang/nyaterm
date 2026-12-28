use gpui::{AppContext as _, Context, Window};
use nyaterm_ui::{NyaDialogWindowExt as _, activate_child_window};

use super::{AutomationPage, InputPresentation, MacroPromptIdentity, window::open_window};
use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn open_automation_page(
        &mut self,
        page: AutomationPage,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            page,
            AutomationPage::MacroVariables | AutomationPage::ScriptBindings
        ) && self.commands.automation.page != page
        {
            self.commands.automation.return_page = self.commands.automation.page;
        }
        self.commands.automation.page = page;
        self.open_automation_window(cx);
    }

    pub(in crate::features) fn show_automation_library(&mut self, cx: &mut Context<Self>) {
        self.open_automation_page(AutomationPage::Library, cx);
    }

    pub(in crate::features) fn open_automation_window(&mut self, cx: &mut Context<Self>) {
        if self.security.screen_locked() || self.shell.main_window().is_none() {
            return;
        }
        self.commands.automation.failed_prompt = None;
        if let Some(handle) = self.commands.automation.window.handle() {
            activate_child_window(
                &cx.entity(),
                handle,
                |app: &mut NyaTermApp| Some(&mut app.commands.automation.window),
                cx,
            );
            cx.notify();
            return;
        }
        if self.modal_child_window_is_open_or_pending()
            || !self.commands.automation.window.begin_open()
        {
            return;
        }
        let app = cx.entity();
        cx.defer(move |cx| {
            if !app.read(cx).commands.automation.window.is_pending() {
                return;
            }
            if let Some(parent) = app.read(cx).shell.main_window() {
                let mut blocked = false;
                let _ = cx.update_window(parent.into(), |_, window, cx| {
                    blocked = window.has_active_nya_dialog(cx);
                    let focus = window.focused(cx);
                    app.update(cx, |app, _| app.commands.automation.restore_focus = focus);
                });
                if blocked {
                    app.update(cx, |app, cx| {
                        app.commands.automation.window.cancel_open();
                        if let Some(input) = app.commands.automation.input.take() {
                            app.commands.automation.page =
                                input.return_page.unwrap_or(AutomationPage::Library);
                        }
                        cx.notify();
                    });
                    return;
                }
            }
            open_window(app, cx);
        });
        cx.notify();
    }

    /// Hide the native window, keeping document drafts but cancelling unsubmitted starts.
    pub(in crate::features) fn close_automation_window(&mut self, cx: &mut Context<Self>) {
        self.finish_automation_window_close(true, cx);
    }

    pub(super) fn finish_automation_window_close(
        &mut self,
        remove_native: bool,
        cx: &mut Context<Self>,
    ) {
        let handle = self
            .commands
            .automation
            .window
            .handle()
            .filter(|_| remove_native);
        self.commands.automation.window.clear();
        self.unmount_script_editor(cx);
        self.commands.automation.pending_action = None;
        self.commands.automation.saving_for_action = false;
        if let Some(input) = self.commands.automation.input.take() {
            self.commands.automation.page = input.return_page.unwrap_or(AutomationPage::Library);
            if self.macro_prompt_identity().as_ref() == Some(&input.identity) {
                self.stop_macro_run(cx);
            }
        }
        self.commands.macros.pending_run = None;
        self.commands.macros.pending_target = None;
        self.commands.macros.variables.clear();
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.generation += 1;
        self.commands.scripts.ui.busy = false;
        if matches!(
            self.commands.automation.page,
            AutomationPage::MacroVariables | AutomationPage::ScriptBindings
        ) {
            self.commands.automation.page = self.commands.automation.return_page;
        } else if self.commands.automation.page == AutomationPage::MacroInput {
            self.commands.automation.page = AutomationPage::Library;
        }
        for prefix in ["macro.", "script.", "trigger."] {
            self.forget_text_inputs(prefix);
            self.forget_send_command_selects(prefix);
        }
        let restore = self.commands.automation.restore_focus.take();
        let parent = self.shell.main_window();
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            if let Some(handle) = handle {
                let _ = cx.update_window(handle.into(), |_, window, _| window.remove_window());
            }
            if let Some(parent) = parent {
                let _ = cx.update_window(parent.into(), |_, window, cx| {
                    let has_replacement = app
                        .read_with(cx, |app, _| {
                            app.modal_child_window_is_open_or_pending()
                                || app.security.screen_locked()
                        })
                        .unwrap_or(true);
                    if has_replacement {
                        return;
                    }
                    window.activate_window();
                    if let Some(focus) = restore {
                        window.focus(&focus, cx);
                    } else {
                        let _ = app
                            .update(cx, |app, cx| app.focus_active_workspace_surface(window, cx));
                    }
                });
            }
        });
        cx.notify();
    }

    pub(in crate::features) fn cancel_automation_prompt(&mut self, cx: &mut Context<Self>) {
        if self.commands.automation.page == AutomationPage::MacroInput
            && let Some(identity) = self.macro_prompt_identity()
        {
            self.cancel_macro_input(identity, cx);
            return;
        }
        self.commands.macros.pending_run = None;
        self.commands.macros.pending_target = None;
        self.commands.macros.variables.clear();
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.generation += 1;
        self.commands.scripts.ui.busy = false;
        self.forget_text_inputs("macro.variable.");
        self.forget_text_inputs("script.concurrency");
        self.forget_send_command_selects("script.binding.");
        self.commands.automation.page = self.commands.automation.return_page;
        cx.notify();
    }

    pub(in crate::features) fn submit_macro_input(
        &mut self,
        identity: MacroPromptIdentity,
        cx: &mut Context<Self>,
    ) {
        if self.macro_prompt_identity().as_ref() == Some(&identity)
            && self
                .commands
                .automation
                .input
                .as_ref()
                .is_some_and(|input| input.identity == identity)
        {
            self.commands.macros.input_ready = true;
            cx.notify();
        }
    }

    pub(in crate::features) fn cancel_macro_input(
        &mut self,
        identity: MacroPromptIdentity,
        cx: &mut Context<Self>,
    ) {
        if self.macro_prompt_identity().as_ref() != Some(&identity) {
            return;
        }
        self.stop_macro_run(cx);
        self.reconcile_automation_input(cx);
    }

    pub(in crate::features) fn reconcile_automation_input(&mut self, cx: &mut Context<Self>) {
        let identity = self.macro_prompt_identity();
        if self
            .commands
            .automation
            .input
            .as_ref()
            .is_some_and(|shown| Some(&shown.identity) != identity.as_ref())
        {
            let shown = self.commands.automation.input.take().unwrap();
            self.forget_text_inputs("macro.input");
            if let Some(page) = shown.return_page {
                self.commands.automation.page = page;
            } else {
                self.close_automation_window(cx);
            }
            cx.notify();
        }
        let Some(identity) = identity else {
            self.commands.automation.failed_prompt = None;
            return;
        };
        if self.commands.automation.input.is_some()
            || self.commands.automation.failed_prompt.as_ref() == Some(&identity)
            || (!self.commands.automation.window.is_open_or_pending()
                && self.modal_child_window_is_open_or_pending())
        {
            return;
        }
        // Inspect component dialogs outside the app borrow before switching an editor page.
        let owner = self
            .commands
            .automation
            .window
            .handle()
            .or(self.shell.main_window());
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let show = |window: &mut Window, cx: &mut gpui::App| {
                if window.has_active_nya_dialog(cx) {
                    return;
                }
                let _ = app.update(cx, |app, cx| {
                    if app.commands.automation.input.is_some()
                        || app.macro_prompt_identity().as_ref() != Some(&identity)
                        || app.security.screen_locked()
                    {
                        return;
                    }
                    let return_page = app
                        .commands
                        .automation
                        .window
                        .is_open_or_pending()
                        .then_some(app.commands.automation.page);
                    app.commands.automation.input = Some(InputPresentation {
                        identity,
                        return_page,
                    });
                    app.open_automation_page(AutomationPage::MacroInput, cx);
                    if !app.commands.automation.window.is_open_or_pending() {
                        app.commands.automation.input = None;
                        app.commands.automation.page =
                            return_page.unwrap_or(AutomationPage::Library);
                    }
                });
            };
            if let Some(owner) = owner {
                let _ = cx.update_window(owner.into(), |_, window, cx| show(window, cx));
            }
        });
    }
}
