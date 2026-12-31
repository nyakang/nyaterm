//! A registry of real text inputs, keyed by an id the caller picks.
//!
//! Ordinary form, prompt and search inputs use [`NyaInputState`] entities
//! backed by `gpui-kit`. The paste review uses the shared document-editor
//! wrapper, while the terminal and remote file editor keep dedicated input
//! handlers because their selection and command semantics are different.
//!
//! The connection editor owns dedicated [`NyaInputState`] entities for fields
//! with custom focus choreography. For smaller panels, the fields live here
//! instead, keyed by a string id and created the first time a panel renders one.
//! A panel needs no state of its own beyond the value it already keeps, and
//! edits arrive as one event with the id attached.

use std::collections::HashMap;

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use nyaterm_ui::{
    NyaInput, NyaInputEvent, NyaInputKind, NyaInputShell, NyaInputState, NyaNumberInputEvent,
    NyaNumberInputOptions, NyaNumberInputState, NyaSearchInput,
};

use super::NyaTermApp;

pub(in crate::features) use nyaterm_ui::input_chrome::{
    ORDINARY_INPUT_SHELL_PADDING_X_PX, ordinary_input_focus_ring, ordinary_input_shell_border_color,
};

/// How a field should behave, for the one call that creates it.
///
/// Only read when the field is first seen; later renders reuse the entity, so
/// changing this for an existing id has no effect until the id is forgotten.
#[derive(Default, Clone)]
pub(in crate::features) struct TextInputSetup {
    pub placeholder: SharedString,
    pub masked: bool,
    pub kind: NyaInputKind,
    pub multi_line: bool,
    pub submit_on_enter: bool,
    /// A multi-line box holding source, rendered with a line-number gutter.
    pub code: bool,
}

impl TextInputSetup {
    pub(super) fn create(
        self,
        seed: &str,
        language: Option<SharedString>,
        cx: &mut App,
    ) -> Entity<NyaInputState> {
        cx.new(|cx| {
            let input = NyaInputState::new(cx, seed.to_string()).placeholder(self.placeholder);
            let input = if self.code {
                input.code(Some(4))
            } else if self.multi_line {
                input.multi_line(Some(4))
            } else {
                input
            };
            let input = if let Some(language) = language {
                input.language(language)
            } else {
                input
            };
            input
                .kind(self.kind)
                .masked(self.masked)
                .submit_on_enter(self.submit_on_enter)
        })
    }

    pub fn placeholder(placeholder: impl Into<SharedString>) -> Self {
        Self {
            placeholder: placeholder.into(),
            ..Default::default()
        }
    }

    pub fn masked() -> Self {
        Self {
            masked: true,
            kind: NyaInputKind::Password,
            ..Default::default()
        }
    }

    pub fn secret() -> Self {
        Self {
            kind: NyaInputKind::Secret,
            ..Self::masked()
        }
    }

    pub fn new_password() -> Self {
        Self {
            kind: NyaInputKind::NewPassword,
            ..Self::masked()
        }
    }

    pub fn one_time_code(masked: bool) -> Self {
        Self {
            kind: NyaInputKind::OneTimeCode,
            masked,
            ..Default::default()
        }
    }

    pub fn multi_line(placeholder: impl Into<SharedString>) -> Self {
        Self {
            placeholder: placeholder.into(),
            masked: false,
            kind: NyaInputKind::Text,
            multi_line: true,
            submit_on_enter: false,
            code: false,
        }
    }

    /// A script box: multi-line, with the gutter Tauri hand-rolls for its command
    /// editor.
    pub fn code(placeholder: impl Into<SharedString>) -> Self {
        Self {
            placeholder: placeholder.into(),
            masked: false,
            kind: NyaInputKind::Text,
            multi_line: true,
            submit_on_enter: false,
            code: true,
        }
    }

    pub fn submit_on_enter(mut self) -> Self {
        self.submit_on_enter = true;
        self
    }
}

/// The setup for a settings field, masked when it holds a secret.
///
/// A stored secret is never read back into its box: the box holds the draft
/// that replaces it, and the panel badges whether one is stored at all.
pub(in crate::features) fn secret_input_setup(secret: bool) -> TextInputSetup {
    if secret {
        TextInputSetup::secret()
    } else {
        TextInputSetup::default()
    }
}

#[derive(Default)]
pub(in crate::features) struct TextInputRegistry {
    fields: HashMap<SharedString, Entity<NyaInputState>>,
    number_fields: HashMap<SharedString, Entity<NyaNumberInputState>>,
    /// Kept alive alongside its field, so edits keep arriving.
    subscriptions: HashMap<SharedString, Subscription>,
    number_subscriptions: HashMap<SharedString, Subscription>,
}

impl NyaTermApp {
    pub(in crate::features) fn retain_acp_inputs(
        &mut self,
        valid: &std::collections::HashSet<String>,
    ) {
        self.text_inputs
            .fields
            .retain(|id, _| !id.starts_with("ai.agent.") || valid.contains(id.as_ref()));
        self.text_inputs
            .subscriptions
            .retain(|id, _| !id.starts_with("ai.agent.") || valid.contains(id.as_ref()));
    }

