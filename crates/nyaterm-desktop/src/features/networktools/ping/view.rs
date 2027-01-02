//! Ping child window view.

use nyaterm_ui::visual::radius;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, BoxShadow, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, Styled, Subscription,
    Window, div, px, rgb, rgba,
};
use nyaterm_i18n::t;
use nyaterm_transport::ping::{PingSweepConfig, TargetParseError, parse_targets};
use nyaterm_ui::child_window::shell::ChildWindowSpec;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaInputShell, NyaInputState, NyaMenuAnchor,
    NyaMenuItem, NyaNumberInput, NyaNumberInputOptions, NyaNumberInputState, NyaSwitch,
    activate_child_window, nya_root,
};

use crate::features::NyaTermApp;
use crate::features::networktools::common::target_error_message;
use crate::features::networktools::state::DiagnosticChange;
use crate::features::view_widgets::{
    ChildWindowChrome, ChildWindowCloseHandler, child_window_header, child_window_options,
    child_window_root, focus_child_window_shell_if_idle,
};

use super::grid::{PingGridActions, PingGridState, render_ping_grid};

const DRAWER_INPUT_HEIGHT: f32 = 140.0;
const PARAM_FIELD_WIDTH: f32 = 112.0;

fn rgb_hex(n: u32) -> Hsla {
    Hsla::from(rgb(n))
}

fn number_options(min: u32, max: u32) -> NyaNumberInputOptions {
    NyaNumberInputOptions::default()
        .range(f64::from(min), f64::from(max))
        .step(1.0)
}

/// One selectable local address: the adapter it belongs to, its IPv4, and the
/// adapter's prefix length.
#[derive(Clone, Debug)]
pub(in crate::features) struct LocalIpOption {
    interface: String,
    address: std::net::Ipv4Addr,
    prefix: u8,
}

impl LocalIpOption {
    pub(in crate::features) fn interface(&self) -> &str {
        &self.interface
    }

    /// What picking this adapter appends to the target list.
    ///
    /// A usable prefix becomes the normalized network address and prefix
    /// (`172.19.1.140` + `/24` → `172.19.1.0/24`). Prefixes that cannot describe
    /// a scan range fall back to the bare address instead of inventing one:
    /// `/32` is a single host, and a zero or out-of-range prefix has no network
    /// to derive. The enumeration only exposes a prefix length, so a
    /// non-contiguous mask has already been reduced to its contiguous prefix by
    /// the OS before it reaches us; we never reconstruct mask bits ourselves.
    pub(in crate::features) fn network_target(&self) -> String {
        if !(1..=31).contains(&self.prefix) {
            return self.address.to_string();
        }
        let mask = u32::MAX << (32 - u32::from(self.prefix));
        let network = std::net::Ipv4Addr::from(u32::from(self.address) & mask);
        format!("{network}/{}", self.prefix)
    }
}

/// Drawer inputs. The number fields are drafts: they are read and clamped into
/// the transport config only when a scan starts.
struct PingDrawer {
    form: Entity<NyaInputState>,
    count: Entity<NyaNumberInputState>,
    interval: Entity<NyaNumberInputState>,
    timeout: Entity<NyaNumberInputState>,
    concurrency: Entity<NyaNumberInputState>,
    packet_size: Entity<NyaNumberInputState>,
    /// Local IPv4 addresses, snapshotted off the UI thread on open.
    local_ips: Option<Vec<LocalIpOption>>,
}

pub struct PingWindow {
    pub app: Entity<NyaTermApp>,
    pub focus: FocusHandle,
    chrome: ChildWindowChrome,
    /// Built once on first open and kept for the window's lifetime, so reopening
    /// the drawer shows the previous addresses instead of an empty form.
    drawer: Option<PingDrawer>,
    drawer_open: bool,
    /// Why the drawer's target list was refused, shown inside the drawer.
    target_error: Option<TargetParseError>,
    /// Set when the drawer opens; the focus call has to wait one frame for the
    /// input component to mount.
    focus_drawer_on_next_frame: bool,
    /// Newest target request already copied into the drawer draft, so a
    /// repeated control notification cannot overwrite targets typed afterwards.
    applied_target_request: u64,
    grid: PingGridState,
    /// Locale the drawer's placeholder was built for, so a live language switch
    /// can refresh text that lives inside input state.
    locale: String,
    _updates: Subscription,
}

