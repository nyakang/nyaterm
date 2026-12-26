use crate::features::NyaTermApp;
use gpui::{App, Context, WeakEntity, Window};
use nyaterm_connections_gpui::panel::actions::{
    ConnectionMenuKind, ConnectionMenuProvider, ConnectionPanelAction as A, ConnectionPanelHandler,
};
use std::rc::Rc;

pub(in crate::features) fn panel_handlers(
    app: WeakEntity<NyaTermApp>,
) -> (ConnectionPanelHandler, ConnectionMenuProvider) {
    let menu_app = app.clone();
    let handler = Rc::new(move |action, window: Option<&mut Window>, cx: &mut App| {
        let _ = app.update(cx, |app, cx| {
            app.handle_connection_panel_action(action, window, cx);
            app.defer_connection_panel_snapshot_flush(cx);
        });
    });
    let menu = Rc::new(move |kind, cx: &mut App| {
        menu_app
            .update(cx, |app, cx| match kind {
                ConnectionMenuKind::Context => app.connection_list_target_context_menu_items(cx),
                ConnectionMenuKind::More => app.connection_more_menu_items(cx),
            })
            .unwrap_or_default()
    });
    (handler, menu)
}

impl NyaTermApp {
    pub(super) fn handle_connection_panel_action(
        &mut self,
        action: A,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match action {
            A::CancelRename(field) => self.cancel_connection_rename(field, cx),
            A::ClearSelection => {
                if self.connection_state.list_has_selection() {
                    self.clear_selected_connections(cx);
                }
            }
            A::PrepareListMenu => self.connection_state.prepare_list_context_menu(),
            A::PrepareGroupMenu(id) => self.connection_state.prepare_list_group_context_menu(id),
            A::PrepareConnectionMenu(id) => self.prepare_connection_context_menu(id, cx),
            A::HoverGroup(id, hovered) => {
                if self.connection_state.set_list_group_hover(id, hovered) {
                    cx.notify();
                }
            }
            A::ToggleGroup(id) => self.toggle_connection_group_expanded(id, cx),
            A::GroupEditorKey(event) => self.handle_connection_group_editor_key_down(&event, cx),
            A::Select {
                id,
                additive,
                range,
            } => self.select_connection(id, additive, range, cx),
            A::CycleSort => self.cycle_connection_sort_mode(cx),
            A::ExpandGroup(id) => {
                self.connection_state.expand_list_group(id);
                cx.notify();
            }
            A::RestoreExpandedGroups { opened, keep } => {
                for id in opened {
                    if !keep.contains(&id)
                        && self
                            .connection_state
                            .list_expanded_group_ids()
                            .contains(&id)
                    {
                        self.connection_state.toggle_list_group_expanded(id);
                    }
                }
                cx.notify();
            }
            A::MoveTree { request, panel } => self.submit_connection_tree_move(request, panel, cx),
            action => {
                let Some(window) = window else {
                    return;
                };
                match action {
                    A::Connect(id) => self.start_saved_connections_by_ids(&[id], window, cx),
                    A::Edit(id) => self.edit_saved_connection_by_id(&id, window, cx),
                    A::SearchKey {
                        event,
                        restore_focus,
                    } => self.handle_connection_search_key_down(&event, &restore_focus, window, cx),
                    A::ClearSearch(focus) => self.clear_connection_search(&focus, window, cx),
                    A::FocusSearch => self.focus_connection_search(window, cx),
                    A::TemporarySsh => self.open_temporary_ssh_link_dialog(window, cx),
                    A::NewGroup => self.open_connection_group_editor(None, None, window, cx),
                    A::NewConnection => self.open_connection_editor(None, None, false, window, cx),
                    A::CustomizeToolbar => self.open_action_layout_settings(
                        nyaterm_core::models::settings::action_layout::ActionSurface::ConnectionsToolbar,
                        cx,
                    ),
                    _ => unreachable!("actions without a window are handled above"),
                }
            }
        }
    }
}
