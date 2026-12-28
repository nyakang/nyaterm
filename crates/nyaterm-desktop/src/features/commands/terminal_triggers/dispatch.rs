use std::time::{Duration, Instant};

use gpui::{AppContext as _, Context, KeyDownEvent, Keystroke, Modifiers};
use nyaterm_core::quick_command_script::plan_quick_command;
use nyaterm_core::terminal_macro::trigger::{TriggerAction, TriggerKey};
use nyaterm_ui::notification::{NyaNotificationKind, NyaNotificationWindowExt as _};

use crate::features::NyaTermApp;
use crate::features::commands::terminal_triggers::{
    TRIGGER_LOOP_MAX_FIRES, TRIGGER_LOOP_WINDOW, TriggerActivityEntry, TriggerActivityOutcome,
    TriggerTripInfo,
};

impl NyaTermApp {
    pub(in crate::features) fn handle_trigger_matched(
        &mut self,
        session_id: String,
        generation: u64,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.handle_trigger_matched_at(session_id, generation, rule_id, Instant::now(), cx);
    }

    pub(super) fn handle_trigger_matched_at(
        &mut self,
        session_id: String,
        generation: u64,
        rule_id: String,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() {
            return;
        }
        let current_generation = self
            .commands
            .triggers
            .sessions
            .get(&session_id)
            .map(|state| state.generation);
        if current_generation != Some(generation) {
            return;
        }
        if self.commands.triggers.muted_sessions.contains(&session_id)
            || self
                .commands
                .triggers
                .tripped_sessions
                .contains_key(&session_id)
        {
            return;
        }
        let Some(document) = self
            .commands
            .macros
            .catalog
            .macros
            .iter()
            .find(|item| item.id == rule_id)
            .cloned()
        else {
            return;
        };
        let Ok(trigger) = document.trigger_document() else {
            return;
        };
        if !trigger.enabled || trigger.validate().is_err() {
            return;
        }
        let connection_id = self
            .session
            .metadata(&session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref());
        if !trigger.scope.matches_connection(connection_id) {
            return;
        }

        let session_name = self
            .session
            .session_info(&session_id)
            .map(|info| info.name.clone())
            .unwrap_or_else(|| session_id.clone());

        if let Some(reason) = self.trigger_suppression_reason(&session_id, &trigger) {
            self.commands.triggers.push_activity(TriggerActivityEntry {
                session_id,
                session_name,
                rule_id,
                rule_name: document.name,
                outcome: TriggerActivityOutcome::Suppressed,
                detail: reason.into(),
                timestamp: now,
            });
            return;
        }

        // Cooldown and one-shot check.
        if let Some(state) = self.commands.triggers.sessions.get(&session_id) {
            if trigger.one_shot && state.one_shot_fired.contains(&rule_id) {
                return;
            }
            if trigger.cooldown_ms > 0
                && state
                    .last_fired
                    .get(&rule_id)
                    .is_some_and(|last| {
                        now.saturating_duration_since(*last)
                            < Duration::from_millis(trigger.cooldown_ms)
                    })
            {
                return;
            }
        }

        // Loop circuit breaker: trip if a session fires too many times in the sliding window.
        let tripped = {
            let state = self
                .commands
                .triggers
                .sessions
                .entry(session_id.clone())
                .or_default();
            while state
                .recent_fires
                .front()
                .is_some_and(|ts| now.saturating_duration_since(*ts) >= TRIGGER_LOOP_WINDOW)
            {
                state.recent_fires.pop_front();
            }
            state.recent_fires.len() >= TRIGGER_LOOP_MAX_FIRES
        };
        if tripped {
            self.commands.triggers.tripped_sessions.insert(
                session_id.clone(),
                TriggerTripInfo {
                    rule_name: document.name.clone(),
                },
            );
            self.commands.triggers.push_activity(TriggerActivityEntry {
                session_id: session_id.clone(),
                session_name: session_name.clone(),
                rule_id,
                rule_name: document.name.clone(),
                outcome: TriggerActivityOutcome::Tripped,
                detail: "loop_protection".into(),
                timestamp: now,
            });
            self.reconcile_session_triggers(&session_id);
            let message = rust_i18n::t!(
                "trigger.loopTrippedNotice",
                session = session_name,
                rule = document.name
            )
            .into_owned();
            self.shell.set_status(message.clone());
            self.push_main_window_notification(
                format!("trigger-tripped-{session_id}"),
                NyaNotificationKind::Warning,
                message,
                cx,
            );
            cx.notify();
            return;
        }

        let Some(payload) = self.encode_trigger_action(&session_id, &trigger.action) else {
            self.commands.triggers.push_activity(TriggerActivityEntry {
                session_id,
                session_name,
                rule_id,
                rule_name: document.name,
                outcome: TriggerActivityOutcome::Failed,
                detail: "unsupported_key".into(),
                timestamp: now,
            });
            return;
        };

        match self.write_trigger_input(&session_id, &payload) {
            Ok(()) => {
                let state = self
                    .commands
                    .triggers
                    .sessions
                    .entry(session_id.clone())
                    .or_default();
                state.last_fired.insert(rule_id.clone(), now);
                state.recent_fires.push_back(now);
                let mark_one_shot = trigger.one_shot;
                if mark_one_shot {
                    state.one_shot_fired.insert(rule_id.clone());
                }
                self.commands.triggers.push_activity(TriggerActivityEntry {
                    session_id: session_id.clone(),
                    session_name,
                    rule_id,
                    rule_name: document.name,
                    outcome: TriggerActivityOutcome::Sent,
                    detail: String::new(),
                    timestamp: now,
                });
                if mark_one_shot {
                    self.reconcile_session_triggers(&session_id);
                }
                cx.notify();
            }
            Err(_) => {
                self.commands.triggers.push_activity(TriggerActivityEntry {
                    session_id,
                    session_name,
                    rule_id,
                    rule_name: document.name,
                    outcome: TriggerActivityOutcome::Failed,
                    detail: "write_failed".into(),
                    timestamp: now,
                });
            }
        }
    }