    /// Navigation and locking hide values without discarding unsaved drafts.
    pub(in crate::features) fn hide_secret_inputs(&mut self, cx: &mut Context<Self>) {
        self.hide_ai_provider_secret(cx);
        for input in self.text_inputs.fields.values() {
            input.update(cx, |state, cx| state.hide_secret(cx));
        }
        self.connection_state.hide_editor_secrets(cx);
        self.mask_networktool_inputs(cx);
        if let Some(panel) = self.start_workspace.batch_panel() {
            panel.update(cx, |panel, cx| panel.controls.hide_secrets(cx));
        }
        if let Some(panel) = self.connection_state.import_wizard() {
            panel.update(cx, |panel, cx| panel.hide_secrets(cx));
        }
    }

    pub(in crate::features) fn focus_text_input_if_present(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = self.text_inputs.fields.get(id).cloned() else {
            return false;
        };
        window.focus(&field.read(cx).focus_handle(), cx);
        true
    }

    /// True while window focus sits inside any registry input. Click handlers
    /// that normally refocus the terminal on container clicks must skip while
    /// a field owns the caret, or a box in an overlay strip (e.g. the tmux
    /// command input) can never be typed into.
    pub(in crate::features) fn text_input_focused(&self, window: &Window, cx: &App) -> bool {
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        self.text_inputs.fields.values().any(|field| {
            let field = field.read(cx);
            // Once the inner gpui-kit component exists it owns the real focus
            // handle; the outer `focus` only matters before that first mount.
            field.focus_handle() == focused || field.component_focus_handle(cx) == focused
        })
    }

    /// An existing field, without creating one.
    ///
    /// `text_input` takes `&mut self` because it builds the entity on first use, so
    /// a render that calls it mutates authoritative state on the first frame that
    /// shows the field. Render paths use this instead: the boundary that reveals a
    /// field is the boundary that builds it.
    pub(in crate::features) fn existing_text_input(
        &self,
        id: impl AsRef<str>,
    ) -> Option<Entity<NyaInputState>> {
        self.text_inputs.fields.get(id.as_ref()).cloned()
    }

    pub(in crate::features) fn text_input_fields_snapshot(
        &self,
    ) -> HashMap<SharedString, Entity<NyaInputState>> {
        self.text_inputs.fields.clone()
    }

    pub(in crate::features) fn number_input_fields_snapshot(
        &self,
    ) -> HashMap<SharedString, Entity<NyaNumberInputState>> {
        self.text_inputs.number_fields.clone()
    }

