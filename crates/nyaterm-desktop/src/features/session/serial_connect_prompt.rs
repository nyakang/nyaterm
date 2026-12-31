//! Connect-time serial device and framing questions.
//!
//! A saved serial connection may defer its port and baud rate to the moment it
//! connects: USB adapters change names when replugged (`COM7` → `COM9`,
//! `/dev/ttyUSB0` → `/dev/ttyACM0`), and one device is often talked to at several
//! baud rates. The saved values stay untouched — the answer becomes
//! `SerialConnectSelection` on the pending start.

mod panel;
use crate::features::local_form::FormAppearance;
use gpui::{App, AppContext as _, Context, Window};
use nyaterm_core::SavedConnection;
use nyaterm_core::models::connection::SerialConnectPrompt;
use nyaterm_core::models::connection::serial_prompt::Draft;
use nyaterm_i18n::t;
use nyaterm_ui::NyaDialogWindowExt as _;
use nyaterm_ui::{NyaConfirmDialog, NyaDialogFooter};
pub(super) use panel::SerialPromptPanel;
use panel::Snapshot;

use crate::features::NyaTermApp;
use crate::features::session::SessionStartFocusTarget;
use crate::features::session::state::SerialConnectContinuation;
use crate::features::session::{SavedConnectionStartOptions, SerialConnectPromptState};
use crate::models::SessionLaunchConfig;

/// Dropdown value that stands for "I will type the device myself" instead of a
/// port name. It only reveals the free-text field and is never used as a device.
pub(in crate::features) const SERIAL_PROMPT_CUSTOM_PORT: &str = "__custom_port__";

impl NyaTermApp {
    /// Ask for the deferred serial parameters before starting `connection`.
    ///
    /// Returns `false` when the start is deferred, which is what keeps callers
    /// from moving focus to a terminal that does not exist yet.
    pub(in crate::features) fn open_serial_connect_prompt(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        prompt: SerialConnectPrompt,
        port_hint: String,
        baud_hint: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        let connection_name = connection.name.clone();
        self.begin_serial_connect_prompt(
            SerialConnectContinuation::Start {
                connection: Box::new(connection),
                options: Box::new(options),
            },
            connection_name,
            prompt,
            port_hint,
            baud_hint,
            cx,
        )
    }

    pub(in crate::features) fn open_serial_reconnect_prompt(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session.start_reconnect_is_pending(&session_id)
            || self.session.session_is_busy(&session_id)
        {
            return false;
        }
        let Some(metadata) = self.session.metadata(&session_id) else {
            return false;
        };
        let SessionLaunchConfig::Serial(config) = &metadata.launch_config else {
            return false;
        };
        if let Some(id) = metadata.source_connection_id.as_ref() {
            let Some(connection) = self
                .connection_state
                .connections()
                .iter()
                .find(|connection| &connection.id == id)
            else {
                self.shell.set_status(t!("terminal.savedConnectionDeleted"));
                cx.notify();
                return false;
            };
            if !metadata
                .launch_config
                .matches_saved_protocol(&connection.config)
            {
                self.shell
                    .set_status(t!("terminal.savedConnectionProtocolChanged"));
                cx.notify();
                return false;
            }
        }
        let config = self
            .session
            .start
            .serial_reconnect_config(&session_id)
            .unwrap_or(config)
            .clone();
        let name = self
            .session
            .display_name(&session_id)
            .unwrap_or_else(|| config.name.clone());
        self.begin_serial_connect_prompt(
            SerialConnectContinuation::Reconnect { session_id },
            name,
            SerialConnectPrompt {
                port: true,
                baud_rate: true,
            },
            config.port_name,
            config.baud_rate,
            cx,
        )
    }

