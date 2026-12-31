use gpui::{AppContext as _, Context, div, prelude::*};
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaDialogWindowExt as _};

use super::{AutomationPage, DraftAction, DraftEdit};
use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn request_automation_edit(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        if self.commands.macros.recording.is_some() {
            self.commands.macros.status = t!("macro.occupied").into_owned();
            cx.notify();
            return;
        }
        if self
            .commands
            .macros
            .editor
            .as_ref()
            .is_some_and(|editor| editor.document().id == document.id)
        {
            self.open_automation_page(AutomationPage::MacroEditor, cx);
            return;
        }
        if self
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .is_some_and(|editor| editor.document.id == document.id)
        {
            self.open_automation_page(AutomationPage::ScriptEditor, cx);
            return;
        }
        if self
            .commands
            .triggers
            .editor
            .as_ref()
            .is_some_and(|editor| editor.document.id == document.id)
        {
            self.open_automation_page(AutomationPage::TriggerEditor, cx);
            return;
        }
        self.request_automation_draft_action(
            DraftAction::Edit(Box::new(DraftEdit { document, expected })),
            cx,
        );
    }

    pub(in crate::features) fn request_macro_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session.active_id_owned() {
            self.request_automation_draft_action(DraftAction::Record(session), cx);
        } else {
            self.commands.macros.status = t!("macro.noSession").into_owned();
            cx.notify();
        }
    }

    pub(in crate::features) fn request_macro_recording_for_session(
        &mut self,
        session: String,
        cx: &mut Context<Self>,
    ) {
        self.request_automation_draft_action(DraftAction::Record(session), cx);
    }

    fn request_automation_draft_action(&mut self, action: DraftAction, cx: &mut Context<Self>) {
        if self.commands.automation.pending_action.is_some() || self.commands.macros.busy {
            return;
        }
        if !self.commands.macros.editor_is_dirty()
            && !self.script_editor_is_dirty(cx)
            && !self.trigger_editor_is_dirty()
        {
            self.apply_automation_draft_action(action, cx);
            return;
        }
        self.commands.automation.pending_action = Some(action);
        self.commands.automation.action_generation += 1;
        let generation = self.commands.automation.action_generation;
        let page = if self.commands.macros.editor.is_some() {
            AutomationPage::MacroEditor
        } else if self.commands.scripts.ui.editor.is_some() {
            AutomationPage::ScriptEditor
        } else {
            AutomationPage::TriggerEditor
        };
        self.open_automation_page(page, cx);
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            if !app
                .read_with(cx, |app, _| {
                    app.commands.automation.action_generation == generation
                        && app.commands.automation.pending_action.is_some()
                })
                .unwrap_or(false)
            {
                return;
            }
            let handle = app
                .read_with(cx, |app, _| app.commands.automation.window.handle())
                .ok()
                .flatten();
            let Some(handle) = handle else {
                let _ = app.update(cx, |app, _| app.commands.automation.pending_action = None);
                return;
            };
            let _ =
                cx.update_window(handle.into(), |_, window, cx| {
                    if window.has_active_nya_dialog(cx) {
                        let _ =
                            app.update(cx, |app, _| app.commands.automation.pending_action = None);
                        return;
                    }
                    window.open_nya_dialog(cx, move |dialog, _, _| {
                        let save_app = app.clone();
                        let discard_app = app.clone();
                        let cancel_app = app.clone();
                        let close_app = app.clone();
                        dialog
                            .title(t!("automation.unsavedTitle").into_owned())
                            .width(460.)
                            .overlay_closable(false)
                            .content(div().child(t!("automation.unsavedDescription").into_owned()))
                            .footer(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .debug_selector(|| "automation-draft-cancel".into())
                                            .child(
                                                NyaButton::new(
                                                    "automation-draft-cancel",
                                                    t!("common.cancel"),
                                                )
                                                .variant(NyaButtonVariant::Ghost)
                                                .on_click(move |_, window, cx| {
                                                    let _ = cancel_app.update(cx, |app, _| {
                                                        app.commands.automation.pending_action =
                                                            None
                                                    });
                                                    window.close_nya_dialog(cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "automation-draft-discard".into())
                                            .child(
                                                NyaButton::new(
                                                    "automation-draft-discard",
                                                    t!("automation.discardChanges"),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    let action = discard_app
                                                        .update(cx, |app, _| {
                                                            app.commands
                                                                .automation
                                                                .pending_action
                                                                .take()
                                                        })
                                                        .ok()
                                                        .flatten();
                                                    window.close_nya_dialog(cx);
                                                    if let Some(action) = action {
                                                        let _ =
                                                            discard_app.update(cx, |app, cx| {
                                                                app.apply_automation_draft_action(
                                                                    action, cx,
                                                                )
                                                            });
                                                    }
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "automation-draft-save".into())
                                            .child(
                                                NyaButton::new(
                                                    "automation-draft-save",
                                                    t!("automation.saveChanges"),
                                                )
                                                .variant(NyaButtonVariant::Primary)
                                                .on_click(move |_, window, cx| {
                                                    let started = save_app
                                                        .update(cx, |app, cx| {
                                                            app.save_automation_before_replacing(cx)
                                                        })
                                                        .unwrap_or(false);
                                                    if started {
                                                        window.close_nya_dialog(cx);
                                                    }
                                                }),
                                            ),
                                    ),
                            )
                            .on_close(move |_, _, cx| {
                                let _ = close_app.update(cx, |app, _| {
                                    if app.commands.automation.action_generation == generation
                                        && !app.commands.automation.saving_for_action
                                    {
                                        app.commands.automation.pending_action = None;
                                    }
                                });
                            })
                    });
                });
        });
    }

    fn save_automation_before_replacing(&mut self, cx: &mut Context<Self>) -> bool {
        if self.commands.macros.busy {
            return false;
        }
        if self.commands.macros.editor.is_some() {
            if !self.commit_macro_step(cx) {
                return false;
            }
            self.commands.automation.saving_for_action = true;
            self.save_terminal_macro(cx);
        } else if self.commands.scripts.ui.editor.is_some() {
            self.commands.automation.saving_for_action = true;
            self.save_terminal_script(cx);
        } else if self.commands.triggers.editor.is_some() {
            self.commands.automation.saving_for_action = true;
            self.save_terminal_trigger(cx);
        }
        if !self.commands.macros.busy {
            self.commands.automation.saving_for_action = false;
            return false;
        }
        true
    }

    fn apply_automation_draft_action(&mut self, action: DraftAction, cx: &mut Context<Self>) {
        self.commands.macros.editor = None;
        self.commands.scripts.ui.editor = None;
        self.commands.triggers.editor = None;
        self.commands.scripts.ui.generation += 1;
        self.forget_text_inputs("macro.");
        self.forget_text_inputs("script.");
        self.forget_text_inputs("trigger.");
        self.forget_send_command_selects("macro.");
        self.forget_send_command_selects("script.");
        self.forget_send_command_selects("trigger.");
        match action {
            DraftAction::Edit(edit) => {
                let DraftEdit { document, expected } = *edit;
                if document.trigger_document().is_ok() {
                    self.edit_terminal_trigger_now(document, expected, cx);
                } else if document.script_source().is_ok() {
                    self.edit_terminal_script_now(document, expected, cx);
                } else {
                    self.edit_terminal_macro_now(document, expected, cx);
                }
            }
            DraftAction::Record(session) => self.start_macro_recording_now(session, cx),
        }
    }

    pub(in crate::features) fn automation_save_completed(
        &mut self,
        submitted: &TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        if !self.commands.automation.saving_for_action {
            return;
        }
        self.commands.automation.saving_for_action = false;
        let current = self
            .commands
            .macros
            .editor
            .as_ref()
            .map(|editor| &editor.document().id)
            .or_else(|| {
                self.commands
                    .scripts
                    .ui
                    .editor
                    .as_ref()
                    .map(|editor| &editor.document.id)
            })
            .or_else(|| {
                self.commands
                    .triggers
                    .editor
                    .as_ref()
                    .map(|editor| &editor.document.id)
            });
        let action = self.commands.automation.pending_action.take();
        if current == Some(&submitted.id)
            && !self.commands.macros.editor_is_dirty()
            && !self.script_editor_is_dirty(cx)
            && !self.trigger_editor_is_dirty()
            && let Some(action) = action
        {
            self.apply_automation_draft_action(action, cx);
        }
    }

    pub(in crate::features) fn automation_save_failed(&mut self) {
        self.commands.automation.saving_for_action = false;
        self.commands.automation.pending_action = None;
    }
}
