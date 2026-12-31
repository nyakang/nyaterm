use super::BrowserOrigin;
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use gpui::{AppContext as _, Context, Entity, EntityId, IntoElement, Render, Window};
use nyaterm_core::truncate_preview;
use nyaterm_files::file_browser::move_plan::{Scope, Selection};
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaInputShell, NyaInputState,
    sizing::UiMetrics,
};

pub(in crate::features) struct MovePrompt {
    origin: BrowserOrigin,
    sources: Option<Selection>,
    input: Entity<NyaInputState>,
    metrics: UiMetrics,
}

impl MovePrompt {
    pub(in crate::features) fn sync_metrics(&mut self, metrics: UiMetrics, cx: &mut Context<Self>) {
        if self.metrics != metrics {
            self.metrics = metrics;
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(super) fn input(&self) -> Entity<NyaInputState> {
        self.input.clone()
    }
}

impl Render for MovePrompt {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        NyaInputShell::new("transfer.move.path", &self.input).metrics(self.metrics)
    }
}

impl NyaTermApp {
    pub(in crate::features) fn open_transfer_move_dialog_for_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = BrowserOrigin::capture(&self.session);
        let entries = self
            .selected_transfer_entries()
            .into_iter()
            .map(|entry| RemoteFilePath {
                display_path: entry.path,
                raw_path_token: entry.raw_path_token,
                mtp_object: entry.mtp_object,
            });
        let Some(sources) = Selection::from_paths(origin.backend, entries) else {
            self.shell
                .set_status(t!("fileTransfer.statusMarkBeforeMoving").to_string());
            cx.notify();
            return;
        };
        self.show_move_prompt(origin, sources, window, cx);
    }

    pub(super) fn show_move_prompt(
        &mut self,
        origin: BrowserOrigin,
        sources: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() {
            return;
        }
        let (title, status) = match sources.scope() {
            Scope::Single(name) => (
                t!("fileExplorer.moveTo", name = truncate_preview(name, 48)),
                t!("fileTransfer.statusMoveOpened"),
            ),
            Scope::Batch(count) => (
                t!("fileExplorer.moveMultipleTo", count = count),
                t!("fileTransfer.statusBatchMoveOpened"),
            ),
        };
        let input = TextInputSetup::placeholder(t!("fileExplorer.location")).create(
            &sources.initial_destination(),
            None,
            cx,
        );
        let panel = cx.new(|_| MovePrompt {
            origin,
            sources: Some(sources),
            input,
            metrics: self.effective_ui_metrics(),
        });
        self.transfer.set_move_prompt(Some(panel.downgrade()));
        self.shell.set_status(status.to_string());
        let id = panel.entity_id();
        let owner = cx.weak_entity();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let submit = owner.clone();
            let cancel = owner.clone();
            NyaConfirmDialog::new(
                dialog.title(title.to_string()).width(384.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("common.save").to_string(),
                ),
            )
            .content(panel.clone())
            .on_confirm(move |_, window, cx| {
                submit
                    .update(cx, |app, cx| app.submit_transfer_move(id, window, cx))
                    .unwrap_or(true)
            })
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |app, cx| app.cancel_move_prompt(id, cx));
                true
            })
            .into_dialog()
        });
        cx.notify();
    }

    fn cancel_move_prompt(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if self
            .transfer
            .move_prompt()
            .is_some_and(|prompt| prompt.entity_id() == id)
        {
            self.transfer.set_move_prompt(None);
            self.shell
                .set_status(t!("fileTransfer.statusMoveCancelled").to_string());
            cx.notify();
        }
    }

    pub(super) fn submit_transfer_move(
        &mut self,
        id: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self
            .transfer
            .move_prompt()
            .filter(|prompt| prompt.entity_id() == id)
        else {
            return true;
        };
        if self.security.screen_locked() || !panel.read(cx).origin.current(&self.session) {
            self.cancel_move_prompt(id, cx);
            return true;
        }
        let value = panel.read(cx).input.read(cx).value(cx);
        if value.trim().is_empty() {
            self.shell
                .set_status(t!("fileTransfer.statusMovePathRequired").to_string());
            cx.notify();
            return false;
        }
        self.transfer.set_move_prompt(None);
        let Some(sources) = panel.update(cx, |panel, _| panel.sources.take()) else {
            return true;
        };
        let batch = matches!(sources.scope(), Scope::Batch(_));
        let mut started = 0;
        for (source, destination) in sources.into_moves(&value) {
            self.start_sftp_move_job(source, destination, window, cx);
            started += 1;
        }
        if batch {
            self.shell
                .set_status(t!("fileTransfer.statusMoveJobsStarted", count = started).to_string());
        } else if started == 0 {
            self.shell
                .set_status(t!("fileTransfer.statusMoveUnchanged").to_string());
        }
        cx.notify();
        true
    }
}
