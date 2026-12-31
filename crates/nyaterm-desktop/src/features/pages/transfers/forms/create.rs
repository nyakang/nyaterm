//! A single modal owns the draft and subscriptions. The workspace resolves
//! the file service only after checking the original session and panel.
use crate::features::{
    NyaTermApp,
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};
use gpui::{AppContext as _, Context, Entity, IntoElement, Render, Window};
use nyaterm_file_browser_gpui::creation::{Action, form};
use nyaterm_file_browser_gpui::transfer_view::navigation::remote_child_path;
use nyaterm_files::file_browser::{
    FileBrowserBackendKind,
    creation::{Draft, Kind},
    file_browser_join,
};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaInputShell, NyaInputState,
};

const TARGET: &str = "transfer.new-symlink.target";

pub(in crate::features) struct CreatePanel {
    pub(in crate::features) draft: Draft,
    controls: LocalForm,
    appearance: FormAppearance,
    backend: FileBrowserBackendKind,
    session: Option<String>,
    instance: Option<u64>,
    parent: String,
}

impl CreatePanel {
    fn name_id(&self) -> &'static str {
        match self.draft.kind {
            Kind::File => "transfer.new-file.name",
            Kind::Folder => "transfer.new-folder.name",
            Kind::Symlink => "transfer.new-symlink.name",
        }
    }

    fn name_input(&mut self, cx: &mut Context<Self>) -> Entity<NyaInputState> {
        let placeholder = match self.draft.kind {
            Kind::File => t!("fileExplorer.newFileNamePlaceholder"),
            Kind::Folder => t!("fileExplorer.newFolderNamePlaceholder"),
            Kind::Symlink => t!("fileExplorer.symlinkName"),
        };
        self.controls.input(
            self.name_id().into(),
            self.draft.name(),
            TextInputSetup::placeholder(placeholder),
            |panel, text, cx| {
                let invalid = panel.invalid_name();
                panel.draft.set_name(text);
                if invalid != panel.invalid_name() {
                    cx.notify();
                }
            },
            cx,
        )
    }

    fn invalid_name(&self) -> bool {
        !self.draft.name().trim().is_empty() && !self.draft.valid_name(self.backend)
    }

    pub(in crate::features) fn sync_appearance(
        &mut self,
        appearance: FormAppearance,
        cx: &mut Context<Self>,
    ) {
        if self.appearance != appearance {
            self.appearance = appearance;
            cx.notify();
        }
    }

    fn current(&self, app: &NyaTermApp) -> bool {
        self.session.as_deref() == app.session.active_id()
            && self.instance
                == self
                    .session
                    .as_deref()
                    .and_then(|id| app.session.input_instance(id))
            && self.backend
                == app
                    .session
                    .active_file_browser_backend()
                    .unwrap_or(FileBrowserBackendKind::Remote)
    }

    #[cfg(test)]
    pub(super) fn field(&self, id: &str) -> Option<Entity<NyaInputState>> {
        self.controls.field(id)
    }
}

impl Render for CreatePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = self.appearance.metrics;
        let name = self.name_input(cx);
        let target = (self.draft.kind == Kind::Symlink).then(|| {
            let field = self.controls.input(
                TARGET.into(),
                self.draft.target(),
                TextInputSetup::placeholder("/path/to/target"),
                |panel, text, _| panel.draft.set_target(text),
                cx,
            );
            NyaInputShell::new(TARGET, &field)
                .metrics(metrics)
                .into_any_element()
        });
        let owner = cx.weak_entity();
        form(
            self.appearance.palette,
            &self.draft,
            self.invalid_name(),
            NyaInputShell::new(self.name_id(), &name)
                .metrics(metrics)
                .into_any_element(),
            target,
            move |action, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    match action {
                        Action::TogglePermission(mask) => panel.draft.toggle_permission(mask),
                        Action::ToggleOpen => panel.draft.toggle_open(),
                    }
                    cx.notify();
                });
            },
        )
    }
}

