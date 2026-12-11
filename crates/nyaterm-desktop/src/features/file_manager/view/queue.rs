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
                FileManagerQueueFilter::Failed => job.status == QueueStatus::Failed,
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
        self.queue_presentation.completed_count = rows
            .iter()
            .filter(|row| row.status == QueueStatus::Completed)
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
                let projected = project_queue_row(row.clone(), context.clone());
                if self.queue_presentation.rows[index].status != projected.status {
                    self.queue_presentation.dirty = true;
                }
                self.queue_presentation.rows[index] = projected;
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
                    QueueAction::ShowAll(all) => this.show_all_jobs = all,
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
                total_count: self.queue_presentation.rows.len(),
                completed_count: self.queue_presentation.completed_count,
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
    let labels = match &job.kind {
        TransferJobKind::SendTo {
            target_parent_path, ..
        } if !target_parent_path.is_empty() => [labels.as_str(), target_parent_path.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        _ => labels,
    };
    let tooltip = [
        labels.as_str(),
        source_path.as_str(),
        target_path.as_str(),
        job.detail.as_str(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n");
    let (progress, progress_fraction) = queue_progress(&job);
    let speed = if job.status == TransferJobStatus::Running
        && job.speed_bytes_per_sec.is_finite()
        && job.speed_bytes_per_sec > 0.
    {
        format!(
            "{}/s",
            format_browser_file_size(Some(job.speed_bytes_per_sec as u64))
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
        progress_fraction,
        source_type: job.source_type,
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

// Completion is authoritative: its final summary must win over stale progress.
fn queue_progress(job: &crate::models::TransferJobRowSnapshot) -> (String, Option<f32>) {
    if job.status == TransferJobStatus::Completed {
        let bytes = job
            .summary
            .as_ref()
            .map(|summary| summary.bytes)
            .or_else(|| {
                job.progress
                    .as_ref()
                    .map(|progress| progress.bytes_transferred)
            });
        return (
            bytes
                .map(|bytes| format_browser_file_size(Some(bytes)))
                .unwrap_or_default(),
            None,
        );
    }
    let Some(progress) = job.progress.as_ref() else {
        return (String::new(), None);
    };
    let transferred = format_browser_file_size(Some(progress.bytes_transferred));
    let fraction = progress
        .total_bytes
        .filter(|total| *total > 0)
        .map(|total| (progress.bytes_transferred.min(total) as f64 / total as f64) as f32);
    let label = match progress.total_bytes.filter(|total| *total > 0) {
        Some(total) => format!("{transferred} / {}", format_browser_file_size(Some(total))),
        None => transferred,
    };
    (label, fraction)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nyaterm_files::sftp_transfer_types::{SftpTransferProgress, SftpTransferSummary};

    use super::{project_queue_row, queue_progress};
    use crate::features::pages::transfers::format_browser_file_size;
    use crate::models::{TransferJobKind, TransferJobRowSnapshot, TransferJobStatus};

    fn job() -> TransferJobRowSnapshot {
        TransferJobRowSnapshot {
            operation_label: None,
            source_type: None,
            id: "queue-test".into(),
            kind: TransferJobKind::Download {
                remote_path: "/remote/file".into(),
                raw_path_token: None,
                local_path: PathBuf::from("/local/file"),
            },
            status: TransferJobStatus::Running,
            detail: String::new(),
            display_name: "file".into(),
            created_at_ms: 0,
            progress: Some(SftpTransferProgress {
                phase: None,
                remote_path: "/remote/file".into(),
                local_path: PathBuf::from("/local/file"),
                bytes_transferred: 0,
                total_bytes: Some(2048),
                item_count_completed: None,
                item_count_total: None,
            }),
            summary: None,
            speed_bytes_per_sec: 1024.,
        }
    }

    #[test]
    fn completed_queue_uses_final_size_and_hides_stale_progress_and_speed() {
        let mut job = job();
        job.status = TransferJobStatus::Completed;
        job.summary = Some(SftpTransferSummary {
            retained_backups: Vec::new(),
            remote_path: "/remote/file".into(),
            local_path: PathBuf::from("/local/file"),
            bytes: 1024,
            skipped: false,
        });
        let row = project_queue_row(job, None);
        assert_eq!(row.progress, format_browser_file_size(Some(1024)));
        assert_eq!(row.progress_fraction, None);
        assert!(row.speed.is_empty());
    }

    #[test]
    fn unknown_or_zero_total_does_not_fabricate_a_percentage() {
        let mut job = job();
        for total in [None, Some(0)] {
            job.progress.as_mut().unwrap().total_bytes = total;
            let (label, fraction) = queue_progress(&job);
            assert_eq!(label, format_browser_file_size(Some(0)));
            assert_eq!(fraction, None);
        }
        job.progress = None;
        assert_eq!(queue_progress(&job), (String::new(), None));
    }

    #[test]
    fn paused_queue_keeps_bounded_progress_without_a_stale_speed() {
        let mut job = job();
        job.status = TransferJobStatus::Paused;
        job.progress.as_mut().unwrap().bytes_transferred = 4096;
        let row = project_queue_row(job, None);
        assert_eq!(row.progress_fraction, Some(1.));
        assert!(row.speed.is_empty());
    }
}
