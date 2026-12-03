use gpui::{
    AnyElement, App, CursorStyle, IntoElement, MouseButton, MouseDownEvent, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaTooltip, ThemePalette};
use rust_i18n::t;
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
    pub speed: String,
    pub can_pause: bool,
    pub can_retry: bool,
}
pub struct QueueSnapshot {
    pub row_count: usize,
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
    ToggleAll,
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
    let active = snapshot.active_count;
    let failed = snapshot.failed_count;
    let mut header = div()
        .h(px(metrics.choose(30., 28.)))
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .border_t_1()
        .border_color(rgb(palette.border))
        .child(
            NyaButton::new(
                "fm-queue-toggle",
                format!(
                    "{} · {active} {} · {failed} {}",
                    t!("panel.fileTransfer"),
                    t!("fileManager.filterActive"),
                    t!("fileManager.filterFailed")
                ),
            )
            .small()
            .metrics(metrics)
            .on_click(on_action(&handler, QueueAction::Toggle)),
        );
    if snapshot.expanded {
        for (filter, key) in [
            (FileManagerQueueFilter::All, "fileManager.filterAll"),
            (FileManagerQueueFilter::Active, "fileManager.filterActive"),
            (
                FileManagerQueueFilter::Completed,
                "fileManager.filterCompleted",
            ),
            (FileManagerQueueFilter::Failed, "fileManager.filterFailed"),
        ] {
            header = header.child(
                NyaButton::new(format!("fm-filter-{filter:?}"), t!(key).to_string())
                    .small()
                    .metrics(metrics)
                    .variant(if snapshot.filter == filter {
                        NyaButtonVariant::Primary
                    } else {
                        NyaButtonVariant::Ghost
                    })
                    .on_click(on_action(&handler, QueueAction::Filter(filter))),
            );
        }
        header = header.child(
            NyaButton::new("fm-all-jobs", t!("fileManager.allJobs").to_string())
                .small()
                .metrics(metrics)
                .variant(if snapshot.show_all {
                    NyaButtonVariant::Primary
                } else {
                    NyaButtonVariant::Ghost
                })
                .on_click(on_action(&handler, QueueAction::ToggleAll)),
        );
    }
    let mut surface = div()
        .flex_none()
        .min_w_0()
        .flex()
        .flex_col()
        .child(header.overflow_x_scrollbar());
    if snapshot.expanded {
        surface = surface.child(
            div()
                .id("fm-queue-resize")
                .h(px(4.))
                .w_full()
                .cursor(CursorStyle::ResizeUpDown)
                .on_mouse_down(MouseButton::Left, {
                    let handler = handler.clone();
                    move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                        handler(QueueAction::Resize(f32::from(event.position.y)), window, cx);
                        cx.stop_propagation();
                    }
                }),
        );
        let scroll = snapshot.scroll.clone();
        let content = if snapshot.row_count == 0 {
            div()
                .py_3()
                .text_xs()
                .child(t!("fileTransfer.noTransfers").to_string())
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
                .h(px(snapshot.height))
                .min_w_0()
                .relative()
                .overflow_hidden()
                .px_2()
                .child(content)
                .vertical_scrollbar(&scroll),
        );
    }
    surface.into_any_element()
}

