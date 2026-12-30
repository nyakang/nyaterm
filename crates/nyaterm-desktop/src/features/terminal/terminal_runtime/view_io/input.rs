use crate::features::NyaTermApp;
use crate::features::terminal::ai_execution::{AutomatedCommand, CommandDisplay};
use crate::models::recording::ExecutionRecordingEvent;
use crate::terminal::{
    TerminalKeyMode, terminal_key_bytes_with_mode, terminal_key_release_bytes_with_mode,
};
use gpui::{Context, KeyDownEvent, KeyUpEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Window};
use nyaterm_core::{
    TerminalMouseReportEligibility, TerminalWireWriteKind, terminal_input_fanout_status,
    terminal_mouse_report_should_send, terminal_wire_write_disposition,
};
use std::borrow::Cow;
use std::time::{Duration, Instant};

fn visible_command_echo(command: &str, sensitive: bool, display: CommandDisplay) -> Option<String> {
    let prefix = match display {
        CommandDisplay::Silent => return None,
        CommandDisplay::Inline => "[AI] ",
        CommandDisplay::BackgroundSsh => "[AI:SSH] ",
    };
    // A command without stdout still needs an audit entry. Never expose a
    // rejected command's contents, length or line count.
    if !nyaterm_core::completion::privacy::automatic_command_may_be_recorded(command, sensitive) {
        return Some(format!("{prefix}[REDACTED]"));
    }
    let command = command.replace("\r\n", "\n").replace('\r', "\n");
    Some(format!(
        "{prefix}{}",
        command
            .trim_end_matches('\n')
            .replace('\n', &format!("\n{prefix}"))
    ))
}

