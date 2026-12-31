use crate::features::NyaTermApp;
use crate::features::terminal::assist_state::CredentialPromptInstance;
use crate::features::terminal::credential_autofill::CREDENTIAL_PROMPT_INPUT_TTL_MS;
use crate::models::{
    CredentialAutofillMatchRequest, CredentialAutofillMatchRequestKey, CredentialAutofillTarget,
    otp_prompt_target,
};
use futures::StreamExt as _;
use gpui::Context;
use nyaterm_core::credential_autofill::matching::detect_live_prompt_kind as credential_autofill_detect_prompt_kind;
use nyaterm_core::{CredentialPromptKind, TerminalInputState};
use nyaterm_terminal::TerminalSnapshot;

/// A prompt must stay unchanged this long before it may open the suggestion
/// panel. Startup output such as an SSH login banner can otherwise look like a
/// prompt for a frame or two while the shell is still printing its first one.
const CREDENTIAL_AUTOFILL_PROMPT_DWELL_MS: u64 = 200;

pub(super) fn credential_autofill_dwell_elapsed(stable_since_ms: u64, now_ms: u64) -> bool {
    stable_since_ms == 0
        || now_ms.saturating_sub(stable_since_ms) >= CREDENTIAL_AUTOFILL_PROMPT_DWELL_MS
}

