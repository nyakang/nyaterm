//! Codex ACP questions are ephemeral replies to the originating turn. They
//! never enter the permission path or become a new chat prompt.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema::{
    CreateElicitationRequest, CreateElicitationResponse, ElicitationAcceptAction,
    ElicitationAction, ElicitationContentValue, ElicitationMode, ElicitationPropertySchema,
    ElicitationScope,
};
use futures::channel::oneshot;
use serde_json::Value;

const OTHER: &str = "None of the above";
pub const MAX_PENDING: usize = 8;

pub struct QuestionChoice {
    pub label: String,
    pub description: Option<String>,
}

pub struct Question {
    pub name: String,
    pub title: String,
    pub choices: Vec<QuestionChoice>,
    note: Option<String>,
}

impl Question {
    pub fn allows_text(&self) -> bool {
        self.choices.is_empty() || self.note.is_some()
    }
}

struct Pending {
    id: String,
    profile_id: String,
    asynchronous: bool,
    questions: Vec<Question>,
    stopped: Arc<AtomicBool>,
    reply: Mutex<Option<oneshot::Sender<CreateElicitationResponse>>>,
}

#[derive(Clone)]
pub struct AgentQuestions(Arc<Pending>);

impl std::fmt::Debug for AgentQuestions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentQuestions").finish_non_exhaustive()
    }
}

impl AgentQuestions {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(
        profile_id: &str,
        asynchronous: bool,
    ) -> (Self, oneshot::Receiver<CreateElicitationResponse>) {
        Self::from_codex(
            serde_json::from_value(fixture_form(asynchronous)).unwrap(),
            Some("fixture"),
            profile_id,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap()
    }

    pub(super) fn from_codex(
        request: CreateElicitationRequest,
        session: Option<&str>,
        profile_id: &str,
        stopped: Arc<AtomicBool>,
    ) -> Option<(Self, oneshot::Receiver<CreateElicitationResponse>)> {
        let ElicitationMode::Form(form) = request.mode else {
            return None;
        };
        let ElicitationScope::Session(scope) = form.scope else {
            return None;
        };
        if session != Some(scope.session_id.0.as_ref()) {
            return None;
        }
        let meta = request.meta.as_ref()?.get("codex")?.as_object()?;
        let asynchronous = match meta.get("delivery") {
            Some(Value::String(delivery)) if delivery == "async" => true,
            None if scope.tool_call_id.is_some() => false,
            _ => return None,
        };
        let schema = form.requested_schema;
        let mut fields = BTreeMap::new();
        let mut notes = BTreeMap::new();
        if schema.properties.len() > 32 {
            return None;
        }
        // Only accept the adapter's user-input schema. Arbitrary MCP forms,
        // credential prompts, URLs and secret fields are deliberately unsupported.
        for (key, property) in schema.properties {
            let ElicitationPropertySchema::String(field) = property else {
                return None;
            };
            let codex = field.meta.as_ref()?.get("codex")?;
            if key.is_empty()
                || key.len() > 256
                || codex["isSecret"] != false
                || field.enum_values.is_some()
                || field.format.is_some()
                || field.pattern.is_some()
                || field.min_length.is_some()
                || field.max_length.is_some()
            {
                return None;
            }
            if codex["role"] == "user_note" {
                let name = codex["questionId"].as_str()?.to_owned();
                if field.one_of.is_some() || notes.insert(name, key).is_some() {
                    return None;
                }
            } else if codex.get("role").is_none() {
                fields.insert(key, (codex["isOther"].as_bool()?, field));
            } else {
                return None;
            }
        }
        let required = schema.required.unwrap_or_default();
        let order = if asynchronous && required.is_empty() {
            // The SDK stores properties in a sorted map. Restore the adapter's
            // numeric order for question_10 and later.
            let mut keys = fields.keys().cloned().collect::<Vec<_>>();
            keys.sort_by_key(|key| {
                key.strip_prefix("question_")
                    .and_then(|n| n.parse::<usize>().ok())
            });
            keys
        } else if !asynchronous && required.len() == fields.len() {
            required
        } else {
            return None;
        };
        if order.is_empty() || order.len() > 16 {
            return None;
        }
        let mut questions = Vec::new();
        for name in order {
            let (other, field) = fields.remove(&name)?;
            let title = field.title?;
            let note = notes.remove(&name);
            let options = field.one_of.unwrap_or_default();
            if title.trim().is_empty()
                || title.len() > 4096
                || options.len() > 32
                || note.is_some() != (other && !options.is_empty())
            {
                return None;
            }
            let mut choices = Vec::new();
            for option in options {
                if option.value != option.title
                    || option.value.trim().is_empty()
                    || option.value.len() > 1024
                    || option.description.as_ref().is_some_and(|s| s.len() > 2048)
                {
                    return None;
                }
                if note.is_some() && option.value == OTHER {
                    continue;
                }
                choices.push(QuestionChoice {
                    label: option.value,
                    description: option.description,
                });
            }
            questions.push(Question {
                name,
                title,
                choices,
                note,
            });
        }
        if !notes.is_empty() {
            return None;
        }
        let (reply, receive) = oneshot::channel();
        Some((
            Self(Arc::new(Pending {
                id: nyaterm_core::uuid(),
                profile_id: profile_id.to_owned(),
                asynchronous,
                questions,
                stopped,
                reply: Mutex::new(Some(reply)),
            })),
            receive,
        ))
    }

    pub fn id(&self) -> &str {
        &self.0.id
    }
    pub fn profile_id(&self) -> &str {
        &self.0.profile_id
    }
    pub fn asynchronous(&self) -> bool {
        self.0.asynchronous
    }
    pub fn questions(&self) -> &[Question] {
        &self.0.questions
    }

    pub fn is_pending(&self) -> bool {
        !self.0.stopped.load(Ordering::Acquire)
            && self
                .0
                .reply
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|reply| !reply.is_canceled())
    }

