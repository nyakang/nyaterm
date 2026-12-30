use std::{io::Write, path::PathBuf};

use gpui::{ClipboardEntry, Context, Image};
use nyaterm_core::terminal::file_drop::format_pasted_paths;
use nyaterm_files::file_browser::FileBrowserService;
use nyaterm_files::sftp::SftpTransferControl;
use nyaterm_i18n::t;

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::image_presentation::image_format_extension;
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobResult, TransferJobState,
    TransferJobStatus,
};

pub(super) enum ClipboardContent {
    Files(Vec<PathBuf>),
    Image(Image),
    Text(String),
}

pub(super) fn clipboard_content(entries: &[ClipboardEntry], enabled: bool) -> ClipboardContent {
    let mut paths = Vec::new();
    let mut image = None;
    let mut text = String::new();
    // ClipboardItem::text synthesizes text from external paths, bypassing the setting.
    for entry in entries {
        match entry {
            ClipboardEntry::ExternalPaths(files) if enabled => {
                paths.extend_from_slice(files.paths())
            }
            ClipboardEntry::Image(data) if enabled && image.is_none() => image = Some(data),
            ClipboardEntry::String(value) => text.push_str(&value.text),
            _ => {}
        }
    }
    if !paths.is_empty() {
        ClipboardContent::Files(paths)
    } else if let Some(image) = image {
        ClipboardContent::Image(image.clone())
    } else {
        ClipboardContent::Text(text)
    }
}

// GPUI's X11 clipboard reader exposes images and strings, but not text/uri-list.
// Only an OS file offer authorizes file access, never a path parsed from plain text.
#[cfg(target_os = "linux")]
fn linux_clipboard_files(text: &str) -> Option<Vec<PathBuf>> {
    let paths = arboard::Clipboard::new().ok()?.get().file_list().ok()?;
    if paths.is_empty() || !paths.iter().all(|path| path.is_absolute()) {
        return None;
    }
    // Do not upload a different selection if the clipboard changed during the probe.
    if !text.is_empty()
        && !text
            .lines()
            .map(|line| {
                if line.starts_with("file://") {
                    url::Url::parse(line).ok()?.to_file_path().ok()
                } else {
                    Some(PathBuf::from(line))
                }
            })
            .eq(paths.iter().cloned().map(Some))
    {
        return None;
    }
    Some(paths)
}

fn prepare_files(
    mut paths: Vec<PathBuf>,
    image: Option<Image>,
    remote: bool,
) -> Result<(Vec<PathBuf>, Option<tempfile::TempPath>), String> {
    let failure = || t!("terminal.clipboardImageFailed").to_string();
    if let Some(image) = image {
        if image.bytes.len() > 32 * 1024 * 1024 {
            return Err(failure());
        }
        let mut file = tempfile::Builder::new()
            .prefix("nyaterm-clipboard-")
            .suffix(&format!(".{}", image_format_extension(&image.format)))
            .tempfile()
            .map_err(|_| failure())?;
        file.write_all(&image.bytes).map_err(|_| failure())?;
        let temp = file.into_temp_path();
        if remote {
            paths.push(temp.to_path_buf());
            return Ok((paths, Some(temp)));
        }
        paths.push(temp.keep().map_err(|_| failure())?);
    }
    if remote {
        for path in &paths {
            let metadata = path.metadata().map_err(|_| failure())?;
            if metadata.is_dir() {
                return Err(t!("terminal.clipboardFoldersUnsupported").to_string());
            }
            if !metadata.is_file()
                || path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_none_or(|name| name.chars().any(char::is_control))
            {
                return Err(failure());
            }
        }
    }
    Ok((paths, None))
}

impl NyaTermApp {
    #[cfg(target_os = "linux")]
    pub(super) fn paste_linux_file_offer(
        &mut self,
        id: String,
        instance: u64,
        text: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let jobs = self.blocking_jobs.clone();
        cx.spawn_in(window, async move |this, cx| {
            let original = text.clone();
            let paths = await_blocking_job(jobs.submit_task("clipboard-file-offer", move |_| {
                linux_clipboard_files(&original)
            }))
            .await
            .ok()
            .flatten();
            let _ =
                this.update_in(cx, |app, window, cx| {
                    if app.security.screen_locked()
                        || app.session.active_id() != Some(id.as_str())
                        || app.session.input_instance(&id) != Some(instance)
                        || !app.settings.summary().terminal_paste_image_as_path
                        || app.active_workspace_tab().is_some_and(|key| {
                            !crate::models::WorkspaceTabId::from_layout_key(&key).is_session()
                        })
                    {
                        return;
                    }
                    if let Some(paths) = paths {
                        if app.session.session_info(&id).is_some_and(|info| {
                            info.kind == nyaterm_transport::SessionKind::LocalPty
                        }) {
                            app.insert_local_paths(id, &paths, cx);
                        } else {
                            app.paste_clipboard_files(id, paths, None, cx);
                        }
                    } else {
                        app.paste_terminal_text(text, window, cx);
                    }
                });
        })
        .detach();
    }

