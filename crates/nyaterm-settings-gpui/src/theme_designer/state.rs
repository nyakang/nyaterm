use nyaterm_core::themes::management::ThemeSettings;
use nyaterm_core::themes::{COLOR_FIELDS, ThemeConfig, contrast_ratio, is_builtin};
use nyaterm_ui::ThemePalette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeIntent {
    Toggle,
    Select(String),
    Copy(String),
    Import,
    Delete,
    Apply(bool),
    CloseSettings,
    Quit(usize),
    Reload,
}

/// Text contrast below this ratio is reported next to the preview.
pub const MIN_TEXT_CONTRAST: f32 = 4.5;

#[derive(Clone, Default, PartialEq)]
pub struct ThemeDesignerState {
    pub open: bool,
    pub submitting: bool,
    pub delete_confirmation: bool,
    pub close_confirmation: bool,
    pub restore_focus: bool,
    pub expected: Option<ThemeSettings>,
    pub draft: Option<ThemeConfig>,
    pub baseline: Option<ThemeConfig>,
    pub terminal_tab: bool,
    pub errors: Vec<String>,
    pub preview: Option<ThemePalette>,
    /// Set only when the ratio is below [`MIN_TEXT_CONTRAST`].
    pub ui_contrast: Option<f32>,
    pub terminal_contrast: Option<f32>,
    pub pending: Option<ThemeIntent>,
    pub message: String,
    pub generation: u64,
}

impl ThemeDesignerState {
    pub fn dirty(&self) -> bool {
        self.draft != self.baseline
    }

    /// Built-in themes are read-only; every custom draft is directly editable.
    pub fn editable(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|theme| !is_builtin(&theme.id))
    }

    /// A copy or import that has never been saved to the catalog.
    pub fn unsaved_new(&self) -> bool {
        self.draft.is_some() && self.baseline.is_none()
    }

    pub fn blocked(&self) -> bool {
        self.submitting
            || self.pending.is_some()
            || self.close_confirmation
            || self.delete_confirmation
    }

    pub fn load(&mut self, theme: ThemeConfig) {
        self.generation += 1;
        self.open = true;
        self.restore_focus = false;
        self.delete_confirmation = false;
        self.baseline = Some(theme.clone());
        self.draft = Some(theme);
        self.pending = None;
        self.message.clear();
        self.recompute();
    }

    pub fn reset(&mut self) {
        let generation = self.generation + 1;
        *self = Self {
            generation,
            ..Default::default()
        };
    }

    pub fn edit(&mut self, field: &str, value: String) {
        if self.submitting || !self.editable() {
            return;
        }
        let Some(theme) = self.draft.as_mut() else {
            return;
        };
        match field {
            "name" => theme.name = value,
            "label" => theme.label = value.chars().take(14).collect(),
            "swatch" => theme.swatch = value,
            path => {
                if let Some(field) = COLOR_FIELDS.iter().find(|f| f.path() == path) {
                    theme.set_color(*field, value);
                }
            }
        }
        self.generation += 1;
        self.recompute();
    }

    pub fn recompute(&mut self) {
        let Some(theme) = self.draft.as_ref() else {
            self.preview = None;
            self.ui_contrast = None;
            self.terminal_contrast = None;
            self.errors.clear();
            return;
        };
        self.errors = theme.validate();
        let low = |ratio: Option<f32>| ratio.filter(|ratio| *ratio < MIN_TEXT_CONTRAST);
        self.ui_contrast = low(contrast_ratio(&theme.colors.text, &theme.colors.bg));
        self.terminal_contrast = low(contrast_ratio(
            &theme.colors.terminal.foreground,
            &theme.colors.terminal.background,
        ));
        if self.errors.is_empty() {
            self.preview = Some(nyaterm_ui::palette_from_theme(theme));
        }
    }

    pub fn saved(&mut self) {
        self.baseline = self.draft.clone();
    }
}
