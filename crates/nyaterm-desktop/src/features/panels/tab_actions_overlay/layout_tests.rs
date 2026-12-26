use std::process::Command;

use gpui::{
    Bounds, Context, Entity, IntoElement, Pixels, Render, TestAppContext, VisualTestContext,
    Window, div, prelude::*, px, size,
};
use rust_i18n::t;

use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct MenuHost(Entity<NyaTermApp>);

impl Render for MenuHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |app, cx| {
            // Underlines expose the painted line bounds even on GPUI's test platform.
            div()
                .size_full()
                .relative()
                .font(app.gpui_ui_font().font())
                .underline()
                .child(app.tab_actions_overlay(window, cx))
        })
    }
}

fn with_menu(
    test_name: &str,
    locale: &str,
    viewport_width: f32,
    verify: impl FnOnce(&mut VisualTestContext, &Entity<NyaTermApp>),
) {
    // The overlay uses the process-wide locale. Isolate each rendering fixture
    // in its own test process rather than changing the parallel suite's locale.
    const CHILD_LOCALE: &str = "NYATERM_SESSION_TAB_LAYOUT_TEST_LOCALE";
    if std::env::var(CHILD_LOCALE).as_deref() != Ok(locale) {
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("{module}::{test_name}"), "--nocapture"])
            .env(CHILD_LOCALE, locale)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("running 1 test"),
            "{locale}: {stdout}\n{}",
            String::from_utf8_lossy(&output.stderr),
        );
        return;
    }

    let config = TestConfigDir::new("nyaterm-session-tab-menu-layout");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config.path(), "target");
    rust_i18n::set_locale(locale);
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.shell.set_viewport_size_for_test((viewport_width, 720.));
    });
    let (_, ref mut cx) = cx.add_window_view(|_, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        MenuHost(app.clone())
    });
    cx.simulate_resize(size(px(viewport_width), px(720.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_tab_actions_at(
                "target".into(),
                Some((viewport_width - 2., 20.)),
                window,
                cx,
            );
        });
        let _ = window.draw(cx);
    });
    verify(cx, &app);
}

fn painted_line(
    cx: &mut VisualTestContext,
    app: &Entity<NyaTermApp>,
    row_id: &'static str,
    label: &str,
) -> (Bounds<Pixels>, f32, f32) {
    let row = cx.debug_bounds(row_id).expect(row_id);
    let (painted_width, full_width) = cx.update(|window, cx| {
        let scale = window.scale_factor();
        let scaled_row = row.scale(scale);
        let lines = window.painted_underlines();
        let lines: Vec<_> = lines
            .iter()
            .filter(|line| scaled_row.contains(&line.bounds.origin))
            .collect();
        assert_eq!(
            lines.len(),
            1,
            "{row_id} must paint exactly one line: {lines:?}"
        );
        let painted = lines[0].bounds;
        assert!(
            painted.right() <= scaled_row.right(),
            "{row_id} text overflows its row"
        );
        let mut run = window.text_style().to_run(label.len());
        run.font = app.read(cx).gpui_ui_font().font();
        let full_width = window
            .text_system()
            .shape_line(
                label.into(),
                nyaterm_ui::typography::resolve_rems(
                    nyaterm_ui::typography::UI_COMPACT_REMS,
                    window,
                ),
                &[run],
                None,
            )
            .width;
        (painted.size.width.as_f32() / scale, f32::from(full_width))
    });
    (row, painted_width, full_width)
}

#[test]
fn russian_session_tab_menu_fits_long_labels() {
    with_menu(
        "russian_session_tab_menu_fits_long_labels",
        "ru",
        720.,
        |cx, app| {
            for (id, key) in [
                ("tab-ctx-duplicate-run", "tabCtx.duplicateWithCommand"),
                ("tab-ctx-close-others", "tabCtx.closeInactive"),
            ] {
                let (row, painted, full) = painted_line(cx, app, id, &t!(key, locale = "ru"));
                assert!((painted - full).abs() <= 1., "{id}: {painted} / {full}");
                assert!(row.left() >= px(8.) && row.right() <= px(712.), "{row:?}");
            }
        },
    );
}

#[test]
fn localized_session_tab_menu_fits_long_plain_labels_at_the_right_edge() {
    with_menu(
        "localized_session_tab_menu_fits_long_plain_labels_at_the_right_edge",
        "pt-BR",
        720.,
        |cx, app| {
            for (id, key) in [
                ("tab-ctx-split-h", "tabCtx.splitHorizontal"),
                ("tab-ctx-split-v", "tabCtx.splitVertical"),
                ("tab-ctx-close-others", "tabCtx.closeInactive"),
            ] {
                let (row, painted, full) = painted_line(cx, app, id, &t!(key, locale = "pt-BR"));
                assert!(
                    (painted - full).abs() <= 1.,
                    "{id}: painted {painted}px of {full}px"
                );
                assert!(
                    (px(704.)..=px(712.)).contains(&row.right()),
                    "{id}: {row:?}"
                );
            }
        },
    );
}

#[test]
fn localized_session_tab_menu_fits_a_long_label_beside_the_submenu_arrow() {
    with_menu(
        "localized_session_tab_menu_fits_a_long_label_beside_the_submenu_arrow",
        "fr",
        720.,
        |cx, app| {
            let (row, painted, full) = painted_line(
                cx,
                app,
                "tab-ctx-set-color",
                &t!("tabCtx.setColor", locale = "fr"),
            );
            assert!(
                (painted - full).abs() <= 1.,
                "painted {painted}px of {full}px"
            );
            assert!((px(704.)..=px(712.)).contains(&row.right()), "{row:?}");
        },
    );
}

#[test]
fn localized_session_tab_menu_stays_inside_narrow_windows_and_shortens_labels() {
    with_menu(
        "localized_session_tab_menu_stays_inside_narrow_windows_and_shortens_labels",
        "fr",
        150.,
        |cx, app| {
            for (id, key) in [
                ("tab-ctx-set-color", "tabCtx.setColor"),
                ("tab-ctx-duplicate-run", "tabCtx.duplicateWithCommand"),
                ("tab-ctx-close-others", "tabCtx.closeInactive"),
            ] {
                let row = cx.debug_bounds(id).unwrap();
                assert!(
                    row.left() >= px(8.) && row.right() <= px(142.),
                    "{id}: {row:?}"
                );
                let (_, painted, full) = painted_line(cx, app, id, &t!(key, locale = "fr"));
                assert!(
                    painted > 0. && painted < full,
                    "{id}: painted {painted}px of {full}px"
                );
            }
        },
    );
}

#[test]
fn localized_session_tab_menu_keeps_short_labels_compact() {
    with_menu(
        "localized_session_tab_menu_keeps_short_labels_compact",
        "zh-TW",
        720.,
        |cx, app| {
            let (row, painted, full) = painted_line(
                cx,
                app,
                "tab-ctx-split-h",
                &t!("tabCtx.splitHorizontal", locale = "zh-TW"),
            );
            assert!(
                (painted - full).abs() <= 1.,
                "painted {painted}px of {full}px"
            );
            assert!((px(190.)..=px(220.)).contains(&row.size.width), "{row:?}");
        },
    );
}
