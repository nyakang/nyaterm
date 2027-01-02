use crate::features::NyaTermApp;
use gpui::{AnyElement, Context};
pub(super) use nyaterm_commands_gpui::panel::QUICK_COMMAND_MENU_WIDTH;
use nyaterm_commands_gpui::{
    drag::{QuickCommandDragKind, QuickCommandDropPosition},
    panel::{QuickCommandAction, QuickCommandPanelProps},
};
use nyaterm_core::QuickCommand;
use nyaterm_ui::NyaMenuItem;
use std::{cell::RefCell, rc::Rc};

impl NyaTermApp {
    pub(super) fn command_panel_props(&self, cx: &Context<Self>) -> QuickCommandPanelProps {
        let app = cx.weak_entity();
        QuickCommandPanelProps {
            view_mode: self.commands.quick_view_mode(),
            metrics: self.effective_ui_metrics(),
            modern: self.workspace_modern_chrome(),
            drop_target: self
                .commands
                .quick_drop_target()
                .filter(|_| cx.has_active_drag())
                .cloned(),
            handler: Rc::new(move |action, window, cx| {
                app.update(cx, |this, cx| match action {
                    QuickCommandAction::New => {
                        if let Some(window) = window {
                            this.open_new_quick_command_editor(window, cx);
                        }
                    }
                    QuickCommandAction::Duplicate(id) => {
                        this.duplicate_quick_command(id, cx);
                    }
                    QuickCommandAction::SendToAll(id) => {
                        this.send_quick_command_to_all_by_id(id, cx);
                    }
                    QuickCommandAction::Delete(id) => {
                        if let Some(window) = window {
                            this.open_delete_quick_command_confirm(id, window, cx);
                        }
                    }
                    QuickCommandAction::TogglePin(id) => {
                        this.toggle_quick_command_pinned(id, cx);
                    }
                    QuickCommandAction::Move(id, category) => {
                        this.move_quick_command_category_from_menu(id, category, cx);
                    }
                    QuickCommandAction::CopyCurrent(id) => {
                        if let Some(command) =
                            this.commands.quick_commands().iter().find(|c| c.id == id)
                        {
                            this.copy_quick_command_text(command.command.clone(), cx);
                        }
                    }
                    QuickCommandAction::Run(id) => {
                        this.run_quick_command_by_id(id, cx);
                    }
                    QuickCommandAction::RunFromOverflow(id) => {
                        if let Some(window) = window {
                            this.commands.close_quick_command_bar_popup();
                            this.run_quick_command_by_id(id, cx);
                            this.focus_active_workspace_surface(window, cx);
                            cx.notify();
                        }
                    }
                    QuickCommandAction::Dismiss => {
                        if this.commands.close_quick_command_bar_popup() {
                            cx.notify();
                        }
                    }
                    QuickCommandAction::Highlight(index, len) => {
                        if this
                            .commands
                            .set_quick_command_bar_popup_highlight(index, len)
                        {
                            cx.notify();
                        }
                    }
                    QuickCommandAction::Manage => {
                        if let Some(window) = window {
                            let mode = this.commands.quick_last_bottom_view_mode();
                            this.commands.close_quick_command_bar_popup();
                            this.set_quick_command_view_mode_in_window(mode, window, cx);
                        }
                    }
                    QuickCommandAction::RunFromBar(id) => {
                        this.commands.close_quick_command_bar_popup();
                        this.run_quick_command_by_id(id, cx);
                    }
                    QuickCommandAction::Copy(text) => {
                        this.copy_quick_command_text(text, cx);
                    }
                    QuickCommandAction::Details(id, pos) => {
                        if let Some(window) = window {
                            this.open_quick_command_details(id, pos.x, pos.y, window, cx);
                        }
                    }
                    QuickCommandAction::Edit(id) => {
                        if let Some(window) = window {
                            this.open_edit_quick_command_editor(id, window, cx);
                        }
                    }
                    QuickCommandAction::ClearHover(id) => {
                        if this
                            .commands
                            .quick_drop_target()
                            .is_some_and(|t| t.id == id)
                        {
                            this.commands.clear_quick_drop_target();
                            cx.notify();
                        }
                    }
                    QuickCommandAction::Hover(target) => {
                        if this.commands.set_quick_drop_target(target) {
                            this.ensure_drop_hover_clock(cx);
                            cx.notify();
                        }
                    }
                    QuickCommandAction::Drop(payload, target) => {
                        let after = this.commands.quick_drop_target().is_some_and(|t| {
                            t.id == target && t.position == QuickCommandDropPosition::After
                        });
                        let config = (payload.kind == QuickCommandDragKind::Command)
                            .then(|| {
                                this.commands
                                    .reorder_quick_command(&payload.id, &target, after)
                            })
                            .flatten();
                        this.finish_quick_command_reorder(config, cx);
                    }
                })
                .ok();
            }),
        }
    }
    pub(super) fn quick_command_items(
        &mut self,
        commands: &[&QuickCommand],
        palette: crate::theme::ThemePalette,
        context_target: &Rc<RefCell<Option<String>>>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.command_panel_props(cx).quick_command_items(
            commands,
            palette,
            context_target,
            self.shell_surface_color(palette.surface),
            |id| self.quick_command_row_menu_items(id, cx),
        )
    }
    pub(super) fn quick_command_context_menu_items(
        &self,
        command_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        match command_id {
            Some(command_id) => self.quick_command_row_menu_items(command_id, cx),
            None => self.command_panel_props(cx).new_command_menu(),
        }
    }

