use std::{io::Read, path::PathBuf, sync::Arc};

use gpui::{Context, PathPromptOptions, RenderImage, Window};
use nyaterm_core::ai::{
    AiAttachment,
    attachments::{self, AttachmentError},
};
use nyaterm_i18n::t;
use nyaterm_preview::{ai_attachment, content::RasterImage};
use nyaterm_store::StoreDomain;
use nyaterm_ui::NyaDialogWindowExt as _;

use super::state::attachments::DraftAttachment;
use crate::{
    features::{NyaTermApp, runtime_jobs::await_blocking_job},
    image_presentation::{image_format_extension, render_image_from_bgra},
};

enum Source {
    Path(PathBuf),
    ClipboardBmp(Vec<u8>),
    ClipboardImage(Vec<u8>),
}

fn render_prepared(
    prepared: Result<(AiAttachment, Option<RasterImage>), AttachmentError>,
    redact: bool,
) -> Result<(AiAttachment, Option<Arc<RenderImage>>), String> {
    let (mut attachment, raster) = prepared.map_err(|error| error.to_string())?;
    if redact {
        attachments::redact(std::slice::from_mut(&mut attachment));
    }
    let image = raster
        .map(|raster| render_image_from_bgra(raster.width, raster.height, &raster.pixels))
        .transpose()?;
    Ok((attachment, image))
}

