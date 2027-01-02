//! Register controls at tab activation or when an edit reveals a row.
//! Rendering reads existing handles. Reopening a tab preserves both the
//! field buffer and the options captured when the control was created.

use nyaterm_i18n::t;

use gpui::Context;
use nyaterm_ui::NyaNumberInputOptions;

use crate::features::NyaTermApp;
use crate::features::ai::AiFeatureState;
use crate::features::text_inputs::{TextInputRegistry, TextInputSetup, secret_input_setup};
use nyaterm_core::RecordingRotationPolicy;
use nyaterm_core::ai::external_agents::{ExternalAgentProfile, profiles};
use nyaterm_core::{AiCustomActionConfig, AiProviderCredential, AiSettings};

use crate::models::{
    AiActionEditorField, AiActionListKind, AiInputField, CloudSyncInputField, SettingsTab,
};

impl NyaTermApp {
    /// Rebase existing buffers after a save or rollback without creating inactive inputs.
    pub(in crate::features) fn reset_ai_settings_inputs(&mut self, cx: &mut Context<Self>) {
        let config = self.ai.settings_config();
        let settings = &config.external_mcp;
        for (id, value) in [
            ("ai.mcp.http-port", settings.http_port.to_string()),
            (
                "ai.mcp.http-origins",
                settings.http_allowed_origins.join("\n"),
            ),
        ] {
            if let Some(input) = self.existing_text_input(id) {
                input.update(cx, |state, cx| state.set_content_silent(&value, cx));
            }
        }

        let valid = visit_agent_inputs(profiles(config), |id, value, _| {
            if let Some(input) = self.existing_text_input(id) {
                input.update(cx, |state, cx| state.set_content_silent(value, cx));
            }
        });
        for (field, value) in general_text_values(config, &config.proxy.port.to_string())
            .into_iter()
            .chain([
                (
                    AiInputField::CodexExecutable,
                    config.codex.executable_path.as_deref().unwrap_or_default(),
                ),
                (
                    AiInputField::CodexDefaultModel,
                    config.codex.default_model.as_deref().unwrap_or_default(),
                ),
                (
                    AiInputField::CodexConfigDirectory,
                    config.codex.config_directory.as_deref().unwrap_or_default(),
                ),
                (
                    AiInputField::ClaudeExecutable,
                    config
                        .claude_code
                        .executable_path
                        .as_deref()
                        .unwrap_or_default(),
                ),
                (
                    AiInputField::ClaudeDefaultModel,
                    config
                        .claude_code
                        .default_model
                        .as_deref()
                        .unwrap_or_default(),
                ),
                (
                    AiInputField::ClaudeConfigDirectory,
                    config
                        .claude_code
                        .config_directory
                        .as_deref()
                        .unwrap_or_default(),
                ),
            ])
        {
            if let Some(input) = self.existing_text_input(format!("ai.input.{}", field.input_key()))
            {
                input.update(cx, |input, cx| input.set_content_silent(value, cx));
            }
        }
        for (id, value) in [
            ("context-line-limit", config.context_line_limit.to_string()),
            ("timeout-ms", config.timeout_ms.to_string()),
            (
                "agent-steps",
                config.max_agent_steps.unwrap_or(10).to_string(),
            ),
            (
                "agent-step-timeout-ms",
                config.agent_step_timeout_ms.unwrap_or(30_000).to_string(),
            ),
            (
                "terminal-output-lines",
                config.terminal_output_lines.to_string(),
            ),
            (
                "file-size-mb",
                (config.max_ai_file_size_bytes / (1024 * 1024))
                    .max(1)
                    .to_string(),
            ),
        ] {
            if let Some(input) = self
                .text_inputs
                .number_field(format!("ai.number.{id}").as_str())
            {
                input.update(cx, |input, cx| input.set_content_silent(&value, cx));
            }
        }
        self.retain_acp_inputs(&valid);
    }

    /// Build every input the given tab draws.
    ///
    /// Called when the Settings page opens and whenever a tab is activated. Cheap to
    /// repeat: each `ensure_*` returns early for an input that already exists.
    pub(in crate::features) fn ensure_settings_tab_inputs(
        &mut self,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) {
        match tab {
            SettingsTab::General => self.ensure_general_inputs(cx),
            SettingsTab::Appearance => self.ensure_appearance_inputs(cx),
            SettingsTab::Interaction => self.ensure_interaction_inputs(cx),
            SettingsTab::Keybindings => self.ensure_keybinding_inputs(cx),
            SettingsTab::TerminalGeneral => {
                self.ensure_terminal_inputs(cx);
                self.ensure_docker_relay_inputs(cx);
            }
            SettingsTab::RemoteMonitoring => self.ensure_remote_monitoring_inputs(cx),
            SettingsTab::Search => self.ensure_expanded_search_engine_inputs(cx),
            SettingsTab::Translation => self.ensure_translation_inputs(cx),
            SettingsTab::AiGeneral => self.ensure_ai_general_inputs(cx),
            SettingsTab::AiModels => self.ensure_ai_model_inputs(cx),
            SettingsTab::AiRules => self.ensure_ai_rule_inputs(cx),
            SettingsTab::AiAgents => self.ensure_ai_agent_inputs(cx),
            SettingsTab::Transfer => self.ensure_transfer_inputs(cx),
            SettingsTab::Security => self.ensure_security_inputs(cx),
            SettingsTab::SyncBackup => self.ensure_cloud_sync_settings_inputs(cx),
        }
    }

    /// Activate a settings tab from somewhere other than the panel's own tab strip.
    ///
    /// `open_page` and the tab strip both build the tab's inputs and publish the switch
    /// to the panel. A jump that only set the active tab would leave the panel on its
    /// previous snapshot, and once it caught up it would land on a tab whose inputs were
    /// never built, drawing every field it owns as an empty box.
    pub(in crate::features) fn focus_settings_tab(
        &mut self,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) {
        let panel = self.settings_panel.clone();
        cx.defer(move |cx| panel.update(cx, |panel, cx| panel.clear_global_search(cx)));
        self.focus_settings_tab_from_search(tab, cx);
    }

    /// Search keeps its pending anchor until the target snapshot has been laid out.
    pub(in crate::features::pages::settings) fn focus_settings_tab_from_search(
        &mut self,
        tab: SettingsTab,
        cx: &mut Context<Self>,
    ) {
        if tab != SettingsTab::Search {
            self.collapse_open_search_engine(cx);
        }
        self.hide_secret_inputs(cx);
        self.ai.invalidate_provider_jobs();
        self.ensure_settings_tab_inputs(tab, cx);
        self.shell.set_settings_active_tab(tab);
        self.request_settings_panel_refresh(cx);
    }

    /// The AI Agents tab owns the external-agent registry inputs.
    pub(in crate::features) fn ensure_ai_agent_inputs(&mut self, cx: &mut Context<Self>) {
        let settings = &self.ai.settings_config().external_mcp;
        self.text_inputs.settings_text_input(
            "ai.mcp.http-port",
            &settings.http_port.to_string(),
            TextInputSetup::default(),
            cx,
        );
        self.text_inputs.settings_text_input(
            "ai.mcp.http-origins",
            &settings.http_allowed_origins.join("\n"),
            TextInputSetup::multi_line("https://client.example"),
            cx,
        );

        let valid = visit_agent_inputs(self.ai.agent_form_profiles(), |id, value, secret| {
            let setup = if id.ends_with(".model") {
                TextInputSetup::placeholder(t!("ai.acp.defaultModel"))
            } else {
                secret_input_setup(secret)
            };
            self.text_inputs
                .settings_text_input(id.to_owned(), value, setup, cx);
        });
        self.retain_acp_inputs(&valid);
    }

    /// Masking comes from `TranslateInputField::is_secret` rather than a list repeated
    /// here, so a new `*-api-key` or `*-app-key` variant cannot be added to the enum and
    /// silently seed an unmasked input.
    pub(in crate::features) fn ensure_translation_inputs(&mut self, cx: &mut Context<Self>) {
        for (field, value) in self.translation.settings_input_values() {
            self.text_inputs.settings_text_input(
                format!("translation.input.{}", field.input_key()),
                &value,
                secret_input_setup(field.is_secret()),
                cx,
            );
        }
    }

