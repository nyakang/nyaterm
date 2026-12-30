use gpui::Context;
use nyaterm_core::automation::trigger_matcher::TriggerMatcherSpec;
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_core::terminal_macro::trigger::TriggerDocument;
use nyaterm_store::{StoreDomain, store_mutation};

use crate::features::NyaTermApp;
use crate::features::commands::terminal_triggers::SessionTriggerSummary;
use crate::models::SessionLaunchConfig;

impl NyaTermApp {
    pub(super) fn session_supports_terminal_triggers(&self, session_id: &str) -> bool {
        self.session.metadata(session_id).is_some_and(|metadata| {
            metadata.ssh_runtime_mode() != Some(SshRuntimeMode::Sftp)
                && matches!(
                    metadata.launch_config,
                    SessionLaunchConfig::Local(_)
                        | SessionLaunchConfig::Ssh(_)
                        | SessionLaunchConfig::Et(_)
                        | SessionLaunchConfig::Mosh(_)
                        | SessionLaunchConfig::Telnet(_)
                        | SessionLaunchConfig::Serial(_)
                        | SessionLaunchConfig::AdbShell(_)
                )
        })
    }

    pub(super) fn matching_trigger_documents_for_session(
        &self,
        session_id: &str,
    ) -> Vec<(String, TriggerDocument)> {
        if !self.session_supports_terminal_triggers(session_id) {
            return Vec::new();
        }
        let connection_id = self
            .session
            .metadata(session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref());
        let one_shot_fired = self
            .commands
            .triggers
            .sessions
            .get(session_id)
            .map(|state| &state.one_shot_fired);

        let mut matched = Vec::new();
        for document in &self.commands.macros.catalog.macros {
            let Ok(trigger) = document.trigger_document() else {
                continue;
            };
            if !trigger.enabled || trigger.validate().is_err() {
                continue;
            }
            if !trigger.scope.matches_connection(connection_id) {
                continue;
            }
            if trigger.one_shot && one_shot_fired.is_some_and(|fired| fired.contains(&document.id))
            {
                continue;
            }
            matched.push((document.id.clone(), trigger));
        }
        matched
    }

    pub(in crate::features) fn session_triggers_summary(
        &self,
        session_id: &str,
    ) -> SessionTriggerSummary {
        let active_rules = self
            .matching_trigger_documents_for_session(session_id)
            .len();
        let muted = self.commands.triggers.muted_sessions.contains(session_id);
        let tripped = self
            .commands
            .triggers
            .tripped_sessions
            .contains_key(session_id);
        SessionTriggerSummary {
            active_rules,
            muted,
            tripped,
        }
    }

    pub(in crate::features) fn reconcile_terminal_triggers(&mut self) {
        let session_ids: Vec<String> = self.session.session_order().to_vec();
        for session_id in session_ids {
            self.reconcile_session_triggers(&session_id);
        }
    }

    pub(in crate::features) fn reconcile_session_triggers(&mut self, session_id: &str) {
        if !self.session.has_session(session_id)
            || !self.session_supports_terminal_triggers(session_id)
        {
            self.terminal.clear_session_triggers(session_id.to_owned());
            return;
        }
        let muted = self.commands.triggers.muted_sessions.contains(session_id);
        let tripped = self
            .commands
            .triggers
            .tripped_sessions
            .contains_key(session_id);
        let specs = if muted || tripped {
            Vec::new()
        } else {
            self.matching_trigger_documents_for_session(session_id)
                .into_iter()
                .map(|(rule_id, trigger)| TriggerMatcherSpec {
                    rule_id,
                    match_mode: trigger.match_mode,
                    pattern: trigger.pattern,
                    case_sensitive: trigger.case_sensitive,
                    ignore_alternate_screen: trigger.ignore_alternate_screen,
                })
                .collect()
        };
        let generation = self.commands.triggers.next_generation();
        let state = self
            .commands
            .triggers
            .sessions
            .entry(session_id.to_owned())
            .or_default();
        state.generation = generation;
        self.terminal
            .set_session_triggers(session_id.to_owned(), generation, specs);
    }

    pub(in crate::features) fn cleanup_trigger_session(&mut self, session_id: &str) {
        self.commands.triggers.remove_session(session_id);
        self.terminal.clear_session_triggers(session_id.to_owned());
    }

    pub(in crate::features) fn rekey_trigger_session(&mut self, old_id: &str, new_id: &str) {
        self.commands.triggers.rekey_session(old_id, new_id);
        self.reconcile_session_triggers(new_id);
    }

    pub(in crate::features) fn toggle_session_triggers_muted(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .commands
            .triggers
            .tripped_sessions
            .remove(session_id)
            .is_some()
        {
            if let Some(state) = self.commands.triggers.sessions.get_mut(session_id) {
                state.recent_fires.clear();
            }
            self.commands.triggers.muted_sessions.remove(session_id);
        } else if !self.commands.triggers.muted_sessions.remove(session_id) {
            self.commands
                .triggers
                .muted_sessions
                .insert(session_id.to_owned());
        }
        self.reconcile_session_triggers(session_id);
        cx.notify();
    }

    pub(in crate::features) fn reset_session_triggers_trip(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.commands.triggers.tripped_sessions.remove(session_id);
        self.commands.triggers.muted_sessions.remove(session_id);
        if let Some(state) = self.commands.triggers.sessions.get_mut(session_id) {
            state.recent_fires.clear();
        }
        self.reconcile_session_triggers(session_id);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_trigger_enabled(
        &mut self,
        document: TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        if self.commands.macros.busy {
            return;
        }
        let Ok(mut trigger) = document.trigger_document() else {
            return;
        };
        trigger.enabled = !trigger.enabled;
        let expected = document.clone();
        let mut updated = document;
        if updated.set_trigger_document(trigger).is_err() {
            return;
        }
        let submitted = updated.clone();
        self.commands.macros.busy = true;
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro(updated, Some(&expected))
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                match event.outcome {
                    Ok(catalog) => {
                        this.replace_terminal_macro_catalog(catalog);
                        if let Some(editor) = &mut this.commands.triggers.editor
                            && editor.document.id == submitted.id
                        {
                            editor.expected = Some(submitted.clone());
                            editor.baseline = submitted.clone();
                            if let Ok(doc) = submitted.trigger_document() {
                                editor.draft.enabled = doc.enabled;
                                editor.sync_document_from_draft();
                            }
                        }
                    }
                    Err(_) => {
                        this.commands.triggers.status =
                            nyaterm_i18n::t!("macro.saveFailed").into_owned();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
}
