use std::rc::Rc;

use gpui::{AnyElement, Context, IntoElement, div, prelude::*};
use nyaterm_i18n::t;
use nyaterm_settings_gpui::forms::settings_button;
use nyaterm_settings_gpui::sections::cloud_sync_preview::{
    CloudSyncPreviewAction, CloudSyncPreviewProps, SyncCategoryPreviewView, SyncConflictView,
    SyncPreviewView, conflict_signature, render_cloud_sync_preview,
};

use crate::features::pages::settings::panel::SettingsPanel;

impl SettingsPanel {
    pub(super) fn cloud_sync_preview(
        &mut self,
        actions_enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let generation = self.cloud_sync.preview_generation;
        if self.sync_preview_generation != generation {
            self.sync_preview_generation = generation;
            self.cloud_sync_conflict_selection.clear();
            self.cloud_sync_conflict_choices.clear();
        }
        let Some(summary) = self.cloud_sync.v4_preview.clone() else {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .items_start()
                .child(div().text_sm().child(t!("settings.syncPreviewHint")))
                .child(
                    settings_button(
                        "sync-v3-preview",
                        t!("settings.syncNow"),
                        cx.listener(move |this, _, _, cx| {
                            this.with_app(cx, move |app, cx| {
                                if app.cloud_sync.preview_generation() == generation
                                    && !app.cloud_sync.has_preview()
                                {
                                    app.run_cloud_sync_v3_preview(cx);
                                }
                            });
                        }),
                    )
                    .variant(nyaterm_ui::NyaButtonVariant::Primary)
                    .disabled(!actions_enabled),
                )
                .into_any_element();
        };
        let preview = SyncPreviewView {
            resources: summary.resources,
            local_edits: summary.local_edits,
            categories: summary
                .categories
                .iter()
                .map(|category| SyncCategoryPreviewView {
                    label: super::selection::label(category.category).to_string(),
                    resources: category.resources,
                    added: category.added,
                    modified: category.modified,
                    deleted: category.deleted,
                    deferred: category.deferred,
                    conflicts: category.conflicts,
                })
                .collect(),
            browser_upgrade: summary.browser_upgrade,
            migration: summary.migration,
            deferred: summary.deferred.clone(),
            conflicts: summary
                .conflicts
                .iter()
                .map(|conflict| SyncConflictView {
                    index: conflict.index,
                    field: conflict.field.clone(),
                    choices: conflict.choices.clone(),
                    candidate_ids: conflict.candidate_ids.clone(),
                    operation_ids: conflict.operation_ids.clone(),
                    local_candidate: conflict.local_candidate,
                })
                .collect(),
        };
        let signature = conflict_signature(&preview.conflicts);
        if self.cloud_sync_conflict_signature != signature {
            self.cloud_sync_conflict_signature = signature;
            self.cloud_sync_conflict_selection.clear();
            self.cloud_sync_conflict_choices.clear();
        }
        let conflicts_for_actions = summary.conflicts.clone();
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: CloudSyncPreviewAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let conflicts = conflicts_for_actions.clone();
                let _ = panel.update(cx, |panel, cx| match action {
                    CloudSyncPreviewAction::RunPreview => {
                        panel.with_app(cx, move |app, cx| {
                            if app.cloud_sync.preview_generation() == generation {
                                app.run_cloud_sync_v3_preview(cx);
                            }
                        });
                    }
                    CloudSyncPreviewAction::Cancel => {
                        panel.with_app(cx, move |app, cx| {
                            if app.cloud_sync.preview_generation() == generation {
                                app.cancel_manual_preview(cx);
                            }
                        });
                    }
                    CloudSyncPreviewAction::SelectAll(checked, total) => {
                        if checked {
                            for conflict in conflicts.iter().take(total) {
                                panel.cloud_sync_conflict_selection.insert(conflict.index);
                            }
                        } else {
                            panel.cloud_sync_conflict_selection.clear();
                            panel.cloud_sync_conflict_choices.clear();
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ClearSelection => {
                        panel.cloud_sync_conflict_selection.clear();
                        panel.cloud_sync_conflict_choices.clear();
                        cx.notify();
                    }
                    CloudSyncPreviewAction::KeepLocal => {
                        for conflict in &conflicts {
                            let Some(candidate) = conflict.local_candidate else {
                                continue;
                            };
                            if panel
                                .cloud_sync_conflict_selection
                                .contains(&conflict.index)
                            {
                                panel
                                    .cloud_sync_conflict_choices
                                    .insert(conflict.index, candidate);
                            }
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::KeepRemote => {
                        for conflict in &conflicts {
                            if !panel
                                .cloud_sync_conflict_selection
                                .contains(&conflict.index)
                            {
                                continue;
                            }
                            let remote_candidates = (0..conflict.choices.len())
                                .filter(|index| Some(*index) != conflict.local_candidate)
                                .collect::<Vec<_>>();
                            if remote_candidates.len() == 1 {
                                panel
                                    .cloud_sync_conflict_choices
                                    .insert(conflict.index, remote_candidates[0]);
                            }
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ToggleDetails => {
                        panel.cloud_sync_conflict_rows_visible =
                            !panel.cloud_sync_conflict_rows_visible;
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ToggleGroup(members, checked) => {
                        if checked {
                            for index in members {
                                panel.cloud_sync_conflict_selection.insert(index);
                            }
                        } else {
                            for index in members {
                                panel.cloud_sync_conflict_selection.remove(&index);
                                panel.cloud_sync_conflict_choices.remove(&index);
                            }
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ApplyGroupChoice(members) => {
                        for (index, candidate) in members {
                            panel.cloud_sync_conflict_selection.insert(index);
                            panel.cloud_sync_conflict_choices.insert(index, candidate);
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ToggleRow(index, checked) => {
                        if checked {
                            panel.cloud_sync_conflict_selection.insert(index);
                        } else {
                            panel.cloud_sync_conflict_selection.remove(&index);
                            panel.cloud_sync_conflict_choices.remove(&index);
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ToggleRowChoice(index, candidate) => {
                        if panel.cloud_sync_conflict_choices.get(&index).copied() == Some(candidate)
                        {
                            panel.cloud_sync_conflict_choices.remove(&index);
                        } else {
                            panel.cloud_sync_conflict_choices.insert(index, candidate);
                            panel.cloud_sync_conflict_selection.insert(index);
                        }
                        cx.notify();
                    }
                    CloudSyncPreviewAction::ApplyStaged(decisions) => {
                        panel.with_app(cx, move |app, cx| {
                            if app.cloud_sync.preview_generation() == generation {
                                app.resolve_cloud_sync_v3_preview_batch(decisions, cx)
                            }
                        });
                    }
                    CloudSyncPreviewAction::ApplyPreview => {
                        if panel.cloud_sync_conflict_choices.is_empty() {
                            panel.with_app(cx, move |app, cx| {
                                if app.cloud_sync.preview_generation() == generation {
                                    app.apply_cloud_sync_v3_preview(cx);
                                }
                            });
                        }
                    }
                });
            },
        );

        render_cloud_sync_preview(CloudSyncPreviewProps {
            palette,
            pane_height: self.pane_height,
            actions_enabled,
            summary: &preview,
            selection: &self.cloud_sync_conflict_selection,
            choices: &self.cloud_sync_conflict_choices,
            rows_visible: self.cloud_sync_conflict_rows_visible,
            code_font_family: crate::features::shell::gpui_code_font_family().into(),
            on_action,
        })
    }
}
