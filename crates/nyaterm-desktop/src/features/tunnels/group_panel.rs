//! One draft and one input subscription per mounted group dialog.
use gpui::{Context, Entity, IntoElement as _, Render, Window};
use nyaterm_tunnels_gpui::common::render_network_group_editor;
use nyaterm_tunnels_gpui::editor::{
    invalidate_group, set_network_group_editor_error, set_network_group_editor_name,
};
use nyaterm_ui::{NyaInputShell, NyaInputState, sizing::UiMetrics};

use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use crate::models::{NetworkGroupEditorState, NetworkTab};
use crate::theme::ThemePalette;

const NAME: &str = "network.group-editor.name";

pub(super) struct NetworkGroupPanel {
    draft: Option<NetworkGroupEditorState>,
    controls: LocalForm,
    palette: ThemePalette,
    metrics: UiMetrics,
    autofocus: bool,
    pub(super) dialog: Option<nyaterm_ui::NyaDialogHandle>,
}

impl NetworkGroupPanel {
    pub(super) fn new(
        draft: NetworkGroupEditorState,
        palette: ThemePalette,
        metrics: UiMetrics,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = LocalForm::default();
        controls.input(
            NAME.into(),
            &draft.name,
            TextInputSetup::default(),
            |panel: &mut Self, name, cx| {
                let had_error = panel
                    .draft
                    .as_ref()
                    .is_some_and(|draft| draft.error.is_some());
                if set_network_group_editor_name(&mut panel.draft, name.to_owned()) && had_error {
                    cx.notify();
                }
            },
            cx,
        );
        Self {
            draft: Some(draft),
            controls,
            palette,
            metrics,
            autofocus: true,
            dialog: None,
        }
    }

    pub(super) fn sync_appearance(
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

    pub(super) fn field(&self) -> Option<Entity<NyaInputState>> {
        self.controls.field(NAME)
    }

    pub(super) fn submission(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(NetworkTab, Option<String>, String)> {
        if !self.dialog.as_ref()?.is_active() {
            return None;
        }
        let draft = self.draft.as_ref()?;
        let name = draft.name.trim();
        if name.is_empty() {
            self.fail("Group name is required".into(), cx);
            return None;
        }
        Some((draft.tab, draft.id.clone(), name.to_owned()))
    }

    pub(super) fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.is_active())
            && set_network_group_editor_error(&mut self.draft, message)
        {
            cx.notify();
        }
    }

    pub(super) fn invalidate(&mut self, tab: NetworkTab, id: &str, cx: &mut Context<Self>) {
        if invalidate_group(&mut self.draft, tab, id) {
            self.controls.discard(cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(super) fn draft(&self) -> Option<&NetworkGroupEditorState> {
        self.draft.as_ref()
    }
}

impl Render for NetworkGroupPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let Some(draft) = &self.draft else {
            return gpui::div().into_any_element();
        };
        let field = self.field().expect("an active draft owns its name field");
        if std::mem::take(&mut self.autofocus) {
            let weak = field.downgrade();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
            });
        }
        render_network_group_editor(
            self.palette,
            NyaInputShell::new(NAME, &field)
                .metrics(self.metrics)
                .into_any_element(),
            draft.error.clone(),
        )
    }
}
