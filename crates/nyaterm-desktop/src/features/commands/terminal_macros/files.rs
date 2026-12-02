use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use gpui::{Context, PathPromptOptions};
use nyaterm_store::StoreDomain;
use std::io::Read;

impl NyaTermApp {
    pub(in crate::features) fn import_macro_file(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.busy {
            return;
        }
        self.commands.macros.busy = true;
        self.commands.scripts.ui.status.clear();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(rust_i18n::t!("macro.import").into_owned().into()),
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
                            .map_err(|_| ())?
                            .take(nyaterm_core::terminal_macro::MAX_IMPORT_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|_| ())?;
                        store
                            .request_mutation_fn(StoreDomain::Commands, move |store| {
                                store.import_terminal_macros(&bytes)
                            })
                            .map_err(|_| ())
                    });
                    await_blocking_job(job)
                        .await
                        .map_err(|_| ())
                        .and_then(|result| result)
                        .map(Some)
                }
                Ok(Ok(None)) => Ok(None),
                _ => Err(()),
            };
            let _ = this.update(cx, |this, cx| {
                this.commands.macros.busy = false;
                match result {
                    Ok(Some(catalog)) => {
                        this.commands.macros.catalog = catalog;
                        this.refresh_quick_commands(cx);
                    }
                    Ok(None) => {}
                    Err(_) => {
                        this.commands.macros.status = rust_i18n::t!("macro.failed").into_owned()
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
        self.commands.scripts.ui.status.clear();
        let picker = cx.prompt_for_new_path(self.runtime.config_dir(), Some("nyaterm-macros.json"));
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) => {
                    let job = scheduler.submit_task("terminal-macro-export", move |_| {
                        let bytes = store
                            .request_fn(StoreDomain::Commands, move |store| {
                                store.export_terminal_macros(id.as_deref())
                            })
                            .map_err(|_| ())?;
                        std::fs::write(path, bytes).map_err(|_| ())
                    });
                    await_blocking_job(job)
                        .await
                        .map_err(|_| ())
                        .and_then(|result| result)
                        .map(|_| true)
                }
                Ok(Ok(None)) => Ok(false),
                _ => Err(()),
            };
            let _ = this.update(cx, |this, cx| {
                this.commands.macros.busy = false;
                match result {
                    Ok(true) => {
                        this.commands.macros.status = rust_i18n::t!("macro.exported").into_owned()
                    }
                    Ok(false) => {}
                    Err(_) => {
                        this.commands.macros.status = rust_i18n::t!("macro.failed").into_owned()
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
