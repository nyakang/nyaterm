use super::file_operations::FileOperationEndpoint;
use crate::features::NyaTermApp;
use crate::features::pages::transfers::NATIVE_EDITOR_MAX_BYTES;
use crate::features::runtime_jobs::await_blocking_job;
use gpui::{Context, Window};
use nyaterm_core::remote_preview::{
    PreviewCategory, RemoteFileOpenKind, classify_preview, classify_remote_file_name,
    classify_remote_file_prefix,
};
use nyaterm_files::file_browser::{
    FileBrowserBackendKind, FileBrowserService, FileTransferEntryError,
};
use nyaterm_files::sftp::{SftpFileEntry, SftpTransferControl};
use nyaterm_i18n::t;
use nyaterm_ui::notification::NyaNotificationKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum FileOpenMode {
    Default,
    Preview,
    Edit,
    System,
}

#[derive(Debug, PartialEq, Eq)]
enum OpenAction {
    Internal,
    External,
    Preview(PreviewCategory),
    System,
    TooLarge(u64),
    MissingEditor,
}

fn resolve_action(
    mode: FileOpenMode,
    kind: RemoteFileOpenKind,
    name: &str,
    size: Option<u64>,
    internal: bool,
    configured: bool,
) -> OpenAction {
    use RemoteFileOpenKind as Kind;
    if mode == FileOpenMode::System {
        return OpenAction::System;
    }
    if mode == FileOpenMode::Preview
        || (mode == FileOpenMode::Default && matches!(kind, Kind::Preview(_)))
    {
        let category = match kind {
            Kind::Edit => match classify_preview(name) {
                PreviewCategory::Unsupported => PreviewCategory::Text,
                category => category,
            },
            Kind::Preview(category) => category,
            _ => PreviewCategory::Unsupported,
        };
        if category.is_fetchable() && size.is_some_and(|size| size > category.max_bytes()) {
            return OpenAction::TooLarge(category.max_bytes());
        }
        return OpenAction::Preview(category);
    }
    if kind != Kind::Edit {
        return OpenAction::System;
    }
    if !internal && !configured {
        return OpenAction::MissingEditor;
    }
    if size.is_some_and(|size| size > NATIVE_EDITOR_MAX_BYTES) {
        return OpenAction::TooLarge(NATIVE_EDITOR_MAX_BYTES);
    }
    if internal {
        OpenAction::Internal
    } else {
        OpenAction::External
    }
}

