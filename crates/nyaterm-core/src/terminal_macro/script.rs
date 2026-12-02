//! Script source uses a newer document version while retaining the released storage envelope.

use serde::{Deserialize, Serialize};

use super::{MacroError, TerminalMacro};

pub const SCRIPT_DOCUMENT_VERSION: u32 = 2;
pub const SCRIPT_LANGUAGE_VERSION: u32 = 1;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptSource {
    #[serde(rename = "type")]
    kind: String,
    pub language: String,
    pub language_version: u32,
    pub source: String,
}

impl std::fmt::Debug for ScriptSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptSource")
            .field("language_version", &self.language_version)
            .field("source_bytes", &self.source.len())
            .finish_non_exhaustive()
    }
}

impl ScriptSource {
    pub fn new(source: String) -> Self {
        Self {
            kind: "script".into(),
            language: "nyascript".into(),
            language_version: SCRIPT_LANGUAGE_VERSION,
            source,
        }
    }
}

impl TerminalMacro {
    pub fn new_script(id: String, name: String, source: String) -> Self {
        let mut document = Self::new(id, name);
        document.version = SCRIPT_DOCUMENT_VERSION;
        document.steps = vec![
            serde_json::to_value(ScriptSource::new(source)).expect("script source serialization"),
        ];
        document
    }

    /// Structural decoding deliberately permits syntax-invalid editable drafts.
    /// Unknown semantics survive storage, but are never silently executed.
    pub fn script_source(&self) -> Result<ScriptSource, MacroError> {
        self.validate_storage()?;
        if self.version != SCRIPT_DOCUMENT_VERSION
            || !self.extra.is_empty()
            || self.steps.len() != 1
        {
            return Err(MacroError::Unsupported);
        }
        let script: ScriptSource =
            serde_json::from_value(self.steps[0].clone()).map_err(|_| MacroError::Unsupported)?;
        if script.kind != "script"
            || script.language != "nyascript"
            || script.language_version != SCRIPT_LANGUAGE_VERSION
        {
            return Err(MacroError::Unsupported);
        }
        Ok(script)
    }

    pub fn set_script_source(&mut self, source: String) -> Result<(), MacroError> {
        self.script_source()?;
        let mut candidate = self.clone();
        candidate.steps = vec![
            serde_json::to_value(ScriptSource::new(source)).expect("script source serialization"),
        ];
        candidate.validate_storage()?;
        *self = candidate;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::terminal_macro::{MacroError, TerminalMacro};
    #[test]
    fn source_documents_preserve_the_v1_storage_envelope_and_allow_drafts() {
        let document =
            TerminalMacro::new_script("script".into(), "Script".into(), "let incomplete =".into());
        document.validate_storage().unwrap();
        assert_eq!(document.program(), Err(MacroError::Unsupported));
        assert_eq!(document.script_source().unwrap().source, "let incomplete =");
        let bytes = serde_json::to_vec(&document).unwrap();
        let loaded: TerminalMacro = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(document, loaded);
    }
    #[test]
    fn future_script_semantics_round_trip_but_cannot_be_decoded_for_execution() {
        let mut document =
            TerminalMacro::new_script("script".into(), "Script".into(), "log(\"ok\");".into());
        document.steps[0]["future_policy"] = serde_json::json!({"a":1});
        document.validate_storage().unwrap();
        assert_eq!(document.script_source(), Err(MacroError::Unsupported));
        let loaded: TerminalMacro =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        assert_eq!(loaded, document);
    }
    #[test]
    fn source_replacement_validates_before_overwriting_the_saved_document() {
        let mut document =
            TerminalMacro::new_script("script".into(), "Script".into(), "log(\"ok\");".into());
        let original = document.clone();
        assert!(document.set_script_source("x".repeat(1024 * 1024)).is_err());
        assert_eq!(document, original);
        let mut legacy = TerminalMacro::new("macro".into(), "Macro".into());
        assert!(legacy.set_script_source("".into()).is_err());
        assert!(legacy.program().is_ok());
    }
}
