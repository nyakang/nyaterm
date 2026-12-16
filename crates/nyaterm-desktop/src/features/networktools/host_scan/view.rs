//! Host scan child window.
//!
//! The window owns presentation only: it reads the row snapshot the state
//! publishes, and every mutation goes through `NyaTermApp` (start/stop, deep
//! scan, create connection). Nothing here touches the network stack.

use std::net::Ipv4Addr;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, BoxShadow, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, ScrollHandle, Styled,
    Subscription, UniformListScrollHandle, Window, div, prelude::*, px, rgb, rgba, uniform_list,
};
use nyaterm_transport::host_scan::HostScanConfig;
use nyaterm_transport::ping::parse_targets;
use nyaterm_ui::child_window::shell::ChildWindowSpec;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaHorizontalScrollbar, NyaInputShell,
    NyaInputState, NyaMenuAnchor, NyaMenuItem, NyaNumberInput, NyaNumberInputOptions,
    NyaNumberInputState, NyaSwitch, NyaUniformListScrollbar, activate_child_window, nya_root,
};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::ping::view::{LocalIpOption, usable_local_ipv4};
use crate::features::view_widgets::{
    ChildWindowChrome, ChildWindowCloseHandler, child_window_header, child_window_options,
    child_window_root, focus_child_window_shell_if_idle,
};

use super::table::{
    HEADER_HEIGHT, HostScanRowActions, SCROLLBAR_TRACK_WIDTH, header_row, host_scan_row,
    table_width,
};

const DRAWER_INPUT_HEIGHT: f32 = 110.0;
const PARAM_FIELD_WIDTH: f32 = 112.0;
/// Height of the confirmation strip shown before a deep scan starts.
const CONFIRM_HEIGHT: f32 = 96.0;

fn rgb_hex(n: u32) -> Hsla {
    Hsla::from(rgb(n))
}

fn number_options(min: u32, max: u32) -> NyaNumberInputOptions {
    NyaNumberInputOptions::default()
        .range(f64::from(min), f64::from(max))
        .step(1.0)
}

/// Drawer inputs. The number fields are drafts, read and clamped into the
/// transport config only when a scan starts.
struct HostScanDrawer {
    form: Entity<NyaInputState>,
    ping_timeout: Entity<NyaNumberInputState>,
    connect_timeout: Entity<NyaNumberInputState>,
    concurrency: Entity<NyaNumberInputState>,
    /// Local IPv4 addresses, snapshotted off the UI thread on open.
    local_ips: Option<Vec<LocalIpOption>>,
}

pub struct HostScanWindow {
    pub app: Entity<NyaTermApp>,
    pub focus: FocusHandle,
    chrome: ChildWindowChrome,
    /// Built once on first open and kept for the window's lifetime, so reopening
    /// the drawer shows the previous targets instead of an empty form.
    drawer: Option<HostScanDrawer>,
    drawer_open: bool,
    /// Set when the drawer opens; the focus call has to wait one frame for the
    /// input component to mount.
    focus_drawer_on_next_frame: bool,
    /// Locale the drawer's placeholder was built for.
    locale: String,
    /// Host waiting for the deep scan confirmation, if any.
    confirm_deep: Option<Ipv4Addr>,
    /// Generation of the target request already applied to the drawer, so a
    /// request pushed in from another tool is applied exactly once.
    applied_target_request: u64,
    columns_scroll: ScrollHandle,
    rows_scroll: UniformListScrollHandle,
    /// Whether the fixed columns are wider than the viewport. Measured during
    /// prepaint, because only the laid-out table knows the real available width;
    /// the horizontal bar is hidden while it fits.
    horizontal_overflow: bool,
    /// The scan runs on the app entity, so this window has to repaint on its
    /// notifications; without it the table would stay frozen at its first frame.
    _app_subscription: Subscription,
}

