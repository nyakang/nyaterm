//! Agent drafts are separate from the profiles used by running sessions.
pub(in crate::features) mod status;

use std::collections::{BTreeMap, BTreeSet};

use nyaterm_core::AiSettings;
use nyaterm_core::ai::external_agents::{AgentEnvironmentVariable, ExternalAgentProfile, profiles};

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::features) struct AgentEditorView {
    pub advanced: BTreeSet<String>,
    pub expanded: BTreeSet<String>,
    pub installation_help: BTreeSet<String>,
    pub delete_pending: Option<String>,
    /// Translation keys only; validation must never echo an environment value.
    pub errors: BTreeMap<String, &'static str>,
    pub dirty: BTreeSet<String>,
}

#[derive(Default)]
pub(in crate::features) struct AgentSettingsEditor {
    generation: u64,
    profiles: Option<Vec<ExternalAgentProfile>>,
    invalid_args: BTreeSet<String>,
    deleted: BTreeSet<String>,
    view: AgentEditorView,
}

impl AgentSettingsEditor {
    pub fn view(&self) -> &AgentEditorView {
        &self.view
    }

    pub fn clear(&mut self) {
        let generation = self.generation.wrapping_add(1);
        *self = Self {
            generation,
            ..Self::default()
        };
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn expand_errors(&mut self) {
        self.view.expanded.extend(self.view.errors.keys().cloned());
    }

    pub fn present(&mut self, id: &str, action: &str) {
        match action {
            "expanded" => {
                if !self.view.expanded.remove(id) {
                    self.view.expanded.insert(id.into());
                }
            }
            "installation-help" => {
                self.view.expanded.insert(id.into());
                if !self.view.installation_help.remove(id) {
                    self.view.installation_help.insert(id.into());
                }
            }
            "advanced" => {
                if !self.view.advanced.remove(id) {
                    self.view.advanced.insert(id.into());
                }
            }
            "request-delete" => {
                self.view.expanded.insert(id.into());
                self.view.delete_pending = Some(id.into());
            }
            "cancel-delete" => self.view.delete_pending = None,
            _ => {}
        }
    }

    // Form fields never consume the permissions merged at save time.
    pub(super) fn form_profiles<'a>(
        &'a self,
        settings: &'a AiSettings,
    ) -> &'a [ExternalAgentProfile] {
        self.profiles
            .as_deref()
            .unwrap_or_else(|| profiles(settings))
    }

    pub fn project(&self, settings: &mut AiSettings) {
        if let Some(profiles) = &self.profiles {
            // A toolbar change can land while an unrelated profile draft is open.
            // Keep it only for the same saved launch configuration.
            let mut projected = profiles.clone();
            for profile in &mut projected {
                if let Some(saved) = settings
                    .external_agents
                    .iter()
                    .flatten()
                    .find(|saved| saved.id == profile.id && saved.revision == profile.revision)
                {
                    profile.copy_permissions_from(saved);
                }
            }
            settings.external_agents = Some(projected);
            if let Some(id) =
                nyaterm_core::ai::external_agents::profile_id(&settings.default_agent_kind)
                && self.deleted.contains(id)
            {
                settings.default_agent_kind = nyaterm_core::AiAgentKind::Nyaterm;
            }
        }
    }

    pub fn edit(
        &mut self,
        settings: &AiSettings,
        id: &str,
        action: &str,
        value: String,
    ) -> Result<bool, &'static str> {
        let normalized = settings.external_agents.is_none().then(|| {
            let mut normalized = settings.clone();
            nyaterm_core::ai::external_agents::migrate_profiles(&mut normalized);
            normalized
        });
        let original_profiles = profiles(normalized.as_ref().unwrap_or(settings));
        let profiles = self
            .profiles
            .get_or_insert_with(|| original_profiles.to_vec());
        if action == "add" {
            let profile = ExternalAgentProfile::new(nyaterm_core::uuid(), &value);
            self.view.expanded.insert(profile.id.clone());
            profiles.push(profile);
        } else {
            let Some(index) = profiles.iter().position(|profile| profile.id == id) else {
                return Ok(false);
            };
            match action {
                "delete" => {
                    self.deleted.insert(id.into());
                    profiles.remove(index);
                    self.invalid_args.remove(id);
                    self.view.advanced.remove(id);
                    self.view.expanded.remove(id);
                    self.view.installation_help.remove(id);
                    self.view.delete_pending = None;
                }
                "copy" => {
                    let mut profile = profiles[index].clone();
                    profile.id = nyaterm_core::uuid();
                    profile.reset_permissions();
                    profile.name = format!("{} ({})", profile.name, nyaterm_i18n::t!("ai.copy"));
                    profile.enabled = false;
                    for variable in &mut profile.environment {
                        variable.value = Default::default();
                    }
                    self.view.expanded.insert(profile.id.clone());
                    profiles.push(profile);
                }
                _ => {
                    let mut profile = profiles[index].clone();
                    let optional = || (!value.trim().is_empty()).then(|| value.clone());
                    match action {
                        "name" => profile.name = value,
                        "executable" => profile.executable = value,
                        "strategy" => {
                            if profile.strategy.0 != value {
                                let defaults =
                                    ExternalAgentProfile::new(profile.id.clone(), &value);
                                profile.strategy = defaults.strategy;
                                profile.executable = defaults.executable;
                                profile.args = defaults.args;
                                profile.config_directory = None;
                                profile.default_model = None;
                                profile.legacy_engine_path = None;
                                profile.enabled = false;
                                self.invalid_args.remove(id);
                            }
                        }
                        "args" => match serde_json::from_str::<Vec<String>>(&value) {
                            Ok(args) => {
                                profile.args = args;
                                self.invalid_args.remove(id);
                            }
                            Err(_) => {
                                self.invalid_args.insert(id.into());
                            }
                        },
                        "cwd" => profile.working_directory = optional(),
                        "config" => profile.config_directory = optional(),
                        "model" => profile.default_model = optional(),
                        "enabled" => {
                            profile.enabled = !profile.enabled && profile.strategy.supported()
                        }
                        "persistent" => profile.persistent = !profile.persistent,
                        "add-env" => {
                            let name = (1..)
                                .map(|i| format!("VARIABLE_{i}"))
                                .find(|name| {
                                    !profile
                                        .environment
                                        .iter()
                                        .any(|env| env.name.eq_ignore_ascii_case(name))
                                })
                                .unwrap();
                            profile.environment.push(AgentEnvironmentVariable {
                                id: nyaterm_core::uuid(),
                                name,
                                value: Default::default(),
                            });
                            self.view.advanced.insert(id.into());
                        }
                        field => {
                            let Some((row, field)) = field
                                .strip_prefix("env.")
                                .and_then(|rest| rest.rsplit_once('.'))
                            else {
                                return Ok(false);
                            };
                            if field == "delete" {
                                profile.environment.retain(|env| env.id != row);
                            } else if let Some(env) =
                                profile.environment.iter_mut().find(|env| env.id == row)
                            {
                                match field {
                                    "name" => env.name = value,
                                    "value" => env.value = value.into(),
                                    _ => return Ok(false),
                                }
                            }
                        }
                    }
                    if let Some(original) = original_profiles.iter().find(|old| old.id == id) {
                        // A draft receives one revision, regardless of how many keystrokes it took.
                        let mut comparable = profile.clone();
                        comparable.name.clone_from(&original.name);
                        comparable.enabled = original.enabled;
                        comparable.default_model.clone_from(&original.default_model);
                        comparable.copy_permissions_from(original);
                        comparable.revision = original.revision;
                        profile.revision = if comparable == *original {
                            original.revision
                        } else {
                            profile.reset_permissions();
                            original
                                .revision
                                .checked_add(1)
                                .ok_or("Agent revision exhausted")?
                        };
                    }
                    profiles[index] = profile;
                }
            }
        }
        self.generation = self.generation.wrapping_add(1);
        self.view.errors.clear();
        self.view.dirty.clear();
        for profile in profiles.iter() {
            if let Some(key) =
                profile_validation_error(profile, self.invalid_args.contains(&profile.id))
            {
                self.view.errors.insert(profile.id.clone(), key);
            }
            if self.invalid_args.contains(&profile.id) || !original_profiles.contains(profile) {
                self.view.dirty.insert(profile.id.clone());
            }
        }
        Ok(true)
    }
}

