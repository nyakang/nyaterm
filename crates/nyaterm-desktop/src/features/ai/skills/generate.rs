use crate::{
    app_shell::DesktopControllerGlobal,
    features::NyaTermApp,
    http::ai::{AiProviderSession, complete_chat},
};
use gpui::Context;
use nyaterm_core::ai::{
    AiAction, AiChatRequest, AiMessage, AiMessageRole, AiMode, AiRequestOptions,
    redact_sensitive_text,
    skills::{MAX_BYTES, Skill, SkillContext, extraction_input},
};
use nyaterm_i18n::t;
use std::sync::{Arc, atomic::Ordering};
use tokio_util::sync::CancellationToken;

pub(super) struct Source {
    pub session: String,
    pub end: usize,
    pub whole: bool,
    pub used: Option<String>,
    messages: Vec<Arc<AiMessage>>,
}

impl Source {
    pub(super) fn for_answer(
        session: &str,
        messages: &[Arc<AiMessage>],
        answer: &str,
    ) -> Option<Self> {
        let end = messages.iter().rposition(|m| {
            m.role == AiMessageRole::Assistant && m.id == answer && !m.content.trim().is_empty()
        })?;
        Some(Self {
            session: session.into(),
            end,
            whole: false,
            used: None,
            messages: messages.to_vec(),
        })
    }

    fn range(&self) -> &[Arc<AiMessage>] {
        if self.whole {
            return &self.messages;
        }
        let through = &self.messages[..=self.end];
        let start = through
            .iter()
            .rposition(|m| m.role == AiMessageRole::User)
            .unwrap_or(0);
        &through[start..]
    }
}

fn request(model: String, language: String, input: String) -> AiChatRequest {
    AiChatRequest {
        stream_id: None,
        session_id: None,
        connection_id: None,
        terminal_session_id: None,
        owner_scope: Default::default(),
        targets: vec![],
        target_contexts: vec![],
        mode: AiMode::Ask,
        agent_kind: Default::default(),
        permission_mode: Default::default(),
        model_id: Some(model),
        model_name: None,
        default_target_session_id: None,
        existing_external_session_id: None,
        attachments: vec![],
        action: AiAction::GenerateCommand,
        user_input: input,
        context: Default::default(),
        options: AiRequestOptions {
            language,
            skill: Some(SkillContext::Extract),
            ..Default::default()
        },
    }
}

impl NyaTermApp {
    pub(super) fn prepare_skill(&mut self, mut source: Source, cx: &mut Context<Self>) {
        let used = source.messages[..=source.end]
            .iter()
            .rev()
            .find(|m| m.role == AiMessageRole::User)
            .and_then(|m| {
                self.ai
                    .used_skill(&m.id)
                    .or_else(|| nyaterm_core::ai::skills::invocation(&m.content))
            })
            .map(str::to_owned);
        source.used = used.clone();
        self.edit_skill(Skill::new(), false, Some(source), cx);
        if let Some(name) = used {
            self.select_skill_target(Some(&name), cx);
        }
    }