fn queue_row(
    job: QueueRow,
    palette: ThemePalette,
    metrics: UiMetrics,
    handler: &QueueActionHandler,
) -> AnyElement {
    let QueueRow {
        tooltip,
        labels,
        progress,
        speed,
        name,
        ..
    } = job.clone();
    let mut actions = div().flex().items_center().gap_1();
    let can_pause = job.can_pause;
    if can_pause
        && matches!(
            job.status,
            QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused
        )
    {
        let id = job.id.clone();
        let paused = job.status == QueueStatus::Paused;
        actions = actions.child(
            NyaButton::new(
                format!("fm-pause-{id}"),
                t!(if paused {
                    "fileTransfer.resume"
                } else {
                    "fileTransfer.pause"
                })
                .to_string(),
            )
            .small()
            .metrics(metrics)
            .on_click(on_action(handler, QueueAction::Pause(id, paused))),
        );
    }
    if matches!(
        job.status,
        QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused
    ) {
        let id = job.id.clone();
        actions = actions.child(
            NyaButton::new(
                format!("fm-cancel-{id}"),
                t!("fileTransfer.cancel").to_string(),
            )
            .small()
            .metrics(metrics)
            .on_click(on_action(handler, QueueAction::Cancel(id))),
        );
    }
    if matches!(job.status, QueueStatus::Failed | QueueStatus::Cancelled) && job.can_retry {
        let id = job.id.clone();
        actions = actions.child(
            NyaButton::new(
                format!("fm-retry-{id}"),
                t!("fileTransfer.retry").to_string(),
            )
            .small()
            .metrics(metrics)
            .on_click(on_action(handler, QueueAction::Retry(id))),
        );
    }
    div()
        .id(gpui::SharedString::from(format!("fm-job-{}", job.id)))
        .debug_selector({
            let id = job.id.clone();
            move || format!("fm-job-{id}")
        })
        .h(px(metrics.choose(54., 48.)))
        .flex_none()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(rgb(palette.border))
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .text_xs()
                .child(div().truncate().child(name))
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(palette.text_muted))
                        .child(format!("{labels} · {progress} · {speed}")),
                ),
        )
        .child(
            div()
                .max_w(px(240.))
                .truncate()
                .text_xs()
                .text_color(rgb(if job.status == QueueStatus::Failed {
                    palette.warning
                } else {
                    palette.text_muted
                }))
                .child(job.detail),
        )
        .child(actions)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        Context, IntoElement, ListAlignment, ListOffset, ListState, Render, TestAppContext, Window,
        div, prelude::*, px,
    };

    use super::{
        FileManagerQueueFilter, QueueRow, QueueSnapshot, QueueStatus, queue_view_with_metrics,
    };
    use nyaterm_ui::sizing::{UiDensity, UiMetrics};

    struct QueueHost {
        metrics: UiMetrics,
        scroll: ListState,
        built: Rc<Cell<usize>>,
    }

    impl Render for QueueHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let built = self.built.clone();
            div()
                .w(px(1000.))
                .h(px(400.))
                .child(queue_view_with_metrics(
                    QueueSnapshot {
                        row_count: 10_000,
                        active_count: 10_000,
                        failed_count: 0,
                        scroll: self.scroll.clone(),
                        expanded: true,
                        filter: FileManagerQueueFilter::All,
                        show_all: true,
                        height: 240.,
                    },
                    nyaterm_ui::theme_palette("github-dark"),
                    self.metrics,
                    Rc::new(|_, _, _| {}),
                    Rc::new(move |index, _| {
                        built.set(built.get() + 1);
                        Some(QueueRow {
                            id: index.to_string(),
                            status: QueueStatus::Running,
                            name: format!("file-{index}"),
                            detail: String::new(),
                            tooltip: String::new(),
                            labels: String::new(),
                            progress: "1 / 100 · 1%".into(),
                            speed: "1 KiB/s".into(),
                            can_pause: true,
                            can_retry: false,
                        })
                    }),
                ))
        }
    }

    #[test]
    fn queue_density_changes_preserve_scroll_anchor_and_viewport_virtualization() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            nyaterm_ui::init_components(cx);
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("Inter"),
                px(14.),
                cx,
            );
        });
        let built = Rc::new(Cell::new(0));
        let counter = built.clone();
        let (host, vcx) = cx.add_window_view(move |_, _| QueueHost {
            metrics: UiMetrics::default(),
            scroll: ListState::new(10_000, ListAlignment::Top, px(100.)),
            built: counter,
        });
        for index in [0, 5000, 9990] {
            built.set(0);
            host.update(vcx, |host, cx| {
                host.scroll.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: px(0.),
                });
                cx.notify();
            });
            vcx.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            assert!(
                (1..100).contains(&built.get()),
                "built {} rows",
                built.get()
            );
        }
        host.update(vcx, |host, cx| {
            host.scroll.scroll_to(ListOffset {
                item_ix: 5000,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let standard = vcx
            .debug_bounds("fm-job-5000")
            .expect("anchored row is visible");
        let standard_viewport = vcx
            .debug_bounds("fm-queue-rows")
            .expect("queue viewport is visible");
        built.set(0);
        host.update(vcx, |host, cx| {
            host.metrics = UiMetrics::new(UiDensity::Compact);
            host.scroll.remeasure();
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let compact = vcx
            .debug_bounds("fm-job-5000")
            .expect("anchor survives density change");
        let compact_viewport = vcx
            .debug_bounds("fm-queue-rows")
            .expect("queue viewport remains visible");
        assert!(compact.size.height < standard.size.height);
        // The header also becomes shorter, moving the whole viewport upward.
        // Preserve the row's position within that viewport, not on the window.
        assert_eq!(
            compact.top() - compact_viewport.top(),
            standard.top() - standard_viewport.top()
        );
        assert_eq!(
            host.read_with(vcx, |host, _| host.scroll.logical_scroll_top().item_ix),
            5000
        );
        assert!((1..100).contains(&built.get()));
    }
}