impl PingWindow {
    pub fn new(app: Entity<NyaTermApp>, chrome: ChildWindowChrome, cx: &mut Context<Self>) -> Self {
        let events = app.update(cx, |app, cx| app.networktools.ping.updates.attach(cx));
        let updates = cx.subscribe(&events, |this, _, change: &DiagnosticChange, cx| {
            match change {
                DiagnosticChange::Appearance => this.sync_locale(cx),
                DiagnosticChange::Controls => this.apply_target_request(cx),
                DiagnosticChange::Connections => {}
            }
            cx.notify();
        });
        // A request that opened this window is already reflected by the seed
        // targets, so it must not be applied a second time here.
        let applied_target_request = app
            .read(cx)
            .networktools
            .ping
            .target_request
            .as_ref()
            .map_or(0, |(id, _)| *id);
        Self {
            app,
            focus: cx.focus_handle(),
            chrome,
            drawer: None,
            drawer_open: false,
            target_error: None,
            focus_drawer_on_next_frame: false,
            applied_target_request,
            grid: PingGridState::new(),
            locale: nyaterm_i18n::current_locale(),
            _updates: updates,
        }
    }

    /// Put a target chosen elsewhere in the app into the drawer draft.
    ///
    /// The generation keeps a repeated notification from overwriting targets
    /// the user typed after the request was applied.
    fn apply_target_request(&mut self, cx: &mut Context<Self>) {
        let request = &self.app.read(cx).networktools.ping.target_request;
        let Some((id, target)) = request else {
            return;
        };
        if *id == self.applied_target_request {
            return;
        }
        self.applied_target_request = *id;
        let target = target.clone();
        self.ensure_drawer(cx);
        if let Some(form) = self.drawer.as_ref().map(|drawer| drawer.form.clone()) {
            form.update(cx, |state, cx| state.set_content(&target, cx));
        }
    }