    fn trigger_suppression_reason(
        &self,
        session_id: &str,
        trigger: &nyaterm_core::terminal_macro::trigger::TriggerDocument,
    ) -> Option<&'static str> {
        if !self.session_supports_terminal_triggers(session_id)
            || self.session.input_instance(session_id).is_none()
            || self.ensure_terminal_input_allowed(session_id).is_err()
        {
            return Some("unavailable");
        }
        if self.script_owns_terminal(session_id) {
            return Some("script_active");
        }
        if self
            .commands
            .macros
            .recording
            .as_ref()
            .is_some_and(|recording| recording.session == session_id)
            || self
                .commands
                .macros
                .running
                .as_ref()
                .is_some_and(|run| run.session == session_id)
        {
            return Some("macro_active");
        }
        if self.commands.staged.has_owner(session_id) {
            return Some("staged_active");
        }
        if self.mcp.capabilities.terminal_executions.busy(session_id) {
            return Some("mcp_active");
        }
        if self.xymodem_transfer_active(session_id) || self.trzsz_transfer_active(session_id) {
            return Some("transfer_active");
        }
        if trigger.ignore_alternate_screen && self.terminal.macro_alternate_screen(session_id) {
            return Some("alternate_screen");
        }
        None
    }

    pub(super) fn encode_trigger_action(
        &self,
        session_id: &str,
        action: &TriggerAction,
    ) -> Option<Vec<u8>> {
        match action {
            TriggerAction::SendText {
                text,
                append_enter,
                interpret_escapes,
            } => {
                if *interpret_escapes {
                    let chunks = plan_quick_command(text, *append_enter);
                    let mut bytes = Vec::new();
                    for chunk in chunks {
                        bytes.extend_from_slice(&chunk.bytes);
                    }
                    Some(bytes)
                } else {
                    let mut bytes = text.as_bytes().to_vec();
                    if *append_enter {
                        bytes.push(b'\r');
                    }
                    Some(bytes)
                }
            }
            TriggerAction::SendKey { key } => match key {
                TriggerKey::Space => Some(b" ".to_vec()),
                other => self.terminal_key_bytes_for_event_for_session(
                    Some(session_id),
                    &KeyDownEvent {
                        keystroke: Keystroke {
                            modifiers: Modifiers {
                                control: other.control(),
                                ..Default::default()
                            },
                            key: other.key_name().into(),
                            key_char: None,
                        },
                        is_held: false,
                        prefer_character_input: false,
                    },
                ),
            },
        }
    }

    fn push_main_window_notification(
        &self,
        key: String,
        kind: NyaNotificationKind,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(main) = self.shell.main_window() else {
            return;
        };
        cx.defer(move |cx| {
            let _ = cx.update_window(main.into(), |_, window, cx| {
                window.notify_operation(key, kind, message, cx);
            });
        });
    }
}