    /// The input for `id`, created on first use and seeded with `seed`.
    ///
    /// After that the field owns its own text: `seed` is ignored, because the
    /// field is the source of truth for what is being typed. Use
    /// [`Self::reset_text_input`] to push a value back down, and
    /// [`Self::forget_text_inputs`] when the thing being edited goes away.
    pub(in crate::features) fn text_input(
        &mut self,
        id: impl Into<SharedString>,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> Entity<NyaInputState> {
        self.text_input_with_language(id, seed, setup, None, cx)
    }

    fn text_input_with_language(
        &mut self,
        id: impl Into<SharedString>,
        seed: &str,
        setup: TextInputSetup,
        language: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Entity<NyaInputState> {
        let id = id.into();
        if let Some(field) = self.text_inputs.fields.get(&id) {
            return field.clone();
        }

        let entity = setup.create(seed, language, cx);
        let subscription_id = id.clone();
        let subscription =
            cx.subscribe(
                &entity,
                move |app: &mut NyaTermApp, _, event, cx| match event {
                    NyaInputEvent::Changed(text) => {
                        app.on_text_input_changed(subscription_id.clone(), text.clone(), cx);
                    }
                    // Enter can deliver Submitted after the dialog validated the field.
                    // Only an edit should clear the snapshot password error.
                    NyaInputEvent::Submitted(_)
                        if subscription_id.as_ref() == "snapshot-password.value" => {}
                    NyaInputEvent::Submitted(text) => {
                        app.on_text_input_changed(subscription_id.clone(), text.clone(), cx);
                        if let Some(host) = subscription_id.strip_prefix("tmux.command.") {
                            app.submit_tmux_command_input(host, text.as_str(), cx);
                        } else if subscription_id.as_ref() == "ai.chat.prompt" {
                            if app.ai.chat_mention_is_open() {
                                app.select_ai_mention_candidate(cx);
                            } else if !app.ai.chat_or_agent_is_running()
                                && !app.pick_note(None, cx)
                                && !app.pick_skill(cx)
                            {
                                // The draft stays editable during a run; Enter
                                // must neither start nor queue a second request.
                                app.start_ai_ask(cx);
                            }
                        }
                    }
                    NyaInputEvent::Blurred(_) => {
                        if subscription_id.as_ref() == "transfer.browser.path" {
                            app.transfer.path_completion_mut().hide();
                            app.defer_transfer_panel_snapshot_flush(cx);
                        }
                        if let Some(host) = subscription_id.strip_prefix("tmux.command.") {
                            app.on_tmux_command_blurred(host, cx);
                        }
                    }
                },
            );
        self.text_inputs.fields.insert(id.clone(), entity.clone());
        self.text_inputs.subscriptions.insert(id, subscription);
        entity
    }

    /// A bordered box hosting the input for `id`.
    ///
    /// The box is the hit target, so clicking anywhere in it takes the caret —
    /// the text itself is only one line tall inside it.
    pub(in crate::features) fn text_input_box<I: Into<SharedString>>(
        &mut self,
        id: I,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> NyaInputShell {
        let id = id.into();
        let multi_line = setup.multi_line;
        let field = self.text_input(id.clone(), seed, setup, cx);
        let shell = NyaInputShell::new(id, &field).metrics(self.effective_ui_metrics());
        if multi_line {
            shell.multi_line()
        } else {
            shell
        }
    }

    pub(in crate::features) fn text_input_box_with_language<I: Into<SharedString>>(
        &mut self,
        id: I,
        seed: &str,
        setup: TextInputSetup,
        language: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I> {
        let id = id.into();
        let multi_line = setup.multi_line;
        let field = self.text_input_with_language(id.clone(), seed, setup, Some(language), cx);
        let shell = NyaInputShell::new(id, &field).metrics(self.effective_ui_metrics());
        if multi_line {
            shell.multi_line()
        } else {
            shell
        }
    }

    pub(in crate::features) fn search_input_box<I: Into<SharedString>>(
        &mut self,
        id: I,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I> {
        let id = id.into();
        let field = self.text_input(id.clone(), seed, setup, cx);
        NyaSearchInput::new(id, &field).metrics(self.effective_ui_metrics())
    }

    /// A caption above the input for `id`.
    ///
    /// The caption goes above rather than inside the box, so the whole width is
    /// what was typed — the same shape the connection editor settled on.
    pub(in crate::features) fn text_input_field<I: Into<SharedString>, C: Into<SharedString>>(
        &mut self,
        id: I,
        caption: C,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I, C> {
        let palette = self.theme_palette();
        let caption = caption.into();
        let input = self.text_input_box(id, seed, setup, cx);
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .when(!caption.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(caption),
                )
            })
            .child(input)
    }

    pub(in crate::features) fn number_input(
        &mut self,
        id: impl Into<SharedString>,
        seed: &str,
        setup: NyaNumberInputOptions,
        cx: &mut Context<Self>,
    ) -> Entity<NyaNumberInputState> {
        let id = id.into();
        if let Some(field) = self.text_inputs.number_fields.get(&id) {
            return field.clone();
        }

        let entity = cx.new(|cx| NyaNumberInputState::new(cx, seed.to_string(), setup));
        let subscription_id = id.clone();
        let subscription =
            cx.subscribe(
                &entity,
                move |app: &mut NyaTermApp, _, event, cx| match event {
                    NyaNumberInputEvent::Changed(text) | NyaNumberInputEvent::Submitted(text) => {
                        app.on_text_input_changed(subscription_id.clone(), text.clone(), cx);
                    }
                    NyaNumberInputEvent::Stepped(_) => {}
                },
            );
        self.text_inputs
            .number_fields
            .insert(id.clone(), entity.clone());
        self.text_inputs
            .number_subscriptions
            .insert(id, subscription);
        entity
    }

    /// Build an input for `id` if it does not exist yet, discarding the handle.
    ///
    /// The counterpart to the `SettingsPanel::existing_*` lookups. Creating an input is
    /// a mutation -- it builds the entity and its change subscription -- so a render
    /// that calls `text_input` or `number_input` writes to authoritative state on the
    /// first frame that shows the field. These let the boundary that reveals a field
    /// build it, and leave render able only to look one up.
    ///
    /// Note that the options are only ever honoured here: `number_input` returns early
    /// for an id it already has, so a range or a disabled flag derived from state was
    /// already frozen at first creation. Moving creation to an activation boundary
    /// keeps that behaviour rather than changing it.
    pub(in crate::features) fn ensure_number_input(
        &mut self,
        id: impl Into<SharedString>,
        seed: &str,
        setup: NyaNumberInputOptions,
        cx: &mut Context<Self>,
    ) {
        let _ = self.number_input(id, seed, setup, cx);
    }

    pub(in crate::features) fn ensure_text_input(
        &mut self,
        id: impl Into<SharedString>,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) {
        let _ = self.text_input(id, seed, setup, cx);
    }

    pub(in crate::features) fn number_input_box<I: Into<SharedString>>(
        &mut self,
        id: I,
        seed: &str,
        setup: NyaNumberInputOptions,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I> {
        let id = id.into();
        let palette = self.theme_palette();
        let field = self.number_input(id.clone(), seed, setup, cx);
        nyaterm_ui::presentation::number_input_box_from_state_with_metrics(
            id,
            palette,
            field,
            self.effective_ui_metrics(),
        )
    }

    /// Push a value the runtime changed back into its input.
    pub(in crate::features) fn reset_text_input(
        &mut self,
        id: &str,
        text: &str,
        cx: &mut impl AppContext,
    ) {
        if let Some(field) = self.text_inputs.fields.get(id) {
            field.update(cx, |field, cx| field.set_content(text, cx));
        }
        if let Some(field) = self.text_inputs.number_fields.get(id) {
            field.update(cx, |field, cx| field.set_content(text, cx));
        }
    }

    pub(in crate::features) fn sync_terminal_spacing_input(
        &mut self,
        field: crate::features::settings::spacing::TerminalSpacing,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.text_inputs.number_fields.get(field.input_id()) {
            let text = field.value(self.settings.summary()).to_string();
            input.update(cx, |input, cx| input.set_content_silent(&text, cx));
        }
    }

    pub(in crate::features) fn reset_number_input(
        &mut self,
        id: &str,
        text: &str,
        cx: &mut impl AppContext,
    ) {
        if let Some(field) = self.text_inputs.number_fields.get(id) {
            field.update(cx, |field, cx| field.set_content(text, cx));
        }
    }

    /// Route an edit to the panel that owns the id.
    ///
    /// Ids are dotted and start with the panel, so a panel claims a whole
    /// prefix: `settings.search-engine.<index>.name`. Anything unclaimed is
    /// ignored rather than panicking — a field can outlive one frame of the
    /// panel that made it.
    fn on_text_input_changed(&mut self, id: SharedString, text: String, cx: &mut Context<Self>) {
        if let Some(field) = id.strip_prefix("trigger.") {
            self.apply_trigger_input(field, text, cx);
            return;
        }
        if let Some(field) = id.strip_prefix("script.") {
            self.apply_script_input(field, text, cx);
            return;
        }
        // Remote panels render cached snapshots, so their input subscriptions need the
        // same deferred flush boundary as panel event handlers.
        if let Some(field) = id.strip_prefix("macro.") {
            self.apply_macro_input(field, text, cx);
            return;
        }
        let remote_panel_input = id.starts_with("remote.");
        if let Some(host) = id.strip_prefix("tmux.command.") {
            self.on_tmux_command_draft(host, text, cx);
        } else if let Some(rest) = id.strip_prefix("settings.number.") {
            self.apply_settings_number_input(rest, &text, cx);
        } else if let Some(rest) = id.strip_prefix("ai.number.") {
            self.apply_ai_number_input(rest, &text, cx);
        } else if let Some(rest) = id.strip_prefix("cloud-sync.number.") {
            self.apply_cloud_sync_number_input(rest, &text, cx);
        } else if let Some(field) = crate::features::settings::spacing::TerminalSpacing::ALL
            .into_iter()
            .find(|field| id.as_ref() == field.input_id())
        {
            if let Ok(value) = text.parse() {
                self.set_terminal_spacing(field, value, cx);
            }
        } else if let Some(rest) = id.strip_prefix("appearance.number.") {
            self.apply_appearance_number_input(rest, &text, cx);
        } else if let Some(rest) = id.strip_prefix("session.number.") {
            self.apply_session_number_input(rest, &text, cx);
        } else if let Some(rest) = id.strip_prefix("settings.search-engine.") {
            self.apply_search_engine_input(rest, text, cx);
        } else if let Some(field) = id.strip_prefix("network.tunnel-editor.") {
            self.apply_network_tunnel_editor_input(field, text, cx);
        } else if let Some(field) = id.strip_prefix("network.proxy-editor.") {
            self.apply_network_proxy_editor_input(field, text, cx);
        } else if id.as_ref() == "network.group-editor.name" {
            self.apply_network_group_editor_name(text, cx);
        } else if id.as_ref() == "transfer.new-folder.name" {
            self.apply_transfer_new_folder_name(text, cx);
        } else if id.as_ref() == "transfer.new-file.name" {
            self.apply_transfer_new_file_name(text, cx);
        } else if id.as_ref() == "transfer.new-symlink.name" {
            self.apply_transfer_new_symlink_input(
                crate::models::TransferSymlinkField::Name,
                text,
                cx,
            );
        } else if id.as_ref() == "transfer.new-symlink.target" {
            self.apply_transfer_new_symlink_input(
                crate::models::TransferSymlinkField::Target,
                text,
                cx,
            );
        } else if id.as_ref() == "transfer.move.path" {
            self.apply_transfer_move_path(text, cx);
        } else if id.as_ref() == "transfer.browser.path" {
            self.apply_transfer_browser_path_input(text, cx);
        } else if id.as_ref() == "transfer.browser.search" {
            self.apply_transfer_browser_search_input(text, cx);
        } else if let Some(field) = id.strip_prefix("transfer.properties.") {
            self.apply_transfer_properties_input(field, text, cx);
        } else if id.starts_with("transfer.rename.") {
            self.apply_transfer_rename_input(text, cx);
        } else if let Some(field) = id.strip_prefix("quick-command.editor.") {
            self.apply_quick_command_editor_input(field, text, cx);
        } else if let Some(index) = id
            .strip_prefix("quick-command.variable.")
            .and_then(|index| index.parse::<usize>().ok())
        {
            self.apply_quick_command_variable(index, text, cx);
        } else if id.as_ref() == "quick-command.category-rename" {
            self.apply_quick_command_category_rename(text, cx);
        } else if id.as_ref() == "quick-command.category-create" {
            self.apply_quick_command_category_create(text, cx);
        } else if let Some((tab_id, control)) =
            crate::features::panels::SendCommandTabId::parse_input(&id)
        {
            if control == "draft" {
                if self.send_command.apply_tab_draft(tab_id, text)
                    && self.send_command.active_id() == tab_id
                {
                    cx.notify();
                }
            } else {
                self.apply_send_command_control_input(&id, text, cx);
            }
        } else if let Some(field) = id.strip_prefix("security.editor.") {
            self.apply_security_editor_input(field, text, cx);
        } else if let Some(field) = id.strip_prefix("skill.") {
            self.skill_input(field, text, cx);
        } else if id.as_ref() == "ai.chat.prompt" {
            self.apply_ai_prompt(text, cx);
        } else if id.as_ref() == "ai.model-search" {
            self.apply_ai_model_search(text, cx);
        } else if id.as_ref() == "ai.history-search" {
            self.apply_ai_history_search(text, cx);
        } else if id.as_ref() == "quick-command.search" {
            self.apply_quick_command_search(text, cx);
        } else if id.as_ref() == "command-history.search" {
            self.apply_command_history_search(text, cx);
        } else if id.as_ref() == "quick-command.ai-prompt" {
            self.apply_quick_command_ai_prompt(text, cx);
        } else if id.as_ref() == "recording.search" {
            self.apply_recording_search(text, cx);
        } else if id.as_ref() == "settings.keybindings.search" {
            self.apply_keybinding_search(text, cx);
        } else if id.as_ref() == "sync.groups.search" {
            self.apply_sync_groups_search(text, cx);
        } else if let Some(group_id) = id.strip_prefix("sync.group-name.") {
            self.apply_sync_group_name(group_id, text, cx);
        } else if id.as_ref() == "temporary-ssh.link" {
            self.apply_temporary_ssh_link(text, cx);
        } else if id.as_ref() == "temporary-ssh.serial-port" {
            self.apply_temporary_serial_port_name(text, cx);
        } else if id.as_ref() == "temporary-ssh.baud-rate" {
            self.apply_temporary_serial_baud_rate(text, cx);
        } else if id.as_ref() == "serial-prompt.port-path" {
            self.apply_serial_prompt_port(text, cx);
        } else if id.as_ref() == "serial-prompt.baud" {
            self.apply_serial_prompt_baud_rate(text, cx);
        } else if let Some(field) = id.strip_prefix("session.") {
            self.apply_session_text_input(field, text, cx);
        } else if id.as_ref() == "lock-screen.password" {
            self.apply_lock_password_input(text, cx);
        } else if id.as_ref() == "security.unlock.password" {
            self.apply_security_unlock_password_input(text, cx);
        } else if id.as_ref() == "ssh.auth.name" {
            self.apply_runtime_auth_name(text, cx);
        } else if let Some(prompt_id) = id.strip_prefix("ssh.credential.") {
            self.apply_ssh_credential_input(prompt_id, text, cx);
        } else if let Some(field_id) = id.strip_prefix("ssh.keyboard-interactive.") {
            self.apply_keyboard_interactive_input(field_id, text, cx);
        } else if id.as_ref() == "snapshot-password.value" {
            self.apply_snapshot_password_input(text, cx);
        } else if id.as_ref() == "terminal.search.query" {
            self.apply_terminal_search_query(text, cx);
        } else if id.as_ref() == "terminal.command-notes.search" {
            self.apply_terminal_command_notes_query(text, cx);
        } else if let Some(field_id) = id.strip_prefix("keyword.highlight.") {
            self.apply_keyword_highlight_input(field_id, text, cx);
        } else if let Some(field_id) = id.strip_prefix("ai.settings.action.") {
            self.apply_ai_action_input(field_id, text, cx);
        } else if let Some(group_key) = id.strip_prefix("ai.settings.manual-model.") {
            self.apply_ai_manual_model_input(group_key, text, cx);
        } else if let Some(rest) = id.strip_prefix("ai.agent.") {
            self.apply_acp_profile_input(rest, text, cx);
        } else if let Some(rest) = id.strip_prefix("ai.credential.") {
            self.apply_ai_credential_input(rest, text, cx);
        } else if let Some(field) = id
            .strip_prefix("ai.input.")
            .and_then(crate::models::AiInputField::from_input_key)
        {
            self.apply_ai_input(field, text, cx);
        } else if let Some(field) = id
            .strip_prefix("translation.input.")
            .and_then(crate::models::TranslateInputField::from_input_key)
        {
            self.apply_translate_input(field, text, cx);
        } else if let Some(field) = id
            .strip_prefix("cloud-sync.input.")
            .and_then(crate::models::CloudSyncInputField::from_input_key)
        {
            self.apply_cloud_sync_input(field, text, cx);
        } else if id.as_ref() == "sessions.filter" {
            self.apply_active_sessions_search(text, cx);
        } else if id.as_ref() == "remote.docker.filter" {
            self.apply_docker_search(text, cx);
        } else if id.as_ref() == "remote.process.filter" {
            self.apply_process_search(text, cx);
        } else if id.as_ref() == "remote.gpu.filter" {
            self.apply_gpu_search(text, cx);
        } else if id.as_ref() == "remote.npu.filter" {
            self.apply_npu_search(text, cx);
        } else if id.starts_with("remote.process.") && id.ends_with(".nice") {
            self.apply_process_nice_input(text, cx);
        } else if let Some(field) = id.strip_prefix("theme.designer.") {
            self.edit_theme_designer(field, text, cx);
        } else if id.as_ref() == "settings.interaction.word-separators" {
            self.apply_interaction_word_separators(text, cx);
        } else if id.as_ref() == "settings.terminal.local-shell" {
            self.settings.set_default_local_shell(text);
            self.save_terminal_settings(cx);
        } else if id.as_ref() == "settings.terminal.local-shell-args" {
            self.settings.set_default_local_shell_args(text);
            self.save_terminal_settings(cx);
        } else if id.as_ref() == "settings.terminal.x11-display" {
            self.apply_terminal_x11_display(text, cx);
        } else if id.as_ref() == "settings.terminal.timestamp-format" {
            self.apply_terminal_timestamp_format(text, cx);
        } else if id.as_ref() == "settings.security.master-password" {
            self.apply_settings_master_password(text, cx);
        } else if id.as_ref() == "settings.recording.path" {
            self.apply_recording_path(text, cx);
        } else if id.as_ref() == "settings.recording.path-template" {
            self.apply_recording_path_template(text, cx);
        } else if id.as_ref() == "settings.transfer.download-path" {
            self.apply_transfer_download_path(text, cx);
        } else if id.as_ref() == "settings.transfer.default-editor" {
            self.apply_transfer_default_editor(text, cx);
        } else if id.as_ref() == "settings.transfer.default-permissions" {
            self.apply_transfer_file_permissions(text, cx);
        } else if id.as_ref() == "security.search" {
            cx.notify();
        }
        if remote_panel_input {
            self.defer_remote_panel_snapshot_flush(cx);
        }
    }

    fn apply_settings_number_input(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        if id == "terminal-scrollback-lines" {
            let text = text.trim();
            if text == "∞" || text.eq_ignore_ascii_case("inf") {
                self.set_terminal_scrollback_lines(0, cx);
            } else if let Some(lines) = parse_u32_input(text) {
                self.set_terminal_scrollback_lines(lines.max(100), cx);
            }
            return;
        }
        let Some(value) = parse_u32_input(text) else {
            return;
        };
        match id {
            "command-suggestion-min-chars" => self.set_command_suggestion_min_chars(value, cx),
            "command-suggestion-max-chars" => self.set_command_suggestion_max_chars(value, cx),
            "duplicate-session-command-delay" => {
                self.set_duplicate_session_command_delay(value, cx)
            }
            "page-scroll-overlap-lines" => self.set_page_scroll_overlap_lines(value, cx),
            "idle-lock-minutes" => self.set_idle_lock_minutes(value, cx),
            "terminal-keep-alive-interval" => self.set_terminal_keep_alive_interval(value, cx),
            "remote-stats-interval" => self.set_remote_stats_interval(value, cx),
            "browser-live-tabs" => self.set_browser_max_live_tabs(value, cx),
            "gpu-monitor-interval" => self.set_gpu_monitor_interval(value, cx),
            "ascend-npu-monitor-interval" => self.set_ascend_npu_monitor_interval(value, cx),
            "process-manager-interval" => self.set_process_manager_interval(value, cx),
            "docker-manager-interval" => self.set_docker_manager_interval(value, cx),
            "recording-memory-limit" => self.set_recording_memory_limit(value as u64, cx),
            "recording-rotation-size" => self.set_recording_rotation_size_mib(value as u64, cx),
            "transfer-download-threads" => self.set_transfer_download_threads(value, cx),
            "transfer-upload-threads" => self.set_transfer_upload_threads(value, cx),
            "transfer-max-retries" => self.set_transfer_max_retries(value, cx),
            "transfer-buffer-size" => self.set_transfer_buffer_size(value, cx),
            "transfer-internal-editor-font-size" => {
                self.set_transfer_internal_editor_font_size(value.clamp(8, 72) as u16, cx)
            }
            _ => {}
        }
    }

    fn apply_ai_number_input(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(value) = parse_u64_input(text) else {
            return;
        };
        match id {
            "context-line-limit" => self.set_ai_context_line_limit(value as u32, cx),
            "timeout-ms" => self.set_ai_timeout_ms(value, cx),
            "agent-steps" => self.set_ai_agent_steps(value as u16, cx),
            "agent-step-timeout-ms" => self.set_ai_agent_step_timeout_ms(value, cx),
            "terminal-output-lines" => self.set_ai_terminal_output_lines(value as u16, cx),
            "file-size-mb" => self.set_ai_file_size_mb(value, cx),
            _ => {}
        }
    }

    fn apply_cloud_sync_number_input(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(value) = parse_u64_input(text) else {
            return;
        };
        if id == "debounce" {
            self.set_cloud_sync_debounce(value, cx);
        }
    }

    fn apply_appearance_number_input(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(value) = parse_u16_input(text) else {
            return;
        };
        match id {
            "terminal-font-size" => self.set_terminal_font_size_from_input(value, cx),
            "ui-font-size" => self.set_ui_font_size_from_input(value, cx),
            _ => {}
        }
    }

    fn apply_session_number_input(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(value) = parse_u64_input(text) else {
            return;
        };
        if id == "startup-delay" {
            self.set_startup_command_delay(value, cx);
        }
    }

    /// Drop every input whose id starts with `prefix`.
    ///
    /// Called when the thing being edited closes, so reopening it seeds fresh
    /// values rather than showing what was typed into the previous one.
    pub(in crate::features) fn forget_text_inputs(&mut self, prefix: &str) {
        self.text_inputs
            .fields
            .retain(|id, _| !id.starts_with(prefix));
        self.text_inputs
            .subscriptions
            .retain(|id, _| !id.starts_with(prefix));
        self.text_inputs
            .number_fields
            .retain(|id, _| !id.starts_with(prefix));
        self.text_inputs
            .number_subscriptions
            .retain(|id, _| !id.starts_with(prefix));
    }
}

/// The bordered box used by ordinary single-line form fields.
///
/// Same shell as the connection editor: the box is the hit target, the inner
/// input only paints the text line.
pub(in crate::features) fn ordinary_input_box(
    palette: crate::theme::ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    id: impl Into<SharedString>,
    field: Entity<NyaInputState>,
    cx: &Context<NyaTermApp>,
) -> impl IntoElement {
    let handle = field.read(cx).focus_handle();
    let focused = field.read(cx).has_focus();
    let id = id.into();
    let debug_selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || debug_selector)
        .h(px(metrics.form_control_height()))
        .min_w_0()
        .px(px(ORDINARY_INPUT_SHELL_PADDING_X_PX))
        .flex()
        .items_center()
        .rounded_sm()
        .border_1()
        .border_color(ordinary_input_shell_border_color(palette, focused))
        .when(focused, |this| {
            this.shadow(ordinary_input_focus_ring(palette))
        })
        .bg(rgb(palette.input_surface()))
        .cursor_text()
        .on_click(move |_, window, cx| {
            window.focus(&handle, cx);
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_xs()
                .text_color(rgb(palette.text))
                .child(NyaInput::new(&field)),
        )
}

fn parse_u16_input(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok()
}

fn parse_u32_input(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok()
}

fn parse_u64_input(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, div, px,
    };
    use nyaterm_ui::{NyaNumberInputOptions, NyaNumberInputState};

    use nyaterm_ui::presentation::number_input_box_from_state;

    struct NumberBoxFixture {
        field: Entity<NyaNumberInputState>,
        slot_width: f32,
    }

    impl Render for NumberBoxFixture {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
                .w(px(self.slot_width))
                .flex()
                .child(number_input_box_from_state(
                    "number-layout".into(),
                    crate::theme::theme_palette("dark"),
                    self.field.clone(),
                ))
        }
    }

    #[gpui::test]
    fn number_input_box_adapts_to_its_slot_and_displays_six_digit_drafts(cx: &mut TestAppContext) {
        cx.update(|cx| {
            nyaterm_ui::apply_component_theme(
                crate::theme::theme_palette("dark"),
                gpui::font("Segoe UI"),
                px(14.),
                cx,
            );
        });
        let (fixture, ref mut cx) = cx.add_window_view(|_, cx| NumberBoxFixture {
            field: cx.new(|cx| {
                NyaNumberInputState::new(
                    cx,
                    "100000",
                    NyaNumberInputOptions::default()
                        .range(100., 999_999.)
                        .step(100.),
                )
            }),
            slot_width: 220.,
        });
        let field = fixture.read_with(cx, |fixture, _| fixture.field.clone());
        for slot_width in [180., 220., 260., 320., 576.] {
            fixture.update(cx, |fixture, cx| {
                fixture.slot_width = slot_width;
                cx.notify();
            });
            for value in ["100000", "999999"] {
                field.update(cx, |field, cx| field.set_content(value, cx));
                cx.update(|window, cx| {
                    _ = window.draw(cx);
                    let input = field.read(cx).component_state().unwrap();
                    let bounds = input.read(cx).input_bounds();
                    let text = window.text_system().shape_line(
                        value.into(),
                        px(14.),
                        &[window.text_style().to_run(value.len())],
                        None,
                    );
                    assert!(
                        bounds.size.width >= text.width,
                        "{value} at slot width {slot_width}"
                    );
                    assert!(bounds.origin.x >= px(32.));
                    assert!(bounds.right() <= px(slot_width - 32.));
                    assert!(bounds.right() > px(slot_width - 64.));
                    assert_eq!(field.read(cx).value(cx), value);
                });
            }
        }
    }

    #[test]
    fn secret_inputs_hide_on_navigation_without_losing_drafts() {
        use super::TextInputSetup;
        use crate::features::test_support::app_with_visible_local_session;
        use crate::models::{NavItem, SettingsTab};
        use gpui::TestAppContext;
        use nyaterm_core::test_support::TestTempDir;
        use nyaterm_ui::NyaInputKind;
        let root = TestTempDir::new("nyaterm-secret-input-lifecycle");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "input-lifecycle");
        app.update(&mut cx, |app, cx| {
            let field = app.text_input(
                "test.secret",
                "unsaved secret",
                TextInputSetup::secret(),
                cx,
            );
            let plain =
                app.text_input("test.plain", "ordinary text", TextInputSetup::default(), cx);
            field.update(cx, |field, cx| field.set_masked(false, cx));
            app.focus_settings_tab(SettingsTab::General, cx);
            assert!(field.read(cx).is_masked());
            assert_eq!(field.read(cx).value(cx), "unsaved secret");
            assert_eq!(field.read(cx).input_kind(), NyaInputKind::Secret);
            assert!(!plain.read(cx).is_masked());
            field.update(cx, |field, cx| field.set_masked(false, cx));
            app.open_panel(NavItem::SecurityAuth, cx);
            assert!(field.read(cx).is_masked());
            assert_eq!(field.read(cx).value(cx), "unsaved secret");
        });
    }

    #[test]
    fn ai_secret_toggle_reveals_current_draft_and_restores_it_when_hidden() {
        use crate::features::test_support::app_with_visible_local_session;
        use gpui::TestAppContext;
        use nyaterm_core::{ai::AiProviderKind, test_support::TestTempDir};
        let root = TestTempDir::new("nyaterm-ai-secret-draft-toggle");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "ai-secret-toggle");
        app.update(&mut cx, |app, cx| {
            let id = app
                .ai
                .add_settings_provider_preset(AiProviderKind::OpenaiCompatible);
            app.ai.apply_settings_credential_input(
                &format!("{id}.api-key"),
                "new fixture key".into(),
            );
            app.ensure_ai_credential_inputs(&id, cx);
            let field = app
                .existing_text_input(format!("ai.credential.{id}.api-key"))
                .unwrap();
            app.toggle_ai_provider_secret(id.clone(), cx);
            assert!(!field.read(cx).is_masked());
            assert_eq!(field.read(cx).value(cx), "new fixture key");
            app.toggle_ai_provider_secret(id, cx);
            assert!(field.read(cx).is_masked());
            assert_eq!(field.read(cx).value(cx), "new fixture key");
            assert!(app.ai.provider_view().revealed_id.is_none());
        });
    }

    #[test]
    fn header_secret_toggle_and_provider_switch_preserve_only_the_owning_draft() {
        use crate::features::test_support::app_with_visible_local_session;
        use gpui::TestAppContext;
        use nyaterm_core::test_support::TestTempDir;
        let root = TestTempDir::new("nyaterm-header-secret-lifecycle");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "header-secret-toggle");
        app.update(&mut cx, |app, cx| {
            for credential in &mut app.ai.settings_config_mut().provider_credentials[..2] {
                credential.extra_headers = vec![nyaterm_core::AiHttpHeader {
                    id: "shared-id".into(),
                    name: "X-Token".into(),
                    value: Default::default(),
                }];
            }
            let other_id = app.ai.settings_config().provider_credentials[1].id.clone();
            app.ai.apply_settings_credential_input(
                "openai.header.shared-id.value",
                "first-fixture".into(),
            );
            app.ai.apply_settings_credential_input(
                &format!("{other_id}.header.shared-id.value"),
                "second-fixture".into(),
            );
            app.select_ai_provider("openai".into(), cx);
            let first = app
                .existing_text_input("ai.credential.openai.header.shared-id.value")
                .unwrap();
            app.toggle_ai_provider_header_secret("openai".into(), "shared-id".into(), cx);
            assert!(!first.read(cx).is_masked());
            assert_eq!(first.read(cx).value(cx), "first-fixture");
            app.select_ai_provider(other_id.clone(), cx);
            assert!(first.read(cx).is_masked());
            assert_eq!(first.read(cx).value(cx), "first-fixture");
            let second = app
                .existing_text_input(format!("ai.credential.{other_id}.header.shared-id.value"))
                .unwrap();
            app.toggle_ai_provider_header_secret(other_id.clone(), "shared-id".into(), cx);
            assert!(!second.read(cx).is_masked());
            assert_eq!(second.read(cx).value(cx), "second-fixture");
            app.toggle_ai_provider_header_secret(other_id, "shared-id".into(), cx);
            assert!(second.read(cx).is_masked());
            assert!(app.ai.provider_view().revealed_header_id.is_none());
        });
    }
}