    pub(super) fn generate_skill(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self
            .ai
            .skills
            .dialog
            .as_ref()
            .and_then(|m| m.editing.as_ref())
            .and_then(|e| e.source.as_ref())
        else {
            return;
        };
        if source.session != self.ai.chat_session_id() || !self.can_generate_skill() {
            self.skill_status("skills.stale", cx);
            return;
        }
        let Some((model, runtime)) = self.ai_selected_model_id().zip(
            cx.try_global::<DesktopControllerGlobal>()
                .and_then(|global| global.0.read(cx).ai_runtime.clone().ok()),
        ) else {
            self.skill_status("skills.failed", cx);
            return;
        };
        let messages = source.range().to_vec();
        let steps = self
            .ai
            .agent_steps()
            .iter()
            .filter_map(|step| {
                let id = step.source_message_id.as_ref()?;
                if !messages.iter().any(|m| &m.id == id) {
                    return None;
                }
                Some((step.command.clone()?, step.status, step.exit_code))
            })
            .collect::<Vec<_>>();
        let Some(editor) = self
            .ai
            .skills
            .dialog
            .as_ref()
            .and_then(|m| m.editing.as_ref())
        else {
            return;
        };
        let note = editor.note.is_some();
        let existing = editor.before.clone();
        let settings = self.ai.settings_config_cloned();
        let language =
            crate::i18n::normalize_locale(&self.settings.summary().language).into_owned();
        let (guard, epoch) = self.ai.visible_scope_guard();
        let session_id = source.session.clone();
        let cancel = CancellationToken::new();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let task = runtime.spawn(cancel.clone(), async move {
            let result = async {
                let mut input = extraction_input(&language, messages.iter().map(Arc::as_ref))
                    .ok_or("skills.tooLong")?;
                for (command, status, code) in steps {
                    input.push_str(&format!(
                        "\nCommand: {} | status: {status:?} | exit: {code:?}",
                        redact_sensitive_text(&command)
                    ));
                }
                if input.len() > MAX_BYTES {
                    return Err("skills.tooLong");
                }
                if let Some(old)=&existing{
                    let original=serde_json::json!({"title":old.title,"description":old.description,"body":old.body});
                    input.push_str(&format!("\nExisting Skill:\n{}",redact_sensitive_text(&original.to_string())));
                }
                if input.len()>MAX_BYTES{return Err("skills.tooLong");}
                let mut req = request(model, language, input);
                if note{req.options.skill=Some(SkillContext::Summarize);}
                else if existing.is_some(){req.options.skill=Some(SkillContext::Update);}
                let session =
                    AiProviderSession::new(settings, &req).map_err(|_| "skills.failed")?;
                let result = complete_chat(&session, &req, &[], &cancel)
                    .await
                    .map_err(|_| "skills.failed")?;
                if !result.tool_calls.is_empty() {
                    return Err("skills.failed");
                }
                Skill::generated_for(&result.text,existing.as_ref(),note).ok_or("skills.failed")
            }
            .await;
            let _ = tx.send(result);
        });
        self.ai.skills.revision += 1;
        let revision = self.ai.skills.revision;
        let m = self.ai.skills.dialog.as_mut().unwrap();
        m.generation = Some(task);
        m.status = t!("skills.generating").to_string();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or(Err("skills.failed"));
            let _ = this.update(cx, |app, cx| {
                if app.ai.skills.revision != revision {
                    return;
                }
                let stale = guard.load(Ordering::Acquire) != epoch
                    || app.ai.chat_session_id() != session_id;
                let Some(m) = &mut app.ai.skills.dialog else {
                    return;
                };
                m.generation = None;
                if stale {
                    app.skill_status("skills.stale", cx);
                    return;
                }
                match result {
                    Ok(mut doc) => {
                        let Some(editor) = m.editing.as_mut() else {
                            return;
                        };
                        if editor.before.is_some() {
                            editor.diff = None;
                            editor.diff_task = None;
                        } else {
                            doc.connection = editor.draft.connection.clone();
                        }
                        editor.draft = doc;
                        editor.dirty = true;
                        let update = editor.before.is_some();
                        m.status.clear();
                        app.forget_text_inputs("skill.edit.");
                        if update {
                            app.show_skill_review(super::Review::Diff, cx);
                        }
                        cx.notify();
                    }
                    Err(key) => app.skill_status(key, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn skill_status(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.ai.skills.dialog {
            m.status = t!(key).to_string();
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, request};
    use nyaterm_core::ai::{
        AiProviderApiProtocol, AiSettings, completion::request_messages,
        harness::AgentToolRegistry, validate_ai_request_contract,
    };
    use nyaterm_core::{AiMessage, AiMessageRole};
    use std::sync::Arc;

    #[test]
    fn extraction_defaults_to_the_selected_turn_and_can_include_the_whole_chat() {
        let messages = (0..4)
            .map(|index| {
                Arc::new(AiMessage {
                    id: index.to_string(),
                    session_id: "chat".into(),
                    role: if index % 2 == 0 {
                        AiMessageRole::User
                    } else {
                        AiMessageRole::Assistant
                    },
                    content: format!("message {index}"),
                    created_at: String::new(),
                    attachments: vec![],
                    reasoning_content: None,
                    command_cards: vec![],
                })
            })
            .collect::<Vec<_>>();
        assert!(Source::for_answer("chat", &messages, "missing").is_none());
        assert!(Source::for_answer("chat", &messages, "2").is_none());
        let mut source = Source::for_answer("chat", &messages, "3").unwrap();
        assert_eq!(source.range(), &messages[2..]);
        source.whole = true;
        assert_eq!(source.range(), messages.as_slice());
    }

    #[test]
    fn extraction_has_no_tools_terminal_or_history() {
        let req = request("model".into(), "en".into(), "selected-turn".into());
        let settings = AiSettings::default();
        validate_ai_request_contract(&req, &settings).unwrap();
        assert!(
            AgentToolRegistry::request_policy(&req, AiProviderApiProtocol::OpenaiCompatible)
                .tools
                .is_none()
        );
        assert!(req.targets.is_empty() && req.session_id.is_none() && req.attachments.is_empty());
        let messages = request_messages(&req, &settings, &[]);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].1, "selected-turn");
    }
}