#[test]
fn visible_command_echo_retains_lines_but_excludes_sensitive_commands_and_controls() {
    assert_eq!(
        visible_command_echo("pwd\r\nid\n", false, CommandDisplay::Inline).as_deref(),
        Some("[AI] pwd\n[AI] id")
    );
    for (command, sensitive) in [
        ("pwd", true),
        ("curl -u example:fixture localhost", false),
        ("echo \x1b[2J", false),
        ("echo first\nexport TOKEN=fixture", false),
    ] {
        assert_eq!(
            visible_command_echo(command, sensitive, CommandDisplay::Inline).as_deref(),
            Some("[AI] [REDACTED]")
        );
    }
    assert_eq!(
        visible_command_echo("pwd", true, CommandDisplay::BackgroundSsh).as_deref(),
        Some("[AI:SSH] [REDACTED]")
    );
    assert!(visible_command_echo("pwd", true, CommandDisplay::Silent).is_none());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputDelivery {
    Synchronized,
    SynchronizedLiteral,
    ActiveOnly,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum StagedCommandInput {
    Text,
    Literal,
    Bytes,
}

pub(in crate::features) enum StagedQuickCommandWriteError {
    Backpressure,
    ReadingMode,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum TerminalInputBlockReason {
    ReadingMode,
    ProtocolTransfer,
    EncodingChange,
}

impl From<TerminalInputBlockReason> for String {
    fn from(reason: TerminalInputBlockReason) -> Self {
        match reason {
            TerminalInputBlockReason::ReadingMode => {
                nyaterm_i18n::t!("terminalCtx.localModeStatus").to_string()
            }
            TerminalInputBlockReason::ProtocolTransfer => {
                nyaterm_i18n::t!("zmodem.inputBlocked").to_string()
            }
            TerminalInputBlockReason::EncodingChange => {
                nyaterm_i18n::t!("terminalCtx.encodingSwitching").to_string()
            }
        }
    }
}
impl From<TerminalInputBlockReason> for StagedQuickCommandWriteError {
    fn from(reason: TerminalInputBlockReason) -> Self {
        match reason {
            TerminalInputBlockReason::ReadingMode => Self::ReadingMode,
            TerminalInputBlockReason::ProtocolTransfer
            | TerminalInputBlockReason::EncodingChange => Self::Failed(String::from(reason)),
        }
    }
}

impl From<String> for StagedQuickCommandWriteError {
    fn from(value: String) -> Self {
        Self::Failed(value)
    }
}

impl From<&str> for StagedQuickCommandWriteError {
    fn from(value: &str) -> Self {
        Self::Failed(value.to_string())
    }
}

impl StagedQuickCommandWriteError {
    fn message(self) -> String {
        match self {
            Self::Backpressure => "transport input queue is full".into(),
            Self::ReadingMode => nyaterm_i18n::t!("terminalCtx.localModeStatus").to_string(),
            Self::Failed(message) => message,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MouseReportWriteResult {
    NotHandled,
    Sent,
    Failed,
}

pub(super) fn terminal_mouse_report_button(button: u8) -> Option<MouseButton> {
    match button {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Middle),
        2 => Some(MouseButton::Right),
        _ => None,
    }
}

pub(super) fn lost_mouse_report_release_button(
    captured_button: u8,
    pressed_button: Option<MouseButton>,
) -> Option<MouseButton> {
    let expected_button = terminal_mouse_report_button(captured_button)?;
    (pressed_button != Some(expected_button)).then_some(expected_button)
}

pub(super) fn mouse_report_allowed_by_alt(
    require_alt: bool,
    alt_pressed: bool,
    press: bool,
    motion: bool,
    button_captured: bool,
) -> bool {
    !require_alt || alt_pressed || (!press && !motion && button_captured)
}

#[derive(Clone, Copy)]
pub(in crate::features) struct TerminalMouseReportRequest<'a> {
    pub session_id: &'a str,
    pub button: u8,
    pub col: u16,
    pub row: u16,
    pub press: bool,
    pub motion: bool,
    pub modifiers: gpui::Modifiers,
}

const TERMINAL_INPUT_SLOW_THRESHOLD: Duration = Duration::from_millis(12);

fn terminal_session_write_failure_safe_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x1b' => out.push_str("\\x1b"),
            ch if ch.is_control() => out.push_str(&format!("\\u{{{:x}}}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

pub(super) fn terminal_session_write_failure_log(context: &str, error: &str) -> String {
    let safe_error = terminal_session_write_failure_safe_text(error);
    format!("\n# session write failed ({context}): {safe_error}\n")
}

pub(super) fn terminal_should_track_command_suggestion_input(
    track_suggestions: bool,
    command_suggestions_enabled: bool,
) -> bool {
    track_suggestions && command_suggestions_enabled
}

impl NyaTermApp {
    /// Authorize application input before changing editing/recording state.
    /// Protocol responses use their separate transport path and remain enabled.
    pub(in crate::features) fn ensure_terminal_input_allowed(
        &self,
        session_id: &str,
    ) -> Result<(), TerminalInputBlockReason> {
        if crate::models::is_playback_session_id(session_id) {
            return Err(TerminalInputBlockReason::ReadingMode);
        }
        if self.session.encoding_change_is_pending(session_id) {
            return Err(TerminalInputBlockReason::EncodingChange);
        }
        if self.terminal.local_mode.is_active_for(Some(session_id)) {
            return Err(TerminalInputBlockReason::ReadingMode);
        }
        if self.zmodem_owns_terminal_input(session_id) {
            return Err(TerminalInputBlockReason::ProtocolTransfer);
        }
        Ok(())
    }

    pub(in crate::features) fn active_terminal_input_blocked(&self) -> bool {
        if self
            .session
            .active_id()
            .is_some_and(crate::models::is_playback_session_id)
        {
            return true;
        }
        if self
            .session
            .active_id()
            .is_some_and(|id| self.session.encoding_change_is_pending(id))
        {
            return true;
        }
        if self.commands.automation.window.is_open_or_pending()
            || self.commands.macros.pending_run.is_some()
            || self
                .commands
                .macros
                .running
                .as_ref()
                .is_some_and(|run| run.prompt.is_some())
        {
            return true;
        }
        self.active_workspace_tab()
            .is_some_and(|key| !crate::models::WorkspaceTabId::from_layout_key(&key).is_session())
            || self.session.start_has_active_pending()
            || self.session.start_has_active_failed()
            || self
                .terminal
                .local_mode
                .is_active_for(self.session.active_id())
    }

    pub(in crate::features) fn send_terminal_input(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_terminal_input_with_options(bytes, true, cx)
    }

    pub(in crate::features) fn send_terminal_input_without_suggestion_track(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_terminal_input_with_options(bytes, false, cx)
    }

    pub(in crate::features) fn send_terminal_input_with_options(
        &mut self,
        bytes: Vec<u8>,
        track_suggestions: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_terminal_input_with_delivery(
            bytes,
            track_suggestions,
            InputDelivery::Synchronized,
            cx,
        )
    }

    pub(in crate::features) fn send_terminal_input_to_active_only(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_terminal_input_with_delivery(bytes, true, InputDelivery::ActiveOnly, cx)
    }

    pub(in crate::features) fn send_terminal_literal_input(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_terminal_input_with_delivery(bytes, true, InputDelivery::SynchronizedLiteral, cx)
    }

    fn send_terminal_input_with_delivery(
        &mut self,
        bytes: Vec<u8>,
        track_suggestions: bool,
        delivery: InputDelivery,
        cx: &mut Context<Self>,
    ) -> bool {
        let input_started_at = Instant::now();
        if bytes.is_empty() || self.active_terminal_input_blocked() {
            return false;
        }
        // Tauri/xterm custom key path: non-smart buffer selections stay painted while
        // typing. Smart input selections are handled earlier and clear themselves.
        // Only drop an in-progress drag so a stuck drag cannot block further input.
        if self.terminal.selection.dragging {
            self.terminal.selection.dragging = false;
            self.terminal.selection.block_gesture = None;
            self.terminal.selection.drag_pointer_position = None;
            self.terminal.selection.scroll_rehit_armed = false;
            self.stop_terminal_selection_autoscroll();
        }
        let Some(session_id) = self.session.active_id_owned() else {
            if self.set_terminal_status_if_changed("start a session before typing") {
                cx.notify();
            }
            return false;
        };
        if self.session.is_disconnected(&session_id) {
            // Key handler owns Enter-to-reconnect (needs Window). Block writes here.
            if self
                .set_terminal_status_if_changed("session disconnected — press Enter to reconnect")
            {
                cx.notify();
            }
            return false;
        }
        // Typing while scrolled in history returns to the live bottom (xterm-like).
        if self.active_terminal_visual_scroll_active() {
            self.scroll_terminal_to_bottom(cx);
        }
        if self
            .commands
            .macros
            .recording
            .as_ref()
            .is_some_and(|recording| {
                recording.session == session_id && recording.recorder.sensitive()
            })
        {
            return self.send_sensitive_input_to_session(&session_id, &bytes, cx);
        }
        let literal = delivery == InputDelivery::SynchronizedLiteral;
        let peers = match delivery {
            InputDelivery::ActiveOnly => Vec::new(),
            InputDelivery::Synchronized | InputDelivery::SynchronizedLiteral => {
                self.sync_peer_session_ids(&session_id)
            }
        };
        let byte_count = bytes.len();

        debug_assert!(
            terminal_wire_write_disposition(TerminalWireWriteKind::LogicalInput)
                .allow_command_history
        );
        self.terminal.view.frame_pipeline.arm_output_event_wake();
        // Primary + sync peers share write/record/history so recording and per-session
        // command history stay consistent. Resolve history once after all writes so a
        // pending Enter submission is applied to every successful peer.
        let mut ok_sessions = Vec::new();
        let write_started_at = Instant::now();
        let navigation_candidate = self.prepare_command_navigation_input(&bytes);
        let result = if literal {
            self.write_session_literal_input_recorded(&session_id, &bytes)
        } else {
            self.write_session_input_recorded(&session_id, &bytes)
        };
        match result {
            Ok(()) => ok_sessions.push(session_id),
            Err(error) => {
                if self.set_terminal_status_if_changed(format!("input failed: {error}")) {
                    cx.notify();
                }
                return false;
            }
        }

        let mut synced = 0usize;
        let mut failed = 0usize;
        for peer_id in peers {
            let result = if literal {
                self.write_session_literal_input_recorded(&peer_id, &bytes)
            } else {
                self.write_session_input_recorded(&peer_id, &bytes)
            };
            match result {
                Ok(()) => {
                    ok_sessions.push(peer_id);
                    synced += 1;
                }
                Err(_) => {
                    failed += 1;
                }
            }
        }
        let write_duration = write_started_at.elapsed();

        let input_wake_started_at = Instant::now();
        if !ok_sessions.is_empty() {
            self.arm_terminal_input_wake(cx);
        }
        let input_wake_duration = input_wake_started_at.elapsed();

        self.note_shell_editing_input_with_navigation(&bytes, navigation_candidate, cx);
        let suggestion_started_at = Instant::now();
        if terminal_should_track_command_suggestion_input(
            track_suggestions,
            self.command_suggestions_enabled(),
        ) {
            self.note_command_suggestion_input(&bytes, cx);
        }
        let suggestion_duration = suggestion_started_at.elapsed();

        let session_refs: Vec<&str> = ok_sessions.iter().map(String::as_str).collect();
        let history_started_at = Instant::now();
        self.record_command_history_for_sessions(&session_refs, &bytes);
        let history_duration = history_started_at.elapsed();

        let should_notify = synced > 0 || failed > 0;
        let notify_started_at = Instant::now();
        if should_notify
            && self.set_terminal_status_if_changed(terminal_input_fanout_status(
                "sent", byte_count, synced, failed,
            ))
        {
            cx.notify();
        }
        let notify_duration = input_wake_duration + notify_started_at.elapsed();
        log_slow_terminal_input_diagnostic(
            "input_bytes",
            byte_count,
            synced,
            failed,
            input_started_at.elapsed(),
            Duration::ZERO,
            write_duration,
            suggestion_duration,
            history_duration,
            notify_duration,
        );
        failed == 0
    }

    pub(in crate::features) fn send_terminal_key_event(
        &mut self,
        event: &KeyDownEvent,
        capslock: gpui::Capslock,
        track_suggestions: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_terminal_input_blocked() {
            return false;
        }
        let input_started_at = Instant::now();
        // Key protocol modes are session-local (application cursor/keypad,
        // Kitty keyboard). Re-encode for each sync peer instead of broadcasting
        // the active session's wire bytes.
        if self.terminal.selection.dragging {
            self.terminal.selection.dragging = false;
            self.terminal.selection.block_gesture = None;
            self.terminal.selection.drag_pointer_position = None;
            self.terminal.selection.scroll_rehit_armed = false;
            self.stop_terminal_selection_autoscroll();
        }
        let Some(session_id) = self.session.active_id_owned() else {
            if self.set_terminal_status_if_changed("start a session before typing") {
                cx.notify();
            }
            return false;
        };
        if self.session.is_disconnected(&session_id) {
            if self
                .set_terminal_status_if_changed("session disconnected — press Enter to reconnect")
            {
                cx.notify();
            }
            return false;
        }
        let encode_started_at = Instant::now();
        if event.is_held
            && !self
                .terminal
                .view
                .views
                .get(&session_id)
                .is_some_and(|view| view.pressed_keys.contains(&event.keystroke.key))
        {
            return false;
        }
        let Some(primary_bytes) = self.terminal_key_press_bytes(Some(&session_id), event, capslock)
        else {
            return false;
        };
        if primary_bytes.is_empty() {
            return false;
        }
        let mut encode_duration = encode_started_at.elapsed();
        if self.active_terminal_visual_scroll_active() {
            self.scroll_terminal_to_bottom(cx);
        }

        debug_assert!(
            terminal_wire_write_disposition(TerminalWireWriteKind::LogicalInput)
                .allow_command_history
        );
        self.terminal.view.frame_pipeline.arm_output_event_wake();
        let byte_count = primary_bytes.len();
        let peers = self.sync_peer_session_ids(&session_id);
        let mut ok_sessions = Vec::new();
        let write_started_at = Instant::now();
        // Kitty can encode Enter as CSI-u. Tracking/history still consume its
        // logical submission, while each session keeps its own wire encoding.
        let logical_bytes: &[u8] =
            if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                b"\r"
            } else {
                &primary_bytes
            };
        let navigation_candidate = self.prepare_command_navigation_input(logical_bytes);
        match self.write_session_input_recorded(&session_id, &primary_bytes) {
            Ok(()) => ok_sessions.push(session_id),
            Err(error) => {
                if self.set_terminal_status_if_changed(format!("input failed: {error}")) {
                    cx.notify();
                }
                return false;
            }
        }

        let mut synced = 0usize;
        let mut failed = 0usize;
        for peer_id in peers {
            if event.is_held
                && !self
                    .terminal
                    .view
                    .views
                    .get(&peer_id)
                    .is_some_and(|view| view.pressed_keys.contains(&event.keystroke.key))
            {
                continue;
            }
            let peer_encode_started_at = Instant::now();
            let Some(peer_bytes) = self.terminal_key_press_bytes(Some(&peer_id), event, capslock)
            else {
                encode_duration += peer_encode_started_at.elapsed();
                continue;
            };
            encode_duration += peer_encode_started_at.elapsed();
            if peer_bytes.is_empty() {
                continue;
            }
            match self.write_session_input_recorded(&peer_id, &peer_bytes) {
                Ok(()) => {
                    ok_sessions.push(peer_id);
                    synced += 1;
                }
                Err(_) => {
                    failed += 1;
                }
            }
        }
        let write_duration = write_started_at.elapsed();

        for id in &ok_sessions {
            if let Some(view) = self.terminal.view.views.get_mut(id) {
                view.pressed_keys.insert(event.keystroke.key.clone());
            }
        }
        let input_wake_started_at = Instant::now();
        if !ok_sessions.is_empty() {
            self.arm_terminal_input_wake(cx);
        }
        let input_wake_duration = input_wake_started_at.elapsed();

        self.note_shell_editing_input_with_navigation(logical_bytes, navigation_candidate, cx);
        let suggestion_started_at = Instant::now();
        if terminal_should_track_command_suggestion_input(
            track_suggestions,
            self.command_suggestions_enabled(),
        ) {
            self.note_command_suggestion_input(logical_bytes, cx);
        }
        let suggestion_duration = suggestion_started_at.elapsed();

        let session_refs: Vec<&str> = ok_sessions.iter().map(String::as_str).collect();
        let history_started_at = Instant::now();
        self.record_command_history_for_sessions(&session_refs, logical_bytes);
        let history_duration = history_started_at.elapsed();

        let should_notify = synced > 0 || failed > 0;
        let notify_started_at = Instant::now();
        if should_notify
            && self.set_terminal_status_if_changed(terminal_input_fanout_status(
                "sent", byte_count, synced, failed,
            ))
        {
            cx.notify();
        }
        let notify_duration = input_wake_duration + notify_started_at.elapsed();
        log_slow_terminal_input_diagnostic(
            "key_down",
            byte_count,
            synced,
            failed,
            input_started_at.elapsed(),
            encode_duration,
            write_duration,
            suggestion_duration,
            history_duration,
            notify_duration,
        );
        failed == 0
    }

    pub(in crate::features) fn send_terminal_key_release_event(
        &mut self,
        event: &KeyUpEvent,
        capslock: gpui::Capslock,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session_id) = self.session.active_id_owned() else {
            return false;
        };
        if event.keystroke.key == "tab"
            && let Some(view) = self.terminal.view.views.get_mut(&session_id)
        {
            view.tab_action_pressed = false;
        }
        let peers = self.sync_peer_session_ids(&session_id);
        // Consume ownership even if the connection is no longer writable. A
        // reconnect key press and keys held by the previous TUI have no owner
        // in the new connection, even if it has already enabled Kitty again.
        let primary_pressed = self
            .terminal
            .view
            .views
            .get_mut(&session_id)
            .is_some_and(|view| view.pressed_keys.remove(&event.keystroke.key));
        let peers: Vec<String> = peers
            .into_iter()
            .filter(|id| {
                self.terminal
                    .view
                    .views
                    .get_mut(id)
                    .is_some_and(|view| view.pressed_keys.remove(&event.keystroke.key))
            })
            .collect();
        if !primary_pressed {
            return false;
        }
        if self.session.is_disconnected(&session_id) {
            return false;
        }
        let Some(primary_bytes) =
            self.terminal_key_release_bytes(Some(&session_id), event, capslock)
        else {
            return false;
        };
        if primary_bytes.is_empty() {
            return false;
        }

        let byte_count = primary_bytes.len();
        let mut synced = 0usize;
        let mut failed = 0usize;
        match self.write_session_input_recorded(&session_id, &primary_bytes) {
            Ok(()) => {}
            Err(error) => {
                if self.set_terminal_status_if_changed(format!("input failed: {error}")) {
                    cx.notify();
                }
                return false;
            }
        }
        for peer_id in peers {
            let Some(peer_bytes) = self.terminal_key_release_bytes(Some(&peer_id), event, capslock)
            else {
                continue;
            };
            if peer_bytes.is_empty() {
                continue;
            }
            match self.write_session_input_recorded(&peer_id, &peer_bytes) {
                Ok(()) => synced += 1,
                Err(_) => failed += 1,
            }
        }
        if (synced > 0 || failed > 0)
            && self.set_terminal_status_if_changed(terminal_input_fanout_status(
                "sent", byte_count, synced, failed,
            ))
        {
            cx.notify();
        }
        failed == 0
    }

    /// On the alternate screen with alternate-scroll enabled and no mouse
    /// tracking, emulate xterm: wheel becomes Up/Down cursor sequences.
    pub(in crate::features) fn maybe_send_alternate_scroll_for_session(
        &mut self,
        session_id: &str,
        delta_lines: i32,
        cx: &mut Context<Self>,
    ) -> bool {
        if delta_lines == 0
            || session_id.is_empty()
            || self.terminal.local_mode.is_active_for(Some(session_id))
        {
            return false;
        }
        if self.session.is_disconnected(session_id) {
            return false;
        }
        let Some(payload) = self.alternate_scroll_payload_for_session(session_id, delta_lines)
        else {
            return false;
        };
        if let Err(error) = self.write_session_input_recorded(session_id, &payload) {
            if self.set_terminal_status_if_changed(format!("alternate scroll failed: {error}")) {
                cx.notify();
            }
            return true;
        }

        let peers = self.sync_peer_session_ids(session_id);
        let mut synced = 0usize;
        let mut failed = 0usize;
        for peer_id in peers {
            let Some(peer_payload) =
                self.alternate_scroll_payload_for_session(&peer_id, delta_lines)
            else {
                continue;
            };
            match self.write_session_input_recorded(&peer_id, &peer_payload) {
                Ok(()) => synced += 1,
                Err(_) => failed += 1,
            }
        }
        if failed > 0 {
            self.shell.set_status(format!(
                "alternate scroll synced {synced} peer(s), {failed} failed"
            ));
            cx.notify();
        }
        true
    }

    fn alternate_scroll_payload_for_session(
        &self,
        session_id: &str,
        delta_lines: i32,
    ) -> Option<Vec<u8>> {
        if delta_lines == 0 || session_id.is_empty() || self.session.is_disconnected(session_id) {
            return None;
        }
        self.terminal_protocol_state_for_session(session_id)
            .alternate_scroll_payload(delta_lines)
    }

    /// When the active session's screen has mouse reporting enabled, encode and
    /// send a mouse report instead of performing local selection/scroll.
    /// Returns true when the terminal app handled the event (caller should skip
    /// local handling). Protocol traffic is recorded but not command history.
    pub(in crate::features) fn maybe_send_mouse_report_for_session(
        &mut self,
        report: TerminalMouseReportRequest<'_>,
        cx: &mut Context<Self>,
    ) -> bool {
        let TerminalMouseReportRequest {
            session_id,
            button,
            col,
            row,
            press,
            motion,
            modifiers,
        } = report;
        let allowed_peers = self.sync_peer_session_ids(session_id);
        let result = self.write_mouse_report_to_session(report, cx);
        if !press && self.terminal.selection.mouse_report_button.is_some() {
            let peers = std::mem::take(&mut self.terminal.selection.mouse_report_peer_session_ids);
            for peer_id in peers {
                if !allowed_peers.contains(&peer_id) {
                    continue;
                }
                let _ = self.write_mouse_report_to_session(
                    TerminalMouseReportRequest {
                        session_id: &peer_id,
                        button,
                        col,
                        row,
                        press: false,
                        motion: false,
                        modifiers,
                    },
                    cx,
                );
            }
            self.clear_terminal_mouse_report_capture();
            return true;
        }
        match result {
            MouseReportWriteResult::NotHandled => return false,
            MouseReportWriteResult::Failed => return true,
            MouseReportWriteResult::Sent => {}
        }

        self.terminal.selection.mouse_report_position = Some((col, row));
        if motion {
            let peers = self
                .terminal
                .selection
                .mouse_report_peer_session_ids
                .clone();
            for peer_id in peers {
                if !allowed_peers.contains(&peer_id) {
                    continue;
                }
                let _ = self.write_mouse_report_to_session(
                    TerminalMouseReportRequest {
                        session_id: &peer_id,
                        button,
                        col,
                        row,
                        press,
                        motion: true,
                        modifiers,
                    },
                    cx,
                );
            }
            return true;
        }
        if press && button < 3 {
            let peers = self.sync_peer_session_ids(session_id);
            let mut captured_peers = Vec::new();
            for peer_id in peers {
                if self.write_mouse_report_to_session(
                    TerminalMouseReportRequest {
                        session_id: &peer_id,
                        button,
                        col,
                        row,
                        press: true,
                        motion: false,
                        modifiers,
                    },
                    cx,
                ) == MouseReportWriteResult::Sent
                {
                    captured_peers.push(peer_id);
                }
            }
            self.terminal.selection.mouse_report_button = Some(button);
            self.terminal.selection.mouse_report_session_id = Some(session_id.to_string());
            self.terminal.selection.mouse_report_peer_session_ids = captured_peers;
        }
        true
    }

    pub(in crate::features) fn maybe_send_terminal_any_motion_report(
        &mut self,
        event: &gpui::MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.terminal.selection.mouse_report_button.is_some() || self.terminal.selection.dragging
        {
            return false;
        }
        let Some(session_id) = self.terminal_session_at_point(event.position) else {
            return false;
        };
        let session_id = session_id
            .or_else(|| self.session.active_id_owned())
            .unwrap_or_default();
        if session_id.is_empty() {
            return false;
        }
        let protocol = self.terminal_protocol_state_for_session(&session_id);
        if !protocol.mouse_motion_reporting {
            return false;
        }
        let Some(cell) =
            self.point_to_terminal_cell_for_session(Some(session_id.as_str()), event.position, cx)
        else {
            return false;
        };
        let col = cell.col as u16;
        let row = cell.row as u16;
        match self.write_mouse_report_to_session(
            TerminalMouseReportRequest {
                session_id: &session_id,
                button: 3,
                col,
                row,
                press: true,
                motion: true,
                modifiers: event.modifiers,
            },
            cx,
        ) {
            MouseReportWriteResult::Sent => {
                for peer_id in self.sync_peer_session_ids(&session_id) {
                    let _ = self.write_mouse_report_to_session(
                        TerminalMouseReportRequest {
                            session_id: &peer_id,
                            button: 3,
                            col,
                            row,
                            press: true,
                            motion: true,
                            modifiers: event.modifiers,
                        },
                        cx,
                    );
                }
                true
            }
            MouseReportWriteResult::Failed => true,
            MouseReportWriteResult::NotHandled => false,
        }
    }

    fn write_mouse_report_to_session(
        &mut self,
        report: TerminalMouseReportRequest<'_>,
        cx: &mut Context<Self>,
    ) -> MouseReportWriteResult {
        let TerminalMouseReportRequest {
            session_id,
            button,
            col,
            row,
            press,
            motion,
            modifiers,
        } = report;
        if self.terminal.local_mode.is_active_for(Some(session_id))
            || session_id.is_empty()
            || !mouse_report_allowed_by_alt(
                self.settings.summary().interaction_mouse_events_require_alt,
                modifiers.alt,
                press,
                motion,
                self.terminal.selection.mouse_report_button.is_some(),
            )
        {
            return MouseReportWriteResult::NotHandled;
        }
        let disconnected = self.session.is_disconnected(session_id);
        let protocol = self.terminal_protocol_state_for_session(session_id);
        if !protocol.mouse_reporting {
            return MouseReportWriteResult::NotHandled;
        }
        if !terminal_mouse_report_should_send(TerminalMouseReportEligibility {
            session_id_empty: false,
            disconnected,
            mouse_reporting: protocol.mouse_reporting,
            motion,
            mouse_drag_reporting: protocol.mouse_drag_reporting,
        }) {
            return MouseReportWriteResult::NotHandled;
        }
        let bytes = protocol.encode_mouse_report(
            button,
            col,
            row,
            press,
            motion,
            modifiers.shift,
            modifiers.alt,
            modifiers.control || modifiers.platform,
        );
        if bytes.is_empty() {
            return MouseReportWriteResult::NotHandled;
        }
        if let Err(error) = self.write_session_raw_input_recorded(session_id, &bytes) {
            if self.set_terminal_status_if_changed(format!("mouse report failed: {error}")) {
                cx.notify();
            }
            return MouseReportWriteResult::Failed;
        }
        MouseReportWriteResult::Sent
    }

    pub(in crate::features) fn finish_terminal_mouse_report(
        &mut self,
        event: &gpui::MouseUpEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(button) = self.terminal.selection.mouse_report_button else {
            return false;
        };
        let Some(session_id) = self
            .terminal
            .selection
            .mouse_report_session_id
            .clone()
            .or_else(|| self.session.active_id_owned())
        else {
            self.clear_terminal_mouse_report_capture();
            return false;
        };
        let (col, row) = if let Some(cell) =
            self.point_to_terminal_cell_for_session(Some(session_id.as_str()), event.position, cx)
        {
            (cell.col as u16, cell.row as u16)
        } else if let Some((col, row)) = self.terminal.selection.mouse_report_position {
            (col, row)
        } else {
            self.clear_terminal_mouse_report_capture();
            return false;
        };
        self.maybe_send_mouse_report_for_session(
            TerminalMouseReportRequest {
                session_id: &session_id,
                button,
                col,
                row,
                press: false,
                motion: false,
                modifiers: event.modifiers,
            },
            cx,
        )
    }

    pub(in crate::features) fn recover_terminal_mouse_report_after_lost_mouse_up(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(captured_button) = self.terminal.selection.mouse_report_button else {
            return;
        };
        let Some(release_button) =
            lost_mouse_report_release_button(captured_button, event.pressed_button)
        else {
            if terminal_mouse_report_button(captured_button).is_none() {
                self.clear_terminal_mouse_report_capture();
            }
            return;
        };
        let release = MouseUpEvent {
            button: release_button,
            position: event.position,
            modifiers: event.modifiers,
            click_count: 1,
        };
        let _ = self.finish_terminal_mouse_report(&release, cx);
        // Protocol mode can change between press and recovery. A release that
        // is no longer encodable must still end the local capture.
        self.clear_terminal_mouse_report_capture();
    }

    pub(in crate::features) fn clear_terminal_mouse_report_for_session(
        &mut self,
        session_id: &str,
    ) {
        if self.terminal.selection.mouse_report_session_id.as_deref() == Some(session_id)
            || self
                .terminal
                .selection
                .mouse_report_peer_session_ids
                .iter()
                .any(|peer_id| peer_id == session_id)
        {
            self.clear_terminal_mouse_report_capture();
        }
    }

    pub(in crate::features) fn cancel_terminal_mouse_report(
        &mut self,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if let (Some(button), Some(session_id), Some((col, row))) = (
            self.terminal.selection.mouse_report_button,
            self.terminal.selection.mouse_report_session_id.clone(),
            self.terminal.selection.mouse_report_position,
        ) {
            self.maybe_send_mouse_report_for_session(
                TerminalMouseReportRequest {
                    session_id: &session_id,
                    button,
                    col,
                    row,
                    press: false,
                    motion: false,
                    modifiers,
                },
                cx,
            );
        }
        self.clear_terminal_mouse_report_capture();
    }

    fn clear_terminal_mouse_report_capture(&mut self) {
        self.terminal.selection.mouse_report_button = None;
        self.terminal.selection.mouse_report_session_id = None;
        self.terminal
            .selection
            .mouse_report_peer_session_ids
            .clear();
        self.terminal.selection.mouse_report_position = None;
    }

    /// Write UTF-8/ASCII input to a live session and mirror the logical input
    /// into the session recording buffer.
    /// Does not touch command history, status text, or UI notify.
    pub(in crate::features) fn write_session_input_recorded(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        self.cancel_script_for_manual_input(session_id);
        if let Some(state) = self.terminal.editing.sessions.get_mut(session_id) {
            state.suggestion_fill = None;
        }
        self.commands.cancel_staged_quick_command(session_id);
        self.write_guarded_terminal_input(session_id, bytes)
    }

    /// Literal text still uses the session charset, but bypasses transport text
    /// rewriting (notably Telnet Enter-mode newline normalization).
    pub(in crate::features) fn write_session_literal_input_recorded(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        self.cancel_script_for_manual_input(session_id);
        if let Some(state) = self.terminal.editing.sessions.get_mut(session_id) {
            state.suggestion_fill = None;
        }
        let encoded = self.encode_session_outgoing(session_id, bytes)?;
        self.write_session_raw_input_recorded(session_id, &encoded)?;
        self.record_macro_input(session_id, bytes, None, false);
        Ok(())
    }

    /// Registered scripts and shared send runs bypass cancellation by competing input.
    pub(in crate::features) fn try_write_staged_quick_command_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        run_id: u64,
        input: StagedCommandInput,
    ) -> Result<(), StagedQuickCommandWriteError> {
        let previous = self.commands.macros.suppress_capture;
        self.commands.macros.suppress_capture = true;
        let result =
            self.try_write_staged_quick_command_input_impl(session_id, bytes, run_id, input);
        self.commands.macros.suppress_capture = previous;
        result
    }

    fn try_write_staged_quick_command_input_impl(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        run_id: u64,
        input: StagedCommandInput,
    ) -> Result<(), StagedQuickCommandWriteError> {
        self.ensure_terminal_input_allowed(session_id)?;
        if self.script_owns_terminal(session_id) {
            return Err("A script owns this terminal".into());
        }
        if !self.commands.owns_staged_quick_command(session_id, run_id) {
            return Err("quick command cancelled by newer input".into());
        }
        if let Some(state) = self.terminal.editing.sessions.get_mut(session_id) {
            state.suggestion_fill = None;
        }
        if input != StagedCommandInput::Text {
            let encoded = if input == StagedCommandInput::Bytes {
                bytes.to_vec()
            } else {
                self.encode_session_outgoing(session_id, bytes)?
            };
            self.write_session_raw_input_recorded_guarded_typed(session_id, &encoded)
        } else {
            if !bytes.is_empty() {
                self.mcp
                    .capabilities
                    .terminal_executions
                    .note_manual_takeover(session_id);
            }
            self.write_terminal_input_recorded_typed(session_id, bytes, None)
        }
    }

    fn write_guarded_terminal_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        // A normal user keystroke is an explicit handoff from automation.
        // Cancel capture before writing so marker bytes stay isolated.
        if !bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .note_manual_takeover(session_id);
        }
        self.write_terminal_input_recorded_impl(session_id, bytes, None)
    }

    pub(in crate::features) fn write_automated_terminal_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        command: Option<AutomatedCommand<'_>>,
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        if self.terminal.has_unsubmitted_input(session_id) {
            return Err("The terminal has unfinished input. No bytes were sent.".into());
        }
        if self.script_owns_terminal(session_id) {
            return Err("A script owns this terminal".into());
        }
        self.commands.cancel_staged_quick_command(session_id);
        let previous = self.commands.macros.suppress_capture;
        self.commands.macros.suppress_capture = true;
        let result = self.write_terminal_input_recorded_impl(session_id, bytes, command);
        self.commands.macros.suppress_capture = previous;
        result
    }

    pub(in crate::features) fn write_script_input(
        &mut self,
        run: u64,
        handle: &nyaterm_core::automation::SessionHandle,
        bytes: &[u8],
        sensitive: bool,
    ) -> Result<(), crate::features::commands::terminal_scripts::ScriptWriteError> {
        use crate::features::commands::terminal_scripts::ScriptWriteError;
        use nyaterm_automation_runtime::host::{AutomationError, ErrorKind};
        self.validate_script_lease(run, handle)
            .map_err(ScriptWriteError::Unavailable)?;
        if !bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .revoke_posix_shell_confirmation(&handle.id);
        }
        let failed = || {
            ScriptWriteError::Unavailable(AutomationError::new(
                ErrorKind::Host,
                "Script terminal input failed",
            ))
        };
        if sensitive {
            let encoded = zeroize::Zeroizing::new(
                self.encode_session_outgoing(&handle.id, bytes)
                    .map_err(|_| failed())?,
            );
            match self.session.manager().write(&handle.id, &encoded) {
                Ok(()) => {}
                Err(error) if error.is_backpressure() => {
                    return Err(ScriptWriteError::Backpressure);
                }
                Err(_) => return Err(failed()),
            }
            self.invalidate_terminal_shell_evidence_after_input(&handle.id, bytes);
            self.commands.mark_completion_sensitive(&handle.id);
            if !bytes.is_empty() {
                self.terminal.cancel_pending_automatic_input(&handle.id);
            }
            if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
                self.commands.complete_completion_submission(&handle.id);
            }
            return Ok(());
        }
        let previous = self.commands.macros.suppress_capture;
        self.commands.macros.suppress_capture = true;
        let result = self.write_terminal_input_recorded_typed(&handle.id, bytes, None);
        self.commands.macros.suppress_capture = previous;
        result.map_err(|error| match error {
            StagedQuickCommandWriteError::Backpressure => ScriptWriteError::Backpressure,
            _ => failed(),
        })
    }

    pub(in crate::features) fn write_trigger_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), StagedQuickCommandWriteError> {
        if !bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .revoke_posix_shell_confirmation(session_id);
        }
        let previous = self.commands.macros.suppress_capture;
        self.commands.macros.suppress_capture = true;
        let result = self.write_terminal_input_recorded_typed(session_id, bytes, None);
        self.commands.macros.suppress_capture = previous;
        result
    }

    pub(in crate::features) fn record_automated_terminal_command(
        &self,
        session_id: &str,
        command: AutomatedCommand<'_>,
    ) {
        let policy = self.recording.writer().capture_policy(session_id);
        if policy.mode != nyaterm_recording::recording::RecordingMode::Transcript {
            return;
        }
        let sensitive = self.recording_input_is_sensitive(session_id);
        // The terminal adds the command separately. Mirror only the command shown in
        // the AI block, without recording the wrapper, preview or terminal styling.
        let command = if command.display != CommandDisplay::Silent {
            visible_command_echo(command.text, sensitive, command.display)
        } else {
            (policy.include_input && !sensitive).then(|| command.text.to_owned())
        };
        let (input, echo) = if policy.include_input {
            (command, None)
        } else {
            (None, command)
        };
        self.terminal.submit_execution_recording(
            session_id,
            ExecutionRecordingEvent::Boundary { command: input },
        );
        if let Some(echo) = echo {
            self.terminal.submit_execution_recording(
                session_id,
                ExecutionRecordingEvent::Output(format!("{echo}\n")),
            );
        }
    }

    fn invalidate_terminal_shell_evidence_after_input(&mut self, session_id: &str, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.mcp
            .capabilities
            .terminal_executions
            .invalidate_posix_marker_prompt(session_id);
        if let Some(view) = self.terminal.view.views.get_mut(session_id) {
            // The last prompt cannot authorize another write while input is in flight.
            view.invalidate_shell_evidence();
        }
    }

    fn write_terminal_input_recorded_impl(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        command: Option<AutomatedCommand<'_>>,
    ) -> Result<(), String> {
        self.write_terminal_input_recorded_typed(session_id, bytes, command)
            .map_err(StagedQuickCommandWriteError::message)
    }

    fn write_terminal_input_recorded_typed(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        command: Option<AutomatedCommand<'_>>,
    ) -> Result<(), StagedQuickCommandWriteError> {
        self.ensure_terminal_input_allowed(session_id)?;
        if self.security.screen_locked() {
            return Err("screen locked".to_string().into());
        }
        let sensitive = self.recording_input_is_sensitive(session_id);
        // Charset-encode paste/typed text; pure ASCII CSI/mouse reports pass through.
        if sensitive {
            self.commands.mark_completion_sensitive(session_id);
        }
        let submits = bytes.contains(&b'\r') || bytes.contains(&b'\n');
        if submits {
            let confirmed = self
                .terminal
                .editing
                .sessions
                .get(session_id)
                .is_some_and(|state| {
                    !state.awaiting_snapshot
                        && state.model.phase == nyaterm_core::terminal::editing::EditPhase::Ready
                        && state.mapping.is_some()
                        && state.allows_editing()
                });
            self.commands
                .mark_completion_confirmed(session_id, confirmed);
        }
        let disposition = terminal_wire_write_disposition(TerminalWireWriteKind::LogicalInput);
        // Only the confirmed shell edit model excludes prompts and stale screen text.
        let macro_line = (matches!(bytes, b"\r" | b"\n" | b"\r\n") && !sensitive)
            .then(|| {
                self.terminal
                    .editing
                    .sessions
                    .get(session_id)
                    .filter(|state| state.confirmed_input_at_end() && state.allows_editing())
                    .map(|state| state.model.input.value.clone())
            })
            .flatten();
        let terminal_line = (bytes == b"\r" || bytes == b"\n")
            .then(|| self.read_terminal_input_line_for_session(session_id))
            .flatten();
        let encoded = if disposition.encode_session_charset {
            self.encode_session_outgoing_cow(session_id, bytes)?
        } else {
            Cow::Borrowed(bytes)
        };
        if let Err(error) = self.session.manager().write(session_id, &encoded) {
            if error.is_backpressure() {
                return Err(StagedQuickCommandWriteError::Backpressure);
            }
            let error = self.terminal_session_write_error_text(session_id, error);
            self.record_terminal_session_write_failure(session_id, "input", &error);
            return Err(error.into());
        }
        if command.is_none() {
            self.terminal.editing.note_accepted_input(session_id, bytes);
        }
        self.invalidate_terminal_shell_evidence_after_input(session_id, bytes);
        if !bytes.is_empty() {
            self.terminal.cancel_pending_automatic_input(session_id);
        }
        self.record_macro_input(session_id, bytes, macro_line.as_deref(), sensitive);
        if submits {
            self.commands.complete_completion_submission(session_id);
        }
        if submits && self.session.active_id() == Some(session_id) {
            // Covers typed Enter, paste, and autofill through the shared write path.
            self.terminal.assist.credential_prompt_awaiting_output = true;
        }
        let policy = self.recording.writer().capture_policy(session_id);
        if let Some(command) = command {
            if matches!(
                policy.mode,
                nyaterm_recording::recording::RecordingMode::Raw
                    | nyaterm_recording::recording::RecordingMode::Asciicast
            ) {
                if policy.include_input && !sensitive {
                    self.recording
                        .write_raw_input(session_id, encoded.into_owned());
                }
            } else {
                self.record_automated_terminal_command(session_id, command);
            }
            return Ok(());
        }
        if disposition.record_logical_input && policy.include_input && !sensitive {
            if matches!(
                policy.mode,
                nyaterm_recording::recording::RecordingMode::Raw
                    | nyaterm_recording::recording::RecordingMode::Asciicast
            ) {
                self.recording
                    .write_raw_input(session_id, encoded.into_owned());
                return Ok(());
            }
            if let Some(line) = terminal_line {
                self.recording
                    .resync_input_line(session_id.to_string(), line);
            }
            self.recording
                .write_input(session_id.to_string(), bytes.to_vec());
        }
        Ok(())
    }

    /// Write already-encoded/raw bytes to a live session and mirror the exact
    /// bytes into the session recording buffer.
    pub(in crate::features) fn write_session_raw_input_recorded(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        self.cancel_script_for_manual_input(session_id);
        self.commands.cancel_staged_quick_command(session_id);
        self.write_session_raw_input_recorded_guarded(session_id, bytes)
    }

    /// The staged writer has already checked ownership and must not cancel itself.
    fn write_session_raw_input_recorded_guarded(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.write_session_raw_input_recorded_guarded_typed(session_id, bytes)
            .map_err(StagedQuickCommandWriteError::message)
    }

    fn write_session_raw_input_recorded_guarded_typed(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), StagedQuickCommandWriteError> {
        self.ensure_terminal_input_allowed(session_id)?;
        if !bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .note_manual_takeover(session_id);
        }
        if self.security.screen_locked() {
            return Err("screen locked".to_string().into());
        }
        let disposition = terminal_wire_write_disposition(TerminalWireWriteKind::RawInput);
        debug_assert!(!disposition.encode_session_charset);
        if let Err(error) = self.session.manager().write_raw(session_id, bytes) {
            if error.is_backpressure() {
                return Err(StagedQuickCommandWriteError::Backpressure);
            }
            let error = self.terminal_session_write_error_text(session_id, error);
            self.record_terminal_session_write_failure(session_id, "raw input", &error);
            return Err(error.into());
        }
        self.terminal.editing.note_accepted_input(session_id, bytes);
        self.invalidate_terminal_shell_evidence_after_input(session_id, bytes);
        if !bytes.is_empty() {
            self.terminal.cancel_pending_automatic_input(session_id);
        }
        if disposition.record_raw_input
            && self
                .recording
                .writer()
                .capture_policy(session_id)
                .include_input
            && !self.recording_input_is_sensitive(session_id)
        {
            self.recording
                .write_raw_input(session_id.to_string(), bytes.to_vec());
        }
        Ok(())
    }

    /// Write secret user input without recording, history, suggestion tracking,
    /// or sync-input fanout. The payload still follows the session charset.
    pub(in crate::features) fn write_macro_sensitive_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        run_id: u64,
    ) -> Result<(), StagedQuickCommandWriteError> {
        self.ensure_terminal_input_allowed(session_id)?;
        if self.script_owns_terminal(session_id) {
            return Err("A script owns this terminal".into());
        }
        if self.security.screen_locked()
            || !self.commands.staged.owns(session_id, run_id)
            || self
                .mcp
                .capabilities
                .terminal_executions
                .capturing(session_id)
        {
            return Err("macro input unavailable".into());
        }
        let encoded = zeroize::Zeroizing::new(self.encode_session_outgoing(session_id, bytes)?);
        match self.session.manager().write(session_id, &encoded) {
            Ok(()) => {
                self.invalidate_terminal_shell_evidence_after_input(session_id, bytes);
                self.commands.mark_completion_sensitive(session_id);
                if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
                    self.commands.complete_completion_submission(session_id);
                }
                Ok(())
            }
            Err(error) if error.is_backpressure() => {
                Err(StagedQuickCommandWriteError::Backpressure)
            }
            Err(_) => Err("macro input failed".into()),
        }
    }

    pub(in crate::features) fn write_session_sensitive_input(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        self.cancel_script_for_manual_input(session_id);
        self.commands.cancel_staged_quick_command(session_id);
        if !bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .note_manual_takeover(session_id);
        }
        if self.security.screen_locked() {
            return Err("screen locked".to_string());
        }
        self.commands.mark_completion_sensitive(session_id);
        let disposition = terminal_wire_write_disposition(TerminalWireWriteKind::SensitiveInput);
        debug_assert!(disposition.encode_session_charset);
        debug_assert!(!disposition.record_logical_input);
        debug_assert!(!disposition.record_raw_input);
        debug_assert!(!disposition.allow_command_history);
        let encoded = self.encode_session_outgoing(session_id, bytes)?;
        self.session
            .manager()
            .write(session_id, &encoded)
            .map_err(|error| self.terminal_session_write_error_text(session_id, error))?;
        self.invalidate_terminal_shell_evidence_after_input(session_id, bytes);
        if !bytes.is_empty() {
            self.terminal.cancel_pending_automatic_input(session_id);
        }
        if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
            self.commands.complete_completion_submission(session_id);
        }
        self.record_macro_input(session_id, bytes, None, true);
        Ok(())
    }

    pub(in crate::features) fn send_sensitive_input_to_active_session(
        &mut self,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let Some(session_id) = self.session.active_id_owned() else {
            return false;
        };
        self.send_sensitive_input_to_session(&session_id, &bytes, cx)
    }

    /// Explicit target adapter for secret fills whose authorization survives asynchronous work.
    pub(in crate::features) fn send_sensitive_input_to_session(
        &mut self,
        session_id: &str,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> bool {
        if bytes.is_empty() || self.session.is_disconnected(session_id) {
            return false;
        }
        let is_terminal = self
            .session
            .session_info(session_id)
            .is_some_and(|session| {
                !matches!(
                    session.kind,
                    nyaterm_transport::SessionKind::Rdp
                        | nyaterm_transport::SessionKind::Vnc
                        | nyaterm_transport::SessionKind::Spice
                )
            });
        if !is_terminal {
            return false;
        }
        self.terminal.view.frame_pipeline.arm_output_event_wake();
        match self.write_session_sensitive_input(session_id, bytes) {
            Ok(()) => {
                self.arm_terminal_input_wake(cx);
                true
            }
            Err(error) => {
                self.security
                    .set_status(format!("sensitive terminal input failed: {error}"));
                cx.notify();
                false
            }
        }
    }

    /// Write bytes already prepared for the PTY while recording a separate
    /// logical input stream. Used when protocol framing (for example bracketed
    /// paste) should reach the session but not pollute input recordings.
    pub(in crate::features) fn write_session_wire_input_recorded_as(
        &mut self,
        session_id: &str,
        wire_bytes: &[u8],
        recording_bytes: &[u8],
    ) -> Result<(), String> {
        self.write_session_framed_input_recorded_as(session_id, wire_bytes, recording_bytes, false)
    }

    /// Literal framing must also bypass Telnet's typed-Enter normalization.
    pub(in crate::features) fn write_session_literal_wire_input_recorded_as(
        &mut self,
        session_id: &str,
        wire_bytes: &[u8],
        recording_bytes: &[u8],
    ) -> Result<(), String> {
        self.write_session_framed_input_recorded_as(session_id, wire_bytes, recording_bytes, true)
    }

    fn write_session_framed_input_recorded_as(
        &mut self,
        session_id: &str,
        wire_bytes: &[u8],
        recording_bytes: &[u8],
        literal: bool,
    ) -> Result<(), String> {
        self.ensure_terminal_input_allowed(session_id)?;
        self.cancel_script_for_manual_input(session_id);
        if let Some(state) = self.terminal.editing.sessions.get_mut(session_id) {
            state.suggestion_fill = None;
        }
        self.commands.cancel_staged_quick_command(session_id);
        if self.security.screen_locked() {
            return Err("screen locked".to_string());
        }
        if !wire_bytes.is_empty() {
            self.mcp
                .capabilities
                .terminal_executions
                .note_manual_takeover(session_id);
        }
        let disposition = terminal_wire_write_disposition(TerminalWireWriteKind::FramedInput);
        debug_assert!(!disposition.encode_session_charset);
        let result = if literal {
            self.session.manager().write_raw(session_id, wire_bytes)
        } else {
            self.session.manager().write(session_id, wire_bytes)
        };
        if let Err(error) =
            result.map_err(|error| self.terminal_session_write_error_text(session_id, error))
        {
            self.record_terminal_session_write_failure(session_id, "framed input", &error);
            return Err(error);
        }
        self.terminal
            .editing
            .note_accepted_input(session_id, wire_bytes);
        self.invalidate_terminal_shell_evidence_after_input(session_id, wire_bytes);
        if !wire_bytes.is_empty() {
            self.terminal.cancel_pending_automatic_input(session_id);
        }
        self.record_macro_paste(session_id, recording_bytes);
        if disposition.record_logical_input
            && self
                .recording
                .writer()
                .capture_policy(session_id)
                .include_input
            && !self.recording_input_is_sensitive(session_id)
        {
            let policy = self.recording.writer().capture_policy(session_id);
            if policy.include_input {
                if matches!(
                    policy.mode,
                    nyaterm_recording::recording::RecordingMode::Raw
                        | nyaterm_recording::recording::RecordingMode::Asciicast
                ) {
                    self.recording
                        .write_raw_input(session_id, wire_bytes.to_vec());
                } else {
                    self.recording
                        .write_input(session_id, recording_bytes.to_vec());
                }
            }
        }
        Ok(())
    }

    /// Write terminal-emulator protocol bytes (DSR/OSC/Kitty replies, focus
    /// reports) without marking them as user input in recordings.
    pub(in crate::features) fn write_session_protocol_response(
        &mut self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        let disposition = terminal_wire_write_disposition(TerminalWireWriteKind::ProtocolResponse);
        debug_assert!(!disposition.encode_session_charset);
        debug_assert!(!disposition.record_logical_input);
        debug_assert!(!disposition.record_raw_input);
        debug_assert!(!disposition.allow_command_history);
        if let Err(error) = self
            .session
            .manager()
            .write_raw(session_id, bytes)
            .map_err(|error| self.terminal_session_write_error_text(session_id, error))
        {
            self.record_terminal_session_write_failure(session_id, "protocol response", &error);
            return Err(error);
        }
        Ok(())
    }

    fn terminal_session_write_error_text(
        &self,
        session_id: &str,
        error: nyaterm_transport::SessionError,
    ) -> String {
        if self
            .session
            .session_info(session_id)
            .is_some_and(|session| session.kind == nyaterm_transport::SessionKind::AdbShell)
        {
            nyaterm_i18n::t!("android.errors.inputFailed").into_owned()
        } else {
            error.to_string()
        }
    }

    fn record_terminal_session_write_failure(
        &mut self,
        session_id: &str,
        context: &str,
        error: &str,
    ) {
        tracing::warn!(
            diagnostic = "session_write_failed",
            session_id = %session_id,
            context,
            "terminal session write failed"
        );
        if session_id.is_empty() {
            return;
        }
        let log = if self
            .session
            .session_info(session_id)
            .is_some_and(|session| session.kind == nyaterm_transport::SessionKind::AdbShell)
        {
            format!(
                "\n# {}: {error}\n",
                nyaterm_i18n::t!("sessionNotice.writeFailed")
            )
        } else {
            terminal_session_write_failure_log(context, error)
        };
        self.recording
            .write_local_message(session_id.to_string(), log.clone());
        self.publish_session_notice(
            session_id,
            crate::features::session::notices::SessionNoticeKind::WriteFailed {
                context: context.to_string(),
                error: terminal_session_write_failure_safe_text(error),
            },
        );
    }

    /// Encode UTF-8 host input for the session wire charset (UTF-8/GBK/…).
    pub(in crate::features) fn encode_session_outgoing(
        &self,
        session_id: &str,
        bytes: &[u8],
    ) -> Result<Vec<u8>, String> {
        self.encode_session_outgoing_cow(session_id, bytes)
            .map(Cow::into_owned)
    }

    fn encode_session_outgoing_cow<'a>(
        &self,
        session_id: &str,
        bytes: &'a [u8],
    ) -> Result<Cow<'a, [u8]>, String> {
        let label = self.session_encoding_label(session_id);
        let encoding = nyaterm_core::character_encoding::CharacterEncoding::parse(label)
            .map_err(crate::features::terminal::encoding_error_text)?;
        let text = std::str::from_utf8(bytes).map_err(|_| {
            crate::features::terminal::encoding_error_text(
                nyaterm_core::character_encoding::EncodingError::InvalidUtf8Input,
            )
        })?;
        encoding
            .encode_cow(text)
            .map_err(crate::features::terminal::encoding_error_text)
    }

    pub(in crate::features) fn effective_session_encoding(&self, session_id: &str) -> String {
        self.session_encoding_label(session_id).to_owned()
    }

    fn session_encoding_label(&self, session_id: &str) -> &str {
        self.session
            .metadata(session_id)
            .and_then(|metadata| metadata.effective_encoding())
            .or_else(|| {
                self.terminal
                    .view
                    .views
                    .get(session_id)
                    .map(|view| view.screen.encoding_label())
            })
            .unwrap_or_else(|| &self.settings.summary().interaction_default_encoding)
    }

    /// Reapply effective encodings; the global default only affects future sessions.
    pub(in crate::features) fn sync_terminal_encodings_from_settings(&mut self) {
        let label = self.settings.summary().interaction_default_encoding.clone();
        if let Err(error) = self.terminal.view.screen.set_encoding(&label) {
            tracing::warn!(%error, "terminal encoding configuration rejected");
        }
        if let Err(error) = self.terminal.view.output_decoder.set_encoding(&label) {
            tracing::warn!(%error, "terminal encoding configuration rejected");
        }
        let session_encodings = self
            .session
            .metadata_entries()
            .filter_map(|(session_id, metadata)| {
                metadata
                    .effective_encoding()
                    .map(|encoding| (session_id.to_string(), encoding.to_string()))
            })
            .collect::<std::collections::HashMap<_, _>>();
        for (session_id, view) in &mut self.terminal.view.views {
            if let Some(encoding) = session_encodings.get(session_id) {
                view.set_encoding(encoding);
            }
        }
        self.sync_session_event_bridge_config();
    }

    pub(in crate::features) fn ensure_terminal_focus_reporting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.terminal.input.focus_subscriptions.is_empty() {
            return;
        }
        let focus_in = cx.on_focus_in(&self.terminal.input.focus, window, |this, _window, cx| {
            this.report_terminal_focus(true, cx);
        });
        let focus_out = cx.on_focus_out(
            &self.terminal.input.focus,
            window,
            |this, _event, _window, cx| {
                this.report_terminal_focus(false, cx);
            },
        );
        self.terminal.input.focus_subscriptions = vec![focus_in, focus_out];
    }

    pub(in crate::features) fn report_terminal_focus(
        &mut self,
        focused: bool,
        cx: &mut Context<Self>,
    ) {
        if focused && self.security.screen_locked() {
            return;
        }
        self.terminal.input.focus_active = focused;
        if !focused {
            self.clear_terminal_composition(cx);
            if let Some(view) = self
                .session
                .active_id()
                .and_then(|id| self.terminal.view.views.get_mut(id))
            {
                view.tab_action_pressed = false;
            }
        }
        let Some(session_id) = self.session.active_id_owned() else {
            return;
        };
        if self.write_terminal_focus_report_to_session(&session_id, focused) {
            cx.notify();
        }
    }

    /// Send a DECSET 1004 focus report to a specific session when that session
    /// has enabled focus reporting. Protocol traffic is not command history.
    pub(in crate::features) fn write_terminal_focus_report_to_session(
        &mut self,
        session_id: &str,
        focused: bool,
    ) -> bool {
        if focused && self.security.screen_locked() {
            return false;
        }
        if self.session.is_disconnected(session_id) {
            return false;
        }
        if !self
            .terminal_protocol_state_for_session(session_id)
            .focus_reporting
        {
            return false;
        }
        let bytes = nyaterm_terminal::TerminalScreen::encode_focus_report(focused);
        self.write_session_protocol_response(session_id, &bytes)
            .is_ok()
    }

    pub(in crate::features) fn sync_terminal_cell_metrics_to_screens(&mut self) {
        let (width, height) = self.terminal_cell_size();
        let width = width.round().clamp(1.0, 512.0) as u16;
        let height = height.round().clamp(1.0, 512.0) as u16;
        self.terminal.view.screen.set_cell_metrics(width, height);
        for view in self.terminal.view.views.values_mut() {
            view.screen.set_cell_metrics(width, height);
        }
    }

    pub(in crate::features) fn send_terminal_input_to_session(
        &mut self,
        session_id: String,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> bool {
        if bytes.is_empty() {
            return false;
        }
        if self.session.is_disconnected(&session_id) {
            if self.set_terminal_status_if_changed(
                "session disconnected — reconnect before sending".to_string(),
            ) {
                cx.notify();
            }
            return false;
        }
        self.terminal.view.frame_pipeline.arm_output_event_wake();

        match self.write_session_input_recorded(&session_id, &bytes) {
            Ok(()) => {
                self.record_command_history_from_bytes(Some(&session_id), &bytes);
                let terminal_status_changed =
                    self.set_terminal_status_if_changed(format!("sent {} byte(s)", bytes.len()));
                self.arm_terminal_input_wake(cx);
                if terminal_status_changed {
                    cx.notify();
                }
                true
            }
            Err(error) => {
                if self.set_terminal_status_if_changed(format!("input failed: {error}")) {
                    cx.notify();
                }
                false
            }
        }
    }

    pub(in crate::features) fn set_terminal_status_if_changed(
        &mut self,
        status: impl Into<String>,
    ) -> bool {
        let status = status.into();
        if !terminal_status_changed(&self.shell.status(), status.as_str()) {
            return false;
        }
        self.shell.set_status(status);
        true
    }

    pub(in crate::features) fn terminal_key_mode_for_session(
        &self,
        session_id: Option<&str>,
    ) -> TerminalKeyMode {
        let (
            application_cursor,
            application_keypad,
            kitty_keyboard_disambiguate,
            kitty_keyboard_report_event_types,
            kitty_keyboard_report_alternate_keys,
            kitty_keyboard_report_all_keys_as_esc,
            kitty_keyboard_report_associated_text,
        ) = if let Some(session_id) = session_id {
            self.terminal
                .view
                .views
                .get(session_id)
                .map(|view| {
                    let protocol = view.protocol_state;
                    (
                        protocol.application_cursor_keys,
                        protocol.application_keypad,
                        protocol.kitty_keyboard_disambiguate,
                        protocol.kitty_keyboard_report_event_types,
                        protocol.kitty_keyboard_report_alternate_keys,
                        protocol.kitty_keyboard_report_all_keys_as_esc,
                        protocol.kitty_keyboard_report_associated_text,
                    )
                })
                .unwrap_or((false, false, false, false, false, false, false))
        } else {
            (
                self.terminal.view.screen.application_cursor_keys(),
                self.terminal.view.screen.application_keypad(),
                self.terminal.view.screen.kitty_keyboard_disambiguate(),
                self.terminal
                    .view
                    .screen
                    .kitty_keyboard_report_event_types(),
                self.terminal
                    .view
                    .screen
                    .kitty_keyboard_report_alternate_keys(),
                self.terminal
                    .view
                    .screen
                    .kitty_keyboard_report_all_keys_as_esc(),
                self.terminal
                    .view
                    .screen
                    .kitty_keyboard_report_associated_text(),
            )
        };
        TerminalKeyMode {
            application_cursor,
            application_keypad,
            kitty_keyboard_disambiguate,
            kitty_keyboard_report_event_types,
            kitty_keyboard_report_alternate_keys,
            kitty_keyboard_report_all_keys_as_esc,
            kitty_keyboard_report_associated_text,
            kitty_keyboard_caps_lock: false,
            alt_as_meta: self.settings.summary().interaction_alt_as_meta,
        }
    }

    pub(in crate::features) fn terminal_key_bytes_for_event_for_session(
        &self,
        session_id: Option<&str>,
        event: &KeyDownEvent,
    ) -> Option<Vec<u8>> {
        self.terminal_key_press_bytes(session_id, event, gpui::Capslock::default())
    }

    fn terminal_key_press_bytes(
        &self,
        session_id: Option<&str>,
        event: &KeyDownEvent,
        capslock: gpui::Capslock,
    ) -> Option<Vec<u8>> {
        let mut mode = self.terminal_key_mode_for_session(session_id);
        mode.kitty_keyboard_caps_lock = capslock.on;
        terminal_key_bytes_for_mode(event, mode)
    }

    pub(in crate::features) fn terminal_should_defer_key_text_to_input_handler(
        &self,
        event: &KeyDownEvent,
    ) -> bool {
        terminal_should_defer_key_text_to_input_handler_for_state(
            self.terminal.input.ime.text(),
            event,
        )
    }

    pub(in crate::features::terminal) fn terminal_prefers_option_text(
        &self,
        keystroke: &gpui::Keystroke,
        cx: &gpui::App,
    ) -> bool {
        cx.platform_info().is_mac()
            && terminal_option_text_input(
                keystroke,
                self.settings.summary().interaction_alt_as_meta,
            )
    }

    fn terminal_key_release_bytes(
        &self,
        session_id: Option<&str>,
        event: &KeyUpEvent,
        capslock: gpui::Capslock,
    ) -> Option<Vec<u8>> {
        let mut mode = self.terminal_key_mode_for_session(session_id);
        mode.kitty_keyboard_caps_lock = capslock.on;
        terminal_key_release_bytes_with_mode(event, mode)
    }
}

