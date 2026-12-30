use super::effects::{TransferEventContext, TransferEventEffects};
use super::transfer_event_remote_parent_path;
use crate::features::NyaTermApp;
use crate::features::formatting::format_permissions_octal;
use crate::features::transfers::state::TransferEditorSaveOutcome;
use crate::models::{
    AiPreparedRequest, NavItem, TransferJobEvent, TransferJobOutput, TransferJobState,
    TransferJobStatus,
};
use gpui::{Context, Window};
use nyaterm_core::AiAction;
use nyaterm_i18n::t;
use nyaterm_ui::NyaDialogWindowExt as _;
use std::sync::Arc;

impl NyaTermApp {
    pub(super) fn apply_transfer_documents_event(
        &mut self,
        event: TransferJobEvent,
        job: &mut TransferJobState,
        context: TransferEventContext<'_>,
        effects: &mut TransferEventEffects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job_session_id = context.job_session_id;
        match event {
            TransferJobEvent::Finished(Ok(TransferJobOutput::PropertiesLoaded {
                remote_path,
                properties,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Loaded properties for {remote_path}");
                job.summary = None;
                job.progress = None;
                job.control = None;
                let mode_value = properties
                    .permissions
                    .map(format_permissions_octal)
                    .unwrap_or_else(|| "0644".to_string());
                let owner_value = if properties.owner.is_empty() {
                    properties
                        .uid
                        .map(|uid| uid.to_string())
                        .unwrap_or_default()
                } else {
                    properties.owner.clone()
                };
                let group_value = if properties.group.is_empty() {
                    properties
                        .gid
                        .map(|gid| gid.to_string())
                        .unwrap_or_default()
                } else {
                    properties.group.clone()
                };
                effects.sync_properties_inputs = self.transfer.complete_properties_load(
                    job_session_id.as_deref(),
                    &remote_path,
                    properties,
                    mode_value,
                    owner_value,
                    group_value,
                );
                self.transfer.browser.status = format!("properties loaded for {remote_path}");
                self.shell
                    .set_status(format!("remote properties loaded: {remote_path}"));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::PropertiesUpdated {
                remote_path,
                parent_path,
                properties,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Updated properties for {remote_path}");
                self.transfer.browser.path = parent_path.clone();
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(remote_path.clone());
                self.transfer.browser.selected_remote_paths.clear();
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(remote_path.clone());
                self.transfer.set_remote_path(remote_path.clone());
                if self.transfer.complete_properties_update(
                    job_session_id.as_deref(),
                    &remote_path,
                    properties,
                ) {
                    effects.forget_properties_inputs = true;
                    window.close_nya_dialog(cx);
                }
                self.shell.set_status(format!(
                    "remote properties updated in {parent_path}: {remote_path}"
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::EditorLoaded {
                tab_id,
                remote_path,
                generation,
                file,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Opened {remote_path}");
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer
                    .complete_encoded_editor_load_tab(&tab_id, generation, file);
                self.transfer.browser.status = format!("opened text file {remote_path}");
                self.shell
                    .set_status(format!("remote text file opened: {remote_path}"));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::PreviewLoaded {
                tab_id,
                remote_path,
                generation,
                content,
                format,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Previewed {remote_path}");
                job.summary = None;
                job.progress = None;
                job.control = None;
                // Generation guard inside: a result for a superseded generation
                // (the user refreshed or closed the tab) is dropped.
                if self
                    .transfer
                    .complete_encoded_preview_tab(&tab_id, generation, content, format)
                {
                    effects.notify_app = true;
                }
                self.transfer.browser.status = format!("previewed {remote_path}");
                self.shell
                    .set_status(format!("remote file preview ready: {remote_path}"));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::PdfPageRendered {
                tab_id,
                generation,
                page_index,
                page,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Rendered PDF page {}", page_index + 1);
                job.summary = None;
                job.progress = None;
                job.control = None;
                // Generation guard inside: a page for a superseded generation
                // (refresh/rotate) is discarded rather than cached.
                match page {
                    Ok(page) => {
                        if self
                            .transfer
                            .complete_pdf_page(&tab_id, generation, page_index, page)
                        {
                            effects.notify_app = true;
                        }
                    }
                    Err(_) => {
                        // Clear pending without notifying: an immediate re-render of the
                        // active PDF page would re-enqueue the same failing rasterize job.
                        self.transfer.fail_pdf_page(&tab_id, generation, page_index);
                    }
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::AiFileActionLoaded {
                remote_path,
                action_id,
                action_name,
                prompt,
                file,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Prepared AI action {action_name} for {remote_path}");
                job.summary = None;
                job.progress = None;
                job.control = None;

                if job_session_id.as_deref() == self.session.active_id() {
                    let mut context = self.ai_terminal_context();
                    context.selected_text = file.content;
                    context.cwd = Some(transfer_event_remote_parent_path(&remote_path));
                    let request = AiPreparedRequest {
                        action: AiAction::CustomFileAction,
                        context,
                        source_label: format!("{action_name} · {remote_path}"),
                    };
                    self.set_ai_prompt_draft(prompt, cx);
                    self.ai.prepare_external_request(
                        request,
                        format!(
                            "Loaded {} byte(s) from {remote_path} for AI action {action_name}",
                            file.size
                        ),
                        format!("AI file action ready: {action_name} ({action_id})"),
                        true,
                    );
                    self.ensure_panel_open(NavItem::AiAssistant, cx);
                    self.transfer.browser.status = format!("AI action ready for {remote_path}");
                    self.shell.set_status(format!(
                        "AI assistant opened for remote file: {remote_path}"
                    ));
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::EditorSaved {
                tab_id,
                remote_path,
                generation,
                result,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Saved {remote_path}");
                job.summary = None;
                job.progress = None;
                job.control = None;
                if let Some(outcome) = self
                    .transfer
                    .complete_editor_save_tab(&tab_id, generation, result)
                {
                    self.shell.set_status(match outcome {
                        TransferEditorSaveOutcome::Saved => {
                            format!("remote text file saved: {remote_path}")
                        }
                        TransferEditorSaveOutcome::SavedWithWarning(backup_path) => {
                            t!("fileEditor.backupCleanupWarning", path = backup_path).to_string()
                        }
                        TransferEditorSaveOutcome::Conflict => {
                            format!("remote text save conflict: {remote_path}")
                        }
                        TransferEditorSaveOutcome::SavedAndClosed => {
                            format!("remote text file saved and closed: {remote_path}")
                        }
                    });
                }
                self.transfer.browser.status =
                    format!("text editor save finished for {remote_path}");
            }
            _ => unreachable!("event routed to the wrong transfer domain"),
        }
    }
}
