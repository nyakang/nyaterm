mod context;
mod files;
mod generate;
mod output;
mod view;

use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use gpui::{Context, PathPromptOptions};
use nyaterm_core::ai::{
    AiAgentKind, AiMode,
    skills::{Skill, SkillContext, invocation},
};
use nyaterm_i18n::t;
use std::path::PathBuf;

#[derive(Default)]
pub(in crate::features) struct AiSkillsState {
    catalog: Vec<Skill>,
    loaded: bool,
    busy: bool,
    pub(super) index: usize,
    hidden: bool,
    dialog: Option<Manager>,
    revision: u64,
    preparation: u64,
}

#[derive(Clone, Copy)]
pub(super) enum Extraction {
    Note,
    Skill,
}

#[derive(Default)]
struct Manager {
    from_chat: bool,
    query: String,
    editing: Option<Editor>,
    status: String,
    delete: Option<String>,
    generation: Option<crate::ai_runtime::AiTask>,
    saved_note: Option<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Review {
    #[default]
    Edit,
    Diff,
    Preview,
}

#[derive(Clone)]
enum Destination {
    New(Option<String>),
    Append(nyaterm_core::NoteSummary),
}

struct Editor {
    note: Option<Destination>,
    review: Review,
    diff: Option<nyaterm_ai_gpui::knowledge::SkillDiff>,
    diff_task: Option<gpui::Task<()>>,
    before: Option<Skill>,
    draft: Skill,
    dirty: bool,
    discard: bool,
    source: Option<generate::Source>,
}

enum Operation {
    Refresh,
    Change(Option<Box<Skill>>, Option<Box<Skill>>),
    Import(PathBuf),
    Export(Box<Skill>, PathBuf),
}
enum ResultData {
    Catalog(Vec<Skill>, bool),
    Imported(Box<Skill>),
    Exported,
}
impl NyaTermApp {
    fn skill_dir(&self) -> PathBuf {
        self.runtime.config_dir().join("skills")
    }

