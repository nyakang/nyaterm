//! The name input is the only editable copy of the category name.
use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use gpui::{App, Context, Entity, IntoElement as _, Render, Window};
use nyaterm_core::{
    QuickCommandCategory,
    models::quick_commands::category_edit::{CategoryEdit, CategoryEditError},
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaInputShell, NyaInputState, ThemePalette, sizing::UiMetrics};

pub(super) fn error_message(error: CategoryEditError) -> String {
    match error {
        CategoryEditError::Empty => t!("quickCommands.categoryNameRequired"),
        CategoryEditError::Duplicate => t!("quickCommands.categoryNameDuplicated"),
        CategoryEditError::Missing => t!("quickCommands.categoryUnavailable"),
    }
    .to_string()
}

pub(in crate::features) struct QuickCategoryPanel {
    pub(super) dialog: Option<nyaterm_ui::NyaDialogHandle>,
    edit: CategoryEdit,
    original_name: String,
    parent_name: Option<String>,
    controls: LocalForm,
    error: Option<String>,
    palette: ThemePalette,
    metrics: UiMetrics,
}

fn input_id(edit: &CategoryEdit) -> &'static str {
    match edit {
        CategoryEdit::Create { .. } => "quick-command.category-create",
        CategoryEdit::Rename { .. } => "quick-command.category-rename",
    }
}

impl QuickCategoryPanel {
    pub(super) fn new(
        edit: CategoryEdit,
        original_name: String,
        parent_name: Option<String>,
        palette: ThemePalette,
        metrics: UiMetrics,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = LocalForm::default();
        controls.input(
            input_id(&edit).into(),
            &original_name,
            TextInputSetup::placeholder(t!("quickCommands.categoryName")),
            |panel: &mut Self, _, cx| {
                if panel.error.take().is_some() {
                    cx.notify();
                }
            },
            cx,
        );
        Self {
            dialog: None,
            edit,
            original_name,
            parent_name,
            controls,
            error: None,
            palette,
            metrics,
        }
    }

    pub(in crate::features) fn field(&self) -> Option<Entity<NyaInputState>> {
        self.controls.field(input_id(&self.edit))
    }

    pub(in crate::features) fn sync_appearance(
        &mut self,
        palette: ThemePalette,
        metrics: UiMetrics,
        cx: &mut Context<Self>,
    ) {
        if self.palette != palette || self.metrics != metrics {
            self.palette = palette;
            self.metrics = metrics;
            cx.notify();
        }
    }

    pub(super) fn validated(
        &mut self,
        categories: &[QuickCommandCategory],
        cx: &mut Context<Self>,
    ) -> Option<(CategoryEdit, String, String)> {
        if !self.dialog.as_ref()?.is_active() {
            return None;
        }
        let value = self.field()?.read(cx).value(cx);
        let name = match self.edit.validate(categories, &value) {
            Ok(name) => name.to_owned(),
            Err(error) => {
                self.error = Some(error_message(error));
                cx.notify();
                return None;
            }
        };
        let status = match &self.edit {
            CategoryEdit::Create { .. } => format!("quick command category '{name}' created"),
            CategoryEdit::Rename { .. } => format!(
                "quick command category '{}' renamed to '{name}'",
                self.original_name
            ),
        };
        Some((self.edit.clone(), name, status))
    }

    pub(super) fn discard(&mut self, cx: &mut App) {
        self.controls.discard(cx);
    }

    #[cfg(test)]
    pub(in crate::features) fn edit(&self) -> &CategoryEdit {
        &self.edit
    }
    #[cfg(test)]
    pub(in crate::features) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl Render for QuickCategoryPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        let Some(field) = self.field() else {
            return gpui::div().into_any_element();
        };
        let hint = match &self.edit {
            CategoryEdit::Rename { .. } => None,
            CategoryEdit::Create { .. } => Some(match &self.parent_name {
                Some(name) => {
                    t!("quickCommands.newCategoryParentHint", category = name).to_string()
                }
                None => t!("quickCommands.newCategoryRootHint").to_string(),
            }),
        };
        nyaterm_commands_gpui::editor::category_name_dialog(
            self.palette,
            NyaInputShell::new(input_id(&self.edit), &field)
                .metrics(self.metrics)
                .into_any_element(),
            hint,
            self.error.clone(),
        )
    }
}
