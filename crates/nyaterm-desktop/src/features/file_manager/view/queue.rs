use gpui::{AnyElement, Context};
use nyaterm_file_browser_gpui::queue::{
    QueueAction, QueueActionHandler, QueueRow, QueueSnapshot, QueueStatus,
};
use rust_i18n::t;

use crate::features::file_manager::workspace::{FileManagerQueueFilter, FileManagerWorkspace};
use crate::features::pages::transfers::format_browser_file_size;
use crate::models::{TransferJobKind, TransferJobStatus};
use crate::theme::ThemePalette;

impl FileManagerWorkspace {
    pub(in crate::features) fn invalidate_queue(&mut self, cx: &mut Context<Self>) {
        self.queue_presentation.dirty = true;
        cx.notify();
    }

    fn refresh_queue_rows(&mut self, cx: &mut Context<Self>) {
        let jobs = self.read_app(cx, |app| {
            app.transfer
                .transfer_jobs()
                .iter()
                .filter_map(|job| {
                    let context = app.transfer.file_operation(&job.id).cloned();
                    (context.is_some() || self.show_all_jobs && job.is_user_transfer())
                        .then(|| (job.row_snapshot(), context))
                })
                .collect::<Vec<_>>()
        });
        let rows = jobs
            .into_iter()
            .map(|(job, context)| project_queue_row(job, context))
            .collect::<Vec<_>>();
        self.queue_presentation.positions = rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.id.clone(), index))
            .collect();
        let old_anchor = self
            .queue_presentation
            .rows
            .get(self.queue_visible_anchor())
            .map(|row| row.id.clone());
        self.queue_presentation.visible = rows
            .iter()
            .enumerate()
            .filter(|(_, job)| match self.queue_filter {
                FileManagerQueueFilter::All => true,
                FileManagerQueueFilter::Active => matches!(
                    job.status,
                    QueueStatus::Queued
                        | QueueStatus::Running
                        | QueueStatus::Paused
                        | QueueStatus::Cancelling
                ),
                FileManagerQueueFilter::Completed => job.status == QueueStatus::Completed,
                FileManagerQueueFilter::Failed => {
                    matches!(job.status, QueueStatus::Failed | QueueStatus::Cancelled)
                }
            })
            .map(|(index, _)| index)
            .collect();
        let offset = self.queue_presentation.scroll.logical_scroll_top();
        self.queue_presentation
            .scroll
            .reset(self.queue_presentation.visible.len());
        if let Some(index) = old_anchor.and_then(|id| {
            self.queue_presentation
                .visible
                .iter()
                .position(|&index| rows[index].id == id)
        }) {
            self.queue_presentation.scroll.scroll_to(gpui::ListOffset {
                item_ix: index,
                offset_in_item: offset.offset_in_item,
            });
        }
        self.queue_presentation.active_count = rows
            .iter()
            .filter(|row| {
                matches!(
                    row.status,
                    QueueStatus::Queued
                        | QueueStatus::Running
                        | QueueStatus::Paused
                        | QueueStatus::Cancelling
                )
            })
            .count();
        self.queue_presentation.failed_count = rows
            .iter()
            .filter(|row| row.status == QueueStatus::Failed)
            .count();
        self.queue_presentation.rows = rows;
        self.queue_presentation.dirty = false;
    }

    fn queue_visible_anchor(&self) -> usize {
        self.queue_presentation
            .visible
            .get(self.queue_presentation.scroll.logical_scroll_top().item_ix)
            .copied()
            .unwrap_or(usize::MAX)
    }

    pub(in crate::features) fn update_queue_progress(
        &mut self,
        rows: &[(
            crate::models::TransferJobRowSnapshot,
            Option<crate::features::transfers::file_operations::FileOperationContext>,
        )],
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for (row, context) in rows {
            if let Some(&index) = self.queue_presentation.positions.get(&row.id) {
                self.queue_presentation.rows[index] =
                    project_queue_row(row.clone(), context.clone());
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(super) fn queue_view(
        &mut self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.queue_presentation.dirty {
            self.refresh_queue_rows(cx);
        }
        let owner = cx.weak_entity();
        let handler: QueueActionHandler = std::rc::Rc::new(move |action, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                match action {
                    QueueAction::Toggle => {
                        this.queue_expanded = !this.queue_expanded;
                        this.save_layout(window, cx);
                    }
                    QueueAction::Filter(filter) => this.queue_filter = filter,
                    QueueAction::ToggleAll => this.show_all_jobs = !this.show_all_jobs,
                    QueueAction::Resize(y) => this.queue_resize = Some((y, this.queue_height)),
                    QueueAction::Pause(id, paused) => {
                        this.dispatch_app(window, cx, move |app, _, cx| {
                            if paused {
                                app.resume_transfer_job(&id, cx);
                            } else {
                                app.pause_transfer_job(&id, cx);
                            }
                        })
                    }
                    QueueAction::Cancel(id) => this.dispatch_app(window, cx, move |app, _, cx| {
                        app.cancel_transfer_job(&id, cx)
                    }),
                    QueueAction::Retry(id) => {
                        this.dispatch_app(window, cx, move |app, window, cx| {
                            app.retry_transfer_job(id, window, cx)
                        })
                    }
                }
                this.queue_presentation.dirty = true;
                cx.notify();
            });
        });
        nyaterm_file_browser_gpui::queue::queue_view_with_metrics(
            QueueSnapshot {
                row_count: self.queue_presentation.visible.len(),
                active_count: self.queue_presentation.active_count,
                failed_count: self.queue_presentation.failed_count,
                scroll: self.queue_presentation.scroll.clone(),
                expanded: self.queue_expanded,
                filter: self.queue_filter,
                show_all: self.show_all_jobs,
                height: self.queue_height,
            },
            palette,
            self.ui_metrics,
            handler,
            {
                let owner = cx.weak_entity();
                std::rc::Rc::new(move |index, cx| {
                    let owner = owner.upgrade()?;
                    let workspace = owner.read(cx);
                    workspace
                        .queue_presentation
                        .visible
                        .get(index)
                        .and_then(|&index| workspace.queue_presentation.rows.get(index))
                        .cloned()
                })
            },
        )
    }
}