fn profile_validation_error(
    profile: &ExternalAgentProfile,
    invalid_args: bool,
) -> Option<&'static str> {
    if profile.name.trim().is_empty() {
        return Some("ai.acp.nameRequired");
    }
    if invalid_args {
        return Some("ai.acp.argsInvalid");
    }
    if profile.validate().is_err() {
        return Some("ai.acp.invalidProfile");
    }
    for directory in [&profile.working_directory, &profile.config_directory]
        .into_iter()
        .flatten()
    {
        if directory.contains('\0') || !std::path::Path::new(directory).is_absolute() {
            return Some("ai.acp.absoluteDirectory");
        }
    }
    None
}

pub(in crate::features) fn execution_unavailable_key(
    profile: &ExternalAgentProfile,
) -> Option<&'static str> {
    use nyaterm_agent_client::acp::{AgentError, policy};
    match policy::admit_execution(profile) {
        Err(AgentError::UnsupportedPlatform) => Some("ai.acp.platformUnavailable"),
        Err(AgentError::UnsupportedStrategy) => Some("ai.acp.strategyUnavailable"),
        Err(_) => Some("ai.acp.detectionOnly"),
        Ok(()) if !profile.strategy.manages_local_tools() && !profile.args.is_empty() => {
            Some("ai.acp.argsUnsupported")
        }
        Ok(()) => None,
    }
}

