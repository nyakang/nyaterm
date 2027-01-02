//! Local selections belong to the preview. Only requests that require the
//! current sync session cross the entity boundary.
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui::{
    Context, EventEmitter, IntoElement, Render, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;

use super::{
    CloudSyncPreviewAction as Action, CloudSyncPreviewHandler, CloudSyncPreviewProps,
    SyncConflictView, SyncPreviewView, conflict_signature, render_cloud_sync_preview,
};
use crate::forms::settings_button;

#[derive(PartialEq)]
pub struct PreviewSnapshot {
    pub generation: u64,
    pub palette: ThemePalette,
    pub actions_enabled: bool,
    pub code_font_family: SharedString,
    pub locale: SharedString,
    pub summary: Option<Rc<SyncPreviewView>>,
}

pub struct PreviewRequest {
    pub generation: u64,
    pub has_preview: bool,
    pub command: PreviewCommand,
}

#[derive(PartialEq, Eq)]
pub enum PreviewCommand {
    Run,
    Cancel,
    Apply,
    Restore,
    Manage,
    Resolve(Vec<(usize, usize)>),
}

#[derive(Default)]
struct StagedChoices {
    selection: BTreeSet<usize>,
    choices: BTreeMap<usize, usize>,
    rows_visible: bool,
    technical: bool,
}

impl StagedChoices {
    fn select(&mut self, index: usize, checked: bool) {
        if checked {
            self.selection.insert(index);
        } else {
            self.selection.remove(&index);
            self.choices.remove(&index);
        }
    }

    fn clear(&mut self) {
        self.selection.clear();
        self.choices.clear();
    }

    fn choose(&mut self, index: usize, candidate: usize) {
        self.selection.insert(index);
        self.choices.insert(index, candidate);
    }

    fn keep(&mut self, conflicts: &[SyncConflictView], local: bool) {
        for conflict in conflicts {
            if !self.selection.contains(&conflict.index) {
                continue;
            }
            let candidate = if local {
                conflict.local_candidate
            } else {
                let mut remote = (0..conflict.choices.len())
                    .filter(|index| Some(*index) != conflict.local_candidate);
                remote.next().filter(|_| remote.next().is_none())
            };
            if let Some(candidate) = candidate {
                self.choices.insert(conflict.index, candidate);
            }
        }
    }

    fn edit(&mut self, action: Action, conflicts: &[SyncConflictView]) -> Option<PreviewCommand> {
        match action {
            Action::Restore => return Some(PreviewCommand::Restore),
            Action::Manage => return Some(PreviewCommand::Manage),
            Action::Technical => self.technical = !self.technical,
            Action::RunPreview => return Some(PreviewCommand::Run),
            Action::Cancel => return Some(PreviewCommand::Cancel),
            Action::ApplyPreview => {
                return self.choices.is_empty().then_some(PreviewCommand::Apply);
            }
            Action::ApplyStaged => {
                return (!self.choices.is_empty()).then(|| {
                    PreviewCommand::Resolve(
                        self.choices
                            .iter()
                            .map(|(&index, &candidate)| (index, candidate))
                            .collect(),
                    )
                });
            }
            Action::SelectAll(true, total) => {
                self.selection
                    .extend(conflicts.iter().take(total).map(|conflict| conflict.index));
            }
            Action::SelectAll(false, _) | Action::ClearSelection => self.clear(),
            Action::KeepLocal => self.keep(conflicts, true),
            Action::KeepRemote => self.keep(conflicts, false),
            Action::ToggleDetails => self.rows_visible = !self.rows_visible,
            Action::ToggleGroup(members, checked) => {
                for index in members {
                    self.select(index, checked);
                }
            }
            Action::ApplyGroupChoice(members) => {
                for (index, candidate) in members {
                    self.choose(index, candidate);
                }
            }
            Action::ToggleRow(index, checked) => self.select(index, checked),
            Action::ToggleRowChoice(index, candidate) => {
                if self.choices.get(&index) == Some(&candidate) {
                    self.choices.remove(&index);
                } else {
                    self.choose(index, candidate);
                }
            }
        }
        None
    }
}

#[derive(Default)]
pub struct CloudSyncPreviewPanel {
    snapshot: Option<PreviewSnapshot>,
    revision: u64,
    identity: Option<(u64, u64)>,
    staged: StagedChoices,
    search: Option<(gpui::Entity<nyaterm_ui::NyaInputState>, gpui::Subscription)>,
}

impl EventEmitter<PreviewRequest> for CloudSyncPreviewPanel {}

impl CloudSyncPreviewPanel {
    /// Hiding the section releases its data and invalidates old controls.
    /// Returning to the same preview restores staged decisions.
    pub fn present(&mut self, next: Option<PreviewSnapshot>, cx: &mut Context<Self>) {
        if self.snapshot == next {
            return;
        }
        if let Some(snapshot) = &next {
            let identity = snapshot
                .summary
                .as_ref()
                .map(|summary| (snapshot.generation, conflict_signature(&summary.conflicts)));
            if self.identity != identity {
                self.staged.clear();
                self.identity = identity;
            }
        }
        self.search = next
            .as_ref()
            .and_then(|s| s.summary.as_ref())
            .filter(|s| s.needs_setup.len() + s.deferred_resources.len() > 6)
            .map(|_| {
                let search = cx.new(|cx| {
                    nyaterm_ui::NyaInputState::new(cx, "").placeholder(t!("settings.search"))
                });
                let subscription =
                    cx.subscribe(&search, |_, _, event: &nyaterm_ui::NyaInputEvent, cx| {
                        if matches!(event, nyaterm_ui::NyaInputEvent::Changed(_)) {
                            cx.notify()
                        }
                    });
                (search, subscription)
            });
        self.staged.technical = false;
        self.revision = self.revision.wrapping_add(1);
        self.snapshot = next;
        cx.notify();
    }

    fn handle(&mut self, revision: u64, action: Action, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if revision != self.revision {
            return;
        }
        let conflicts = snapshot
            .summary
            .as_ref()
            .map(|summary| summary.conflicts.as_slice())
            .unwrap_or_default();
        if let Some(command) = self.staged.edit(action, conflicts) {
            if !snapshot.actions_enabled && command != PreviewCommand::Cancel {
                return;
            }
            if snapshot.summary.is_none() && command != PreviewCommand::Run {
                return;
            }
            cx.emit(PreviewRequest {
                generation: snapshot.generation,
                has_preview: snapshot.summary.is_some(),
                command,
            });
        } else {
            cx.notify();
        }
    }
}

impl Render for CloudSyncPreviewPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = &self.snapshot else {
            return div().into_any_element();
        };
        let panel = cx.weak_entity();
        let revision = self.revision;
        let handler: CloudSyncPreviewHandler = Rc::new(move |action, _, cx| {
            let _ = panel.update(cx, |panel, cx| panel.handle(revision, action, cx));
        });
        let Some(summary) = snapshot.summary.as_ref() else {
            let palette = snapshot.palette;
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .py_1()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .line_height(nyaterm_ui::typography::UI_CAPTION_LINE)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("settings.syncPreviewHint")),
                )
                .child(
                    div().flex_none().child(
                        settings_button(
                            "sync-v3-preview",
                            t!("settings.syncNow"),
                            move |_, window, cx| {
                                handler(Action::RunPreview, window, cx);
                            },
                        )
                        .variant(nyaterm_ui::NyaButtonVariant::Primary)
                        .disabled(!snapshot.actions_enabled),
                    ),
                )
                .into_any_element();
        };
        render_cloud_sync_preview(CloudSyncPreviewProps {
            palette: snapshot.palette,
            pane_height: f32::from(window.viewport_size().height),
            actions_enabled: snapshot.actions_enabled,
            summary,
            selection: &self.staged.selection,
            choices: &self.staged.choices,
            rows_visible: self.staged.rows_visible,
            technical: self.staged.technical,
            search: self
                .search
                .as_ref()
                .map(|(input, _)| (input, input.read(cx).value(cx).to_lowercase())),
            code_font_family: snapshot.code_font_family.clone(),
            on_action: handler,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Action, CloudSyncPreviewPanel, PreviewCommand, PreviewSnapshot, StagedChoices,
        SyncConflictView, SyncPreviewView,
    };
    use gpui::{AppContext as _, TestAppContext};
    use std::rc::Rc;

    fn conflict(index: usize, local: Option<usize>, count: usize) -> SyncConflictView {
        SyncConflictView {
            index,
            field: format!("field-{index}"),
            choices: (0..count).map(|n| format!("label-{n}")).collect(),
            candidate_ids: (0..count).map(|n| format!("id-{n}")).collect(),
            operation_ids: vec!["operation".into()],
            local_candidate: local,
        }
    }

    #[test]
    fn bulk_choices_skip_ambiguous_candidates_and_only_apply_checked_rows() {
        let rows = [
            conflict(4, Some(1), 2),
            conflict(2, Some(0), 3),
            conflict(0, None, 2),
        ];
        let mut staged = StagedChoices::default();
        staged.edit(Action::SelectAll(true, rows.len()), &rows);
        staged.edit(Action::KeepLocal, &rows);
        assert_eq!(staged.choices, [(2, 0), (4, 1)].into());
        staged.edit(Action::KeepRemote, &rows);
        assert_eq!(staged.choices, [(2, 0), (4, 0)].into());
        staged.edit(Action::ToggleGroup(vec![2, 4], false), &rows);
        assert_eq!(staged.selection, [0].into());
        assert!(staged.choices.is_empty());
        staged.edit(Action::ApplyGroupChoice(vec![(4, 1), (0, 1)]), &rows);
        assert!(staged.edit(Action::ApplyPreview, &rows).is_none());
        assert!(
            staged.edit(Action::ApplyStaged, &rows)
                == Some(PreviewCommand::Resolve(vec![(0, 1), (4, 1)]))
        );
        staged.edit(Action::ToggleRowChoice(4, 1), &rows);
        assert!(staged.selection.contains(&4));
        assert_eq!(staged.choices, [(0, 1)].into());
        staged.edit(Action::ClearSelection, &rows);
        assert!(staged.selection.is_empty());
        assert!(staged.edit(Action::ApplyStaged, &rows).is_none());
    }

    fn snapshot(generation: u64, operation: &str) -> PreviewSnapshot {
        let mut row = conflict(1, Some(0), 2);
        row.operation_ids[0] = operation.to_owned();
        PreviewSnapshot {
            generation,
            palette: nyaterm_ui::theme_palette("github-dark"),
            code_font_family: "Mono".into(),
            locale: "en".into(),
            actions_enabled: true,
            summary: Some(Rc::new(SyncPreviewView {
                local_edits: 0,
                resources: 1,
                categories: vec![],
                browser_upgrade: false,
                migration: false,
                can_restore: false,
                needs_setup: vec![],
                deferred_resources: vec![],
                deferred: vec![],
                conflicts: vec![row],
            })),
        }
    }

    #[test]
    fn staged_choices_survive_hiding_but_are_scoped_to_generation_and_operations() {
        let mut cx = TestAppContext::single();
        let panel = cx.new(|_| CloudSyncPreviewPanel::default());
        cx.update_entity(&panel, |panel, cx| {
            panel.present(Some(snapshot(1, "a")), cx);
            let old = panel.revision;
            panel.handle(old, Action::ToggleRowChoice(1, 0), cx);
            panel.present(Some(snapshot(1, "a")), cx);
            assert_eq!(panel.revision, old);
            panel.present(None, cx);
            panel.handle(old, Action::ClearSelection, cx);
            panel.present(Some(snapshot(1, "a")), cx);
            panel.handle(old, Action::ClearSelection, cx);
            assert_eq!(panel.staged.choices, [(1, 0)].into());
            panel.present(Some(snapshot(1, "b")), cx);
            assert!(panel.staged.choices.is_empty());
            panel.handle(panel.revision, Action::ToggleRowChoice(1, 0), cx);
            panel.present(Some(snapshot(2, "b")), cx);
            assert!(panel.staged.selection.is_empty());
            assert!(panel.staged.choices.is_empty());
        });
    }
}
