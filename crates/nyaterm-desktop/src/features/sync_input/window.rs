use super::{
    panel::{GroupAction, SyncGroupsPanel, SyncGroupsRequest},
    snapshot::SyncGroupsSnapshot,
};
use crate::features::{
    NyaTermApp,
    local_form::{AppearanceChanged, FormAppearance, FormPanel, FormWindow},
    view_widgets::ChildWindowSpec,
};
use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, AppContext as _, Context, Entity, Subscription, Task, Window};
use nyaterm_ui::activate_child_window;

pub(super) struct ActiveGroups {
    pub panel: Entity<SyncGroupsPanel>,
    pub changes: mpsc::Sender<()>,
    _events: Subscription,
    _flush: Task<()>,
}

impl NyaTermApp {
    pub(in crate::features) fn open_sync_groups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.sync_input.window.handle() {
            activate_child_window(
                &cx.entity(),
                handle,
                |app: &mut NyaTermApp| Some(&mut app.sync_input.window),
                cx,
            );
            return;
        }
        if !self.sync_input.request_open() {
            return;
        }
        self.sync_input.restore_focus = window.focused(cx);
        let snapshot = SyncGroupsSnapshot::project(self);
        let appearance = FormAppearance::from_app(self);
        let panel = cx.new(|cx| SyncGroupsPanel::new(snapshot, appearance, cx));
        let events = cx.subscribe(&panel, Self::on_groups_request);
        // With zero extra capacity, each producer gets one pending wakeup.
        // Drain both before reading the final state after a transfer or rollback.
        let (changes, mut pending) = mpsc::channel(0);
        self.session
            .set_session_list_listener(Some(changes.clone()));
        let origin = panel.entity_id();
        let flush = cx.spawn(async move |owner, cx| {
            while pending.next().await.is_some() {
                while pending.try_recv().is_ok() {}
                if owner
                    .update(cx, |app, cx| {
                        let Some(active) = &app.sync_input.active else {
                            return;
                        };
                        if active.panel.entity_id() != origin {
                            return;
                        }
                        let snapshot = SyncGroupsSnapshot::project(app);
                        active
                            .panel
                            .update(cx, |panel, cx| panel.apply(snapshot, cx));
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.sync_input.active = Some(ActiveGroups {
            panel: panel.clone(),
            changes,
            _events: events,
            _flush: flush,
        });
        cx.notify();
        let app = cx.entity();
        cx.defer(move |cx| {
            if !app.read(cx).sync_input.window.is_pending()
                || !app.read(cx).owns_groups_panel(&panel)
            {
                return;
            }
            // Menu handlers can restore parent focus after returning.
            if let Some(parent) = app.read(cx).shell.main_window() {
                let _ = parent.update(cx, |_, window, cx| {
                    let focus = window.focused(cx);
                    app.update(cx, |app, _| app.sync_input.restore_focus = focus);
                });
            }
            let spec = ChildWindowSpec::modal_editor(panel.read(cx).title(), 960., 640.)
                .min_size(760., 480.);
            let result = FormWindow::open(&app, panel.clone(), spec, SyncGroupsPanel::close, cx);
            app.update(cx, |app, cx| {
                if !app.owns_groups_panel(&panel) {
                    return;
                }
                match result {
                    Ok(handle) => {
                        app.sync_input.window.finish_open(handle);
                        app.shell.set_status("sync groups opened".to_string());
                    }
                    Err(error) => {
                        app.close_sync_groups(cx);
                        app.shell
                            .set_status(format!("failed to open sync groups window: {error}"));
                    }
                }
                cx.notify();
            });
        });
    }

    fn owns_groups_panel(&self, panel: &Entity<SyncGroupsPanel>) -> bool {
        self.sync_input
            .active
            .as_ref()
            .is_some_and(|a| &a.panel == panel)
    }

    pub(in crate::features) fn sync_groups_appearance(&self, cx: &mut App) {
        let Some(active) = &self.sync_input.active else {
            return;
        };
        let appearance = FormAppearance::from_app(self);
        if active.panel.read(cx).appearance != appearance {
            active.panel.update(cx, |panel, cx| {
                panel.appearance = appearance;
                cx.emit(AppearanceChanged);
                cx.notify();
            });
        }
    }

    fn on_groups_request(
        &mut self,
        panel: Entity<SyncGroupsPanel>,
        request: &SyncGroupsRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.owns_groups_panel(&panel) {
            return;
        }
        match &request.action {
            GroupAction::Close => self.close_sync_groups(cx),
            GroupAction::Create => self.create_sync_group(cx),
            GroupAction::Select(id) => self.select_sync_group(id.clone(), cx),
            _ if request.selected != self.sync_input.selected_id => (),
            GroupAction::Rename(name) => {
                if let Some(id) = &request.selected {
                    self.apply_sync_group_name(id, name.clone(), cx);
                }
            }
            GroupAction::Color => self.cycle_selected_sync_group_color(cx),
            GroupAction::Enable => self.toggle_selected_sync_group_enabled(cx),
            GroupAction::Delete => {
                let Some(handle) = self.sync_input.window.handle() else {
                    return;
                };
                let target = request.selected.clone();
                let app = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            if app.owns_groups_panel(&panel) && app.sync_input.selected_id == target
                            {
                                app.request_delete_selected_sync_group(window, cx);
                            }
                        });
                    });
                });
            }
            GroupAction::ToggleMember(id) => {
                if self.session.metadata(id).is_some() {
                    self.toggle_session_in_selected_sync_group(id.clone(), cx);
                }
            }
            GroupAction::TogglePause(id) => {
                if self.session.metadata(id).is_some() {
                    self.toggle_session_paused_in_selected_sync_group(id.clone(), cx);
                }
            }
            GroupAction::SelectAll => self.select_all_sync_group_sessions(cx),
            GroupAction::SameHost => self.select_same_host_sync_group_sessions(cx),
            GroupAction::Clear => self.clear_sync_group_sessions(cx),
            GroupAction::AddMatches | GroupAction::RemoveMatches => {
                let mut ids = panel.read(cx).matching_ids();
                ids.retain(|id| self.session.metadata(id).is_some());
                if ids.is_empty() {
                    return;
                }
                if matches!(request.action, GroupAction::AddMatches) {
                    self.sync_input.ensure_selected_group();
                    self.sync_input.add_selected_sessions(ids);
                } else {
                    self.sync_input
                        .remove_selected_sessions(&ids.into_iter().collect());
                }
                self.align_command_suggestion_sync_revision(cx);
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests;