    pub(in crate::features) fn reset_translation_settings_inputs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        for (field, value) in self.translation.settings_input_values() {
            if let Some(input) =
                self.existing_text_input(format!("translation.input.{}", field.input_key()))
            {
                input.update(cx, |input, cx| input.set_content_silent(&value, cx));
            }
        }
    }

    pub(in crate::features) fn ensure_cloud_sync_settings_inputs(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        for field in CloudSyncInputField::ALL {
            let value = self.cloud_sync.input_value(field);
            self.text_inputs.settings_text_input(
                format!("cloud-sync.input.{}", field.input_key()),
                value,
                if field == CloudSyncInputField::WebdavPassword {
                    TextInputSetup::masked()
                } else {
                    secret_input_setup(field.is_secret())
                },
                cx,
            );
        }
        let form_enabled = self.cloud_sync_form_enabled();
        let settings = self.cloud_sync.settings();
        let debounce_enabled = form_enabled
            && settings.enabled
            && settings.auto_push_on_change
            && (!crate::features::sync::uses_causal_sync(settings)
                || settings.auto_pull_remote_changes);
        self.text_inputs.ensure_settings_number_input(
            "cloud-sync.number.debounce",
            &settings.sync_debounce_seconds.to_string(),
            NyaNumberInputOptions::default()
                .range(1.0, 3_600.0)
                .step(1.0)
                .disabled(!debounce_enabled),
            cx,
        );
    }

    fn ensure_appearance_inputs(&mut self, cx: &mut Context<Self>) {
        let terminal_font_size = self.settings.summary().terminal_font_size.to_string();
        self.text_inputs.ensure_settings_number_input(
            "appearance.number.terminal-font-size",
            &terminal_font_size,
            NyaNumberInputOptions::default().range(8.0, 72.0).step(1.0),
            cx,
        );
        for field in crate::features::settings::spacing::TerminalSpacing::ALL {
            self.text_inputs.ensure_settings_number_input(
                field.input_id(),
                &field.value(self.settings.summary()).to_string(),
                field.options(),
                cx,
            );
        }
        let ui_font_size = self.settings.summary().ui_font_size.to_string();
        self.text_inputs.ensure_settings_number_input(
            "appearance.number.ui-font-size",
            &ui_font_size,
            NyaNumberInputOptions::default().range(12.0, 24.0).step(1.0),
            cx,
        );
    }

    fn ensure_interaction_inputs(&mut self, cx: &mut Context<Self>) {
        let word_separators = &self.settings.summary().interaction_word_separators;
        self.text_inputs.settings_text_input(
            "settings.interaction.word-separators",
            word_separators,
            TextInputSetup::default(),
            cx,
        );
        let summary = self.settings.summary();
        let min_chars = summary.interaction_command_suggestion_min_chars;
        let max_chars = summary.interaction_command_suggestion_max_chars;
        let delay_ms = summary.interaction_duplicate_session_command_delay_ms;
        let page_scroll_overlap = summary.interaction_page_scroll_overlap_lines;
        self.text_inputs.ensure_settings_number_input(
            "settings.number.command-suggestion-min-chars",
            &min_chars.to_string(),
            NyaNumberInputOptions::default()
                .range(1.0, max_chars as f64)
                .step(1.0),
            cx,
        );
        self.text_inputs.ensure_settings_number_input(
            "settings.number.command-suggestion-max-chars",
            &max_chars.to_string(),
            NyaNumberInputOptions::default()
                .range(min_chars as f64, 500.0)
                .step(1.0),
            cx,
        );
        self.text_inputs.ensure_settings_number_input(
            "settings.number.duplicate-session-command-delay",
            &delay_ms.to_string(),
            NyaNumberInputOptions::default()
                .range(0.0, 60_000.0)
                .step(100.0)
                .suffix("ms"),
            cx,
        );
        self.text_inputs.ensure_settings_number_input(
            "settings.number.page-scroll-overlap-lines",
            &page_scroll_overlap.to_string(),
            NyaNumberInputOptions::default()
                .range(
                    nyaterm_core::models::settings::MIN_PAGE_SCROLL_OVERLAP_LINES as f64,
                    nyaterm_core::models::settings::MAX_PAGE_SCROLL_OVERLAP_LINES as f64,
                )
                .step(1.0),
            cx,
        );
    }

    fn ensure_keybinding_inputs(&mut self, cx: &mut Context<Self>) {
        let search = self.settings.keybinding_presentation().search_draft;
        self.text_inputs.settings_text_input(
            "settings.keybindings.search",
            &search,
            TextInputSetup::placeholder(t!("settings.keybindingsSearch")),
            cx,
        );
    }

    fn ensure_terminal_inputs(&mut self, cx: &mut Context<Self>) {
        let summary = self.settings.summary();
        self.text_inputs.settings_text_input(
            "settings.terminal.local-shell",
            &summary.default_local_shell,
            TextInputSetup::placeholder(t!("dialog.shellPathPlaceholder")),
            cx,
        );
        self.text_inputs.settings_text_input(
            "settings.terminal.local-shell-args",
            summary.default_local_shell_args.expose_secret(),
            TextInputSetup::placeholder(t!("dialog.shellArgsPlaceholder")),
            cx,
        );
        self.text_inputs.settings_text_input(
            "settings.terminal.x11-display",
            &summary.x11_display,
            TextInputSetup::placeholder(t!("settings.x11DisplayPlaceholder")),
            cx,
        );
        self.text_inputs.settings_text_input(
            "settings.terminal.timestamp-format",
            &summary.terminal_timestamp_format,
            TextInputSetup::placeholder("[HH:mm:ss]"),
            cx,
        );
        self.text_inputs.settings_text_input(
            "settings.recording.path",
            &summary.recording_path,
            TextInputSetup::placeholder(t!("settings.recordingPath")),
            cx,
        );
        self.text_inputs.settings_text_input(
            "settings.recording.path-template",
            &summary.recording_path_template,
            TextInputSetup::placeholder(nyaterm_core::DEFAULT_RECORDING_PATH_TEMPLATE),
            cx,
        );
        let memory_mib = (summary.recording_memory_limit_bytes / (1024 * 1024)).max(1);
        let rotation_size_mib = match summary.recording_rotation {
            RecordingRotationPolicy::Size { max_bytes } => (max_bytes / (1024 * 1024)).max(1),
            _ => 50,
        };
        self.text_inputs.ensure_settings_number_input(
            "settings.number.recording-rotation-size",
            &rotation_size_mib.to_string(),
            NyaNumberInputOptions::default()
                .range(1.0, 102_400.0)
                .step(1.0)
                .suffix("MiB"),
            cx,
        );
        self.text_inputs.ensure_settings_number_input(
            "settings.number.recording-memory-limit",
            &memory_mib.to_string(),
            NyaNumberInputOptions::default()
                .range(1.0, 512.0)
                .step(1.0)
                .suffix("MiB"),
            cx,
        );
        let scrollback = match summary.terminal_scrollback_lines {
            0 => "∞".to_string(),
            lines => lines.to_string(),
        };
        self.text_inputs.ensure_settings_number_input(
            "settings.number.terminal-scrollback-lines",
            &scrollback,
            NyaNumberInputOptions::default()
                .range(
                    100.0,
                    f64::from(nyaterm_core::models::settings::MAX_TERMINAL_SCROLLBACK_LINES),
                )
                .step(100.0)
                .decimal_places(0)
                .allow_infinity(true),
            cx,
        );
        self.text_inputs.ensure_settings_number_input(
            "settings.number.terminal-keep-alive-interval",
            &summary.terminal_keep_alive_interval.to_string(),
            NyaNumberInputOptions::default()
                .range(0.0, 600.0)
                .step(5.0)
                .decimal_places(0),
            cx,
        );
    }

    /// Builds the inputs the General tab owns.
    ///
    /// The tab is mostly switches and selects; the embedded-browser page budget
    /// is the one number it draws.
    fn ensure_general_inputs(&mut self, cx: &mut Context<Self>) {
        let value = self.settings.summary().browser_max_live_tabs;
        self.text_inputs.ensure_settings_number_input(
            "settings.number.browser-live-tabs",
            &value.to_string(),
            NyaNumberInputOptions::default()
                .range(
                    f64::from(nyaterm_core::models::settings::MIN_BROWSER_MAX_LIVE_TABS),
                    f64::from(nyaterm_core::models::settings::MAX_BROWSER_MAX_LIVE_TABS),
                )
                .step(1.0)
                .decimal_places(0),
            cx,
        );
    }

    fn ensure_remote_monitoring_inputs(&mut self, cx: &mut Context<Self>) {
        let summary = self.settings.summary();
        for (id, value, min, max, step) in [
            (
                "settings.number.remote-stats-interval",
                summary.ui_remote_stats_interval as f64,
                1.0,
                60.0,
                1.0,
            ),
            (
                "settings.number.gpu-monitor-interval",
                summary.ui_gpu_monitor_interval as f64,
                3.0,
                120.0,
                1.0,
            ),
            (
                "settings.number.ascend-npu-monitor-interval",
                summary.ui_ascend_npu_monitor_interval as f64,
                3.0,
                120.0,
                1.0,
            ),
            (
                "settings.number.process-manager-interval",
                summary.ui_process_manager_interval as f64,
                3.0,
                120.0,
                1.0,
            ),
            (
                "settings.number.docker-manager-interval",
                summary.ui_docker_manager_interval as f64,
                3.0,
                120.0,
                1.0,
            ),
        ] {
            self.text_inputs.ensure_settings_number_input(
                id,
                &format!("{}", value as i64),
                NyaNumberInputOptions::default()
                    .range(min, max)
                    .step(step)
                    .decimal_places(0)
                    .suffix(t!("common.seconds")),
                cx,
            );
        }
    }

    fn ensure_transfer_inputs(&mut self, cx: &mut Context<Self>) {
        let summary = self.settings.summary();
        for (id, value, min, max, step) in [
            (
                "settings.number.transfer-internal-editor-font-size",
                summary.transfer_internal_editor_font_size as f64,
                8.0,
                72.0,
                1.0,
            ),
            (
                "settings.number.transfer-download-threads",
                summary.transfer_download_threads as f64,
                1.0,
                10.0,
                1.0,
            ),
            (
                "settings.number.transfer-upload-threads",
                summary.transfer_upload_threads as f64,
                1.0,
                10.0,
                1.0,
            ),
            (
                "settings.number.transfer-max-retries",
                summary.transfer_max_retries as f64,
                0.0,
                10.0,
                1.0,
            ),
            (
                "settings.number.transfer-buffer-size",
                summary.transfer_buffer_size as f64,
                8.0,
                256.0,
                8.0,
            ),
        ] {
            self.text_inputs.ensure_settings_number_input(
                id,
                &format!("{}", value as i64),
                NyaNumberInputOptions::default().range(min, max).step(step),
                cx,
            );
        }

        for (id, value, placeholder) in [
            (
                "settings.transfer.default-permissions",
                &summary.transfer_default_file_permissions,
                "644".to_string(),
            ),
            (
                "settings.transfer.default-editor",
                &summary.transfer_default_editor,
                t!("settings.defaultEditor").to_string(),
            ),
            (
                "settings.transfer.download-path",
                &summary.transfer_download_path,
                t!("settings.downloadPath").to_string(),
            ),
        ] {
            self.text_inputs.settings_text_input(
                id,
                value,
                TextInputSetup::placeholder(placeholder),
                cx,
            );
        }
    }

    fn ensure_docker_relay_inputs(&mut self, cx: &mut Context<Self>) {
        let relay = self.settings.summary().docker_relay.clone();
        self.text_inputs.settings_text_input(
            "settings.docker-relay.proxy",
            &relay.proxy,
            TextInputSetup {
                placeholder: "http://localhost:8080".into(),
                submit_on_enter: true,
                masked: true,
                ..Default::default()
            },
            cx,
        );
    }

    fn ensure_security_inputs(&mut self, cx: &mut Context<Self>) {
        let master_password_draft = self.settings.master_password().draft;
        self.text_inputs.settings_text_input(
            "settings.security.master-password",
            master_password_draft,
            TextInputSetup::new_password(),
            cx,
        );
        let idle_minutes = self.settings.summary().idle_lock_minutes;
        self.text_inputs.ensure_settings_number_input(
            "settings.number.idle-lock-minutes",
            &idle_minutes.to_string(),
            NyaNumberInputOptions::default()
                .range(0.0, 1440.0)
                .step(1.0)
                .suffix(t!("common.minutes").to_string()),
            cx,
        );
    }

    fn ensure_ai_general_inputs(&mut self, cx: &mut Context<Self>) {
        let config = self.ai.settings_config();
        for (field, value) in general_text_values(config, &config.proxy.port.to_string()) {
            let setup = match field {
                AiInputField::AgentCustomInstructions => {
                    TextInputSetup::multi_line(t!("ai.agentCustomInstructionsPlaceholder"))
                }
                AiInputField::ProxyPassword => TextInputSetup::masked(),
                _ => TextInputSetup::default(),
            };
            self.text_inputs.settings_text_input(
                format!("ai.input.{}", field.input_key()),
                value,
                setup,
                cx,
            );
        }

        for (id, value, min, max, step) in [
            (
                "ai.number.context-line-limit",
                config.context_line_limit as f64,
                50.0,
                500.0,
                50.0,
            ),
            (
                "ai.number.timeout-ms",
                config.timeout_ms as f64,
                5_000.0,
                300_000.0,
                1_000.0,
            ),
            (
                "ai.number.agent-steps",
                config.max_agent_steps.unwrap_or(10) as f64,
                0.0,
                u16::MAX as f64,
                1.0,
            ),
            (
                "ai.number.agent-step-timeout-ms",
                config.agent_step_timeout_ms.unwrap_or(30_000) as f64,
                5_000.0,
                120_000.0,
                1_000.0,
            ),
            (
                "ai.number.terminal-output-lines",
                config.terminal_output_lines as f64,
                0.0,
                100.0,
                1.0,
            ),
        ] {
            self.text_inputs.ensure_settings_number_input(
                id,
                &format!("{}", value as i64),
                NyaNumberInputOptions::default().range(min, max).step(step),
                cx,
            );
        }
    }

    fn ensure_ai_model_inputs(&mut self, cx: &mut Context<Self>) {
        self.ai.prepare_provider_settings();
        self.load_ai_provider_icons(cx);
        for credential in &self.ai.settings_config().provider_credentials {
            register_credential_inputs(&mut self.text_inputs, &self.ai, credential, cx);
        }
    }

    /// Build the inputs a provider credential row draws.
    ///
    /// Three fields for the credential itself, one name/value pair per custom
    /// header, plus the manual-model box its group draws: `ai::models` builds
    /// one group per enabled credential, keyed by the credential id, and looks
    /// that box up whether or not the group is expanded. Adding a credential
    /// reveals the fixed fields; header rows are ensured when the credential
    /// is selected or edited, so keep ids in step with the lookups in
    /// `ai::models`.
    pub(in crate::features) fn ensure_ai_credential_inputs(
        &mut self,
        credential_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(credential) = self
            .ai
            .settings_config()
            .provider_credentials
            .iter()
            .find(|credential| credential.id == credential_id)
        else {
            return;
        };
        register_credential_inputs(&mut self.text_inputs, &self.ai, credential, cx);
    }

    fn ensure_ai_rule_inputs(&mut self, cx: &mut Context<Self>) {
        // One name and one prompt per action, all drawn together.
        for kind in [AiActionListKind::Terminal, AiActionListKind::File] {
            for action in self.ai.settings_actions(kind) {
                register_action_inputs(&mut self.text_inputs, kind, action, cx);
            }
        }
        let file_size_mb =
            (self.ai.settings_config().max_ai_file_size_bytes / (1024 * 1024)).max(1);
        self.text_inputs.ensure_settings_number_input(
            "ai.number.file-size-mb",
            &file_size_mb.to_string(),
            NyaNumberInputOptions::default().range(1.0, 256.0).step(1.0),
            cx,
        );
    }

    /// Build the name and prompt inputs one action row draws.
    ///
    /// Adding an action reveals a row, so the add is also a boundary that builds them;
    /// keep the ids in step with the lookups in `ai::rules`.
    pub(in crate::features) fn ensure_ai_action_inputs(
        &mut self,
        kind: AiActionListKind,
        action_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = self
            .ai
            .settings_actions(kind)
            .iter()
            .find(|action| action.id == action_id)
        {
            register_action_inputs(&mut self.text_inputs, kind, action, cx);
        }
    }
}