impl HostScanWindow {
    pub fn new(app: Entity<NyaTermApp>, chrome: ChildWindowChrome, cx: &mut Context<Self>) -> Self {
        let app_subscription = cx.observe(&app, |this, app, cx| {
            this.sync_locale(cx);
            this.apply_target_request(&app, cx);
            cx.notify();
        });
        // A request that opened this window is already reflected by the seed
        // targets, so it must not be applied a second time here.
        let applied_target_request = app
            .read(cx)
            .networktools
            .host_scan
            .target_request
            .as_ref()
            .map_or(0, |(id, _)| *id);
        Self {
            app,
            focus: cx.focus_handle(),
            chrome,
            drawer: None,
            drawer_open: false,
            focus_drawer_on_next_frame: false,
            locale: rust_i18n::locale().to_string(),
            confirm_deep: None,
            applied_target_request,
            columns_scroll: ScrollHandle::new(),
            rows_scroll: UniformListScrollHandle::new(),
            horizontal_overflow: false,
            _app_subscription: app_subscription,
        }
    }

    /// Input placeholders live inside the input entity, so a locale change has
    /// to push them again.
    fn sync_locale(&mut self, cx: &mut Context<Self>) {
        let locale = rust_i18n::locale().to_string();
        if self.locale == locale {
            return;
        }
        self.locale = locale;
        let placeholder = t!("networktools.hostScan.drawer.formTarget").to_string();
        if let Some(drawer) = self.drawer.as_mut() {
            drawer
                .form
                .update(cx, |state, cx| state.set_placeholder(placeholder, cx));
        }
    }

    fn open_drawer(&mut self, cx: &mut Context<Self>) {
        self.ensure_drawer(cx);
        self.drawer_open = true;
        // The input component mounts during the next frame; focus it after that.
        self.focus_drawer_on_next_frame = true;
        cx.notify();
    }

    /// Put a target chosen in another tool (the ping sweep) into the drawer
    /// draft. The generation keeps a repeated app notification from overwriting
    /// targets the user typed afterwards.
    fn apply_target_request(&mut self, app: &Entity<NyaTermApp>, cx: &mut Context<Self>) {
        let request = app.read(cx).networktools.host_scan.target_request.clone();
        let Some((id, ip)) = request else {
            return;
        };
        if id == self.applied_target_request {
            return;
        }
        self.applied_target_request = id;
        self.ensure_drawer(cx);
        if let Some(form) = self.drawer.as_ref().map(|drawer| drawer.form.clone()) {
            form.update(cx, |state, cx| state.set_content(&ip, cx));
        }
    }

    fn close_drawer(&mut self, cx: &mut Context<Self>) {
        if self.drawer_open {
            self.drawer_open = false;
            cx.notify();
        }
    }

