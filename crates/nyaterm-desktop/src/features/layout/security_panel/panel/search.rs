use gpui::{App, Context, FontWeight, Keystroke, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDialogWindowExt, NyaIconButton, NyaSearchInput};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::SecurityAuthTab;

const SEARCH_ID: &str = "security.search";

fn title(tab: SecurityAuthTab) -> SharedString {
    t!(match tab {
        SecurityAuthTab::Keys => "securityAuth.keyManagement",
        SecurityAuthTab::Passwords => "passwordManager.title",
        SecurityAuthTab::Credentials => "credentialManager.title",
        SecurityAuthTab::Otp => "otpManager.title",
        SecurityAuthTab::KnownHosts => "securityAuth.knownHostsTitle",
    })
    .into()
}

fn placeholder(tab: SecurityAuthTab) -> SharedString {
    t!("securityAuth.search", title = title(tab)).into()
}

impl NyaTermApp {
    pub(in crate::features) fn try_focus_security_search(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let primary = if cfg!(target_os = "macos") {
            key.modifiers.platform && !key.modifiers.control
        } else {
            key.modifiers.control && !key.modifiers.platform
        };
        if key.key != "f"
            || !primary
            || key.modifiers.shift
            || key.modifiers.alt
            || !self.security.panel_focus.contains_focused(window, cx)
            || self.security.screen_locked()
            || window.has_active_nya_dialog(cx)
            || self.settings.keybinding_recording().is_some()
        {
            return false;
        }
        self.focus_security_search(window, cx);
        true
    }