impl NyaTermApp {
    pub(in crate::features) fn pick_ai_attachments(
        &mut self,
        images: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ai.chat_or_agent_is_running() || self.ai.history_is_pending() {
            return;
        }
        let session = self.ai.chat_session_id().to_owned();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(
                if images {
                    t!("ai.attachImage")
                } else {
                    t!("ai.attachFile")
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let _ = this.update(cx, |app, cx| {
                    if app.ai.chat_session_id() == session {
                        app.add_ai_attachment_paths(paths, images, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(in crate::features) fn add_ai_attachment_paths(
        &mut self,
        paths: Vec<PathBuf>,
        images: bool,
        cx: &mut Context<Self>,
    ) {
        for path in paths.into_iter().take(attachments::MAX_ATTACHMENTS + 1) {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            self.add_ai_attachment_source(name, Source::Path(path), images, cx);
        }
    }

    pub(in crate::features) fn paste_ai_attachment(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(clipboard) = cx.read_clipboard(gpui::ClipboardKind::Standard) else {
            return false;
        };
        for entry in clipboard.into_entries() {
            match entry {
                gpui::ClipboardEntry::ExternalPaths(paths) => {
                    self.add_ai_attachment_paths(paths.paths().to_vec(), false, cx);
                    return true;
                }
                gpui::ClipboardEntry::Image(image) => {
                    let (name, source) = match image.format() {
                        format if format == gpui::ImageFormat::BMP => {
                            ("clipboard.png".into(), Source::ClipboardBmp(image.bytes))
                        }
                        format => (
                            format!("clipboard.{}", image_format_extension(&format)),
                            Source::ClipboardImage(image.bytes),
                        ),
                    };
                    self.add_ai_attachment_source(name, source, true, cx);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn add_ai_attachment_source(
        &mut self,
        name: String,
        source: Source,
        images: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ai.chat_or_agent_is_running()
            || self.ai.history_is_pending()
            || !self.ai.settings_enabled()
        {
            return;
        }
        let id = nyaterm_core::uuid();
        if let Err(error) = self.ai.add_attachment_draft(id.clone(), name.clone()) {
            self.ai.reject_chat_start(error.to_string(), true);
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        }
        let session = self.ai.chat_session_id().to_owned();
        let redact = self.ai.settings_config().redaction_enabled;
        let file_limit = self.ai.settings_config().max_ai_file_size_bytes;
        let task_id = id.clone();
        let task = self
            .blocking_jobs
            .submit_task("ai-attachment-prepare", move |cancel| {
                if cancel.is_cancelled() {
                    return Err("Attachment preparation cancelled".into());
                }
                let prepared = match source {
                    Source::Path(path) => {
                        let mut options = std::fs::OpenOptions::new();
                        options.read(true);
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::OpenOptionsExt as _;
                            // A dropped FIFO must not occupy a worker waiting for a writer.
                            options.custom_flags(libc::O_NONBLOCK);
                        }
                        let file = options.open(path).map_err(|_| "Cannot read attachment")?;
                        let metadata = file.metadata().map_err(|_| "Cannot inspect attachment")?;
                        if !metadata.is_file() {
                            return Err("Only regular files can be attached".into());
                        }
                        if metadata.len() > file_limit {
                            return Err(AttachmentError::ConfiguredSize(file_limit).to_string());
                        }
                        if metadata.len() > attachments::MAX_IMAGE_BYTES as u64 {
                            return Err(AttachmentError::ImageSize.to_string());
                        }
                        let mut bytes = Vec::new();
                        file.take(attachments::MAX_IMAGE_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|_| "Cannot read attachment")?;
                        if bytes.len() > attachments::MAX_IMAGE_BYTES {
                            return Err(AttachmentError::ImageSize.to_string());
                        }
                        if bytes.len() as u64 > file_limit {
                            return Err(AttachmentError::ConfiguredSize(file_limit).to_string());
                        }
                        ai_attachment::prepare(task_id, name, bytes)
                    }
                    Source::ClipboardBmp(bytes) => {
                        ai_attachment::prepare_clipboard_bmp(task_id, name, bytes, file_limit)
                    }
                    Source::ClipboardImage(bytes) => {
                        if bytes.len() as u64 > file_limit {
                            return Err(AttachmentError::ConfiguredSize(file_limit).to_string());
                        }
                        if bytes.len() > attachments::MAX_IMAGE_BYTES {
                            return Err(AttachmentError::ImageSize.to_string());
                        }
                        ai_attachment::prepare(task_id, name, bytes)
                    }
                };
                let prepared = render_prepared(prepared, redact)?;
                if images && !attachments::is_image(&prepared.0) {
                    return Err(AttachmentError::Unsupported.to_string());
                }
                Ok(prepared)
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await.and_then(|value| value);
            let _ = this.update(cx, |app, cx| {
                if app.ai.finish_attachment(&session, &id, result) {
                    app.defer_ai_panel_snapshot_flush(cx);
                }
            });
        })
        .detach();
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn preview_ai_attachment(
        &mut self,
        attachment: AiAttachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = attachment.id.clone();
        let session = self.ai.chat_session_id().to_owned();
        self.ai.set_attachment_preview(Some(DraftAttachment {
            id: id.clone(),
            name: attachment.name.clone(),
            attachment: None,
            thumbnail: None,
            error: None,
        }));
        let app = cx.weak_entity();
        let dialog_session = session.clone();
        let dialog_id = id.clone();
        let return_focus = window.focused(cx);
        window.open_nya_dialog(cx, move |dialog, _, cx| {
            let text = app
                .upgrade()
                .and_then(|app| app.read(cx).ai.attachment_preview_text().cloned());
            let palette = app.upgrade().map(|app| app.read(cx).theme_palette());
            let preview = app
                .upgrade()
                .and_then(|app| {
                    let app = app.read(cx);
                    (app.ai.chat_session_id() == dialog_session)
                        .then(|| app.ai.attachment_preview().cloned())
                        .flatten()
                })
                .filter(|preview| preview.id == dialog_id);
            let title = preview
                .as_ref()
                .map(|item| item.name.clone())
                .unwrap_or_else(|| t!("ai.attachmentUnavailable").to_string());
            let close_app = app.clone();
            let close_session = dialog_session.clone();
            let close_id = dialog_id.clone();
            let return_focus = return_focus.clone();
            dialog
                .title(title)
                .width(720.)
                .content(super::panel::attachments::preview_content(
                    preview.as_ref(),
                    text.as_ref(),
                    palette,
                ))
                .on_close(move |_, window, cx| {
                    if let Some(app) = close_app.upgrade() {
                        app.update(cx, |app, _| {
                            if app.ai.chat_session_id() == close_session
                                && app
                                    .ai
                                    .attachment_preview()
                                    .is_some_and(|p| p.id == close_id)
                            {
                                app.ai.set_attachment_preview(None);
                            }
                        });
                    }
                    if let Some(focus) = &return_focus {
                        window.focus(focus, cx);
                    }
                })
        });
        let store = self.store_blocking_client();
        let task = self
            .blocking_jobs
            .submit_task("ai-attachment-preview", move |_| {
                let attachment = if attachment.content.is_some() {
                    attachment
                } else {
                    store
                        .request_fn(StoreDomain::Ai, move |store| {
                            store.resolve_ai_attachment(attachment)
                        })
                        .map_err(|error| error.to_string())?
                };
                let bytes = attachment
                    .content
                    .as_ref()
                    .ok_or_else(|| t!("ai.attachmentUnavailable").to_string())?
                    .0
                    .to_vec();
                render_prepared(
                    ai_attachment::prepare(attachment.id, attachment.name, bytes),
                    false,
                )
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await.and_then(|value| value);
            let _ = this.update(cx, |app, cx| {
                if app.ai.chat_session_id() != session {
                    return;
                }
                let Some(mut preview) = app.ai.attachment_preview().filter(|p| p.id == id).cloned()
                else {
                    return;
                };
                match result {
                    Ok((attachment, thumbnail)) => {
                        preview.attachment = Some(attachment);
                        preview.thumbnail = thumbnail;
                    }
                    Err(error) => preview.error = Some(error),
                }
                let text = preview
                    .attachment
                    .as_ref()
                    .filter(|attachment| !attachments::is_image(attachment))
                    .and_then(|attachment| attachment.content.as_ref())
                    .and_then(|content| attachments::text(&content.0).ok())
                    .map(|text| {
                        nyaterm_ui::text::NyaTextState::new(
                            nyaterm_ui::text::NyaTextFormat::Plain,
                            text,
                            cx,
                        )
                    });
                app.ai.set_attachment_preview(Some(preview));
                if let Some(text) = text {
                    app.ai.set_attachment_preview_text(text);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
