//! Port scan child window.
//!
//! The window owns presentation only: it reads the settings and the row
//! snapshot the state publishes, and every mutation goes through `NyaTermApp`
//! (group selection, preset editing, start/stop, save). Nothing here touches
//! the network stack.

use nyaterm_ui::visual::radius;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, BoxShadow, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px, rgb, rgba, uniform_list,
};
use nyaterm_core::models::port_scan::{
    MAX_CONCURRENCY, MAX_CONNECT_TIMEOUT_MS, MIN_CONCURRENCY, MIN_CONNECT_TIMEOUT_MS,
    PortScanGroupError, PortScanGroupKind, PortSpecError, parse_port_spec,
};
use nyaterm_i18n::t;
use nyaterm_transport::port_scan::SCAN_DEADLINE;
use nyaterm_ui::child_window::shell::ChildWindowSpec;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaInputEvent, NyaInputShell, NyaInputState, NyaNumberInput,
    NyaNumberInputOptions, NyaNumberInputState, NyaScrollable, NyaSelect, NyaSelectEvent,
    NyaSelectState, NyaSwitch, NyaUniformListScrollbar, activate_child_window, nya_root,
};

use crate::features::NyaTermApp;
use crate::features::networktools::common::worst_case_ms;
use crate::features::networktools::host_scan::open_target::EndpointLabels;
use crate::features::networktools::port_scan::groups::{
    add_ports, configured_port_count, group_from_value, group_options, groups_fingerprint,
    port_label, remove_port, restore_defaults,
};
use crate::features::networktools::port_scan::table::{
    PortScanRowActions, header_row, port_scan_row,
};
use crate::features::networktools::state::DiagnosticChange;
use crate::features::view_widgets::{
    ChildWindowChrome, ChildWindowCloseHandler, child_window_header, child_window_options,
    child_window_root, focus_child_window_shell_if_idle,
};

const GROUP_SELECT_WIDTH: f32 = 168.0;
const PARAM_FIELD_WIDTH: f32 = 112.0;
/// Height of the confirmation strip shown before a full-range scan starts.
const CONFIRM_HEIGHT: f32 = 96.0;
/// At most this many port chips stay visible before the editor scrolls.
const EDITOR_CHIPS_MAX_HEIGHT: f32 = 120.0;
const SCROLLBAR_TRACK_WIDTH: f32 = 12.;

fn rgb_hex(n: u32) -> Hsla {
    Hsla::from(rgb(n))
}

fn number_options(min: u32, max: u32) -> NyaNumberInputOptions {
    NyaNumberInputOptions::default()
        .range(f64::from(min), f64::from(max))
        .step(1.0)
}

/// Read a number field, falling back to the stored value for a blank or
/// nonsensical entry.
fn number_value(state: &Entity<NyaNumberInputState>, cx: &App, fallback: u64) -> u64 {
    state
        .read(cx)
        .value(cx)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map_or(fallback, |value| value as u64)
}

/// The custom expression as last parsed. A range such as `1-65535` expands into
/// the whole list, so it is parsed again only when the text changes.
struct ParsedCustom {
    text: String,
    count: Result<usize, PortSpecError>,
}

pub struct PortScanWindow {
    pub app: Entity<NyaTermApp>,
    pub focus: FocusHandle,
    chrome: ChildWindowChrome,
    host_input: Entity<NyaInputState>,
    /// The custom group's expression, only rendered while that group is chosen.
    custom_input: Entity<NyaInputState>,
    custom_spec: Option<ParsedCustom>,
    timeout: Entity<NyaNumberInputState>,
    concurrency: Entity<NyaNumberInputState>,
    group_select: Entity<NyaSelectState>,
    /// Identity of the options currently installed in the selector.
    group_fingerprint: String,
    /// Add-port field of the open group editor.
    editor_input: Entity<NyaInputState>,
    /// Name field, only used while creating a group.
    editor_name: Entity<NyaInputState>,
    editor_error: Option<String>,
    /// Set when a full-range scan asked for confirmation.
    confirm_all: bool,
    /// Generation of the host request already applied to the field, so a host
    /// pushed in from another tool is applied exactly once.
    applied_host_request: u64,
    /// Locale the input placeholders were built for.
    locale: String,
    rows_scroll: UniformListScrollHandle,
    labels: EndpointLabels,
    _updates: Subscription,
    _group_subscription: Subscription,
    /// Enter inside the add-port field commits what was typed.
    _editor_subscription: Subscription,
}

