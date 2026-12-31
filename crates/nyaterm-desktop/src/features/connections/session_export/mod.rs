mod job;
mod workbook;

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use gpui::{AnyElement, AppContext as _, Context, Entity, IntoElement, Subscription, Window, div};
use job::{Failure, Pending};
use nyaterm_connections_gpui::session_export::{ExportAction, ExportForm};
use nyaterm_core::{
    SecretString,
    assets::build_group_options,
    session_export::{SessionExportOptions, SessionExportPreview, SessionExportScope},
};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaDialogFooter, NyaDialogHandle, NyaDialogWindowExt as _, NyaInputKind, NyaInputState,
    NyaSelectEvent, NyaSelectOption, NyaSelectState,
};
use std::{
    collections::HashSet,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct SessionExport {
    dialog: NyaDialogHandle,
    active: Arc<AtomicBool>,
    revisions: (u64, u64),
    scope: Entity<NyaSelectState>,
    _subscription: Subscription,
    selection: Vec<String>,
    recursive: bool,
    excluded: HashSet<&'static str>,
    options: SessionExportOptions,
    preview: SessionExportPreview,
    pending: Option<Pending>,
    password: Entity<NyaInputState>,
    accepted: bool,
    busy: bool,
    error: Option<Failure>,
}

// When the native window disappears the dialog builder is dropped, even
// if no button callback was invoked.
struct DialogLifetime(Arc<AtomicBool>);
impl Drop for DialogLifetime {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SessionExport {
    fn enabled(&self) -> bool {
        !self.busy && !self.preview.ids.is_empty() && (self.pending.is_none() || self.accepted)
    }

    fn set_busy(&mut self, busy: bool, cx: &mut Context<NyaTermApp>) {
        self.busy = busy;
        self.scope
            .update(cx, |input, cx| input.set_disabled(busy, cx));
        self.password
            .update(cx, |input, cx| input.set_disabled(busy, cx));
        cx.notify();
    }

    fn change(&mut self, action: ExportAction, cx: &mut Context<NyaTermApp>) {
        use ExportAction as A;
        if self.busy {
            return;
        }
        self.error = None;
        if self.pending.is_some() {
            match action {
                A::Accept => self.accepted = !self.accepted,
                A::Back => {
                    self.pending = None;
                    self.accepted = false;
                    self.password
                        .update(cx, |input, cx| input.discard_content(cx));
                }
                _ => {}
            }
            return;
        }
        let o = &mut self.options;
        match action {
            A::Recursive => self.recursive = !self.recursive,
            A::All => self.excluded.clear(),
            A::Invert => {
                self.excluded = self
                    .preview
                    .protocols
                    .keys()
                    .copied()
                    .filter(|p| !self.excluded.contains(*p))
                    .collect()
            }
            A::Protocol(p) => {
                if !self.excluded.insert(p) {
                    self.excluded.remove(p);
                }
            }
            A::Notes => o.notes = !o.notes,
            A::Details => o.details = !o.details,
            A::Passwords => o.secrets.passwords = !o.secrets.passwords,
            A::Keys => o.secrets.keys = !o.secrets.keys,
            A::Passphrases => o.secrets.passphrases = !o.secrets.passphrases,
            A::Back | A::Accept => {}
        }
    }
}

impl NyaTermApp {
    pub(in crate::features) fn open_session_export(
        &mut self,
        initial: SessionExportScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked()
            || self
                .connection_state
                .export
                .as_ref()
                .is_some_and(|s| s.dialog.is_active())
        {
            return;
        }
        self.cancel_session_export(cx);
        let selected = match &initial {
            SessionExportScope::Selected(_) => "selected".to_string(),
            SessionExportScope::Group(id) => format!("group:{id}"),
            SessionExportScope::All => "all".to_string(),
        };
        let selection = match initial {
            SessionExportScope::Selected(ids) => ids,
            _ => self
                .connection_state
                .list_selection()
                .iter()
                .cloned()
                .collect(),
        };
        let selection_available = if selection.is_empty() {
            false
        } else {
            let ids: HashSet<_> = self
                .connection_state
                .connections()
                .iter()
                .map(|c| &c.id)
                .collect();
            selection.iter().all(|id| ids.contains(id))
        };
        let mut items = vec![
            NyaSelectOption::new(
                "all",
                t!(
                    "excel.all",
                    count = self.connection_state.connections().len()
                ),
            ),
            NyaSelectOption::new("selected", t!("excel.selected", count = selection.len()))
                .disabled(!selection_available),
        ];
        for group in build_group_options(self.connection_state.groups(), &t!("assets.title")) {
            items.push(NyaSelectOption::new(
                format!("group:{}", group.group.id),
                group.path,
            ));
        }
        if !items.iter().any(|item| item.value() == selected)
            || selected == "selected" && !selection_available
        {
            self.shell.set_status(t!("excel.stale"));
            cx.notify();
            return;
        }
        let scope = cx.new(|cx| NyaSelectState::new(cx, items, Some(selected)).searchable(true));
        let subscription = cx.subscribe(&scope, |app, entity, _: &NyaSelectEvent, cx| {
            if let Some(s) = app
                .connection_state
                .export
                .as_mut()
                .filter(|s| s.scope == entity && !s.busy && s.pending.is_none())
            {
                s.excluded.clear();
                app.refresh_session_export(cx);
            }
        });
        let password = cx.new(|cx| NyaInputState::new(cx, "").kind(NyaInputKind::Secret));
        let active = Arc::new(AtomicBool::new(true));
        let lifetime = DialogLifetime(active.clone());
        let content = self.reactive_dialog_content(|app, _, cx| app.session_export_form(cx), cx);
        let footer = self.reactive_dialog_content(
            |app, _, _| {
                let state = app.connection_state.export.as_ref();
                let confirm = state.is_some_and(|s| s.pending.is_some());
                let actions = NyaDialogFooter::new(
                    t!("common.cancel"),
                    if confirm {
                        t!("excel.confirm")
                    } else {
                        t!("excel.title")
                    },
                )
                .action_disabled(!state.is_some_and(SessionExport::enabled))
                .loading(state.is_some_and(|s| s.busy));
                if confirm { actions.danger() } else { actions }.into_any_element()
            },
            cx,
        );
        let app = cx.weak_entity();
        let dialog = window.open_tracked_nya_dialog(cx, move |dialog, window, _| {
            let submit = app.clone();
            let cancel = app.clone();
            let identity = lifetime.0.clone();
            let _guard = &lifetime;
            dialog
                .title(t!("excel.title"))
                .width((f32::from(window.viewport_size().width) - 24.).clamp(1., 560.))
                .overlay_closable(false)
                .content(content.clone())
                .confirm_with_footer(
                    NyaDialogFooter::new(t!("common.cancel"), t!("excel.title")),
                    footer.clone(),
                )
                .on_ok(move |_, window, cx| {
                    let _ = submit.update(cx, |app, cx| app.submit_session_export(window, cx));
                    false
                })
                .on_close(move |_, _, cx| {
                    identity.store(false, Ordering::Release);
                    let _ = cancel.update(cx, |app, cx| {
                        if app
                            .connection_state
                            .export
                            .as_ref()
                            .is_some_and(|s| Arc::ptr_eq(&identity, &s.active))
                        {
                            app.cancel_session_export(cx);
                        }
                    });
                })
        });
        self.connection_state.export = Some(SessionExport {
            dialog,
            active,
            revisions: self.connection_state.catalog_revisions(),
            scope,
            _subscription: subscription,
            selection,
            recursive: true,
            excluded: HashSet::new(),
            options: Default::default(),
            preview: Default::default(),
            pending: None,
            password,
            accepted: false,
            busy: false,
            error: None,
        });
        self.refresh_session_export(cx);
    }

    pub(in crate::features) fn cancel_session_export(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.connection_state.export.take() {
            state.active.store(false, Ordering::Release);
            state
                .password
                .update(cx, |input, cx| input.discard_content(cx));
            cx.notify();
        }
    }

    fn refresh_session_export(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.connection_state.export.as_ref() else {
            return;
        };
        if s.pending.is_some() || s.busy {
            cx.notify();
            return;
        }
        let scope = match s.scope.read(cx).selected_value() {
            Some("all") => SessionExportScope::All,
            Some("selected") => SessionExportScope::Selected(s.selection.clone()),
            Some(value) if value.starts_with("group:") => {
                SessionExportScope::Group(value[6..].to_owned())
            }
            _ => SessionExportScope::Selected(Vec::new()),
        };
        let preview = scope.preview(
            self.connection_state.connections(),
            self.connection_state.groups(),
            s.recursive,
            &s.excluded,
            s.options,
        );
        if let Some(s) = self.connection_state.export.as_mut() {
            s.preview = preview;
        }
        cx.notify();
    }

    fn session_export_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.connection_state.export else {
            return div().into_any_element();
        };
        let app = cx.weak_entity();
        let form = ExportForm {
            scope: &s.scope,
            group: s
                .scope
                .read(cx)
                .selected_value()
                .is_some_and(|v| v.starts_with("group:")),
            recursive: s.recursive,
            options: s.options,
            count: s.preview.ids.len(),
            sheets: s.preview.sheets,
            protocols: s
                .preview
                .protocols
                .iter()
                .map(|(&id, &n)| (id, n, !s.excluded.contains(id)))
                .collect(),
            confirm: s.pending.as_ref().map(|p| {
                let n = p.plan.counts;
                [n.passwords, n.keys, n.passphrases]
            }),
            accepted: s.accepted,
            password: &s.password,
            error: s.error.map(Failure::label),
            busy: s.busy,
        };
        form.render(
            self.theme_palette(),
            Rc::new(move |action, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    if let Some(s) = app.connection_state.export.as_mut() {
                        s.change(action, cx);
                        app.refresh_session_export(cx);
                    }
                });
            }),
        )
    }

    fn submit_session_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revisions = self.connection_state.catalog_revisions();
        let Some(state) = self.connection_state.export.as_mut() else {
            return;
        };
        if !state.enabled() || !state.dialog.is_top(window, cx) || self.security.screen_locked() {
            return;
        }
        if state.revisions != revisions {
            state.error = Some(Failure::Stale);
            cx.notify();
            return;
        }
        if state.options.secrets.any() && !self.settings.summary().has_master_password {
            self.open_security_unlock_prompt(window, cx);
            return;
        }
        state.error = None;
        if let Some(pending) = state.pending.clone() {
            let password = SecretString::from(state.password.read(cx).value(cx));
            state
                .password
                .update(cx, |input, cx| input.discard_content(cx));
            if password.is_empty() {
                state.error = Some(Failure::Password);
                cx.notify();
                return;
            }
            self.write_session_export(pending, Some(password), window, cx);
            return;
        }
        state.set_busy(true, cx);
        let active = state.active.clone();
        let ids = state.preview.ids.clone();
        let options = state.options;
        let picker = cx.prompt_for_new_path(self.runtime.config_dir(), Some(&job::filename()));
        let scheduler = self.blocking_jobs.clone();
        let store = self.store_blocking_client();
        let origin = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(path))) if active.load(Ordering::Acquire) => {
                    let task = scheduler.submit_task("excel-preview", move |_| {
                        Pending::prepare(store, path, ids, options)
                    });
                    await_blocking_job(task)
                        .await
                        .unwrap_or(Err(Failure::File))
                        .map(Some)
                }
                Ok(Ok(None)) => Ok(None),
                _ => Err(Failure::File),
            };
            let _ = cx.update_window(origin, |_, window, cx| {
                this.update(cx, |app, cx| {
                    let Some(s) = app
                        .connection_state
                        .export
                        .as_mut()
                        .filter(|s| Arc::ptr_eq(&active, &s.active) && s.dialog.is_active())
                    else {
                        return;
                    };
                    s.set_busy(false, cx);
                    match result {
                        Ok(Some(pending)) if options.secrets.any() => {
                            s.pending = Some(pending);
                            window.focus(&s.password.read(cx).focus_handle(), cx);
                        }
                        Ok(Some(pending)) => app.write_session_export(pending, None, window, cx),
                        Ok(None) => {}
                        Err(err) => s.error = Some(err),
                    }
                })
            });
        })
        .detach();
    }

    fn write_session_export(
        &mut self,
        pending: Pending,
        password: Option<SecretString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revisions = self.connection_state.catalog_revisions();
        let Some(s) = self.connection_state.export.as_mut() else {
            return;
        };
        if s.revisions != revisions || !s.dialog.is_top(window, cx) || self.security.screen_locked()
        {
            s.error = Some(Failure::Stale);
            cx.notify();
            return;
        }
        s.set_busy(true, cx);
        let active = s.active.clone();
        let token = active.clone();
        let origin = window.window_handle();
        let store = self.store_blocking_client();
        let locale = nyaterm_i18n::current_locale();
        let task = self
            .blocking_jobs
            .submit_task("excel-export", move |cancel| {
                pending.write(&store, password, &locale, || {
                    token.load(Ordering::Acquire) && !cancel.is_cancelled()
                })
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await.unwrap_or(Err(Failure::File));
            let _ = cx.update_window(origin, |_, window, cx| {
                this.update(cx, |app, cx| {
                    let Some(s) = app
                        .connection_state
                        .export
                        .as_mut()
                        .filter(|s| Arc::ptr_eq(&active, &s.active) && s.dialog.is_active())
                    else {
                        return;
                    };
                    s.set_busy(false, cx);
                    match result {
                        Ok(report) => {
                            let message = t!("excel.success", count = report.count).into_owned();
                            let top = s.dialog.is_top(window, cx);
                            app.cancel_session_export(cx);
                            if top {
                                window.close_nya_dialog(cx);
                            }
                            app.notify_operation_at(
                                Some(origin),
                                "excel-export",
                                nyaterm_ui::notification::NyaNotificationKind::Success,
                                message,
                                cx,
                            );
                        }
                        Err(err) => {
                            s.error = Some(err);
                            if !matches!(err, Failure::Password) {
                                s.pending = None;
                                s.accepted = false;
                            }
                        }
                    }
                })
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
