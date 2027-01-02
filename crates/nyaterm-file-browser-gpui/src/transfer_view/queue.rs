use super::actions::{TransferQueueAction, TransferQueueHost};
use super::models::{TransferDirection, TransferQueuePresentation, TransferQueueRow};
use crate::queue::QueueStatus;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px, relative, rgb, svg,
};
use nyaterm_i18n::t;
use nyaterm_ui::presentation::{gpui_code_font_family, panel_header_with_actions_with_metrics};
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::visual::StatusTone;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaScrollable, NyaTooltip, ThemePalette};
use std::time::Duration;

pub fn transfer_job_row<H: TransferQueueHost>(
    palette: ThemePalette,
    metrics: UiMetrics,
    job: TransferQueueRow,
    selected_job_id: Option<&str>,
    cx: &mut Context<H>,
) -> impl IntoElement + use<H> {
    let job_selected = selected_job_id == Some(job.id.as_str());
    let style = palette.row_style();
    let host = if job_selected {
        style.selected
    } else {
        palette.surface
    };
    let status_color = match job.status {
        QueueStatus::Queued => rgb(palette.text_muted),
        QueueStatus::Running => rgb(palette.status_on(StatusTone::Info, host)),
        QueueStatus::Cancelling => rgb(palette.status_on(StatusTone::Warning, host)),
        QueueStatus::Paused => rgb(palette.status_on(StatusTone::Info, host)),
        QueueStatus::Cancelled => rgb(palette.text_muted),
        QueueStatus::Completed => rgb(palette.status_on(StatusTone::Success, host)),
        QueueStatus::Failed => rgb(palette.status_on(StatusTone::Danger, host)),
    };
    let file_name = job.file_name.clone();
    let detail = job.detail.clone();
    let progress_label = job.right_label.clone();
    let progress_percent = job.progress_fraction;
    let indeterminate = job.indeterminate;
    let icon_path = job.direction.icon_path();
    let direction_color = rgb(if job.direction == TransferDirection::Upload {
        palette.success
    } else {
        palette.link
    });
    let context_job_id = job.id.clone();
    div()
        .id(SharedString::from(format!("transfer-job-row-{}", job.id)))
        .debug_selector(|| format!("transfer-job-row-{}", job.id))
        .w_full()
        .min_w_0()
        .rounded(radius::SMALL)
        .bg(if job_selected {
            rgb(style.selected)
        } else {
            rgb(palette.surface)
        })
        .border_1()
        .border_color(if job_selected && style.high_contrast {
            rgb(style.focus)
        } else {
            gpui::rgba(0)
        })
        .px_2()
        .py(px(metrics.choose(6., 4.)))
        .cursor_pointer()
        .on_click({
            let job_id = job.id.clone();
            cx.listener(move |panel, _, window, cx| {
                panel.dispatch_queue(TransferQueueAction::Select(&job_id), Some(window), cx)
            })
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                panel.dispatch_queue(
                    TransferQueueAction::Context {
                        id: &context_job_id,
                        event,
                    },
                    Some(window),
                    cx,
                );
            }),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(nyaterm_ui::icons::transfer_entry_icon(
                    palette,
                    &file_name,
                    job.source_type == Some(nyaterm_files::sftp::SftpFileType::Directory),
                    job.source_type == Some(nyaterm_files::sftp::SftpFileType::Symlink),
                    job_selected,
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .id(SharedString::from(format!("transfer-job-name-{}", job.id)))
                                .debug_selector(|| format!("transfer-job-name-{}", job.id))
                                .min_w_0()
                                .truncate()
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .line_height(gpui::relative(1.4))
                                .text_color(rgb(palette.text))
                                .tooltip({
                                    let file_name = file_name.clone();
                                    move |window, cx| {
                                        NyaTooltip::new(file_name.clone()).build(window, cx)
                                    }
                                })
                                .child(file_name),
                        )
                        .child(
                            div()
                                .debug_selector(|| format!("transfer-job-detail-{}", job.id))
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .line_height(gpui::relative(1.35))
                                .text_color(rgb(palette.text_muted))
                                .child(
                                    svg()
                                        .size(px(12.))
                                        .flex_none()
                                        .path(icon_path)
                                        .text_color(direction_color),
                                )
                                .child(div().min_w_0().truncate().child(detail)),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| format!("transfer-job-status-{}", job.id))
                        .flex_none()
                        .min_w(px(68.))
                        .whitespace_nowrap()
                        .when(job.status == QueueStatus::Running, |this| {
                            this.font_family(nyaterm_ui::presentation::gpui_code_font_family())
                        })
                        .text_align(gpui::TextAlign::Right)
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .line_height(gpui::relative(1.35))
                        .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                        .text_color(status_color)
                        .child(progress_label),
                ),
        )
        .when(indeterminate, |this| {
            let indicator = div()
                .h_full()
                .w(relative(0.3))
                .rounded_full()
                .bg(direction_color);
            let indicator = if job.status == QueueStatus::Running && !cx.reduce_motion() {
                indicator
                    .with_animation(
                        SharedString::from(format!("copy-progress-{}", job.id)),
                        Animation::new(Duration::from_secs(2)).repeat(),
                        |bar, progress| bar.ml(relative(0.7 * progress)),
                    )
                    .into_any_element()
            } else {
                indicator.into_any_element()
            };
            this.child(
                div()
                    .mt_1()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(palette.border))
                    .child(indicator),
            )
        })
        .when_some(progress_percent, |this, percent| {
            this.child(
                div()
                    .mt_1()
                    .h(px(4.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(palette.border))
                    .child(
                        div()
                            .h_full()
                            .w(relative(percent))
                            .rounded_full()
                            .bg(direction_color),
                    ),
            )
        })
}

