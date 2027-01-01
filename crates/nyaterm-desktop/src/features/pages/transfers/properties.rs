use super::{
    format_permissions_octal, normalized_transfer_browser_path, parse_transfer_mode,
    remote_file_name, remote_parent_path, transfer_properties_state_from_entry,
};
use crate::features::NyaTermApp;
use crate::features::file_manager::properties::FileManagerPropertiesTarget;
use crate::features::runtime_jobs::await_blocking_result;
use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobResult, TransferJobState,
    TransferJobStatus, TransferPropertiesField,
};
use gpui::{Context, IntoElement as _, Window};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::{RemoteFilePath, SftpAttributeUpdate, SftpFileEntry, SftpFileType};
use nyaterm_i18n::t;

impl TransferPropertiesField {
    pub(super) fn input_id(self) -> &'static str {
        match self {
            Self::Owner => "transfer.properties.owner",
            Self::Group => "transfer.properties.group",
            Self::Mode => "transfer.properties.mode",
            Self::SymlinkTarget => "transfer.properties.symlink-target",
        }
    }

    fn value(self, state: &crate::models::TransferPropertiesState) -> &str {
        match self {
            Self::Owner => &state.owner_value,
            Self::Group => &state.group_value,
            Self::Mode => &state.mode_value,
            Self::SymlinkTarget => &state.symlink_target_value,
        }
    }
}

const FIELDS: [TransferPropertiesField; 4] = [
    TransferPropertiesField::Owner,
    TransferPropertiesField::Group,
    TransferPropertiesField::Mode,
    TransferPropertiesField::SymlinkTarget,
];

