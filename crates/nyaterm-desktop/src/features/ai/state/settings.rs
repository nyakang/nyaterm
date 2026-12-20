//! Provider settings, model catalog, credential and custom-action state transitions.

use std::collections::{HashMap, HashSet};

use gpui::FocusHandle;
use nyaterm_core::ai::mcp_execution::McpTerminalExecutionMode;
use nyaterm_core::{
    AgentCommandExecutionMode, AiAgentKind, AiCustomActionConfig, AiModelConfigItem,
    AiModelDiscovery, AiModelSource, AiPermissionMode, AiProviderCredential, AiProviderKind,
    AiReasoningEffort, AiSettings, CodexThreadMode, ExternalMcpSessionScope,
    McpTerminalDisplayMode, RiskLevel, ai_model_id_for_credential, ai_model_id_for_provider,
    merge_model_discoveries, now_rfc3339,
};

use crate::features::ai::action_editor::AiActionEditorState;
use crate::models::{AiActionEditorField, AiActionListKind, AiInputField};

use super::AiFeatureState;
use super::providers::ProviderSettingsView;

/// Provider settings, model catalog editing and credential drafts.
pub(super) struct AiSettingsState {
    pub(super) agent_editor: crate::features::ai::agent_settings::AgentSettingsEditor,
    pub(super) providers: ProviderSettingsView,
    pub(super) config: AiSettings,
    pub(super) model_draft: String,
    pub(super) base_url_draft: String,
    pub(super) secret_draft: nyaterm_core::SecretString,
    pub(super) manual_model_drafts: HashMap<String, String>,
    pub(super) manual_model_focus: FocusHandle,
    pub(super) manual_model_edit_group: Option<String>,
    /// Per-credential API-key drafts; empty means keep the stored secret.
    pub(super) credential_secret_drafts: HashMap<String, String>,
    /// Secret drafts scoped to the credential and header identities.
    pub(super) credential_header_secret_drafts:
        HashMap<(String, String), nyaterm_core::SecretString>,
    pub(super) action_editor: AiActionEditorState,
    pub(super) persistence_generation: u64,
    pub(super) persistence_in_flight: Option<u64>,
    pub(super) persistence_pending: Option<AiSettings>,
    pub(super) persistence_dirty: bool,
    pub(super) pending_full_access: Option<AiFullAccessSetting>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum AiFullAccessSetting {
    ExternalAgent,
    Codex,
    ClaudeCode,
    McpHost,
}

pub(in crate::features) struct AiSettingsPersistenceCompletion {
    pub(in crate::features) apply_result: bool,
    pub(in crate::features) report_result: bool,
    pub(in crate::features) next: Option<(u64, AiSettings)>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum AiSettingsMutation {
    Ignored,
    Notify,
    Persist,
}

/// Split `ai.credential.{id}.header.{header_id}.{name|value}` input ids into
/// `(credential_id, "{header_id}.{name|value}")`.
fn split_header_input_rest(rest: &str) -> Option<(&str, &str)> {
    rest.split_once(".header.").filter(|(_, tail)| {
        tail.rsplit_once('.')
            .is_some_and(|(_, field)| field == "name" || field == "value")
    })
}

fn is_builtin_ai_provider_id(id: &str) -> bool {
    matches!(
        id,
        "openai"
            | "anthropic"
            | "gemini"
            | "deepseek"
            | "ollama"
            | "xai"
            | "cohere"
            | "mimo"
            | "zai"
            | "groq"
    )
}

pub(super) fn seed_builtin_ai_models_for_provider(
    settings: &mut AiSettings,
    provider_kind: &AiProviderKind,
) {
    let names: &[&str] = match provider_kind {
        AiProviderKind::Openai => &[
            "gpt-4o-mini",
            "gpt-4o",
            "gpt-4.1",
            "gpt-4.1-mini",
            "o3-mini",
            "o4-mini",
        ],
        AiProviderKind::Anthropic => &[
            "claude-3-haiku-20240307",
            "claude-3-5-sonnet-20241022",
            "claude-sonnet-4-20250514",
        ],
        AiProviderKind::Gemini => &["gemini-2.0-flash", "gemini-1.5-pro"],
        AiProviderKind::Deepseek => &["deepseek-chat", "deepseek-reasoner"],
        AiProviderKind::Ollama => &["llama3", "llama3.1", "qwen2.5"],
        AiProviderKind::Xai => &["grok-3", "grok-2"],
        AiProviderKind::Cohere => &["command-a-03-2025", "command-r-plus"],
        AiProviderKind::Mimo => &["mimo-v2.5-pro"],
        AiProviderKind::Zai => &["glm-4", "glm-4-flash"],
        AiProviderKind::Groq => &["llama-3.3-70b-versatile"],
        AiProviderKind::OpenaiCompatible => &[],
    };
    let existing: HashSet<String> = settings
        .models
        .iter()
        .map(|model| model.id.clone())
        .collect();
    for name in names {
        let model_id = ai_model_id_for_provider(provider_kind, name);
        if existing.contains(&model_id) {
            continue;
        }
        settings.models.push(AiModelConfigItem {
            supported_reasoning_efforts: None,
            backend: Default::default(),
            id: model_id,
            name: (*name).to_string(),
            provider_kind: Some(provider_kind.clone()),
            credential_id: None,
            enabled: false,
            source: AiModelSource::RustGenai,
            last_seen_at: None,
        });
    }
}

impl AiFeatureState {
    pub(in crate::features) fn set_proxy_selection(&mut self, id: &str, value: &str) {
        use nyaterm_core::ai::proxy::{AiProxyMode, AiProxyProtocol};
        match id {
            "ai-proxy-mode" => {
                self.settings.config.proxy.mode = match value {
                    "direct" => AiProxyMode::Direct,
                    "custom" => AiProxyMode::Custom,
                    _ => AiProxyMode::System,
                }
            }
            "ai-proxy-protocol" => {
                self.settings.config.proxy.protocol = if value == "socks5" {
                    AiProxyProtocol::Socks5
                } else {
                    AiProxyProtocol::Http
                }
            }
            _ => {}
        }
    }

    pub(in crate::features) fn edit_external_profile(
        &mut self,
        id: &str,
        action: &str,
        value: String,
    ) -> Result<bool, &'static str> {
        let changed = self
            .settings
            .agent_editor
            .edit(&self.settings.config, id, action, value)?;
        if changed {
            self.agent_management.invalidate_profile(id);
        }
        Ok(changed)
    }