impl PortScanWindow {
    pub fn new(app: Entity<NyaTermApp>, chrome: ChildWindowChrome, cx: &mut Context<Self>) -> Self {
        let locale = nyaterm_i18n::current_locale();
        let (host, custom, timeout_ms, concurrency, selected_id, options, fingerprint) = {
            let state = &app.read(cx).networktools.port_scan;
            let settings = state.settings();
            (
                state.host_input().to_string(),
                state.custom_input().to_string(),
                state.connect_timeout_ms(),
                state.concurrency(),
                settings.selected().id().to_string(),
                group_options(settings),
                groups_fingerprint(settings, &locale),
            )
        };
        // A host request that opened this window is already reflected by the
        // seeded field, so it must not be applied a second time here.
        let applied_host_request = app
            .read(cx)
            .networktools
            .port_scan
            .host_request
            .as_ref()
            .map_or(0, |(id, _)| *id);
        let host_input = cx.new(|cx| {
            NyaInputState::new(cx, host)
                .placeholder(t!("networktools.portScan.hostPlaceholder").to_string())
        });
        let custom_input = cx.new(|cx| {
            NyaInputState::new(cx, custom)
                .placeholder(t!("networktools.portScan.custom.placeholder").to_string())
        });
        let timeout = cx.new(|cx| {
            NyaNumberInputState::new(
                cx,
                timeout_ms.to_string(),
                number_options(MIN_CONNECT_TIMEOUT_MS as u32, MAX_CONNECT_TIMEOUT_MS as u32),
            )
        });
        let concurrency = cx.new(|cx| {
            NyaNumberInputState::new(
                cx,
                concurrency.to_string(),
                number_options(MIN_CONCURRENCY, MAX_CONCURRENCY),
            )
        });
        let group_select = cx.new(|cx| NyaSelectState::new(cx, options, Some(selected_id)));
        let editor_input = cx.new(|cx| {
            NyaInputState::new(cx, "")
                .placeholder(t!("networktools.portScan.editor.addPlaceholder").to_string())
        });
        let editor_name = cx.new(|cx| {
            NyaInputState::new(cx, "")
                .placeholder(t!("networktools.portScan.editor.namePlaceholder").to_string())
        });

        let group_subscription =
            cx.subscribe(&group_select, |this, _, event: &NyaSelectEvent, cx| {
                let NyaSelectEvent::Changed(value) = event;
                let Some(id) = value.clone() else {
                    return;
                };
                let known = {
                    let state = &this.app.read(cx).networktools.port_scan;
                    group_from_value(Some(id.as_str()), state.settings()).is_some()
                };
                if !known {
                    return;
                }
                let app = this.app.clone();
                app.update(cx, |app, _| {
                    let state = &mut app.networktools.port_scan;
                    state.select_group(&id);
                    // Switching groups abandons an editor opened for the old one.
                    state.discard_draft();
                });
                this.editor_error = None;
                this.confirm_all = false;
                cx.notify();
            });
        let events = app.update(cx, |app, cx| app.networktools.port_scan.updates.attach(cx));
        let updates = cx.subscribe(&events, |this, _, change: &DiagnosticChange, cx| {
            match change {
                DiagnosticChange::Appearance => this.sync_locale(cx),
                DiagnosticChange::Controls => this.apply_host_request(cx),
                DiagnosticChange::Connections => {}
            }
            cx.notify();
        });
        // A single-line field reports Enter through `Submitted`; the port editor
        // uses it as the "add" action so the flow stays keyboard-only.
        let editor_subscription =
            cx.subscribe(&editor_input, |this, _, event: &NyaInputEvent, cx| {
                if matches!(event, NyaInputEvent::Submitted(_)) {
                    this.add_editor_ports(cx);
                }
            });

        Self {
            app,
            focus: cx.focus_handle(),
            chrome,
            host_input,
            custom_input,
            custom_spec: None,
            timeout,
            concurrency,
            group_select,
            group_fingerprint: fingerprint,
            editor_input,
            editor_name,
            editor_error: None,
            confirm_all: false,
            applied_host_request,
            locale,
            rows_scroll: UniformListScrollHandle::new(),
            labels: EndpointLabels::default(),
            _updates: updates,
            _group_subscription: group_subscription,
            _editor_subscription: editor_subscription,
        }
    }

    /// Input placeholders and selector labels live inside their entities, so a
    /// locale change has to push them again.
    fn sync_locale(&mut self, cx: &mut Context<Self>) {
        let locale = nyaterm_i18n::current_locale();
        if self.locale == locale {
            return;
        }
        self.locale = locale;
        self.host_input.update(cx, |state, cx| {
            state.set_placeholder(t!("networktools.portScan.hostPlaceholder").to_string(), cx);
        });
        self.custom_input.update(cx, |state, cx| {
            state.set_placeholder(
                t!("networktools.portScan.custom.placeholder").to_string(),
                cx,
            );
        });
        self.editor_input.update(cx, |state, cx| {
            state.set_placeholder(
                t!("networktools.portScan.editor.addPlaceholder").to_string(),
                cx,
            );
        });
        self.editor_name.update(cx, |state, cx| {
            state.set_placeholder(
                t!("networktools.portScan.editor.namePlaceholder").to_string(),
                cx,
            );
        });
    }

