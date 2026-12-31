use crate::models::{QuickCommandEditorField, QuickCommandEditorState};
use gpui::{App, FocusHandle, ScrollHandle};
use nyaterm_core::QuickCommandCategory;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) enum QuickCommandCategoryChoice {
    Uncategorized,
    Existing { id: String, name: String },
    Create(String),
}

pub(in crate::features) struct QuickEditorState {
    pub(in crate::features) draft: QuickCommandEditorState,
    pub(in crate::features) categories: Vec<QuickCommandCategory>,
    focus: FocusHandle,
    category_picker_open: bool,
    icon_picker_open: bool,
    category_search_draft: String,
    category_highlight: usize,
    category_scroll: ScrollHandle,
    category_trigger_focus: FocusHandle,
    shortcut_recorder: FocusHandle,
    save_generation: u64,
    /// Generation of the in-flight save; cleared when the draft is replaced or
    /// closed, so a late store reply cannot close or fail a different draft.
    save_in_flight: Option<u64>,
}

impl QuickEditorState {
    pub(in crate::features) fn new(
        draft: QuickCommandEditorState,
        categories: Vec<QuickCommandCategory>,
        cx: &App,
    ) -> Self {
        Self {
            draft,
            categories,
            focus: cx.focus_handle(),
            category_picker_open: false,
            icon_picker_open: false,
            category_search_draft: String::new(),
            category_highlight: 0,
            category_scroll: ScrollHandle::new(),
            category_trigger_focus: cx.focus_handle(),
            shortcut_recorder: cx.focus_handle(),
            save_generation: 0,
            save_in_flight: None,
        }
    }

    pub(in crate::features) fn replace_categories(
        &mut self,
        categories: Vec<QuickCommandCategory>,
    ) {
        self.categories = categories;
        if self
            .draft
            .category_id
            .as_ref()
            .is_some_and(|id| !self.categories.iter().any(|category| &category.id == id))
        {
            self.draft.category_id = None;
            self.draft.category_draft.clear();
        }
        if self.category_picker_open {
            self.reset_quick_editor_category_highlight();
        }
    }

    pub(in crate::features) fn quick_editor_focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub(in crate::features) fn quick_shortcut_recorder(&self) -> &FocusHandle {
        &self.shortcut_recorder
    }

    /// Claim the editor's single save slot; `None` while a save is already running.
    pub(in crate::features) fn begin_quick_editor_save(&mut self) -> Option<u64> {
        if self.save_in_flight.is_some() {
            return None;
        }
        self.save_generation = self.save_generation.wrapping_add(1);
        self.save_in_flight = Some(self.save_generation);
        Some(self.save_generation)
    }

    /// Release the save slot; false when the reply belongs to a superseded draft.
    pub(in crate::features) fn finish_quick_editor_save(&mut self, generation: u64) -> bool {
        if self.save_in_flight != Some(generation) {
            return false;
        }
        self.save_in_flight = None;
        true
    }

    pub(in crate::features) fn quick_editor_save_in_flight(&self) -> bool {
        self.save_in_flight.is_some()
    }

    pub(in crate::features) fn quick_editor_category_picker_is_open(&self) -> bool {
        self.category_picker_open
    }

    pub(in crate::features) fn quick_editor_category_search_draft(&self) -> &str {
        &self.category_search_draft
    }

    pub(in crate::features) fn quick_editor_category_choices(
        &self,
    ) -> Vec<QuickCommandCategoryChoice> {
        let draft = self.category_search_draft.trim();
        let query = draft.to_lowercase();
        let mut choices = Vec::new();
        if draft.is_empty() {
            choices.push(QuickCommandCategoryChoice::Uncategorized);
        }
        choices.extend(
            self.categories
                .iter()
                .filter(|category| {
                    query.is_empty() || category.name.to_lowercase().contains(&query)
                })
                .map(|category| QuickCommandCategoryChoice::Existing {
                    id: category.id.clone(),
                    name: category.name.clone(),
                }),
        );
        // Match the existing save-time duplicate rule, not the fuzzy search results.
        if !draft.is_empty()
            && !self
                .categories
                .iter()
                .any(|category| category.name.eq_ignore_ascii_case(draft))
        {
            choices.push(QuickCommandCategoryChoice::Create(draft.to_string()));
        }
        choices
    }

    pub(in crate::features) fn quick_editor_category_highlight(&self) -> usize {
        // Search and catalog changes reset the index before the next render.
        self.category_highlight
    }

    pub(in crate::features) fn quick_editor_category_scroll(&self) -> &ScrollHandle {
        &self.category_scroll
    }

    pub(in crate::features) fn quick_editor_category_trigger_focus(&self) -> &FocusHandle {
        &self.category_trigger_focus
    }

    fn reset_quick_editor_category_highlight(&mut self) {
        let selected = self.draft.category_id.as_deref();
        let index = if self.category_search_draft.trim().is_empty() {
            // The empty query prepends the uncategorized row.
            self.categories
                .iter()
                .position(|category| Some(category.id.as_str()) == selected)
                .map_or(0, |index| index + 1)
        } else {
            0
        };
        self.category_highlight = index;
        self.category_scroll.scroll_to_item(index);
    }

    pub(in crate::features) fn apply_quick_editor_category_search(&mut self, text: String) -> bool {
        if self.category_search_draft == text {
            return false;
        }
        self.category_search_draft = text;
        self.reset_quick_editor_category_highlight();
        true
    }

