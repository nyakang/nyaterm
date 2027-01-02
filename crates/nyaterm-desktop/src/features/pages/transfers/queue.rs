use nyaterm_i18n::t;

use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div, px};

use super::helpers::{TransferJobRowLabels, transfer_job_row};
use super::panel::TransferPanel;

/// The transfer queue. Filtering and ordering happened here once, each with a deep
/// copy of every job; both now arrive already done in the snapshot.
pub(in crate::features::pages::transfers) fn transfer_queue_view(
    panel: &TransferPanel,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let snapshot = panel
        .snapshot()
        .expect("the caller returns early without a snapshot");
    let chrome = snapshot.chrome;
    let palette = chrome.palette;
    let queue = &snapshot.queue;
    let has_running = queue.has_running;
    let has_paused = queue.has_paused;
    let has_active = queue.has_active;
    let has_completed = queue.has_completed;
    let has_stopped = queue.has_stopped;
    let download_path = queue.download_path.clone();
    let selected_job_id = queue.selected_job_id.clone();

    {
        let mut list = div().w_full().min_w_0().flex().flex_col();
        let collapsed = panel.queue_collapsed(snapshot);
        if !collapsed && (!snapshot.has_session || queue.rows.is_empty()) {
            use nyaterm_ui::presentation::empty::{Size, state};
            let label = if snapshot.has_session {
                t!("fileTransfer.noTransfers")
            } else {
                t!("fileExplorer.connectToSession")
            };
            list = list.child(state(
                palette,
                Size::Compact,
                "icons/fe/folder-sync.svg",
                label.into(),
                None,
            ));
        } else if !collapsed {
            let row_labels = TransferJobRowLabels {
                queued: nyaterm_i18n::t!("fileTransfer.queued").to_string(),
                transferring: t!("fileTransfer.transferring").to_string(),
                paused: t!("fileTransfer.paused").to_string(),
                cancelling: t!("fileTransfer.cancelling").to_string(),
                cancelled: t!("fileTransfer.cancelled").to_string(),
                completed: t!("fileTransfer.completed").to_string(),
                failed: t!("fileTransfer.failed").to_string(),
                unknown_size: t!("fileTransfer.unknownSize").to_string(),
            };
            let rows = gpui::list(
                panel.queue_scroll.clone(),
                cx.processor(move |panel, index: usize, _, cx| {
                    let Some(job) = panel.queue_row(index).cloned() else {
                        return div().into_any_element();
                    };
                    #[cfg(test)]
                    panel.note_rows_built(1);
                    let directory_progress = job.progress.as_ref().and_then(|progress| {
                        progress
                            .item_count_completed
                            .zip(progress.item_count_total)
                            .map(|(completed, total)| {
                                t!(
                                    "fileTransfer.directoryProgress",
                                    completed = completed,
                                    total = total
                                )
                                .to_string()
                            })
                    });
                    div()
                        .px_1()
                        .pb(px(2.))
                        .child(transfer_job_row(
                            palette,
                            chrome.metrics,
                            job,
                            directory_progress,
                            row_labels.clone(),
                            selected_job_id.clone(),
                            cx,
                        ))
                        .into_any_element()
                }),
            )
            .flex_1()
            .min_h_0()
            .w_full();
            list = div().size_full().flex().flex_col().child(rows);
        }
        nyaterm_file_browser_gpui::transfer_view::queue::transfer_queue_shell(
            nyaterm_file_browser_gpui::transfer_view::models::TransferQueuePresentation {
                panel_width: chrome.panel_width,
                palette,
                metrics: chrome.metrics,
                modern: chrome.modern,
                collapsed,
                failed: queue.failed_count > 0,
                summary: if !collapsed {
                    String::new()
                } else {
                    let mut parts = Vec::new();
                    if queue.failed_count > 0 {
                        parts.push(format!(
                            "{} {}",
                            t!("fileTransfer.failed"),
                            queue.failed_count
                        ));
                    }
                    if queue.running_count > 0 {
                        parts.push(format!(
                            "{} {}",
                            t!("fileTransfer.transferring"),
                            queue.running_count
                        ));
                        if queue.running_count == 1
                            && let Some(ratio) = queue
                                .running_index
                                .and_then(|i| panel.queue_row(i))
                                .and_then(super::helpers::transfer_job_progress_percent)
                        {
                            parts.push(format!("{:.0}%", 100. * ratio));
                        }
                    } else if queue.rows.is_empty() {
                        parts.push(t!("fileTransfer.noTransfers").into_owned())
                    } else if parts.is_empty() {
                        parts.push(queue.rows.len().to_string())
                    }
                    parts.join(" · ")
                },
                surface: chrome.transparent_surface,
                section_header: chrome.transparent_section_header,
                has_running,
                has_paused,
                has_active,
                has_completed,
                has_stopped,
                download_path,
                focus: queue.focus.clone(),
                scroll: panel.queue_scroll.clone(),
            },
            list.into_any_element(),
            cx,
        )
    }
}
