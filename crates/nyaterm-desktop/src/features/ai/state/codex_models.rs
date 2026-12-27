use super::AiFeatureState;
use nyaterm_agent_client::acp::CodexCatalog;
use nyaterm_core::ai::external_agents::{CodexSelection, ExternalAgentProfile, resolve_profile};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct CatalogEntry {
    catalog: Option<Arc<CodexCatalog>>,
    pending: Option<Arc<AtomicBool>>,
    failed: bool,
}

impl Drop for CatalogEntry {
    fn drop(&mut self) {
        if let Some(cancel) = &self.pending {
            cancel.store(true, Ordering::Release);
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::features::ai) struct CodexTarget {
    session_id: String,
    profile_id: String,
    revision: u64,
}

#[derive(Clone)]
pub(in crate::features::ai) struct CodexControls {
    pub target: CodexTarget,
    pub catalog: Option<Arc<CodexCatalog>>,
    pub loading: bool,
    pub failed: bool,
    pub selection: CodexSelection,
    pub default_model: Option<String>,
}

impl CodexControls {
    pub fn model_id(&self) -> Option<&str> {
        self.selection
            .model
            .as_deref()
            .or(self.default_model.as_deref())
    }

    pub fn efforts(&self) -> &[String] {
        self.model_id()
            .and_then(|id| self.catalog.as_ref()?.model(id))
            .map_or(&[], |m| m.efforts.as_slice())
    }
}

impl AiFeatureState {
    fn codex_profile(&self) -> Option<&ExternalAgentProfile> {
        resolve_profile(&self.settings.config, &self.chat_agent_kind())
            .filter(|profile| profile.enabled && profile.strategy.0 == "codex")
    }

    pub(in crate::features::ai) fn codex_selection(&self) -> Option<CodexSelection> {
        let profile = self.codex_profile()?;
        Some(
            self.chat
                .codex_choices
                .get(&profile.id)
                .cloned()
                .unwrap_or_default(),
        )
    }

    pub(in crate::features::ai) fn codex_controls(&self) -> Option<CodexControls> {
        let profile = self.codex_profile()?;
        let entry = self.codex_catalogs.get(&profile.id);
        let catalog = entry.and_then(|e| e.catalog.clone());
        let default_model = profile
            .default_model
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| catalog.as_ref()?.default_model.clone());
        Some(CodexControls {
            target: CodexTarget {
                session_id: self.chat.session_id.clone(),
                profile_id: profile.id.clone(),
                revision: profile.revision,
            },
            selection: self.codex_selection()?,
            catalog,
            default_model,
            loading: entry.is_some_and(|e| e.pending.is_some()),
            failed: entry.is_some_and(|e| e.failed),
        })
    }

    pub(in crate::features::ai) fn begin_codex_catalog(
        &mut self,
        refresh: bool,
    ) -> Option<(ExternalAgentProfile, Arc<AtomicBool>)> {
        let profile = self.codex_profile()?;
        if self
            .codex_catalogs
            .get(&profile.id)
            .is_some_and(|e| !refresh || e.pending.is_some())
        {
            return None;
        }
        let profile = profile.clone();
        let entry = self.codex_catalogs.entry(profile.id.clone()).or_default();
        let cancel = Arc::new(AtomicBool::new(false));
        entry.pending = Some(cancel.clone());
        entry.failed = false;
        Some((profile, cancel))
    }

    pub(in crate::features::ai) fn finish_codex_catalog(
        &mut self,
        id: &str,
        ticket: &Arc<AtomicBool>,
        result: Option<CodexCatalog>,
    ) -> bool {
        let Some(entry) = self.codex_catalogs.get_mut(id) else {
            return false;
        };
        if !entry
            .pending
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, ticket))
        {
            return false;
        }
        entry.pending = None;
        if let Some(catalog) = result.filter(|c| !c.models.is_empty()) {
            entry.catalog = Some(Arc::new(catalog));
        } else {
            // Keep the last working choices if a manual refresh failed.
            entry.failed = true;
        }
        true
    }

    pub(in crate::features::ai) fn choose_codex_model(
        &mut self,
        target: &CodexTarget,
        model: Option<String>,
    ) {
        let Some(controls) = self.codex_controls() else {
            return;
        };
        if &controls.target != target
            || self.chat_or_agent_is_running()
            || model.as_ref().is_some_and(|id| {
                !controls
                    .catalog
                    .as_ref()
                    .is_some_and(|c| c.model(id).is_some())
            })
        {
            return;
        }
        let mut next = controls;
        next.selection.model = model;
        if next
            .selection
            .effort
            .as_ref()
            .is_some_and(|effort| !next.efforts().contains(effort))
        {
            next.selection.effort = None;
        }
        self.chat
            .codex_choices
            .insert(target.profile_id.clone(), next.selection);
    }

    pub(in crate::features::ai) fn choose_codex_effort(
        &mut self,
        target: &CodexTarget,
        effort: Option<String>,
    ) {
        let Some(controls) = self.codex_controls() else {
            return;
        };
        if &controls.target != target
            || self.chat_or_agent_is_running()
            || effort
                .as_ref()
                .is_some_and(|level| !controls.efforts().contains(level))
        {
            return;
        }
        self.chat
            .codex_choices
            .entry(target.profile_id.clone())
            .or_default()
            .effort = effort;
    }
}