    pub(super) fn insert_local_paths(
        &mut self,
        id: String,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        let text = paths
            .iter()
            .map(|path| path.to_str())
            .collect::<Option<Vec<_>>>()
            .and_then(|paths| {
                format_pasted_paths(
                    paths.into_iter(),
                    self.command_suggestion_context(&id).dialect,
                    true,
                )
            });
        if let Some(text) = text {
            self.send_terminal_input_to_session(id, text.into_bytes(), cx);
        } else {
            self.clipboard_failure(t!("terminal.clipboardImageFailed").to_string(), cx);
        }
    }

    pub(super) fn paste_clipboard_files(
        &mut self,
        id: String,
        paths: Vec<PathBuf>,
        image: Option<Image>,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.session.input_instance(&id) else {
            return;
        };
        let remote = match self.file_browser_service_for_session(&id) {
            Ok(FileBrowserService::Local(_)) => None,
            Ok(FileBrowserService::Remote(service)) => Some(service),
            _ => {
                self.clipboard_failure(t!("terminal.clipboardImageFailed").to_string(), cx);
                return;
            }
        };
        let cwd = self
            .session
            .cwd(&id)
            .filter(|cwd| cwd.starts_with('/'))
            .map(str::to_owned);
        let jobs = self.blocking_jobs.clone();
        let options = self.sftp_transfer_options();
        let events = self.transfer.transfer_event_sender();
        cx.spawn(async move |this, cx| {
            let resolver = remote.clone();
            let prepared = await_blocking_job(jobs.submit_task("clipboard-files", move |_| {
                let (paths, staging) = prepare_files(paths, image, resolver.is_some())?;
                let directory = match resolver {
                    Some(service) => cwd
                        .or_else(|| service.home_dir().ok())
                        .filter(|dir| dir.starts_with('/') && !dir.chars().any(char::is_control))
                        .ok_or_else(|| t!("terminal.clipboardImageFailed").to_string())?,
                    None => String::new(),
                };
                Ok((paths, staging, directory))
            }))
            .await
            .and_then(|result| result);
            let (paths, mut temporary_image, directory) = match prepared {
                Ok(files) => files,
                Err(error) => {
                    let _ = this.update(cx, |app, cx| app.clipboard_failure(error, cx));
                    return;
                }
            };
            let valid = |app: &Self| {
                !app.security.screen_locked() && app.session.input_instance(&id) == Some(instance)
            };
            let Some(service) = remote else {
                let _ = this.update(cx, |app, cx| {
                    if valid(app) {
                        app.insert_local_paths(id.clone(), &paths, cx);
                    }
                });
                return;
            };
            let mut uploaded = Vec::new();
            for path in paths {
                let Some(name) = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
                else {
                    return;
                };
                let target = format!("{}/{}", directory.trim_end_matches('/'), name);
                let control = SftpTransferControl::new();
                let Ok(Some(job)) = this.update(cx, |app, cx| {
                    if !valid(app) {
                        return None;
                    }
                    Some(app.enqueue_clipboard_upload(&id, &path, &target, name, &control, cx))
                }) else {
                    return;
                };
                let worker = control.clone();
                let options = options.clone();
                let service = service.clone();
                let progress_tx = events.clone();
                let progress_id = job.clone();
                let staging = temporary_image.take();
                let result = await_blocking_job(jobs.submit_task("clipboard-upload", move |_| {
                    // Keep the image alive through retries and unlink it on this worker.
                    let _staging = staging;
                    let summary = service.upload_sftp_file_renaming_duplicates(
                        path,
                        &target,
                        worker,
                        options,
                        move |progress| {
                            let _ = progress_tx.unbounded_send(TransferJobResult {
                                id: progress_id.clone(),
                                event: TransferJobEvent::Progress(progress),
                            });
                        },
                    )?;
                    anyhow::ensure!(!summary.skipped, "Upload skipped");
                    Ok::<_, anyhow::Error>(summary)
                }))
                .await
                .and_then(|result| result.map_err(|error| error.to_string()));
                let failed = result.is_err();
                let output = result.map(|summary| {
                    uploaded.push(summary.remote_path.clone());
                    TransferJobOutput::Summary(summary)
                });
                let _ = events.unbounded_send(TransferJobResult {
                    id: job,
                    event: TransferJobEvent::Finished(output),
                });
                if control.is_cancelled() {
                    return;
                }
                if failed {
                    let _ = this.update(cx, |app, cx| {
                        app.clipboard_failure(t!("terminal.clipboardImageFailed").to_string(), cx)
                    });
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                if !valid(app) {
                    return;
                }
                if let Some(text) = format_pasted_paths(
                    uploaded.iter().map(String::as_str),
                    app.command_suggestion_context(&id).dialect,
                    false,
                ) {
                    app.send_terminal_input_to_session(id.clone(), text.into_bytes(), cx);
                } else {
                    app.clipboard_failure(t!("terminal.clipboardImageFailed").to_string(), cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::features) fn enqueue_clipboard_upload(
        &mut self,
        session_id: &str,
        path: &std::path::Path,
        target: &str,
        name: String,
        control: &SftpTransferControl,
        cx: &mut Context<Self>,
    ) -> String {
        let job = self.transfer.next_transfer_job_id("clipboard-file");
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: job.clone(),
            session_id: Some(session_id.to_owned()),
            kind: TransferJobKind::Upload {
                local_path: path.to_owned(),
                remote_path: target.to_owned(),
            },
            status: TransferJobStatus::Running,
            detail: t!("terminal.uploadingClipboardImage").to_string(),
            created_at_ms: TransferJobState::now_ms(),
            display_name: name,
            entries: Vec::new(),
            summary: None,
            progress: None,
            control: Some(control.clone()),
            speed: Default::default(),
        });
        // Progress batches only patch rows already present in the panel snapshot.
        self.defer_transfer_panel_snapshot_flush(cx);
        job
    }

    fn clipboard_failure(&self, message: String, cx: &mut Context<Self>) {
        self.notify_background_operation(
            "clipboard-file",
            nyaterm_ui::notification::NyaNotificationKind::Error,
            message,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{ClipboardContent, clipboard_content, prepare_files};
    use gpui::{ClipboardEntry, ClipboardString, ExternalPaths, Image, ImageFormat};
    use std::path::PathBuf;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated display under xvfb-run"]
    fn linux_clipboard_distinguishes_file_offers_from_path_text() {
        let mut owner = arboard::Clipboard::new().unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        owner.set_text(file.path().display().to_string()).unwrap();
        assert_eq!(super::linux_clipboard_files(""), None);
        owner.set().file_list(&[file.path()]).unwrap();
        assert_eq!(super::linux_clipboard_files("/different"), None);
        assert_eq!(
            super::linux_clipboard_files(file.path().to_str().unwrap()),
            Some(vec![file.path().to_owned()])
        );
        assert_eq!(
            super::linux_clipboard_files(""),
            Some(vec![file.path().to_owned()])
        );
    }

    fn image() -> Image {
        Image::from_bytes(ImageFormat::PNG, vec![1, 2, 3])
    }

    #[test]
    fn files_win_over_image_and_disabled_paste_only_reads_explicit_text() {
        let paths = vec![PathBuf::from("photo.png"), PathBuf::from("note.txt")];
        let entries = [
            ClipboardEntry::Image(image()),
            ClipboardEntry::ExternalPaths(ExternalPaths(paths.clone().into())),
            ClipboardEntry::String(ClipboardString::new("plain".into())),
        ];
        assert!(
            matches!(clipboard_content(&entries, true), ClipboardContent::Files(files) if files == paths)
        );
        assert!(matches!(
            clipboard_content(&entries[..1], true),
            ClipboardContent::Image(_)
        ));
        assert!(
            matches!(clipboard_content(&entries, false), ClipboardContent::Text(text) if text == "plain")
        );
        assert!(
            matches!(clipboard_content(&entries[..2], false), ClipboardContent::Text(text) if text.is_empty())
        );
    }

    #[test]
    fn only_remote_image_staging_files_are_removed() {
        crate::preload_i18n().unwrap();
        let (paths, guard) = prepare_files(vec![], Some(image()), true).unwrap();
        assert_eq!(std::fs::read(&paths[0]).unwrap(), image().bytes);
        drop(guard);
        assert!(!paths[0].exists());
        let (local, guard) = prepare_files(vec![], Some(image()), false).unwrap();
        drop(guard);
        drop(prepare_files(local.clone(), None, true).unwrap());
        assert!(local[0].is_file());
        assert!(prepare_files(vec![local[0].clone(), std::env::temp_dir()], None, true).is_err());
        std::fs::remove_file(&local[0]).unwrap();
    }
}
