use gpui::{
    AnyElement, App, CursorStyle, IntoElement, MouseButton, MouseDownEvent, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaMenuItem, NyaScrollable, ThemePalette,
};

mod row;
#[cfg(test)]
mod tests;

use self::row::queue_row;
use nyaterm_i18n::t;
use std::rc::Rc;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileManagerQueueFilter {
    All,
    Active,
    Completed,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QueueStatus {
    Queued,
    Running,
    Paused,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}
#[derive(Clone)]
pub struct QueueRow {
    pub id: String,
    pub status: QueueStatus,
    pub name: String,
    pub detail: String,
    pub tooltip: String,
    pub labels: String,
    pub progress: String,
    pub progress_fraction: Option<f32>,
    pub source_type: Option<nyaterm_files::sftp::SftpFileType>,
    pub speed: String,
    pub can_pause: bool,
    pub can_retry: bool,
}
pub struct QueueSnapshot {
    pub row_count: usize,
    pub total_count: usize,
    pub completed_count: usize,
    pub active_count: usize,
    pub failed_count: usize,
    pub scroll: gpui::ListState,
    pub expanded: bool,
    pub filter: FileManagerQueueFilter,
    pub show_all: bool,
    pub height: f32,
}
#[derive(Clone)]
pub enum QueueAction {
    Toggle,
    Filter(FileManagerQueueFilter),
    ShowAll(bool),
    Resize(f32),
    Pause(String, bool),
    Cancel(String),
    Retry(String),
}
pub type QueueRowProvider = Rc<dyn Fn(usize, &App) -> Option<QueueRow>>;

pub type QueueActionHandler = Rc<dyn Fn(QueueAction, &mut Window, &mut App)>;
fn on_action(
    handler: &QueueActionHandler,
    action: QueueAction,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let handler = handler.clone();
    move |_, window, cx| handler(action.clone(), window, cx)
}
pub fn queue_view(
    snapshot: QueueSnapshot,
    palette: ThemePalette,
    handler: QueueActionHandler,
    row: QueueRowProvider,
) -> AnyElement {
    queue_view_with_metrics(snapshot, palette, UiMetrics::default(), handler, row)
}

pub fn queue_view_with_metrics(
    snapshot: QueueSnapshot,
    palette: ThemePalette,
    metrics: UiMetrics,
    handler: QueueActionHandler,
    row: QueueRowProvider,
) -> AnyElement {
    let mut header = div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .px_3()
        .py_1()
        .bg(rgb(palette.surface))
        .child(
            NyaButton::new("fm-queue-toggle", t!("panel.fileTransfer").to_string())
                .icon(if snapshot.expanded {
                    "icons/chevron-down.svg"
                } else {
                    "icons/menu/chevron-right.svg"
                })
                .small()
                .metrics(metrics)
                .variant(NyaButtonVariant::Ghost)
                .tooltip(
                    t!(if snapshot.expanded {
                        "fileManager.hideQueue"
                    } else {
                        "fileManager.showQueue"
                    })
                    .to_string(),
                )
                .on_click(on_action(&handler, QueueAction::Toggle)),
        );
    if snapshot.expanded {
        for (filter, key, count) in [
            (
                FileManagerQueueFilter::All,
                "fileManager.filterAll",
                snapshot.total_count,
            ),
            (
                FileManagerQueueFilter::Active,
                "fileManager.filterActive",
                snapshot.active_count,
            ),
            (
                FileManagerQueueFilter::Failed,
                "fileManager.filterFailed",
                snapshot.failed_count,
            ),
            (
                FileManagerQueueFilter::Completed,
                "fileManager.filterCompleted",
                snapshot.completed_count,
            ),
        ] {
            header = header.child(
                NyaButton::new(
                    format!("fm-filter-{filter:?}"),
                    format!("{} {count}", t!(key)),
                )
                .small()
                .metrics(metrics)
                .variant(NyaButtonVariant::Ghost)
                .selected(snapshot.filter == filter)
                .selected_colors(rgb(palette.hover), rgb(palette.hover))
                .on_click(on_action(&handler, QueueAction::Filter(filter))),
            );
        }
        let scope_handler = handler.clone();
        header = header.child(div().flex_1()).child(
            NyaDropdownMenu::new("fm-queue-scope")
                .label(
                    t!(if snapshot.show_all {
                        "fileManager.allTransfers"
                    } else {
                        "fileManager.managerJobs"
                    })
                    .to_string(),
                )
                .tooltip(t!("fileManager.queueScope").to_string())
                .items_dynamic(move |_, _| {
                    [
                        (false, "fileManager.managerJobs"),
                        (true, "fileManager.allTransfers"),
                    ]
                    .into_iter()
                    .map(|(all, key)| {
                        NyaMenuItem::action(t!(key).to_string())
                            .checked(snapshot.show_all == all)
                            .on_click(on_action(&scope_handler, QueueAction::ShowAll(all)))
                    })
                    .collect()
                }),
        );
    } else {
        if snapshot.active_count > 0 {
            header = header.child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                format!(
                    "{} {}",
                    snapshot.active_count,
                    t!("fileManager.filterActive")
                ),
            ));
        }
        header = header.child(div().flex_1());
        if snapshot.failed_count > 0 {
            let handler = handler.clone();
            header = header.child(
                NyaButton::new(
                    "fm-queue-failures",
                    format!(
                        "{} {}",
                        snapshot.failed_count,
                        t!("fileManager.filterFailed")
                    ),
                )
                .small()
                .metrics(metrics)
                .variant(NyaButtonVariant::Ghost)
                .text_color(rgb(palette.danger))
                .on_click(move |_, window, cx| {
                    handler(
                        QueueAction::Filter(FileManagerQueueFilter::Failed),
                        window,
                        cx,
                    );
                    handler(QueueAction::Toggle, window, cx);
                }),
            );
        }
    }
    let mut surface = div()
        .w_full()
        .flex_none()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(rgb(palette.bg))
        .border_t_1()
        .border_color(rgb(palette.border));
    if snapshot.expanded {
        surface = surface.child(
            div()
                .id("fm-queue-resize")
                .h(px(4.))
                .w_full()
                .cursor(CursorStyle::ResizeUpDown)
                .hover(|style| style.bg(rgb(palette.hover)))
                .on_mouse_down(MouseButton::Left, {
                    let handler = handler.clone();
                    move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        handler(QueueAction::Resize(f32::from(event.position.y)), window, cx);
                        cx.stop_propagation();
                    }
                }),
        );
    }
    surface = surface.child(header);
    if snapshot.expanded {
        let scroll = snapshot.scroll.clone();
        let content = if snapshot.row_count == 0 {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(
                    t!(if snapshot.total_count == 0 {
                        "fileTransfer.noTransfers"
                    } else {
                        "fileManager.queueEmptyFilter"
                    })
                    .to_string(),
                )
                .into_any_element()
        } else {
            gpui::list(scroll.clone(), move |index, _, cx| {
                let Some(job) = row(index, cx) else {
                    return div().into_any_element();
                };
                queue_row(job, palette, metrics, &handler)
            })
            .size_full()
            .into_any_element()
        };
        surface = surface.child(
            div()
                .id("fm-queue-rows")
                .debug_selector(|| "fm-queue-rows".to_string())
                .w_full()
                .h(px(snapshot.height))
                .min_w_0()
                .relative()
                .overflow_hidden()
                .px_3()
                .child(content)
                .vertical_scrollbar(&scroll),
        );
    }
    surface.into_any_element()
}
