//! The editor owns its only mutable draft and the controls for the visible scope.
use super::{
    ASSET_BATCH_SELECT_PREFIX, AssetBatchEditDraft,
    basis::{batch_kind_value, parse_batch_kind, select_initial_value},
    field_policy::{batch_field_select_id, batch_field_text_input_id},
    fields::{BatchFieldKey, FieldBasis},
    options,
    snapshot::AssetBatchEditSnapshot,
};
use crate::features::{
    local_form::{AppearanceChanged, FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};
use gpui::{App, Context, EventEmitter, IntoElement, Render, Window};
use nyaterm_core::models::connection_batch::{ConnectionBatchEdit, ConnectionBatchKind};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaInputState, NyaSelectGroup};
use std::collections::HashMap;

pub(super) enum AssetBatchEditEvent {
    Scope(Option<ConnectionBatchKind>),
    RefreshRdp,
    Browse(u64),
    Save,
    Close,
}

pub(in crate::features) struct AssetBatchEditPanel {
    pub(in crate::features) draft: AssetBatchEditDraft,
    pub(in crate::features) controls: LocalForm,
    pub(super) appearance: FormAppearance,
    pub(super) closed: bool,
    directory_generation: u64,
}

impl EventEmitter<AssetBatchEditEvent> for AssetBatchEditPanel {}
impl EventEmitter<AppearanceChanged> for AssetBatchEditPanel {}

impl Render for AssetBatchEditPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.asset_batch_edit_window_view(window.viewport_size().width, window.rem_size(), cx)
    }
}