pub fn transfer_queue_shell<H: TransferQueueHost>(
    presentation: TransferQueuePresentation,
    list: AnyElement,
    cx: &mut Context<H>,
) -> impl IntoElement {
    let TransferQueuePresentation {
        panel_width,
        palette,
        metrics,
        modern,
        collapsed,
        summary,
        failed,
        surface,
        section_header,
        has_running,
        has_paused,
        has_active,
        has_completed,
        has_stopped,
        download_path,
        focus,
        scroll,
    } = presentation;
    let toggle = queue_action_button(
        palette,
        metrics,
        "transfer-toggle-queue",
        if collapsed {
            "icons/chevron-up.svg"
        } else {
            "icons/chevron-down.svg"
        },
        if collapsed {
            t!("fileTransfer.expandQueue")
        } else {
            t!("fileTransfer.collapseQueue")
        },
        true,
        cx.listener(|panel, _, _, cx| {
            cx.stop_propagation();
            panel.dispatch_queue(TransferQueueAction::Toggle, None, cx)
        }),
    )
    .into_any_element();
    if collapsed {
        return div()
            .id("transfer-queue-folded")
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .border_t_1()
            .border_color(gpui::rgba(palette.divider_border_rgba()))
            .bg(section_header)
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .text_color(rgb(palette.text))
            .cursor_pointer()
            .child(div().flex_none().child(t!("panel.fileTransfer")))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(if failed {
                        palette.danger
                    } else {
                        palette.text_muted
                    }))
                    .child(summary.clone()),
            )
            .child(toggle)
            .tooltip(move |window, cx| NyaTooltip::new(summary.clone()).build(window, cx))
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.dispatch_queue(TransferQueueAction::Toggle, None, cx)
            }))
            .into_any_element();
    }
    let actions = [
        (
            "transfer-pause-all",
            "icons/transfer/pause.svg",
            t!("fileTransfer.pauseAll"),
            has_running,
            TransferQueueAction::PauseAll,
        ),
        (
            "transfer-resume-all",
            "icons/transfer/play.svg",
            t!("fileTransfer.resumeAll"),
            has_paused,
            TransferQueueAction::ResumeAll,
        ),
        (
            "transfer-cancel-all",
            "icons/transfer/stop.svg",
            t!("fileTransfer.cancelAll"),
            has_active,
            TransferQueueAction::CancelAll,
        ),
        (
            "transfer-clear-completed",
            "icons/transfer/playlist-remove.svg",
            t!("fileTransfer.clearCompleted"),
            has_completed,
            TransferQueueAction::ClearCompleted,
        ),
        (
            "transfer-clear-stopped",
            "icons/transfer/clear-all.svg",
            t!("fileTransfer.clearAll"),
            has_stopped,
            TransferQueueAction::ClearStopped,
        ),
    ];
    let mut buttons = div().flex().items_center().gap_1();
    let mut more = Vec::new();
    let count = actions.iter().filter(|a| a.3).count();
    let slots = queue_action_capacity(panel_width, metrics.panel_action_size(), modern, count);
    for (index, (id, icon, label, _, action)) in actions.into_iter().filter(|a| a.3).enumerate() {
        let click = cx.listener(move |panel, _, _, cx| panel.dispatch_queue(action, None, cx));
        if index < slots {
            buttons = buttons.child(queue_action_button(
                palette, metrics, id, icon, label, true, click,
            ));
        } else {
            more.push(
                nyaterm_ui::NyaMenuItem::action(label)
                    .icon(icon)
                    .on_click(click),
            );
        }
    }
    if !more.is_empty() {
        buttons = buttons.child(
            nyaterm_ui::NyaDropdownMenu::new("transfer-queue-more")
                .icon("icons/conn/more.svg")
                .tooltip(t!("common.more"))
                .items(more),
        );
    }
    let queue_actions = Some(buttons.when(modern, |e| e.child(toggle)).into_any_element());
    let header = if modern {
        nyaterm_ui::presentation::panel_header_with_meta_modern(
            t!("panel.fileTransfer").into(),
            None,
            palette,
            section_header,
            queue_actions,
            metrics,
        )
        .into_any_element()
    } else {
        panel_header_with_actions_with_metrics(
            t!("panel.fileTransfer"),
            "",
            palette,
            section_header,
            queue_actions,
            metrics,
        )
        .into_any_element()
    };
    let list = if modern && !cx.reduce_motion() {
        div()
            .size_full()
            .child(list)
            .with_animation(
                "queue-reveal",
                Animation::new(nyaterm_ui::visual::REVEAL_DURATION),
                |el, t| el.opacity(0.75 + 0.25 * t),
            )
            .into_any_element()
    } else {
        list
    };
    div()
        .id(SharedString::from("transfer-queue-panel"))
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(surface)
        .track_focus(&focus)
        .on_click(cx.listener(|panel, _, window, cx| {
            panel.dispatch_queue(TransferQueueAction::Focus, Some(window), cx)
        }))
        .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
            panel.dispatch_queue(TransferQueueAction::KeyDown(event), Some(window), cx)
        }))
        .child(header)
        .child(
            div()
                .id(SharedString::from("transfer-queue-scroll"))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .relative()
                .overflow_hidden()
                .child(list)
                .vertical_scrollbar(&scroll),
        )
        .child(
            div()
                .h(px(metrics.text_height(28., 1)))
                .flex_none()
                .px_2()
                .border_t_1()
                .border_color(if modern {
                    gpui::rgba(palette.divider_border_rgba())
                } else {
                    rgb(palette.border)
                })
                .bg(surface)
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id(SharedString::from("transfer-download-path-footer"))
                        .flex()
                        .gap_1()
                        .items_center()
                        .rounded(radius::CONTROL)
                        .px_1()
                        .h_full()
                        .child(
                            svg()
                                .path("icons/conn/folder.svg")
                                .size(px(14.))
                                .flex_none()
                                .text_color(rgb(palette.text_muted)),
                        )
                        .debug_selector(|| "transfer-download-path-footer".to_string())
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .font_family(gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .cursor_pointer()
                        .hover(|this| this.text_color(rgb(palette.text)).bg(rgb(palette.hover)))
                        .tooltip({
                            let label = t!("fileTransfer.downloadPath").to_string();
                            move |window, cx| NyaTooltip::new(label.clone()).build(window, cx)
                        })
                        .child(div().min_w_0().truncate().child(download_path))
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.dispatch_queue(
                                TransferQueueAction::RevealDownloadDirectory,
                                None,
                                cx,
                            )
                        })),
                ),
        )
        .into_any_element()
}