    /// Put a host chosen in another tool (the ping sweep) into the host field.
    /// The generation keeps later control notifications from overwriting what the
    /// user typed afterwards.
    fn apply_host_request(&mut self, cx: &mut Context<Self>) {
        let request = &self.app.read(cx).networktools.port_scan.host_request;
        let Some((id, host)) = request else {
            return;
        };
        if *id == self.applied_host_request {
            return;
        }
        self.applied_host_request = *id;
        let host = host.clone();
        self.host_input
            .update(cx, |state, cx| state.set_content(&host, cx));
    }

    /// How many ports the typed custom expression covers. The field is a draft
    /// until a scan starts, so the count has to come from the text itself.
    fn custom_port_count(&mut self, text: &str) -> Result<usize, PortSpecError> {
        if let Some(parsed) = self.custom_spec.as_ref()
            && parsed.text == text
        {
            return parsed.count.clone();
        }
        let count = parse_port_spec(text).map(|ports| ports.len());
        self.custom_spec = Some(ParsedCustom {
            text: text.to_string(),
            count: count.clone(),
        });
        count
    }

    /// Push what the form currently shows into the authoritative state, so the
    /// worker and the persisted settings see exactly what the user sees.
    fn sync_drafts(&mut self, cx: &mut Context<Self>) {
        let host = self.host_input.read(cx).value(cx).trim().to_string();
        let custom = self.custom_input.read(cx).value(cx);
        let (timeout_fallback, concurrency_fallback) = {
            let state = &self.app.read(cx).networktools.port_scan;
            (state.connect_timeout_ms(), state.concurrency())
        };
        let timeout = number_value(&self.timeout, cx, timeout_fallback)
            .clamp(MIN_CONNECT_TIMEOUT_MS, MAX_CONNECT_TIMEOUT_MS);
        let concurrency = number_value(&self.concurrency, cx, u64::from(concurrency_fallback))
            .clamp(u64::from(MIN_CONCURRENCY), u64::from(MAX_CONCURRENCY))
            as u32;
        // Show the clamped values so the form and the worker cannot disagree.
        let timeout_text = timeout.to_string();
        let concurrency_text = concurrency.to_string();
        self.timeout
            .update(cx, |state, cx| state.set_content(&timeout_text, cx));
        self.concurrency
            .update(cx, |state, cx| state.set_content(&concurrency_text, cx));
        self.app.update(cx, |app, _| {
            let state = &mut app.networktools.port_scan;
            state.set_host_input(host);
            state.set_custom_input(custom);
            state.set_connect_timeout_ms(timeout);
            state.set_concurrency(concurrency);
        });
    }

    /// Start, or ask for confirmation first when the whole range was selected.
    fn request_start(&mut self, cx: &mut Context<Self>) {
        self.sync_drafts(cx);
        let (group, ready) = {
            let state = &self.app.read(cx).networktools.port_scan;
            (
                state.selected_group(),
                !state.host_input().trim().is_empty() && state.scan_ports().is_ok(),
            )
        };
        if !ready {
            // Let the state publish the exact reason it cannot start.
            self.app.update(cx, |app, cx| app.begin_port_scan(cx));
            cx.notify();
            return;
        }
        if group.builtin() == Some(PortScanGroupKind::All) && !self.confirm_all {
            self.confirm_all = true;
            cx.notify();
            return;
        }
        self.confirm_all = false;
        self.app.update(cx, |app, cx| app.begin_port_scan(cx));
        cx.notify();
    }

