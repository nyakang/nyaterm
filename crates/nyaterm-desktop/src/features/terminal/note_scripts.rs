//! Explicit single-terminal input. Never route through active-tab or broadcast input.
use gpui::Context;
use nyaterm_core::completion::types::ShellDialect;
use nyaterm_core::terminal::editing::EditPhase;
use nyaterm_core::terminal::script::{ScriptEnvironment, normalize_script};
use nyaterm_i18n::t;
use nyaterm_transport::SessionKind;

use crate::features::NyaTermApp;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::features) struct NoteTerminalTarget {
    pub session_id: String,
    pub instance: u64,
    pub label: String,
    pub details: String,
}

fn compact_target_name(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() <= 24 {
        name
    } else {
        format!("{}…", name.chars().take(23).collect::<String>())
    }
}

fn distinguish_target_labels(targets: &mut [NoteTerminalTarget]) {
    let mut counts = std::collections::HashMap::new();
    for target in targets.iter() {
        *counts.entry(target.label.clone()).or_insert(0) += 1;
    }
    for target in targets {
        if counts[&target.label] > 1 {
            target.label = format!("{} · #{}", target.label, target.instance);
        }
    }
}

pub(in crate::features) struct NoteTerminalInput {
    pub environment: Option<ScriptEnvironment>,
    pub bracketed: bool,
}

impl NyaTermApp {
    pub(in crate::features) fn note_terminal_targets(&self) -> Vec<NoteTerminalTarget> {
        let mut targets: Vec<_> = self
            .session
            .ordered_sessions()
            .into_iter()
            .filter(|session| !self.shell.session_tab_is_hidden(&session.id))
            .filter_map(|session| {
                if !matches!(
                    session.kind,
                    SessionKind::Ssh
                        | SessionKind::LocalPty
                        | SessionKind::Mosh
                        | SessionKind::Et
                        | SessionKind::Telnet
                        | SessionKind::AdbShell
                ) {
                    return None;
                }
                if !self.send_command_session_available(&session.id) {
                    return None;
                }
                let instance = self.session.input_instance(&session.id)?;
                let endpoint = self.session.endpoint(&session.id).unwrap_or_default();
                let name = self.session.display_name(&session.id).unwrap_or_default();
                Some(NoteTerminalTarget {
                    label: compact_target_name(if name.trim().is_empty() {
                        &endpoint
                    } else {
                        &name
                    }),
                    details: format!("{name}\n{endpoint}\n{}", session.id),
                    session_id: session.id,
                    instance,
                })
            })
            .collect();
        distinguish_target_labels(&mut targets);
        targets
    }

    pub(in crate::features) fn note_target_live(&self, target: &NoteTerminalTarget) -> bool {
        !self.shell.session_tab_is_hidden(&target.session_id)
            && self.send_command_session_available(&target.session_id)
            && self.session.input_instance(&target.session_id) == Some(target.instance)
    }

    pub(in crate::features) fn note_terminal_input(
        &self,
        target: &NoteTerminalTarget,
    ) -> Result<NoteTerminalInput, String> {
        let id = &target.session_id;
        if self.security.screen_locked() || !self.note_target_live(target) {
            return Err(t!("notes.runTargetUnavailable").to_string());
        }
        let environment = match self.command_suggestion_context(id).dialect {
            ShellDialect::Bash | ShellDialect::Zsh => Some(ScriptEnvironment::Posix),
            ShellDialect::Fish => Some(ScriptEnvironment::Fish),
            ShellDialect::PowerShell => Some(ScriptEnvironment::PowerShell),
            ShellDialect::Cmd => return Err(t!("notes.runUnsupportedShell").to_string()),
            ShellDialect::Unknown => None,
        };
        Ok(NoteTerminalInput {
            environment,
            bracketed: self.session_bracketed_paste(id),
        })
    }

    pub(in crate::features) fn send_note_terminal_input(
        &mut self,
        target: &NoteTerminalTarget,
        text: &str,
        execute: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let current = self.note_terminal_input(target)?;
        if !current.bracketed && ((!execute && text.contains(['\r', '\n'])) || text.contains('\t'))
        {
            return Err(t!("notes.runInsertUnavailable").to_string());
        }
        // The original script was bounded during planning. Encoded envelopes may
        // be larger; reject controls here without applying the source-size limit.
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return Err(t!("notes.runInvalidScript").to_string());
        }
        if !execute {
            normalize_script(text).map_err(|_| t!("notes.runInvalidScript").to_string())?;
        }
        let id = &target.session_id;
        let mut wire = self.wrap_terminal_paste_bytes_for_session(id, text)?;
        if execute {
            wire.extend(self.encode_session_outgoing(id, b"\r")?);
        }
        self.write_session_wire_input_recorded_as(id, &wire, text.as_bytes())?;
        if let Some(state) = self.terminal.editing.sessions.get_mut(id) {
            if current.bracketed {
                nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                    &mut state.model.input,
                    "\x1b[200~",
                );
            }
            nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                &mut state.model.input,
                text,
            );
            if current.bracketed {
                nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                    &mut state.model.input,
                    "\x1b[201~",
                );
            }
            if execute {
                nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                    &mut state.model.input,
                    "\r",
                );
            }
            state.model.version = state.model.version.wrapping_add(1);
            state.model.phase = EditPhase::Uncertain;
            state.awaiting_snapshot = true;
            state.mapping = None;
            state.file_context.invalidate();
            state.suggestion_fill = None;
        }
        self.terminal
            .view
            .frame_pipeline
            .note_command_input(id.clone(), None);
        self.terminal.view.frame_pipeline.arm_event_wakes();
        cx.notify();
        Ok(())
    }

    /// Device CLIs such as RouterOS reject `;`/`&&` chaining and cannot run a
    /// child shell, so send each line as typed input followed by Enter. Never
    /// use bracketed paste here: every line must be submitted on its own.
    pub(in crate::features) fn send_note_terminal_lines(
        &mut self,
        target: &NoteTerminalTarget,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let id = &target.session_id;
        if self.security.screen_locked() || !self.note_target_live(target) {
            return Err(t!("notes.runTargetUnavailable").to_string());
        }
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return Err(t!("notes.runInvalidScript").to_string());
        }
        let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
        if lines.is_empty() {
            return Err(t!("notes.runInvalidScript").to_string());
        }
        for line in &lines {
            let mut wire = self.encode_session_outgoing(id, line.as_bytes())?;
            wire.extend(self.encode_session_outgoing(id, b"\r")?);
            self.write_session_wire_input_recorded_as(id, &wire, line.as_bytes())?;
        }
        if let Some(state) = self.terminal.editing.sessions.get_mut(id) {
            for line in &lines {
                nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                    &mut state.model.input,
                    line,
                );
                nyaterm_core::terminal::input_tracker::apply_terminal_input_data_in_place(
                    &mut state.model.input,
                    "\r",
                );
            }
            state.model.version = state.model.version.wrapping_add(1);
            state.model.phase = EditPhase::Uncertain;
            state.awaiting_snapshot = true;
            state.mapping = None;
            state.file_context.invalidate();
            state.suggestion_fill = None;
        }
        self.terminal
            .view
            .frame_pipeline
            .note_command_input(id.clone(), None);
        self.terminal.view.frame_pipeline.arm_event_wakes();
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