    /// The adapter represents a custom answer to a choice as a sentinel
    /// and a separate, collision-safe note key supplied in the schema.
    pub fn submit(&self, answers: &[(String, String)]) -> bool {
        if answers.is_empty() {
            return self.skip();
        }
        if !self.asynchronous() && answers.len() != self.questions().len() {
            return false;
        }
        let mut content = BTreeMap::new();
        for (name, answer) in answers {
            let Some(question) = self.questions().iter().find(|q| &q.name == name) else {
                return false;
            };
            if answer.trim().is_empty() || content.contains_key(name) {
                return false;
            }
            let value = if question
                .choices
                .iter()
                .any(|choice| &choice.label == answer)
            {
                answer.clone()
            } else if let Some(key) = &question.note {
                content.insert(key.clone(), ElicitationContentValue::String(answer.clone()));
                OTHER.to_owned()
            } else if question.choices.is_empty() {
                answer.clone()
            } else {
                return false;
            };
            content.insert(name.clone(), ElicitationContentValue::String(value));
        }
        self.send(ElicitationAction::Accept(
            ElicitationAcceptAction::new().content(content),
        ))
    }

    pub fn skip(&self) -> bool {
        self.send(ElicitationAction::Decline)
    }

    fn send(&self, action: ElicitationAction) -> bool {
        let reply = self.0.reply.lock().unwrap().take();
        !self.0.stopped.load(Ordering::Acquire)
            && reply.is_some_and(|tx| tx.send(CreateElicitationResponse::new(action)).is_ok())
    }
}

#[cfg(any(test, feature = "test-support"))]
fn fixture_form(asynchronous: bool) -> Value {
    use serde_json::json;
    let mut request = json!({
        "sessionId":"fixture", "mode":"form", "message":"Fixture",
        "requestedSchema":{"type":"object","properties":{
            "scope":{"type":"string","title":"Which scope?", "oneOf":[
                {"const":"Selected","title":"Selected","description":"First option"},
                {"const":"Second","title":"Second"},
                {"const":OTHER,"title":OTHER}],
                "_meta":{"codex":{"isOther":true,"isSecret":false}}},
            "scope_note_2":{"type":"string","title":"Note","_meta":{"codex":{
                "role":"user_note","questionId":"scope","isSecret":false}}},
            "summary":{"type":"string","title":"Any details?",
                "_meta":{"codex":{"isOther":false,"isSecret":false}}}
        }}
    });
    if asynchronous {
        request["_meta"] = json!({"codex":{"delivery":"async"}});
    } else {
        request["_meta"] = json!({"codex":{}});
        request["toolCallId"] = json!("item");
        request["requestedSchema"]["required"] = json!(["scope", "summary"]);
    }
    request
}

#[cfg(test)]
mod tests;
