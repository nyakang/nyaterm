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
    width: f32,
    scroll: ListState,
    built: Rc<Cell<usize>>,
}

impl Render for QueueHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let built = self.built.clone();
        div()
            .w(px(self.width))
            .h(px(400.))
            .child(queue_view_with_metrics(
                QueueSnapshot {
                    row_count: 10_000,
                    total_count: 10_000,
                    completed_count: 0,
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
                        progress: "1 / 100".into(),
                        progress_fraction: Some(0.01),
                        source_type: None,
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
    let (host, ref mut vcx) = cx.add_window_view(move |_, _| QueueHost {
        metrics: UiMetrics::default(),
        width: 1000.,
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
    assert_eq!(standard.size.width, standard_viewport.size.width - px(24.));
    assert_eq!(compact.size.width, compact_viewport.size.width - px(24.));
    assert_eq!(standard_viewport.size.width, px(1000.));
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

#[test]
fn narrow_queue_keeps_status_and_actions_inside_full_width_rows() {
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
    let (host, ref mut vcx) = cx.add_window_view(|_, _| QueueHost {
        metrics: UiMetrics::default(),
        width: 360.,
        scroll: ListState::new(10_000, ListAlignment::Top, px(100.)),
        built: Rc::new(Cell::new(0)),
    });
    for width in [360., 600., 1200.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            host.scroll.remeasure();
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let viewport = vcx.debug_bounds("fm-queue-rows").unwrap();
        let row = vcx.debug_bounds("fm-job-0").unwrap();
        let status = vcx.debug_bounds("fm-job-status-0").unwrap();
        let actions = vcx.debug_bounds("fm-job-actions-0").unwrap();
        assert_eq!(viewport.size.width, px(width));
        assert_eq!(row.size.width, viewport.size.width - px(24.));
        assert!(status.right() <= actions.left());
        assert!(actions.right() <= row.right());
    }
}
