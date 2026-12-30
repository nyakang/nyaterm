//! Frozen file operations, shared by the workspace and the transfer queue.

use super::clipboard_copy::file_operation_output;
use super::transfer_jobs::TransferProgressEventSender;
use crate::features::NyaTermApp;
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobResult, TransferJobState, TransferJobStatus,
};
use gpui::Context;
use nyaterm_files::file_browser::{
    FileBrowserBackendKind, file_browser_join, file_browser_name, file_browser_parent,
};
pub(in crate::features) use nyaterm_files::operations::{FileMutation, FileTransferOperation};
use nyaterm_files::operations::{
    FileOperationRequest as ServiceRequest, FileTransferRequest, execute_file_operation,
};
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry, SftpTransferControl};
use nyaterm_files::sftp_transfer_types::{SftpDuplicatePolicy, SftpDuplicateResolver};
use nyaterm_i18n::t;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::features) enum FileOperationEndpoint {
    Local,
    Adb(String),
    Mtp(String),
    Session(String),
    /// A saved source with no live session. It must never fall back to local I/O.
    OfflineConnection(String),
}

impl FileOperationEndpoint {
    pub(in crate::features) fn session_id(&self) -> Option<&str> {
        match self {
            Self::Session(id) => Some(id),
            _ => None,
        }
    }

    pub(in crate::features) fn kind(&self) -> FileBrowserBackendKind {
        match self {
            Self::Local => FileBrowserBackendKind::Local,
            Self::Adb(_) => FileBrowserBackendKind::Adb,
            Self::Mtp(_) => FileBrowserBackendKind::Mtp,
            _ => FileBrowserBackendKind::Remote,
        }
    }

    pub(in crate::features) fn replace_session(&mut self, old: &str, new: &str) {
        if self.session_id() == Some(old) {
            *self = Self::Session(new.into());
        }
    }
}

#[derive(Clone)]
pub(in crate::features) struct FileTransferIntent {
    pub source: FileOperationEndpoint,
    pub entries: Vec<SftpFileEntry>,
    pub target: FileOperationEndpoint,
    pub target_directory: RemoteFilePath,
    pub operation: FileTransferOperation,
}

#[derive(Clone)]
pub(in crate::features) struct FileMutationIntent {
    pub endpoint: FileOperationEndpoint,
    pub directory: RemoteFilePath,
    pub mutation: FileMutation,
}

#[derive(Clone)]
pub(in crate::features) enum FileOperationRequest {
    Transfer(FileTransferIntent),
    Mutation(FileMutationIntent),
}

#[derive(Clone)]
pub(in crate::features) struct FileOperationContext {
    pub mtp_generation: Option<u64>,
    pub request: FileOperationRequest,
    pub source_label: String,
    pub target_label: String,
}

impl FileOperationContext {
    pub(in crate::features) fn endpoints(
        &self,
    ) -> (&FileOperationEndpoint, &FileOperationEndpoint) {
        match &self.request {
            FileOperationRequest::Transfer(intent) => (&intent.source, &intent.target),
            FileOperationRequest::Mutation(intent) => (&intent.endpoint, &intent.endpoint),
        }
    }

    pub(in crate::features) fn replace_session(&mut self, old: &str, new: &str) {
        match &mut self.request {
            FileOperationRequest::Transfer(intent) => {
                intent.source.replace_session(old, new);
                intent.target.replace_session(old, new);
            }
            FileOperationRequest::Mutation(intent) => intent.endpoint.replace_session(old, new),
        }
    }

    pub(in crate::features) fn action_key(&self) -> &'static str {
        match &self.request {
            FileOperationRequest::Transfer(intent) => match intent.operation {
                FileTransferOperation::Copy => "fileManager.copy",
                FileTransferOperation::Move => "fileManager.move",
            },
            FileOperationRequest::Mutation(intent) => match &intent.mutation {
                FileMutation::Delete(_) => "fileExplorer.delete",
                FileMutation::CreateDirectory(_) => "fileExplorer.newFolder",
                FileMutation::CreateFile(_) => "fileExplorer.newFile",
                FileMutation::Rename { .. } => "fileExplorer.cmRename",
            },
        }
    }

    pub(in crate::features) fn can_pause(&self) -> bool {
        matches!(self.request, FileOperationRequest::Transfer(_))
            && !matches!(
                self.endpoints(),
                (FileOperationEndpoint::Mtp(_), _) | (_, FileOperationEndpoint::Mtp(_))
            )
    }

    pub(in crate::features) fn is_delete(&self) -> bool {
        matches!(
            &self.request,
            FileOperationRequest::Mutation(FileMutationIntent {
                mutation: FileMutation::Delete(_),
                ..
            })
        )
    }
}

