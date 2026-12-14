use super::AiFeatureState;
use nyaterm_core::ai::{AiMessageRole, skills::SkillContext};

#[derive(Default)]
pub(super) struct References {
    pub(super) selected: Vec<(String, String)>,
    pub(super) index: usize,
    hidden: bool,
    used: std::collections::HashMap<String, String>,
}

pub(in crate::features::ai) fn note_query(text: &str) -> Option<(&str, &str)> {
    let (before, query) = text.rsplit_once('#')?;
    if (before.ends_with(char::is_whitespace) || before.is_empty())
        && !query.contains(char::is_whitespace)
        && !query.contains(['#', '@'])
    {
        return Some((before, query));
    }
    None
}

impl AiFeatureState {
    pub(in crate::features::ai) fn note_refs(&self) -> &[(String, String)] {
        &self.chat.references.selected
    }
    pub(in crate::features::ai) fn toggle_note_ref(&mut self, id: String, title: String) {
        let selected = &mut self.chat.references.selected;
        if let Some(index) = selected.iter().position(|(key, _)| key == &id) {
            selected.remove(index);
        } else {
            selected.push((id, title));
        }
    }
    pub(in crate::features::ai) fn note_picker(&self) -> Option<(&str, &str)> {
        if self.chat.references.hidden
            || self.chat_agent_kind() != nyaterm_core::AiAgentKind::Nyaterm
            || self.chat_or_agent_is_running()
        {
            return None;
        }
        note_query(self.chat_prompt_draft())
    }
    pub(in crate::features::ai) fn note_index(&self) -> usize {
        self.chat.references.index
    }
    pub(in crate::features::ai) fn move_note_picker(&mut self, index: Option<usize>) {
        self.chat.references.index = index.unwrap_or_default();
        self.chat.references.hidden = index.is_none();
    }
    pub(in crate::features::ai) fn remember_skill(&mut self, name: String) {
        if let Some(message) = self
            .chat
            .messages
            .iter()
            .rev()
            .find(|m| m.role == AiMessageRole::User)
        {
            self.chat.references.used.insert(message.id.clone(), name);
        }
    }
    pub(in crate::features::ai) fn used_skill(&self, user_id: &str) -> Option<&str> {
        self.chat.references.used.get(user_id).map(String::as_str)
    }
    pub(in crate::features::ai) fn load_native_skill(
        &mut self,
        name: &str,
    ) -> Result<String, String> {
        let Some(native) = self.agent.native.as_mut() else {
            return Err("No active task".into());
        };
        let request = &mut native.request;
        let Some(SkillContext::Available(docs)) = &request.options.skill else {
            return Err("Skill unavailable".into());
        };
        let connection = match request.targets.as_slice() {
            [only] => only.connection_id.as_deref(),
            _ => None,
        };
        let Some(doc) = docs
            .iter()
            .find(|doc| doc.name == name && doc.available(connection))
        else {
            return Err("Skill unavailable".into());
        };
        let title = doc.title.clone();
        // The selected instructions become part of every continuation. Never
        // echo the body into a tool result, activity record or chat history.
        request.options.skill = Some(SkillContext::Invoke(doc.body.clone()));
        self.remember_skill(name.into());
        Ok(title)
    }
}