impl NyaTermApp {
    pub(super) fn credential_prompt_targets(&self) -> Vec<CredentialAutofillTarget> {
        self.security
            .credentials()
            .iter()
            .flat_map(|entry| entry.prompt_candidates(self.security.passwords()))
            .map(CredentialAutofillTarget::Vault)
            .chain(
                self.security
                    .otp_entries()
                    .iter()
                    .filter_map(otp_prompt_target),
            )
            .collect()
    }
    pub(super) fn detect_configured_credential_prompt(
        &mut self,
        prompt: &str,
    ) -> Option<CredentialPromptKind> {
        let targets = self.credential_prompt_targets();
        self.terminal
            .assist
            .credential_prompt_classifier
            .detect_custom_prompt_kind(prompt, &targets)
            .or_else(|| credential_autofill_detect_prompt_kind(prompt))
    }
    pub(in crate::features) fn observe_recording_prompt_output(
        &mut self,
        session_id: &str,
        text: &str,
    ) {
        self.recording.observe_prompt(session_id, text, |prompt| {
            matches!(
                credential_autofill_detect_prompt_kind(prompt),
                Some(CredentialPromptKind::Password)
            )
        });
    }
    pub(in crate::features) fn recording_input_is_sensitive(&self, session_id: &str) -> bool {
        if self
            .commands
            .macros
            .recording
            .as_ref()
            .is_some_and(|recording| {
                recording.session == session_id && recording.recorder.sensitive()
            })
        {
            return true;
        }
        // Inspect this session's prompt; active-session suggestion state cannot classify peers.
        if self.recording.has_observed_prompt(session_id) {
            return self.recording.input_is_sensitive(session_id);
        }
        self.terminal
            .view
            .views
            .get(session_id)
            .and_then(|view| view.frame_snapshot.as_deref())
            .and_then(credential_autofill_prompt_text_from_snapshot)
            .is_some_and(|prompt| {
                matches!(
                    credential_autofill_detect_prompt_kind(&prompt),
                    Some(CredentialPromptKind::Password)
                )
            })
    }
    pub(in crate::features) fn is_credential_prompt_input_mode(&self) -> bool {
        let now = Self::now_unix_ms();
        self.terminal.assist.credential_prompt_input_mode(now)
    }
    pub(super) fn credential_autofill_enabled(&self) -> bool {
        if self
            .session
            .active_id()
            .is_some_and(|id| self.automation_owns_terminal(id))
        {
            return false;
        }
        self.settings
            .summary()
            .interaction_credential_autofill_enabled
    }
    pub(in crate::features) fn drain_pending_credential_autofill_detection(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sync_credential_authorization(cx) {
            return false;
        }
        if !self.credential_autofill_enabled() {
            let had_panel = self.terminal.assist.credential_suggestions.is_some();
            if had_panel
                || self.terminal.assist.credential_autofill_pending.is_some()
                || self
                    .terminal
                    .assist
                    .credential_autofill_pending_request
                    .is_some()
                || self.terminal.assist.credential_autofill_detection_pending
            {
                self.cancel_credential_autofill(cx);
            }
            return had_panel;
        }
        // Prompt detection also protects manual input, even with an empty vault.
        // Replies arrive on `start_credential_autofill_match_drain`; what is
        // left here is snapshot-driven detection.
        let mut root_overlay_dirty = false;
        let detection_was_pending = self.terminal.assist.credential_autofill_detection_pending;
        let runtime_backlog = CredentialAutofillRuntimeBacklog {
            queued_output_bytes: self.shell.session_event_queued_output_bytes(),
            pending_session_events: self.session.pending_event_count(),
            pending_terminal_frame_events: self.terminal.view.pending_frame_events.len(),
            queued_terminal_frame_events: self.terminal.view.frame_pipeline.queued_event_count(),
            queued_terminal_frame_output_bytes: self
                .terminal
                .view
                .frame_pipeline
                .queued_output_bytes(),
        };
        let match_request_pending = self
            .terminal
            .assist
            .credential_autofill_pending_request
            .is_some();
        if credential_autofill_snapshot_detection_can_run(
            self.session.active_id(),
            runtime_backlog,
            match_request_pending,
        ) {
            root_overlay_dirty |= self.sync_credential_autofill_from_active_snapshot(cx);
        }
        if !credential_autofill_detection_should_run_this_tick(
            detection_was_pending,
            credential_autofill_pending_detection_can_run(
                self.session.active_id(),
                self.terminal.assist.credential_autofill_detection_pending,
                runtime_backlog,
                match_request_pending,
            ),
        ) {
            return root_overlay_dirty;
        }
        if !credential_autofill_dwell_elapsed(
            self.terminal
                .assist
                .credential_autofill_prompt_stable_since_ms,
            Self::now_unix_ms(),
        ) {
            // Keep the candidate pending: the paced data-plane loop wakes in
            // ~16 ms while detection is pending, so it re-checks the dwell and
            // drops the candidate as soon as the next frame changes it.
            self.terminal.assist.credential_autofill_detection_pending = true;
            return root_overlay_dirty;
        }
        self.terminal.assist.credential_autofill_detection_pending = false;
        let _ = self.detect_credential_prompt(cx);
        root_overlay_dirty
    }
    #[cfg(test)]
    pub(in crate::features) fn sync_credential_autofill_for_test(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_credential_autofill_from_active_snapshot(cx)
    }
    pub(super) fn sync_credential_autofill_from_active_snapshot(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session_id) = self.session.active_id_owned() else {
            return false;
        };
        let Some(snapshot) = self
            .terminal
            .view
            .views
            .get(&session_id)
            .and_then(|view| view.frame_snapshot.clone())
        else {
            return false;
        };
        // Missing frames are not evidence that a no-echo prompt ended.
        let Some(row) = credential_autofill_prompt_row_from_snapshot(&snapshot) else {
            return false;
        };
        let label = credential_autofill_label_row_from_snapshot(&snapshot, |text| {
            let targets = self.credential_prompt_targets();
            // The line above an empty input row is weaker evidence than the
            // live input row, so only a prompt that finishes the line counts.
            // `Last login: … from 10.0.0.1` must not classify as a username
            // prompt through a loose `login:` pattern.
            self.terminal
                .assist
                .credential_prompt_classifier
                .detect_custom_prompt_kind_ending_line(text, &targets)
                .is_some()
        })
        .unwrap_or(row);
        let instance = Some(CredentialPromptInstance {
            input: (row.line_id, row.revision),
            label: (label.line_id, label.revision),
        });
        let prompt_text = credential_autofill_prompt_text_from_visible(&label.text);
        let instance_changed = self
            .terminal
            .assist
            .observe_credential_prompt_instance(instance);
        if instance_changed {
            self.terminal
                .assist
                .credential_autofill_prompt_stable_since_ms = Self::now_unix_ms();
        }
        self.sync_credential_autofill_prompt_text(&session_id, prompt_text, cx) || instance_changed
    }
    pub(super) fn sync_credential_autofill_prompt_text(
        &mut self,
        session_id: &str,
        prompt_text: String,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.session.active_id() != Some(session_id) {
            return false;
        }
        let now = Self::now_unix_ms();
        if self
            .terminal
            .assist
            .credential_autofill_pending
            .as_ref()
            .is_some_and(|pending| pending.session_id != session_id || pending.expires_at_ms <= now)
        {
            self.terminal.assist.credential_autofill_pending = None;
        }
        if prompt_text.is_empty() {
            self.terminal.assist.credential_autofill_buffer.clear();
            if self.terminal.assist.credential_autofill_pending.is_none()
                && !self.terminal.assist.credential_autofill_sending
            {
                self.terminal.assist.credential_prompt_input_until_ms = 0;
            }
            return false;
        }
        if self.terminal.assist.credential_autofill_buffer == prompt_text
            && (self.terminal.assist.credential_autofill_detection_pending
                || self.terminal.assist.credential_autofill_pending.is_none())
        {
            return false;
        }
        let detected_prompt_kind = self.detect_configured_credential_prompt(&prompt_text);
        if detected_prompt_kind.is_none()
            && self.terminal.assist.credential_autofill_pending.is_none()
        {
            // The visible prompt is no longer a credential prompt, so the
            // no-echo input window must end with the prompt it guarded. The
            // buffer is often already empty here because a prompt-instance
            // change cleared it, so clearing the deadline must not depend on
            // the buffer still holding text: a prompt such as `su`'s child
            // shell would otherwise keep discarding every keystroke for the
            // remainder of the TTL.
            self.terminal.assist.credential_autofill_buffer.clear();
            self.terminal.assist.credential_prompt_input_until_ms = 0;
            return false;
        }

        if self.terminal.assist.credential_autofill_buffer != prompt_text {
            self.terminal.assist.credential_autofill_buffer = prompt_text;
        }
        let mut root_overlay_dirty = false;
        if detected_prompt_kind.is_some() {
            self.terminal.assist.credential_prompt_input_until_ms =
                Self::now_unix_ms().saturating_add(CREDENTIAL_PROMPT_INPUT_TTL_MS);
            // Suppress command suggestions while a credential prompt is live.
            if self.terminal.assist.commands.popup.take().is_some() {
                root_overlay_dirty = true;
            }
            *self.terminal.editing.input_mut() = TerminalInputState::new();
        }

        if self.terminal.assist.credential_suggestions.is_some()
            || self.terminal.assist.credential_autofill_sending
        {
            return root_overlay_dirty;
        }
        if !self.terminal.assist.credential_autofill_detection_pending {
            self.terminal.assist.credential_autofill_detection_pending = true;
        }
        let _ = cx;
        root_overlay_dirty
    }
    pub(in crate::features) fn detect_credential_prompt(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.sync_credential_authorization(cx) {
            return false;
        }
        if !self.credential_autofill_enabled()
            || self.session.active_id().is_none()
            || self.terminal.assist.credential_suggestions.is_some()
        {
            return false;
        }

        let now = Self::now_unix_ms();
        let prompt_text = credential_autofill_prompt_text_from_visible(
            &self.terminal.assist.credential_autofill_buffer,
        );
        if prompt_text.is_empty() {
            return false;
        }
        let Some(prompt_kind) = self.detect_configured_credential_prompt(&prompt_text) else {
            return false;
        };
        let current_line = prompt_text.trim().to_string();
        let Some(active_session_id) = self.session.active_id_owned() else {
            return false;
        };
        let credentials = self.credential_prompt_targets();
        if credentials.is_empty() {
            return false;
        }

        if let Some(pending) = self.terminal.assist.credential_autofill_pending.clone()
            && pending.expires_at_ms <= now
        {
            self.terminal.assist.credential_autofill_pending = None;
        }

        if let Some(pending) = self.terminal.assist.credential_autofill_pending.clone()
            && pending.session_id != active_session_id
        {
            self.terminal.assist.credential_autofill_pending = None;
        }

        if self.terminal.assist.credential_autofill_pending.is_none()
            && !self
                .terminal
                .assist
                .remember_credential_prompt(prompt_kind, &prompt_text)
        {
            return false;
        }

        self.terminal.assist.credential_autofill_next_request_id = self
            .terminal
            .assist
            .credential_autofill_next_request_id
            .saturating_add(1);
        let key = CredentialAutofillMatchRequestKey {
            request_id: self.terminal.assist.credential_autofill_next_request_id,
            session_id: active_session_id,
            prompt_text,
        };
        self.terminal.assist.credential_autofill_pending_request = Some(key.clone());
        self.terminal
            .assist
            .credential_autofill_match_pipeline
            .request(CredentialAutofillMatchRequest {
                key,
                current_line,
                prompt_kind,
                credentials,
                pending: self.terminal.assist.credential_autofill_pending.clone(),
            });
        true
    }
    pub(in crate::features) fn start_credential_autofill_match_drain(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(mut wake_rx) = self
            .terminal
            .assist
            .credential_autofill_match_pipeline
            .take_wake_receiver()
        else {
            return;
        };
        cx.spawn(async move |this, cx| {
            loop {
                // Arm before draining: a reply pushed between the drain and the
                // arm would otherwise go unsignalled and sit until something
                // unrelated woke us.
                let drained = this.update(cx, |this, cx| {
                    this.terminal
                        .assist
                        .credential_autofill_match_pipeline
                        .arm_event_wake();
                    let dirty = this.drain_credential_autofill_match_events(cx);
                    if dirty {
                        cx.notify();
                    }
                    dirty
                });
                match drained {
                    Err(_) => break,
                    // Applying one reply can leave more queued; keep going before
                    // sleeping, rather than waiting for the next signal.
                    Ok(true) => continue,
                    Ok(false) => {}
                }
                if wake_rx.next().await.is_none() {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn drain_credential_autofill_match_events(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut dirty = false;
        while let Some(event) = self
            .terminal
            .assist
            .credential_autofill_match_pipeline
            .try_recv_event()
        {
            dirty |= self.apply_credential_autofill_match_event(event, cx);
        }
        dirty
    }
}
pub(super) fn credential_autofill_snapshot_detection_can_run(
    active_session_id: Option<&str>,
    backlog: CredentialAutofillRuntimeBacklog,
    match_request_pending: bool,
) -> bool {
    active_session_id.is_some() && backlog.is_empty() && !match_request_pending
}
pub(super) fn credential_autofill_pending_detection_can_run(
    active_session_id: Option<&str>,
    detection_pending: bool,
    backlog: CredentialAutofillRuntimeBacklog,
    match_request_pending: bool,
) -> bool {
    active_session_id.is_some() && detection_pending && backlog.is_empty() && !match_request_pending
}
pub(super) fn credential_autofill_detection_should_run_this_tick(
    detection_was_pending: bool,
    can_run: bool,
) -> bool {
    detection_was_pending && can_run
}
pub(super) fn credential_autofill_prompt_text_from_snapshot(
    snapshot: &TerminalSnapshot,
) -> Option<String> {
    let line = credential_autofill_prompt_line_from_snapshot(snapshot)?;
    Some(credential_autofill_prompt_text_from_visible(line))
}
pub(super) fn credential_autofill_prompt_line_from_snapshot(
    snapshot: &TerminalSnapshot,
) -> Option<&str> {
    credential_autofill_prompt_row_from_snapshot(snapshot).map(|row| row.text.as_str())
}
pub(super) fn credential_autofill_prompt_row_from_snapshot(
    snapshot: &TerminalSnapshot,
) -> Option<&nyaterm_terminal::TerminalSnapshotRow> {
    if snapshot.cursor.row != usize::MAX {
        return snapshot.row(snapshot.cursor.row);
    }
    snapshot
        .rows()
        .iter()
        .rev()
        .find(|row| !row.text.trim().is_empty())
        .map(AsRef::as_ref)
}
pub(super) fn credential_autofill_label_row_from_snapshot(
    snapshot: &TerminalSnapshot,
    mut matches_custom: impl FnMut(&str) -> bool,
) -> Option<&nyaterm_terminal::TerminalSnapshotRow> {
    let cursor = snapshot.cursor.row;
    if cursor == usize::MAX || snapshot.display_offset != 0 {
        return None;
    }
    let input = snapshot.row(cursor)?;
    if !input.text.trim().is_empty() {
        return None;
    }
    let visible_start = snapshot.row_count().saturating_sub(snapshot.viewport_rows);
    for index in (cursor.saturating_sub(2).max(visible_start)..cursor).rev() {
        let row = snapshot.row(index)?;
        let text = credential_autofill_prompt_text_from_visible(&row.text);
        if !text.is_empty() {
            return matches_custom(&text).then_some(row);
        }
    }
    None
}
#[cfg(test)]
pub(super) fn credential_autofill_prompt_line_from_viewport(
    lines: &[String],
    cursor_row: usize,
) -> Option<&str> {
    if lines.is_empty() {
        return None;
    }
    if cursor_row != usize::MAX {
        return lines.get(cursor_row).map(String::as_str);
    }
    lines
        .iter()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(String::as_str)
}
pub(super) fn credential_autofill_visible_tail(text: &str) -> &str {
    if text.len() <= CREDENTIAL_AUTOFILL_INPUT_TAIL_LIMIT {
        return text;
    }
    let mut start = text.len() - CREDENTIAL_AUTOFILL_INPUT_TAIL_LIMIT;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}
pub(super) fn credential_autofill_prompt_text_from_visible(output: &str) -> String {
    if output
        .chars()
        .last()
        .is_some_and(|ch| ch == '\r' || ch == '\n')
    {
        return String::new();
    }

    let tail = credential_autofill_visible_tail(output);
    let prompt_start = tail.rfind(['\r', '\n']).map(|index| index + 1).unwrap_or(0);
    let prompt = tail[prompt_start..].trim();
    let prompt_len = prompt.chars().count();
    if prompt_len > 500 {
        prompt.chars().skip(prompt_len - 500).collect::<String>()
    } else {
        prompt.to_string()
    }
}
pub(super) const CREDENTIAL_AUTOFILL_INPUT_TAIL_LIMIT: usize = 4096;
#[derive(Clone, Copy, Default)]
pub(super) struct CredentialAutofillRuntimeBacklog {
    pub(super) queued_output_bytes: usize,
    pub(super) pending_session_events: usize,
    pub(super) pending_terminal_frame_events: usize,
    pub(super) queued_terminal_frame_events: usize,
    pub(super) queued_terminal_frame_output_bytes: usize,
}

impl CredentialAutofillRuntimeBacklog {
    fn is_empty(self) -> bool {
        self.queued_output_bytes == 0
            && self.pending_session_events == 0
            && self.pending_terminal_frame_events == 0
            && self.queued_terminal_frame_events == 0
            && self.queued_terminal_frame_output_bytes == 0
    }
}