fn register_action_inputs(
    inputs: &mut TextInputRegistry,
    kind: AiActionListKind,
    action: &AiCustomActionConfig,
    cx: &mut Context<NyaTermApp>,
) {
    inputs.settings_text_input(
        NyaTermApp::ai_action_text_input_id(kind, &action.id, AiActionEditorField::Name),
        &action.name,
        TextInputSetup::placeholder(""),
        cx,
    );
    inputs.settings_text_input(
        NyaTermApp::ai_action_text_input_id(kind, &action.id, AiActionEditorField::Prompt),
        &action.prompt,
        TextInputSetup::multi_line(""),
        cx,
    );
}

fn register_credential_inputs(
    inputs: &mut TextInputRegistry,
    ai: &AiFeatureState,
    credential: &AiProviderCredential,
    cx: &mut Context<NyaTermApp>,
) {
    let credential_id = credential.id.as_str();
    let secret = ai
        .settings_credential_secret_drafts()
        .get(credential_id)
        .map(String::as_str)
        .unwrap_or_default();
    for (suffix, value, secret_field) in [
        ("name", credential.name.as_str(), false),
        (
            "base-url",
            credential.base_url.as_deref().unwrap_or_default(),
            false,
        ),
        ("api-key", secret, true),
    ] {
        inputs.settings_text_input(
            format!("ai.credential.{credential_id}.{suffix}"),
            value,
            TextInputSetup {
                placeholder: if secret_field && credential.api_key.is_some() {
                    "••••••••".into()
                } else {
                    "".into()
                },
                ..secret_input_setup(secret_field)
            },
            cx,
        );
    }
    for header in &credential.extra_headers {
        let header_secret = ai
            .settings_credential_header_secret_drafts()
            .get(&(credential_id.to_string(), header.id.clone()))
            .map(nyaterm_core::SecretString::expose_secret)
            .unwrap_or_default();
        inputs.settings_text_input(
            format!("ai.credential.{credential_id}.header.{}.name", header.id),
            &header.name,
            TextInputSetup {
                placeholder: t!("ai.customHeaderName").to_string().into(),
                ..secret_input_setup(false)
            },
            cx,
        );
        inputs.settings_text_input(
            format!("ai.credential.{credential_id}.header.{}.value", header.id),
            header_secret,
            TextInputSetup {
                placeholder: if !header.value.is_empty() {
                    "••••••••".into()
                } else {
                    t!("ai.customHeaderValue").to_string().into()
                },
                ..secret_input_setup(true)
            },
            cx,
        );
    }
    let manual_draft = ai.settings_manual_model_draft(credential_id);
    inputs.settings_text_input(
        format!("ai.settings.manual-model.{credential_id}"),
        manual_draft,
        TextInputSetup::placeholder(t!("ai.manualModelPlaceholder").to_string()),
        cx,
    );
}

