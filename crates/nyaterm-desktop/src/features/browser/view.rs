//! The browser tab surface: a thin toolbar over a native webview.
//!
//! The webview itself is not a GPUI element — it is a child window owned by the
//! helper process — so this view only does two things: it draws the chrome above
//! the page and it reports where the page belongs. Everything that looks like a
//! control here sends a command; nothing paints page pixels.

use nyaterm_ui::visual::radius;
use std::time::Instant;

use gpui::{
    Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Point,
    StatefulInteractiveElement as _, Styled as _, canvas, div, prelude::FluentBuilder as _, px,
    rgb,
};
use nyaterm_browser::{BrowserCommand, PhysicalRect};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaContextMenu, NyaIconButton, NyaInput, NyaMenuItem, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::browser::{
    FillGate, FillOutcome, FillState, MAX_ZOOM_MILLI, MIN_ZOOM_MILLI, fill,
};
use crate::features::runtime_jobs::await_blocking_job;
use crate::models::WorkspaceTabId;

/// What the tab knows that changes how a load failure reads.
#[derive(Clone, Copy, Default)]
struct FailureContext<'a> {
    /// The page had a username and secret to answer a challenge with.
    has_credentials: bool,
    /// The scheme the server asked for, when the helper could name it.
    challenge: Option<&'a str>,
    /// The identity that was actually sent, so a refusal can name it.
    username: Option<&'a str>,
    /// Whether this tab's helper can accept a one-time certificate exception.
    certificate_exception_supported: bool,
}

/// The sentence a page-load failure deserves.
///
/// The helper reports failures by name (`nyaterm_browser::error`), because it has
/// no locale; this is where the name becomes something a user can act on. Text
/// that is not a failure name — a spawn error, a helper that exited — is already
/// a sentence and is shown unchanged.
fn browser_error_text(error: &str, context: FailureContext<'_>) -> String {
    use nyaterm_browser::error as web_error;

    // A page whose process died did not fail to load — it was thrown away. The
    // only useful instruction is that asking again is the way back, which the
    // toolbar's reload button now is.
    if web_error::is_process_failure(error) {
        return t!("browser.errorProcessExited").to_string();
    }
    if !web_error::is_known_code(error) {
        return error.to_string();
    }
    // A certificate failure has exactly one useful answer, and it is an action:
    // the connection has to accept the certificate before the page can open.
    // Engines without a scoped exception can only point at the system trust
    // store, because offering an action that cannot work is worse than none.
    if web_error::is_certificate_error(error) {
        return if context.certificate_exception_supported {
            t!("browser.errorCertificate").to_string()
        } else {
            t!("browser.errorCertificateSystemTrust").to_string()
        };
    }
    match error {
        "host_name_not_resolved" => t!("browser.errorHostNotFound").to_string(),
        "timeout" => t!("browser.errorTimeout").to_string(),
        "cannot_connect" | "connection_aborted" | "connection_reset" | "disconnected"
        | "server_unreachable" => t!("browser.errorCannotConnect").to_string(),
        // Three different problems share one runtime status, and they need
        // three different answers: nothing to send, a secret that was refused,
        // and a domain logon that no password can satisfy.
        "authentication_credentials_required" => match context.challenge {
            Some("negotiate" | "ntlm") => t!("browser.errorWindowsIntegratedAuth").to_string(),
            // Naming the identity is what turns "check your password" into
            // something the user can verify: a connection that still holds the
            // old default username looks identical to a wrong password
            // otherwise.
            _ if context.has_credentials => match context.username {
                Some(username) if !username.is_empty() => {
                    t!("browser.errorCredentialsRejected", username = username).to_string()
                }
                _ => t!("browser.errorCredentialsRejectedAnonymous").to_string(),
            },
            _ => t!("browser.errorCredentialsRequired").to_string(),
        },
        "proxy_authentication_required" => t!("browser.errorProxyAuthRequired").to_string(),
        _ => t!("browser.errorLoadFailed").to_string(),
    }
}