pub(super) fn terminal_key_bytes_for_mode(
    event: &KeyDownEvent,
    mode: TerminalKeyMode,
) -> Option<Vec<u8>> {
    // Prefer structured CSI for modified arrows (Ctrl/Alt) from terminal_key_bytes.
    if let Some(bytes) = terminal_key_bytes_with_mode(event, mode) {
        return Some(bytes);
    }
    // Preserve legacy Alt word operations outside macOS. On macOS, disabling
    // Meta reserves Option text (including b/f/d) for native composition.
    if !cfg!(target_os = "macos")
        && event.keystroke.modifiers.alt
        && !event.keystroke.modifiers.control
        && !event.keystroke.modifiers.platform
        && !event.keystroke.modifiers.function
        && !event.keystroke.modifiers.shift
    {
        let key = event.keystroke.key.as_str();
        if matches!(key, "b" | "B" | "f" | "F" | "d" | "D") {
            return Some(vec![0x1b, key.as_bytes()[0].to_ascii_lowercase()]);
        }
        if let Some(input) = event.keystroke.key_char.as_deref()
            && input.len() == 1
        {
            let ch = input.chars().next().unwrap();
            if matches!(ch, 'b' | 'B' | 'f' | 'F' | 'd' | 'D') {
                return Some(vec![0x1b, ch.to_ascii_lowercase() as u8]);
            }
        }
    }
    None
}

