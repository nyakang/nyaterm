use crate::features::{
    NyaTermApp,
    commands::history_panel::{CommandHistoryPanel, HistorySnapshot},
};
use gpui::{AppContext as _, Context, Entity};
use nyaterm_commands_gpui::history::{HistoryAction, HistoryHandler};
use std::rc::Rc;

impl NyaTermApp {
    pub(in crate::features) fn command_history_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<CommandHistoryPanel> {
        let id = self.session.active_id().unwrap_or_default();
        let snapshot = HistorySnapshot {
            session: id.to_owned().into(),
            filter: self.session.command_history_filter(id),
            entries: self.session.history_view(id),
            palette: self.theme_palette(),
            metrics: self.effective_ui_metrics(),
            language: self.settings.summary().language.clone().into(),
        };
        if let Some(panel) = &self.commands.history_panel {
            panel.update(cx, |panel, cx| panel.sync(snapshot, cx));
            return panel.clone();
        }
        let owner = cx.weak_entity();
        let handler: HistoryHandler = Rc::new(move |session, action, window, cx| {
            let _ = owner.update(cx, |app, cx| {
                if app.security.screen_locked() || app.session.active_id() != Some(session) {
                    return;
                }
                match action {
                    HistoryAction::Filter(filter) => {
                        if app.session.command_history_filter(session) != filter {
                            app.session.set_command_history_filter(session, filter);
                            app.command_history_panel(cx);
                        }
                    }
                    HistoryAction::Activate(id) => {
                        app.activate_history_command(session, &id, window, cx)
                    }
                    HistoryAction::Preview(id) => {
                        app.preview_history_command(session, &id, window, cx)
                    }
                    HistoryAction::Copy(id) => app.copy_history_command(session, &id, cx),
                }
            });
        });
        let panel = cx.new(|cx| CommandHistoryPanel::new(snapshot, handler, cx));
        self.commands.history_panel = Some(panel.clone());
        panel
    }
}