pub(in crate::features) fn default_selectable(profile: &ExternalAgentProfile) -> bool {
    profile.enabled
        && execution_unavailable_key(profile).is_none()
        && !profile.executable.trim().is_empty()
        && profile_validation_error(profile, false).is_none()
}

#[cfg(test)]
mod tests {
    use crate::features::ai::agent_settings::{AgentSettingsEditor, default_selectable};
    use nyaterm_core::AiSettings;
    use nyaterm_core::ai::external_agents::{AgentEnvironmentVariable, ExternalAgentProfile};

    fn settings() -> AiSettings {
        let mut profile = ExternalAgentProfile::new("agent".into(), "claude");
        profile
            .extra
            .insert("futureField".into(), serde_json::json!({"version": 2}));
        profile.environment.push(AgentEnvironmentVariable {
            id: "row".into(),
            name: "API_KEY".into(),
            value: "test-secret".into(),
        });
        AiSettings {
            external_agents: Some(vec![profile]),
            ..Default::default()
        }
    }

    #[test]
    fn generic_profiles_are_runnable_with_arguments_and_strategy_changes_reset_launch_defaults() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        editor.edit(&original, "agent", "args", "[".into()).unwrap();
        editor
            .edit(&original, "agent", "strategy", "gemini".into())
            .unwrap();
        assert!(editor.view().errors.is_empty());
        editor
            .edit(&original, "agent", "enabled", String::new())
            .unwrap();
        let mut draft = original.clone();
        editor.project(&mut draft);
        let profile = &draft.external_agents.as_ref().unwrap()[0];
        assert_eq!(profile.executable, "gemini");
        assert_eq!(profile.args, ["--acp"]);
        assert!(profile.config_directory.is_none());
        assert_eq!(profile.revision, 1);
        assert!(default_selectable(profile));
        assert_eq!(
            profile.environment,
            original.external_agents.as_ref().unwrap()[0].environment
        );
        for (strategy, executable) in [("antigravity", "agy"), ("opencode", "opencode")] {
            editor
                .edit(&original, "agent", "strategy", strategy.into())
                .unwrap();
            editor.project(&mut draft);
            let profile = &draft.external_agents.as_ref().unwrap()[0];
            assert_eq!(profile.executable, executable);
            assert_eq!(profile.args, ["acp"]);
            assert!(!profile.enabled);
            editor
                .edit(&original, "agent", "enabled", String::new())
                .unwrap();
            editor.project(&mut draft);
            assert!(default_selectable(
                &draft.external_agents.as_ref().unwrap()[0]
            ));
        }
        assert_eq!(
            original.external_agents.as_ref().unwrap()[0].executable,
            "claude-agent-acp"
        );
    }

    #[test]
    fn collapsing_preserves_drafts_and_new_copies_expand_without_copying_secrets() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        assert!(editor.view().expanded.is_empty());
        editor.present("agent", "expanded");
        editor
            .edit(&original, "agent", "name", "Edited".into())
            .unwrap();
        let generation = editor.generation();
        editor.present("agent", "expanded");
        assert!(editor.view().expanded.is_empty());
        assert_eq!(editor.generation(), generation);
        let mut pending = original.clone();
        editor.project(&mut pending);
        assert_eq!(pending.external_agents.as_ref().unwrap()[0].name, "Edited");
        editor
            .edit(&original, "agent", "copy", String::new())
            .unwrap();
        editor.project(&mut pending);
        let copy = pending.external_agents.as_ref().unwrap().last().unwrap();
        assert!(editor.view().expanded.contains(&copy.id));
        assert!(!copy.enabled);
        assert!(copy.environment[0].value.is_empty());
        editor.edit(&original, "", "add", "codex".into()).unwrap();
        editor.project(&mut pending);
        assert!(
            editor
                .view()
                .expanded
                .contains(&pending.external_agents.as_ref().unwrap().last().unwrap().id)
        );
        editor.clear();
        assert!(editor.view().expanded.is_empty());
        assert_ne!(editor.generation(), generation);
    }

    #[test]
    fn validation_reveals_invalid_profiles_without_erasing_their_drafts() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        editor
            .edit(&original, "agent", "name", String::new())
            .unwrap();
        assert!(editor.view().expanded.is_empty());
        editor.expand_errors();
        assert!(editor.view().expanded.contains("agent"));
        let mut pending = original.clone();
        editor.project(&mut pending);
        assert!(pending.external_agents.unwrap()[0].name.is_empty());
    }

    #[test]
    fn form_profiles_borrow_the_applied_or_edited_rows() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        let saved = original.external_agents.as_deref().unwrap();
        assert!(std::ptr::eq(editor.form_profiles(&original), saved));
        editor
            .edit(&original, "agent", "executable", "edited".into())
            .unwrap();
        let rows = editor.form_profiles(&original);
        assert_eq!(rows[0].executable, "edited");
        assert!(!std::ptr::eq(rows, saved));
        assert!(std::ptr::eq(rows, editor.form_profiles(&original)));
        editor.clear();
        assert!(std::ptr::eq(editor.form_profiles(&original), saved));
    }

    #[test]
    fn typing_and_cancel_leave_applied_profiles_and_future_fields_intact() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        editor
            .edit(&original, "agent", "executable", "edited".into())
            .unwrap();
        editor
            .edit(&original, "agent", "executable", "edited-adapter".into())
            .unwrap();
        let mut pending = original.clone();
        editor.project(&mut pending);
        let profile = &pending.external_agents.as_ref().unwrap()[0];
        assert_eq!(profile.revision, 1);
        assert_eq!(profile.executable, "edited-adapter");
        assert_eq!(
            profile.extra,
            original.external_agents.as_ref().unwrap()[0].extra
        );
        assert_eq!(
            original.external_agents.as_ref().unwrap()[0].executable,
            "claude-agent-acp"
        );
        let serialized = serde_json::to_value(&pending).unwrap();
        let restored: AiSettings = serde_json::from_value(serialized).unwrap();
        assert_eq!(restored.external_agents, pending.external_agents);
        editor.clear();
        let mut cancelled = original.clone();
        editor.project(&mut cancelled);
        assert_eq!(cancelled, original);
    }

    #[test]
    fn incomplete_json_and_empty_names_block_apply_until_repaired() {
        let original = settings();
        let mut editor = AgentSettingsEditor::default();
        editor.edit(&original, "agent", "args", "[".into()).unwrap();
        assert_eq!(editor.view().errors["agent"], "ai.acp.argsInvalid");
        assert!(editor.view().dirty.contains("agent"));
        editor
            .edit(&original, "agent", "args", "[]".into())
            .unwrap();
        assert!(editor.view().errors.is_empty());
        assert!(editor.view().dirty.is_empty());
        editor
            .edit(&original, "agent", "name", String::new())
            .unwrap();
        assert_eq!(editor.view().errors["agent"], "ai.acp.nameRequired");
        editor
            .edit(&original, "agent", "name", "Renamed".into())
            .unwrap();
        assert!(editor.view().errors.is_empty());
    }

    #[test]
    fn duplicate_clears_secrets_and_delete_can_be_cancelled_with_the_settings_draft() {
        let mut original = settings();
        original.default_agent_kind = nyaterm_core::AiAgentKind::Acp("agent".into());
        let mut editor = AgentSettingsEditor::default();
        editor
            .edit(&original, "agent", "copy", String::new())
            .unwrap();
        editor
            .edit(&original, "agent", "delete", String::new())
            .unwrap();
        let mut pending = original.clone();
        editor.project(&mut pending);
        assert_eq!(
            pending.default_agent_kind,
            nyaterm_core::AiAgentKind::Nyaterm
        );
        let copy = &pending.external_agents.as_ref().unwrap()[0];
        assert_ne!(copy.id, "agent");
        assert!(!copy.enabled);
        assert!(copy.environment[0].value.is_empty());
        assert_eq!(
            copy.extra,
            original.external_agents.as_ref().unwrap()[0].extra
        );
        editor.clear();
        let mut cancelled = original.clone();
        editor.project(&mut cancelled);
        assert_eq!(cancelled, original);
    }

    #[test]
    fn disabled_unsupported_and_argument_bearing_agents_cannot_be_defaults() {
        let mut profile = ExternalAgentProfile::new("agent".into(), "claude");
        assert!(!default_selectable(&profile));
        profile.enabled = true;
        assert_eq!(default_selectable(&profile), cfg!(windows));
        profile.args.push("--extra".into());
        assert!(!default_selectable(&profile));
        profile.args.clear();
        profile.strategy.0 = "codex".into();
        assert_eq!(
            default_selectable(&profile),
            cfg!(any(windows, target_os = "linux"))
        );
        profile.strategy.0 = "future".into();
        assert!(!default_selectable(&profile));
    }
}
