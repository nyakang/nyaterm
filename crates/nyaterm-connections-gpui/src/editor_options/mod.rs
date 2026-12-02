//! Editor choice presentation. Callers supply display metadata without credentials.

pub mod catalog;
pub mod protocol;

#[derive(Clone)]
pub struct ConnectionEditorChoice {
    pub value: Option<String>,
    pub label: String,
    pub search_text: Option<String>,
    pub subtitle: Option<String>,
    pub selected: bool,
    pub disabled: bool,
}

impl ConnectionEditorChoice {
    pub fn new(value: Option<String>, label: impl Into<String>, selected: bool) -> Self {
        Self {
            value,
            label: label.into(),
            search_text: None,
            subtitle: None,
            selected,
            disabled: false,
        }
    }

    pub fn search_text(mut self, search_text: impl Into<String>) -> Self {
        self.search_text = Some(search_text.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}
