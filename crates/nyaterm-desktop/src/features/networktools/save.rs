//! Shared persistence and restart lifecycle for independent service windows.
use super::{common::ids, state::NetworkToolDraft};
use crate::features::NyaTermApp;
use gpui::Context;
use nyaterm_core::models::networktools::NetworkToolsSettings;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_transport::networktools::{NetworkToolKind, runtime::RuntimeCommand};
use nyaterm_ui::notification::NyaNotificationKind;

impl NyaTermApp {
    pub(super) fn persist_networktools_config(
        &mut self,
        draft: NetworkToolDraft,
        revision: u64,
        was_running: bool,
        cx: &mut Context<Self>,
    ) {
        let kind = draft.kind();
        let queued = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.update_networktools_settings(|settings| draft.apply(settings))
            }),
            move |this, event, cx| {
                this.apply_networktools_save_result(kind, event.outcome, revision, was_running, cx)
            },
            cx,
        );
        if !queued {
            self.networktools.finish_operation(kind);
            self.networktools.set_status_message(
                kind,
                Some(t!("networktools.common.status.saveFailed").to_string()),
            );
            self.sync_networktool_status(cx);
            cx.notify();
        }
    }

    pub(super) fn apply_networktools_save_result(
        &mut self,
        kind: NetworkToolKind,
        outcome: Result<NetworkToolsSettings, nyaterm_store::StoreOperationError>,
        revision: u64,
        was_running: bool,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(settings) => {
                let draft = match kind {
                    NetworkToolKind::Ftp => NetworkToolDraft::Ftp(settings.ftp),
                    NetworkToolKind::Http => NetworkToolDraft::Http(settings.http),
                    NetworkToolKind::Tftp => NetworkToolDraft::Tftp(settings.tftp),
                    NetworkToolKind::Ssh => NetworkToolDraft::Ssh(settings.ssh),
                    NetworkToolKind::Telnet => NetworkToolDraft::Telnet(settings.telnet),
                    NetworkToolKind::Ntp => NetworkToolDraft::Ntp(settings.ntp),
                };
                self.networktools.accept_saved_draft(draft);
                if was_running {
                    self.networktools.close_on_restart(kind, revision);
                    let command =
                        RuntimeCommand::Restart(kind, self.networktools_runtime_settings());
                    if let Err(message) = self.networktools.submit(command) {
                        self.networktools.take_close_on_restart(kind);
                        self.networktools.finish_operation(kind);
                        self.networktools_operation_failed(kind, message, cx);
                    } else {
                        self.ensure_networktools_pump(cx);
                    }
                } else {
                    self.networktools.finish_operation(kind);
                    self.networktools.set_status_message(kind, None);
                    if self.networktools.config_matches(kind, revision) {
                        self.end_networktools_config_session(kind, cx);
                    }
                }
            }
            Err(error) => {
                self.networktools.finish_operation(kind);
                let message = format!("{}: {error}", t!("networktools.common.status.saveFailed"));
                self.networktools
                    .set_status_message(kind, Some(message.clone()));
                self.notify_background_operation(
                    ids::status_notification(kind),
                    NyaNotificationKind::Error,
                    message,
                    cx,
                );
            }
        }
        self.sync_networktool_status(cx);
        cx.notify();
    }
}