impl AssetBatchEditPanel {
    pub(super) fn new(
        draft: AssetBatchEditDraft,
        appearance: FormAppearance,
        snapshot: AssetBatchEditSnapshot,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self {
            draft,
            appearance,
            controls: LocalForm::default(),
            closed: false,
            directory_generation: 0,
        };
        panel.seed_asset_batch_inputs(snapshot, cx);
        panel
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            cx.emit(AssetBatchEditEvent::Close);
        }
    }
    pub(super) fn discard(&mut self, cx: &mut App) {
        self.closed = true;
        self.controls.discard(cx);
        self.draft = AssetBatchEditDraft::default();
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if !self.closed && !self.draft.saving() {
            cx.emit(AssetBatchEditEvent::Save);
        }
    }
    pub(super) fn prepare_save(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<HashMap<Option<ConnectionBatchKind>, ConnectionBatchEdit>> {
        if self.closed || self.draft.saving() {
            return None;
        }
        match self.draft.build_edits() {
            Ok(edits) => {
                self.directory_generation += 1;
                self.draft.set_saving(true);
                self.draft.set_error(None);
                Some(edits)
            }
            Err(error) => {
                self.draft.set_error(Some(error.into()));
                cx.notify();
                None
            }
        }
    }

    pub(super) fn prompt_asset_batch_custom_drive_path(&mut self, cx: &mut Context<Self>) {
        if self.closed || self.draft.saving() {
            return;
        }
        self.directory_generation += 1;
        cx.emit(AssetBatchEditEvent::Browse(self.directory_generation));
    }

    pub(super) fn accepts_directory(&self, generation: u64) -> bool {
        !self.closed
            && !self.draft.saving()
            && self.directory_generation == generation
            && self.draft.display_kind() == Some(ConnectionBatchKind::Rdp)
            && self
                .draft
                .field_available(BatchFieldKey::RdpCustomDrivePath)
    }

    pub(super) fn apply_directory(&mut self, path: String, cx: &mut Context<Self>) {
        self.directory_generation += 1;
        self.draft
            .set_value(BatchFieldKey::RdpCustomDrivePath, path);
        self.refresh_asset_batch_field_input(BatchFieldKey::RdpCustomDrivePath, cx);
        cx.notify();
    }

    pub(in crate::features) fn set_asset_batch_scope(
        &mut self,
        kind: Option<ConnectionBatchKind>,
        cx: &mut Context<Self>,
    ) {
        if !self.closed && !self.draft.saving() && self.draft.display_kind() != kind {
            cx.emit(AssetBatchEditEvent::Scope(kind));
        }
    }

    pub(super) fn change_scope(&mut self, kind: Option<ConnectionBatchKind>, cx: &mut App) -> bool {
        if !self.draft.set_scope(kind) {
            return false;
        }
        self.directory_generation += 1;
        self.controls.discard(cx);
        true
    }

    fn field_changed(&mut self, field: BatchFieldKey, cx: &mut Context<Self>) {
        match field {
            BatchFieldKey::RdpBackend | BatchFieldKey::RdpDisplayMode => {
                self.directory_generation += 1;
                cx.emit(AssetBatchEditEvent::RefreshRdp);
            }
            BatchFieldKey::RdpCustomDrivePath => self.directory_generation += 1,
            _ => {}
        }
        cx.notify();
    }

    fn apply_select(&mut self, field: BatchFieldKey, value: &str, cx: &mut Context<Self>) {
        if self.closed || self.draft.saving() {
            return;
        }
        if field.is_bool() {
            self.draft.set_bool_value(field, value == "true");
        } else {
            self.draft.set_value(field, value.to_owned());
        }
        self.field_changed(field, cx);
    }

    pub(super) fn set_asset_batch_bool_value(
        &mut self,
        field: BatchFieldKey,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        if self.closed || self.draft.saving() {
            return;
        }
        self.draft.set_bool_value(field, value);
        self.field_changed(field, cx);
    }

    fn input(
        &mut self,
        field: BatchFieldKey,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<NyaInputState> {
        self.controls.input(
            batch_field_text_input_id(field),
            seed,
            setup,
            move |panel, value, cx| {
                if panel.closed || panel.draft.saving() {
                    return;
                }
                panel.draft.set_value(field, value.to_string());
                panel.field_changed(field, cx);
            },
            cx,
        )
    }
    pub(in crate::features) fn select_asset_batch_section(
        &mut self,
        section: crate::models::ConnectionEditorSection,
        cx: &mut Context<Self>,
    ) {
        if self.draft.set_section(section) {
            cx.notify();
        }
    }

    /// Move the section rail like the connection editor: up/down plus home/end.
    pub(in crate::features) fn asset_batch_navigation_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let (kind_tab, current) = {
            let draft = &self.draft;
            let kind_tab = draft
                .display_kind()
                .map(crate::models::ConnectionKindTab::from_batch_kind)
                .unwrap_or(crate::models::ConnectionKindTab::Ssh);
            let sections = crate::models::ConnectionEditorSection::for_kind(kind_tab, false);
            let current = draft
                .section()
                .filter(|section| sections.contains(section))
                .unwrap_or(sections[0]);
            (kind_tab, current)
        };
        let sections = if self.draft.display_kind().is_none() {
            &[crate::models::ConnectionEditorSection::Basic][..]
        } else {
            crate::models::ConnectionEditorSection::for_kind(kind_tab, false)
        };
        let index = sections
            .iter()
            .position(|section| *section == current)
            .unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "up" => Some(index.saturating_sub(1)),
            "down" => Some((index + 1).min(sections.len() - 1)),
            "home" => Some(0),
            "end" => Some(sections.len() - 1),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        self.select_asset_batch_section(sections[next], cx);
        true
    }

    /// Clicking the rail keeps keyboard navigation alive, as in the editor.
    pub(in crate::features) fn focus_asset_batch_navigation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(focus) = self.draft.navigation_focus().cloned() {
            window.focus(&focus, cx);
        }
    }
    fn refresh_asset_batch_field_input(&mut self, field: BatchFieldKey, cx: &mut Context<Self>) {
        let draft = &self.draft;
        let value = if field == BatchFieldKey::Password {
            draft.replacement_password()
        } else {
            draft.value(field)
        }
        .to_string();
        let selected = select_initial_value(draft, field);
        if let Some(input) = self.controls.field(&batch_field_text_input_id(field)) {
            input.update(cx, |state, cx| {
                if state.value(cx) != value {
                    state.set_content_silent(&value, cx);
                }
            });
        }
        if let Some(select) = self.controls.selects.field(&batch_field_select_id(field)) {
            select.update(cx, |state, cx| state.set_selected_value(selected, cx));
        }
    }

    pub(super) fn reseed_asset_batch_inputs(
        &mut self,
        snapshot: AssetBatchEditSnapshot,
        cx: &mut Context<Self>,
    ) {
        for field in super::fields::EDITABLE_FIELDS {
            self.refresh_asset_batch_field_input(field, cx);
        }
        self.seed_asset_batch_inputs(snapshot, cx);
        cx.notify();
    }
    /// Undo: restore the row's original value without producing a patch.
    pub(in crate::features) fn undo_asset_batch_field(
        &mut self,
        field: BatchFieldKey,
        cx: &mut Context<Self>,
    ) {
        if self.closed || self.draft.saving() {
            return;
        }
        self.draft.undo_field(field);
        self.refresh_asset_batch_field_input(field, cx);
        self.field_changed(field, cx);
    }
    /// Restore default: write the row's documented default as `Clear`.
    pub(in crate::features) fn reset_asset_batch_field(
        &mut self,
        field: BatchFieldKey,
        cx: &mut Context<Self>,
    ) {
        if self.closed || self.draft.saving() {
            return;
        }
        self.draft.reset_field(field);
        self.refresh_asset_batch_field_input(field, cx);
        self.field_changed(field, cx);
    }
    pub(in crate::features) fn clear_asset_batch_password(&mut self, cx: &mut Context<Self>) {
        self.reset_asset_batch_field(BatchFieldKey::Password, cx);
    }
    pub(super) fn seed_asset_batch_inputs(
        &mut self,
        snapshot: AssetBatchEditSnapshot,
        cx: &mut Context<Self>,
    ) {
        for (field, hint) in [
            (BatchFieldKey::SpiceTcpPort, t!("spice.tcpPort")),
            (BatchFieldKey::SpiceTlsPort, t!("spice.tlsPort")),
            (BatchFieldKey::SpiceHttpProxy, t!("spice.httpProxy")),
            (BatchFieldKey::SpiceCaPem, t!("spice.caPem")),
            (
                BatchFieldKey::SpiceCertificateSubject,
                t!("spice.certificateSubject"),
            ),
            (
                BatchFieldKey::SpiceReconnectAttempts,
                t!("spice.reconnectAttempts"),
            ),
            (
                BatchFieldKey::Description,
                t!("assets.batch.placeholderDescription"),
            ),
            (BatchFieldKey::Port, t!("assets.batch.placeholderPort")),
            (
                BatchFieldKey::Username,
                t!("assets.batch.placeholderUsername"),
            ),
            (
                BatchFieldKey::SftpShellTimeout,
                t!("assets.batch.placeholderShellTimeout"),
            ),
            (
                BatchFieldKey::PostLoginCommand,
                t!("assets.batch.placeholderPostLoginCommand"),
            ),
            (
                BatchFieldKey::PostLoginDelay,
                t!("assets.batch.placeholderPostLoginDelay"),
            ),
            (BatchFieldKey::SshKex, t!("assets.batch.placeholderSshKex")),
            (
                BatchFieldKey::SshCiphers,
                t!("assets.batch.placeholderSshCiphers"),
            ),
            (
                BatchFieldKey::SshMacs,
                t!("assets.batch.placeholderSshMacs"),
            ),
            (
                BatchFieldKey::SshHostKeys,
                t!("assets.batch.placeholderSshHostKeys"),
            ),
            (BatchFieldKey::Tags, t!("assets.batch.placeholderValue")),
            (
                BatchFieldKey::SshAuthAgentEnvironment,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::SshAuthAgentSocket,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::ShellPath,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::ShellArgs,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::WorkingDir,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetKeepAlive,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginTimeout,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginRetries,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginUserPrompt,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginPasswordPrompt,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginSuccessPrompt,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::TelnetAutoLoginFailurePrompt,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::RdpDomain,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::RdpDriveLetters,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::RdpCustomDrivePath,
                t!("assets.batch.placeholderValue"),
            ),
            (BatchFieldKey::RdpWidth, t!("assets.batch.placeholderValue")),
            (
                BatchFieldKey::RdpHeight,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::RdpReconnectAttempts,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::VncReconnectAttempts,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::AdbDirectory,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::AdbScreenMaxSize,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::AdbScreenFps,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::AdbScreenBitRate,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::FtpInitialDirectory,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::FtpLocalInitialDirectory,
                t!("assets.batch.placeholderValue"),
            ),
            (
                BatchFieldKey::FtpConnectTimeout,
                t!("assets.batch.placeholderValue"),
            ),
        ] {
            let (seed, placeholder, disabled) = {
                let draft = &self.draft;
                match draft.basis(field) {
                    FieldBasis::Inapplicable => (
                        draft.value(field).to_string(),
                        t!("assets.batch.inapplicable").to_string(),
                        true,
                    ),
                    FieldBasis::Mixed => (
                        draft.value(field).to_string(),
                        t!("assets.batch.keepPlaceholder").to_string(),
                        false,
                    ),
                    FieldBasis::Uniform => {
                        let value = draft.value(field).to_string();
                        let placeholder = if value.is_empty() {
                            String::new()
                        } else {
                            hint.to_string()
                        };
                        (value, placeholder, false)
                    }
                }
            };
            let input = self.input(field, &seed, TextInputSetup::placeholder(placeholder), cx);

            let disabled = disabled || !self.draft.field_available(field) || self.draft.saving();
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }

        {
            let (placeholder, disabled) = {
                let draft = &self.draft;
                match draft.basis(BatchFieldKey::Password) {
                    FieldBasis::Inapplicable => (t!("assets.batch.inapplicable").to_string(), true),
                    FieldBasis::Mixed => (t!("assets.batch.mixed").to_string(), false),
                    FieldBasis::Uniform => {
                        (draft.value(BatchFieldKey::Password).to_string(), false)
                    }
                }
            };
            // Restore only a replacement typed in this session. Stored credentials
            // contribute a set/unset hint and never enter the control.
            let mut setup = TextInputSetup::masked();
            setup.placeholder = placeholder.into();
            let seed = self.draft.replacement_password().to_string();
            let input = self.input(BatchFieldKey::Password, &seed, setup, cx);
            let disabled = disabled || self.draft.saving();
            input.update(cx, |state, cx| state.set_disabled(disabled, cx));
        }

        {
            let selected = self
                .draft
                .display_kind()
                .map(batch_kind_value)
                .unwrap_or("common");
            self.controls.select(
                format!("{ASSET_BATCH_SELECT_PREFIX}kind").into(),
                options::scope_select_options(&self.draft),
                Some(selected.to_owned()),
                self.draft.saving(),
                |panel, value, cx| panel.set_asset_batch_scope(parse_batch_kind(value), cx),
                cx,
            );
        }

        let AssetBatchEditSnapshot {
            choices,
            mut proxies,
            mut jumps,
        } = snapshot;
        for (field, options) in choices {
            let groups = match field {
                BatchFieldKey::Proxy => std::mem::take(&mut proxies),
                BatchFieldKey::ProxyJump => std::mem::take(&mut jumps),
                _ => Vec::new(),
            };
            self.seed_asset_batch_select(field, options, groups, cx);
        }
    }

    fn seed_asset_batch_select(
        &mut self,
        field: BatchFieldKey,
        options: Vec<nyaterm_ui::NyaSelectOption>,
        groups: Vec<NyaSelectGroup>,
        cx: &mut Context<Self>,
    ) {
        let (selected, placeholder, disabled) = {
            let draft = &self.draft;
            match draft.basis(field) {
                FieldBasis::Inapplicable => (
                    select_initial_value(draft, field),
                    t!("assets.batch.inapplicable").to_string(),
                    true,
                ),
                FieldBasis::Mixed => (
                    select_initial_value(draft, field),
                    t!("assets.batch.keepPlaceholder").to_string(),
                    false,
                ),
                FieldBasis::Uniform => (select_initial_value(draft, field), String::new(), false),
            }
        };
        let options = options
            .into_iter()
            .filter(|option| {
                !option.value().is_empty()
                    && !(field == BatchFieldKey::Encoding && option.value() == "global")
                    && !(field == BatchFieldKey::SftpFilenameEncoding
                        && option.value() == "terminal")
            })
            .collect();
        let disabled = disabled || !self.draft.field_available(field) || self.draft.saving();
        let select = self.controls.select(
            batch_field_select_id(field),
            options,
            selected,
            disabled,
            move |panel, value, cx| panel.apply_select(field, value, cx),
            cx,
        );
        select.update(cx, |state, cx| {
            match field {
                BatchFieldKey::Proxy => {
                    state.set_groups(groups, cx);
                    state.set_search_placeholder(Some(t!("network.routeProxies").to_string()), cx);
                }
                BatchFieldKey::ProxyJump => {
                    state.set_groups(groups, cx);
                    state.set_search_placeholder(Some(t!("network.routeHosts").to_string()), cx);
                }
                _ => {}
            }
            if matches!(field, BatchFieldKey::Proxy | BatchFieldKey::ProxyJump) {
                let empty = if field == BatchFieldKey::Proxy {
                    t!("network.noProxyConfigs")
                } else {
                    t!("network.routeNoJump")
                };
                state.set_group_presentation(
                    false,
                    false,
                    empty,
                    t!("savedConnections.noResults"),
                    cx,
                );
            }
            state.set_placeholder(gpui::SharedString::from(placeholder), cx);
        });
    }
}
