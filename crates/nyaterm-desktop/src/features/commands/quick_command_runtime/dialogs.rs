use nyaterm_i18n::t;

use gpui::{Context, ParentElement as _, Window, div};

use nyaterm_store::StoreDomain;
use nyaterm_ui::{NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt};

use crate::features::NyaTermApp;
use crate::models::{
    QuickCommandCategoryDeleteState, QuickCommandDetailsState, QuickCommandEditorState,
};

impl NyaTermApp {
    pub(in crate::features) fn open_new_quick_command_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let category = self.commands.quick_command_creation_category();
        self.open_new_quick_command_editor_in_category(category, window, cx);
    }

    pub(in crate::features) fn open_quick_command_editor_with_command(
        &mut self,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_quick_editor(
            QuickCommandEditorState::from_terminal_selection(command),
            "quick command editor opened from selection",
            window,
            cx,
        );
    }

    pub(in crate::features) fn open_new_quick_command_editor_in_category(
        &mut self,
        category_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = QuickCommandEditorState::blank_in_category(
            category_id,
            self.commands.quick_command_categories(),
        );
        self.show_quick_editor(editor, "quick command editor opened", window, cx);
    }

    pub(in crate::features) fn open_edit_quick_command_editor(
        &mut self,
        command_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = self
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.id == command_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command is no longer available".to_string());
            cx.notify();
            return;
        };
        self.show_quick_editor(
            QuickCommandEditorState::from_command(command),
            "quick command editor opened",
            window,
            cx,
        );
    }

    pub(in crate::features) fn close_quick_command_editor(&mut self, cx: &mut Context<Self>) {
        let handle = self.commands.quick_editor_window();
        if let Some(panel) = self.commands.quick_editor() {
            panel.update(cx, |panel, cx| panel.form.discard(cx));
        }
        self.commands.close_quick_editor();
        if let Some(handle) = handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        self.shell
            .set_status("quick command editor closed".to_string());
        cx.notify();
    }

    pub(in crate::features) fn open_quick_command_details(
        &mut self,
        command_id: String,
        x: gpui::Pixels,
        y: gpui::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = self
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.id == command_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command is no longer available".to_string());
            cx.notify();
            return;
        };
        self.commands
            .request_quick_details(QuickCommandDetailsState { command, x, y });
        self.shell
            .set_status("quick command details opened".to_string());
        window.focus(self.commands.quick_details_focus(), cx);
        cx.notify();
    }

    /// Copy a command verbatim, as the copy button on Tauri's details card does.
    pub(in crate::features) fn copy_quick_command_text(
        &mut self,
        command: String,
        cx: &mut Context<Self>,
    ) {
        if command.trim().is_empty() {
            self.shell
                .set_status("quick command has no text to copy".to_string());
            self.copy_text_with_feedback("copy-quick-command", String::new(), cx);
        } else {
            self.copy_text_with_feedback("copy-quick-command", command, cx);
            self.shell
                .set_status("quick command copied to clipboard".to_string());
        }
        cx.notify();
    }

    pub(in crate::features) fn close_quick_command_details(&mut self, cx: &mut Context<Self>) {
        self.commands.clear_quick_details();
        self.shell
            .set_status("quick command details closed".to_string());
        cx.notify();
    }

    pub(in crate::features) fn open_clear_quick_commands_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commands.can_clear_quick_commands() {
            return;
        }
        self.close_quick_command_toolbar_popovers();
        self.open_confirm_dialog(
            (
                t!("quickCommands.clearAllTitle").to_string(),
                t!(
                    "quickCommands.clearAllConfirm",
                    commands = self.commands.quick_commands().len(),
                    categories = self.commands.quick_command_categories().len()
                )
                .to_string(),
                t!("quickCommands.clearAll").to_string(),
                true,
                |app, _, cx| {
                    if app.commands.can_clear_quick_commands() {
                        app.confirm_clear_quick_commands(cx);
                    }
                    true
                },
            ),
            window,
            cx,
        );
    }

    fn confirm_clear_quick_commands(&mut self, cx: &mut Context<Self>) {
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, |store| {
                // Saving the empty catalog also detaches macros from removed categories.
                store.save_quick_commands(Default::default())
            }),
            |this, event, cx| {
                let (message, success) = match event.outcome {
                    Ok(()) => {
                        this.commands.reset_cleared_quick_command_state();
                        this.reset_text_input("quick-command.search", "", cx);
                        this.replace_quick_command_catalog(Vec::new(), Vec::new(), cx);
                        (t!("quickCommands.clearAllSuccess").to_string(), true)
                    }
                    Err(error) => (
                        t!("quickCommands.clearAllFailed", error = error).to_string(),
                        false,
                    ),
                };
                this.shell.set_status(message.clone());
                this.settings.update_store_status(message, success);
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn open_delete_quick_command_confirm(
        &mut self,
        command_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = self
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.id == command_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command is no longer available".to_string());
            cx.notify();
            return;
        };
        self.shell
            .set_status("quick command delete confirmation opened".to_string());
        let title = t!("quickCommands.delete").to_string();
        let message = t!("quickCommands.deleteConfirm", name = command.label).to_string();
        let cancel_label = t!("common.cancel").to_string();
        let delete_label = t!("common.delete").to_string();
        let app = cx.weak_entity();
        let command_id = command.id.clone();
        let command_label = command.label.clone();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let confirm_app = app.clone();
            let command_id = command_id.clone();
            let command_label = command_label.clone();
            NyaConfirmDialog::new(
                dialog.title(title.clone()).width(384.),
                NyaDialogFooter::new(cancel_label.clone(), delete_label.clone()).danger(),
            )
            .content(div().child(message.clone()))
            .on_confirm(move |_, _, cx| {
                confirm_app
                    .update(cx, |app, cx| {
                        app.confirm_delete_quick_command(
                            command_id.clone(),
                            command_label.clone(),
                            cx,
                        )
                    })
                    .is_ok()
            })
            .on_cancel(|_, _, _| true)
            .into_dialog()
        });
        cx.notify();
    }

    fn confirm_delete_quick_command(
        &mut self,
        command_id: String,
        command_label: String,
        cx: &mut Context<Self>,
    ) {
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                let mut config = store.load_quick_commands()?;
                let before = config.commands.len();
                config.commands.retain(|command| command.id != command_id);
                let deleted = config.commands.len() != before;
                store.save_quick_commands(config.clone())?;
                Ok((config, deleted))
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok((config, deleted)) => {
                        this.replace_quick_command_catalog(config.commands, config.categories, cx);
                        this.settings.update_store_status(
                            if deleted {
                                format!("quick command '{command_label}' deleted")
                            } else {
                                format!("quick command '{command_label}' was already deleted")
                            },
                            deleted,
                        );
                    }
                    Err(error) => this.settings.update_store_status(
                        format!("quick command delete failed: {error}"),
                        false,
                    ),
                }
                this.shell
                    .set_status(this.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn open_delete_quick_command_category_confirm(
        &mut self,
        category_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(category) = self
            .commands
            .quick_command_categories()
            .iter()
            .find(|category| category.id == category_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command category is no longer available".to_string());
            cx.notify();
            return;
        };
        let command_count = self
            .commands
            .quick_commands()
            .iter()
            .filter(|command| command.category_id.as_deref() == Some(category.id.as_str()))
            .count();
        let category_name = category.name.clone();
        self.commands
            .request_quick_category_delete(QuickCommandCategoryDeleteState {
                id: category.id,
                name: category_name.clone(),
            });
        self.shell
            .set_status("quick command category delete confirmation opened".to_string());
        let title = t!("quickCommands.deleteCategory").to_string();
        let message = t!(
            "quickCommands.deleteCategoryConfirm",
            name = category_name,
            count = command_count
        )
        .to_string();
        self.open_confirm_dialog_with_cancel(
            (
                title,
                message,
                t!("common.delete").to_string(),
                true,
                |app, _, cx| app.confirm_delete_quick_command_category(cx),
                |app, cx| app.cancel_delete_quick_command_category(cx),
            ),
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn cancel_delete_quick_command_category(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.commands.clear_quick_category_delete();
        self.shell
            .set_status("quick command category delete cancelled".to_string());
        cx.notify();
    }

    pub(in crate::features) fn confirm_delete_quick_command_category(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(delete) = self.commands.quick_category_delete().cloned() else {
            return true;
        };
        let request_delete = delete.clone();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                let mut config = store.load_quick_commands()?;
                let before_categories = config.categories.len();
                let before_commands = config.commands.len();
                config
                    .categories
                    .retain(|category| category.id != request_delete.id);
                config.commands.retain(|command| {
                    command.category_id.as_deref() != Some(request_delete.id.as_str())
                });
                let deleted_category = config.categories.len() != before_categories;
                let deleted_commands = before_commands.saturating_sub(config.commands.len());
                store.save_quick_commands(config.clone())?;
                Ok((config, deleted_category, deleted_commands))
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok((config, deleted_category, deleted_commands)) => {
                        this.replace_quick_command_catalog(config.commands, config.categories, cx);
                        this.commands.finish_quick_category_delete(&delete.id);
                        this.sync_quick_command_selected_category(cx);
                        this.settings.update_store_status(
                            if deleted_category {
                                format!(
                                    "quick command category '{}' deleted with {} command(s)",
                                    delete.name, deleted_commands
                                )
                            } else {
                                format!(
                                    "quick command category '{}' was already deleted",
                                    delete.name
                                )
                            },
                            deleted_category,
                        );
                    }
                    Err(error) => this.settings.update_store_status(
                        format!("quick command category delete failed: {error}"),
                        false,
                    ),
                }
                this.shell
                    .set_status(this.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
        true
    }
}
