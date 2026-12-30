use super::{AiSkillsState, files};
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use gpui::Context;
use nyaterm_core::ai::{
    AiAgentKind,
    skills::{NoteReferences, SkillContext, invocation},
};
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;

impl AiSkillsState {
    pub(in crate::features::ai) fn invalidate_preparation(&mut self) {
        self.preparation = self.preparation.wrapping_add(1);
    }
}

impl NyaTermApp {
    pub(in crate::features::ai) fn auto_skills(&self) -> Option<SkillContext> {
        if !self.native_skills_enabled()
            || !self.ai.settings_config().agent_auto_match_skills
            || invocation(self.ai.chat_prompt_draft()).is_some()
        {
            return None;
        }
        let connection = self.skill_connection();
        let docs = self
            .ai
            .skills
            .catalog
            .iter()
            .filter(|d| d.available(connection.as_deref()))
            .cloned()
            .collect::<Vec<_>>();
        (!docs.is_empty()).then(|| SkillContext::Available(docs.into()))
    }

    pub(in crate::features::ai) fn prepare_ai_context(&mut self, cx: &mut Context<Self>) -> bool {
        let notes = self.ai.note_refs().to_vec();
        let auto = self.native_skills_enabled()
            && self.ai.settings_config().agent_auto_match_skills
            && invocation(self.ai.chat_prompt_draft()).is_none();
        if notes.is_empty() && !auto {
            return false;
        }
        if self.ai.chat_agent_kind() != AiAgentKind::Nyaterm {
            self.ai
                .reject_chat_start(t!("skills.nativeNotes").to_string(), true);
            self.defer_ai_panel_snapshot_flush(cx);
            return true;
        }
        let revision = self.ai.skills.preparation;
        let (scope, epoch) = self.ai.visible_scope_guard();
        let session = self.ai.chat_session_id().to_string();
        let mode = self.ai.chat_run_mode();
        let model = self.ai_selected_model_id();
        let targets = self.ai_effective_target_session_ids();
        let prompt = self.ai.chat_request_prompt();
        let attachments = self
            .ai
            .attachment_drafts()
            .iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>();
        let ids = notes.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
        let root = self.skill_dir();
        let limit = self.ai.settings_config().max_ai_file_size_bytes as usize;
        let store = self.store_blocking_client();
        let job = self.blocking_jobs.submit_task("ai-context", move |_| {
            let catalog =
                auto.then(|| files::scan(&root).map(|(docs, _)| docs).unwrap_or_default());
            let mut values = vec![];
            let mut remaining = limit.min(nyaterm_core::ai::attachments::MAX_TEXT_BYTES);
            for id in ids {
                let doc = store
                    .request_fn(StoreDomain::Notes, move |db| db.get_note(&id))
                    .map_err(|_| "skills.readFailed")?
                    .ok_or("skills.readFailed")?;
                remaining = remaining
                    .checked_sub(doc.title.len() + doc.markdown.len())
                    .ok_or("skills.tooLong")?;
                values.push((doc.title, doc.markdown));
            }
            NoteReferences::prepare(values, limit)
                .map(|refs| (catalog, refs))
                .ok_or("skills.tooLong")
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job)
                .await
                .unwrap_or(Err("skills.readFailed"));
            let _ = this.update(cx, |app, cx| {
                app.sync_ai_active_scope(cx);
                if app.ai.skills.preparation != revision
                    || app.ai.chat_session_id() != session
                    || scope.load(std::sync::atomic::Ordering::Acquire) != epoch
                    || app.ai.chat_run_mode() != mode
                    || app.ai.chat_agent_kind() != AiAgentKind::Nyaterm
                    || app.ai_selected_model_id() != model
                    || app.ai.chat_request_prompt() != prompt
                    || app.ai.note_refs() != notes
                    || app.ai_effective_target_session_ids() != targets
                    || !app
                        .ai
                        .attachment_drafts()
                        .iter()
                        .map(|a| &a.id)
                        .eq(attachments.iter())
                {
                    return;
                }
                match result {
                    Ok((catalog, refs)) => {
                        if let Some(docs) = catalog {
                            app.ai.skills.catalog = docs;
                            app.ai.skills.loaded = true;
                        }
                        app.start_prepared_ai_ask(Some(refs), cx);
                    }
                    Err(key) => {
                        app.ai.reject_chat_start(t!(key).to_string(), true);
                        app.defer_ai_panel_snapshot_flush(cx);
                    }
                }
            });
        })
        .detach();
        true
    }
}