fn noun(kind: Kind) -> &'static str {
    match kind {
        Kind::File => "file",
        Kind::Folder => "folder",
        Kind::Symlink => "symlink",
    }
}

impl NyaTermApp {
    pub(in crate::features::pages::transfers) fn open_transfer_creation(
        &mut self,
        kind: Kind,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() {
            return;
        }
        let parent = parent.unwrap_or_else(|| self.transfer_browser_operation_target_directory());
        let panel = cx.new(|_| CreatePanel {
            draft: Draft::new(kind),
            controls: LocalForm::default(),
            appearance: FormAppearance::from_app(self),
            backend: self
                .session
                .active_file_browser_backend()
                .unwrap_or(FileBrowserBackendKind::Remote),
            session: self.session.active_id_owned(),
            instance: self
                .session
                .active_id()
                .and_then(|id| self.session.input_instance(id)),
            parent,
        });
        let name = panel.update(cx, |panel, cx| panel.name_input(cx));
        self.transfer.set_creation_panel(Some(panel.downgrade()));
        self.shell
            .set_status(format!("remote {} creation opened", noun(kind)));
        let origin = panel.entity_id();
        let owner = cx.weak_entity();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let submit = owner.clone();
            let cancel = owner.clone();
            let title = match kind {
                Kind::Folder => t!("fileExplorer.newFolder"),
                Kind::File => t!("fileExplorer.newFile"),
                Kind::Symlink => t!("fileExplorer.newSymlink"),
            };
            let width = if kind == Kind::Symlink { 480. } else { 500. };
            NyaConfirmDialog::new(
                dialog.title(title.to_string()).width(width),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("common.confirm").to_string(),
                ),
            )
            .content(panel.clone())
            .on_confirm(move |_, window, cx| {
                submit
                    .update(cx, |app, cx| {
                        app.submit_transfer_creation(origin, window, cx)
                    })
                    .unwrap_or(true)
            })
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |app, cx| {
                    if app
                        .transfer
                        .creation_panel()
                        .is_some_and(|p| p.entity_id() == origin)
                    {
                        app.transfer.set_creation_panel(None);
                        app.shell
                            .set_status(format!("remote {} creation cancelled", noun(kind)));
                        cx.notify();
                    }
                });
                true
            })
            .into_dialog()
        });
        if kind != Kind::Symlink {
            name.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
        }
        cx.notify();
    }

    pub(super) fn submit_transfer_creation(
        &mut self,
        origin: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self
            .transfer
            .creation_panel()
            .filter(|p| p.entity_id() == origin)
        else {
            return true;
        };
        let panel = panel.read(cx);
        if self.security.screen_locked() || !panel.current(self) {
            self.transfer.set_creation_panel(None);
            self.shell.set_status(format!(
                "remote {} creation cancelled",
                noun(panel.draft.kind)
            ));
            cx.notify();
            return true;
        }
        let draft = &panel.draft;
        if !draft.valid_name(panel.backend) {
            self.shell.set_status(format!(
                "{} name must be a single non-empty name",
                noun(draft.kind)
            ));
            cx.notify();
            return false;
        }
        if draft.kind == Kind::Symlink && draft.target().trim().is_empty() {
            self.shell
                .set_status("symlink target cannot be empty".to_string());
            cx.notify();
            return false;
        }
        let name = draft.name().trim();
        let parent = panel.parent.clone();
        let mode = draft.mode;
        let open = draft.open_after_create;
        self.transfer.set_creation_panel(None);
        match draft.kind {
            Kind::Folder => self.start_sftp_mkdir_job(
                file_browser_join(panel.backend, &parent, name),
                parent,
                mode,
                open,
                window,
                cx,
            ),
            Kind::File => self.start_sftp_create_file_job(
                file_browser_join(panel.backend, &parent, name),
                parent,
                mode,
                open,
                window,
                cx,
            ),
            Kind::Symlink => self.start_sftp_symlink_job(
                remote_child_path(&parent, name),
                draft.target().trim().to_owned(),
                parent,
                window,
                cx,
            ),
        }
        true
    }
}
