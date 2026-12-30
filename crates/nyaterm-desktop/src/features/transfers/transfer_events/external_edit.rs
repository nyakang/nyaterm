use super::effects::{
    ExternalUploadStart, ExternalWatchStart, TransferEventContext, TransferEventEffects,
};
use crate::features::NyaTermApp;
use crate::models::{
    TransferExternalSyncPromptState, TransferJobEvent, TransferJobKind, TransferJobOutput,
    TransferJobState, TransferJobStatus,
};
use gpui::{Context, Window};

impl NyaTermApp {
    pub(super) fn apply_transfer_external_edit_event(
        &mut self,
        event: TransferJobEvent,
        job: &mut TransferJobState,
        context: TransferEventContext<'_>,
        effects: &mut TransferEventEffects,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let job_session_id = context.job_session_id;
        match event {
            TransferJobEvent::ExternalWorkspacePrepared { local_path } => {
                if let TransferJobKind::OpenExternal {
                    local_path: target, ..
                } = &mut job.kind
                {
                    *target = Some(local_path);
                }
            }
            TransferJobEvent::ExternalModified {
                remote_path,
                raw_path_token,
                local_path,
            } => {
                job.detail = format!("External edit changed {}", local_path.display());
                let watch_key = format!("{remote_path}\n{}", local_path.display());
                if (self.settings.summary().transfer_external_editor_auto_upload
                    || self.transfer.external_sync_always_uploads(&watch_key))
                    && !job_session_id
                        .as_deref()
                        .is_some_and(|id| self.file_sudo_status(id).is_busy())
                {
                    effects.external_sync_to_start = Some(ExternalUploadStart {
                        session_id: job_session_id.clone(),
                        job_id: job.id.clone(),
                        remote_path: remote_path.clone(),
                        raw_path_token: raw_path_token.clone(),
                        local_path: local_path.clone(),
                    });
                } else if let Some(session_id) = job_session_id.clone() {
                    let prompt_id = job.id.clone();
                    self.transfer.insert_external_sync_prompt(
                        prompt_id.clone(),
                        TransferExternalSyncPromptState {
                            session_id: Some(session_id),
                            job_id: job.id.clone(),
                            remote_path: remote_path.clone(),
                            raw_path_token,
                            local_path: local_path.clone(),
                        },
                    );
                    effects.external_sync_prompt_to_open = Some(prompt_id);
                    self.shell
                        .set_status(format!("external edit changed: {}", local_path.display()));
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::SystemOpened { local_path })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Opened {}", local_path.display());
                job.progress = None;
                job.control = None;
                self.shell.set_status(job.detail.clone());
                if let TransferJobKind::OpenExternal {
                    local_path: target, ..
                } = &mut job.kind
                {
                    *target = Some(local_path);
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::ExternalOpened {
                target,
                remote_path,
                raw_path_token,
                local_path,
                baseline,
            })) => {
                if let TransferJobKind::OpenExternal {
                    local_path: target, ..
                } = &mut job.kind
                {
                    *target = Some(local_path.clone());
                }
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Opened {}", local_path.display());
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.status = format!("opened external {remote_path}");
                self.shell.set_status(format!(
                    "remote file opened externally: {}",
                    local_path.display()
                ));
                if let Some(target) = target {
                    effects.external_target_to_store = Some((job.id.clone(), target));
                }
                effects.external_watch_to_start = Some(ExternalWatchStart {
                    session_id: job_session_id.clone(),
                    job_id: job.id.clone(),
                    remote_path,
                    raw_path_token,
                    local_path,
                    baseline,
                });
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::ExternalConflict {
                remote_path,
                raw_path_token,
                local_path,
            })) => {
                job.status = TransferJobStatus::Failed;
                job.detail = nyaterm_i18n::t!("fileTransfer.externalConflict").into_owned();
                job.control = None;
                let prompt_id = job.id.clone();
                self.transfer.insert_external_sync_prompt(
                    prompt_id.clone(),
                    TransferExternalSyncPromptState {
                        session_id: job_session_id.clone(),
                        job_id: prompt_id.clone(),
                        remote_path,
                        raw_path_token,
                        local_path,
                    },
                );
                effects.external_sync_prompt_to_open = Some(prompt_id);
            }
            _ => unreachable!("event routed to the wrong transfer domain"),
        }
    }
}
