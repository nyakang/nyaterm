//! One draft and one input subscription per mounted group dialog.
use gpui::{Context, Entity, IntoElement as _, Render, Window};
use nyaterm_tunnels_gpui::common::render_network_group_editor;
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

pub(in crate::features) fn invalidate_group(
    draft: &mut Option<NetworkGroupEditorState>,
    tab: NetworkTab,
    id: &str,
) -> bool {
    draft
        .take_if(|draft| draft.tab == tab && draft.id.as_deref() == Some(id))
        .is_some()
}
/// Write the group draft's name.
pub(super) fn set_network_group_editor_name(
    group_editor: &mut Option<NetworkGroupEditorState>,
    text: String,
) -> bool {
    let Some(editor) = group_editor.as_mut() else {
        return false;
    };
    editor.name = text;
    editor.error = None;
    true
}

pub(super) fn set_network_group_editor_error(
    group_editor: &mut Option<NetworkGroupEditorState>,
    error: String,
) -> bool {
    let Some(editor) = group_editor.as_mut() else {
        return false;
    };
    editor.error = Some(error);
    true
}

#[cfg(test)]
mod tests {
    use super::{set_network_group_editor_error, set_network_group_editor_name};
    use crate::models::{NetworkGroupEditorState, NetworkTab};
    #[test]
    fn network_group_editor_name_updates_name_and_clears_error() {
        let mut group_editor = Some(NetworkGroupEditorState {
            tab: NetworkTab::Tunnels,
            id: Some("group-a".to_string()),
            name: "prod".to_string(),
            error: Some("stale validation".to_string()),
        });

        assert!(set_network_group_editor_name(
            &mut group_editor,
            "staging".to_string()
        ));

        let editor = group_editor.expect("network group editor remains open");
        assert_eq!(editor.name, "staging");
        assert_eq!(editor.error, None);
    }

    #[test]
    fn set_network_group_editor_error_updates_active_draft() {
        let mut group_editor = Some(NetworkGroupEditorState {
            tab: NetworkTab::Proxies,
            id: None,
            name: String::new(),
            error: None,
        });

        assert!(set_network_group_editor_error(
            &mut group_editor,
            "Group name is required".to_string()
        ));

        assert_eq!(
            group_editor.and_then(|editor| editor.error),
            Some("Group name is required".to_string())
        );
    }
}
