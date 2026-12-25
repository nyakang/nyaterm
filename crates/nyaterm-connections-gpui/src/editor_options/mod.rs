//! Editor choice presentation. Callers supply display metadata without credentials.

pub mod catalog;
pub mod protocol;

#[derive(Clone)]
pub struct ConnectionEditorChoice {
    pub value: Option<String>,
    pub label: String,
    pub search_text: Option<String>,
    pub subtitle: Option<String>,
    pub group_id: Option<String>,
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
            group_id: None,
            selected,
            disabled: false,
        }
    }

    pub fn group_id(mut self, group_id: Option<String>) -> Self {
        self.group_id = group_id;
        self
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