fn general_text_values<'a>(config: &'a AiSettings, port: &'a str) -> [(AiInputField, &'a str); 7] {
    [
        (AiInputField::RequestUserAgent, &config.request_user_agent),
        (
            AiInputField::AgentCustomInstructions,
            &config.agent_custom_instructions,
        ),
        (AiInputField::ProxyHost, &config.proxy.host),
        (AiInputField::ProxyPort, port),
        (
            AiInputField::ProxyUsername,
            config.proxy.username.as_deref().unwrap_or_default(),
        ),
        (
            AiInputField::ProxyPassword,
            config.proxy.password.as_deref().unwrap_or_default(),
        ),
        (AiInputField::ProxyBypass, &config.proxy.no_proxy),
    ]
}

fn visit_agent_inputs(
    profiles: &[ExternalAgentProfile],
    mut visit: impl FnMut(&str, &str, bool),
) -> std::collections::HashSet<String> {
    let mut valid = std::collections::HashSet::new();
    let mut field = |id: String, value: &str, secret| {
        visit(&id, value, secret);
        valid.insert(id);
    };
    for profile in profiles {
        let args = serde_json::to_string(&profile.args).unwrap_or_else(|_| "[]".into());
        for (suffix, value) in [
            ("name", profile.name.as_str()),
            ("strategy", profile.strategy.0.as_str()),
            ("executable", profile.executable.as_str()),
            ("args", args.as_str()),
            (
                "cwd",
                profile.working_directory.as_deref().unwrap_or_default(),
            ),
            (
                "config",
                profile.config_directory.as_deref().unwrap_or_default(),
            ),
            (
                "model",
                profile.default_model.as_deref().unwrap_or_default(),
            ),
        ] {
            field(format!("ai.agent.{}.{suffix}", profile.id), value, false);
        }
        for env in &profile.environment {
            field(
                format!("ai.agent.{}.env.{}.name", profile.id, env.id),
                &env.name,
                false,
            );
            field(
                format!("ai.agent.{}.env.{}.value", profile.id, env.id),
                env.value.expose_secret(),
                true,
            );
        }
    }
    valid
}