    pub(in crate::features::session) fn offer_serial_reconnect_selection(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = NyaTermApp::update_in_main_window(&app, cx, |app, window, cx| {
                if app.session.active_id() == Some(session_id.as_str())
                    && app.session.start_reconnect_failure(&session_id).is_some()
                    && !window.has_active_nya_dialog(cx)
                {
                    app.open_serial_reconnect_prompt(session_id, cx);
                }
            });
        });
    }

    fn begin_serial_connect_prompt(
        &mut self,
        continuation: SerialConnectContinuation,
        connection_name: String,
        prompt: SerialConnectPrompt,
        port_hint: String,
        baud_hint: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session.dialogs.serial_connect_prompt().is_some() {
            self.shell
                .set_status(t!("serialPrompt.alreadyOpen").to_string());
            cx.notify();
            return false;
        }
        let in_use = self.session.serial_ports_in_use(
            continuation.reconnect_session_id(),
            continuation.request_id(),
        );
        let draft = Draft::new(
            prompt,
            port_hint,
            baud_hint,
            self.connection_state
                .serial_ports()
                .iter()
                .map(|port| port.port_name.as_str()),
            &in_use,
        );
        let panel = cx.new(|_| {
            SerialPromptPanel::new(draft, connection_name, FormAppearance::from_app(self))
        });
        let origin = panel.entity_id();
        self.session
            .dialogs
            .begin_serial_connect_prompt(SerialConnectPromptState {
                panel,
                continuation,
            });
        // Dialogs need a window, and this entry point may run from a store
        // callback. Present on the next cycle through the main window.
        if self.shell.main_window().is_none() {
            self.session.dialogs.take_serial_connect_prompt();
            self.shell
                .set_status(t!("serialPrompt.noWindow").to_string());
            cx.notify();
            return false;
        }
        self.request_connection_serial_ports_refresh(cx);
        self.sync_serial_connect_prompt(cx);
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = NyaTermApp::update_in_main_window(&app, cx, |app, window, cx| {
                if app
                    .session
                    .dialogs
                    .serial_connect_prompt()
                    .is_some_and(|prompt| prompt.panel.entity_id() == origin)
                {
                    app.show_serial_connect_prompt(window, cx);
                }
            });
        });
        false
    }

    fn show_serial_connect_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.session.dialogs.serial_connect_prompt() else {
            return;
        };
        if let SerialConnectContinuation::Reconnect { session_id } = &state.continuation
            && (!self.session.has_session(session_id)
                || self.session.start_reconnect_is_pending(session_id))
        {
            self.session.dialogs.take_serial_connect_prompt();
            return;
        }
        let panel = state.panel.clone();
        let owner = cx.weak_entity();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let submit = owner.clone();
            let cancel = owner.clone();
            let origin = panel.entity_id();
            NyaConfirmDialog::new(
                dialog
                    .title(t!("serialPrompt.title").to_string())
                    .width(460.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("serialPrompt.connect").to_string(),
                ),
            )
            .content(panel.clone())
            .on_confirm(move |_, window, cx| {
                submit
                    .update(cx, |app, cx| {
                        if app
                            .session
                            .dialogs
                            .serial_connect_prompt()
                            .is_none_or(|prompt| prompt.panel.entity_id() != origin)
                        {
                            return true;
                        }
                        app.submit_serial_connect_prompt(window, cx)
                    })
                    .unwrap_or(true)
            })
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |app, cx| {
                    if app
                        .session
                        .dialogs
                        .serial_connect_prompt()
                        .is_some_and(|prompt| prompt.panel.entity_id() == origin)
                    {
                        app.cancel_serial_connect_prompt(cx);
                    }
                });
                true
            })
            .into_dialog()
        });
        cx.notify();
    }

    fn cancel_serial_connect_prompt(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.session.dialogs.take_serial_connect_prompt() {
            state.panel.update(cx, |panel, cx| panel.discard(cx));
            self.shell
                .set_status(t!("serialPrompt.cancelled").to_string());
            cx.notify();
        }
    }

    /// Validate and start. Returning `false` keeps the dialog open.
    pub(in crate::features) fn submit_serial_connect_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.session.dialogs.serial_connect_prompt() else {
            return true;
        };
        if self.security.screen_locked() {
            return false;
        }
        let in_use = self.session.serial_ports_in_use(
            state.continuation.reconnect_session_id(),
            state.continuation.request_id(),
        );
        let Some(selection) = state
            .panel
            .update(cx, |panel, cx| panel.validate(&in_use, cx))
        else {
            self.sync_serial_connect_prompt(cx);
            return false;
        };
        let Some(state) = self.session.dialogs.take_serial_connect_prompt() else {
            return true;
        };
        state.panel.update(cx, |panel, cx| panel.discard(cx));
        match state.continuation {
            SerialConnectContinuation::Start {
                connection,
                options,
            } => {
                let mut options = *options;
                options.serial_selection = Some(selection);
                if self.continue_saved_connection_start(*connection, options, cx)
                    && self.session.start_has_active_pending()
                {
                    self.focus_user_started_session_surface(
                        SessionStartFocusTarget::Terminal,
                        window,
                        cx,
                    );
                }
            }
            SerialConnectContinuation::Reconnect { session_id } => {
                // A failed explicit selection stays on the failure page instead
                // of reopening this dialog in a loop.
                self.reconnect_session_with_serial_selection(
                    session_id,
                    Some(selection),
                    window,
                    cx,
                );
            }
        }
        cx.notify();
        true
    }

    pub(in crate::features) fn sync_serial_connect_prompt(&self, cx: &mut App) {
        let Some(state) = self.session.dialogs.serial_connect_prompt() else {
            return;
        };
        let session = state.continuation.reconnect_session_id();
        let snapshot = Snapshot {
            appearance: FormAppearance::from_app(self),
            ports: self.connection_state.serial_ports(),
            in_use: self
                .session
                .serial_ports_in_use(session, state.continuation.request_id()),
            loading: self.connection_state.serial_ports_loading(),
            load_error: self.connection_state.serial_ports_error(),
            reconnect_error: session.and_then(|id| self.session.start_reconnect_failure(id)),
        };
        state.panel.update(cx, |panel, cx| panel.sync(snapshot, cx));
    }
}
