use gpui::{AppContext as _, Context, Entity, Window};
use nyaterm_core::models::quick_commands::category_edit::CategoryEdit;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_ui::{NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _};

use super::super::category_panel::{QuickCategoryPanel, error_message};
use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn open_rename_quick_command_category(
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
        else {
            self.shell
                .set_status("quick command category is no longer available");
            cx.notify();
            return;
        };
        self.open_category_dialog(
            CategoryEdit::Rename { id: category_id },
            category.name.clone(),
            None,
            window,
            cx,
        );
    }

    pub(in crate::features) fn open_new_quick_command_category(
        &mut self,
        parent_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = parent_id.as_deref().and_then(|id| {
            self.commands
                .quick_command_categories()
                .iter()
                .find(|category| category.id == id)
        });
        self.open_category_dialog(
            CategoryEdit::Create {
                parent_id: parent.map(|category| category.id.clone()),
            },
            String::new(),
            parent.map(|category| category.name.clone()),
            window,
            cx,
        );
    }

    fn open_category_dialog(
        &mut self,
        edit: CategoryEdit,
        seed: String,
        parent_name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, status, cancelled) = match &edit {
            CategoryEdit::Rename { .. } => (
                t!("quickCommands.renameCategory"),
                "quick command category rename opened",
                "quick command category rename cancelled",
            ),
            CategoryEdit::Create { .. } => (
                t!("quickCommands.addCategory"),
                "quick command category editor opened",
                "quick command category creation cancelled",
            ),
        };
        let palette = self.theme_palette();
        let metrics = self.effective_ui_metrics();
        let panel =
            cx.new(|cx| QuickCategoryPanel::new(edit, seed, parent_name, palette, metrics, cx));
        if let Some(old) = self.commands.category_panel() {
            let dialog = old.read(cx).dialog.clone();
            old.update(cx, |panel, cx| panel.discard(cx));
            if dialog.is_some_and(|dialog| dialog.is_top(window, cx)) {
                window.close_nya_dialog(cx);
            }
        }
        self.commands.set_category_panel(Some(panel.downgrade()));
        let owner = cx.weak_entity();
        let mounted = panel.clone();
        let handle = window.open_tracked_nya_dialog(cx, move |dialog, _, _| {
            let submit = owner.clone();
            let cancel = owner.clone();
            let origin = panel.clone();
            let cancelled_panel = panel.clone();
            NyaConfirmDialog::new(
                dialog.title(title.to_string()).width(384.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("common.confirm").to_string(),
                ),
            )
            .content(panel.clone())
            .on_confirm(move |_, _, cx| {
                submit
                    .update(cx, |app, cx| app.submit_category_edit(&origin, cx))
                    .unwrap_or(true)
            })
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |app, cx| {
                    if app.commands.category_panel().as_ref() == Some(&cancelled_panel) {
                        cancelled_panel.update(cx, |panel, cx| panel.discard(cx));
                        app.commands.set_category_panel(None);
                        app.shell.set_status(cancelled);
                        cx.notify();
                    }
                });
                true
            })
            .into_dialog()
        });
        mounted.update(cx, |panel, _| panel.dialog = Some(handle));
        self.shell.set_status(status);
        cx.notify();
    }

    pub(in crate::features) fn submit_category_edit(
        &mut self,
        panel: &Entity<QuickCategoryPanel>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.commands.category_panel().as_ref() != Some(panel) {
            return true;
        }
        let Some((edit, name, status)) = panel.update(cx, |panel, cx| {
            panel.validated(self.commands.quick_command_categories(), cx)
        }) else {
            return false;
        };
        let operation = match edit {
            CategoryEdit::Create { .. } => "creation",
            CategoryEdit::Rename { .. } => "rename",
        };
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                store.edit_quick_command_category(edit, &name)
            }),
            move |app, event, cx| {
                let (message, success) = match event.outcome {
                    Ok((catalog, outcome)) => {
                        app.replace_quick_command_catalog(catalog.commands, catalog.categories, cx);
                        match outcome {
                            Ok(()) => (status, true),
                            Err(error) => (error_message(error), false),
                        }
                    }
                    Err(error) => (
                        format!("quick command category {operation} failed: {error}"),
                        false,
                    ),
                };
                app.settings.update_store_status(message, success);
                app.shell
                    .set_status(app.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
        // The dialog closes on acceptance. A later completion owns only the catalog.
        if submitted {
            self.commands.set_category_panel(None);
            panel.update(cx, |panel, cx| panel.discard(cx));
        }
        submitted
    }
}