    fn open_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        app.update(cx, |app, _| {
            let id = app.networktools.port_scan.selected_group().id().to_string();
            app.networktools.port_scan.begin_draft(&id);
        });
        let empty = SharedString::from("");
        self.editor_input
            .update(cx, |state, cx| state.set_content(&empty, cx));
        self.editor_error = None;
        // The editor opens for ports, so the add field takes focus directly and
        // Enter can start filling the chip list without a click.
        window.focus(&self.editor_input.read(cx).focus_handle(), cx);
        cx.notify();
    }

    /// Open the editor with no group behind it, so committing it creates one.
    fn open_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        app.update(cx, |app, _| app.networktools.port_scan.begin_new_draft());
        let empty = SharedString::from("");
        self.editor_name
            .update(cx, |state, cx| state.set_content(&empty, cx));
        self.editor_input
            .update(cx, |state, cx| state.set_content(&empty, cx));
        self.editor_error = None;
        // A new group needs its name first, so that is what the user types into.
        window.focus(&self.editor_name.read(cx).focus_handle(), cx);
        cx.notify();
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        app.update(cx, |app, _| app.networktools.port_scan.discard_draft());
        self.editor_error = None;
        cx.notify();
    }

    fn add_editor_ports(&mut self, cx: &mut Context<Self>) {
        let text = self.editor_input.read(cx).value(cx);
        let app = self.app.clone();
        let result = app.update(cx, |app, _| {
            let Some(draft) = app.networktools.port_scan.edit_draft() else {
                return Ok(());
            };
            add_ports(&mut draft.ports, &text)
        });
        match result {
            Ok(()) => {
                self.editor_error = None;
                let empty = SharedString::from("");
                self.editor_input
                    .update(cx, |state, cx| state.set_content(&empty, cx));
            }
            Err(error) => self.editor_error = Some(spec_error_message(&error)),
        }
        cx.notify();
    }

    fn remove_editor_port(&mut self, port: u16, cx: &mut Context<Self>) {
        let app = self.app.clone();
        app.update(cx, |app, _| {
            if let Some(draft) = app.networktools.port_scan.edit_draft() {
                remove_port(&mut draft.ports, port);
            }
        });
        cx.notify();
    }

    fn restore_editor_defaults(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        app.update(cx, |app, _| {
            let kind = app
                .networktools
                .port_scan
                .draft
                .as_ref()
                .and_then(|draft| draft.id.as_deref())
                .and_then(PortScanGroupKind::from_id);
            let Some(kind) = kind else {
                return;
            };
            if let Some(draft) = app.networktools.port_scan.edit_draft() {
                restore_defaults(&mut draft.ports, kind);
            }
        });
        cx.notify();
    }

    /// Persist the draft. A new group takes its name from the name field, an
    /// existing one keeps its own, and a rejection keeps the editor open with
    /// the reason.
    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let name = self.editor_name.read(cx).value(cx);
        let created = app
            .read(cx)
            .networktools
            .port_scan
            .draft
            .as_ref()
            .is_some_and(|draft| draft.id.is_none());
        if created {
            app.update(cx, |app, _| app.networktools.port_scan.set_draft_name(name));
        }
        let result = app.update(cx, |app, _| app.networktools.port_scan.commit_draft());
        match result {
            Ok(Some(settings)) => {
                app.update(cx, |app, cx| app.persist_port_scan_settings(settings, cx));
                self.editor_error = None;
            }
            Ok(None) => self.editor_error = None,
            Err(error) => self.editor_error = Some(group_error_message(&error)),
        }
        cx.notify();
    }

    /// Delete the user group behind the open editor.
    fn delete_editor_group(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let saved = app.update(cx, |app, _| app.networktools.port_scan.delete_draft_group());
        match saved {
            Some(settings) => {
                app.update(cx, |app, cx| app.persist_port_scan_settings(settings, cx));
                self.editor_error = None;
            }
            None => {
                self.editor_error =
                    Some(t!("networktools.portScan.editor.deleteFailed").to_string())
            }
        }
        cx.notify();
    }
}

fn group_error_message(error: &PortScanGroupError) -> String {
    match error {
        PortScanGroupError::NameRequired => {
            t!("networktools.portScan.editor.nameRequired").to_string()
        }
        PortScanGroupError::NameTaken => t!("networktools.portScan.editor.nameTaken").to_string(),
        PortScanGroupError::PortsRequired => t!("networktools.portScan.editor.empty").to_string(),
    }
}

fn spec_error_message(error: &PortSpecError) -> String {
    match error {
        PortSpecError::Empty => t!("networktools.portScan.editor.empty").to_string(),
        PortSpecError::NotANumber(token) => t!(
            "networktools.portScan.editor.notANumber",
            token = token.as_str()
        )
        .to_string(),
        PortSpecError::OutOfRange(token) => t!(
            "networktools.portScan.editor.outOfRange",
            token = token.as_str()
        )
        .to_string(),
        PortSpecError::Reversed { start, end } => t!(
            "networktools.portScan.editor.reversed",
            start = *start,
            end = *end
        )
        .to_string(),
    }
}