    /// Create the drawer's input entities once. Reopening only flips
    /// `drawer_open`, so the previous targets and parameters survive.
    fn ensure_drawer(&mut self, cx: &mut Context<Self>) {
        if self.drawer.is_some() {
            return;
        }
        let stored = self.app.read(cx).networktools.host_scan.config.clone();
        // Seed the draft with the last targets, so a host pushed in from another
        // tool is visible here even when it started the scan before the drawer
        // was ever opened.
        let seed = self.app.read(cx).networktools.host_scan.targets.join("\n");
        let placeholder = t!("networktools.hostScan.drawer.formTarget").to_string();
        let form = cx.new(|cx| {
            NyaInputState::new(cx, seed)
                .multi_line(Some(5))
                .placeholder(placeholder)
        });
        let number = |value: u64, options: NyaNumberInputOptions, cx: &mut Context<Self>| {
            let seed = value.to_string();
            cx.new(|cx| NyaNumberInputState::new(cx, seed, options))
        };
        let ping_timeout = number(
            stored.ping_timeout_ms,
            number_options(
                HostScanConfig::MIN_PING_TIMEOUT_MS as u32,
                HostScanConfig::MAX_PING_TIMEOUT_MS as u32,
            ),
            cx,
        );
        let connect_timeout = number(
            stored.connect_timeout_ms,
            number_options(
                HostScanConfig::MIN_CONNECT_TIMEOUT_MS as u32,
                HostScanConfig::MAX_CONNECT_TIMEOUT_MS as u32,
            ),
            cx,
        );
        let concurrency = number(
            u64::from(stored.concurrency),
            number_options(
                HostScanConfig::MIN_CONCURRENCY,
                HostScanConfig::MAX_CONCURRENCY,
            ),
            cx,
        );
        self.drawer = Some(HostScanDrawer {
            form,
            ping_timeout,
            connect_timeout,
            concurrency,
            local_ips: None,
        });

        // Interface enumeration is blocking, so snapshot it on the worker thread
        // and publish the finished list back to this window.
        cx.spawn(async move |this, cx| {
            let probe = cx
                .background_executor()
                .spawn(async { usable_local_ipv4() });
            let ips = probe.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(drawer) = this.drawer.as_mut() {
                    drawer.local_ips = Some(ips);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Read the drawer's drafts, falling back to the stored config for blank
    /// fields, and clamp them into the transport's supported ranges.
    fn drawer_config(&self, cx: &App) -> HostScanConfig {
        let stored = self.app.read(cx).networktools.host_scan.config.clone();
        let Some(drawer) = self.drawer.as_ref() else {
            return stored.sanitized();
        };
        let read = |state: &Entity<NyaNumberInputState>, fallback: u64| {
            state
                .read(cx)
                .value(cx)
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map_or(fallback, |value| value as u64)
        };

        HostScanConfig {
            ping: stored.ping,
            resolve_names: stored.resolve_names,
            ping_timeout_ms: read(&drawer.ping_timeout, stored.ping_timeout_ms),
            ping_count: stored.ping_count,
            connect_timeout_ms: read(&drawer.connect_timeout, stored.connect_timeout_ms),
            concurrency: read(&drawer.concurrency, u64::from(stored.concurrency)) as u32,
            name_timeout_ms: stored.name_timeout_ms,
        }
        .sanitized()
    }

    /// Targets typed into the drawer, if the field holds anything usable.
    fn drawer_targets(&self, cx: &App) -> Option<Vec<String>> {
        let drawer = self.drawer.as_ref()?;
        let targets = parse_targets(&drawer.form.read(cx).value(cx));
        (!targets.is_empty()).then_some(targets)
    }

    fn start_scan(&mut self, targets: Vec<String>, cx: &mut Context<Self>) {
        let config = self.drawer_config(cx);
        let app = self.app.clone();
        app.update(cx, |app, cx| app.begin_host_scan(targets, config, cx));
    }

    /// Start a scan from `targets` and hide the drawer, keeping its drafts.
    fn start_scan_and_close(&mut self, targets: Vec<String>, cx: &mut Context<Self>) {
        self.start_scan(targets, cx);
        self.drawer_open = false;
        cx.notify();
    }

    /// Append one local address, skipping it when it is already listed.
    fn insert_target(&mut self, ip: &str, cx: &mut Context<Self>) {
        let Some(form) = self.drawer.as_ref().map(|drawer| drawer.form.clone()) else {
            return;
        };
        form.update(cx, |state, cx| {
            let mut text = state.value(cx);
            if text.lines().any(|line| line.trim() == ip) {
                return;
            }
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(ip);
            state.set_content(&text, cx);
        });
        cx.notify();
    }

    /// Ask the user before a deep scan: a full port sweep creates a lot of real
    /// connections on the target and may trip its IDS.
    fn request_deep_scan(&mut self, ip: Ipv4Addr, cx: &mut Context<Self>) {
        self.confirm_deep = Some(ip);
        cx.notify();
    }

    fn confirm_deep_scan(&mut self, cx: &mut Context<Self>) {
        let Some(ip) = self.confirm_deep.take() else {
            return;
        };
        let app = self.app.clone();
        app.update(cx, |app, cx| app.begin_host_deep_scan(ip, cx));
        cx.notify();
    }

    fn cancel_deep_scan(&mut self, cx: &mut Context<Self>) {
        self.confirm_deep = None;
        let app = self.app.clone();
        app.update(cx, |app, cx| app.stop_host_deep_scan(cx));
        cx.notify();
    }
}

impl Focusable for HostScanWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn param_field(
    label: String,
    state: &Entity<NyaNumberInputState>,
    muted: Hsla,
) -> impl IntoElement {
    div()
        .w(px(PARAM_FIELD_WIDTH))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(11.0)).text_color(muted).child(label))
        .child(NyaNumberInput::new(state))
}

impl Render for HostScanWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let self_entity = cx.entity();
        let app_entity = self.app.clone();
        let palette = self.app.read(cx).theme_palette();

        // Snapshot state from the parent. The rows are an `Arc` clone, so this
        // never deep-copies the table.
        let rows = self.app.read(cx).networktools.host_scan.rows.clone();
        let running = self.app.read(cx).networktools.host_scan.running;
        let probed = self.app.read(cx).networktools.host_scan.probed;
        let alive = self.app.read(cx).networktools.host_scan.alive;
        let elapsed = self.app.read(cx).networktools.host_scan.elapsed_ms;
        let ping_enabled = self.app.read(cx).networktools.host_scan.config.ping;
        let last_error = self.app.read(cx).networktools.host_scan.last_error.clone();
        let has_targets = !self.app.read(cx).networktools.host_scan.targets.is_empty();
        let deep_ip = self.app.read(cx).networktools.host_scan.deep_ip;

        let title = t!("networktools.hostScan.title").to_string();
        window.set_window_title(&title);
        focus_child_window_shell_if_idle(&self.focus, window, cx);

        // ---- Header buttons ----
        let se_add = self_entity.clone();
        let btn_add = NyaButton::new(
            "host-scan-add-drawer",
            t!("networktools.hostScan.header.addTargets").to_string(),
        )
        .variant(NyaButtonVariant::Primary)
        .on_click(move |_, _, cx| {
            se_add.update(cx, |this, cx| this.open_drawer(cx));
        });

        let se_start = self_entity.clone();
        let ae_start = app_entity.clone();
        let start_label = if running {
            t!("networktools.hostScan.header.stop")
        } else {
            t!("networktools.hostScan.header.start")
        };
        let btn_start = NyaButton::new("host-scan-start-stop", start_label.to_string())
            .variant(if running {
                NyaButtonVariant::Danger
            } else {
                NyaButtonVariant::Primary
            })
            .disabled(!running && !has_targets && self.drawer.is_none())
            .on_click(move |_, _, cx| {
                if ae_start.read(cx).networktools.host_scan.running {
                    ae_start.update(cx, |app, cx| app.stop_host_scan(cx));
                    return;
                }
                // Prefer the drawer draft; otherwise rerun the last targets.
                let from_drawer = se_start.read(cx).drawer_targets(cx);
                let stored = ae_start.read(cx).networktools.host_scan.targets.clone();
                let parsed = from_drawer.or_else(|| (!stored.is_empty()).then_some(stored));
                let Some(parsed) = parsed else {
                    return;
                };
                se_start.update(cx, |this, cx| this.start_scan_and_close(parsed, cx));
            });

        // ---- Ping switch ----
        let ae_ping = app_entity.clone();
        let sw_ping = NyaSwitch::new("host-scan-ping")
            .checked(ping_enabled)
            .tooltip(t!("networktools.hostScan.params.pingFirst").to_string())
            .on_click(move |_value, _, cx| {
                let current = ae_ping.read(cx).networktools.host_scan.config.ping;
                ae_ping.update(cx, |app, cx| {
                    app.networktools.host_scan.config.ping = !current;
                    cx.notify();
                });
            });

        let run_state = if running {
            t!("networktools.hostScan.status.running")
        } else {
            t!("networktools.hostScan.status.idle")
        };
        let stats = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .text_size(px(13.0))
            .text_color(rgb_hex(palette.text_muted))
            .child(run_state.to_string())
            .child(div().text_color(rgb_hex(palette.success)).child(format!(
                "{} {alive}",
                t!("networktools.hostScan.header.alive")
            )))
            .child(format!(
                "{} {probed}",
                t!("networktools.hostScan.header.probed")
            ))
            .child(t!("networktools.hostScan.header.elapsed", ms = elapsed).to_string());

        let header = div()
            .w_full()
            .h(px(44.0))
            .flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
            .gap(px(8.0))
            .border_b_1()
            .border_color(rgb_hex(palette.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(btn_add)
                    .child(btn_start)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(sw_ping)
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb_hex(palette.text_muted))
                                    .child(
                                        t!("networktools.hostScan.params.pingFirst").to_string(),
                                    ),
                            ),
                    ),
            )
            .child(stats);

        // ---- Table ----
        let actions = HostScanRowActions {
            add_connection: {
                let app = app_entity.clone();
                Rc::new(
                    move |target: crate::features::networktools::host_scan::open_target::HostScanTarget,
                          cx: &mut App| {
                        app.update(cx, |app, cx| {
                            crate::features::networktools::host_scan::open_target::open_target(
                                app, &target, cx,
                            );
                        });
                    },
                )
            },
            deep_scan: {
                let window_entity = self_entity.clone();
                Rc::new(move |ip: Ipv4Addr, cx: &mut App| {
                    window_entity.update(cx, |this, cx| this.request_deep_scan(ip, cx));
                })
            },
            cancel_deep_scan: {
                let window_entity = self_entity.clone();
                Rc::new(move |_: Ipv4Addr, cx: &mut App| {
                    window_entity.update(cx, |this, cx| this.cancel_deep_scan(cx));
                })
            },
            existing: Rc::new(
                crate::features::networktools::host_scan::open_target::existing_endpoints(
                    self.app.read(cx).connection_state.connections(),
                ),
            ),
        };

        let table = if rows.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(24.0))
                .text_size(px(12.0))
                .text_color(rgb_hex(palette.text_muted))
                .child(t!("networktools.hostScan.empty").to_string())
                .into_any_element()
        } else {
            let row_actions = actions.clone();
            let list = uniform_list(
                "host-scan-rows",
                rows.len(),
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let actions = row_actions.clone();
                    range
                        .filter_map(|index| rows.get(index).map(|row| (index, row)))
                        .map(|(index, row)| host_scan_row(index, row, palette, &actions))
                        .collect::<Vec<_>>()
                },
            )
            .w_full()
            .flex_1()
            .min_h_0()
            .track_scroll(&self.rows_scroll);

            let scrolling_table = div()
                .w_full()
                .min_w(px(table_width()))
                .h_full()
                .flex()
                .flex_col()
                .child(header_row(palette))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list),
                );

            let measure_scroll = self.columns_scroll.clone();
            let measure_entity = cx.weak_entity();
            let viewport = div()
                // Only the laid-out table knows whether the fixed columns fit,
                // so the bar's visibility is decided from the measured scroll
                // range instead of from an assumed viewport width.
                .on_children_prepainted(move |_, _, cx| {
                    let Some(entity) = measure_entity.upgrade() else {
                        return;
                    };
                    let overflow = f32::from(measure_scroll.max_offset().x) > 0.5;
                    if entity.read(cx).horizontal_overflow == overflow {
                        return;
                    }
                    cx.defer(move |cx| {
                        entity.update(cx, |this, cx| {
                            this.horizontal_overflow = overflow;
                            cx.notify();
                        });
                    });
                })
                .id("host-scan-horizontal-viewport")
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&self.columns_scroll)
                .child(scrolling_table);

            let mut layer = div()
                .id("host-scan-table")
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(viewport)
                .child(
                    div()
                        .absolute()
                        .top(px(HEADER_HEIGHT))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .child(NyaUniformListScrollbar::new(
                            "host-scan-vertical-scrollbar",
                            &self.rows_scroll,
                        )),
                );
            if self.horizontal_overflow {
                layer = layer.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right(px(SCROLLBAR_TRACK_WIDTH))
                        .bottom_0()
                        .child(NyaHorizontalScrollbar::new(
                            "host-scan-horizontal-scrollbar",
                            &self.columns_scroll,
                        )),
                );
            }
            layer.into_any_element()
        };

        // Header and table stay in flow; the drawer and the confirmation float.
        let mut content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header);

        if let Some(error) = last_error {
            content = content.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .py_1()
                    .text_size(px(11.0))
                    .text_color(rgb_hex(palette.danger))
                    .child(error),
            );
        }

        content = content.child(table);

        // Focus the target field once its component has mounted.
        if std::mem::take(&mut self.focus_drawer_on_next_frame)
            && self.drawer_open
            && let Some(drawer) = self.drawer.as_ref()
        {
            let form = drawer.form.clone();
            window.on_next_frame(move |window, cx| {
                let handle = form.read(cx).focus_handle();
                window.focus(&handle, cx);
            });
        }

        // === Drawer (a floating panel over the content) ===
        if let Some(drawer) = self.drawer.as_ref().filter(|_| self.drawer_open) {
            let fs = drawer.form.clone();
            let insert_items: Vec<NyaMenuItem> = drawer
                .local_ips
                .as_ref()
                .map(|options| {
                    options
                        .iter()
                        .map(|option| {
                            let target = option.network_target();
                            let this = self_entity.clone();
                            NyaMenuItem::action(option.interface().to_string())
                                .tooltip(target.clone())
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| this.insert_target(&target, cx));
                                })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let has_local_ips = !insert_items.is_empty();
            let btn_insert_ips = NyaDropdownMenu::new("host-scan-insert-local-ips")
                .label(t!("networktools.hostScan.drawer.insertLocalIps").to_string())
                .anchor(NyaMenuAnchor::BottomLeft)
                .variant(NyaButtonVariant::Secondary)
                .regular_size()
                .disabled(!has_local_ips)
                .items(insert_items);

            let se_start = self_entity.clone();
            let se_cancel = self_entity.clone();
            let drawer_view = div()
                .id("host-scan-form-drawer")
                .occlude()
                .absolute()
                .top(px(52.0))
                .left(px(12.0))
                .right(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(rgb_hex(palette.border))
                .bg(rgb_hex(palette.surface_elevated))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(6.), rgba(palette.shadow).into())
                        .blur_radius(px(20.)),
                ])
                .child(
                    NyaInputShell::new("host-scan-form-targets", &fs)
                        .multi_line()
                        .height(px(DRAWER_INPUT_HEIGHT)),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(param_field(
                            t!("networktools.hostScan.params.targetTimeout").to_string(),
                            &drawer.ping_timeout,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.hostScan.params.timeout").to_string(),
                            &drawer.connect_timeout,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.hostScan.params.concurrency").to_string(),
                            &drawer.concurrency,
                            rgb_hex(palette.text_muted),
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            NyaButton::new(
                                "host-scan-form-start",
                                t!("networktools.hostScan.drawer.start").to_string(),
                            )
                            .variant(NyaButtonVariant::Primary)
                            .on_click(move |_, _, cx| {
                                let Some(targets) = se_start.read(cx).drawer_targets(cx) else {
                                    return;
                                };
                                se_start
                                    .update(cx, |this, cx| this.start_scan_and_close(targets, cx));
                            }),
                        )
                        .child(
                            NyaButton::new(
                                "host-scan-form-cancel",
                                t!("networktools.hostScan.drawer.cancel").to_string(),
                            )
                            .variant(NyaButtonVariant::Secondary)
                            .on_click(move |_, _, cx| {
                                se_cancel.update(cx, |this, cx| this.close_drawer(cx));
                            }),
                        )
                        .child(btn_insert_ips),
                );
            content = content
                .child(
                    // Clicking anywhere outside the drawer closes it; the 44px
                    // header strip stays interactive so its buttons keep working.
                    div()
                        .id("host-scan-drawer-backdrop")
                        .absolute()
                        .top(px(44.0))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                        ),
                )
                .child(drawer_view);
        }

        // === Deep scan confirmation ===
        if let Some(ip) = self.confirm_deep {
            let se_confirm = self_entity.clone();
            let se_cancel = self_entity.clone();
            let body = t!(
                "networktools.hostScan.deepScan.confirmBody",
                ip = ip.to_string()
            );
            content = content.child(
                div()
                    .id("host-scan-deep-confirm")
                    .occlude()
                    .absolute()
                    .left(px(12.0))
                    .right(px(12.0))
                    .bottom(px(12.0))
                    .min_h(px(CONFIRM_HEIGHT))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(rgb_hex(palette.warning))
                    .bg(rgb_hex(palette.surface_elevated))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(6.), rgba(palette.shadow).into())
                            .blur_radius(px(20.)),
                    ])
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb_hex(palette.text))
                            .child(t!("networktools.hostScan.deepScan.confirmTitle").to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb_hex(palette.text_muted))
                            .child(body.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                NyaButton::new(
                                    "host-scan-deep-confirm-yes",
                                    t!("networktools.hostScan.deepScan.start").to_string(),
                                )
                                .variant(NyaButtonVariant::Primary)
                                .on_click(move |_, _, cx| {
                                    se_confirm.update(cx, |this, cx| this.confirm_deep_scan(cx));
                                }),
                            )
                            .child(
                                NyaButton::new(
                                    "host-scan-deep-confirm-no",
                                    t!("networktools.hostScan.drawer.cancel").to_string(),
                                )
                                .variant(NyaButtonVariant::Secondary)
                                .on_click(move |_, _, cx| {
                                    se_cancel.update(cx, |this, cx| {
                                        this.confirm_deep = None;
                                        cx.notify();
                                    });
                                }),
                            )
                            .when_some(deep_ip, |this, ip| {
                                this.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb_hex(palette.text_dimmed))
                                        .child(
                                            t!(
                                                "networktools.hostScan.deepScan.running",
                                                ip = ip.to_string()
                                            )
                                            .to_string(),
                                        ),
                                )
                            }),
                    ),
            );
        }

        // ---- Window close: header button, ctrl-w/escape, and the OS close path ----
        let close_app = self.app.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window: &mut Window, cx: &mut App| {
                close_app.update(cx, |app, cx| {
                    app.networktools.host_scan.close();
                    cx.notify();
                });
                window.remove_window();
            });
        let header_close = on_close.clone();

        child_window_root(&self.focus, true, on_close)
            .bg(rgb_hex(palette.bg))
            .text_color(rgb_hex(palette.text))
            .child(child_window_header(
                palette,
                title,
                None,
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(content)
    }
}

