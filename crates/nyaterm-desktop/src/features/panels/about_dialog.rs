use gpui::{AppContext as _, Context, Window};
use nyaterm_settings_gpui::about::{AboutDialog, AboutLink};
use nyaterm_ui::NyaDialogWindowExt as _;

use crate::features::NyaTermApp;

#[cfg(windows)]
fn conpty_display() -> String {
    use nyaterm_i18n::t;
    use nyaterm_transport::local_conpty::{BUNDLED_VERSION, Backend, status};

    let status = status();
    let bundled = t!("about.conptyBundled", version = BUNDLED_VERSION).to_string();
    let system = if status.fallback {
        t!("about.conptySystemFallback").to_string()
    } else {
        t!("about.conptySystem").to_string()
    };
    if !status.available {
        t!("about.conptyUnavailable").to_string()
    } else if status.active_bundled > 0 && status.active_system > 0 {
        t!("about.conptyMixed", version = BUNDLED_VERSION).to_string()
    } else if status.active_bundled > 0 {
        bundled
    } else if status.active_system > 0 {
        system
    } else if let Some(last) = status.last_used {
        let source = match last {
            Backend::Bundled => bundled,
            Backend::System => system,
        };
        t!("about.conptyLastUsed", source = source).to_string()
    } else {
        t!("about.conptyNotStarted").to_string()
    }
}

impl NyaTermApp {
    pub(in crate::features) fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_nya_dialog(cx) {
            return;
        }
        let content = cx.new(|_| {
            AboutDialog::new(
                self.theme_palette(),
                self.settings.summary().app_icon_color.clone(),
                self.runtime.mode(),
            )
        });
        self.settings.track_about(&content);
        let links = cx.subscribe(&content, |app, _, link: &AboutLink, cx| {
            let url = match link {
                AboutLink::Website => "https://nyaterm.app",
                AboutLink::Issues => "https://github.com/nyakang/nyaterm/issues",
            };
            app.open_external_url_for_ui(url, cx);
        });
        window.open_nya_dialog(cx, move |dialog, _, _cx| {
            let _keep_links_alive = &links;
            #[cfg(windows)]
            content.update(_cx, |view, cx| view.sync_conpty(conpty_display(), cx));
            dialog.width(440.).content(content.clone())
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{AppContext as _, Context, Modifiers, Render, TestAppContext, Window, div};
    use nyaterm_ui::icons::{ABOUT_BLINK_DURATION, ABOUT_ENTRANCE_DURATION};
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            div()
        }
    }

    #[test]
    fn about_dialog_plays_entrance_blinks_on_logo_click_and_replays_on_reopen() {
        let root = TestConfigDir::new("nyaterm-about-dialog-animation");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "about-animation");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|_| Host);
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_about(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_nya_dialog(cx));
        });

        let first = cx.update(|_, cx| {
            app.read(cx)
                .settings
                .about()
                .expect("mounted dialog")
                .downgrade()
        });
        let _observe = cx.update(|_, cx| {
            let view = first.upgrade().unwrap();
            cx.observe(&view, |_, _| {
                panic!("unrelated workspace update notified About")
            })
        });
        app.update(cx, |app, cx| {
            cx.notify();
            app.sync_component_theme(cx);
        });
        cx.run_until_parked();
        drop(_observe);
        let logo_bounds = cx.debug_bounds("about-logo").expect("mounted about-logo");

        // Clicking before the 960 ms logo settle window does not interrupt entrance drawing.
        cx.advance_clock(Duration::from_millis(400));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();

        // Advance past the full ~1.2s entrance choreography.
        cx.advance_clock(ABOUT_ENTRANCE_DURATION);
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Clicking the settled logo triggers a gentle cat blink.
        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(120));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.advance_clock(ABOUT_BLINK_DURATION);
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Dismiss and re-enter: a fresh entrance animation mounts cleanly.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(!window.has_active_nya_dialog(cx));
            assert!(first.upgrade().is_none());
            app.update(cx, |app, cx| app.open_about(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(window.has_active_nya_dialog(cx));
        });
        assert!(cx.debug_bounds("about-logo").is_some());
    }
}