    pub(in crate::features) fn agent_editor_generation(&self) -> u64 {
        self.settings.agent_editor.generation()
    }

    pub(in crate::features) fn expand_agent_validation_errors(&mut self) {
        self.settings.agent_editor.expand_errors();
    }

    pub(in crate::features) fn agent_editor_view(
        &self,
    ) -> &crate::features::ai::agent_settings::AgentEditorView {
        self.settings.agent_editor.view()
    }

    pub(in crate::features) fn agent_editor_action(&mut self, id: &str, action: &str) {
        self.settings.agent_editor.present(id, action);
    }

    pub(in crate::features) fn agent_settings_validation_error(&self) -> Option<String> {
        self.settings
            .agent_editor
            .view()
            .errors
            .values()
            .next()
            .map(|key| rust_i18n::t!(*key).to_string())
    }

    pub(in crate::features) fn cancel_agent_management(&mut self) {
        self.agent_management.cancel_pending();
    }

    pub(in crate::features) fn settings_config(&self) -> &AiSettings {
        &self.settings.config
    }

    pub(in crate::features) fn settings_config_cloned(&self) -> AiSettings {
        self.settings.config.clone()
    }

    pub(in crate::features) fn set_settings_default_agent(&mut self, kind: AiAgentKind) {
        self.settings.config.default_agent_kind = kind;
    }

    pub(in crate::features) fn request_settings_permission_mode(
        &mut self,
        setting: AiFullAccessSetting,
        mode: AiPermissionMode,
    ) -> bool {
        if mode == AiPermissionMode::FullAccess {
            self.settings.pending_full_access = Some(setting);
            return false;
        }
        self.settings.pending_full_access = None;
        self.apply_settings_permission_mode(setting, mode);
        true
    }

    pub(in crate::features) fn pending_full_access_setting(&self) -> Option<AiFullAccessSetting> {
        self.settings.pending_full_access
    }

    pub(in crate::features) fn cancel_settings_full_access(&mut self) {
        self.settings.pending_full_access = None;
    }

    pub(in crate::features) fn confirm_settings_full_access(
        &mut self,
    ) -> Option<AiFullAccessSetting> {
        let setting = self.settings.pending_full_access.take()?;
        self.apply_settings_permission_mode(setting, AiPermissionMode::FullAccess);
        Some(setting)
    }

    fn apply_settings_permission_mode(
        &mut self,
        setting: AiFullAccessSetting,
        mode: AiPermissionMode,
    ) {
        match setting {
            AiFullAccessSetting::ExternalAgent => {
                self.settings.config.external_agent_permission_mode = mode
            }
            AiFullAccessSetting::Codex => self.settings.config.codex.permission_mode = mode,
            AiFullAccessSetting::ClaudeCode => {
                self.settings.config.claude_code.permission_mode = mode
            }
            AiFullAccessSetting::McpHost => {
                self.settings.config.external_mcp.permission_mode = mode
            }
        }
    }

    pub(in crate::features) fn toggle_settings_mcp_enabled(&mut self) {
        self.settings.config.external_mcp.enabled = !self.settings.config.external_mcp.enabled;
    }

    pub(in crate::features) fn set_settings_codex_thread_mode(&mut self, mode: CodexThreadMode) {
        self.settings.config.codex.thread_mode = mode;
    }

    pub(in crate::features) fn set_settings_mcp_transport(
        &mut self,
        transport: nyaterm_core::ai::mcp_http::McpTransport,
    ) {
        self.settings.config.external_mcp.transport = transport;
    }
    pub(in crate::features) fn set_settings_mcp_client(
        &mut self,
        client: nyaterm_core::ai::mcp_client::McpClient,
    ) {
        let settings = &mut self.settings.config.external_mcp;
        if settings.transport == nyaterm_core::ai::mcp_http::McpTransport::StreamableHttp {
            settings.http_client = client;
        } else {
            settings.stdio_client = client;
        }
    }

    pub(in crate::features) fn set_settings_mcp_http(&mut self, port: u16, origins: Vec<String>) {
        self.settings.config.external_mcp.http_port = port;
        self.settings.config.external_mcp.http_allowed_origins = origins;
    }
    pub(in crate::features) fn set_settings_mcp_http_fixed_token(
        &mut self,
        token: Option<nyaterm_core::SecretString>,
    ) {
        self.settings.config.external_mcp.http_fixed_token = token;
    }
    pub(in crate::features) fn set_settings_mcp_scope(&mut self, scope: ExternalMcpSessionScope) {
        self.settings.config.external_mcp.session_scope = scope;
    }

    pub(in crate::features) fn set_settings_mcp_terminal_display_mode(
        &mut self,
        mode: McpTerminalDisplayMode,
    ) {
        self.settings.config.external_mcp.terminal_display_mode = mode;
    }

    pub(in crate::features) fn set_settings_mcp_terminal_execution_mode(
        &mut self,
        mode: McpTerminalExecutionMode,
    ) {
        self.settings.config.external_mcp.terminal_execution_mode = mode;
    }

    pub(in crate::features) fn toggle_settings_mcp_system_notification(&mut self) {
        self.settings.config.external_mcp.system_notification =
            !self.settings.config.external_mcp.system_notification;
    }

    pub(in crate::features) fn settings_enabled(&self) -> bool {
        self.settings.config.enabled
    }

    pub(in crate::features) fn settings_max_agent_steps(&self) -> u16 {
        self.settings.config.max_agent_steps.unwrap_or(10).max(1)
    }

    pub(in crate::features) fn settings_context_line_limit(&self) -> usize {
        self.settings.config.context_line_limit as usize
    }

    pub(in crate::features) fn sync_settings_active_profile_drafts(
        &mut self,
        model: String,
        base_url: String,
    ) {
        self.settings.model_draft = model;
        self.settings.base_url_draft = base_url;
        self.settings.secret_draft.expose_secret_mut().clear();
    }

