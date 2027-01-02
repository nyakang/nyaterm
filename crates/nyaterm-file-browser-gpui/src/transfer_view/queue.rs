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
use nyaterm_ui::{NyaScrollable, NyaTooltip, ThemePalette};
use std::time::Duration;

pub fn transfer_job_row<H: TransferQueueHost>(
    palette: ThemePalette,
    metrics: UiMetrics,
    job: TransferQueueRow,
    selected_job_id: Option<&str>,
    cx: &mut Context<H>,
) -> impl IntoElement + use<H> {
    let status_color = match job.status {
        QueueStatus::Queued => rgb(palette.text_muted),
        QueueStatus::Running | QueueStatus::Cancelling => rgb(palette.warning),
        QueueStatus::Paused => rgb(palette.link),
        QueueStatus::Cancelled => rgb(palette.text_muted),
        QueueStatus::Completed => rgb(palette.success),
        QueueStatus::Failed => rgb(palette.danger),
    };
    let job_selected = selected_job_id == Some(job.id.as_str());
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
        .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
        .bg(if job_selected {
            gpui::rgba(palette.selection_bg_rgba())
        } else {
            gpui::rgba(0x00000000)
        })
        .border_1()
        .border_color(if job_selected {
            gpui::rgba(palette.selection_border_rgba())
        } else {
            gpui::rgba(0x00000000)
        })
        .hover(move |this| {
            this.bg(if job_selected {
                gpui::rgba(palette.selection_hover_rgba())
            } else {
                rgb(palette.hover)
            })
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
            let indicator = if job.status == QueueStatus::Running {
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
        palette,
        metrics,
        modern,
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
    let queue_actions = Some(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(queue_action_button(
                palette,
                metrics,
                "transfer-pause-all",
                "icons/transfer/pause.svg",
                t!("fileTransfer.pauseAll"),
                has_running,
                cx.listener(|panel, _, _, cx| {
                    panel.dispatch_queue(TransferQueueAction::PauseAll, None, cx)
                }),
            ))
            .child(queue_action_button(
                palette,
                metrics,
                "transfer-resume-all",
                "icons/transfer/play.svg",
                t!("fileTransfer.resumeAll"),
                has_paused,
                cx.listener(|panel, _, _, cx| {
                    panel.dispatch_queue(TransferQueueAction::ResumeAll, None, cx)
                }),
            ))
            .child(queue_action_button(
                palette,
                metrics,
                "transfer-cancel-all",
                "icons/transfer/stop.svg",
                t!("fileTransfer.cancelAll"),
                has_active,
                cx.listener(|panel, _, _, cx| {
                    panel.dispatch_queue(TransferQueueAction::CancelAll, None, cx)
                }),
            ))
            .child(queue_action_button(
                palette,
                metrics,
                "transfer-clear-completed",
                "icons/transfer/playlist-remove.svg",
                t!("fileTransfer.clearCompleted"),
                has_completed,
                cx.listener(|panel, _, _, cx| {
                    panel.dispatch_queue(TransferQueueAction::ClearCompleted, None, cx)
                }),
            ))
            .child(queue_action_button(
                palette,
                metrics,
                "transfer-clear-stopped",
                "icons/transfer/clear-all.svg",
                t!("fileTransfer.clearAll"),
                has_stopped,
                cx.listener(|panel, _, _, cx| {
                    panel.dispatch_queue(TransferQueueAction::ClearStopped, None, cx)
                }),
            ))
            .into_any_element(),
    );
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
                .h(px(28.))
                .px_1p5()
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
                        .debug_selector(|| "transfer-download-path-footer".to_string())
                        .h(px(22.))
                        .px_1p5()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded(px(nyaterm_ui::tokens::RADIUS_CHIP))
                        .cursor_pointer()
                        .hover(move |this| {
                            this.bg(rgb(palette.hover)).text_color(rgb(palette.text))
                        })
                        .tooltip({
                            let label = t!("fileTransfer.downloadPath").to_string();
                            move |window, cx| NyaTooltip::new(label.clone()).build(window, cx)
                        })
                        .child(
                            svg()
                                .size(px(12.))
                                .flex_none()
                                .path("icons/conn/folder.svg")
                                .text_color(rgb(palette.text_dimmed)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(gpui_code_font_family())
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(download_path),
                        )
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.dispatch_queue(
                                TransferQueueAction::RevealDownloadDirectory,
                                None,
                                cx,
                            )
                        })),
                ),
        )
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
        .rounded_md()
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