    pub(in crate::features) fn highlight_quick_editor_category(&mut self, index: usize) -> bool {
        if !self.category_picker_open
            || self.category_highlight == index
            || index >= self.quick_editor_category_choices().len()
        {
            return false;
        }
        self.category_highlight = index;
        self.category_scroll.scroll_to_item(index);
        true
    }

    pub(in crate::features) fn move_quick_editor_category_highlight(&mut self, down: bool) -> bool {
        let current = self.quick_editor_category_highlight();
        let next = if down {
            current.saturating_add(1)
        } else {
            current.saturating_sub(1)
        };
        self.highlight_quick_editor_category(next)
    }

    pub(in crate::features) fn commit_quick_editor_category_choice(
        &mut self,
        index: usize,
    ) -> bool {
        if !self.category_picker_open {
            return false;
        }
        let Some(choice) = self.quick_editor_category_choices().into_iter().nth(index) else {
            return false;
        };
        let (category_id, category_draft) = match choice {
            QuickCommandCategoryChoice::Uncategorized => (None, String::new()),
            QuickCommandCategoryChoice::Existing { id, .. } => (Some(id), String::new()),
            QuickCommandCategoryChoice::Create(name) => (None, name),
        };
        self.set_quick_editor_category(category_id, category_draft);
        true
    }

    pub(in crate::features) fn set_quick_editor_category_picker_open(
        &mut self,
        open: bool,
    ) -> bool {
        if self.category_picker_open == open {
            return false;
        }
        self.category_picker_open = open;
        if !open {
            self.category_search_draft.clear();
        }
        if open {
            self.icon_picker_open = false;
        }
        self.reset_quick_editor_category_highlight();
        true
    }

    pub(in crate::features) fn quick_editor_icon_picker_is_open(&self) -> bool {
        self.icon_picker_open
    }

    pub(in crate::features) fn set_quick_editor_icon_picker_open(&mut self, open: bool) -> bool {
        if self.icon_picker_open == open {
            return false;
        }
        self.icon_picker_open = open;
        if open {
            self.category_picker_open = false;
        }
        true
    }

    pub(in crate::features) fn apply_quick_editor_input(
        &mut self,
        field: QuickCommandEditorField,
        text: String,
    ) -> bool {
        if field == QuickCommandEditorField::Category {
            let changed = self.apply_quick_editor_category_search(text);
            if changed {
                let editor = &mut self.draft;
                editor.focused_field = field;
                editor.error = None;
                editor.error_field = None;
            }
            return changed;
        }
        let editor = &mut self.draft;
        editor.focused_field = field;
        match field {
            QuickCommandEditorField::Label => editor.label = text,
            QuickCommandEditorField::Command => editor.command = text,
            QuickCommandEditorField::Shortcut => editor.shortcut = text,
            QuickCommandEditorField::Description => editor.description = text,
            QuickCommandEditorField::SegmentedInterval => {
                editor.segmented_send_interval_input = text
            }
            QuickCommandEditorField::Category => unreachable!(),
        }
        editor.error = None;
        editor.error_field = None;
        true
    }

    pub(in crate::features) fn set_quick_editor_category(
        &mut self,
        category_id: Option<String>,
        category_draft: String,
    ) {
        let editor = &mut self.draft;
        editor.category_id = category_id;
        editor.category_draft = category_draft;
        editor.error = None;
        editor.error_field = None;
        self.category_search_draft.clear();
        self.category_picker_open = false;
    }

    pub(in crate::features) fn set_quick_editor_color(&mut self, color_tag: Option<String>) {
        let editor = &mut self.draft;
        editor.color_tag = color_tag;
        editor.icon_tag = None;
        editor.error = None;
        editor.error_field = None;
        self.icon_picker_open = false;
    }

    pub(in crate::features) fn set_quick_editor_icon(&mut self, icon_tag: Option<String>) {
        let editor = &mut self.draft;
        editor.icon_tag = icon_tag;
        if editor.icon_tag.is_some() {
            editor.color_tag = None;
        }
        editor.error = None;
        editor.error_field = None;
        self.icon_picker_open = false;
    }

    pub(in crate::features) fn toggle_quick_editor_pinned(&mut self) {
        let editor = &mut self.draft;
        editor.pinned = !editor.pinned;
        editor.error = None;
        editor.error_field = None;
    }

    pub(in crate::features) fn set_quick_editor_execution_mode(&mut self, mode: &str) {
        let editor = &mut self.draft;
        editor.execution_mode = match mode {
            "append" => "append",
            "segmented" => "segmented",
            _ => "execute",
        }
        .to_string();
        editor.error = None;
        editor.error_field = None;
    }

    pub(in crate::features) fn set_quick_editor_segmented_mode(
        &mut self,
        mode: nyaterm_core::QuickCommandSegmentedSendMode,
    ) -> &str {
        let editor = &mut self.draft;
        editor.segmented_send_mode = mode;
        editor.segmented_send_interval_input =
            nyaterm_core::send_command::format_interval_ms(mode.default_interval_ms());
        editor.error = None;
        editor.error_field = None;
        &editor.segmented_send_interval_input
    }

    pub(in crate::features) fn set_quick_editor_error(
        &mut self,
        error: String,
        field: Option<QuickCommandEditorField>,
    ) {
        let editor = &mut self.draft;
        editor.error = Some(error);
        editor.error_field = field;
        if let Some(field) = field {
            editor.focused_field = field;
        }
    }
}