    pub(in crate::features) fn pending_settings(&self) -> AiSettings {
        let mut next = self.settings.config.clone();
        self.settings.agent_editor.project(&mut next);
        for credential in &mut next.provider_credentials {
            if let Some(secret) = self
                .settings
                .credential_secret_drafts
                .get(&credential.id)
                .filter(|secret| !secret.is_empty())
            {
                credential.api_key = Some(secret.clone().into());
            }
            for header in &mut credential.extra_headers {
                if let Some(secret) = self
                    .settings
                    .credential_header_secret_drafts
                    .get(&(credential.id.clone(), header.id.clone()))
                {
                    header.value = secret.clone();
                }
            }
        }
        // Legacy profile fields only participate when that legacy editor changed.
        if self.settings.secret_draft.is_empty()
            && next.provider_profiles.iter().any(|profile| {
                profile.id == next.active_profile_id
                    && profile.model == self.settings.model_draft
                    && profile.base_url.as_deref().unwrap_or_default()
                        == self.settings.base_url_draft
            })
        {
            return next;
        }
        let active_id = next.active_profile_id.clone();
        let mut active_kind = None;
        let mut active_name = active_id.clone();
        let mut active_base_url = (!self.settings.base_url_draft.trim().is_empty())
            .then(|| self.settings.base_url_draft.trim().to_string());
        let active_model = self.settings.model_draft.trim().to_string();

        if let Some(profile) = next
            .provider_profiles
            .iter_mut()
            .find(|profile| profile.id == active_id)
        {
            profile.enabled = true;
            if !active_model.is_empty() {
                profile.model = active_model.clone();
            }
            profile.base_url = active_base_url.clone();
            if !self.settings.secret_draft.is_empty() {
                profile.api_key = Some(self.settings.secret_draft.clone());
            }
            active_kind = Some(profile.provider_kind.clone());
            active_name = profile.name.clone();
            active_base_url = profile.base_url.clone();
        }

        if let Some(kind) = active_kind.clone() {
            let credential = AiProviderCredential {
                icon_data_url: None,
                api_protocol: None,
                api_format: Default::default(),
                id: active_id.clone(),
                name: active_name,
                provider_kind: kind.clone(),
                base_url: active_base_url.clone(),
                api_key: if self.settings.secret_draft.is_empty() {
                    next.provider_credentials
                        .iter()
                        .find(|credential| credential.id == active_id)
                        .and_then(|credential| credential.api_key.clone())
                } else {
                    Some(self.settings.secret_draft.clone())
                },
                extra_headers: Vec::new(),
                enabled: true,
            };
            if let Some(existing) = next
                .provider_credentials
                .iter_mut()
                .find(|credential| credential.id == active_id)
            {
                let mut credential = credential;
                credential.icon_data_url = existing.icon_data_url.clone();
                credential.api_protocol = existing.api_protocol;
                credential.api_format = existing.api_format.clone();
                credential.extra_headers = std::mem::take(&mut existing.extra_headers);
                *existing = credential;
            } else {
                next.provider_credentials.push(credential);
            }

            if !active_model.is_empty() {
                let model_id = if active_base_url
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    || kind == AiProviderKind::OpenaiCompatible
                {
                    ai_model_id_for_credential(&active_id, &active_model)
                } else {
                    ai_model_id_for_provider(&kind, &active_model)
                };
                let model_index = next
                    .models
                    .iter()
                    .position(|model| model.credential_id.as_deref() == Some(active_id.as_str()))
                    .or_else(|| next.models.iter().position(|model| model.id == model_id));
                if let Some(model_index) = model_index {
                    let model = &mut next.models[model_index];
                    model.id = model_id.clone();
                    model.name = active_model.clone();
                    model.provider_kind = Some(kind);
                    model.credential_id = active_base_url
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty())
                        .then(|| active_id.clone());
                    model.enabled = true;
                } else {
                    next.models.push(AiModelConfigItem {
                        supported_reasoning_efforts: None,
                        backend: Default::default(),
                        id: model_id.clone(),
                        name: active_model,
                        provider_kind: Some(kind),
                        credential_id: active_base_url
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty())
                            .then(|| active_id.clone()),
                        enabled: true,
                        source: AiModelSource::Manual,
                        last_seen_at: None,
                    });
                }
                next.default_model_id = Some(model_id);
            }
        }
        next
    }

    pub(in crate::features) fn settings_draft_snapshot(
        &self,
    ) -> (AiSettings, String, String, nyaterm_core::SecretString) {
        (
            self.pending_settings(),
            self.settings.model_draft.clone(),
            self.settings.base_url_draft.clone(),
            self.settings.secret_draft.clone(),
        )
    }

    pub(in crate::features) fn settings_draft_matches(
        &self,
        config: &AiSettings,
        model: &str,
        base_url: &str,
        secret: &nyaterm_core::SecretString,
    ) -> bool {
        self.settings.agent_editor.view().errors.is_empty()
            && &self.pending_settings() == config
            && self.settings.model_draft == model
            && self.settings.base_url_draft == base_url
            && self.settings.secret_draft == *secret
    }

    pub(in crate::features) fn replace_settings_config(
        &mut self,
        config: AiSettings,
        clear_secret_draft: bool,
    ) {
        self.invalidate_provider_jobs();
        self.agent_management.invalidate();
        self.cancel_removed_provider_runs(&config);
        // Legacy settings can still identify active agents before their profile list is materialized.
        let mut previous = self.settings.config.clone();
        nyaterm_core::ai::external_agents::migrate_profiles(&mut previous);
        // Applied profile changes invalidate live sessions only after a successful save.
        let changed_profiles = nyaterm_core::ai::external_agents::profiles(&previous)
            .iter()
            .filter(|old| {
                let next = nyaterm_core::ai::external_agents::profiles(&config)
                    .iter()
                    .find(|next| next.id == old.id);
                next.is_none_or(|next| {
                    let mut old = (**old).clone();
                    old.name.clone_from(&next.name);
                    // A different window can change the next turn's policy. Keep
                    // this turn's credential and model catalog until it finishes.
                    old.terminal_command_policy
                        .clone_from(&next.terminal_command_policy);
                    old != *next
                })
            })
            .map(|profile| profile.id.clone())
            .collect::<Vec<_>>();
        for id in changed_profiles {
            self.codex_catalogs.remove(&id);
            self.cancel_external_profile_runs(&id);
        }
        self.settings.agent_editor.clear();
        self.settings.action_editor = Default::default();
        self.settings.config = config;
        if clear_secret_draft {
            self.settings.credential_secret_drafts.clear();
            self.settings.credential_header_secret_drafts.clear();
            self.settings.secret_draft.expose_secret_mut().clear();
        }
    }

    pub(in crate::features) fn restore_settings_draft(
        &mut self,
        config: AiSettings,
        model: String,
        base_url: String,
        secret: nyaterm_core::SecretString,
    ) {
        self.invalidate_provider_jobs();
        self.agent_management.invalidate();
        self.settings.credential_secret_drafts.clear();
        self.settings.credential_header_secret_drafts.clear();
        self.cancel_removed_provider_runs(&config);
        self.settings.agent_editor.clear();
        self.settings.action_editor = Default::default();
        self.settings.config = config;
        self.settings.model_draft = model;
        self.settings.base_url_draft = base_url;
        self.settings.secret_draft = secret;
    }

    pub(in crate::features) fn close_settings_editors(&mut self) {
        self.settings.agent_editor.clear();
        self.invalidate_provider_jobs();
        self.agent_management.invalidate();
        self.provider_view_mut().revealed_id = None;
        self.provider_view_mut().revealed_header_id = None;
        self.settings.action_editor = Default::default();
        self.settings.manual_model_edit_group = None;
    }

    pub(in crate::features) fn settings_manual_model_drafts(&self) -> &HashMap<String, String> {
        &self.settings.manual_model_drafts
    }

    pub(in crate::features) fn settings_credential_secret_drafts(
        &self,
    ) -> &HashMap<String, String> {
        &self.settings.credential_secret_drafts
    }

    pub(in crate::features) fn settings_credential_header_secret_drafts(
        &self,
    ) -> &HashMap<(String, String), nyaterm_core::SecretString> {
        &self.settings.credential_header_secret_drafts
    }

    pub(in crate::features) fn add_settings_credential_header(
        &mut self,
        credential_id: &str,
    ) -> Option<String> {
        use nyaterm_core::{MAX_AI_CUSTOM_HEADERS, new_custom_header};
        let credential = self
            .settings
            .config
            .provider_credentials
            .iter_mut()
            .find(|credential| credential.id == credential_id)?;
        if credential.extra_headers.len() >= MAX_AI_CUSTOM_HEADERS {
            return None;
        }
        let header = new_custom_header();
        let id = header.id.clone();
        credential.extra_headers.push(header);
        self.invalidate_provider_jobs();
        self.panel.status = "AI custom header added".to_string();
        Some(id)
    }

    pub(in crate::features) fn remove_settings_credential_header(
        &mut self,
        credential_id: &str,
        header_id: &str,
    ) -> bool {
        let Some(credential) = self
            .settings
            .config
            .provider_credentials
            .iter_mut()
            .find(|credential| credential.id == credential_id)
        else {
            return false;
        };
        let before = credential.extra_headers.len();
        credential
            .extra_headers
            .retain(|header| header.id != header_id);
        if credential.extra_headers.len() == before {
            return false;
        }
        self.settings
            .credential_header_secret_drafts
            .remove(&(credential_id.to_string(), header_id.to_string()));
        self.invalidate_provider_jobs();
        self.panel.status = "AI custom header removed".to_string();
        true
    }

    pub(in crate::features) fn accept_saved_settings(
        &mut self,
        saved: AiSettings,
        submitted: &AiSettings,
    ) {
        // A save may finish after an input edit that did not enqueue another save.
        if self.pending_settings() != *submitted {
            return;
        }
        self.cancel_removed_provider_runs(&saved);
        self.settings.config = saved;
        self.settings.credential_header_secret_drafts.clear();
    }

    pub(in crate::features) fn settings_header_errors(
        &self,
    ) -> HashMap<(String, String), nyaterm_core::ai::provider_settings::CustomHeaderError> {
        use nyaterm_core::ai::provider_settings::{CustomHeaderError, validate_custom_header};
        let mut errors = HashMap::new();
        for credential in self.pending_settings().provider_credentials {
            let mut names = HashSet::new();
            for header in credential.extra_headers {
                if header.name.trim_matches([' ', '\t']).is_empty()
                    && header.value.trim_matches([' ', '\t']).is_empty()
                {
                    continue;
                }
                let error = validate_custom_header(&header.name, header.value.expose_secret())
                    .err()
                    .or_else(|| {
                        (!names.insert(header.name.trim().to_ascii_lowercase()))
                            .then_some(CustomHeaderError::DuplicateName)
                    });
                if let Some(error) = error {
                    errors.insert((credential.id.clone(), header.id), error);
                }
            }
        }
        errors
    }

    pub(in crate::features) fn queue_settings_persistence(
        &mut self,
        snapshot: AiSettings,
    ) -> Option<(u64, AiSettings)> {
        self.settings.persistence_generation =
            self.settings.persistence_generation.saturating_add(1);
        self.settings.persistence_dirty = true;
        if self.settings.persistence_in_flight.is_some() {
            self.settings.persistence_pending = Some(snapshot);
            None
        } else {
            self.settings.persistence_in_flight = Some(self.settings.persistence_generation);
            Some((self.settings.persistence_generation, snapshot))
        }
    }

    pub(in crate::features) fn finish_settings_persistence(
        &mut self,
        generation: u64,
        succeeded: bool,
    ) -> AiSettingsPersistenceCompletion {
        if self.settings.persistence_in_flight != Some(generation) {
            return AiSettingsPersistenceCompletion {
                apply_result: false,
                report_result: false,
                next: None,
            };
        }
        self.settings.persistence_in_flight = None;
        let next = self.settings.persistence_pending.take().map(|snapshot| {
            let generation = self.settings.persistence_generation;
            self.settings.persistence_in_flight = Some(generation);
            (generation, snapshot)
        });
        let report_result = generation == self.settings.persistence_generation && next.is_none();
        let apply_result = succeeded && report_result;
        if apply_result {
            self.settings.persistence_dirty = false;
        }
        AiSettingsPersistenceCompletion {
            apply_result,
            report_result,
            next,
        }
    }

    pub(in crate::features) fn settings_persistence_is_dirty(&self) -> bool {
        self.settings.persistence_dirty
    }

    pub(in crate::features) fn toggle_settings_enabled(&mut self) {
        self.invalidate_provider_jobs();
        self.settings.config.enabled = !self.settings.config.enabled;
        self.panel.status = if self.settings.config.enabled {
            "AI enabled"
        } else {
            "AI disabled"
        }
        .to_string();
    }

    pub(in crate::features) fn set_settings_reasoning_effort(&mut self, effort: AiReasoningEffort) {
        self.settings.config.default_reasoning_effort = effort;
        self.panel.status = "AI reasoning effort updated".to_string();
    }

    pub(in crate::features) fn command_execution_mode(&self) -> Option<AgentCommandExecutionMode> {
        nyaterm_core::ai::external_agents::command_execution_mode(
            &self.settings.config,
            &self.chat_agent_kind(),
        )
    }

    pub(in crate::features) fn set_settings_command_mode(
        &mut self,
        mode: AgentCommandExecutionMode,
    ) -> bool {
        if self.chat_or_agent_is_running() || self.command_execution_mode().is_none() {
            return false;
        }
        let kind = self.chat_agent_kind();
        if let Some(id) = nyaterm_core::ai::external_agents::profile_id(&kind) {
            let Some(profile) = self
                .settings
                .config
                .external_agents
                .iter_mut()
                .flatten()
                .find(|profile| profile.id == id)
            else {
                return false;
            };
            profile.terminal_command_policy = Some(mode.clone());
        } else {
            self.settings.config.agent_command_execution_mode = mode.clone();
        }
        self.panel.status = match mode {
            AgentCommandExecutionMode::ConfirmEach => {
                rust_i18n::t!("ai.status.agentModeConfirmEach")
            }
            AgentCommandExecutionMode::Smart => rust_i18n::t!("ai.status.agentModeSmart"),
            AgentCommandExecutionMode::Auto => rust_i18n::t!("ai.status.agentModeAuto"),
        }
        .to_string();
        true
    }

    pub(in crate::features) fn toggle_settings_background_execution(&mut self) {
        self.invalidate_provider_jobs();
        self.settings.config.agent_background_execution_enabled =
            !self.settings.config.agent_background_execution_enabled;
        self.panel.status = if self.settings.config.agent_background_execution_enabled {
            "Agent background execution enabled"
        } else {
            "Agent background execution disabled"
        }
        .to_string();
    }

    pub(in crate::features) fn toggle_settings_redaction(&mut self) {
        self.settings.config.redaction_enabled = !self.settings.config.redaction_enabled;
        self.panel.status = "AI redaction updated".to_string();
    }

    pub(in crate::features) fn toggle_settings_allow_save_command(&mut self) {
        self.settings.config.allow_save_command = !self.settings.config.allow_save_command;
        self.panel.status = "AI command saving updated".to_string();
    }

    pub(in crate::features) fn toggle_settings_agent_auto_match_skills(&mut self) {
        self.settings.config.agent_auto_match_skills =
            !self.settings.config.agent_auto_match_skills;
        self.panel.status.clear();
    }

    pub(in crate::features) fn toggle_settings_record_history(&mut self) {
        self.settings.config.record_history = !self.settings.config.record_history;
        self.panel.status = "AI history recording updated".to_string();
    }

    pub(in crate::features) fn toggle_settings_terminal_error_detection(&mut self) -> bool {
        self.settings.config.terminal_error_detection_enabled =
            !self.settings.config.terminal_error_detection_enabled;
        if !self.settings.config.terminal_error_detection_enabled {
            self.panel.detected_error = None;
            self.panel.error_notice_at.clear();
        }
        self.panel.status = "AI terminal error detection updated".to_string();
        self.settings.config.terminal_error_detection_enabled
    }

    pub(in crate::features) fn set_settings_context_line_limit(&mut self, value: u32) {
        self.invalidate_provider_jobs();
        self.settings.config.context_line_limit = value.clamp(50, 500);
        self.panel.status = "AI context line limit updated".to_string();
    }

    pub(in crate::features) fn set_settings_timeout_ms(&mut self, value: u64) {
        self.invalidate_provider_jobs();
        self.settings.config.timeout_ms = value.clamp(5_000, 300_000);
        self.panel.status = "AI timeout updated".to_string();
    }

    pub(in crate::features) fn set_settings_agent_steps(&mut self, value: u16) {
        self.invalidate_provider_jobs();
        self.settings.config.max_agent_steps = Some(value.clamp(1, 50));
        self.panel.status = "AI Agent max steps updated".to_string();
    }

    pub(in crate::features) fn set_settings_agent_step_timeout_ms(&mut self, value: u64) {
        self.settings.config.agent_step_timeout_ms = Some(value.clamp(5_000, 120_000));
        self.panel.status = "AI Agent step timeout updated".to_string();
    }

    pub(in crate::features) fn set_settings_terminal_output_lines(&mut self, value: u16) {
        self.invalidate_provider_jobs();
        self.settings.config.terminal_output_lines = value.clamp(0, 100);
        self.panel.status = "AI terminal output lines updated".to_string();
    }

    pub(in crate::features) fn set_settings_file_size_mb(&mut self, value: u64) {
        // Historical MB names denote MiB; the persisted setting remains a byte count.
        let mb = 1024 * 1024;
        self.settings.config.max_ai_file_size_bytes = value.clamp(1, 256) * mb;
        self.panel.status = "AI file size limit updated".to_string();
    }

    pub(in crate::features) fn set_settings_smart_auto_execute_max_risk(
        &mut self,
        risk: RiskLevel,
    ) {
        self.settings.config.agent_smart_auto_execute_max_risk = risk;
        self.panel.status = "AI smart auto-execute risk updated".to_string();
    }

    pub(super) fn select_first_enabled_model(&mut self) {
        self.settings.config.default_model_id = self
            .settings
            .config
            .models
            .iter()
            .find(|model| model.enabled)
            .map(|model| model.id.clone());
        self.reconcile_selected_reasoning();
    }

    pub(super) fn default_model_is_enabled(&self) -> bool {
        self.settings
            .config
            .default_model_id
            .as_ref()
            .is_some_and(|id| {
                self.settings
                    .config
                    .models
                    .iter()
                    .any(|model| model.enabled && model.id == *id)
            })
    }

    pub(super) fn configured_default_model_is_disabled(&self) -> bool {
        self.settings.config.default_model_id.is_some() && !self.default_model_is_enabled()
    }

    pub(in crate::features) fn toggle_settings_model_enabled(&mut self, model_id: &str) {
        self.invalidate_provider_jobs();
        if let Some(model) = self
            .settings
            .config
            .models
            .iter_mut()
            .find(|model| model.id == model_id)
        {
            model.enabled = !model.enabled;
            self.panel.status = "AI model list updated".to_string();
        }
        if !self.default_model_is_enabled() {
            self.select_first_enabled_model();
        }
    }

    pub(in crate::features) fn set_settings_default_model(&mut self, model_id: &str) {
        self.invalidate_provider_jobs();
        if let Some(model) = self
            .settings
            .config
            .models
            .iter_mut()
            .find(|model| model.id == model_id)
        {
            model.enabled = true;
            self.settings.config.default_model_id = Some(model.id.clone());
            self.panel.status = "AI default model updated".to_string();
        }
        self.reconcile_selected_reasoning();
    }

    #[cfg(test)]
    pub(in crate::features) fn remove_settings_manual_model(
        &mut self,
        model_id: &str,
    ) -> AiSettingsMutation {
        let Some(model) = self
            .settings
            .config
            .models
            .iter()
            .find(|model| model.id == model_id)
            .cloned()
        else {
            return AiSettingsMutation::Ignored;
        };
        if model.source != AiModelSource::Manual {
            self.panel.status = "Only manual models can be deleted".to_string();
            return AiSettingsMutation::Notify;
        }
        self.settings
            .config
            .models
            .retain(|item| item.id != model_id);
        if self.settings.config.default_model_id.as_deref() == Some(model_id) {
            self.select_first_enabled_model();
        }
        self.panel.status = format!("Deleted manual model {}", model.name);
        AiSettingsMutation::Persist
    }

    pub(in crate::features) fn add_settings_manual_model(
        &mut self,
        credential_id: &str,
        name: &str,
    ) -> AiSettingsMutation {
        self.invalidate_provider_jobs();
        let name = name.trim().to_string();
        if name.is_empty() {
            self.panel.status = "Manual model name is required".to_string();
            return AiSettingsMutation::Notify;
        }
        let Some(credential) = self
            .settings
            .config
            .provider_credentials
            .iter()
            .find(|credential| credential.id == credential_id)
            .cloned()
        else {
            self.panel.status = "Credential not found".to_string();
            return AiSettingsMutation::Notify;
        };
        let builtin = is_builtin_ai_provider_id(&credential.id);
        let model_id = if builtin {
            ai_model_id_for_provider(&credential.provider_kind, &name)
        } else {
            ai_model_id_for_credential(&credential.id, &name)
        };
        if let Some(existing) = self
            .settings
            .config
            .models
            .iter_mut()
            .find(|model| model.id == model_id)
        {
            if existing.enabled {
                self.panel.status = format!("Model {name} is already enabled");
                return AiSettingsMutation::Notify;
            }
            existing.enabled = true;
            existing.name = name.clone();
            existing.provider_kind = Some(credential.provider_kind.clone());
            existing.credential_id = (!builtin).then(|| credential.id.clone());
            if !self.default_model_is_enabled() {
                self.settings.config.default_model_id = Some(model_id);
            }
            self.refresh_provider_model_order();
            self.panel.status = format!("Enabled model {name}");
            return AiSettingsMutation::Persist;
        }
        self.settings.config.models.insert(
            0,
            AiModelConfigItem {
                supported_reasoning_efforts: None,
                backend: Default::default(),
                id: model_id.clone(),
                name: name.clone(),
                provider_kind: Some(credential.provider_kind),
                credential_id: (!builtin).then_some(credential.id),
                enabled: true,
                source: AiModelSource::Manual,
                last_seen_at: None,
            },
        );
        if !self.default_model_is_enabled() {
            self.settings.config.default_model_id = Some(model_id);
        }
        self.panel.status = format!("Added manual model {name}");
        self.refresh_provider_model_order();
        AiSettingsMutation::Persist
    }

    pub(in crate::features) fn begin_settings_manual_model_edit(&mut self, group_key: &str) {
        self.settings.manual_model_edit_group = Some(group_key.to_string());
    }

    pub(in crate::features) fn cancel_settings_manual_model_edit(&mut self) -> FocusHandle {
        self.settings.manual_model_edit_group = None;
        self.settings.manual_model_focus.clone()
    }

    pub(in crate::features) fn settings_manual_model_submission(
        &self,
        group_key: &str,
    ) -> Option<(String, String)> {
        let credential_id = self
            .settings
            .config
            .provider_credentials
            .iter()
            .find(|credential| credential.id == group_key)?
            .id
            .clone();
        let draft = self
            .settings
            .manual_model_drafts
            .get(group_key)
            .cloned()
            .unwrap_or_default();
        Some((credential_id, draft))
    }

    pub(in crate::features) fn apply_settings_manual_model_input(
        &mut self,
        group_key: &str,
        text: String,
    ) -> bool {
        if !self
            .settings
            .config
            .provider_credentials
            .iter()
            .any(|credential| credential.id == group_key)
        {
            return false;
        }
        self.settings
            .manual_model_drafts
            .insert(group_key.to_string(), text);
        self.settings.manual_model_edit_group = Some(group_key.to_string());
        true
    }

    pub(in crate::features) fn settings_manual_model_draft(&self, group_key: &str) -> String {
        self.settings
            .manual_model_drafts
            .get(group_key)
            .cloned()
            .unwrap_or_default()
    }

    pub(in crate::features) fn clear_settings_manual_model_draft(&mut self, group_key: &str) {
        self.settings
            .manual_model_drafts
            .insert(group_key.to_string(), String::new());
    }

    pub(in crate::features) fn toggle_settings_credential_enabled(
        &mut self,
        credential_id: &str,
    ) -> AiSettingsMutation {
        self.invalidate_provider_jobs();
        let Some(index) = self
            .settings
            .config
            .provider_credentials
            .iter()
            .position(|credential| credential.id == credential_id)
        else {
            return AiSettingsMutation::Ignored;
        };
        let enabled = !self.settings.config.provider_credentials[index].enabled;
        let name = self.settings.config.provider_credentials[index]
            .name
            .clone();
        let provider_kind = self.settings.config.provider_credentials[index]
            .provider_kind
            .clone();
        self.settings.config.provider_credentials[index].enabled = enabled;
        if let Some(profile) = self
            .settings
            .config
            .provider_profiles
            .iter_mut()
            .find(|profile| profile.id == credential_id)
        {
            profile.enabled = enabled;
        }
        if is_builtin_ai_provider_id(credential_id) {
            if enabled {
                seed_builtin_ai_models_for_provider(&mut self.settings.config, &provider_kind);
            } else {
                self.settings.config.models.retain(|model| {
                    model.provider_kind.as_ref() != Some(&provider_kind)
                        || model.credential_id.is_some()
                });
                if self.configured_default_model_is_disabled() {
                    self.select_first_enabled_model();
                }
            }
        }
        self.panel.status = format!(
            "AI credential {name} {}",
            if enabled { "enabled" } else { "disabled" }
        );
        AiSettingsMutation::Persist
    }

    pub(in crate::features) fn apply_settings_credential_input(
        &mut self,
        rest: &str,
        text: String,
    ) -> bool {
        self.invalidate_provider_jobs();
        if let Some((credential_id, header_rest)) = split_header_input_rest(rest) {
            let handled =
                self.apply_settings_credential_header_input(credential_id, header_rest, text);
            if handled {
                self.panel.status = "AI credential edited".to_string();
            }
            return handled;
        }
        let Some((credential_id, field)) = rest.rsplit_once('.') else {
            return false;
        };
        match field {
            "api-key" => {
                self.settings
                    .credential_secret_drafts
                    .insert(credential_id.to_string(), text);
            }
            "name" | "base-url" => {
                let Some(credential) = self
                    .settings
                    .config
                    .provider_credentials
                    .iter_mut()
                    .find(|credential| credential.id == credential_id)
                else {
                    return false;
                };
                if field == "name" {
                    credential.name = text;
                } else {
                    credential.base_url = (!text.trim().is_empty()).then_some(text);
                }
            }
            _ => return false,
        }
        self.panel.status = "AI credential edited".to_string();
        true
    }

    fn apply_settings_credential_header_input(
        &mut self,
        credential_id: &str,
        header_rest: &str,
        text: String,
    ) -> bool {
        let Some((header_id, field)) = header_rest.rsplit_once('.') else {
            return false;
        };
        match field {
            "name" => {
                let Some(header) = self
                    .settings
                    .config
                    .provider_credentials
                    .iter_mut()
                    .find(|credential| credential.id == credential_id)
                    .and_then(|credential| {
                        credential
                            .extra_headers
                            .iter_mut()
                            .find(|header| header.id == header_id)
                    })
                else {
                    return false;
                };
                header.name = text;
            }
            "value" => {
                if !self
                    .settings
                    .config
                    .provider_credentials
                    .iter()
                    .any(|credential| {
                        credential.id == credential_id
                            && credential
                                .extra_headers
                                .iter()
                                .any(|header| header.id == header_id)
                    })
                {
                    return false;
                }
                self.settings.credential_header_secret_drafts.insert(
                    (credential_id.to_string(), header_id.to_string()),
                    text.into(),
                );
            }
            _ => return false,
        }
        true
    }

    #[cfg(test)]
    pub(in crate::features) fn commit_settings_credential_edits(&mut self, credential_id: &str) {
        let secret_draft = self
            .settings
            .credential_secret_drafts
            .get(credential_id)
            .cloned()
            .unwrap_or_default();
        if let Some(credential) = self
            .settings
            .config
            .provider_credentials
            .iter_mut()
            .find(|credential| credential.id == credential_id)
        {
            if !secret_draft.is_empty() {
                credential.api_key = Some(secret_draft.clone().into());
            }
            for header in &mut credential.extra_headers {
                if let Some(secret) = self
                    .settings
                    .credential_header_secret_drafts
                    .get(&(credential.id.clone(), header.id.clone()))
                {
                    header.value = secret.clone();
                }
            }
            let name = credential.name.clone();
            let base_url = credential.base_url.clone();
            let api_key = credential.api_key.clone();
            let enabled = credential.enabled;
            if let Some(profile) = self
                .settings
                .config
                .provider_profiles
                .iter_mut()
                .find(|profile| profile.id == credential_id)
            {
                profile.name = name;
                profile.base_url = base_url;
                if !secret_draft.is_empty() {
                    profile.api_key = Some(secret_draft.into());
                } else if api_key.is_some() {
                    // Preserve the stored masked/encrypted key through merge_masked.
                }
                profile.enabled = enabled;
            }
        }
        self.settings.credential_secret_drafts.remove(credential_id);
        if let Some(credential) = self
            .settings
            .config
            .provider_credentials
            .iter()
            .find(|credential| credential.id == credential_id)
        {
            for header in &credential.extra_headers {
                self.settings
                    .credential_header_secret_drafts
                    .remove(&(credential_id.to_string(), header.id.clone()));
            }
        }
        self.panel.status = "AI credential saved".to_string();
    }

    pub(in crate::features) fn remove_settings_credential(
        &mut self,
        credential_id: &str,
    ) -> AiSettingsMutation {
        self.invalidate_provider_jobs();
        if is_builtin_ai_provider_id(credential_id) {
            self.panel.status = "Built-in AI credentials cannot be deleted".to_string();
            return AiSettingsMutation::Notify;
        }
        let removed_header_ids: Vec<String> = self
            .settings
            .config
            .provider_credentials
            .iter()
            .find(|credential| credential.id == credential_id)
            .map(|credential| {
                credential
                    .extra_headers
                    .iter()
                    .map(|header| header.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        self.settings
            .config
            .provider_credentials
            .retain(|credential| credential.id != credential_id);
        self.settings
            .config
            .models
            .retain(|model| model.credential_id.as_deref() != Some(credential_id));
        if self.configured_default_model_is_disabled() {
            self.select_first_enabled_model();
        }
        self.settings.credential_secret_drafts.remove(credential_id);
        for header_id in removed_header_ids {
            self.settings
                .credential_header_secret_drafts
                .remove(&(credential_id.to_string(), header_id));
        }
        self.panel.status = "AI credential removed".to_string();
        AiSettingsMutation::Persist
    }

    #[cfg(test)]
    pub(in crate::features) fn settings_action_value(
        &self,
        kind: AiActionListKind,
        action_id: &str,
        field: AiActionEditorField,
    ) -> String {
        self.settings
            .action(kind, action_id)
            .map(|action| match field {
                AiActionEditorField::Name => action.name.clone(),
                AiActionEditorField::Prompt => action.prompt.clone(),
            })
            .unwrap_or_default()
    }

    pub(in crate::features) fn action_editor(&self) -> &AiActionEditorState {
        &self.settings.action_editor
    }

    pub(in crate::features) fn toggle_settings_action_editor(
        &mut self,
        kind: AiActionListKind,
        id: &str,
    ) {
        if self.settings.action(kind, id).is_some() {
            self.settings.action_editor.toggle(kind, id);
        }
    }

    pub(in crate::features) fn toggle_settings_action_enabled(
        &mut self,
        kind: AiActionListKind,
        action_id: &str,
    ) -> bool {
        let Some(action) = self.settings.action_mut(kind, action_id) else {
            return false;
        };
        action.enabled = !action.enabled;
        self.panel.status = "AI action toggled".to_string();
        true
    }

    pub(in crate::features) fn add_settings_action(&mut self, kind: AiActionListKind, id: String) {
        self.settings.actions_mut(kind).push(AiCustomActionConfig {
            id: id.clone(),
            name: "Custom AI action".to_string(),
            prompt: String::new(),
            enabled: true,
        });
        self.settings.action_editor.expand(kind, id);
        self.panel.status = "AI action added".to_string();
    }

    pub(in crate::features) fn remove_settings_action(
        &mut self,
        kind: AiActionListKind,
        action_id: &str,
    ) {
        self.settings
            .actions_mut(kind)
            .retain(|action| action.id != action_id);
        self.settings.action_editor.remove(kind, action_id);
        self.panel.status = "AI action removed".to_string();
    }

    pub(in crate::features) fn apply_settings_action_input(
        &mut self,
        kind: AiActionListKind,
        action_id: &str,
        field: AiActionEditorField,
        text: String,
    ) -> bool {
        let Some(action) = self.settings.action_mut(kind, action_id) else {
            return false;
        };
        match field {
            AiActionEditorField::Name => action.name = text,
            AiActionEditorField::Prompt => action.prompt = text,
        }
        true
    }

    pub(in crate::features) fn apply_settings_model_discoveries(
        &mut self,
        discoveries: Vec<AiModelDiscovery>,
    ) -> usize {
        let discoveries = merge_model_discoveries(discoveries);
        let last_seen_at = Some(now_rfc3339());
        for discovery in &discoveries {
            if let Some(model) = self
                .settings
                .config
                .models
                .iter_mut()
                .find(|model| model.id == discovery.id)
            {
                model.name = discovery.name.clone();
                model.provider_kind = discovery.provider_kind.clone();
                model.credential_id = discovery.credential_id.clone();
                model.source = discovery.source.clone();
                model.last_seen_at = last_seen_at.clone();
            } else {
                self.settings.config.models.push(AiModelConfigItem {
                    supported_reasoning_efforts: None,
                    backend: Default::default(),
                    id: discovery.id.clone(),
                    name: discovery.name.clone(),
                    provider_kind: discovery.provider_kind.clone(),
                    credential_id: discovery.credential_id.clone(),
                    enabled: false,
                    source: discovery.source.clone(),
                    last_seen_at: last_seen_at.clone(),
                });
            }
        }
        discoveries.len()
    }
}

impl AiSettingsState {
    fn actions(&self, kind: AiActionListKind) -> &[AiCustomActionConfig] {
        match kind {
            AiActionListKind::Terminal => &self.config.terminal_ai_actions,
            AiActionListKind::File => &self.config.file_ai_actions,
        }
    }

    fn actions_mut(&mut self, kind: AiActionListKind) -> &mut Vec<AiCustomActionConfig> {
        match kind {
            AiActionListKind::Terminal => &mut self.config.terminal_ai_actions,
            AiActionListKind::File => &mut self.config.file_ai_actions,
        }
    }

    fn action(&self, kind: AiActionListKind, action_id: &str) -> Option<&AiCustomActionConfig> {
        self.actions(kind)
            .iter()
            .find(|action| action.id == action_id)
    }

    fn action_mut(
        &mut self,
        kind: AiActionListKind,
        action_id: &str,
    ) -> Option<&mut AiCustomActionConfig> {
        self.actions_mut(kind)
            .iter_mut()
            .find(|action| action.id == action_id)
    }
}

fn non_empty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.trim().to_string())
}
impl AiFeatureState {
    pub(in crate::features) fn apply_settings_input(&mut self, field: AiInputField, text: String) {
        if matches!(
            field,
            AiInputField::CodexExecutable
                | AiInputField::CodexConfigDirectory
                | AiInputField::ClaudeExecutable
                | AiInputField::ClaudeConfigDirectory
        ) {
            self.agent_management.invalidate();
        }
        self.panel.focused_field = field;
        match field {
            AiInputField::Model => self.settings.model_draft = text,
            AiInputField::BaseUrl => self.settings.base_url_draft = text,
            AiInputField::ApiKey => self.settings.secret_draft = text.into(),
            AiInputField::RequestUserAgent => self.settings.config.request_user_agent = text,
            AiInputField::ProxyHost => self.settings.config.proxy.host = text,
            AiInputField::ProxyPort => self.settings.config.proxy.port = text.parse().unwrap_or(0),
            AiInputField::ProxyUsername => self.settings.config.proxy.username = non_empty(text),
            AiInputField::ProxyPassword => self.settings.config.proxy.password = Some(text.into()),
            AiInputField::ProxyBypass => self.settings.config.proxy.no_proxy = text,
            AiInputField::CodexExecutable => {
                self.settings.config.codex.executable_path = non_empty(text)
            }
            AiInputField::CodexDefaultModel => {
                self.settings.config.codex.default_model = non_empty(text)
            }
            AiInputField::CodexConfigDirectory => {
                self.settings.config.codex.config_directory = non_empty(text)
            }
            AiInputField::ClaudeExecutable => {
                self.settings.config.claude_code.executable_path = non_empty(text)
            }
            AiInputField::ClaudeDefaultModel => {
                self.settings.config.claude_code.default_model = non_empty(text)
            }
            AiInputField::ClaudeConfigDirectory => {
                self.settings.config.claude_code.config_directory = non_empty(text)
            }
            AiInputField::AgentCustomInstructions => {
                self.settings.config.agent_custom_instructions = text
            }
        }
        self.panel.status = "AI settings edited".to_string();
    }
}