impl Focusable for PortScanWindow {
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

impl Render for PortScanWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = nyaterm_ui::sizing::window_ui_metrics(window, cx);
        let toolbar_height = metrics.table_row_height() + 16.;
        let self_entity = cx.entity();
        let app_entity = self.app.clone();
        let palette = self.app.read(cx).theme_palette();
        let title = t!("networktools.portScan.title").to_string();
        window.set_window_title(&title);
        focus_child_window_shell_if_idle(&self.focus, window, cx);

        // A save result or a new group can move the selector; rebuilding the
        // options only when their identity changes keeps this off the hot path.
        let selected = self.app.read(cx).networktools.port_scan.selected_group();
        let settings = self.app.read(cx).networktools.port_scan.settings().clone();
        let fingerprint = groups_fingerprint(&settings, &self.locale);
        if self.group_fingerprint != fingerprint {
            self.group_fingerprint = fingerprint;
            let options = group_options(&settings);
            self.group_select
                .update(cx, |state, cx| state.set_options(options, cx));
        }
        if self.group_select.read(cx).selected_value() != Some(selected.id()) {
            self.group_select.update(cx, |state, cx| {
                state.set_selected_value(Some(selected.id().to_string()), cx)
            });
        }

        let rows = self.app.read(cx).networktools.port_scan.rows.clone();
        let running = self.app.read(cx).networktools.port_scan.running;
        let probed = self.app.read(cx).networktools.port_scan.probed();
        let total = self.app.read(cx).networktools.port_scan.total;
        let (open, closed, filtered) = {
            let state = &self.app.read(cx).networktools.port_scan;
            (state.open, state.closed, state.filtered)
        };
        let elapsed = self.app.read(cx).networktools.port_scan.elapsed_now();
        let last_error = self.app.read(cx).networktools.port_scan.last_error.clone();
        let timed_out = self.app.read(cx).networktools.port_scan.timed_out;
        let target = self.app.read(cx).networktools.port_scan.target;
        let show_closed = self.app.read(cx).networktools.port_scan.show_closed();
        let concurrency = self.app.read(cx).networktools.port_scan.concurrency();
        let timeout_ms = self
            .app
            .read(cx)
            .networktools
            .port_scan
            .connect_timeout_ms();
        let draft = self.app.read(cx).networktools.port_scan.draft.clone();
        let host = self.host_input.read(cx).value(cx);
        let editable = selected.is_editable();
        let is_custom = selected.builtin() == Some(PortScanGroupKind::Custom);
        let configured = if is_custom {
            let custom_text = self.custom_input.read(cx).value(cx);
            self.custom_port_count(&custom_text)
        } else {
            configured_port_count(&settings)
        };

        // ---- Header ----
        let se_start = self_entity.clone();
        let ae_start = app_entity.clone();
        let start_label = if running {
            t!("networktools.portScan.header.stop")
        } else {
            t!("networktools.portScan.header.start")
        };
        let can_start = !running && !host.trim().is_empty() && configured.is_ok();
        let btn_start = NyaButton::new("port-scan-start-stop", start_label.to_string())
            .variant(if running {
                NyaButtonVariant::Danger
            } else {
                NyaButtonVariant::Primary
            })
            .disabled(!running && !can_start)
            .on_click(move |_, _, cx| {
                if ae_start.read(cx).networktools.port_scan.running {
                    ae_start.update(cx, |app, cx| app.stop_port_scan(cx));
                    return;
                }
                se_start.update(cx, |this, cx| this.request_start(cx));
            });

        let mut btn_edit = NyaButton::new(
            "port-scan-edit-ports",
            t!("networktools.portScan.header.editPorts").to_string(),
        )
        .variant(NyaButtonVariant::Secondary)
        .disabled(!editable || running);
        if !editable {
            btn_edit = btn_edit.tooltip(t!("networktools.portScan.group.fixedHint").to_string());
        }
        let btn_edit =
            btn_edit.on_click(cx.listener(|this, _, window, cx| this.open_editor(window, cx)));

        let btn_new_group = NyaButton::new(
            "port-scan-new-group",
            t!("networktools.portScan.header.newGroup").to_string(),
        )
        .variant(NyaButtonVariant::Secondary)
        .disabled(running)
        .on_click(cx.listener(|this, _, window, cx| this.open_new_group(window, cx)));

        let ae_show_closed = app_entity.clone();
        let sw_show_closed = NyaSwitch::new("port-scan-show-closed")
            .checked(show_closed)
            .on_click(move |_value, _, cx| {
                let current = ae_show_closed.read(cx).networktools.port_scan.show_closed();
                ae_show_closed.update(cx, |app, cx| {
                    app.networktools.port_scan.set_show_closed(!current);
                    app.networktools.port_scan.updates.controls(cx);
                });
            });

