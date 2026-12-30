use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use gpui::{Context, PathPromptOptions};
use nyaterm_store::{StoreClientError, StoreDomain};
use std::io::Read;
use std::path::Path;

impl NyaTermApp {
    pub(in crate::features) fn import_macro_file(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.busy {
            return;
        }
        self.commands.macros.busy = true;
        self.commands.macros.status.clear();
        self.commands.scripts.ui.status.clear();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(nyaterm_i18n::t!("macro.import").into_owned().into()),
        });
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    let path = paths[0].clone();
                    let job = scheduler.submit_task("terminal-macro-import", move |_| {
                        let mut bytes = Vec::new();
                        std::fs::File::open(path)
                            .map_err(|_| MacroFileError::Io)?
                            .take(nyaterm_core::terminal_macro::MAX_IMPORT_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|_| MacroFileError::Io)?;
                        store
                            .request_mutation_fn(StoreDomain::Commands, move |store| {
                                store.import_terminal_macros(&bytes)
                            })
                            .map_err(MacroFileError::from)
                    });
                    await_blocking_job(job)
                        .await
                        .map_err(|_| MacroFileError::Io)
                        .and_then(|result| result)
                        .map(Some)
                }
                Ok(Ok(None)) => Ok(None),
                _ => Err(MacroFileError::Io),
            };
            let _ = this.update(cx, |this, cx| {
                this.commands.macros.busy = false;
                match result {
                    Ok(Some(catalog)) => {
                        this.commands.macros.catalog = catalog;
                        this.refresh_quick_commands(cx);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.commands.macros.status =
                            nyaterm_i18n::t!(error.message_key()).into_owned()
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::features) fn export_macro_file(
        &mut self,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.commands.macros.busy {
            return;
        }
        self.commands.macros.busy = true;
        self.commands.macros.status.clear();
        self.commands.scripts.ui.status.clear();
        let picker = cx.prompt_for_new_path(self.runtime.config_dir(), Some("nyaterm-macros.json"));
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    let job = scheduler.submit_task("terminal-macro-export", move |_| {
                        write_macro_archive(&path, || {
                            store
                                .request_fn(StoreDomain::Commands, move |store| {
                                    store.export_terminal_macros(id.as_deref())
                                })
                                .map_err(MacroFileError::from)
                        })
                    });
                    await_blocking_job(job)
                        .await
                        .map_err(|_| MacroFileError::Io)
                        .and_then(|result| result)
                        .map(|_| true)
                }
                Ok(Ok(None)) => Ok(false),
                _ => Err(MacroFileError::Io),
            };
            let _ = this.update(cx, |this, cx| {
                this.commands.macros.busy = false;
                match result {
                    Ok(true) => {
                        this.commands.macros.status =
                            nyaterm_i18n::t!("macro.exported").into_owned()
                    }
                    Ok(false) => {}
                    Err(error) => {
                        this.commands.macros.status =
                            nyaterm_i18n::t!(error.message_key()).into_owned()
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn write_macro_archive(
    path: &Path,
    prepare: impl FnOnce() -> Result<Vec<u8>, MacroFileError>,
) -> Result<(), MacroFileError> {
    // Preparation includes size and compatibility checks and must finish before opening a file.
    let bytes = prepare()?;
    std::fs::write(path, bytes).map_err(|_| MacroFileError::Io)
}

#[derive(Debug, Clone, Copy)]
enum MacroFileError {
    Io,
    Invalid,
    Unsupported,
    SizeLimit,
    CategoryConflict,
    MetadataConflict,
    NotFound,
}

impl From<StoreClientError> for MacroFileError {
    fn from(error: StoreClientError) -> Self {
        match error.category() {
            "macro_size_limit" => Self::SizeLimit,
            "macro_category_conflict" => Self::CategoryConflict,
            "macro_metadata_conflict" => Self::MetadataConflict,
            "macro_not_found" => Self::NotFound,
            "macro_unsupported" => Self::Unsupported,
            "macro_invalid" => Self::Invalid,
            _ => Self::Io,
        }
    }
}

impl MacroFileError {
    fn message_key(self) -> &'static str {
        match self {
            Self::Io => "macro.failed",
            Self::Invalid => "macro.invalid",
            Self::Unsupported => "macro.unsupported",
            Self::SizeLimit => "macro.fileSizeLimit",
            Self::CategoryConflict => "macro.categoryConflict",
            Self::MetadataConflict => "macro.metadataConflict",
            Self::NotFound => "macro.notFound",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MacroFileError, write_macro_archive};
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn rejected_archive_preparation_never_creates_or_truncates_the_export_target() {
        let directory = TestTempDir::new("nyaterm-macro-export-preparation");
        std::fs::create_dir_all(directory.path()).unwrap();
        let path = directory.path().join("macros.json");
        assert!(write_macro_archive(&path, || Err(MacroFileError::SizeLimit)).is_err());
        assert!(!path.exists());
        std::fs::write(&path, b"existing archive").unwrap();
        assert!(write_macro_archive(&path, || Err(MacroFileError::SizeLimit)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"existing archive");
    }
}
