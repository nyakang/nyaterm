use gpui::{AnyElement, IntoElement, SharedString, div, prelude::*, px, relative, rgb, svg};
use nyaterm_i18n::t;
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaIconButton, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement,
    NyaScrollable, NyaSelectableText, NyaTooltip, ThemePalette,
};

use super::{QueueAction, QueueActionHandler, QueueRow, QueueStatus, on_action};

pub(super) fn queue_row(
    job: QueueRow,
    palette: ThemePalette,
    metrics: UiMetrics,
    handler: &QueueActionHandler,
) -> AnyElement {
    // Reserve the same action space for every state so status columns never jump.
    let mut actions = div()
        .debug_selector({
            let id = job.id.clone();
            move || format!("fm-job-actions-{id}")
        })
        .w(px(64.))
        .flex_none()
        .flex()
        .items_center()
        .justify_end()
        .gap_1();
    if job.can_pause
        && matches!(
            job.status,
            QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused
        )
    {
        let paused = job.status == QueueStatus::Paused;
        actions = actions.child(
            NyaIconButton::new(
                format!("fm-pause-{}", job.id),
                if paused {
                    "icons/transfer/play.svg"
                } else {
                    "icons/transfer/pause.svg"
                },
            )
            .metrics(metrics)
            .size(px(28.))
            .icon_size(px(14.))
            .tooltip(
                t!(if paused {
                    "fileTransfer.resume"
                } else {
                    "fileTransfer.pause"
                })
                .to_string(),
            )
            .on_click(on_action(
                handler,
                QueueAction::Pause(job.id.clone(), paused),
            )),
        );
    }
    if matches!(
        job.status,
        QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused
    ) {
        actions = actions.child(
            NyaIconButton::new(format!("fm-cancel-{}", job.id), "icons/close.svg")
                .metrics(metrics)
                .size(px(28.))
                .icon_size(px(14.))
                .tooltip(t!("fileTransfer.cancel").to_string())
                .on_click(on_action(handler, QueueAction::Cancel(job.id.clone()))),
        );
    }
    if matches!(job.status, QueueStatus::Failed | QueueStatus::Cancelled) && job.can_retry {
        actions = actions.child(
            NyaButton::new(
                format!("fm-retry-{}", job.id),
                t!("fileTransfer.retry").to_string(),
            )
            .small()
            .metrics(metrics)
            .variant(NyaButtonVariant::Ghost)
            .on_click(on_action(handler, QueueAction::Retry(job.id.clone()))),
        );
    }
    let status_key = match job.status {
        QueueStatus::Queued => "fileTransfer.queued",
        QueueStatus::Running => "fileTransfer.transferring",
        QueueStatus::Paused => "fileTransfer.paused",
        QueueStatus::Cancelling => "fileTransfer.cancelling",
        QueueStatus::Completed => "fileTransfer.completed",
        QueueStatus::Failed => "fileTransfer.failed",
        QueueStatus::Cancelled => "fileTransfer.cancelled",
    };
    let status_color = match job.status {
        QueueStatus::Running => palette.link,
        QueueStatus::Failed => palette.danger,
        _ => palette.text_muted,
    };
    let status_label = if job.status == QueueStatus::Running {
        job.progress_fraction
            .map(|fraction| format!("{:.0}%", fraction * 100.))
            .unwrap_or_else(|| t!(status_key).to_string())
    } else if job.status == QueueStatus::Completed && !job.detail.is_empty() {
        // Preserve outcomes such as skipped files and completion warnings.
        job.detail.lines().next().unwrap_or_default().to_string()
    } else {
        t!(status_key).to_string()
    };
    let secondary = if job.status == QueueStatus::Failed {
        job.detail.lines().next().unwrap_or_default().to_string()
    } else {
        job.speed.clone()
    };
    let mut status = div()
        .debug_selector({
            let id = job.id.clone();
            move || format!("fm-job-status-{id}")
        })
        .w(relative(0.28))
        .max_w(px(260.))
        .min_w(px(100.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(3.))
        .text_xs()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(status_color))
                        .when(job.status == QueueStatus::Completed, |view| {
                            view.child(
                                svg()
                                    .path("icons/check.svg")
                                    .size(px(12.))
                                    .text_color(rgb(palette.success)),
                            )
                        })
                        .when(job.status == QueueStatus::Failed, |view| {
                            view.child(
                                NyaPopover::new(
                                    format!("fm-job-details-{}", job.id),
                                    NyaIconButton::new(
                                        format!("fm-job-details-trigger-{}", job.id),
                                        "icons/info.svg",
                                    )
                                    .metrics(metrics)
                                    .size(px(24.))
                                    .icon_size(px(14.))
                                    .color(rgb(palette.danger))
                                    .tooltip(t!("fileManager.queueDetails").to_string()),
                                    div()
                                        .w(px(300.))
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .text_color(rgb(palette.text))
                                        .text_xs()
                                        .child(t!("fileManager.queueDetails").to_string())
                                        .child(
                                            div()
                                                .w_full()
                                                .max_h(px(220.))
                                                .overflow_scrollbar()
                                                .child(NyaSelectableText::new(
                                                    format!("fm-job-detail-text-{}", job.id),
                                                    job.tooltip.clone(),
                                                )),
                                        ),
                                )
                                .placement(NyaPopoverPlacement::Top)
                                .align(NyaPopoverAlign::End),
                            )
                        })
                        .child(div().min_w_0().truncate().child(status_label)),
                )
                .when(!secondary.is_empty(), |view| {
                    view.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(status_color))
                            .child(secondary),
                    )
                }),
        );
    // Terminal states deliberately omit the bar, even if a last progress event survives.
    if matches!(job.status, QueueStatus::Running | QueueStatus::Paused) {
        if let Some(fraction) = job.progress_fraction {
            status = status.child(
                div()
                    .w_full()
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgb(palette.border))
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction.clamp(0., 1.)))
                            .rounded_full()
                            .bg(rgb(if job.status == QueueStatus::Paused {
                                palette.text_dimmed
                            } else {
                                palette.link
                            })),
                    ),
            );
        }
        status = status.when(!job.progress.is_empty(), |view| {
            view.child(
                div()
                    .truncate()
                    .text_color(rgb(palette.text_muted))
                    .child(job.progress.clone()),
            )
        });
    }
    let metadata = if matches!(job.status, QueueStatus::Running | QueueStatus::Paused) {
        job.labels.clone()
    } else {
        [job.labels.as_str(), job.progress.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    div()
        .id(SharedString::from(format!("fm-job-{}", job.id)))
        .debug_selector({
            let id = job.id.clone();
            move || format!("fm-job-{id}")
        })
        .w_full()
        .h(px(metrics.choose(56., 48.)))
        .flex_none()
        .min_w_0()
        .flex()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(rgb(palette.border))
        .hover(|style| style.bg(rgb(palette.hover)))
        .tooltip(move |window, cx| NyaTooltip::new(job.tooltip.clone()).build(window, cx))
        .child(nyaterm_ui::icons::transfer_entry_icon(
            palette,
            &job.name,
            job.source_type == Some(nyaterm_files::sftp::SftpFileType::Directory),
            job.source_type == Some(nyaterm_files::sftp::SftpFileType::Symlink),
            false,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .text_xs()
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(palette.text))
                        .child(job.name),
                )
                .when(!metadata.is_empty(), |view| {
                    view.child(
                        div()
                            .truncate()
                            .text_color(rgb(palette.text_muted))
                            .child(metadata),
                    )
                }),
        )
        .child(status)
        .child(actions)
        .into_any_element()
}