impl NyaTermApp {
    pub(in crate::features) fn browser_tab_content(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(tab) = self.browser.get(id) else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let url = tab.url.clone();
        // History belongs to the webview. With no helper there is nothing left
        // that could go back, so the buttons are off rather than enabled and
        // silently doing nothing — a crashed page would otherwise look like a
        // toolbar that ignores clicks.
        let live = tab.helper.is_some();
        let can_back = tab.can_back && live;
        let can_forward = tab.can_forward && live;
        let loading = tab.loading;
        // Kept beside the sentence: a certificate failure offers a way past it,
        // which needs to know the failure was about a certificate.
        let error_code = tab.error.clone();
        // A tab with no helper has nothing to ask: `Reload` would go to a webview
        // that no longer exists. That is the one case the reload button restarts
        // the page instead of asking it. A live helper that merely failed to load
        // a document (a `401`, a certificate, an offline console) still answers
        // `Reload` — the webview is there, only the page is missing, so the
        // ordinary reload is the right action and the fastest one.
        let failed = !live;
        let certificate = tab.certificate.clone();
        // The action only exists where the engine can scope the exception. On
        // Linux the helper refuses one, so the banner explains the system trust
        // store instead of offering a button that cannot work.
        let certificate_error = live && tab.offers_certificate_exception();
        // An authentication failure that this build cannot answer has one way
        // forward, and it is the system browser: it can use the Windows account
        // that a stored password could never stand in for.
        let authentication_error =
            error_code.as_deref() == Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED);
        let login = tab
            .credentials
            .as_ref()
            .map(|credentials| credentials.username.clone());
        let failure = FailureContext {
            has_credentials: tab.credentials.is_some(),
            challenge: tab.auth_scheme.as_deref(),
            username: login.as_deref(),
            certificate_exception_supported: tab.certificate_exception_supported,
        };
        let error = error_code.map(|error| browser_error_text(&error, failure));
        // The page area is what a failure replaces. The address bar above it is
        // the way out of every failure — another address, a retry, the system
        // browser — so it has to stay visible and usable whatever the page did:
        // covering it would leave a failed tab with no way forward at all.
        let mut page = self.browser_surface(id, cx);
        if let Some(error) = error {
            let retry_id = id.to_string();
            // Rendered over the page area only: the helper hides the webview
            // when the tab holds an error, so there is no native child above
            // this layer to swallow the click.
            page = div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .relative()
                .child(page)
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .bg(rgb(palette.bg))
                        .child(
                            div()
                                .max_w(px(520.))
                                .px_6()
                                .text_sm()
                                .text_center()
                                .text_color(rgb(palette.text_muted))
                                .child(error),
                        )
                        .when_some(certificate, |panel, (origin, fingerprint)| {
                            panel.child(
                                div()
                                    .max_w(px(520.))
                                    .px_6()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{origin}\nSHA-256: {fingerprint}")),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .when(authentication_error, |row| {
                                    let external_id = id.to_string();
                                    row.child(
                                        NyaButton::new(
                                            format!("browser-external-error-{id}"),
                                            t!("browser.openExternal"),
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                app.open_browser_tab_externally(&external_id, cx);
                                            }),
                                        ),
                                    )
                                })
                                .when(certificate_error, |row| {
                                    // The page is one click away, so the way
                                    // past a self-signed certificate belongs
                                    // here rather than only in the editor.
                                    let trust_id = id.to_string();
                                    row.child(
                                        NyaButton::new(
                                            format!("browser-trust-{id}"),
                                            t!("browser.trustCertificateOnce"),
                                        )
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                app.trust_browser_certificate(&trust_id, cx);
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    NyaIconButton::new(
                                        format!("browser-retry-{id}"),
                                        "icons/fe/refresh.svg",
                                    )
                                    .size(px(32.))
                                    .icon_size(px(18.))
                                    .tooltip(t!("browser.retry"))
                                    .on_click(cx.listener(
                                        move |app, _, _, cx| {
                                            app.retry_browser_tab(&retry_id, cx);
                                        },
                                    )),
                                ),
                        ),
                )
                .into_any_element();
        }
        let mut viewport = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.bg))
            .child(self.browser_toolbar(id, &url, can_back, can_forward, loading, failed, cx));
        if self.browser.get(id).is_some_and(|tab| tab.find_visible) {
            viewport = viewport.child(self.browser_find_bar(id, cx));
        }
        viewport.child(page).into_any_element()
    }

    /// The toolbar state is deliberately flat; each value is a snapshot of the
    /// same tab and not worth a wrapper struct at this call site.
    #[expect(clippy::too_many_arguments)]
    fn browser_toolbar(
        &mut self,
        id: &str,
        url: &str,
        can_back: bool,
        can_forward: bool,
        loading: bool,
        failed: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let palette = self.theme_palette();
        let progress = self
            .browser
            .get(id)
            .map(|tab| tab.progress.clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let mut toolbar = div()
            .h(px(self.effective_ui_metrics().toolbar_height()))
            .flex_none()
            .relative()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface));

        for (suffix, icon, tooltip, enabled, command) in [
            (
                "back",
                "icons/fe/arrow-left.svg",
                t!("browser.back"),
                can_back,
                BrowserCommand::Back,
            ),
            (
                "forward",
                "icons/fe/arrow-right.svg",
                t!("browser.forward"),
                can_forward,
                BrowserCommand::Forward,
            ),
        ] {
            let id_owned = id.to_string();
            let command = command.clone();
            toolbar = toolbar.child(
                NyaIconButton::new(format!("browser-{suffix}-{id}"), icon)
                    .size(px(26.))
                    .icon_size(px(15.))
                    .tooltip(tooltip)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if enabled {
                            app.send_browser_command(&id_owned, command.clone(), cx);
                        }
                    })),
            );
        }

        // One button, two jobs: while a page is loading the only useful action
        // is stopping it, and once it has loaded the only useful action is
        // asking for it again. Chrome, Firefox and Edge all do this, so a
        // separate stop button would only be one more thing to learn.
        //
        // A failed tab is the third case: `Reload` would go to a webview that
        // is gone or dead and disappear without a trace, so the button restarts
        // the page instead — the same work the error page's retry does.
        let reload_id = id.to_string();
        let (reload_icon, reload_tooltip) = if failed {
            ("icons/fe/refresh.svg", t!("browser.retry"))
        } else if loading {
            ("icons/fe/stop.svg", t!("browser.stop"))
        } else {
            ("icons/fe/refresh.svg", t!("browser.reload"))
        };
        toolbar = toolbar.child(
            NyaIconButton::new(format!("browser-reload-{id}"), reload_icon)
                .size(px(26.))
                .icon_size(px(15.))
                .tooltip(reload_tooltip)
                .on_click(cx.listener(move |app, _, _, cx| {
                    if failed {
                        app.retry_browser_tab(&reload_id, cx);
                        return;
                    }
                    let command = if loading {
                        BrowserCommand::Stop
                    } else {
                        BrowserCommand::Reload
                    };
                    app.send_browser_command(&reload_id, command, cx);
                })),
        );

        // The address is an input, not a label: a management page that only
        // accepts a different path must not force the user back to the
        // connections list to change one segment.
        let address = self.browser.get(id).and_then(|tab| tab.address.clone());
        let address_row = match address {
            Some(address) => div()
                .flex_1()
                .min_w_0()
                .h(px(24.))
                .text_xs()
                // The page's child window otherwise keeps Win32 focus, and the
                // keystrokes for this field would go to the webview.
                .capture_any_mouse_down(cx.listener(|_, _, window, _| {
                    crate::features::browser::focus_browser_chrome(window);
                }))
                .child(NyaInput::new(&address))
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .px_2()
                .truncate()
                .text_xs()
                .text_color(rgb(palette.text))
                .child(url.to_string())
                .into_any_element(),
        };
        toolbar = toolbar.child(address_row);

        let zoom_milli = self
            .browser
            .get(id)
            .map(|tab| tab.zoom_milli)
            .unwrap_or(1000);
        toolbar = toolbar.child(self.browser_zoom_controls(id, zoom_milli, cx));

        let find_id = id.to_string();
        let find_active = self.browser.get(id).is_some_and(|tab| tab.find_visible);
        toolbar = toolbar.child(
            NyaIconButton::new(format!("browser-find-{id}"), "icons/fe/search.svg")
                .size(px(26.))
                .icon_size(px(14.))
                .tooltip(t!("browser.find"))
                .toggled(find_active)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.toggle_browser_find(&find_id, cx);
                })),
        );

        toolbar = toolbar.child(self.browser_usage_button(id, cx));

        // The page's own login form is the one thing the embedded tab can fill
        // without becoming a password channel: one script, one answer. The
        // tooltip carries the reason whenever the control is unavailable, so a
        // disabled button never reads as a broken one.
        let (fill_gate, fill_pending, fill_settled) = self
            .browser
            .get(id)
            .map(|tab| {
                (
                    fill::gate(tab, tab.has_page(), Instant::now()),
                    matches!(tab.fill, FillState::Pending { .. }),
                    match tab.fill {
                        FillState::Settled { outcome, .. } => Some(outcome),
                        _ => None,
                    },
                )
            })
            .unwrap_or((FillGate::NoPage, false, None));
        let fill_tooltip = match fill_gate {
            FillGate::Ready => match fill_settled {
                Some(FillOutcome::NoForm) => t!("browser.fillNoForm").to_string(),
                Some(FillOutcome::Failed) => t!("browser.fillFailed").to_string(),
                _ => t!("browser.fillCredentials").to_string(),
            },
            FillGate::Busy => t!("browser.fillPending").to_string(),
            FillGate::PageFailed => t!("browser.fillDisabledPageFailed").to_string(),
            FillGate::Unsupported => t!("browser.fillDisabledUnsupported").to_string(),
            FillGate::NoCredentials => t!("browser.fillDisabledNoCredentials").to_string(),
            FillGate::ForeignOrigin => t!("browser.fillDisabledForeignOrigin").to_string(),
            FillGate::NoPage => t!("browser.fillDisabledNoPage").to_string(),
        };
        let fill_ready = fill_gate.is_ready();
        let fill_id = id.to_string();
        toolbar = toolbar.child(
            NyaIconButton::new(format!("browser-fill-{id}"), "icons/fe/key.svg")
                .size(px(26.))
                .icon_size(px(15.))
                .tooltip(fill_tooltip)
                .toggled(fill_pending)
                .on_click(cx.listener(move |app, _, _, cx| {
                    if fill_ready {
                        app.fill_browser_credentials(&fill_id, cx);
                    }
                })),
        );

        let id_owned = id.to_string();
        toolbar = toolbar.child(
            NyaIconButton::new(format!("browser-external-{id}"), "icons/session/unplug.svg")
                .size(px(26.))
                .icon_size(px(15.))
                .tooltip(t!("browser.openExternal"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.open_browser_tab_externally(&id_owned, cx);
                })),
        );
        let _ = loading;
        if loading {
            toolbar = toolbar.child(
                div()
                    .debug_selector(|| "browser-progress".to_string())
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .h(px(2.))
                    .w(gpui::relative(progress.max(0.05)))
                    .bg(rgb(palette.accent)),
            );
        }
        toolbar
    }

    /// Zoom out / reset / zoom in, with the current level between them.
    fn browser_zoom_controls(
        &mut self,
        id: &str,
        zoom_milli: u32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let zoom_out = id.to_string();
        let zoom_reset = id.to_string();
        let zoom_in = id.to_string();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_0p5()
            .child(self.browser_text_button(
                format!("browser-zoom-out-{id}"),
                "\u{2212}",
                t!("browser.zoomOut").to_string(),
                zoom_milli > MIN_ZOOM_MILLI,
                palette.text_muted,
                cx,
                move |app, cx| app.zoom_browser_tab(&zoom_out, -1, cx),
            ))
            .child(
                div()
                    .id(gpui::SharedString::from(format!("browser-zoom-reset-{id}")))
                    .min_w(px(38.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::SMALL)
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(palette.hover)))
                    .tooltip(move |window, cx| {
                        NyaTooltip::new(t!("browser.zoomReset")).build(window, cx)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.zoom_browser_tab(&zoom_reset, 0, cx);
                    }))
                    .child(format!("{}%", zoom_milli / 10)),
            )
            .child(self.browser_text_button(
                format!("browser-zoom-in-{id}"),
                "+",
                t!("browser.zoomIn").to_string(),
                zoom_milli < MAX_ZOOM_MILLI,
                palette.text_muted,
                cx,
                move |app, cx| app.zoom_browser_tab(&zoom_in, 1, cx),
            ))
            .into_any_element()
    }

    /// A small text button, used where an icon would be less legible than a
    /// character (zoom steps) or a number (the usage badge).
    ///
    /// The argument list mirrors the toolbar layout; grouping it would add
    /// indirection at both call sites.
    #[expect(clippy::too_many_arguments)]
    fn browser_text_button(
        &mut self,
        element_id: String,
        label: &str,
        tooltip: String,
        enabled: bool,
        color: u32,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let hover = palette.hover;
        let mut button = div()
            .id(gpui::SharedString::from(element_id))
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::SMALL)
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .text_color(rgb(if enabled { color } else { palette.text_dimmed }));
        if enabled {
            button = button.cursor_pointer();
        }
        button
            .hover(move |this| this.bg(rgb(hover)))
            .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
            .on_click(cx.listener(move |app, _, _, cx| {
                if enabled {
                    action(app, cx);
                }
            }))
            .child(label.to_string())
            .into_any_element()
    }

    /// Budget badge: how many pages are live, and what they are assumed to cost.
    fn browser_usage_button(&mut self, id: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let budget = usize::from(self.settings.summary().browser_max_live_tabs).max(1);
        let usage = self.browser.usage(budget);
        let app = cx.weak_entity();
        let badge = div()
            .id(gpui::SharedString::from(format!("browser-usage-{id}")))
            .h(px(22.))
            .px_1p5()
            .flex()
            .items_center()
            .gap_1()
            .rounded(radius::SMALL)
            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
            .text_color(rgb(if usage.at_budget() {
                palette.warning
            } else {
                palette.text_dimmed
            }))
            .cursor_pointer()
            .hover(move |this| this.bg(rgb(palette.hover)))
            .tooltip(move |window, cx| NyaTooltip::new(t!("browser.usageHint")).build(window, cx))
            .child(format!("{}/{}", usage.live, usage.budget));
        NyaContextMenu::new_dynamic(badge, move |_, cx| {
            let Some(app) = app.upgrade() else {
                return Vec::new();
            };
            let (items, total) = {
                let app = app.read(cx);
                let items: Vec<(String, String)> = app
                    .browser
                    .tabs()
                    .map(|(id, tab)| {
                        let state = if tab.helper.is_some() && !tab.evicted {
                            t!("browser.usageLive").to_string()
                        } else if tab.evicted {
                            t!("browser.usageStopped").to_string()
                        } else {
                            t!("browser.usageIdle").to_string()
                        };
                        (id.clone(), format!("{}  ·  {}", tab.display_title(), state))
                    })
                    .collect();
                (
                    items,
                    app.browser
                        .usage(usize::from(app.settings.summary().browser_max_live_tabs).max(1)),
                )
            };
            let mut menu = vec![NyaMenuItem::label(format!(
                "{} · ~{} MB / {}",
                t!("browser.usageSummary", live = total.live, open = total.open),
                total.estimated_mb,
                t!("browser.usageBudget", budget = total.budget)
            ))];
            menu.extend(items.into_iter().map(|(id, label)| {
                let app = app.downgrade();
                NyaMenuItem::action(label).on_click(move |_, _, cx| {
                    let key = WorkspaceTabId::Browser(id.clone()).layout_key();
                    let app = app.clone();
                    cx.defer(move |cx| {
                        let _ = app.update(cx, |app, cx| app.activate_workspace_tab(&key, cx));
                    });
                })
            }));
            menu
        })
        .into_any_element()
    }

    /// Find bar under the toolbar.
    fn browser_find_bar(&mut self, id: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let Some(tab) = self.browser.get(id) else {
            return div().into_any_element();
        };
        let find = tab.find_input.clone();
        let found = tab.find_found;
        let close_id = id.to_string();
        let next_id = id.to_string();
        let prev_id = id.to_string();
        let mut row = div()
            .h(px(self.effective_ui_metrics().form_control_height()))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface));
        if let Some(find) = find {
            row = row.child(
                div()
                    .w(px(220.))
                    .h(px(self.effective_ui_metrics().form_control_height()))
                    .text_xs()
                    .capture_any_mouse_down(cx.listener(|_, _, window, _| {
                        crate::features::browser::focus_browser_chrome(window);
                    }))
                    .child(NyaInput::new(&find)),
            );
        }
        if let Some(found) = found {
            row = row.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(if found {
                        palette.text_dimmed
                    } else {
                        palette.danger
                    }))
                    .child(if found {
                        t!("browser.findMatch").to_string()
                    } else {
                        t!("browser.findNoMatch").to_string()
                    }),
            );
        }
        row.child(
            NyaIconButton::new(format!("browser-find-prev-{id}"), "icons/fe/arrow-left.svg")
                .size(px(22.))
                .icon_size(px(12.))
                .tooltip(t!("browser.findPrevious"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let query = app
                        .browser
                        .get(&prev_id)
                        .map(|tab| tab.find_query.clone())
                        .unwrap_or_default();
                    app.find_in_browser_tab(&prev_id, &query, false, cx);
                })),
        )
        .child(
            NyaIconButton::new(
                format!("browser-find-next-{id}"),
                "icons/fe/arrow-right.svg",
            )
            .size(px(22.))
            .icon_size(px(12.))
            .tooltip(t!("browser.findNext"))
            .on_click(cx.listener(move |app, _, _, cx| {
                let query = app
                    .browser
                    .get(&next_id)
                    .map(|tab| tab.find_query.clone())
                    .unwrap_or_default();
                app.find_in_browser_tab(&next_id, &query, true, cx);
            })),
        )
        .child(
            NyaIconButton::new(format!("browser-find-close-{id}"), "icons/fe/delete.svg")
                .size(px(22.))
                .icon_size(px(12.))
                .tooltip(t!("common.close"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.toggle_browser_find(&close_id, cx);
                })),
        )
        .into_any_element()
    }

    /// The page area. A canvas reports where the native view belongs; the helper
    /// then moves its window there.
    fn browser_surface(&mut self, id: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        let app = cx.entity();
        let session = id.to_string();
        let palette = self.theme_palette();
        // No helper and no failure means "not started yet": either the frame
        // clock has not reached it, or its sign-in answer is still being read.
        // Both look like a blank rectangle, and a blank rectangle is exactly
        // what a broken tab used to look like.
        let opening = self.browser.get(id).is_some_and(|tab| {
            tab.helper.as_ref().is_none_or(|helper| !helper.is_ready()) && tab.error.is_none()
        });
        let instance = self
            .browser
            .get(id)
            .map(|tab| (tab.instance, tab.generation));
        let opening_label = match self.browser.get(id) {
            Some(tab) if tab.native.is_none() => t!("browser.preparingComponent"),
            Some(tab) if tab.credentials_pending => t!("browser.preparingCredentials"),
            Some(tab) if tab.helper.is_none() => t!("browser.waitingForSlot"),
            _ => t!("browser.opening"),
        };
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .bg(rgb(palette.surface))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let clipped = bounds
                            .intersect(&Bounds::new(Point::default(), window.viewport_size()));
                        let rect = browser_phys_rect(clipped, window.scale_factor());
                        let app = app.clone();
                        let session = session.clone();
                        // Deferred: layout must not mutate application state
                        // while the scene is being built.
                        window.defer(cx, move |window, cx| {
                            app.update(cx, |this, cx| {
                                if this
                                    .browser
                                    .get(&session)
                                    .map(|tab| (tab.instance, tab.generation))
                                    == instance
                                {
                                    this.update_browser_viewport(&session, rect, window, cx);
                                }
                            });
                        });
                        bounds
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
            .when(opening, |element| {
                element.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(opening_label),
                        ),
                )
            })
            .into_any_element()
    }

    fn update_browser_viewport(
        &mut self,
        id: &str,
        rect: PhysicalRect,
        _window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.rect == rect {
            return;
        }
        tab.rect = rect;
        self.request_browser_surface_sync(_window, true, cx);
        cx.notify();
    }

    /// Sends one navigation command to the tab's helper, if it is running.
    pub(in crate::features) fn send_browser_command(
        &mut self,
        id: &str,
        command: BrowserCommand,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get(id) else {
            return;
        };
        if let Some(helper) = tab.helper.as_ref() {
            let _ = helper.send(command);
        }
        cx.notify();
    }

    /// Writes the connection's identity and secret into the page's own form.
    ///
    /// The command carries the secret once, the host splices it into a script it
    /// runs and drops, and the only thing that comes back is which fields were
    /// filled. Nothing about the page is submitted: these consoles usually want a
    /// captcha or a second factor, and an automatic submit would turn "filled"
    /// into "login failed" without the user seeing why.
    pub(in crate::features) fn fill_browser_credentials(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        let now = Instant::now();
        if !fill::gate(tab, tab.has_page(), now).is_ready() {
            cx.notify();
            return;
        }
        let (Some(credentials), Some(helper)) = (&tab.credentials, &tab.helper) else {
            return;
        };
        tab.fill_token = tab.fill_token.wrapping_add(1);
        let token = tab.fill_token;
        let instance = tab.instance;
        tab.fill = FillState::Pending {
            token,
            generation: tab.generation,
            since: now,
        };
        if helper
            .send(BrowserCommand::FillLogin {
                token,
                username: credentials.username.clone(),
                password: credentials.password.clone(),
                submit: false,
            })
            .is_err()
        {
            tab.fail_pending_fill(instance, token);
        } else {
            let id = id.to_owned();
            let timer = cx.background_executor().timer(fill::FILL_TIMEOUT);
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.browser.get_mut(&id)
                        && tab.fail_pending_fill(instance, token)
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Replaces a failed helper: clears the error so the next drive restarts it.
    ///
    /// Launch-time policy is re-read from the connection first. An appliance
    /// console that serves a self-signed certificate fails until the connection
    /// accepts it, and the natural sequence — fix the connection, come back,
    /// press retry — would otherwise keep the page on the old policy until the
    /// tab was closed and reopened.
    pub(in crate::features) fn retry_browser_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let connection = self.connection_state.connection_by_id(id).cloned();
        if let Some(connection) = connection.as_ref()
            && let Some(message) = self.browser_configuration_error(connection)
        {
            if let Some(tab) = self.browser.get_mut(id) {
                tab.error = Some(message);
            }
            cx.notify();
            return;
        }
        let allow_invalid_certificates = connection
            .as_ref()
            .map(|connection| connection.config.browser_allow_invalid_certificates());
        // Take the helper out of the tab first: retiring it needs `&self`, and
        // the tab borrow below would otherwise outlive the call.
        let retiring = self.browser.get_mut(id).and_then(|tab| tab.helper.take());
        if let Some(helper) = retiring {
            // The tab restarts right away on the same profile, so the
            // directory must survive this teardown.
            self.retire_browser_helper(id, helper, false);
        }
        if let Some(tab) = self.browser.get_mut(id) {
            if let Some(allow_invalid_certificates) = allow_invalid_certificates {
                tab.allow_invalid_certificates = allow_invalid_certificates;
            }
            tab.generation = tab.generation.wrapping_add(1);
            tab.navigation = 0;
            tab.certificate = None;
            tab.error = None;
            tab.initialized = false;
            tab.credentials_sent = false;
            // The resolve below sets this again; clearing it here keeps a tab
            // from staying "waiting for credentials" when the connection is
            // gone and nothing will ever answer.
            tab.credentials_pending = false;
            tab.credentials_pending_since = None;
            // A retry scheduled for the failure being dismissed must not fire
            // against the page this retry is about to start.
            // The page starts over, so the history the buttons would step
            // through no longer exists.
            tab.can_back = false;
            tab.can_forward = false;
            tab.evicted = false;
            tab.sync.forget();
        }
        // macOS embeds WKWebView in process; no helper component exists there.
        if !cfg!(target_os = "macos") {
            self.request_browser_component(id, cx);
        }
        // A retry always rebuilds the route: the user may have just fixed an
        // authenticated proxy, a ProxyCommand or a jump host in the editor.
        // The frame driver waits for `relay_pending` to clear before starting
        // the new helper.
        if let Some(connection) = connection.as_ref() {
            self.prepare_browser_proxy(id, connection, true, cx);
        }
        // The identity is part of the same policy: a page that failed on a
        // password prompt is fixed by filling the connection in and pressing
        // retry, not by reopening the tab.
        if let Some(connection) = connection.as_ref() {
            self.resolve_browser_credentials(id, connection, cx);
        }
        cx.notify();
    }

    /// Accepts this page's certificate and loads it again.
    ///
    /// Acceptance binds the displayed origin and fingerprint and lasts only
    /// for this helper generation. It never changes the persisted exception.
    pub(in crate::features) fn trust_browser_certificate(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.browser.get_mut(id)
            && tab.offers_certificate_exception()
            && let Some((origin, fingerprint)) = tab.certificate.clone()
            && let Some(helper) = tab.helper.as_ref()
            && helper
                .send(BrowserCommand::TrustCertificate {
                    origin,
                    fingerprint,
                })
                .is_ok()
        {
            tab.certificate = None;
            tab.error = None;
            tab.loading = true;
        }
        cx.notify();
    }

    /// Opens the tab's current address in the system browser.
    pub(in crate::features) fn open_browser_tab_externally(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get(id) else {
            return;
        };
        // The system browser answers its own prompts, so a page reached through
        // a proxy, with saved credentials or past a trusted certificate still
        // opens — those settings just cannot follow it out there. Report the
        // degradation instead of refusing the open, which left the toolbar
        // button dead for exactly the connections that carry credentials.
        let limited = tab.proxy.is_some()
            || tab.credentials.is_some()
            || tab.allow_invalid_certificates
            || tab.certificate.is_some();
        // On a platform without a webview proxy API (pre-14 macOS, Wayland) an
        // embedded tab never exists for a proxied connection, but the toolbar
        // can still be reached from a tab opened before the proxy was
        // configured; explain that the proxy is the reason the page is leaving
        // the app rather than showing the generic warning.
        let proxy_fallback = tab.proxy.is_some()
            && !nyaterm_core::browser::platform_supports_embedded_proxy(
                nyaterm_core::browser::host_platform(),
                nyaterm_browser::macos_major_version(),
            );
        // A failed load can leave the page address empty; the saved origin or
        // start URL is still what the user asked for. With neither, say so
        // instead of spawning a launcher that can only fail.
        let target = tab.external_target().map(str::to_string);
        let Some(url) = target else {
            self.shell.set_status(t!("browser.noAddress").to_string());
            cx.notify();
            return;
        };
        // Same rule as the connection start path: never call `ShellExecuteW`
        // from the UI thread, because it pumps messages and can re-enter the
        // application while this click handler still holds it.
        let task = self
            .blocking_jobs
            .submit_task("browser-open-external", move |_| {
                crate::platform::external::open_url(&url)
            });
        cx.spawn(async move |this, cx| {
            let result = match await_blocking_job(task).await {
                Ok(result) => result,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                match result {
                    Err(error) => {
                        this.shell
                            .set_status(t!("browser.addressInvalid", error = error).to_string());
                    }
                    Ok(()) if proxy_fallback => {
                        this.shell
                            .set_status(t!("connection.browserProxyExternalFallback").to_string());
                    }
                    Ok(()) if limited => {
                        this.shell
                            .set_status(t!("connection.browserExternalLimited").to_string());
                    }
                    Ok(()) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Title for the tab strip.
    pub(in crate::features) fn browser_tab_title(&self, id: &str) -> String {
        self.browser
            .get(id)
            .map(|tab| tab.display_title())
            .unwrap_or_default()
    }
}

/// Converts a logical viewport rectangle into the physical pixels the helper
/// expects. Native children are positioned in physical coordinates on every
/// platform, so this conversion has to happen once, here.
fn browser_phys_rect(bounds: Bounds<gpui::Pixels>, scale: f32) -> PhysicalRect {
    PhysicalRect::new(
        (f32::from(bounds.origin.x) * scale).round() as i32,
        (f32::from(bounds.origin.y) * scale).round() as i32,
        (f32::from(bounds.size.width) * scale)
            .round()
            .clamp(0., 16_384.) as i32,
        (f32::from(bounds.size.height) * scale)
            .round()
            .clamp(0., 16_384.) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::{FailureContext, browser_error_text, browser_phys_rect};
    use crate::features::browser::BrowserTab;
    use gpui::{Bounds, point, px, size};
    use nyaterm_i18n::t;

    #[test]
    fn the_viewport_is_reported_in_physical_pixels() {
        let rect = browser_phys_rect(
            Bounds::new(point(px(10.), px(20.)), size(px(800.), px(600.))),
            1.5,
        );
        assert_eq!((rect.x, rect.y), (15, 30));
        assert_eq!((rect.width, rect.height), (1200, 900));
    }

    #[test]
    fn a_collapsed_viewport_is_reported_as_empty_not_negative() {
        let rect = browser_phys_rect(
            Bounds::new(point(px(0.), px(0.)), size(px(-4.), px(0.))),
            1.0,
        );
        assert_eq!((rect.width, rect.height), (0, 0));
        assert!(rect.is_empty());
    }

    #[test]
    fn a_failed_page_falls_back_to_its_saved_address_for_external_open() {
        let mut tab = BrowserTab::new("test".into(), String::new());
        assert_eq!(tab.external_target(), None);
        tab.origin_url = "https://10.11.5.69".into();
        tab.start_url = "https://10.11.5.69/".into();
        assert_eq!(tab.external_target(), Some("https://10.11.5.69"));
        tab.origin_url.clear();
        assert_eq!(tab.external_target(), Some("https://10.11.5.69/"));
    }

    #[test]
    fn certificate_advice_matches_whether_an_exception_can_be_scoped() {
        let unsupported = FailureContext {
            certificate_exception_supported: false,
            ..Default::default()
        };
        assert_eq!(
            browser_error_text(nyaterm_browser::error::CERTIFICATE_INVALID, unsupported),
            t!("browser.errorCertificateSystemTrust").to_string()
        );
        let supported = FailureContext {
            certificate_exception_supported: true,
            ..Default::default()
        };
        assert_eq!(
            browser_error_text(nyaterm_browser::error::CERTIFICATE_INVALID, supported),
            t!("browser.errorCertificate").to_string()
        );
    }
}