    fn quick_command_row_menu_items(
        &self,
        command_id: String,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        self.command_panel_props(cx).command_menu(
            command_id,
            self.session.live_session_count() == 0,
            None,
        )
    }
    pub(super) fn quick_command_extended_context_menu_items(
        &self,
        command_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        match command_id {
            Some(command_id) => self.quick_command_extended_menu_items(command_id, cx),
            None => self.command_panel_props(cx).new_command_menu(),
        }
    }

    /// Context menu for Command Bar chips and Sidebar Explorer rows: adds pin
    /// toggling and category reassignment without cluttering the compact row with
    /// inline action buttons.
    pub(super) fn quick_command_extended_menu_items(
        &self,
        command_id: String,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let command = self
            .commands
            .quick_commands()
            .iter()
            .find(|item| item.id == command_id);
        self.command_panel_props(cx).command_menu(
            command_id,
            self.session.live_session_count() == 0,
            Some((command, self.commands.quick_command_categories())),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::{AppRuntime, RuntimeMode, uuid};

    use super::QUICK_COMMAND_MENU_WIDTH;
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;

    fn menu_app(cx: &mut TestAppContext) -> gpui::Entity<NyaTermApp> {
        let root = std::env::temp_dir().join(format!(
            "nyaterm-quick-command-menu-{}-{}",
            std::process::id(),
            uuid()
        ));
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.clone(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
    }

    #[test]
    fn command_menu_keeps_send_to_all_visible_without_a_live_session() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = menu_app(&mut cx);
        let (items, extended) = cx.update_entity(&app, |app, cx| {
            (
                app.quick_command_row_menu_items("command-1".to_string(), cx),
                app.quick_command_extended_menu_items("command-1".to_string(), cx),
            )
        });

        assert_eq!(
            items
                .iter()
                .map(|item| item.test_label())
                .collect::<Vec<_>>(),
            vec![
                "Edit",
                "Duplicate",
                "Copy command",
                "Send to All",
                "",
                "Delete",
            ]
        );
        assert!(items[3].test_presentation().3);
        assert_eq!(
            extended
                .iter()
                .map(|item| item.test_label())
                .collect::<Vec<_>>(),
            vec![
                "Edit",
                "Duplicate",
                "Pin",
                "Move to Category",
                "Copy command",
                "Send to All",
                "",
                "Delete",
            ]
        );
        assert!(extended[5].test_presentation().3);
        assert_eq!(QUICK_COMMAND_MENU_WIDTH, 148.);
    }
}