impl NyaTermApp {
    pub(in crate::features) fn open_file_manager_properties_dialog(
        &mut self,
        entry: SftpFileEntry,
        target: FileManagerPropertiesTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer
            .open_properties_dialog(transfer_properties_state_from_entry(
                entry,
                target.endpoint.session_id().map(str::to_owned),
            ));
        self.transfer.set_properties_target(target);
        self.open_transfer_properties_component_dialog(window, cx);
        if let Some(target) = self.transfer.properties_target().cloned() {
            self.start_file_manager_properties_job(target, None, window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_current_transfer_browser_properties(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = normalized_transfer_browser_path(self.transfer.browser_view().path);
        if path.trim().is_empty() {
            self.shell
                .set_status("open a remote directory first".to_string());
            cx.notify();
            return;
        }
        let name = remote_file_name(&path);
        let entry = SftpFileEntry {
            mtp_object: None,
            name: if name.is_empty() { path.clone() } else { name },
            path,
            file_type: SftpFileType::Directory,
            size: Some(0),
            permissions: None,
            owner: String::new(),
            group: String::new(),
            modified_at: None,
            raw_path_token: None,
            symlink_target_is_directory: false,
        };
        self.open_transfer_properties(entry, window, cx);
    }

    pub(super) fn open_selected_transfer_properties(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.selected_transfer_entry() else {
            self.shell
                .set_status("select a remote item first".to_string());
            cx.notify();
            return;
        };
        self.transfer
            .open_properties_dialog(transfer_properties_state_from_entry(
                entry.clone(),
                self.session.active_id_owned(),
            ));
        self.shell
            .set_status("remote properties opened".to_string());
        self.open_transfer_properties_component_dialog(window, cx);
        self.start_sftp_properties_load_job(entry.remote_path(), window, cx);
        cx.notify();
    }

    pub(super) fn open_transfer_properties(
        &mut self,
        entry: SftpFileEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer.select_browser_path(entry.path.clone());
        self.transfer.set_remote_path(entry.path.clone());
        self.transfer
            .open_properties_dialog(transfer_properties_state_from_entry(
                entry.clone(),
                self.session.active_id_owned(),
            ));
        self.shell
            .set_status("remote properties opened".to_string());
        self.open_transfer_properties_component_dialog(window, cx);
        self.start_sftp_properties_load_job(entry.remote_path(), window, cx);
        cx.notify();
    }

    pub(super) fn close_transfer_properties(&mut self, cx: &mut Context<Self>) {
        self.transfer.close_properties_dialog();
        self.shell
            .set_status("remote properties closed".to_string());
        cx.notify();
    }

    pub(super) fn open_transfer_properties_component_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.transfer.properties_dialog() else {
            return;
        };
        let title = t!(
            "fileExplorer.propertiesOf",
            name = truncate_preview(&state.entry.name, 42)
        )
        .to_string();
        let read_only =
            if let Some(target) = self.transfer.properties_target() {
                self.file_browser_backend_for_endpoint(&target.endpoint)
                    != nyaterm_files::file_browser::FileBrowserBackendKind::Remote
            } else {
                state.session_id.as_deref().and_then(|session_id| {
                    self.session.file_browser_backend_for_session(session_id)
                }) == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local)
            };
        let primary_label = if read_only {
            t!("common.close").to_string()
        } else {
            t!("common.save").to_string()
        };
        let mut form = LocalForm::default();
        for field in FIELDS {
            let placeholder = match field {
                TransferPropertiesField::Owner => t!("fileExplorer.owner").to_string(),
                TransferPropertiesField::Group => t!("fileExplorer.group").to_string(),
                TransferPropertiesField::Mode => "0644".into(),
                TransferPropertiesField::SymlinkTarget => {
                    t!("fileExplorer.symlinkTarget").to_string()
                }
            };
            form.input(
                field.input_id().into(),
                field.value(state),
                TextInputSetup::placeholder(placeholder),
                move |app, text, cx| app.apply_transfer_properties_input(field, text, cx),
                cx,
            );
        }
        // Older dialogs can remain in the window stack after a replacement.
        let key = TransferPropertiesField::Mode.input_id();
        let id = form.field(key).expect("mode is always mounted").entity_id();
        let current = move |app: &NyaTermApp| {
            app.transfer
                .properties_input(key)
                .is_some_and(|field| field.entity_id() == id)
        };
        let dialog = self.open_tracked_form_dialog(
            (
                title,
                460.,
                primary_label,
                move |app, _, cx| {
                    if current(app) {
                        app.transfer_properties_dialog_content(cx)
                    } else {
                        gpui::div().into_any_element()
                    }
                },
                move |app, window, cx| !current(app) || app.submit_transfer_properties(window, cx),
                move |app, cx| {
                    if current(app) {
                        app.close_transfer_properties(cx)
                    }
                },
            ),
            window,
            cx,
        );
        self.transfer.mount_properties_form(form, dialog);
    }

    fn apply_transfer_properties_input(
        &mut self,
        field: TransferPropertiesField,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let filtered = normalize_transfer_properties_input(field, text);
        if filtered != text
            && let Some(input) = self.transfer.properties_input(field.input_id())
        {
            input.update(cx, |input, cx| input.set_content(&filtered, cx));
        }
        if self.transfer.set_properties_input(field, filtered) {
            cx.notify();
        }
    }

    pub(super) fn toggle_transfer_properties_identity_picker(
        &mut self,
        field: TransferPropertiesField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.transfer.properties_dialog() else {
            return;
        };
        let open = match field {
            TransferPropertiesField::Owner => !state.owner_picker_open,
            TransferPropertiesField::Group => !state.group_picker_open,
            _ => return,
        };
        self.transfer.set_properties_picker_open(field, open);
        if open {
            if let Some(input) = self.transfer.properties_input(field.input_id()) {
                window.focus(&input.read(cx).focus_handle(), cx);
            }
        } else {
            cx.notify();
            return;
        }
        let Some(generation) = self.transfer.begin_properties_identity_catalog(field) else {
            cx.notify();
            return;
        };
        let service = if let Some(target) = self.transfer.properties_target().cloned() {
            self.file_browser_service_for_endpoint(&target.endpoint)
                .ok()
        } else {
            let session_id = self
                .transfer
                .properties_dialog()
                .and_then(|state| state.session_id.clone());
            session_id.and_then(|id| self.file_browser_service_for_session(&id).ok())
        };
        let database = match field {
            TransferPropertiesField::Owner => "passwd",
            TransferPropertiesField::Group => "group",
            _ => return,
        };
        let task = self
            .blocking_jobs
            .submit_task("sftp-identity-catalog", move |_| {
                service
                    .ok_or_else(|| anyhow::anyhow!("remote identity catalog unavailable"))
                    .and_then(|service| service.list_sftp_identities(database))
            });
        cx.spawn(async move |app, cx| {
            let result = await_blocking_result(task).await;
            let _ = app.update(cx, |app, cx| match result {
                Ok(candidates) => {
                    if app
                        .transfer
                        .complete_properties_identity_catalog(field, generation, candidates)
                    {
                        cx.notify();
                    }
                }
                Err(_) => {
                    if app
                        .transfer
                        .fail_properties_identity_catalog(field, generation)
                    {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn select_transfer_properties_identity(
        &mut self,
        field: TransferPropertiesField,
        identity: nyaterm_files::sftp::SftpRemoteIdentity,
        cx: &mut Context<Self>,
    ) {
        if self.transfer.select_properties_identity(field, &identity) {
            self.sync_transfer_properties_inputs(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn sync_transfer_properties_inputs(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.transfer.properties_dialog() else {
            return;
        };
        for field in FIELDS {
            if let Some(input) = self.transfer.properties_input(field.input_id()) {
                input.update(cx, |input, cx| input.set_content(field.value(state), cx));
            }
        }
    }

    pub(super) fn start_sftp_properties_load_job(
        &mut self,
        remote_path: RemoteFilePath,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let service = match self.active_file_browser_service() {
            Ok(service) => service,
            Err(error) => {
                self.transfer.set_properties_error(error.to_string());
                self.shell.set_status(error.to_string());
                cx.notify();
                return;
            }
        };
        let remote_display_path = remote_path.display_path.clone();
        let id = self.transfer.next_transfer_job_id("sftp-properties");
        self.transfer.track_properties_job(&id);
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: id.clone(),
            session_id: self.session.active_id_owned(),
            kind: TransferJobKind::LoadProperties {
                remote_path: remote_display_path.clone(),
            },
            status: TransferJobStatus::Running,
            detail: format!("Loading properties for {remote_display_path}"),
            created_at_ms: TransferJobState::now_ms(),
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: None,
            control: None,
            speed: Default::default(),
        });
        self.transfer
            .set_browser_status(format!("Loading properties for {remote_display_path}"));
        let transfer_tx = self.transfer.transfer_event_sender();
        self.submit_transfer_blocking_job(
            "sftp-load-properties",
            id.clone(),
            transfer_tx.clone(),
            move || {
                let result = service
                    .remote_file_properties(&remote_path)
                    .map(|properties| TransferJobOutput::PropertiesLoaded {
                        remote_path: remote_display_path,
                        properties,
                    })
                    .map_err(|error| error.to_string());
                let _ = transfer_tx.unbounded_send(TransferJobResult {
                    id,
                    event: TransferJobEvent::Finished(result),
                });
            },
        );
        cx.notify();
    }

    pub(super) fn submit_transfer_properties(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.transfer.properties_dialog() else {
            self.shell
                .set_status("no remote properties dialog is active".to_string());
            cx.notify();
            return true;
        };
        if state.saving {
            return false;
        }
        if let Some(target) = self.transfer.properties_target().cloned() {
            if !self.file_manager_properties_target_available(&target, cx) {
                self.transfer
                    .set_properties_error(t!("fileManager.sourceUnavailable").to_string());
                cx.notify();
                return false;
            }
            if self.file_browser_backend_for_endpoint(&target.endpoint)
                != nyaterm_files::file_browser::FileBrowserBackendKind::Remote
            {
                self.close_transfer_properties(cx);
                return true;
            }
        } else if state.session_id.is_none()
            || state.session_id.as_deref() != self.session.active_id()
        {
            self.transfer
                .set_properties_error(t!("fileManager.sourceUnavailable").to_string());
            cx.notify();
            return false;
        }
        if state
            .session_id
            .as_deref()
            .and_then(|session_id| self.session.file_browser_backend_for_session(session_id))
            == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local)
        {
            self.close_transfer_properties(cx);
            return true;
        }
        let Some(properties) = state.properties.as_ref() else {
            self.shell
                .set_status("remote properties are still loading".to_string());
            cx.notify();
            return false;
        };
        if properties.file_type == nyaterm_files::sftp::SftpFileType::Symlink {
            if state.symlink_target_value.is_empty() || state.symlink_target_value.contains('\0') {
                self.transfer
                    .set_properties_error(t!("fileExplorer.symlinkTargetRequired").to_string());
                cx.notify();
                return false;
            }
            if properties.symlink_target.as_deref() == Some(state.symlink_target_value.as_str()) {
                self.close_transfer_properties(cx);
                return true;
            }
            let path = RemoteFilePath {
                mtp_object: None,
                display_path: properties.path.clone(),
                raw_path_token: state.entry.raw_path_token.clone(),
            };
            let parent = remote_parent_path(&state.entry.path);
            let link = state.symlink_target_value.clone();
            self.transfer.begin_properties_save();
            self.start_sftp_properties_update_job(
                path,
                parent,
                SftpAttributeUpdate {
                    symlink_target: Some(link),
                    ..Default::default()
                },
                window,
                cx,
            );
            return false;
        }
        let mode = match parse_transfer_mode(&state.mode_value) {
            Some(mode) => mode,
            None => {
                self.transfer
                    .set_properties_error("Mode must be a 3 or 4 digit octal value.".to_string());
                cx.notify();
                return false;
            }
        };
        let owner = state.owner_value.trim().to_string();
        let group = state.group_value.trim().to_string();
        if owner.is_empty() || group.is_empty() {
            self.transfer
                .set_properties_error("Owner and group are required.".to_string());
            cx.notify();
            return false;
        }
        let initial_mode = properties
            .permissions
            .map(format_permissions_octal)
            .unwrap_or_else(|| "0644".to_string());
        let owner = ownership_update(owner, state.selected_uid, &properties.owner, properties.uid);
        let group = ownership_update(group, state.selected_gid, &properties.group, properties.gid);
        let update = SftpAttributeUpdate {
            symlink_target: None,
            mode: (state.mode_value != initial_mode).then_some(mode),
            owner,
            group,
            recursive: state.recursive && properties.is_directory(),
        };
        if update.mode.is_none() && update.owner.is_none() && update.group.is_none() {
            self.close_transfer_properties(cx);
            return true;
        }
        let path = RemoteFilePath {
            mtp_object: None,
            display_path: properties.path.clone(),
            raw_path_token: state.entry.raw_path_token.clone(),
        };
        let parent = remote_parent_path(&state.entry.path);
        self.transfer.begin_properties_save();
        self.start_sftp_properties_update_job(path, parent, update, window, cx);
        false
    }

    pub(super) fn start_sftp_properties_update_job(
        &mut self,
        remote_path: RemoteFilePath,
        parent_path: String,
        update: SftpAttributeUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = self.transfer.properties_target().cloned() {
            self.start_file_manager_properties_job(target, Some(update), window, cx);
            return;
        }
        let service = match self.active_file_browser_service() {
            Ok(service) => service,
            Err(error) => {
                self.transfer.set_properties_error(error.to_string());
                self.shell.set_status(error.to_string());
                cx.notify();
                return;
            }
        };
        let remote_display_path = remote_path.display_path.clone();
        let id = self.transfer.next_transfer_job_id("sftp-update-properties");
        self.transfer.track_properties_job(&id);
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: id.clone(),
            session_id: self.session.active_id_owned(),
            kind: TransferJobKind::UpdateProperties {
                remote_path: remote_display_path.clone(),
                parent_path: parent_path.clone(),
            },
            status: TransferJobStatus::Running,
            detail: format!("Updating properties for {remote_display_path}"),
            created_at_ms: TransferJobState::now_ms(),
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: None,
            control: None,
            speed: Default::default(),
        });
        self.transfer
            .set_browser_status(format!("Updating properties for {remote_display_path}"));
        let transfer_tx = self.transfer.transfer_event_sender();
        self.submit_transfer_blocking_job(
            "sftp-update-properties",
            id.clone(),
            transfer_tx.clone(),
            move || {
                let result = (|| {
                    service.update_remote_path_attributes(&remote_path, update)?;
                    // Keep read-back errors visible even though the dialog closes on success.
                    service.remote_file_properties(&remote_path)?;
                    let entries = service.list_dir(&parent_path)?;
                    Ok(TransferJobOutput::PropertiesUpdated {
                        remote_path: remote_display_path,
                        parent_path,
                        entries,
                    })
                })()
                .map_err(|error: anyhow::Error| error.to_string());
                let _ = transfer_tx.unbounded_send(TransferJobResult {
                    id,
                    event: TransferJobEvent::Finished(result),
                });
            },
        );
        cx.notify();
    }
}

fn normalize_transfer_properties_input(field: TransferPropertiesField, text: &str) -> String {
    if field == TransferPropertiesField::Mode {
        text.chars()
            .filter(|value| ('0'..='7').contains(value))
            .take(4)
            .collect()
    } else {
        text.to_string()
    }
}

// Only explicit selections carry an authoritative ID. Preserve manually entered
// names for backends that support lookup and numeric input for SFTP-only hosts.
fn ownership_update(
    value: String,
    selected: Option<u32>,
    original: &str,
    id: Option<u32>,
) -> Option<String> {
    if let Some(selected) = selected {
        return (Some(selected) != id).then(|| selected.to_string());
    }
    (value != original && id.is_none_or(|id| value != id.to_string())).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::{normalize_transfer_properties_input, ownership_update};
    use crate::models::TransferPropertiesField;

    #[test]
    fn properties_mode_input_keeps_four_octal_digits() {
        assert_eq!(
            normalize_transfer_properties_input(TransferPropertiesField::Mode, "09a7555"),
            "0755"
        );
    }

    #[test]
    fn properties_owner_and_group_input_are_not_filtered() {
        assert_eq!(
            normalize_transfer_properties_input(TransferPropertiesField::Owner, "dev team"),
            "dev team"
        );
        assert_eq!(
            normalize_transfer_properties_input(TransferPropertiesField::Group, "release-team"),
            "release-team"
        );
    }
    #[test]
    fn ownership_updates_use_explicit_ids_and_preserve_manual_input() {
        assert_eq!(
            ownership_update("www".into(), Some(1001), "old", Some(1)).as_deref(),
            Some("1001")
        );
        assert_eq!(
            ownership_update("www".into(), Some(1001), "1001", Some(1001)),
            None
        );
        assert_eq!(
            ownership_update("manual".into(), None, "www", Some(1)).as_deref(),
            Some("manual")
        );
        assert_eq!(ownership_update("1".into(), None, "www", Some(1)), None);
    }
}
