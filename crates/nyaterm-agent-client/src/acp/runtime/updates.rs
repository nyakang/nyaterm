use super::AgentEvent;
use serde_json::Value;

/// One ACP turn can contain several assistant messages in a single chat bubble.
#[derive(Default)]
pub(super) struct SessionUpdates {
    message_id: Option<String>,
    trailing_breaks: usize,
}

impl SessionUpdates {
    pub(super) fn event(&mut self, update: &Value) -> Option<AgentEvent> {
        match update["sessionUpdate"].as_str()? {
            "agent_message_chunk" => Some(AgentEvent::Delta {
                text: self.message_chunk(
                    update["messageId"].as_str(),
                    update["content"]["text"].as_str()?,
                ),
                reasoning: None,
            }),
            "agent_thought_chunk" => Some(AgentEvent::Delta {
                text: String::new(),
                reasoning: Some(update["content"]["text"].as_str()?.to_owned()),
            }),
            "tool_call" | "tool_call_update" => Some(AgentEvent::Tool {
                id: update["toolCallId"].as_str()?.into(),
                title: update["title"].as_str().unwrap_or_default().into(),
                status: update["status"].as_str().unwrap_or("pending").into(),
            }),
            _ => None,
        }
    }

    fn message_chunk(&mut self, id: Option<&str>, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        // Only a change of explicit message IDs implies a paragraph boundary.
        // Tools and thoughts can be interleaved with tokens of the same message.
        let id = id.filter(|id| !id.is_empty());
        let mut chunk = String::with_capacity(text.len() + 2);
        if self.message_id.as_deref() != id {
            if self.message_id.is_some() && id.is_some() {
                let leading = text
                    .bytes()
                    .filter(|&b| b != b'\r')
                    .take_while(|&b| b == b'\n')
                    .take(2)
                    .count();
                chunk.push_str(&"\n\n"[(self.trailing_breaks + leading).min(2)..]);
            }
            self.message_id = id.map(str::to_owned);
        }
        chunk.push_str(text);
        for byte in chunk.bytes() {
            match byte {
                b'\n' => self.trailing_breaks = (self.trailing_breaks + 1).min(2),
                b'\r' => {}
                _ => self.trailing_breaks = 0,
            }
        }
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::SessionUpdates;
    use crate::acp::runtime::{AgentEvent, AgentRunResult, apply_event};
    use serde_json::json;

    #[test]
    fn commentary_and_a_streamed_table_are_separate_in_live_and_saved_text() {
        let mut updates = SessionUpdates::default();
        let mut result = AgentRunResult::default();
        let mut live = String::new();
        for update in [
            json!({"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"text":"Checking"}}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"text":" now."}}),
            json!({"sessionUpdate":"tool_call","toolCallId":"tool"}),
            json!({"sessionUpdate":"agent_thought_chunk","messageId":"reason","content":{"text":"thought"}}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"b","content":{"text":""}}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"b","content":{"text":"| Name "}}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"tool","status":"completed"}),
            json!({"sessionUpdate":"agent_message_chunk","messageId":"b","content":{"text":"|\n|---|\n| test |"}}),
        ] {
            apply_event(updates.event(&update).unwrap(), &mut result, &mut |event| {
                if let AgentEvent::Delta { text, .. } = event {
                    live.push_str(&text);
                }
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(live, "Checking now.\n\n| Name |\n|---|\n| test |");
        assert_eq!(result.text, live);
        assert_eq!(result.reasoning.as_deref(), Some("thought"));
    }

    #[test]
    fn message_boundaries_keep_existing_line_breaks_and_idless_token_streams() {
        for (first, next, expected) in [
            ("one\n", "two", "one\n\ntwo"),
            ("one", "\ntwo", "one\n\ntwo"),
            ("one\r\n", "\r\ntwo", "one\r\n\r\ntwo"),
            ("one\n\n", "two", "one\n\ntwo"),
            ("one", "\n\n\ntwo", "one\n\n\ntwo"),
        ] {
            let mut updates = SessionUpdates::default();
            let mut text = updates.message_chunk(Some("first"), first);
            text.push_str(&updates.message_chunk(Some("next"), next));
            assert_eq!(text, expected);
        }
        let mut updates = SessionUpdates::default();
        assert_eq!(updates.message_chunk(None, "hel"), "hel");
        assert_eq!(updates.message_chunk(None, "lo"), "lo");
    }
}