    /// Input placeholders are stored inside the input entity, so they do not
    /// follow a locale change on their own. Refresh them when the app-wide
    /// locale moves.
    fn sync_locale(&mut self, cx: &mut Context<Self>) {
        let locale = nyaterm_i18n::current_locale();
        if self.locale == locale {
            return;
        }
        self.locale = locale;
        let placeholder = t!("networktools.ping.drawer.formTarget").to_string();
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

    /// Create the drawer's input entities once. Reopening only flips
    /// `drawer_open`, so the previous addresses and parameters survive.
    fn ensure_drawer(&mut self, cx: &mut Context<Self>) {
        if self.drawer.is_some() {
            return;
        }
        let config = self
            .app
            .read(cx)
            .networktools
            .ping
            .config
            .clone()
            .sanitized();
        // Seed from the text the last request was made with, so a window
        // opened by a link shows what is being pinged instead of an empty
        // draft and a network stays a network instead of listing every host it
        // expanded to. Without a request, seed from the running targets.
        let ping = &self.app.read(cx).networktools.ping;
        let seed = ping
            .target_request
            .as_ref()
            .map_or_else(|| ping.targets.join("\n"), |(_, text)| text.clone());
        let placeholder = t!("networktools.ping.drawer.formTarget").to_string();
        let form = cx.new(|cx| {
            NyaInputState::new(cx, seed)
                .multi_line(Some(6))
                .placeholder(placeholder)
        });
        let number = |value: u64, options: NyaNumberInputOptions, cx: &mut Context<Self>| {
            let seed = value.to_string();
            cx.new(|cx| NyaNumberInputState::new(cx, seed, options))
        };
        let count = number(
            u64::from(config.count),
            number_options(PingSweepConfig::MIN_COUNT, PingSweepConfig::MAX_COUNT),
            cx,
        );
        let interval = number(
            config.interval_ms,
            number_options(
                PingSweepConfig::MIN_INTERVAL_MS as u32,
                PingSweepConfig::MAX_INTERVAL_MS as u32,
            ),
            cx,
        );
        let timeout = number(
            config.timeout_ms,
            number_options(
                PingSweepConfig::MIN_TIMEOUT_MS as u32,
                PingSweepConfig::MAX_TIMEOUT_MS as u32,
            ),
            cx,
        );
        let concurrency = number(
            u64::from(config.concurrency),
            number_options(
                PingSweepConfig::MIN_CONCURRENCY,
                PingSweepConfig::MAX_CONCURRENCY,
            ),
            cx,
        );
        let packet_size = number(
            u64::from(config.data_size),
            number_options(
                PingSweepConfig::MIN_DATA_SIZE,
                PingSweepConfig::MAX_DATA_SIZE,
            ),
            cx,
        );
        self.drawer = Some(PingDrawer {
            form,
            count,
            interval,
            timeout,
            concurrency,
            packet_size,
            local_ips: None,
        });

        // sysinfo enumeration is blocking, so snapshot it on the worker thread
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
    fn drawer_config(&self, cx: &App) -> PingSweepConfig {
        let stored = self.app.read(cx).networktools.ping.config.clone();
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

        PingSweepConfig {
            count: read(&drawer.count, u64::from(stored.count)) as u32,
            interval_ms: read(&drawer.interval, stored.interval_ms),
            timeout_ms: read(&drawer.timeout, stored.timeout_ms),
            concurrency: read(&drawer.concurrency, u64::from(stored.concurrency)) as u32,
            data_size: read(&drawer.packet_size, u64::from(stored.data_size)) as u32,
        }
        .sanitized()
    }

    fn start_scan(&mut self, targets: Arc<[String]>, cx: &mut Context<Self>) {
        let config = self.drawer_config(cx);
        let continuous = self.app.read(cx).networktools.ping.continuous;
        let app = self.app.clone();
        app.update(cx, |app, cx| {
            app.begin_ping_sweep(targets, config, continuous, cx);
        });
    }

    /// Targets typed into the drawer. `Ok(None)` means the field holds none.
    fn drawer_targets(&self, cx: &App) -> Result<Option<Arc<[String]>>, TargetParseError> {
        let Some(drawer) = self.drawer.as_ref() else {
            return Ok(None);
        };
        let targets = parse_targets(&drawer.form.read(cx).value(cx))?;
        Ok((!targets.is_empty()).then(|| targets.into()))
    }

    /// Start a scan from the drawer draft and hide the drawer, keeping its
    /// drafts. With `rerun_stored`, an empty draft reruns the last targets. A
    /// list that cannot be scanned keeps the drawer open and says why.
    fn start_from_drawer(&mut self, rerun_stored: bool, cx: &mut Context<Self>) {
        let targets = match self.drawer_targets(cx) {
            Ok(Some(targets)) => targets,
            Ok(None) => {
                let stored = Arc::clone(&self.app.read(cx).networktools.ping.targets);
                if !rerun_stored || stored.is_empty() {
                    return;
                }
                stored
            }
            Err(error) => {
                self.target_error = Some(error);
                self.open_drawer(cx);
                return;
            }
        };
        self.target_error = None;
        self.start_scan(targets, cx);
        self.drawer_open = false;
        cx.notify();
    }

    fn close_drawer(&mut self, cx: &mut Context<Self>) {
        if self.drawer_open {
            self.drawer_open = false;
            self.target_error = None;
            cx.notify();
        }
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
}

impl Focusable for PingWindow {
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
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(muted)
                .child(label),
        )
        .child(NyaNumberInput::new(state))
}

/// Usable local IPv4 addresses: interfaces that can carry traffic, excluding
/// loopback and the unspecified address, deduplicated across interfaces.
pub(in crate::features) fn usable_local_ipv4() -> Vec<LocalIpOption> {
    let mut seen = HashSet::new();
    nyaterm_remote_ops::local_network::local_interface_addresses()
        .into_iter()
        .filter(|interface| interface.up)
        .filter_map(|interface| match interface.address {
            std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => {
                Some(LocalIpOption {
                    interface: interface.interface,
                    address: ip,
                    prefix: interface.prefix,
                })
            }
            _ => None,
        })
        .filter(|option| seen.insert(option.address))
        .collect()
}

impl Render for PingWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = nyaterm_ui::sizing::window_ui_metrics(window, cx);
        let toolbar_height = metrics.table_row_height() + 16.;
        let self_entity = cx.entity();
        let app_entity = self.app.clone();
        let palette = self.app.read(cx).theme_palette();

        // Read the state in place: the targets are a shared slice and the
        // counts are kept by the state, so nothing here scales with the sweep.
        let (targets, running, continuous, reachable, unreachable, elapsed, last_error) = {
            let ping = &self.app.read(cx).networktools.ping;
            (
                Arc::clone(&ping.targets),
                ping.running,
                ping.continuous,
                ping.reachable,
                ping.unreachable,
                ping.last_elapsed_ms,
                ping.last_error.clone(),
            )
        };
        let total = targets.len();

        // ---- Reachable cell menu: hand the address to another diagnostic tool ----
        let grid_actions = PingGridActions {
            network_scan: {
                let app = app_entity.clone();
                Rc::new(move |ip: String, cx: &mut App| {
                    app.update(cx, |app, cx| app.open_host_scan_for(&ip, cx));
                })
            },
            port_scan: {
                let app = app_entity.clone();
                Rc::new(move |ip: String, cx: &mut App| {
                    app.update(cx, |app, cx| app.open_port_scan_for(&ip, cx));
                })
            },
        };

        let title = t!("networktools.ping.title").to_string();
        window.set_window_title(&title);
        focus_child_window_shell_if_idle(&self.focus, window, cx);

        // ---- Handler: open drawer ----
        let se = self_entity.clone();
        let btn_add = NyaButton::new(
            "ping-add-drawer",
            t!("networktools.ping.header.addSubnet").to_string(),
        )
        .variant(NyaButtonVariant::Primary)
        .on_click(move |_, _, cx| {
            se.update(cx, |this, cx| {
                this.open_drawer(cx);
                cx.notify();
            });
        });

        // ---- Handler: start / stop from the header ----
        let se = self_entity.clone();
        let ae = app_entity.clone();
        let start_label = if running {
            t!("networktools.ping.header.stop")
        } else {
            t!("networktools.ping.header.start")
        };
        let btn_start = NyaButton::new("ping-start-stop", start_label.to_string())
            .variant(if running {
                NyaButtonVariant::Danger
            } else {
                NyaButtonVariant::Primary
            })
            .disabled(!running && targets.is_empty())
            .on_click(move |_, _, cx| {
                let is_running = ae.read(cx).networktools.ping.running;
                if is_running {
                    ae.update(cx, |app, cx| {
                        app.stop_ping_sweep(cx);
                    });
                    return;
                }

                // Prefer the drawer draft; otherwise rerun the last targets.
                se.update(cx, |this, cx| this.start_from_drawer(true, cx));
            });

        // ---- Handler: toggle continuous ----
        let ae_sw = app_entity.clone();
        let sw_cont = NyaSwitch::new("ping-continuous")
            .checked(continuous)
            .tooltip(t!("networktools.ping.header.continuous").to_string())
            .on_click(move |_nv, _, cx| {
                let cur = ae_sw.read(cx).networktools.ping.continuous;
                ae_sw.update(cx, |app, cx| {
                    app.networktools.ping.continuous = !cur;
                    app.networktools.ping.updates.controls(cx);
                });
            });

        let run_state = if running {
            t!("networktools.ping.panel.running")
        } else {
            t!("networktools.ping.panel.stopped")
        };
        // Each count carries its semantic theme color: reachable = success,
        // timeout = warning, total stays neutral.
        let stats = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .text_color(rgb_hex(palette.text_muted))
            .child(run_state.to_string())
            .child(div().text_color(rgb_hex(palette.success)).child(format!(
                "{} {reachable}",
                t!("networktools.ping.header.reachable")
            )))
            .child(div().text_color(rgb_hex(palette.warning)).child(format!(
                "{} {unreachable}",
                t!("networktools.ping.header.timeout")
            )))
            .child(
                div()
                    .text_color(rgb_hex(palette.text_muted))
                    .child(format!("{} {total}", t!("networktools.ping.header.total"))),
            )
            .child(t!("networktools.ping.header.elapsed", ms = elapsed).to_string());

        let header = div()
            .w_full()
            .h(px(toolbar_height))
            .flex()
            .items_center()
            .justify_between()
            .px(px(12.0))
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
                            .child(sw_cont)
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb_hex(palette.text_muted))
                                    .child(t!("networktools.ping.header.continuous").to_string()),
                            ),
                    ),
            )
            .child(stats);

        // Header and grid stay in flow; the drawer floats above them.
        let mut flow = div().size_full().flex().flex_col().child(header);
        if let Some(error) = last_error {
            flow = flow.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .py_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb_hex(palette.danger))
                    .child(error),
            );
        }
        let flow = flow.child(div().flex_1().min_h_0().child(render_ping_grid(
            &mut self.grid,
            &self.app,
            targets,
            palette,
            &grid_actions,
            window,
        )));
        let mut content = div().relative().flex_1().min_h_0().child(flow);

        // Focus the address field once its component has mounted.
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

            // One entry per adapter address; picking one appends just that IP.
            let insert_items: Vec<NyaMenuItem> = drawer
                .local_ips
                .as_ref()
                .map(|options| {
                    options
                        .iter()
                        .map(|option| {
                            let target = option.network_target();
                            let this = self_entity.clone();
                            NyaMenuItem::action(option.interface.clone())
                                .tooltip(target.clone())
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| this.insert_target(&target, cx));
                                })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let has_local_ips = !insert_items.is_empty();
            let btn_insert_ips = NyaDropdownMenu::new("ping-insert-local-ips")
                .label(t!("networktools.ping.drawer.insertLocalIps").to_string())
                .anchor(NyaMenuAnchor::BottomLeft)
                .variant(NyaButtonVariant::Secondary)
                .regular_size()
                .disabled(!has_local_ips)
                .items(insert_items);

            let se_start = self_entity.clone();
            let se_cancel = self_entity.clone();
            let drawer_view = div()
                .id("ping-form-drawer")
                .occlude()
                .absolute()
                .top(px(toolbar_height + 8.))
                .left(px(12.0))
                .right(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(14.0))
                .rounded(radius::CARD)
                .border_1()
                .border_color(rgb_hex(palette.border))
                .bg(rgb_hex(palette.surface_elevated))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(6.), rgba(palette.shadow).into())
                        .blur_radius(px(20.)),
                ])
                .child(
                    NyaInputShell::new("ping-form-targets", &fs)
                        .multi_line()
                        .height(px(DRAWER_INPUT_HEIGHT)),
                )
                .children(self.target_error.as_ref().map(|error| {
                    div()
                        .w_full()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb_hex(palette.danger))
                        .child(target_error_message(error))
                }))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(param_field(
                            t!("networktools.ping.params.count").to_string(),
                            &drawer.count,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.ping.params.interval").to_string(),
                            &drawer.interval,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.ping.params.timeout").to_string(),
                            &drawer.timeout,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.ping.params.concurrency").to_string(),
                            &drawer.concurrency,
                            rgb_hex(palette.text_muted),
                        ))
                        .child(param_field(
                            t!("networktools.ping.params.packetSize").to_string(),
                            &drawer.packet_size,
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
                                "ping-form-start",
                                t!("networktools.ping.drawer.start").to_string(),
                            )
                            .variant(NyaButtonVariant::Primary)
                            .on_click(move |_, _, cx| {
                                se_start.update(cx, |this, cx| this.start_from_drawer(false, cx));
                            }),
                        )
                        .child(
                            NyaButton::new(
                                "ping-form-cancel",
                                t!("networktools.ping.drawer.cancel").to_string(),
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
                        .id("ping-drawer-backdrop")
                        .absolute()
                        .top(px(toolbar_height))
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

        // ---- Window close: header button, ctrl-w/escape, and the OS close path ----
        let close_app = self.app.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window: &mut Window, cx: &mut App| {
                close_app.update(cx, |app, cx| {
                    app.networktools.ping.close();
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
// open_ping_window_now — deferred entry point
// ============================================================================

pub fn open_ping_window_now(app: Entity<NyaTermApp>, cx: &mut App) {
    if app.read(cx).networktools.ping.is_open() {
        if let Some(handle) = app.read(cx).networktools.ping.window.handle() {
            let slot: fn(&mut NyaTermApp) -> Option<&mut nyaterm_ui::ChildWindowSlot> =
                |a| Some(&mut a.networktools.ping.window);
            activate_child_window(&app, handle, slot, cx);
        }
        return;
    }
    if !app.read(cx).networktools.ping.is_open_or_pending() {
        return;
    }

    let spec = ChildWindowSpec::document(t!("networktools.ping.title").to_string(), 720., 520.)
        .min_size(480., 360.);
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
                app.networktools.ping.close();
                cx.notify();
            });
            true
        });
        let view = cx.new(|cx| PingWindow::new(close_app.clone(), chrome, cx));
        cx.new(|cx| nya_root(view, window, cx))
    });

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.networktools.ping.finish_open(handle);
            cx.notify();
        }
        Err(_) => {
            app.networktools.ping.cancel_open();
        }
    });
}
