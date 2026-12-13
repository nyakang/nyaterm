use super::CapabilityRequest;
use super::rpc::to_value_string;
use crate::features::NyaTermApp;
use crate::features::mcp::server::rpc_failure;
use crate::features::runtime_jobs::await_blocking_result;
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui::Context;
use nyaterm_core::capabilities::CapabilityScopeSnapshot;
use nyaterm_files::sftp::SftpFileEntry as TransportFileEntry;
use nyaterm_mcp_protocol::{
    MAX_IMAGE_READ_BYTES, MutationResult, PathArgs, SftpChmodArgs, SftpFileEntry, SftpHomeResult,
    SftpMkdirArgs, SftpReadImageResult, SftpReadTextArgs, SftpReadTextResult, SftpRenameArgs,
    SftpStatResult, SftpWriteTextArgs, SftpWriteTextResult, tool,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

impl NyaTermApp {
    pub(super) fn dispatch_mcp_sftp_read(
        &mut self,
        request: CapabilityRequest,
        _scope: &CapabilityScopeSnapshot,
        cx: &mut Context<Self>,
    ) {
        let prepared = match self.prepare_mcp_file_service(&request) {
            Ok(service) => service,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        let tool_name = request.tool.clone();
        let arguments = request.arguments;
        let cancellation = request.cancellation;
        let task = self.blocking_jobs.submit_task("mcp-sftp-read", move |_| {
            if cancellation.is_cancelled() {
                return Err("The MCP request was cancelled.".to_string());
            }
            let (service, _connection_lease) = prepared.open(&cancellation)?;
            if cancellation.is_cancelled() {
                return Err("The MCP request was cancelled.".to_string());
            }
            let value: Result<Value, String> = match tool_name.as_str() {
                tool::SFTP_HOME => to_value_string(SftpHomeResult {
                    path: service.home_dir().map_err(|error| error.to_string())?,
                }),
                tool::SFTP_LIST => {
                    let args = serde_json::from_value::<PathArgs>(arguments)
                        .map_err(|error| error.to_string())?;
                    let entries = service
                        .list_dir(&args.path)
                        .map_err(|error| error.to_string())?
                        .into_iter()
                        .map(map_file_entry)
                        .collect::<Vec<_>>();
                    to_value_string(entries)
                }
                tool::SFTP_STAT => {
                    let args = serde_json::from_value::<PathArgs>(arguments)
                        .map_err(|error| error.to_string())?;
                    let value = service
                        .file_properties(&args.path)
                        .map_err(|error| error.to_string())?;
                    let is_dir = value.is_directory();
                    to_value_string(SftpStatResult {
                        name: value.name,
                        is_dir,
                        is_symlink: value.file_type == nyaterm_files::sftp::SftpFileType::Symlink,
                        symlink_target: None,
                        size: value.size.unwrap_or(0),
                        permissions: permissions(value.permissions),
                        owner: value.owner,
                        group: value.group,
                        uid: value
                            .uid
                            .map_or_else(String::new, |value| value.to_string()),
                        gid: value
                            .gid
                            .map_or_else(String::new, |value| value.to_string()),
                        mtime: value.modified_at.map_or(0, u64::from),
                        atime: value.accessed_at.map_or(0, u64::from),
                    })
                }
                tool::SFTP_READ_IMAGE => {
                    let args = serde_json::from_value::<PathArgs>(arguments)
                        .map_err(|error| error.to_string())?;
                    let properties = service
                        .file_properties(&args.path)
                        .map_err(|error| error.to_string())?;
                    if properties.file_type != nyaterm_files::sftp::SftpFileType::File {
                        return Err("Expected a regular image file.".into());
                    }
                    let size = properties
                        .size
                        .filter(|size| (1..=u64::from(MAX_IMAGE_READ_BYTES)).contains(size))
                        .ok_or("Expected a nonempty image of known size up to 1 MiB.")?;
                    // Bound the read even if the file grows after stat.
                    let token = cancellation.clone();
                    let bytes = service
                        .read_chunk(
                            &args.path,
                            0,
                            (size as u32 + 1).min(MAX_IMAGE_READ_BYTES),
                            std::sync::Arc::new(move || token.is_cancelled()),
                        )
                        .map_err(|error| error.to_string())?;
                    if bytes.len() as u64 != size {
                        return Err("Image size changed during read.".into());
                    }
                    let mime = nyaterm_preview::ai_attachment::static_image_mime(&bytes).map_err(
                        |_| "Expected a valid static PNG, JPEG or WebP image up to 16 megapixels.",
                    )?;
                    to_value_string(SftpReadImageResult {
                        mime_type: mime.into(),
                        data: STANDARD.encode(bytes),
                    })
                }
                tool::SFTP_READ_TEXT => {
                    let args = serde_json::from_value::<SftpReadTextArgs>(arguments)
                        .map_err(|error| error.to_string())?;
                    let file = service
                        .read_text_file(
                            &args.path,
                            args.max_bytes
                                .unwrap_or(nyaterm_mcp_protocol::MAX_TEXT_READ_BYTES),
                        )
                        .map_err(|error| error.to_string())?;
                    let content_hash = hex::encode(Sha256::digest(file.content.as_bytes()));
                    to_value_string(SftpReadTextResult {
                        path: file.path,
                        content: file.content,
                        size: file.size,
                        mtime: file.modified_at,
                        mtime_nanos: None,
                        content_hash,
                    })
                }
                _ => Err("Unknown SFTP read tool.".to_string()),
            };
            if cancellation.is_cancelled() {
                Err("The MCP request was cancelled.".to_string())
            } else {
                value
            }
        });
        let reply = request.reply;
        cx.spawn(async move |_this, _cx| {
            let result = await_blocking_result(task)
                .await
                .map_err(|error| rpc_failure("execution_failed", &error));
            let _ = reply.send(result);
        })
        .detach();
    }

    pub(super) fn dispatch_mcp_sftp_mutation(
        &mut self,
        request: CapabilityRequest,
        _scope: &CapabilityScopeSnapshot,
        cx: &mut Context<Self>,
    ) {
        let prepared = match self.prepare_mcp_file_service(&request) {
            Ok(service) => service,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        let tool_name = request.tool.clone();
        let arguments = request.arguments;
        let cancellation = request.cancellation;
        let task = self
            .blocking_jobs
            .submit_task("mcp-sftp-mutation", move |_| {
                if cancellation.is_cancelled() {
                    return Err("The MCP request was cancelled.".to_string());
                }
                let (service, _connection_lease) = prepared.open(&cancellation)?;
                if cancellation.is_cancelled() { return Err("The MCP request was cancelled.".to_string()); }
                let value: Result<Value, String> = match tool_name.as_str() {
                    tool::SFTP_WRITE_TEXT => {
                        let args = serde_json::from_value::<SftpWriteTextArgs>(arguments)
                            .map_err(|error| error.to_string())?;
                        let force = args.force.unwrap_or(false);
                        let result = if let Some(expected_hash) = args.expected_hash.as_deref() {
                            let current = service
                                .read_text_file(
                                    &args.path,
                                    nyaterm_mcp_protocol::MAX_TEXT_WRITE_BYTES as u64,
                                )
                                .map_err(|error| error.to_string())?;
                            let actual_hash =
                                hex::encode(Sha256::digest(current.content.as_bytes()));
                            let metadata_matches =
                                args.expected_size.is_none_or(|size| size == current.size)
                                    && args
                                        .expected_mtime
                                        .is_none_or(|mtime| mtime == current.modified_at);
                            if !actual_hash.eq_ignore_ascii_case(expected_hash) || !metadata_matches
                            {
                                nyaterm_files::remote_file::RemoteTextWriteResult::Conflict
                            } else {
                                let revision = nyaterm_files::remote_file::RemoteTextRevision::from_bytes(
                                    current.content.as_bytes(),
                                    nyaterm_files::remote_file::RemoteTextMetadata {
                                        size: current.size,
                                        modified_at: Some(current.modified_at),
                                    },
                                );
                                service
                                    .write_text_document_path(
                                        &nyaterm_files::sftp::RemoteFilePath::new(&args.path),
                                        &args.content,
                                        Some(&revision),
                                        force,
                                    )
                                    .map_err(|error| error.to_string())?
                            }
                        } else {
                            match service
                                .write_text_file(
                                    &args.path,
                                    &args.content,
                                    args.expected_mtime,
                                    args.expected_size,
                                    force,
                                )
                                .map_err(|error| error.to_string())?
                            {
                                nyaterm_files::sftp::SftpWriteTextResult::Saved {
                                    modified_at,
                                    size,
                                } => nyaterm_files::remote_file::RemoteTextWriteResult::Saved {
                                    revision: nyaterm_files::remote_file::RemoteTextRevision::from_bytes(
                                        args.content.as_bytes(),
                                        nyaterm_files::remote_file::RemoteTextMetadata {
                                            size,
                                            modified_at: Some(modified_at),
                                        },
                                    ),
                                },
                                nyaterm_files::sftp::SftpWriteTextResult::Conflict { .. } => {
                                    nyaterm_files::remote_file::RemoteTextWriteResult::Conflict
                                }
                            }
                        };
                        match result {
                            nyaterm_files::remote_file::RemoteTextWriteResult::Saved { revision } => {
                                to_value_string(SftpWriteTextResult {
                                    status: "saved".to_string(),
                                    mtime: revision.metadata.modified_at,
                                    size: Some(revision.metadata.size),
                                    mtime_nanos: None,
                                    content_hash: Some(hex::encode(revision.content_sha256)),
                                    backup_path: None,
                                })
                            }
                            nyaterm_files::remote_file::RemoteTextWriteResult::SavedWithBackup {
                                revision,
                                backup_path,
                            } => to_value_string(SftpWriteTextResult {
                                status: "saved_with_backup".to_string(),
                                mtime: revision.metadata.modified_at,
                                size: Some(revision.metadata.size),
                                mtime_nanos: None,
                                content_hash: Some(hex::encode(revision.content_sha256)),
                                backup_path: Some(backup_path),
                            }),
                            nyaterm_files::remote_file::RemoteTextWriteResult::Conflict => {
                                to_value_string(SftpWriteTextResult {
                                    status: "conflict".to_string(),
                                    mtime: None,
                                    size: None,
                                    mtime_nanos: None,
                                    content_hash: None,
                                    backup_path: None,
                                })
                            }
                        }
                    }
                    tool::SFTP_MKDIR => {
                        let args = serde_json::from_value::<SftpMkdirArgs>(arguments)
                            .map_err(|error| error.to_string())?;
                        service
                            .create_dir_path(&args.path, parse_remote_mode(args.mode.as_deref())?)
                            .map_err(|error| error.to_string())?;
                        to_value_string(MutationResult {
                            created: Some(true),
                            renamed: None,
                            deleted: None,
                            changed: None,
                        })
                    }
                    tool::SFTP_RENAME => {
                        let args = serde_json::from_value::<SftpRenameArgs>(arguments)
                            .map_err(|error| error.to_string())?;
                        service
                            .rename_path(&args.old_path, &args.new_path)
                            .map_err(|error| error.to_string())?;
                        to_value_string(MutationResult {
                            created: None,
                            renamed: Some(true),
                            deleted: None,
                            changed: None,
                        })
                    }
                    tool::SFTP_DELETE => {
                        let args = serde_json::from_value::<PathArgs>(arguments)
                            .map_err(|error| error.to_string())?;
                        service
                            .delete_path(&args.path)
                            .map_err(|error| error.to_string())?;
                        to_value_string(MutationResult {
                            created: None,
                            renamed: None,
                            deleted: Some(true),
                            changed: None,
                        })
                    }
                    tool::SFTP_CHMOD => {
                        let args = serde_json::from_value::<SftpChmodArgs>(arguments)
                            .map_err(|error| error.to_string())?;
                        service
                            .update_path_attributes(
                                &args.path,
                                nyaterm_files::sftp::SftpAttributeUpdate {
                                    symlink_target: None,
                                    mode: Some(
                                        parse_remote_mode(Some(&args.mode))?
                                            .ok_or_else(|| "mode is required".to_string())?,
                                    ),
                                    owner: None,
                                    group: None,
                                    recursive: false,
                                },
                            )
                            .map_err(|error| error.to_string())?;
                        to_value_string(MutationResult {
                            created: None,
                            renamed: None,
                            deleted: None,
                            changed: Some(true),
                        })
                    }
                    _ => Err("Unknown SFTP mutation tool.".to_string()),
                };
                if cancellation.is_cancelled() {
                    Err("The MCP request was cancelled.".to_string())
                } else {
                    value
                }
            });
        let reply = request.reply;
        cx.spawn(async move |_this, _cx| {
            let result = await_blocking_result(task)
                .await
                .map_err(|error| rpc_failure("execution_failed", &error))
                .and_then(|value| {
                    if value.get("status").and_then(Value::as_str) == Some("conflict") {
                        Err(rpc_failure(
                            "conflict",
                            "The remote file changed before the MCP write completed.",
                        ))
                    } else {
                        Ok(value)
                    }
                });
            let _ = reply.send(result);
        })
        .detach();
    }
}

fn map_file_entry(entry: TransportFileEntry) -> SftpFileEntry {
    let is_dir = entry.is_directory();
    let is_symlink = entry.is_symlink();
    SftpFileEntry {
        name: entry.name,
        is_dir,
        is_symlink,
        size: entry.size.unwrap_or(0),
        permissions: permissions(entry.permissions),
        owner: entry.owner,
        group: entry.group,
        mtime: entry.modified_at.map_or(0, u64::from),
        raw_path_token: entry.raw_path_token,
    }
}

fn parse_remote_mode(mode: Option<&str>) -> Result<Option<u32>, String> {
    mode.map(|mode| {
        let mode = mode.trim().strip_prefix("0o").unwrap_or(mode.trim());
        u32::from_str_radix(mode, 8).map_err(|error| error.to_string())
    })
    .transpose()
}

fn permissions(mode: Option<u32>) -> String {
    mode.map_or_else(String::new, |mode| format!("{:04o}", mode & 0o7777))
}