// ============================================================================
// open_host_scan_window_now — deferred entry point
// ============================================================================

pub fn open_host_scan_window_now(app: Entity<NyaTermApp>, cx: &mut App) {
    let state = app.read(cx).networktools.host_scan.is_open();
    if state {
        if let Some(handle) = app.read(cx).networktools.host_scan.window.handle() {
            let slot: fn(&mut NyaTermApp) -> Option<&mut nyaterm_ui::ChildWindowSlot> =
                |a| Some(&mut a.networktools.host_scan.window);
            activate_child_window(&app, handle, slot, cx);
        }
        return;
    }
    if !app.read(cx).networktools.host_scan.is_open_or_pending() {
        return;
    }

    let spec =
        ChildWindowSpec::document(t!("networktools.hostScan.title").to_string(), 1000., 600.)
            .min_size(760., 420.);
    let chrome = spec.chrome();
    let parent = app.read(cx).shell.main_window();
    let options = child_window_options(&spec, parent, cx);
    let close_app = app.clone();
    let close_app_2 = close_app.clone();

    let result = cx.open_window_sync(options, move |window, cx| {
        if let Some(parent) = parent {
            nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
        }
        window.on_window_should_close(cx, move |_, cx| {
            close_app_2.update(cx, |app, cx| {
                app.networktools.host_scan.close();
                cx.notify();
            });
            true
        });
        let view = cx.new(|cx| HostScanWindow::new(close_app.clone(), chrome, cx));
        cx.new(|cx| nya_root(view, window, cx))
    });

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.networktools.host_scan.finish_open(handle);
            cx.notify();
        }
        Err(_) => {
            app.networktools.host_scan.cancel_open();
        }
    });
}