    fn skill_job(&mut self, op: Operation, cx: &mut Context<Self>) {
        if self.ai.skills.busy {
            return;
        }
        self.ai.skills.busy = true;
        let root = self.skill_dir();
        let changed = matches!(op, Operation::Change(..));
        let revision = self.ai.skills.revision;
        let job = self.blocking_jobs.submit_task("ai-skills", move |_| {
            match op {
                Operation::Refresh => {}
                Operation::Change(before, after) => {
                    files::change(&root, before.as_deref(), after.as_deref())?
                }
                Operation::Import(path) => {
                    return files::read(&path).map(Box::new).map(ResultData::Imported);
                }
                Operation::Export(doc, path) => {
                    return files::export(&path, &doc).map(|_| ResultData::Exported);
                }
            }
            files::scan(&root).map(|(entries, skipped)| ResultData::Catalog(entries, skipped))
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job)
                .await
                .unwrap_or(Err(files::Error::Io));
            let _ = this.update(cx, |app, cx| {
                let state = &mut app.ai.skills;
                state.busy = false;
                let current = revision == state.revision;
                let manager = state.dialog.as_mut().filter(|_| current);
                match result {
                    Ok(ResultData::Catalog(entries, skipped)) => {
                        state.catalog = entries;
                        state.loaded = true;
                        if let Some(m) = manager {
                            if let Some(e) = &mut m.editing
                                && !e.dirty
                                && e.note.is_none()
                                && let Some(source) = &e.source
                                && let Some(name) = &source.used
                            {
                                e.before =
                                    state.catalog.iter().find(|doc| doc.name == *name).cloned();
                                e.draft = e.before.clone().unwrap_or_else(Skill::new);
                            }
                            if changed {
                                m.editing = None;
                                m.delete = None;
                            }
                            m.status = if skipped {
                                t!("skills.skipped").to_string()
                            } else {
                                String::new()
                            };
                        }
                        if changed {
                            app.forget_text_inputs("skill.edit.");
                        }
                    }
                    Ok(ResultData::Imported(doc)) if current => {
                        app.edit_skill(*doc, false, None, cx)
                    }
                    Ok(ResultData::Exported) => {
                        if let Some(m) = manager {
                            m.status = t!("skills.exported").to_string();
                        }
                    }
                    Err(error) => {
                        if !changed && manager.is_none() {
                            state.catalog.clear();
                            state.loaded = false;
                        }
                        if let Some(m) = manager {
                            m.status = t!(match error {
                                files::Error::Conflict => "skills.conflict",
                                files::Error::Invalid => "skills.invalid",
                                files::Error::Io => "skills.io",
                            })
                            .to_string();
                        }
                    }
                    _ => {}
                }
                app.defer_ai_panel_snapshot_flush(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn skill_file_picker(&mut self, export: Option<Skill>, cx: &mut Context<Self>) {
        let revision = self.ai.skills.revision;
        if let Some(skill) = export {
            let picker = cx.prompt_for_new_path(
                self.runtime.config_dir(),
                Some(&format!("{}.md", skill.name)),
            );
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(path))) = picker.await {
                    let _ = this.update(cx, |app, cx| {
                        if app.ai.skills.revision == revision {
                            app.skill_job(Operation::Export(Box::new(skill), path), cx);
                        }
                    });
                }
            })
            .detach();
        } else {
            let picker = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(t!("skills.import").into_owned().into()),
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(mut paths))) = picker.await
                    && let Some(path) = paths.pop()
                {
                    let _ = this.update(cx, |app, cx| {
                        if app.ai.skills.revision == revision {
                            app.skill_job(Operation::Import(path), cx);
                        }
                    });
                }
            })
            .detach();
        }
    }

    fn native_skills_enabled(&self) -> bool {
        self.ai.chat_run_mode() == AiMode::Agent
            && self.ai.chat_agent_kind() == AiAgentKind::Nyaterm
    }
    fn skill_connection(&self) -> Option<String> {
        let targets = self.ai_effective_target_session_ids();
        let [id] = targets.as_slice() else {
            return None;
        };
        self.session.metadata(id)?.source_connection_id.clone()
    }
    pub(super) fn skill_candidates(&self) -> Vec<&Skill> {
        if self.ai.skills.hidden
            || !self.native_skills_enabled()
            || self.ai.chat_or_agent_is_running()
        {
            return vec![];
        }
        let Some(query) = self.ai.chat_prompt_draft().strip_prefix('/') else {
            return vec![];
        };
        if query.contains(char::is_whitespace) || query.contains('/') {
            return vec![];
        }
        let connection = self.skill_connection();
        self.ai
            .skills
            .catalog
            .iter()
            .filter(|doc| doc.available(connection.as_deref()) && doc.matches(query))
            .collect()
    }

    pub(super) fn sync_skill_picker(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.ai.chat_prompt_draft() == text {
            return;
        }
        self.ai.skills.index = 0;
        self.ai.skills.hidden = false;
        if self.native_skills_enabled()
            && text.trim_start().starts_with('/')
            && !self.ai.chat_prompt_draft().trim_start().starts_with('/')
        {
            self.skill_job(Operation::Refresh, cx);
        }
    }
    pub(super) fn refresh_skill_mode(&mut self, cx: &mut Context<Self>) {
        if self.native_skills_enabled() && self.ai.chat_prompt_draft().trim_start().starts_with('/')
        {
            self.skill_job(Operation::Refresh, cx);
        }
    }
    pub(super) fn skill_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let count = self.skill_candidates().len();
        if count == 0 {
            return false;
        }
        let state = &mut self.ai.skills;
        match key {
            "up" => state.index = (state.index + count - 1) % count,
            "down" => state.index = (state.index + 1) % count,
            "escape" => state.hidden = true,
            "tab" => return self.pick_skill(cx),
            _ => return false,
        }
        self.defer_ai_panel_snapshot_flush(cx);
        true
    }
    pub(in crate::features) fn pick_skill(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(skill) = self.skill_candidates().get(self.ai.skills.index).copied() else {
            return false;
        };
        self.set_ai_prompt_draft(format!("/{} ", skill.name), cx);
        true
    }

    pub(super) fn resolve_skill(&self) -> Result<Option<SkillContext>, String> {
        if !self.native_skills_enabled() {
            return Ok(None);
        }
        let Some(name) = invocation(self.ai.chat_prompt_draft()) else {
            return Ok(None);
        };
        if self.ai.skills.busy || !self.ai.skills.loaded {
            return Err(t!("skills.loading").to_string());
        }
        let Some(doc) = self.ai.skills.catalog.iter().find(|doc| doc.name == name) else {
            return Ok(None);
        };
        if !doc.available(self.skill_connection().as_deref()) {
            return Err(t!("skills.unavailable").to_string());
        }
        Ok(Some(SkillContext::Invoke(doc.body.clone())))
    }

    fn edit_skill(
        &mut self,
        doc: Skill,
        existing: bool,
        source: Option<generate::Source>,
        cx: &mut Context<Self>,
    ) {
        self.forget_text_inputs("skill.edit.");
        if let Some(m) = &mut self.ai.skills.dialog {
            m.status.clear();
            m.delete = None;
            m.editing = Some(Editor {
                note: None,
                review: Review::Edit,
                diff: None,
                diff_task: None,
                before: existing.then(|| doc.clone()),
                draft: doc,
                dirty: false,
                discard: false,
                source,
            });
        }
        cx.notify();
    }
    pub(in crate::features) fn skill_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(m) = &mut self.ai.skills.dialog else {
            return;
        };
        if field == "search" {
            m.query = text;
        } else if let Some(editor) = &mut m.editing {
            let value = match field {
                "edit.title" => &mut editor.draft.title,
                "edit.name" => &mut editor.draft.name,
                "edit.description" => &mut editor.draft.description,
                "edit.body" => &mut editor.draft.body,
                _ => return,
            };
            if *value == text {
                return;
            }
            *value = text;
            editor.diff = None;
            editor.diff_task = None;
            editor.dirty = true;
            editor.discard = false;
        }
        cx.notify();
    }
}

#[cfg(test)]
impl AiSkillsState {
    pub(super) fn set_test_catalog(&mut self, docs: Vec<Skill>) {
        self.catalog = docs;
        self.loaded = true;
    }
}