impl NyaTermApp {
    pub(in crate::features) fn submit_file_transfer(
        &mut self,
        _origin: String,
        intent: FileTransferIntent,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            (&intent.source, &intent.target),
            (FileOperationEndpoint::Mtp(_), _) | (_, FileOperationEndpoint::Mtp(_))
        ) && (intent.operation != FileTransferOperation::Copy
            || !matches!(
                (&intent.source, &intent.target),
                (FileOperationEndpoint::Mtp(_), FileOperationEndpoint::Local)
                    | (FileOperationEndpoint::Local, FileOperationEndpoint::Mtp(_))
            ))
        {
            self.shell
                .set_status(nyaterm_android::mtp::ErrorCode::Unsupported.to_string());
            cx.notify();
            return;
        }
        // Each queue item retains its own source. A failed item can be retried
        // without replaying siblings that already completed (especially moves).
        let FileTransferIntent {
            source,
            entries,
            target,
            target_directory,
            operation,
        } = intent;
        if entries.is_empty() {
            self.report_transfer_entry_error(
                "file-operation",
                source.kind(),
                &nyaterm_files::file_browser::FileTransferEntryError::NoSelection.into(),
                cx,
            );
            return;
        }
        for entry in entries {
            let item = FileTransferIntent {
                source: source.clone(),
                entries: vec![entry],
                target: target.clone(),
                target_directory: target_directory.clone(),
                operation,
            };
            let context = FileOperationContext {
                mtp_generation: None,
                source_label: self.endpoint_label(&item.source),
                target_label: self.endpoint_label(&item.target),
                request: FileOperationRequest::Transfer(item),
            };
            self.enqueue_file_operation(context, None, cx);
        }
    }

    pub(in crate::features) fn submit_file_mutation(
        &mut self,
        _origin: String,
        intent: FileMutationIntent,
        cx: &mut Context<Self>,
    ) {
        if matches!(intent.endpoint, FileOperationEndpoint::Mtp(_))
            && !matches!(intent.mutation, FileMutation::CreateDirectory(_))
        {
            self.shell
                .set_status(nyaterm_android::mtp::ErrorCode::Unsupported.to_string());
            cx.notify();
            return;
        }
        let label = self.endpoint_label(&intent.endpoint);
        self.enqueue_file_operation(
            FileOperationContext {
                mtp_generation: None,
                source_label: label.clone(),
                target_label: label,
                request: FileOperationRequest::Mutation(intent),
            },
            None,
            cx,
        );
    }

    fn enqueue_file_operation(
        &mut self,
        mut context: FileOperationContext,
        retry: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (source, target) = context.endpoints();
        let (source, target) = (source.clone(), target.clone());
        let services = self
            .file_browser_service_for_endpoint(&source)
            .and_then(|source_service| {
                self.file_browser_service_for_endpoint(&target)
                    .map(|target_service| (source_service, target_service))
            });
        let (source_service, target_service) = match services {
            Ok(services) => services,
            Err(error) => {
                self.report_transfer_entry_error("file-operation", source.kind(), &error, cx);
                return;
            }
        };
        let mtp_generation = [&source_service, &target_service]
            .into_iter()
            .find_map(|service| {
                if let nyaterm_files::file_browser::FileBrowserService::Mtp(service) = service {
                    Some(service.client.generation())
                } else {
                    None
                }
            });
        if context.mtp_generation.is_some() && context.mtp_generation != mtp_generation {
            self.report_transfer_entry_error(
                "file-operation",
                source.kind(),
                &nyaterm_android::mtp::Error::Disconnected.into(),
                cx,
            );
            return;
        }
        context.mtp_generation = mtp_generation;
        let (source_path, target_path, parent, name) = match &context.request {
            FileOperationRequest::Transfer(intent) => {
                let Some(entry) = intent.entries.first() else {
                    return;
                };
                let name = file_browser_name(source_service.kind(), &entry.path);
                let target = file_browser_join(
                    target_service.kind(),
                    &intent.target_directory.display_path,
                    &name,
                );
                (
                    entry.path.clone(),
                    target,
                    intent.target_directory.display_path.clone(),
                    entry.name.clone(),
                )
            }
            FileOperationRequest::Mutation(intent) => {
                let (path, name) = match &intent.mutation {
                    FileMutation::Delete(path) => (
                        path.display_path.clone(),
                        t!("fileExplorer.delete").to_string(),
                    ),
                    FileMutation::CreateDirectory(name) | FileMutation::CreateFile(name) => (
                        file_browser_join(
                            source_service.kind(),
                            &intent.directory.display_path,
                            name,
                        ),
                        name.clone(),
                    ),
                    FileMutation::Rename { source, name } => {
                        (source.display_path.clone(), name.clone())
                    }
                };
                (
                    path.clone(),
                    path,
                    intent.directory.display_path.clone(),
                    name,
                )
            }
        };
        let (source_endpoint, target_endpoint) = context.endpoints();
        self.transfer
            .directory_browser
            .invalidate_endpoint(source_endpoint);
        self.transfer
            .directory_browser
            .invalidate_endpoint(target_endpoint);
        let id = retry.unwrap_or_else(|| self.transfer.next_transfer_job_id("file-operation"));
        let control = SftpTransferControl::new();
        let kind = TransferJobKind::SendTo {
            source_path,
            target_session_id: target.session_id().unwrap_or("local").into(),
            target_path,
            target_parent_path: parent,
        };
        if let Some(job) = self.transfer.transfer_job_mut(&id) {
            job.kind = kind;
            job.status = TransferJobStatus::Running;
            job.progress = None;
            job.summary = None;
            job.speed.reset();
            job.control = Some(control.clone());
            job.detail = t!("fileTransfer.transferring").to_string();
        } else {
            self.transfer.enqueue_transfer_job(TransferJobState {
                source_type: match &context.request {
                    FileOperationRequest::Transfer(intent) => {
                        intent.entries.first().map(|entry| entry.file_type)
                    }
                    _ => None,
                },
                id: id.clone(),
                session_id: source.session_id().map(str::to_string),
                kind,
                status: TransferJobStatus::Running,
                detail: t!("fileTransfer.transferring").to_string(),
                created_at_ms: TransferJobState::now_ms(),
                display_name: name,
                entries: Vec::new(),
                summary: None,
                progress: None,
                control: Some(control.clone()),
                speed: Default::default(),
            });
        }
        if let FileOperationRequest::Transfer(intent) = &context.request
            && intent.operation == FileTransferOperation::Move
            && let Some(entry) = intent.entries.first()
            && let Some(clipboard) = self.transfer.file_clipboard()
            && clipboard.cut
            && clipboard.source == intent.source
            && clipboard
                .entries
                .iter()
                .any(|item| item.identity_key() == entry.identity_key())
        {
            self.transfer
                .track_cut_job(id.clone(), clipboard.generation, entry.identity_key());
        }
        self.transfer
            .track_file_operation(id.clone(), context.clone());
        let moving = matches!(&context.request, FileOperationRequest::Transfer(i) if i.operation == FileTransferOperation::Move);
        let policy = if moving {
            SftpDuplicatePolicy::Skip
        } else {
            if matches!(
                context.endpoints(),
                (FileOperationEndpoint::Mtp(_), _) | (_, FileOperationEndpoint::Mtp(_))
            ) {
                SftpDuplicatePolicy::Ask
            } else {
                self.transfer.duplicate_policy()
            }
        };
        let resolver = (policy == SftpDuplicatePolicy::Ask).then(|| {
            self.session.prompt_duplicate_broker() as std::sync::Arc<dyn SftpDuplicateResolver>
        });
        let options = crate::features::transfers::transfer_options::path_options(
            policy,
            resolver,
            self.sftp_transfer_options(),
        );
        let options = self.transfer.transfer_job_retry_path_options(&id, options);
        let tx = self.transfer.transfer_event_sender();
        self.submit_bulk_transfer_job("file-operation", id.clone(), tx.clone(), move || {
            let mut progress = TransferProgressEventSender::new(id.clone(), tx.clone());
            let target_session_id = context.request.endpoints_target_session_id();
            let android = matches!(
                source_service,
                nyaterm_files::file_browser::FileBrowserService::Adb(_)
            ) || matches!(
                target_service,
                nyaterm_files::file_browser::FileBrowserService::Adb(_)
            );
            let backend = if android {
                FileBrowserBackendKind::Adb
            } else {
                target_service.kind()
            };
            let cancelled = control.clone();
            if let FileOperationRequest::Transfer(intent) = &context.request
                && let Some(entry) = intent.entries.first()
                && let Ok(properties) = source_service.remote_file_properties(&entry.remote_path())
            {
                let _ = tx.unbounded_send(TransferJobResult {
                    id: id.clone(),
                    event: TransferJobEvent::SourceType(properties.file_type),
                });
            }
            let options = if matches!(
                source_service,
                nyaterm_files::file_browser::FileBrowserService::Ftp(_)
            ) || matches!(
                target_service,
                nyaterm_files::file_browser::FileBrowserService::Ftp(_)
            ) {
                options.with_ftp_capabilities(matches!(
                    target_service,
                    nyaterm_files::file_browser::FileBrowserService::Ftp(_)
                ))
            } else {
                options
            };
            let result = context
                .request
                .into_service_request()
                .map_err(anyhow::Error::msg)
                .and_then(|request| {
                    execute_file_operation(
                        request,
                        source_service,
                        target_service,
                        control,
                        options,
                        move |value| progress.send(value),
                    )
                    .map(|result| file_operation_output(result, target_session_id))
                })
                .map_err(|error| {
                    // Cancellation must not hide paths that need manual recovery.
                    if matches!(
                        error.downcast_ref::<nyaterm_files::ftp::FtpError>(),
                        Some(nyaterm_files::ftp::FtpError::RecoveryRequired { .. })
                    ) {
                        error
                    } else if cancelled.is_cancelled() {
                        anyhow::Error::new(nyaterm_android::error::AdbError::Cancelled)
                    } else if android {
                        error.context(nyaterm_files::adb::AdbFileError)
                    } else {
                        error
                    }
                });
            if let Err(error) = &result {
                crate::features::android::labels::log_file_error(
                    "file-operation",
                    backend,
                    &id,
                    error,
                );
            }
            let _ = tx.unbounded_send(TransferJobResult {
                id,
                event: TransferJobEvent::FileFinished(result),
            });
        });
        cx.notify();
    }

    pub(in crate::features) fn retry_file_operation(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(context) = self.transfer.file_operation(id).cloned() else {
            return false;
        };
        if self.transfer.transfer_job(id).is_some_and(|job| {
            matches!(
                job.status,
                TransferJobStatus::Failed | TransferJobStatus::Cancelled
            )
        }) {
            self.enqueue_file_operation(context, Some(id.into()), cx);
        }
        true
    }

    /// File-operation completion does not borrow the active sidebar's context.
    /// Directory reload failures are independent from the successful operation.
    pub(in crate::features) fn finish_file_operation(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(context) = self.transfer.file_operation(id).cloned() else {
            return;
        };
        let mut directories = Vec::new();
        match context.request {
            FileOperationRequest::Transfer(intent) => {
                if let Some(entry) = intent.entries.first() {
                    let parent = if intent.source.kind() == FileBrowserBackendKind::Remote {
                        entry.remote_path().parent().ok()
                    } else {
                        Some(RemoteFilePath::new(file_browser_parent(
                            intent.source.kind(),
                            &entry.path,
                        )))
                    };
                    if let Some(parent) = parent {
                        directories.push((intent.source.clone(), parent));
                    }
                }
                directories.push((intent.target, intent.target_directory));
            }
            FileOperationRequest::Mutation(intent) => {
                directories.push((intent.endpoint, intent.directory))
            }
        }
        for (endpoint, path) in directories {
            self.refresh_file_manager_directory(&endpoint, &path, cx);
        }
        self.release_unreferenced_hidden_sessions(cx);
    }
}

impl FileOperationRequest {
    fn endpoints_target_session_id(&self) -> String {
        let target = match self {
            Self::Transfer(intent) => &intent.target,
            Self::Mutation(intent) => &intent.endpoint,
        };
        target.session_id().unwrap_or("local").into()
    }

    fn into_service_request(self) -> Result<ServiceRequest, String> {
        Ok(match self {
            Self::Transfer(intent) => ServiceRequest::Transfer(FileTransferRequest {
                same_endpoint: intent.source == intent.target,
                entry: intent
                    .entries
                    .into_iter()
                    .next()
                    .ok_or("no source selected")?,
                target_directory: intent.target_directory,
                operation: intent.operation,
            }),
            Self::Mutation(intent) => ServiceRequest::Mutation {
                directory: intent.directory,
                mutation: intent.mutation,
            },
        })
    }
}
