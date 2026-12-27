//! Public model metadata from the version-checked Codex engine.
use super::AgentError;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodexCatalog {
    pub models: Vec<CodexModel>,
    pub default_model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodexModel {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
}

fn label(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
}

impl CodexCatalog {
    pub fn model(&self, id: &str) -> Option<&CodexModel> {
        self.models.iter().find(|m| m.id == id)
    }

    pub(super) fn append_page(&mut self, page: &Value) -> Result<(), AgentError> {
        let data = page["data"]
            .as_array()
            .ok_or(AgentError::Protocol("invalid model list"))?;
        for entry in data {
            let Some(id) = label(&entry["id"]) else {
                continue;
            };
            if entry["hidden"] == true || self.model(id).is_some() {
                continue;
            }
            if self.models.len() >= 512 {
                return Err(AgentError::Protocol("model list too large"));
            }
            let mut efforts = Vec::<String>::new();
            for option in entry["supportedReasoningEfforts"]
                .as_array()
                .into_iter()
                .flatten()
                .take(32)
            {
                if let Some(level) = label(&option["reasoningEffort"])
                    && !efforts.iter().any(|e| e == level)
                {
                    efforts.push(level.to_owned());
                }
            }
            if entry["isDefault"] == true {
                self.default_model = Some(id.to_owned());
            }
            self.models.push(CodexModel {
                id: id.to_owned(),
                name: label(&entry["displayName"]).unwrap_or(id).to_owned(),
                efforts,
            });
        }
        Ok(())
    }

    pub(super) fn select_default(&mut self, configured: Option<&str>) {
        if let Some(id) = configured.filter(|id| !id.trim().is_empty()) {
            self.default_model = Some(id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CodexCatalog;
    use serde_json::json;

    #[test]
    fn catalog_keeps_model_specific_efforts_and_prefers_the_configured_default() {
        let mut catalog = CodexCatalog::default();
        catalog
            .append_page(&json!({"data":[
            {"id":"hidden","hidden":true},
            {"id":"one","isDefault":true,"displayName":"First","supportedReasoningEfforts":[
                {"reasoningEffort":"high"},{"reasoningEffort":"high"},{"reasoningEffort":"future"}
            ]}]}))
            .unwrap();
        assert_eq!(catalog.default_model.as_deref(), Some("one"));
        catalog
            .append_page(&json!({"data":[{"id":"one"},{"id":"two"},{"id":"invalid\n"}]}))
            .unwrap();
        catalog.select_default(Some("two"));
        assert_eq!(catalog.models.len(), 2);
        assert_eq!(catalog.model("one").unwrap().efforts, ["high", "future"]);
        assert_eq!(catalog.model("two").unwrap().name, "two");
        assert!(catalog.model("two").unwrap().efforts.is_empty());
        assert_eq!(catalog.default_model.as_deref(), Some("two"));
        assert!(catalog.append_page(&json!({})).is_err());
    }
}