fn queue_action_button(
    palette: ThemePalette,
    metrics: UiMetrics,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    div()
        .id(SharedString::from(id.into()))
        .size(px(metrics.panel_action_size()))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::CONTROL)
        .text_color(if enabled {
            rgb(palette.text_muted)
        } else {
            rgb(palette.text_dimmed)
        })
        .when(enabled, |this| {
            this.cursor_pointer().hover(|this| {
                this.bg(rgb(palette.surface_elevated))
                    .text_color(rgb(palette.text))
            })
        })
        .when(!enabled, |this| this.opacity(0.45))
        .when(enabled, |this| this.on_click(on_click))
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path(icon_path)
                .text_color(if enabled {
                    rgb(palette.text_muted)
                } else {
                    rgb(palette.text_dimmed)
                }),
        )
}

fn queue_action_capacity(width: f32, button: f32, modern: bool, count: usize) -> usize {
    // Keep the title and fold control visible. Reserve More only on overflow.
    let slots = ((width - 112.).max(0.) / (button + 4.)) as usize;
    let slots = slots.saturating_sub(usize::from(modern));
    if count > slots {
        slots.saturating_sub(1)
    } else {
        count
    }
}

#[cfg(test)]
mod tests {
    use super::queue_action_capacity;

    #[test]
    fn narrow_queue_preserves_title_and_fold_button() {
        assert_eq!(queue_action_capacity(160., 24., true, 5), 0);
        assert_eq!(queue_action_capacity(224., 24., true, 5), 2);
        assert_eq!(queue_action_capacity(224., 24., true, 3), 3);
        assert_eq!(queue_action_capacity(224., 24., false, 4), 4);
    }
}