    fn focus_security_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.text_input(
            SEARCH_ID,
            "",
            TextInputSetup::placeholder(placeholder(self.security.auth_tab())),
            cx,
        );
        field.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
        cx.notify();
    }

    pub(in crate::features) fn close_security_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.existing_text_input(SEARCH_ID).is_some() {
            self.forget_text_inputs(SEARCH_ID);
            window.focus(&self.security.panel_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn filtered_security_entries<T: Clone>(
        &self,
        entries: &[T],
        cx: &App,
        include: impl Fn(&T, &dyn Fn(&str) -> bool) -> bool,
    ) -> Vec<T> {
        let query = self
            .existing_text_input(SEARCH_ID)
            .map(|field| field.read(cx).value(cx).trim().to_lowercase())
            .unwrap_or_default();
        if query.is_empty() {
            return entries.to_vec();
        }
        let matches = |value: &str| value.to_lowercase().contains(&query);
        entries
            .iter()
            .filter(|entry| include(entry, &matches))
            .cloned()
            .collect()
    }

    pub(super) fn security_toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let tab = self.security.auth_tab();
        let mut bar = div()
            .mx_3()
            .mt_3()
            .flex_none()
            .h(px(28.))
            .flex()
            .items_center()
            .gap_1();
        if let Some(field) = self.existing_text_input(SEARCH_ID) {
            let app = cx.entity();
            let input = NyaSearchInput::new(SEARCH_ID, &field)
                .metrics(self.effective_ui_metrics())
                .compact()
                .trailing(
                    NyaIconButton::new("security-search-close", "icons/close.svg")
                        .size(px(16.))
                        .icon_size(px(10.))
                        .tooltip(t!("common.close"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_security_search(window, cx)
                        })),
                )
                .on_escape(move |window, cx| {
                    app.update(cx, |app, cx| app.close_security_search(window, cx))
                });
            bar = bar.child(div().flex_1().min_w_0().h(px(24.)).child(input));
        } else {
            bar = bar
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(self.theme_palette().text))
                        .child(title(tab)),
                )
                .child(
                    NyaIconButton::new("security-search", "icons/fe/search.svg")
                        .tooltip(placeholder(tab))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.focus_security_search(window, cx)
                        })),
                );
        }
        match tab {
            SecurityAuthTab::Keys => bar.child(
                NyaIconButton::new("security-add-key", "icons/plus.svg")
                    .tooltip(t!("securityAuth.addKey"))
                    .disabled(self.security.key_editor().is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_security_key_editor(None, window, cx)
                    })),
            ),
            SecurityAuthTab::Passwords => bar.child(
                NyaIconButton::new("security-add-password", "icons/plus.svg")
                    .tooltip(t!("passwordManager.add"))
                    .disabled(self.security.password_editor().is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_security_password_editor(None, window, cx)
                    })),
            ),
            SecurityAuthTab::Credentials => bar.child(
                NyaIconButton::new("security-add-credential", "icons/plus.svg")
                    .tooltip(t!("credentialManager.add"))
                    .disabled(self.security.credential_editor().is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_security_credential_editor(None, window, cx)
                    })),
            ),
            SecurityAuthTab::Otp => {
                let importing = self.security.otp_qr_importing();
                let disabled = importing || self.security.otp_editor().is_some();
                bar.child(
                    NyaIconButton::new("security-otp-scan-qr", "icons/qr.svg")
                        .tooltip(if importing {
                            t!("otpManager.scanningQr")
                        } else {
                            t!("otpManager.scanQr")
                        })
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.import_security_otp_from_qr(window, cx)
                        })),
                )
                .child(
                    NyaIconButton::new("security-add-otp", "icons/plus.svg")
                        .tooltip(t!("otpManager.add"))
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_security_otp_editor(None, window, cx)
                        })),
                )
            }
            SecurityAuthTab::KnownHosts => {
                let disabled =
                    self.security.known_hosts_loading() || self.security.known_hosts_busy();
                bar.child(
                    NyaIconButton::new("security-known-hosts-refresh", "icons/fe/refresh.svg")
                        .tooltip(t!("common.refresh"))
                        .disabled(disabled)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.refresh_security_known_hosts(cx)),
                        ),
                )
                .child(
                    NyaIconButton::new("security-known-hosts-clear", "icons/delete.svg")
                        .tooltip(t!("securityAuth.clearKnownHosts"))
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.request_clear_security_known_hosts(window, cx)
                        })),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window, div,
        prelude::*, px,
    };
    use nyaterm_core::test_support::TestTempDir;

    use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
    use crate::models::SecurityAuthTab;
    use crate::test_support::TestAppCleanup;

    struct Panel(Entity<NyaTermApp>);

    impl Render for Panel {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let panel = self
                .0
                .update(cx, |app, cx| app.security_auth_panel(cx).into_any_element());
            div().w(px(320.)).h(px(500.)).child(panel)
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        });
    }

    #[test]
    fn find_filters_keys_in_place_and_resets_on_escape_and_tab_change() {
        let root = TestTempDir::new("nyaterm-security-search");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "security-search");
        app.update(&mut cx, |app, cx| {
            app.sync_component_theme(cx);
            app.shell.set_left_panel_width_for_test(320.);
            let keys = [("a", "Alpha"), ("b", "Beta")]
                .into_iter()
                .map(|(id, name)| {
                    serde_json::from_value(serde_json::json!({"id":id, "name":name})).unwrap()
                })
                .collect();
            app.security.replace_catalog(keys, vec![], vec![], vec![]);
        });
        let fixture = cx.new(|_| Panel(app.clone()));
        let (_, ref mut cx) =
            cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture, window, cx));
        draw(cx);
        cx.update(|window, cx| window.focus(&app.read(cx).security.panel_focus.clone(), cx));
        draw(cx);
        let top = cx.debug_bounds("security-row-Keys-a").unwrap().top();
        let find = if cfg!(target_os = "macos") {
            "cmd-f"
        } else {
            "ctrl-f"
        };
        cx.simulate_keystrokes(find);
        draw(cx);
        assert!(cx.debug_bounds("security.search-prefix").is_some());
        assert_eq!(cx.debug_bounds("security-row-Keys-a").unwrap().top(), top);
        cx.simulate_input("  bET ");
        draw(cx);
        assert!(cx.debug_bounds("security-row-Keys-a").is_none());
        assert!(cx.debug_bounds("security-row-Keys-b").is_some());
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("security.search-prefix").is_none());
        assert!(cx.debug_bounds("security-row-Keys-a").is_some());
        cx.simulate_keystrokes(find);
        draw(cx);
        cx.simulate_input("absent");
        draw(cx);
        assert!(cx.debug_bounds("security-row-Keys-b").is_none());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.set_security_auth_tab(SecurityAuthTab::Passwords, window, cx);
                assert!(app.existing_text_input(super::SEARCH_ID).is_none());
                assert_eq!(app.security.ssh_keys().len(), 2);
            })
        });
    }
}