/// Every tab, so the tests below cannot silently miss one that gets added.
#[cfg(test)]
pub(in crate::features::pages::settings) const ALL_SETTINGS_TABS: [SettingsTab; 15] = [
    SettingsTab::General,
    SettingsTab::Appearance,
    SettingsTab::Interaction,
    SettingsTab::Keybindings,
    SettingsTab::TerminalGeneral,
    SettingsTab::RemoteMonitoring,
    SettingsTab::Search,
    SettingsTab::Translation,
    SettingsTab::AiGeneral,
    SettingsTab::AiModels,
    SettingsTab::AiRules,
    SettingsTab::AiAgents,
    SettingsTab::Transfer,
    SettingsTab::Security,
    SettingsTab::SyncBackup,
];

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{
        AppContext as _, Context, Entity, IntoElement, Render, Subscription, TestAppContext,
        VisualTestContext, Window, div,
    };
    use nyaterm_core::{AppRuntime, CloudSyncState, RuntimeMode};
    use nyaterm_ui::NyaNumberInputEvent;

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::settings::KeywordHighlightPresentationState;
    use crate::features::sync::CloudSyncLiveState;
    use crate::models::{
        AiActionEditorField, AiActionListKind, KeywordHighlightEditorField, NavItem, SettingsTab,
    };
    use crate::test_support::TestConfigDir;

    use super::ALL_SETTINGS_TABS;

    struct EmitSink {
        _subscription: Subscription,
    }

    fn app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
        // A uuid rather than a clock reading: these tests run in parallel and
        // Windows' ~15ms clock granularity lets a nanosecond timestamp repeat,
        // which would share one config dir and so one settings database.
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
    }

    fn hosted(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
        let app = app(cx, root);
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.flush_settings_panel_snapshots(cx);
        });
        app
    }

    /// Activating a tab must build its app-owned inputs and publish those handles
    /// into the panel snapshot. Rendering is covered by the hosted SettingsPanel
    /// tests; this pins the ownership boundary that render relies on.
    #[test]
    fn every_settings_tab_builds_its_inputs_and_snapshot_handles() {
        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());

        for tab in ALL_SETTINGS_TABS {
            cx.update_entity(&app, |app, cx| {
                app.ensure_settings_tab_inputs(tab, cx);
                app.shell.set_settings_active_tab(tab);
                app.request_settings_panel_refresh(cx);
                app.flush_settings_panel_snapshots(cx);
            });
            let after_first = cx.update_entity(&app, |app, cx| {
                app.settings_panel
                    .read(cx)
                    .snapshot()
                    .expect("tab snapshot")
                    .text_inputs
                    .len()
            });
            cx.update_entity(&app, |app, cx| {
                app.flush_settings_panel_snapshots(cx);
            });
            assert_eq!(
                cx.update_entity(&app, |app, cx| {
                    app.settings_panel
                        .read(cx)
                        .snapshot()
                        .expect("tab snapshot")
                        .text_inputs
                        .len()
                }),
                after_first,
                "flushing the {tab:?} tab again changed its input handle set"
            );
        }
    }

    #[test]
    fn browser_live_tab_budget_input_is_built_on_general_and_writes_a_clamped_value() {
        let test_dir = TestConfigDir::new("nyaterm-browser-tabs-setting");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());

        cx.update_entity(&app, |app, cx| {
            app.ensure_settings_tab_inputs(SettingsTab::General, cx);
            app.shell.set_settings_active_tab(SettingsTab::General);
            app.request_settings_panel_refresh(cx);
            app.flush_settings_panel_snapshots(cx);
        });
        let input = cx.update_entity(&app, |app, _cx| {
            app.number_input_fields_snapshot()["settings.number.browser-live-tabs"].clone()
        });
        cx.update(|cx| assert_eq!(input.read(cx).value(cx), "8"));

        input.update(&mut cx, |_, cx| {
            cx.emit(NyaNumberInputEvent::Changed("3".into()))
        });
        cx.run_until_parked();
        // The actual number-input event must route through the shared settings
        // dispatcher, rather than relying on a direct setter call.
        cx.update_entity(&app, |app, cx| app.sync_browser_live_tabs_input(cx));
        cx.update(|cx| assert_eq!(input.read(cx).value(cx), "3"));
        assert_eq!(
            cx.update_entity(&app, |app, _| app.settings.summary().browser_max_live_tabs),
            3
        );

        // The box accepts the edit and the setter is what clamps it, so the
        // panel keeps showing a number the supervisor will actually honour.
        cx.update_entity(&app, |app, cx| app.set_browser_max_live_tabs(99, cx));
        assert_eq!(
            cx.update_entity(&app, |app, _| app.settings.summary().browser_max_live_tabs),
            16
        );
        cx.update_entity(&app, |app, cx| app.sync_browser_live_tabs_input(cx));
        cx.update(|cx| assert_eq!(input.read(cx).value(cx), "16"));
    }

    #[test]
    fn remote_monitoring_reset_restores_defaults_and_cancel_reverts_draft() {
        let test_dir = TestConfigDir::new("nyaterm-monitor-settings");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.settings.set_remote_stats_interval(17);
            app.settings.set_gpu_monitor_interval(18);
            app.settings.set_ascend_npu_monitor_interval(19);
            app.settings.set_process_manager_interval(20);
            app.settings.set_docker_manager_interval(21);
            app.settings.toggle_remote_stats_show_users();
            assert!(app.settings.summary().ui_remote_stats_show_users);
            let original = app.settings.summary().clone();
            app.begin_settings_draft(cx);
            app.ensure_settings_tab_inputs(SettingsTab::TerminalGeneral, cx);
            assert!(
                !app.number_input_fields_snapshot()
                    .contains_key("settings.number.gpu-monitor-interval")
            );
            app.focus_settings_tab(SettingsTab::RemoteMonitoring, cx);
            app.flush_settings_panel_snapshots(cx);
            let inputs = app.number_input_fields_snapshot();
            for (id, original_value, default_value) in [
                ("settings.number.remote-stats-interval", "17", "3"),
                ("settings.number.gpu-monitor-interval", "18", "3"),
                ("settings.number.ascend-npu-monitor-interval", "19", "3"),
                ("settings.number.process-manager-interval", "20", "5"),
                ("settings.number.docker-manager-interval", "21", "10"),
            ] {
                assert_eq!(inputs[id].read(cx).value(cx), original_value);
                assert_ne!(original_value, default_value);
            }
            app.reset_remote_monitoring(cx);
            assert!(app.settings_draft_dirty());
            let mut expected = original.clone();
            expected.ui_remote_stats_interval = 3;
            expected.ui_gpu_monitor_interval = 3;
            expected.ui_ascend_npu_monitor_interval = 3;
            expected.ui_process_manager_interval = 5;
            expected.ui_docker_manager_interval = 10;
            expected.ui_remote_stats_show_users = false;
            assert_eq!(*app.settings.summary(), expected);
            for (id, value) in [
                ("remote-stats", "3"),
                ("gpu-monitor", "3"),
                ("ascend-npu-monitor", "3"),
                ("process-manager", "5"),
                ("docker-manager", "10"),
            ] {
                assert_eq!(
                    inputs[format!("settings.number.{id}-interval").as_str()]
                        .read(cx)
                        .value(cx),
                    value
                );
            }
            app.cancel_settings(cx);
            assert_eq!(*app.settings.summary(), original);
            for (id, value) in [
                ("remote-stats", "17"),
                ("gpu-monitor", "18"),
                ("ascend-npu-monitor", "19"),
                ("process-manager", "20"),
                ("docker-manager", "21"),
            ] {
                assert_eq!(
                    inputs[format!("settings.number.{id}-interval").as_str()]
                        .read(cx)
                        .value(cx),
                    value
                );
            }
        });
    }

    #[test]
    fn provider_forms_seed_only_pending_secrets_and_reuse_the_existing_fields() {
        let test_dir = TestConfigDir::new("nyaterm-provider-form-seeds");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            let id = app
                .ai
                .add_settings_provider_preset(nyaterm_core::AiProviderKind::OpenaiCompatible);
            let row = app
                .ai
                .settings_config_mut()
                .provider_credentials
                .iter_mut()
                .find(|row| row.id == id)
                .unwrap();
            row.api_key = Some("stored-fixture".into());
            row.extra_headers.push(nyaterm_core::ai::AiHttpHeader {
                id: "example".into(),
                name: "X-Example".into(),
                value: "stored-fixture".into(),
            });
            app.ensure_ai_model_inputs(cx);
            let key = format!("ai.credential.{id}.api-key");
            let header = format!("ai.credential.{id}.header.example.value");
            for field in [&key, &header] {
                let input = app.existing_text_input(field).unwrap();
                assert!(input.read(cx).is_masked());
                assert!(input.read(cx).value(cx).is_empty());
            }
            app.forget_text_inputs(&format!("ai.credential.{id}."));
            assert!(
                app.ai.apply_settings_credential_input(
                    &format!("{id}.api-key"),
                    "draft-fixture".into()
                )
            );
            assert!(app.ai.apply_settings_credential_input(
                &format!("{id}.header.example.value"),
                "draft-fixture".into()
            ));
            app.ensure_ai_credential_inputs(&id, cx);
            for field in [&key, &header] {
                let input = app.existing_text_input(field).unwrap();
                assert!(input.read(cx).is_masked());
                assert!(input.read(cx).value(cx) == "draft-fixture");
                app.ensure_ai_model_inputs(cx);
                assert_eq!(app.existing_text_input(field).as_ref(), Some(&input));
            }
        });
    }

    #[test]
    fn cancelling_ai_settings_restores_existing_text_and_number_buffers() {
        let test_dir = TestConfigDir::new("nyaterm-ai-input-rollback");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.begin_settings_draft(cx);
            app.ensure_settings_tab_inputs(SettingsTab::AiGeneral, cx);
            app.ensure_settings_tab_inputs(SettingsTab::AiAgents, cx);
            let baseline = app.ai.settings_config().clone();
            app.reset_text_input("ai.input.request-user-agent", "edited-agent", cx);
            app.reset_text_input(
                "ai.input.agent-custom-instructions",
                "edited-instructions",
                cx,
            );
            app.reset_text_input("ai.agent.builtin-codex.executable", "edited-codex", cx);
            app.reset_number_input("ai.number.timeout-ms", "9000", cx);
            app.apply_ai_input(
                crate::models::AiInputField::RequestUserAgent,
                "edited-agent".into(),
                cx,
            );
            app.apply_ai_input(
                crate::models::AiInputField::AgentCustomInstructions,
                "edited-instructions".into(),
                cx,
            );
            app.apply_acp_profile_input("builtin-codex.executable", "edited-codex".into(), cx);
            assert_eq!(
                app.ai.settings_config().external_agents,
                baseline.external_agents
            );
            assert_eq!(
                app.ai.pending_settings().external_agents.as_ref().unwrap()[0].executable,
                "edited-codex"
            );
            assert!(app.settings_draft_dirty());
            app.set_ai_timeout_ms(9000, cx);
            app.cancel_settings(cx);
            assert_eq!(app.ai.settings_config(), &baseline);
            for (id, expected) in [
                ("ai.input.request-user-agent", baseline.request_user_agent),
                (
                    "ai.input.agent-custom-instructions",
                    baseline.agent_custom_instructions,
                ),
                (
                    "ai.agent.builtin-codex.executable",
                    baseline.external_agents.as_ref().unwrap()[0]
                        .executable
                        .clone(),
                ),
            ] {
                assert_eq!(
                    app.existing_text_input(id).unwrap().read(cx).value(cx),
                    expected
                );
            }
            assert_eq!(
                app.number_input_fields_snapshot()["ai.number.timeout-ms"]
                    .read(cx)
                    .value(cx),
                baseline.timeout_ms.to_string()
            );
        });
    }

    /// Static tab inputs outlive the page. Only row-scoped inputs are released.
    #[test]
    fn static_settings_inputs_outlive_the_page() {
        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());

        cx.update_entity(&app, |app, cx| {
            app.ensure_settings_tab_inputs(SettingsTab::Security, cx);
            app.shell.set_settings_active_tab(SettingsTab::Security);
            app.request_settings_panel_refresh(cx);
            app.flush_settings_panel_snapshots(cx);
        });

        let probe = cx.update_entity(&app, |app, _| {
            app.existing_text_input("settings.security.master-password")
                .expect("activation built the master-password input")
                .downgrade()
        });

        cx.update_entity(&app, |app, cx| {
            app.cancel_settings(cx);
            app.flush_settings_panel_snapshots(cx);
        });

        assert!(
            probe.upgrade().is_some(),
            "a static tab input is app-lifetime; page close must not release it"
        );
    }

    /// A window with nothing in it, so a `Window` can be handed to actions that need
    /// one without mounting the settings panel.
    ///
    /// Painting a settings tab that holds a registry input never parks -- see the
    /// ignored `every_settings_surface_draws_only_inputs_it_built` in `panel.rs` -- so
    /// these boundary tests assert on the published snapshot instead of on a paint.
    struct BareHost;

    impl Render for BareHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn flush(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| app.flush_settings_panel_snapshots(cx));
        });
    }

    #[track_caller]
    fn assert_built(
        app: &Entity<NyaTermApp>,
        vcx: &mut VisualTestContext,
        text: &[&str],
        numbers: &[&str],
    ) {
        flush(app, vcx);
        vcx.update(|_, cx| {
            let panel = app.read(cx).settings_panel.read(cx);
            let snapshot = panel.snapshot().expect("the panel has a snapshot");
            for id in text {
                assert!(
                    snapshot.text_inputs.contains_key(id),
                    "{id} is drawn by its row but no boundary built it"
                );
            }
            for id in numbers {
                assert!(
                    snapshot.number_inputs.contains_key(*id),
                    "{id} is drawn by its row but no boundary built it"
                );
            }
        });
    }

    #[track_caller]
    fn assert_released(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, text: &[&str]) {
        flush(app, vcx);
        vcx.update(|_, cx| {
            let panel = app.read(cx).settings_panel.read(cx);
            let snapshot = panel.snapshot().expect("the panel has a snapshot");
            for id in text {
                assert!(
                    !snapshot.text_inputs.contains_key(id),
                    "{id} outlived the row that revealed it"
                );
            }
        });
    }

    #[test]
    fn keyword_inputs_follow_the_rule_and_ignore_edits_after_replacement_or_cancel() {
        use nyaterm_ui::NyaInputEvent;

        let dir = TestConfigDir::new("nyaterm-keyword-row-inputs");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, dir.path());
        let id = "keyword.highlight.custom.rule.patterns";
        let old = cx.update_entity(&app, |app, cx| {
            app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
            let mut config = app.settings.keyword_config().clone();
            config.enabled = true;
            config.rules = ["custom", "custom.rule"]
                .map(|id| nyaterm_core::KeywordHighlightRule {
                    id: id.to_owned(),
                    ..Default::default()
                })
                .into();
            app.settings.replace_keyword_config(config);
            app.rebase_open_settings_draft(cx);
            app.expand_keyword_highlight_rule("custom.rule".into(), cx);
            app.flush_settings_panel_snapshots(cx);
            assert!(app.existing_text_input(id).is_none());
            app.settings.keyword_inputs().field(id).unwrap()
        });
        cx.update_entity(&old, |_, cx| {
            cx.emit(NyaInputEvent::Changed("one\ntwo".into()))
        });
        let current = cx.update_entity(&app, |app, cx| {
            assert_eq!(
                app.settings.keyword_config().rules[1].patterns,
                ["one", "two"]
            );
            app.flush_settings_panel_snapshots(cx);
            assert_eq!(app.settings.keyword_inputs().field(id).as_ref(), Some(&old));
            app.expand_keyword_highlight_rule("custom".into(), cx);
            assert!(app.settings.keyword_inputs().field(id).is_none());
            app.remove_keyword_highlight_rule("custom".into(), cx);
            assert_eq!(app.settings.keyword_inputs().input_handles().count(), 0);
            app.expand_keyword_highlight_rule("custom.rule".into(), cx);
            let input = app.settings.keyword_inputs().field(id).unwrap();
            assert_ne!(input, old);
            input
        });
        cx.update_entity(&old, |_, cx| {
            cx.emit(NyaInputEvent::Changed("stale".into()))
        });
        cx.update_entity(&app, |app, cx| {
            assert_eq!(
                app.settings.keyword_config().rules[0].patterns,
                ["one", "two"]
            );
            app.cancel_settings(cx);
            app.flush_settings_panel_snapshots(cx);
            assert!(
                !app.settings_panel
                    .read(cx)
                    .snapshot()
                    .unwrap()
                    .text_inputs
                    .contains_key(id)
            );
        });
        cx.update_entity(&current, |_, cx| {
            cx.emit(NyaInputEvent::Changed("late".into()))
        });
        cx.update_entity(&app, |app, _| {
            assert!(app.settings.keyword_config().rules[1].patterns.is_empty());
            assert!(app.settings.active_keyword_rule_id().is_none());
        });
    }

    /// Every boundary that reveals a row must build the inputs that row draws.
    ///
    /// The tab-level list is covered by `ensure_settings_tab_inputs`; these are the
    /// four boundaries that reveal a field without changing tab, each of which used to
    /// leave the row's inputs unbuilt so it drew an empty box (and tripped a
    /// `debug_assert!` in a debug build).
    #[test]
    fn reveal_boundaries_build_the_inputs_their_rows_draw() {
        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = hosted(&mut cx, test_dir.path());
        let (_, ref mut vcx) = cx.add_window_view(|_, _| BareHost);

        // A custom engine row. Adding opens the editor, which builds the two
        // fields. The ids carry the row index, so adding or removing an engine
        // forgets the whole prefix and whatever row is open must be rebuilt.
        // Leaving the Search tab closes the editor.
        let engine_ids = [
            "settings.search-engine.0.name",
            "settings.search-engine.0.url",
        ];
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::Search, cx)
            });
        });
        assert_released(&app, vcx, &engine_ids);
        vcx.update(|_, cx| app.update(cx, |app, cx| app.add_search_engine(cx)));
        assert_built(&app, vcx, &engine_ids, &[]);
        vcx.update(|_, cx| app.update(cx, |app, cx| app.expand_search_engine(0, cx)));
        assert_released(&app, vcx, &engine_ids);
        vcx.update(|_, cx| app.update(cx, |app, cx| app.expand_search_engine(0, cx)));
        assert_built(&app, vcx, &engine_ids, &[]);
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::TerminalGeneral, cx)
            });
        });
        assert_released(&app, vcx, &engine_ids);
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::Search, cx)
            });
        });
        assert_released(&app, vcx, &engine_ids);

        // Adding a keyword rule opens its row, which immediately draws four
        // inputs. Building only the focused name input causes a debug panic.
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::TerminalGeneral, cx)
            });
        });
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| app.add_keyword_highlight_rule(window, cx))
        });
        let rule_id = vcx.update(|_, cx| {
            app.read(cx)
                .settings
                .keyword_config()
                .rules
                .last()
                .expect("the keyword highlight rule was added")
                .id
                .clone()
        });
        assert_built(
            &app,
            vcx,
            &[
                &KeywordHighlightPresentationState::input_id(
                    &rule_id,
                    KeywordHighlightEditorField::Name,
                ),
                &KeywordHighlightPresentationState::input_id(
                    &rule_id,
                    KeywordHighlightEditorField::Patterns,
                ),
                &KeywordHighlightPresentationState::input_id(
                    &rule_id,
                    KeywordHighlightEditorField::ColorDark,
                ),
                &KeywordHighlightPresentationState::input_id(
                    &rule_id,
                    KeywordHighlightEditorField::ColorLight,
                ),
            ],
            &[],
        );

        // A freshly added provider credential draws three fields.
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::AiModels, cx)
            });
        });
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.add_ai_provider_preset(nyaterm_core::AiProviderKind::OpenaiCompatible, cx)
            })
        });
        let credential_id = vcx.update(|_, cx| {
            app.read(cx)
                .ai
                .settings_config()
                .provider_credentials
                .first()
                .expect("the credential was added")
                .id
                .clone()
        });
        assert_built(
            &app,
            vcx,
            &[
                &format!("ai.credential.{credential_id}.name"),
                &format!("ai.credential.{credential_id}.base-url"),
                &format!("ai.credential.{credential_id}.api-key"),
            ],
            &[],
        );

        // A freshly added action draws a name and a prompt, in both lists.
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(SettingsTab::AiRules, cx)
            });
        });
        for kind in [AiActionListKind::Terminal, AiActionListKind::File] {
            vcx.update(|window, cx| app.update(cx, |app, cx| app.add_ai_action(kind, window, cx)));
            let action_id = vcx.update(|_, cx| {
                let config = app.read(cx).ai.settings_config().clone();
                let actions = match kind {
                    AiActionListKind::Terminal => config.terminal_ai_actions,
                    AiActionListKind::File => config.file_ai_actions,
                };
                actions.last().expect("the action was added").id.clone()
            });
            assert_built(
                &app,
                vcx,
                &[
                    &NyaTermApp::ai_action_text_input_id(
                        kind,
                        &action_id,
                        AiActionEditorField::Name,
                    ),
                    &NyaTermApp::ai_action_text_input_id(
                        kind,
                        &action_id,
                        AiActionEditorField::Prompt,
                    ),
                ],
                &[],
            );
        }

        // Enabling cloud sync without a master password redirects to Security, and that
        // jump is neither `open_page` nor the tab strip. Security has not been visited
        // above, so its inputs only exist if the jump built them.
        vcx.update(|_, cx| app.update(cx, |app, cx| app.toggle_cloud_sync_enabled(cx)));
        vcx.update(|_, cx| {
            assert_eq!(
                app.read(cx).shell.settings_active_tab(),
                SettingsTab::Security,
                "enabling cloud sync without a master password must land on Security"
            );
        });
        assert_built(
            &app,
            vcx,
            &["settings.security.master-password"],
            &["settings.number.idle-lock-minutes"],
        );
    }

    #[test]
    fn relay_proxy_only_commits_valid_completed_edits() {
        use nyaterm_ui::NyaInputEvent;

        let test_dir = TestConfigDir::new("nyaterm-relay-proxy-input");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());
        let field = cx.update_entity(&app, |app, cx| {
            app.ensure_settings_tab_inputs(SettingsTab::TerminalGeneral, cx);
            app.existing_text_input("settings.docker-relay.proxy")
                .unwrap()
        });
        let address = "http://proxy.example:8080";
        for (event, expected) in [
            (NyaInputEvent::Submitted(address.into()), address),
            (NyaInputEvent::Changed(String::new()), address),
            (NyaInputEvent::Changed("http://".into()), address),
            (NyaInputEvent::Blurred("http://".into()), address),
            (NyaInputEvent::Blurred(String::new()), ""),
        ] {
            cx.update_entity(&field, |_, cx| cx.emit(event));
            cx.run_until_parked();
            cx.update_entity(&app, |app, _| {
                assert_eq!(app.settings.summary().docker_relay.proxy, expected);
            });
        }
    }

    /// The full keystroke path behind the WebDAV grey-apply report.
    ///
    /// A real keypress is forwarded as `NyaInputEvent::Changed` by the input
    /// entity; the app's subscription routes it through `on_text_input_changed`
    /// (the `cloud-sync.input.` prefix) into `apply_cloud_sync_input`. That path
    /// must land in the draft and make the *flushed panel snapshot* -- which is
    /// what the apply button reads -- dirty with no validation error, so the
    /// button stops being grey. This drives the event through the transport
    /// layer rather than calling `apply_cloud_sync_input` directly.
    #[test]
    fn webdav_keystroke_enables_the_flushed_panel_apply_button() {
        use nyaterm_ui::NyaInputEvent;

        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());

        // A master password must be persisted first, matching the reported state
        // where the switch is on and the form is expected to be editable.
        //
        // Persist through the blocking store instead of `apply_settings_draft`:
        // the store apply leaves a callback pending that, once delivered, runs
        // `cloud_sync.replace_settings(saved)` and re-begins the draft, which
        // would stomp the WebDAV keystroke below no matter when it lands.
        let persisted = cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store
                        .save_master_password(Some("msk"))
                        .expect("save master password");
                    Ok(store
                        .load_app_settings_summary()
                        .expect("load stored settings"))
                })
                .expect("blocking settings store request")
        });
        assert!(
            persisted.has_master_password,
            "the password must reach disk"
        );
        cx.update_entity(&app, |app, _cx| {
            app.settings.replace_summary(persisted.clone());
            app.settings.rebase_master_password();
            assert!(app.cloud_sync_form_enabled());
        });

        // Open the settings page (starts a fresh draft) and reveal the SyncBackup
        // tab so its cloud-sync inputs are built and published in the snapshot.
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.ensure_settings_tab_inputs(SettingsTab::SyncBackup, cx);
            app.shell.set_settings_active_tab(SettingsTab::SyncBackup);
            app.flush_settings_panel_snapshots(cx);
        });

        let field = cx.update_entity(&app, |app, _| {
            app.existing_text_input("cloud-sync.input.webdav-endpoint")
                .expect("SyncBackup activation built the webdav endpoint input")
                .clone()
        });

        // Emit exactly what a keystroke delivers: the input entity emits a change.
        // The diagnostic probe mirrors how the app subscribes: a context-owned
        // subscription on the input entity, kept alive for the whole test.
        let fired = std::rc::Rc::new(std::cell::Cell::new(false));
        let probe = fired.clone();
        let _sink = cx.new(|cx| {
            let _subscription = cx.subscribe(&field, move |_, _, _: &NyaInputEvent, _| {
                probe.set(true);
            });
            EmitSink { _subscription }
        });
        cx.update_entity(&field, |_input, cx| {
            cx.emit(NyaInputEvent::Changed("https://dav.example.com".into()));
        });
        cx.run_until_parked();
        assert!(fired.get(), "the emit did not dispatch to any subscription");

        cx.update_entity(&app, |app, _| {
            assert_eq!(
                app.cloud_sync.settings().webdav.endpoint,
                "https://dav.example.com",
                "the emit must reach apply_input through the subscription"
            );
            // Other app fixtures can change the process-wide locale between
            // the event and this assertion. Resolve each catalog explicitly.
            assert!(
                nyaterm_i18n::available_locales().iter().any(|locale| {
                    app.cloud_sync.status()
                        == nyaterm_i18n::t!("settings.syncSettingsEdited", locale = locale.as_ref())
                }),
                "the event handler must set the edited status"
            );
            assert!(
                app.settings_draft_dirty(),
                "the keystroke must land in the draft through the event path"
            );
        });

        // The app requests a panel refresh when the field edits land. It defers
        // the flush, so the parked updates above must already have pushed the
        // rebuilt snapshot into the panel the apply button renders from.
        cx.update_entity(&app, |app, cx| {
            let snapshot = app
                .settings_panel
                .read(cx)
                .snapshot()
                .expect("the panel has a snapshot");
            assert!(
                snapshot.draft_dirty,
                "the flushed snapshot must report the webdav keystroke as dirty"
            );
            assert!(
                snapshot.validation_error.is_none(),
                "no reason to keep apply grey once a master password is stored"
            );
        });
    }

    /// The reported state: a master password is already stored, the switch reads
    /// as on, and the "new master password" box is empty. Typing a replacement
    /// must reach the draft and make the flushed panel snapshot dirty so Apply
    /// stops being grey.
    #[test]
    fn master_password_keystroke_enables_the_flushed_panel_apply_button() {
        use nyaterm_ui::NyaInputEvent;

        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());

        let persisted = cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store
                        .save_master_password(Some("msk"))
                        .expect("save master password");
                    Ok(store
                        .load_app_settings_summary()
                        .expect("load stored settings"))
                })
                .expect("blocking settings store request")
        });
        assert!(persisted.has_master_password, "fixture: password on disk");
        cx.update_entity(&app, |app, cx| {
            app.settings.replace_summary(persisted);
            app.settings.rebase_master_password();
            assert!(
                app.settings.master_password().enabled,
                "fixture: the switch reads as on"
            );
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.ensure_settings_tab_inputs(SettingsTab::Security, cx);
            app.shell.set_settings_active_tab(SettingsTab::Security);
            app.flush_settings_panel_snapshots(cx);
        });

        let field = cx.update_entity(&app, |app, _| {
            app.existing_text_input("settings.security.master-password")
                .expect("Security activation built the master-password input")
                .clone()
        });
        cx.update_entity(&field, |_input, cx| {
            cx.emit(NyaInputEvent::Changed("new secret".into()));
        });
        cx.run_until_parked();

        cx.update_entity(&app, |app, cx| {
            assert_eq!(
                app.settings.master_password().draft,
                "new secret",
                "the keystroke must reach the master-password draft"
            );
            assert!(app.settings_draft_dirty());
            let snapshot = app
                .settings_panel
                .read(cx)
                .snapshot()
                .expect("the panel has a snapshot");
            assert!(
                snapshot.draft_dirty,
                "the flushed snapshot must report the keystroke as dirty"
            );
            assert!(
                snapshot.validation_error.is_none(),
                "a stored master password must not block apply: {:?}",
                snapshot.validation_error
            );
        });
    }

    /// A finished connection test must unstick the settings panel.
    ///
    /// `run_provider_cloud_sync_test` stops showing "testing..." only when the
    /// background completion flush publishes the outcome into the panel
    /// snapshot. The panel's `with_app` click wrapper refreshes unconditionally
    /// on its own, so this drives the job directly: the completion handler
    /// alone has to reflush the snapshot. A bound, non-listening socket reserves
    /// the endpoint throughout the test, so connections are refused without
    /// another test claiming the port or a fork inheriting a live listener.
    #[test]
    fn finished_cloud_sync_connection_test_reflushes_the_panel_snapshot() {
        run_cloud_sync_locale_fixture(
            "finished_cloud_sync_connection_test_reflushes_the_panel_snapshot",
            "en",
        );
    }

    #[test]
    fn finished_cloud_sync_connection_test_reflushes_the_chinese_panel_snapshot() {
        run_cloud_sync_locale_fixture(
            "finished_cloud_sync_connection_test_reflushes_the_chinese_panel_snapshot",
            "zh-CN",
        );
    }

    fn run_cloud_sync_locale_fixture(test_name: &str, locale: &str) {
        // The locale is process-wide. Switching it between a pointer press and
        // release in a parallel UI test changes measured row positions, so run
        // each locale-specific fixture in a child test process.
        let child_var = format!("NYATERM_CLOUD_SYNC_PANEL_TEST_{}", locale.replace('-', "_"));
        if std::env::var_os(&child_var).is_none() {
            let (_, module) = module_path!().split_once("::").unwrap();
            let test = format!("{module}::{test_name}");
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &test, "--nocapture"])
                .env(&child_var, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("running 1 test"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        assert_failed_cloud_sync_test_reflushes_snapshot(locale);
    }

    fn assert_failed_cloud_sync_test_reflushes_snapshot(language: &str) {
        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());

        let probe = tokio::net::TcpSocket::new_v4().expect("create probe socket");
        probe
            .bind("127.0.0.1:0".parse().expect("loopback address"))
            .expect("bind probe");
        let endpoint = format!("http://{}", probe.local_addr().expect("probe address"));

        let persisted = cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store
                        .save_master_password(Some("msk"))
                        .expect("save master password");
                    Ok(store
                        .load_app_settings_summary()
                        .expect("load stored settings"))
                })
                .expect("blocking settings store request")
        });
        cx.update_entity(&app, |app, cx| {
            app.settings.replace_summary(persisted);
            app.settings.rebase_master_password();
            let mut settings = app.cloud_sync.settings().clone();
            settings.provider = "webdav".to_string();
            settings.webdav.endpoint = endpoint;
            settings.enabled = true;
            let persisted_settings = settings.clone();
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::CloudSync, move |store| {
                    store.save_cloud_sync_settings(persisted_settings)
                })
                .expect("persist the provider configuration used by the test");
            app.cloud_sync
                .replace_settings(settings, Default::default());
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.ensure_settings_tab_inputs(SettingsTab::SyncBackup, cx);
            app.shell.set_settings_active_tab(SettingsTab::SyncBackup);
            app.flush_settings_panel_snapshots(cx);
        });

        cx.update_entity(&app, |app, cx| {
            // Keep the draft clean so the connection test can start.
            nyaterm_i18n::apply_locale(language);
            app.run_provider_cloud_sync_test(cx);
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let completed = cx.update_entity(&app, |app, _| !app.cloud_sync.job_running());
            if completed {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "cloud sync connection test never completed"
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.run_until_parked();

        cx.update_entity(&app, |app, cx| {
            let status = app.cloud_sync.status().to_string();
            // The result is typed; its display text follows the process-wide
            // locale, which parallel app fixtures are free to change.
            assert_eq!(
                app.cloud_sync.live_state(),
                CloudSyncLiveState::Failed,
                "expected a failed connection test"
            );
            assert!(!status.is_empty(), "the failure must have a display status");
            let presentation = &app
                .settings_panel
                .read(cx)
                .snapshot()
                .expect("the panel has a snapshot")
                .cloud_sync;
            assert_eq!(
                presentation.status, status,
                "the flushed panel must show the job outcome"
            );
            assert!(
                !presentation.job_running,
                "the panel must not stay stuck in a running state"
            );
            assert_eq!(presentation.live_state, CloudSyncLiveState::Failed);
        });
    }

    /// A successful manual connection test records the last-check time while the
    /// last-sync time stays untouched: probing the endpoint is a check, not a
    /// transfer.
    #[test]
    fn successful_cloud_sync_connection_test_records_check_time_only() {
        let test_dir = TestConfigDir::new("nyaterm-settings-inputs");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, test_dir.path());

        let (endpoint, server) = crate::test_support::spawn_webdav_healthy_server();
        let preserved_state = CloudSyncState {
            device_id: "new-device".to_string(),
            last_synced_payload_hash: Some("new-hash".to_string()),
            last_applied_remote_revision: Some("new-revision".to_string()),
            last_checked_at_ms: Some(11),
            last_synced_at_ms: Some(22),
            last_synced_content_hash: Some("entities-v1:content".to_string()),
            last_synced_clock: None,
            last_validated_remote_revision: Some("validated-revision".to_string()),
            last_full_validation_at_ms: Some(33),
            last_gc_attempt_at_ms: Some(44),
        };
        let state_to_persist = preserved_state.clone();
        cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::CloudSync, move |store| {
                    store.save_cloud_sync_state(&state_to_persist)?;
                    Ok(())
                })
                .expect("seed newer cloud sync state");
        });

        let persisted = cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store
                        .save_master_password(Some("msk"))
                        .expect("save master password");
                    Ok(store
                        .load_app_settings_summary()
                        .expect("load stored settings"))
                })
                .expect("blocking settings store request")
        });
        cx.update_entity(&app, |app, cx| {
            app.settings.replace_summary(persisted);
            app.settings.rebase_master_password();
            let mut settings = app.cloud_sync.settings().clone();
            settings.provider = "webdav".to_string();
            settings.webdav.endpoint = endpoint;
            settings.enabled = true;
            let persisted_settings = settings.clone();
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::CloudSync, move |store| {
                    store.save_cloud_sync_settings(persisted_settings)
                })
                .expect("persist the provider configuration used by the test");
            app.cloud_sync
                .replace_settings(settings, Default::default());
            app.sync_component_theme(cx);
            app.open_page(NavItem::Settings, cx);
            app.ensure_settings_tab_inputs(SettingsTab::SyncBackup, cx);
            app.shell.set_settings_active_tab(SettingsTab::SyncBackup);
            app.flush_settings_panel_snapshots(cx);
            assert!(
                app.cloud_sync.state().last_checked_at_ms.is_none(),
                "no check is recorded before the test runs"
            );
        });

        cx.update_entity(&app, |app, cx| app.run_provider_cloud_sync_test(cx));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let completed = cx.update_entity(&app, |app, _| !app.cloud_sync.job_running());
            if completed {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "cloud sync connection test never completed"
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.run_until_parked();

        cx.update_entity(&app, |app, _| {
            let checked_state = app.cloud_sync.state();
            let checked_at = checked_state
                .last_checked_at_ms
                .expect("a successful test records the check time");
            assert_ne!(checked_at, preserved_state.last_checked_at_ms.unwrap());
            let expected = CloudSyncState {
                last_checked_at_ms: Some(checked_at),
                ..preserved_state.clone()
            };
            assert_eq!(checked_state, &expected);
            let persisted = app
                .store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::CloudSync, |store| {
                    store.load_cloud_sync_state()
                })
                .expect("load checked cloud sync state");
            assert_eq!(persisted, expected);
            assert!(
                app.cloud_sync.status().contains("Cloud test passed"),
                "expected a success, got: {}",
                app.cloud_sync.status()
            );
            assert_eq!(app.cloud_sync.live_state(), CloudSyncLiveState::Idle);
        });
        server.join().expect("mock WebDAV server finishes");
    }
}
