use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::SettingsTab;
use gpui::{AppContext as _, Context, Entity, Subscription};
use nyaterm_settings_gpui::sections::cloud_sync_preview::{
    CloudSyncPreviewPanel, PreviewCommand, PreviewRequest, PreviewSnapshot,
    SyncCategoryPreviewView, SyncConflictView, SyncPreviewView,
};

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn create_sync_preview(
        cx: &mut Context<Self>,
    ) -> (Entity<CloudSyncPreviewPanel>, Subscription) {
        let panel = cx.new(|_| CloudSyncPreviewPanel::default());
        let subscription = cx.subscribe(&panel, |this, _, request: &PreviewRequest, cx| {
            this.with_app(cx, |app, cx| {
                if !app.settings.has_settings_draft()
                    || app.shell.settings_active_tab() != SettingsTab::SyncBackup
                    || app.cloud_sync.preview_generation() != request.generation
                    || app.cloud_sync.has_preview() != request.has_preview
                {
                    return;
                }
                match &request.command {
                    PreviewCommand::Run => app.run_cloud_sync_v3_preview(cx),
                    PreviewCommand::Cancel => app.cancel_manual_preview(cx),
                    PreviewCommand::Restore => app.restore_cloud_sync_preview(cx),
                    PreviewCommand::Manage => {
                        let panel = app.settings_panel.clone();
                        cx.defer(move |cx| {
                            panel.update(cx, |panel, cx| {
                                panel.reveal_sync_section("settings.syncSelectionTitle", cx)
                            })
                        });
                    }
                    PreviewCommand::Apply => app.apply_cloud_sync_v3_preview(cx),
                    PreviewCommand::Resolve(decisions) => {
                        app.resolve_cloud_sync_v3_preview_batch(decisions.clone(), cx)
                    }
                }
            });
        });
        (panel, subscription)
    }

    pub(in crate::features::pages::settings) fn deliver_sync_preview(
        &self,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let cloud = &snapshot.cloud_sync;
        let active =
            snapshot.draft_open && snapshot.active_tab == SettingsTab::SyncBackup && cloud.causal;
        let next = active.then(|| PreviewSnapshot {
            generation: cloud.preview_generation,
            palette: snapshot.chrome.palette,
            code_font_family: crate::features::shell::gpui_code_font_family().into(),
            locale: nyaterm_i18n::current_locale().into(),
            actions_enabled: self.sync_actions_enabled()
                && cloud.enabled
                && !cloud.selection.is_empty(),
            summary: cloud.v4_preview.clone(),
        });
        self.sync_preview
            .update(cx, |panel, cx| panel.present(next, cx));
    }

    pub(super) fn sync_actions_enabled(&self) -> bool {
        let cloud = self.cloud_sync_view();
        self.cloud_sync_form_enabled()
            && !self.settings_draft_dirty()
            && cloud.validation_key.is_none()
            && !self.settings.snapshot_password_prompt_active()
            && !self.settings.config_path_prompt_active()
            && !cloud.job_running
    }

    pub(in crate::features::pages::settings) fn preview_view(
        summary: &crate::features::sync::V4PreviewSummary,
    ) -> SyncPreviewView {
        SyncPreviewView {
            can_restore: summary.can_restore,
            needs_setup: {
                let mut rows = summary
                    .needs_setup
                    .iter()
                    .map(|issue| {
                        format!(
                            "{} · {}",
                            nyaterm_i18n::t!(issue.reason.label_key()),
                            issue.name
                        )
                    })
                    .collect::<Vec<_>>();
                rows.sort();
                rows
            },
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
            deferred_resources: summary
                .deferred_resources
                .iter()
                .map(|(category, name)| {
                    let label = super::selection::label(*category);
                    name.as_ref()
                        .map_or_else(|| label.to_string(), |name| format!("{label} · {name}"))
                })
                .collect(),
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
        }
    }
}