fn project_queue_row(
    job: crate::models::TransferJobRowSnapshot,
    context: Option<crate::features::transfers::file_operations::FileOperationContext>,
) -> QueueRow {
    let (source_path, target_path) = match &job.kind {
        TransferJobKind::SendTo {
            source_path,
            target_path,
            ..
        } => (source_path.clone(), target_path.clone()),
        _ => (String::new(), String::new()),
    };
    let labels = context
        .as_ref()
        .map(|context| {
            format!(
                "{} · {} → {}",
                t!(context.action_key()),
                context.source_label,
                context.target_label
            )
        })
        .unwrap_or_default();
    let tooltip = format!("{labels}\n{source_path}\n{target_path}\n{}", job.detail);
    let progress = job
        .progress
        .as_ref()
        .map(|progress| {
            let transferred = format_browser_file_size(Some(progress.bytes_transferred));
            if let Some(total) = progress.total_bytes {
                format!(
                    "{transferred} / {} · {:.0}%",
                    format_browser_file_size(Some(total)),
                    progress.bytes_transferred.min(total) as f64 / total.max(1) as f64 * 100.
                )
            } else {
                format!("{transferred} · …")
            }
        })
        .unwrap_or_else(|| {
            if job.status == TransferJobStatus::Completed {
                format!(
                    "{} · 100%",
                    format_browser_file_size(job.summary.as_ref().map(|summary| summary.bytes))
                )
            } else {
                "…".into()
            }
        });
    let speed = if job.status == TransferJobStatus::Running {
        format!(
            "{}/s",
            format_browser_file_size(Some(job.speed_bytes_per_sec.max(0.) as u64))
        )
    } else {
        String::new()
    };
    let name = if job.display_name.is_empty() {
        job.detail.clone()
    } else {
        job.display_name.clone()
    };
    QueueRow {
        id: job.id,
        detail: job.detail,
        name,
        tooltip,
        labels,
        progress,
        speed,
        status: match job.status {
            TransferJobStatus::Queued => QueueStatus::Queued,
            TransferJobStatus::Running => QueueStatus::Running,
            TransferJobStatus::Paused => QueueStatus::Paused,
            TransferJobStatus::Cancelling => QueueStatus::Cancelling,
            TransferJobStatus::Completed => QueueStatus::Completed,
            TransferJobStatus::Failed => QueueStatus::Failed,
            TransferJobStatus::Cancelled => QueueStatus::Cancelled,
        },
        can_pause: context.as_ref().is_none_or(|context| context.can_pause()),
        can_retry: context.is_some(),
    }
}