pub(super) fn terminal_option_text_input(keystroke: &gpui::Keystroke, alt_as_meta: bool) -> bool {
    let modifiers = keystroke.modifiers;
    if alt_as_meta
        || !modifiers.alt
        || modifiers.control
        || modifiers.platform
        || modifiers.function
    {
        return false;
    }
    match keystroke
        .key_char
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        Some(text) => text.chars().all(|ch| !ch.is_control()),
        // Dead keys may have no text until AppKit starts composition. Keep
        // navigation/editing keys in the terminal's existing encoding path.
        None => {
            let mut chars = keystroke.key.chars();
            chars.next().is_some_and(|ch| !ch.is_control()) && chars.next().is_none()
        }
    }
}

pub(super) fn terminal_should_defer_key_text_to_input_handler_for_state(
    marked_text: &str,
    event: &KeyDownEvent,
) -> bool {
    if !event
        .keystroke
        .modifiers
        .is_subset_of(&gpui::Modifiers::shift())
    {
        return false;
    }
    if !marked_text.is_empty() {
        return true;
    }
    event.keystroke.key_char.as_deref().is_some_and(|input| {
        !input.is_empty() && input.chars().all(|ch| !ch.is_control()) && !input.is_ascii()
    })
}

pub(super) fn terminal_status_changed(current: &str, next: &str) -> bool {
    current != next
}

#[allow(clippy::too_many_arguments)]
fn log_slow_terminal_input_diagnostic(
    kind: &'static str,
    byte_count: usize,
    synced: usize,
    failed: usize,
    total_duration: Duration,
    encode_duration: Duration,
    write_duration: Duration,
    suggestion_duration: Duration,
    history_duration: Duration,
    notify_duration: Duration,
) {
    if total_duration < TERMINAL_INPUT_SLOW_THRESHOLD {
        return;
    }
    tracing::warn!(
        diagnostic = "terminal_input_slow",
        kind,
        byte_count,
        synced,
        failed,
        total_us = total_duration.as_micros(),
        encode_us = encode_duration.as_micros(),
        write_us = write_duration.as_micros(),
        suggestion_us = suggestion_duration.as_micros(),
        history_us = history_duration.as_micros(),
        notify_us = notify_duration.as_micros(),
        "slow terminal input path"
    );
}