        let toolbar = div()
            .w_full()
            .h(px(toolbar_height))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .border_b_1()
            .border_color(rgb_hex(palette.border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(NyaInputShell::new("port-scan-host", &self.host_input)),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(GROUP_SELECT_WIDTH))
                    .child(NyaSelect::new(&self.group_select)),
            )
            .child(btn_new_group)
            .child(btn_edit)
            .child(btn_start)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb_hex(palette.text_muted))
                            .child(t!("networktools.portScan.params.showClosed").to_string()),
                    )
                    .child(sw_show_closed),
            );

        // ---- Parameters ----
        let mut params = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(6.0))
            .border_b_1()
            .border_color(rgb_hex(palette.border))
            .child(param_field(
                t!("networktools.portScan.params.timeout").to_string(),
                &self.timeout,
                rgb_hex(palette.text_muted),
            ))
            .child(param_field(
                t!("networktools.portScan.params.concurrency").to_string(),
                &self.concurrency,
                rgb_hex(palette.text_muted),
            ));
        if is_custom {
            params = params.child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb_hex(palette.text_muted))
                            .child(t!("networktools.portScan.params.customPorts").to_string()),
                    )
                    .child(NyaInputShell::new("port-scan-custom", &self.custom_input)),
            );
        }

        // ---- Status line ----
        // A custom expression that does not parse is spelled out below, in the
        // danger color, so the count only says there is nothing to scan.
        let count_label = match &configured {
            Ok(count) => count.to_string(),
            Err(_) => t!("networktools.portScan.state.noPorts").to_string(),
        };
        let estimate = configured
            .as_ref()
            .ok()
            .map(|count| worst_case_ms(*count, concurrency, timeout_ms) / 1000);
        let run_state = if running {
            t!("networktools.portScan.status.running")
        } else {
            t!("networktools.portScan.status.idle")
        };
        let mut status = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(4.0))
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb_hex(palette.text_muted))
            .child(run_state.to_string())
            .child(
                t!(
                    "networktools.portScan.header.ports",
                    count = count_label.as_str()
                )
                .to_string(),
            )
            .child(div().text_color(rgb_hex(palette.success)).child(format!(
                "{} {open}",
                t!("networktools.portScan.header.open")
            )))
            .child(format!(
                "{} {closed}",
                t!("networktools.portScan.header.closed")
            ))
            .child(format!(
                "{} {filtered}",
                t!("networktools.portScan.header.filtered")
            ))
            .child(format!(
                "{} {probed}/{total}",
                t!("networktools.portScan.header.probed")
            ))
            .child(t!("networktools.portScan.header.elapsed", ms = elapsed).to_string());
        if let Some(seconds) = estimate {
            // A scan this slow is cut off by the deadline before it finishes.
            let color = if seconds > SCAN_DEADLINE.as_secs() {
                palette.warning
            } else {
                palette.text_muted
            };
            status = status.child(div().text_color(rgb_hex(color)).child(
                t!("networktools.portScan.header.worstCase", seconds = seconds).to_string(),
            ));
        }
        if timed_out {
            status = status.child(
                div().text_color(rgb_hex(palette.warning)).child(
                    t!(
                        "networktools.portScan.header.deadline",
                        seconds = SCAN_DEADLINE.as_secs()
                    )
                    .to_string(),
                ),
            );
        }
        if is_custom && let Err(error) = &configured {
            status = status.child(
                div()
                    .text_color(rgb_hex(palette.danger))
                    .child(spec_error_message(error)),
            );
        }
        if let Some(error) = last_error {
            status = status.child(div().text_color(rgb_hex(palette.danger)).child(error));
        }

        // ---- Table ----
        let actions = PortScanRowActions {
            open_target: {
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
            existing: self.labels.read(&self.app.read(cx).connection_state),
        };

        let table = if rows.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(24.0))
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb_hex(palette.text_muted))
                .child(t!("networktools.portScan.empty").to_string())
                .into_any_element()
        } else {
            let row_actions = actions.clone();
            let list = uniform_list("port-scan-rows", rows.len(), move |range, _, _cx| {
                let actions = row_actions.clone();
                range
                    .filter_map(|index| rows.get(index).map(|row| (index, row)))
                    .map(|(index, row)| {
                        port_scan_row(metrics, index, row, target, palette, &actions)
                    })
                    .collect::<Vec<_>>()
            })
            .w_full()
            .flex_1()
            .min_h_0()
            .track_scroll(&self.rows_scroll);

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(header_row(metrics, palette))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(metrics.table_header_height()))
                        .left_0()
                        .right(px(SCROLLBAR_TRACK_WIDTH))
                        .bottom_0()
                        .child(NyaUniformListScrollbar::new(
                            "port-scan-vertical-scrollbar",
                            &self.rows_scroll,
                        )),
                )
                .into_any_element()
        };

        let mut content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(params)
            .child(status)
            .child(table);

        // === Group editor (a floating panel over the content) ===
        if let Some(draft) = draft {
            let mut chips = div()
                .id("port-scan-editor-chips")
                .w_full()
                .max_h(px(EDITOR_CHIPS_MAX_HEIGHT))
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .overflow_y_scrollbar();
            for (index, port) in draft.ports.iter().enumerate() {
                let port = *port;
                chips = chips.child(
                    div()
                        .id(("port-scan-chip", index))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(radius::SMALL)
                        .border_1()
                        .border_color(rgb_hex(palette.border))
                        .bg(rgb_hex(palette.surface))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .child(port_label(port))
                        .child(
                            div()
                                .id(("port-scan-chip-remove", index))
                                .cursor_pointer()
                                .text_color(rgb_hex(palette.text_muted))
                                .child("×")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_editor_port(port, cx);
                                })),
                        ),
                );
            }

            let creating = draft.id.is_none();
            let group_name = match draft.id.as_deref() {
                Some(id) => match PortScanGroupKind::from_id(id) {
                    Some(kind) => t!(kind.label_key()).to_string(),
                    None => draft.name.clone(),
                },
                None => String::new(),
            };
            let title = if creating {
                t!("networktools.portScan.editor.createTitle").to_string()
            } else {
                t!("networktools.portScan.editor.title").to_string()
            };
            let body = if creating {
                t!("networktools.portScan.editor.createBody").to_string()
            } else {
                t!(
                    "networktools.portScan.editor.body",
                    group = group_name.as_str()
                )
                .to_string()
            };
            let mut editor = div()
                .id("port-scan-editor")
                .occlude()
                .absolute()
                .left(px(12.0))
                .right(px(12.0))
                .bottom(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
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
                    div()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb_hex(palette.text))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb_hex(palette.text_muted))
                        .child(body),
                );
            if creating {
                editor = editor.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb_hex(palette.text_muted))
                                .child(t!("networktools.portScan.editor.nameLabel").to_string()),
                        )
                        .child(div().flex_1().min_w_0().child(NyaInputShell::new(
                            "port-scan-editor-name",
                            &self.editor_name,
                        ))),
                );
            }
            editor = editor.child(chips).child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(NyaInputShell::new(
                        "port-scan-editor-add",
                        &self.editor_input,
                    )))
                    .child(
                        NyaButton::new(
                            "port-scan-editor-add-confirm",
                            t!("networktools.portScan.editor.add").to_string(),
                        )
                        .variant(NyaButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _, cx| this.add_editor_ports(cx))),
                    ),
            );
            if let Some(error) = self.editor_error.clone() {
                editor = editor.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb_hex(palette.danger))
                        .child(error),
                );
            }
            let mut actions = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    NyaButton::new(
                        "port-scan-editor-save",
                        t!("networktools.portScan.editor.save").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|this, _, _, cx| this.save_editor(cx))),
                )
                .child(
                    NyaButton::new(
                        "port-scan-editor-cancel",
                        t!("networktools.portScan.editor.cancel").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
                );
            if !creating {
                match draft.id.as_deref().and_then(PortScanGroupKind::from_id) {
                    Some(kind) if kind.is_editable() => {
                        actions = actions.child(
                            NyaButton::new(
                                "port-scan-editor-defaults",
                                t!("networktools.portScan.editor.restoreDefaults").to_string(),
                            )
                            .variant(NyaButtonVariant::Secondary)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.restore_editor_defaults(cx)),
                            ),
                        );
                    }
                    Some(_) => {}
                    None => {
                        actions = actions.child(
                            NyaButton::new(
                                "port-scan-editor-delete",
                                t!("networktools.portScan.editor.deleteGroup").to_string(),
                            )
                            .variant(NyaButtonVariant::Danger)
                            .on_click(cx.listener(|this, _, _, cx| this.delete_editor_group(cx))),
                        );
                    }
                }
            }
            editor = editor.child(actions);
            content = content
                .child(
                    div()
                        .id("port-scan-editor-backdrop")
                        .absolute()
                        .top(px(toolbar_height))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.close_editor(cx)),
                        ),
                )
                .child(editor);
        }

        // === Full-range confirmation ===
        if self.confirm_all {
            let se_confirm = self_entity.clone();
            let body = t!(
                "networktools.portScan.all.confirmBody",
                count = configured.as_ref().map(|count| *count).unwrap_or(0),
                seconds = estimate.unwrap_or(0)
            );
            content = content.child(
                div()
                    .id("port-scan-all-confirm")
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
                    .rounded(radius::CARD)
                    .border_1()
                    .border_color(rgb_hex(palette.warning))
                    .bg(rgb_hex(palette.surface_elevated))
                    .shadow(vec![
                        BoxShadow::new(px(0.), px(6.), rgba(palette.shadow).into())
                            .blur_radius(px(20.)),
                    ])
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb_hex(palette.text))
                            .child(t!("networktools.portScan.all.confirmTitle").to_string()),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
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
                                    "port-scan-all-confirm-yes",
                                    t!("networktools.portScan.all.start").to_string(),
                                )
                                .variant(NyaButtonVariant::Primary)
                                .on_click(move |_, _, cx| {
                                    se_confirm.update(cx, |this, cx| {
                                        this.confirm_all = false;
                                        this.app.update(cx, |app, cx| app.begin_port_scan(cx));
                                        cx.notify();
                                    });
                                }),
                            )
                            .child(
                                NyaButton::new(
                                    "port-scan-all-confirm-no",
                                    t!("networktools.portScan.editor.cancel").to_string(),
                                )
                                .variant(NyaButtonVariant::Secondary)
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.confirm_all = false;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            );
        }

        // ---- Window close: header button, ctrl-w/escape, and the OS close path ----
        let close_app = self.app.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window: &mut Window, cx: &mut App| {
                close_app.update(cx, |app, cx| {
                    app.networktools.port_scan.close();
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
// open_port_scan_window_now — deferred entry point
// ============================================================================

pub fn open_port_scan_window_now(app: Entity<NyaTermApp>, cx: &mut App) {
    let is_open = app.read(cx).networktools.port_scan.is_open();
    if is_open {
        if let Some(handle) = app.read(cx).networktools.port_scan.window.handle() {
            let slot: fn(&mut NyaTermApp) -> Option<&mut nyaterm_ui::ChildWindowSlot> =
                |app| Some(&mut app.networktools.port_scan.window);
            activate_child_window(&app, handle, slot, cx);
        }
        return;
    }
    if !app.read(cx).networktools.port_scan.is_open_or_pending() {
        return;
    }

    let spec = ChildWindowSpec::document(t!("networktools.portScan.title").to_string(), 960., 620.)
        .min_size(720., 420.);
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
                app.networktools.port_scan.close();
                cx.notify();
            });
            true
        });
        let view = cx.new(|cx| PortScanWindow::new(close_app.clone(), chrome, cx));
        cx.new(|cx| nya_root(view, window, cx))
    });

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.networktools.port_scan.finish_open(handle);
            cx.notify();
        }
        Err(_) => {
            app.networktools.port_scan.cancel_open();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::PortScanWindow;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::child_window::shell::ChildWindowChrome;

    #[gpui::test]
    fn controls_keep_user_text_and_only_new_requests_replace_it(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-diagnostic-draft");
        let app = app_with_visible_local_session(cx, dir.path(), "local");
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        let view = cx.new(|cx| PortScanWindow::new(app.clone(), ChildWindowChrome::Window, cx));
        let input = cx.read(|cx| view.read(cx).host_input.clone());
        let request = |cx: &mut TestAppContext, value: &str| {
            app.update(cx, |app, cx| {
                app.networktools.port_scan.request_host(value);
                app.networktools.port_scan.updates.controls(cx);
            });
            cx.run_until_parked();
        };
        request(cx, "first.example");
        assert_eq!(
            cx.read(|cx| input.read(cx).value(cx).to_string()),
            "first.example"
        );
        input.update(cx, |input, cx| input.set_content("editing", cx));
        app.update(cx, |app, cx| {
            app.networktools.port_scan.updates.controls(cx);
            app.sync_networktool_appearance(cx);
        });
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| input.read(cx).value(cx).to_string()),
            "editing"
        );
        request(cx, "second.example");
        assert_eq!(
            cx.read(|cx| input.read(cx).value(cx).to_string()),
            "second.example"
        );
        let labels = view.update(cx, |view, cx| {
            view.labels.read(&app.read(cx).connection_state)
        });
        let again = view.update(cx, |view, cx| {
            view.labels.read(&app.read(cx).connection_state)
        });
        assert!(std::rc::Rc::ptr_eq(&labels, &again));
        app.update(cx, |app, cx| {
            app.connection_state.replace_loaded(vec![], vec![]);
            app.networktools.sync_connection_labels(cx);
        });
        let replaced = view.update(cx, |view, cx| {
            view.labels.read(&app.read(cx).connection_state)
        });
        assert!(!std::rc::Rc::ptr_eq(&labels, &replaced));
    }
}