impl NyaTermApp {
    pub(in crate::features) fn file_open_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.transfer.set_browser_status(message.clone());
        self.shell.set_status(message.clone());
        self.notify_operation("file-open", NyaNotificationKind::Error, message, cx);
        cx.notify();
    }

    pub(in crate::features) fn open_transfer_action(
        &mut self,
        entry: SftpFileEntry,
        mode: FileOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.is_directory() {
            self.open_transfer_browser_entry_directory(entry, window, cx);
            return;
        }
        if let Some(session) = self.session.active_id_owned() {
            self.open_file_for_endpoint(
                FileOperationEndpoint::Session(session),
                entry,
                mode,
                window,
                cx,
            );
        }
    }

    pub(in crate::features) fn open_file_for_endpoint(
        &mut self,
        endpoint: FileOperationEndpoint,
        entry: SftpFileEntry,
        mode: FileOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.is_directory() || self.transfer_entry_link_pending(&entry, endpoint.session_id()) {
            return;
        }
        if matches!(endpoint, FileOperationEndpoint::Mtp(_)) {
            self.shell
                .set_status(nyaterm_android::mtp::ErrorCode::Unsupported.to_string());
            cx.notify();
            return;
        }
        let service = match self.file_browser_service_for_endpoint(&endpoint) {
            Ok(service) => service,
            Err(error) => {
                self.file_open_error(
                    crate::features::android::labels::file_error_message(&error),
                    cx,
                );
                return;
            }
        };
        let session = endpoint.session_id().map(str::to_string);
        if service.kind() != FileBrowserBackendKind::Remote {
            let category = classify_preview(&entry.name);
            match mode {
                FileOpenMode::Preview => {
                    self.open_transfer_preview_for_session(entry, session, category, window, cx)
                }
                FileOpenMode::Edit => self.open_legacy_transfer_editor(entry, session, window, cx),
                FileOpenMode::Default
                    if self.settings.summary().transfer_editor_type == "internal" =>
                {
                    self.open_legacy_transfer_editor(entry, session, window, cx)
                }
                FileOpenMode::Default => {
                    self.open_transfer_external_for_session(entry, session, cx)
                }
                FileOpenMode::System => self.open_transfer_system_for_session(entry, session, cx),
            }
            return;
        }
        let Some(session) = session else { return };
        let key = (session.clone(), entry.identity_key());
        self.transfer.replace_file_probe(key, None);
        if matches!(mode, FileOpenMode::Default | FileOpenMode::Edit)
            && self.settings.summary().transfer_editor_type == "internal"
            && self.focus_existing_transfer_editor(&entry, Some(&session), cx)
        {
            return;
        }
        let kind = classify_remote_file_name(&entry.name);
        if kind == RemoteFileOpenKind::NeedsProbe && mode != FileOpenMode::System {
            self.probe_remote_file(service, session, entry, mode, window, cx);
        } else {
            self.apply_remote_file_action(session, entry, mode, kind, window, cx);
        }
    }

    fn probe_remote_file(
        &mut self,
        service: FileBrowserService,
        session: String,
        mut entry: SftpFileEntry,
        mode: FileOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation = self.file_access_generation(&session);
        let key = (session.clone(), entry.identity_key());
        let control = SftpTransferControl::new();
        self.transfer
            .replace_file_probe(key.clone(), Some(control.clone()));
        let path = entry.remote_path();
        let reader = service.clone();
        let cancel = control.clone();
        let task = self
            .blocking_jobs
            .submit_task("remote-file-probe", move |_| {
                reader.read_file_prefix_path(&path, &cancel)
            });
        cx.spawn_in(window, async move |this, cx| {
            let result = await_blocking_job(task).await;
            let _ = this.update_in(cx, |app, window, cx| {
                if control.is_cancelled() {
                    return;
                }
                app.transfer.replace_file_probe(key, None);
                // A pane can be unrelated to the active terminal. Keep its original
                // endpoint and reject a replaced connection or privilege lease.
                if app.file_access_generation(&session) != generation
                    || !app
                        .file_browser_service_for_session(&session)
                        .is_ok_and(|current| current.same_execution_identity(&service))
                    || app.transfer_entry_link_pending(&entry, Some(&session))
                {
                    return;
                }
                let kind = match result {
                    Ok(Ok(sample)) => {
                        if !entry.is_symlink()
                            && (entry.size.is_some_and(|s| s != sample.size)
                                || entry
                                    .modified_at
                                    .zip(sample.modified_at)
                                    .is_some_and(|(a, b)| u64::from(a) != b))
                        {
                            app.file_open_error(t!("fileExplorer.probeChanged").to_string(), cx);
                            return;
                        }
                        entry.size = Some(sample.size);
                        classify_remote_file_prefix(&entry.name, &sample.prefix)
                    }
                    Ok(Err(error))
                        if matches!(
                            error.downcast_ref::<FileTransferEntryError>(),
                            Some(FileTransferEntryError::SourceChanged)
                        ) =>
                    {
                        app.file_open_error(t!("fileExplorer.probeChanged").to_string(), cx);
                        return;
                    }
                    Ok(Err(_)) | Err(_) => RemoteFileOpenKind::System,
                };
                app.apply_remote_file_action(session, entry, mode, kind, window, cx);
            });
        })
        .detach();
    }

    fn apply_remote_file_action(
        &mut self,
        session: String,
        entry: SftpFileEntry,
        mode: FileOpenMode,
        kind: RemoteFileOpenKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = self.settings.summary();
        let action = resolve_action(
            mode,
            kind,
            &entry.name,
            entry.size,
            settings.transfer_editor_type == "internal",
            !settings.transfer_default_editor.trim().is_empty(),
        );
        match action {
            OpenAction::Internal => {
                self.open_transfer_editor_direct_for_session(entry, Some(session), window, cx)
            }
            OpenAction::External => {
                self.open_transfer_external_for_session(entry, Some(session), cx)
            }
            OpenAction::Preview(category) => {
                self.open_transfer_preview_for_session(entry, Some(session), category, window, cx)
            }
            OpenAction::System => {
                if mode == FileOpenMode::Edit {
                    self.notify_operation(
                        "file-open",
                        NyaNotificationKind::Warning,
                        t!("fileExplorer.nonTextSystem").to_string(),
                        cx,
                    );
                }
                self.open_transfer_system_for_session(entry, Some(session), cx)
            }
            OpenAction::TooLarge(limit) => self.file_open_error(
                t!("fileExplorer.openTooLarge", mib = limit / (1024 * 1024)).to_string(),
                cx,
            ),
            OpenAction::MissingEditor => {
                self.file_open_error(t!("fileExplorer.externalEditorRequired").to_string(), cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FileOpenMode as Mode, NATIVE_EDITOR_MAX_BYTES, OpenAction, resolve_action};
    use nyaterm_core::remote_preview::{
        PreviewCategory as Category, RemoteFileOpenKind as Kind, classify_remote_file_name,
        classify_remote_file_prefix,
    };

    #[test]
    fn default_and_explicit_edit_follow_the_configured_editor_for_all_text() {
        for name in ["README", "main.rs", "Makefile", "example.custom"] {
            let kind = classify_remote_file_prefix(name, b"plain text");
            for mode in [Mode::Default, Mode::Edit] {
                let open = |internal, configured| {
                    resolve_action(mode, kind, name, Some(10), internal, configured)
                };
                assert_eq!(open(true, false), OpenAction::Internal);
                assert_eq!(open(false, true), OpenAction::External);
                assert_eq!(open(false, false), OpenAction::MissingEditor);
            }
            assert_eq!(
                resolve_action(Mode::System, kind, name, None, false, false),
                OpenAction::System
            );
        }
    }

    #[test]
    fn preview_stays_read_only_even_for_binary_or_unidentified_content() {
        for (name, category) in [
            ("README", Category::Text),
            ("data.json", Category::Json),
            ("table.tsv", Category::Delimited { tab: true }),
            ("readme.md", Category::Markdown),
            ("file.zip", Category::Unsupported),
            ("photo.png", Category::Image),
            ("file.pdf", Category::Pdf),
        ] {
            let kind = classify_remote_file_prefix(name, b"abc");
            assert_eq!(
                resolve_action(Mode::Preview, kind, name, None, false, false),
                OpenAction::Preview(category)
            );
            if matches!(category, Category::Image | Category::Pdf) {
                assert_eq!(
                    resolve_action(Mode::Default, kind, name, None, false, true),
                    OpenAction::Preview(category)
                );
            }
        }
        for kind in [
            classify_remote_file_name("archive.zip"),
            classify_remote_file_prefix("blob", b"a\0b"),
            Kind::System,
        ] {
            for mode in [Mode::Default, Mode::Edit, Mode::System] {
                assert_eq!(
                    resolve_action(mode, kind, "blob", None, false, true),
                    OpenAction::System
                );
            }
            assert_eq!(
                resolve_action(Mode::Preview, kind, "blob", None, false, true),
                OpenAction::Preview(Category::Unsupported)
            );
        }
    }

    #[test]
    fn editor_and_preview_limits_are_inclusive_and_system_open_is_independent() {
        let limit = NATIVE_EDITOR_MAX_BYTES;
        for internal in [true, false] {
            let open = |size| {
                resolve_action(
                    Mode::Edit,
                    Kind::Edit,
                    "text.txt",
                    Some(size),
                    internal,
                    true,
                )
            };
            assert_eq!(
                open(limit),
                if internal {
                    OpenAction::Internal
                } else {
                    OpenAction::External
                }
            );
            assert_eq!(open(limit + 1), OpenAction::TooLarge(limit));
        }
        let pdf = Kind::Preview(Category::Pdf);
        let limit = Category::Pdf.max_bytes();
        for mode in [Mode::Preview, Mode::Default] {
            assert_eq!(
                resolve_action(mode, pdf, "file.pdf", Some(limit), true, false),
                OpenAction::Preview(Category::Pdf)
            );
            assert_eq!(
                resolve_action(mode, pdf, "file.pdf", Some(limit + 1), true, false),
                OpenAction::TooLarge(limit)
            );
        }
        assert_eq!(
            resolve_action(Mode::System, pdf, "file.pdf", Some(limit + 1), true, false),
            OpenAction::System
        );
    }
}
