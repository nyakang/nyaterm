use crate::features::NyaTermApp;
use gpui::{ClipboardItem, Context};
use nyaterm_core::terminal::dynamic_title::sanitize_dynamic_title;
use nyaterm_terminal::{TerminalClipboardLoad, TerminalEffects};

impl NyaTermApp {
    pub(super) fn write_terminal_pty_responses(
        &mut self,
        session_id: &str,
        responses: Vec<Vec<u8>>,
    ) {
        for response in responses {
            if response.is_empty() {
                continue;
            }
            if let Err(error) = self.write_session_protocol_response(session_id, &response) {
                self.shell
                    .set_status(format!("terminal response failed: {error}"));
                break;
            }
        }
    }
    pub(in crate::features) fn apply_terminal_effects(
        &mut self,
        session_id: &str,
        effects: TerminalEffects,
        command_running: bool,
        cx: &mut Context<Self>,
    ) {
        if effects.bell {
            self.request_terminal_bell(session_id, cx);
        }
        let mut pending_pty_writes = effects.pty_write;
        let mut clipboard_store = effects.clipboard_store;
        let mut clipboard_loads = effects.clipboard_loads;
        self.apply_terminal_title_effect(session_id, effects.title, effects.reset_title);
        self.handle_terminal_clipboard_effects(
            &mut clipboard_store,
            &mut clipboard_loads,
            &mut pending_pty_writes,
            Some(cx),
        );
        self.write_terminal_pty_responses(session_id, pending_pty_writes);
        if effects.shell_command_started || effects.shell_command_finished {
            self.apply_shell_integration_edges(
                session_id,
                effects.shell_command_started,
                effects.shell_command_finished,
                command_running,
            );
        }
        if let Some(cwd) = effects.cwd {
            self.apply_session_cwd(session_id, cwd, cx);
        }
    }
    pub(super) fn apply_terminal_title_effect(
        &mut self,
        session_id: &str,
        title: Option<String>,
        reset_title: bool,
    ) {
        let enabled = self
            .session
            .metadata(session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref())
            .and_then(|connection_id| self.connection_state.connection_by_id(connection_id))
            .is_some_and(|connection| connection.config.dynamic_tab_title_enabled());

        if !enabled {
            if title.is_some() || reset_title {
                self.session.set_dynamic_title(session_id, None);
            }
            return;
        }

        if let Some(title) = title {
            self.session
                .set_dynamic_title(session_id, sanitize_dynamic_title(&title));
        } else if reset_title {
            self.session.set_dynamic_title(session_id, None);
        }
    }
    pub(super) fn handle_terminal_clipboard_effects(
        &mut self,
        clipboard_store: &mut Option<String>,
        clipboard_loads: &mut Vec<TerminalClipboardLoad>,
        pending_pty_writes: &mut Vec<Vec<u8>>,
        cx: Option<&mut Context<Self>>,
    ) {
        if let Some(cx) = cx {
            if let Some(text) = clipboard_store.take() {
                if self
                    .settings
                    .summary()
                    .interaction_allow_osc52_clipboard_write
                {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        ClipboardItem::new_string(text),
                    );
                    self.shell
                        .set_status("OSC 52 clipboard updated".to_string());
                } else {
                    self.shell
                        .set_status("OSC 52 clipboard write blocked by settings".to_string());
                }
            }
            if !clipboard_loads.is_empty() {
                let clipboard_text = cx
                    .read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                queue_osc52_clipboard_load_replies(
                    clipboard_loads,
                    &clipboard_text,
                    pending_pty_writes,
                );
            }
        } else {
            if clipboard_store.take().is_some() {
                self.shell
                    .set_status("OSC 52 clipboard update skipped: UI unavailable".to_string());
            }
            if !clipboard_loads.is_empty() {
                queue_osc52_clipboard_load_replies(clipboard_loads, "", pending_pty_writes);
            }
        }
    }
}
pub(super) fn limit_osc52_clipboard_reply_text(text: &str) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(MAX_OSC52_REPLY_CHARS) {
        Some((boundary, _)) => std::borrow::Cow::Owned(text[..boundary].to_string()),
        None => std::borrow::Cow::Borrowed(text),
    }
}
pub(super) fn queue_osc52_clipboard_load_replies(
    clipboard_loads: &mut Vec<TerminalClipboardLoad>,
    clipboard_text: &str,
    pending_pty_writes: &mut Vec<Vec<u8>>,
) {
    let clipboard_text = limit_osc52_clipboard_reply_text(clipboard_text);
    for formatter in clipboard_loads.drain(..) {
        let reply = formatter(clipboard_text.as_ref());
        if !reply.is_empty() {
            pending_pty_writes.push(reply.into_bytes());
        }
    }
}
pub(super) fn terminal_effects_need_ui_apply(effects: &TerminalEffects) -> bool {
    effects.bell || terminal_effects_need_chrome_update(effects)
}

pub(super) fn terminal_effects_need_chrome_update(effects: &TerminalEffects) -> bool {
    effects.title.is_some()
        || effects.reset_title
        || effects.cwd.is_some()
        || effects.shell_command_started
        || effects.shell_command_finished
        || !effects.pty_write.is_empty()
        || effects.clipboard_store.is_some()
        || !effects.clipboard_loads.is_empty()
}
pub(super) const MAX_OSC52_REPLY_CHARS: usize = 1_048_576;
