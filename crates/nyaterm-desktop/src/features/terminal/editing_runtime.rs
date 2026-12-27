//! GPUI coordination for shell input evidence and predictions.

use nyaterm_core::command_suggestion_suppression::CommandSuggestionSuppression;
use std::time::Instant;
use zeroize::Zeroize;

use gpui::Context;
use nyaterm_core::command_starts_suggestion_suppressing_program;
use nyaterm_core::command_suggestion_suppression::command_starts_line_editor;
use nyaterm_core::completion::types::{CompletionMode, ShellDialect};
use nyaterm_core::terminal::editing::{
    EDIT_CONFIRMATION_TIMEOUT, EditCapability, EditPhase, ShellLineEditing,
};
use nyaterm_core::terminal::input_tracker::{
    MAX_TRACKED_INPUT_BYTES, TerminalInputState, can_learn_tab_completed_command,
    get_tracked_submission_command, strip_terminal_command_prompt,
};
use nyaterm_core::terminal::shell_prompt::{ShellPrompt, classify_shell_prompt};
use nyaterm_terminal::editing::{recover_marked_input, resolve_input};

use super::command_suggestions::state::PendingCommandHistoryEntry;
use super::editing_state::SnapshotEvidence;
use crate::features::NyaTermApp;

impl NyaTermApp {
    /// Test adapter for callers that do not own a transport write.
    #[cfg(test)]
    pub(in crate::features) fn note_shell_editing_input(
        &mut self,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) {
        let candidate = self.prepare_command_navigation_input(bytes);
        self.note_shell_editing_input_with_navigation(bytes, candidate, cx);
    }

    pub(in crate::features) fn note_shell_editing_input_with_navigation(
        &mut self,
        bytes: &[u8],
        candidate: Option<nyaterm_terminal::command_navigation::CommandSubmissionEvidence>,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.session.active_id_owned() else {
            return;
        };
        self.terminal.editing.activate(&id);
        if self
            .terminal
            .editing
            .state_mut()
            .file_context
            .note_input(bytes)
        {
            self.terminal
                .assist
                .commands
                .path_completion
                .cancel_session(&id);
        }
        self.terminal.editing.state_mut().suggestion_fill = None;
        let fallback = candidate.as_ref().and_then(|evidence| {
            self.terminal
                .editing
                .state_mut()
                .command_navigation
                .accept_submission(evidence)
                .map(|_| evidence.clone())
        });
        self.terminal
            .view
            .frame_pipeline
            .note_command_input(id.clone(), fallback);
        self.terminal.view.frame_pipeline.arm_event_wakes();
        if self.active_terminal_uses_alternate_screen()
            || self.is_credential_prompt_input_mode()
            || self.terminal.assist.credential_suggestions.is_some()
            || self.security.screen_locked()
        {
            self.terminal.editing.clear_active();
            return;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            self.terminal.editing.clear_active();
            return;
        };
        if text.is_empty() {
            return;
        }
        let snapshot = self.terminal_snapshot_for_session(Some(&id), 0);
        self.note_history_search_input(text, &snapshot);
        self.terminal
            .editing
            .state_mut()
            .note_suggestion_input(text);
        if self.terminal.editing.state_mut().history_search.is_some() {
            self.terminal.editing.state_mut().browsing_history = true;
        }
        if self
            .terminal
            .editing
            .state()
            .is_some_and(|state| state.browsing_history)
        {
            // Cancel queued searches as well as the visible popup before echo arrives.
            self.dismiss_command_suggestions(cx);
        }
        // The shortcut may still be waiting for its first search result.
        if self.terminal.assist.commands.mode == CompletionMode::History
            && (text.contains(['\r', '\n']) || matches!(text, "\u{3}" | "\u{4}" | "\x1b"))
        {
            self.dismiss_command_suggestions(cx);
        }
        let submitted_for_navigation =
            get_tracked_submission_command(self.terminal.editing.predicted_input());
        if text.contains(['\r', '\n']) {
            let state = self.terminal.editing.state_mut();
            state.launched_line_editor = command_starts_line_editor(&submitted_for_navigation);
            state.echo_line_editor = false;
        } else if matches!(text, "\u{3}" | "\u{4}") {
            self.terminal.editing.state_mut().launched_line_editor = false;
        }
        self.terminal
            .editing
            .state_mut()
            .command_navigation
            .note_input(text);
        let was_suppressed = self.terminal.assist.commands.suppression.is_suppressed();
        if text == "\u{3}" || (was_suppressed && text == "q") {
            self.terminal.assist.commands.suppression = CommandSuggestionSuppression::None;
        }
        if !was_suppressed && text.contains(['\r', '\n']) {
            let mut submitted =
                get_tracked_submission_command(self.terminal.editing.predicted_input());
            let mut source_session = None;
            if submitted.is_empty() {
                // Navigation can recognize recalled or unrelated prompt lines.
                // History requires the prefix retained before Tab, and the
                // recovered command belongs only to the terminal that echoed it.
                submitted = candidate
                    .as_ref()
                    .filter(|evidence| {
                        can_learn_tab_completed_command(
                            self.terminal.editing.predicted_input(),
                            &evidence.command,
                        )
                    })
                    .map(|evidence| evidence.command.clone())
                    .unwrap_or_default();
                source_session = Some(id.clone());
            }
            if !submitted.is_empty() {
                if command_starts_suggestion_suppressing_program(&submitted) {
                    self.terminal.assist.commands.suppression =
                        CommandSuggestionSuppression::InteractiveProgram;
                }
                // The outer `su` history entry may remain pending throughout
                // the child shell. It must not disable pager suppression there.
                if self
                    .terminal
                    .assist
                    .commands
                    .pending_history_entry
                    .is_none()
                {
                    self.terminal.assist.commands.pending_history_entry =
                        Some(PendingCommandHistoryEntry {
                            command: submitted,
                            source_session,
                        });
                }
            }
        }
        let snapshot = self.terminal_snapshot_for_session(Some(&id), 0);
        let state = self.terminal.editing.state_mut();
        if matches!(text, "\r" | "\u{3}") {
            state.submitted_anchor = snapshot.shell_input_anchor;
        }
        state.model.note_input(text, Instant::now());
        if state.history_search.is_some() {
            state.model.input.value.zeroize();
            state.model.input = TerminalInputState {
                desynced: true,
                desync_reason: Some("history_search"),
                ..TerminalInputState::default()
            };
            state.model.invalidate();
        }
        state.pending_evidence = Some(SnapshotEvidence::from_snapshot(&snapshot));
        state.selection = None;
        state.selection_origin_version = None;
        state.mapping = None;
        self.schedule_shell_edit_confirmation_timeout(cx);
        self.retain_command_suggestions_during_edit(text, cx);
        self.reconcile_command_suggestion_availability(cx);
    }

    pub(in crate::features) fn schedule_shell_edit_confirmation_timeout(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.session.active_id_owned() else {
            return;
        };
        let version = self.terminal.editing.state_mut().model.version;
        let confirmation_id = self.terminal.editing.allocate_confirmation_id();
        self.terminal.editing.state_mut().confirmation_id = confirmation_id;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(EDIT_CONFIRMATION_TIMEOUT)
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(state) = this.terminal.editing.sessions.get_mut(&id)
                    && state.model.version == version
                    && state.confirmation_id == confirmation_id
                    && state.model.expire(Instant::now())
                {
                    let suggestion_expired = state.suggestion_fill.take().is_some();
                    state.mapping = None;
                    state.selection = None;
                    if this.session.active_id() == Some(id.as_str()) {
                        this.dismiss_command_suggestions(cx);
                        if suggestion_expired {
                            this.shell.set_status("Suggestion confirmation timed out; inspect the input before executing");
                        }
                    }
                    cx.notify();
                }
            });
        });
        self.terminal.editing.state_mut().confirmation_task = Some(task);
    }

    /// Only fresh live snapshots can confirm an edit. An incomplete repaint is
    /// allowed while Pending; it cannot authorize destructive operations.
    pub(in crate::features) fn reconcile_shell_editing(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.session.active_id() != Some(id) {
            return;
        }
        let before = self.command_suggestion_input_is_confirmed().then(|| {
            (
                self.command_suggestion_fill_policy(id),
                self.terminal.editing.state().unwrap().model.version,
            )
        });
        let filling = self
            .terminal
            .editing
            .state()
            .is_some_and(|state| state.suggestion_fill.is_some());
        self.reconcile_shell_editing_snapshot(id, cx);
        self.reconcile_command_suggestion_availability(cx);
        let after = self.command_suggestion_input_is_confirmed().then(|| {
            (
                self.command_suggestion_fill_policy(id),
                self.terminal.editing.state().unwrap().model.version,
            )
        });
        if after.is_some()
            && after != before
            && !filling
            && self.command_suggestions_allowed_for_session(id)
            && !self.terminal.editing.assist_input().value.is_empty()
        {
            self.refresh_command_suggestions(cx);
        }
    }

    fn reconcile_shell_editing_snapshot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.session.active_id() != Some(id) {
            return;
        }
        self.terminal.editing.activate(id);
        if self.session.is_disconnected(id) {
            // A reconnect starts a fresh shell on the session's own host.
            self.terminal.editing.state_mut().file_context = Default::default();
            self.terminal
                .assist
                .commands
                .path_completion
                .cancel_session(id);
        }
        if self.session.is_disconnected(id)
            || self.active_terminal_uses_alternate_screen()
            || self.is_credential_prompt_input_mode()
            || self.security.screen_locked()
        {
            self.terminal.editing.clear_active();
            return;
        }
        let snapshot = self.terminal_snapshot_for_session(Some(id), 0);
        let previous_context = self
            .terminal
            .editing
            .state()
            .and_then(|state| state.file_context.current())
            .map(|context| context.cache_key());
        self.terminal.editing.state_mut().file_context.observe(
            snapshot
                .shell_input_anchor
                .and(snapshot.file_context.as_deref()),
        );
        let next_context = self
            .terminal
            .editing
            .state()
            .and_then(|state| state.file_context.current())
            .map(|context| context.cache_key());
        if previous_context != next_context {
            self.terminal
                .assist
                .commands
                .path_completion
                .cancel_session(id);
        }

        self.terminal
            .editing
            .state_mut()
            .command_navigation
            .observe(&snapshot);
        let Some(cursor_row) = snapshot.row(snapshot.cursor.row) else {
            return;
        };
        let Some(line_id) = cursor_row.line_id else {
            return;
        };
        let geometry = (snapshot.cols, snapshot.viewport_rows, line_id.epoch);
        let sync_revision = self.sync_input.revision();
        let shell_session = self.session.metadata(id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::Local(_)
                    | crate::models::SessionLaunchConfig::Ssh(_)
            )
        });
        let windows_console_session = self.commands.command_context(id).is_some_and(|context| {
            matches!(
                context.dialect,
                ShellDialect::Cmd | ShellDialect::PowerShell
            )
        }) || (cfg!(windows)
            && self.session.metadata(id).is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Local(_)
                )
            }));
        // An unclassified remote prompt may belong to CMD even if the launch
        // context says Unknown or POSIX. Only a native POSIX local session can
        // safely infer ANSI from the existing child-editor evidence alone.
        let unclassified_ansi_editor = !windows_console_session
            && self.session.metadata(id).is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Local(_)
                )
            });
        let state = self.terminal.editing.state_mut();
        state.cancel_stale_suggestion_fill(Instant::now(), sync_revision);
        if state.awaiting_snapshot {
            return;
        }
        if state.geometry.is_some_and(|old| old != geometry) {
            state.invalidate();
            state.model.input.desynced |= !state.model.input.value.is_empty();
        }
        state.geometry = Some(geometry);
        if state
            .observed_anchor
            .is_some_and(|old| old != snapshot.shell_input_anchor)
        {
            let old_anchor = state.observed_anchor.flatten();
            let submitted = old_anchor.is_some() && old_anchor == state.submitted_anchor;

            state.invalidate();
            state.submitted_anchor = None;
            // OSC C may arrive after typing has already started in a child shell.
            // The submitted anchor belongs to the previous logical input.
            state.model.input.desynced |=
                old_anchor.is_some() && !submitted && !state.model.input.value.is_empty();
        }
        state.observed_anchor = Some(snapshot.shell_input_anchor);
        if state.model.expire(Instant::now()) {
            state.suggestion_fill = None;
            state.mapping = None;
            state.selection = None;
        }
        if self.reconcile_history_search(&snapshot, cx) {
            return;
        }
        let state = self.terminal.editing.state_mut();
        let input = &state.model.input;
        if (state.model.phase == EditPhase::Pending
            || state.model.input.desync_reason == Some("history_search"))
            && state.pending_evidence.as_ref() == Some(&SnapshotEvidence::from_snapshot(&snapshot))
        {
            return;
        }
        let mut mapping = if !input.desynced
            && !input.line_rewrite_required
            && !input.multiline
            && !input.paste_mode
        {
            resolve_input(&snapshot, &input.value, input.cursor)
        } else {
            None
        };
        // A line that was just submitted stays on screen, still marked, until the
        // shell reports the command started. Recovering from it would resurrect
        // the executed command as the new input (`clear` wipes the screen right
        // after, leaving every later keystroke appended to the dead text).
        let marked_line_was_submitted = state.submitted_anchor.is_some()
            && state.submitted_anchor == snapshot.shell_input_anchor;
        if mapping.is_none()
            && !marked_line_was_submitted
            && state.model.phase != EditPhase::Pending
            && (state.model.input.desynced
                || state.model.input.line_rewrite_required
                || state.model.input.value.is_empty())
            && let Some((value, cursor)) = recover_marked_input(&snapshot, MAX_TRACKED_INPUT_BYTES)
        {
            state.model.input.value.zeroize();
            state.model.input = TerminalInputState {
                value,
                cursor,
                ..TerminalInputState::default()
            };
            state.model.version = state.model.version.wrapping_add(1);
            mapping = resolve_input(&snapshot, &state.model.input.value, cursor);
        }
        // Confirmed echo at a recognized shell prompt proves that a shell line
        // editor owns this line again; see the recovery below.
        let mut confirmed_shell_prompt = false;
        let queued = if let Some(mapping) = mapping {
            // A unique echo can also come from canonical TTY input (cat/tee).
            // Require a shell prompt or a positively identified child line editor.
            let prompt = mapping.cells.first().map(|first| {
                snapshot
                    .row(first.row)
                    .into_iter()
                    .flat_map(|row| row.cells.iter().take(first.col))
                    .filter(|cell| cell.width != 0)
                    .map(|cell| {
                        if cell.text.is_empty() {
                            " "
                        } else {
                            cell.text.as_ref()
                        }
                    })
                    .collect::<String>()
            });
            let shell_prompt = prompt.as_ref().is_some_and(|prefix| {
                !prefix.trim().is_empty() && strip_terminal_command_prompt(prefix).trim().is_empty()
            });
            let known_prompt = shell_prompt
                || prompt.as_ref().is_some_and(|prefix| {
                    !prefix.trim().is_empty() && state.line_editor_prompt.as_ref() == Some(prefix)
                });
            let has_prompt = prompt
                .as_ref()
                .is_some_and(|prefix| !prefix.trim().is_empty());
            state.echo_line_editor =
                shell_session && (known_prompt || (state.launched_line_editor && has_prompt));
            let backend = prompt
                .as_deref()
                .and_then(classify_shell_prompt)
                .or_else(|| {
                    if snapshot.shell_input_anchor.is_some() {
                        Some(ShellPrompt {
                            dialect: None,
                            line_editing: ShellLineEditing::Marked,
                            platform: None,
                        })
                    } else if state.echo_line_editor && unclassified_ansi_editor {
                        Some(ShellPrompt {
                            dialect: None,
                            line_editing: ShellLineEditing::AnsiLineEditor,
                            platform: None,
                        })
                    } else {
                        None
                    }
                });
            state.observe_editor_evidence(backend);
            if state.echo_line_editor
                && prompt
                    .as_ref()
                    .is_some_and(|prefix| !prefix.trim().is_empty())
            {
                state.line_editor_prompt = prompt;
            }
            confirmed_shell_prompt =
                shell_session && shell_prompt && !state.model.input.value.trim().is_empty();
            if state.mapping.as_ref().is_some_and(|old| old != &mapping) {
                state.selection = None;
                state.selection_origin_version = None;
            }
            state.mapping = Some(mapping);
            state.pending_evidence = None;
            state.capability = if snapshot.shell_input_anchor.is_some() {
                EditCapability::MarkedShell
            } else {
                EditCapability::EchoMatched
            };
            if state.model.input.value.is_empty() && !state.model.input.paste_mode {
                state.unsubmitted_input = false;
            }
            state.model.confirm()
        } else {
            // An incomplete or different redraw cannot acknowledge this
            // suggestion. Ordinary typing reconciliation may continue, but the
            // cancelled request must never be revived by a later matching frame.
            if state.suggestion_fill.take().is_some() {
                self.shell.set_status(
                    "Suggestion echo is not confirmed; inspect the input before executing",
                );
                cx.notify();
            }
            if state.model.phase == EditPhase::Ready {
                state.invalidate();
            }
            None
        };
        // A child shell hides the OSC 133 lifecycle from us: the outer shell
        // emits C for the command that started it, but its matching D arrives
        // only after the child exits, and the child emits no marks itself.
        // Without a D the suppression would outlive that command for the whole
        // child shell (`su`, `sudo -i`, `docker exec`, nested `ssh`). A locally
        // predicted line echoed back behind a recognized prompt is structural
        // evidence that a shell line editor is accepting input again, so
        // release the suppression instead of waiting for a D that cannot come.
        // Pagers and child REPLs echo without a shell prompt prefix and keep
        // their suppression.
        if confirmed_shell_prompt
            && self
                .terminal
                .assist
                .commands
                .suppression
                .release_at_shell_prompt()
        {
            self.schedule_command_suggestion_refresh(cx);
        }
        if let Some(target) = queued {
            let _ = self.move_smart_input_cursor(target, cx);
        }
        if let Some(execute_requested) = self
            .terminal
            .editing
            .state_mut()
            .take_confirmed_suggestion_fill(Instant::now(), sync_revision)
        {
            // Echo proves the fill only. No current capability proves that the
            // foreground program would interpret a synthetic Enter as intended.
            self.shell.set_status(if execute_requested {
                "Suggestion confirmed; press Enter again to execute"
            } else {
                "Suggestion fill confirmed"
            });
            // Accepting a directory leaves the cursor right after its `/`, so
            // offer its entries at once instead of waiting for another key.
            if !execute_requested
                && self.terminal.editing.assist_input().value.ends_with('/')
                && self.command_suggestions_allowed_for_session(id)
            {
                self.refresh_command_suggestions(cx);
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::command_suggestion_suppression::CommandSuggestionSuppression;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;
    use std::time::Instant;

    use gpui::{
        AppContext as _, EntityInputHandler, IntoElement, MouseButton, MouseUpEvent, Render,
        TestAppContext, div,
    };
    use nyaterm_core::terminal::editing::{
        EDIT_CONFIRMATION_TIMEOUT, EditCapability, EditIntent, EditPhase, plan_edit,
    };

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{TerminalBufferCellPos, TerminalSelection};
    use crate::test_support::TestConfigDir;

    fn assert_tab_submission_history(visible: &str, sessions: &[&str], expected: Option<&str>) {
        use futures::StreamExt as _;
        use nyaterm_completion_runtime::runtime::{CompletionQuery, CompletionSearchOutcome};
        use nyaterm_core::completion::types::CompletionMode;
        use nyaterm_store::StoreDomain;

        let dir = TestConfigDir::new("nyaterm-tab-completion-history");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        let (store, runtime, context, mut events) = cx.update_entity(&app, |app, cx| {
            app.terminal
                .seed_session_view("s1".into(), visible.into(), "UTF-8");
            app.terminal
                .seed_session_view("s2".into(), "$ git cherry-pick".into(), "UTF-8");
            app.note_shell_editing_input(b"git ch", cx);
            app.note_shell_editing_input(b"\t", cx);
            app.note_shell_editing_input(b"\r", cx);
            app.record_command_history_for_sessions(sessions, b"\r");
            assert!(app.terminal.assist.commands.pending_history_entry.is_none());
            let history = app.session.command_history_for("s1").unwrap_or_default();
            assert_eq!(
                history,
                expected.into_iter().map(str::to_owned).collect::<Vec<_>>()
            );
            // Each remote shell completes independently. Echo from s1 cannot
            // become either the command or the raw prefix in s2's history.
            assert!(
                app.session
                    .command_history_for("s2")
                    .unwrap_or_default()
                    .is_empty()
            );
            (
                app.store_blocking_client(),
                app.commands.completion_runtime(),
                app.command_suggestion_context("s1"),
                app.commands.take_persistence_event_receiver().unwrap(),
            )
        });
        if expected.is_some() {
            let event = futures::executor::block_on(events.next()).expect("history persisted");
            cx.update_entity(&app, |app, _| {
                app.commands.note_persistence_event_delivered();
                app.commands.apply_persistence_result(event).unwrap();
            });
        }
        let history = store
            .request_fn(StoreDomain::Commands, |db| db.list_command_history(64))
            .unwrap();
        assert_eq!(
            history
                .iter()
                .map(|entry| entry.command.as_str())
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        let result = futures::executor::block_on(runtime.search_outcome(CompletionQuery {
            context,
            fill_policy: None,
            input: "git ch".into(),
            mode: CompletionMode::History,
            quick: std::sync::Arc::from([]),
            min: 1,
            max: 100,
        }));
        let CompletionSearchOutcome::Ready(result) = result else {
            panic!("history query did not complete");
        };
        assert_eq!(
            result
                .candidates
                .iter()
                .any(|candidate| candidate.insert_text == "git checkout"),
            expected.is_some()
        );
    }

    #[test]
    fn tab_completed_submission_is_persisted_and_available_to_history_suggestions() {
        assert_tab_submission_history(
            "root@embedded:~# git checkout",
            &["s1"],
            Some("git checkout"),
        );
    }

    #[test]
    fn tab_completed_submission_rejects_unrelated_lines_and_missing_prompts() {
        for visible in [
            "$ echo unrelated",
            "$ echo git checkout",
            "git checkout",
            "Password: ",
            "$ ",
        ] {
            assert_tab_submission_history(visible, &["s1"], None);
        }
    }

    #[test]
    fn tab_completed_submission_is_learned_only_for_the_session_that_echoed_it() {
        assert_tab_submission_history("$ git checkout", &["s1", "s2"], Some("git checkout"));
        assert_tab_submission_history("$ git checkout", &["s2"], None);
        assert_tab_submission_history("$ git checkout", &[], None);
    }

    #[test]
    fn ordinary_tracked_submission_still_records_each_successful_sync_session() {
        let dir = TestConfigDir::new("nyaterm-tracked-sync-history");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"git status", cx);
            app.note_shell_editing_input(b"\r", cx);
            app.record_command_history_for_sessions(&["s1", "s2"], b"\r");
            for session in ["s1", "s2"] {
                assert_eq!(
                    app.session.command_history_for(session).unwrap(),
                    &["git status"]
                );
            }
        });
    }

    #[test]
    fn command_accepted_does_not_duplicate_a_freshly_recorded_submission() {
        // A submission reaches history through the typed-input path first,
        // then the shell integration reports the same command through OSC
        // CommandAccepted. Whenever the marked-prompt observation lags the
        // report (fresh session, awaiting snapshot), both paths record and
        // the history panel lists every command twice (#1187).
        let dir = TestConfigDir::new("nyaterm-history-duplicate");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"ls", cx);
            app.note_shell_editing_input(b"\r", cx);
            app.record_command_history_for_sessions(&["s1"], b"ls\r");
            app.session
                .extend_pending_events([nyaterm_transport::SessionEvent::CommandAccepted {
                    session_id: "s1".to_string(),
                    command: "ls".to_string(),
                }]);
            app.drain_session_events(cx);
            assert_eq!(
                app.session.command_history_for("s1"),
                Some(vec!["ls".to_string()]),
                "the accepted-command report must not duplicate the submission already recorded"
            );
        });
    }

    fn assert_command_history_trace(trace: &[(&str, bool)], expected: &[&str]) {
        let dir = TestConfigDir::new("nyaterm-history-reconciliation");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            for &(command, accepted) in trace {
                if accepted {
                    app.session.extend_pending_events([
                        nyaterm_transport::SessionEvent::CommandAccepted {
                            session_id: "s1".into(),
                            command: command.into(),
                        },
                    ]);
                    app.drain_session_events(cx);
                } else {
                    app.note_shell_editing_input(command.as_bytes(), cx);
                    app.note_shell_editing_input(b"\r", cx);
                    app.record_command_history_for_sessions(&["s1"], b"\r");
                }
            }
            assert_eq!(app.session.command_history_for("s1").unwrap(), expected);
        });
    }

    #[test]
    fn command_history_preserves_consecutive_executions_with_immediate_reports() {
        assert_command_history_trace(
            &[
                ("ls", false),
                ("ls", true),
                ("ls", false),
                ("ls", true),
                ("pwd", false),
                ("pwd", true),
            ],
            &["pwd", "ls", "ls"],
        );
    }

    #[test]
    fn command_history_reconciles_batched_reports_without_reordering_submissions() {
        assert_command_history_trace(
            &[("ls", false), ("pwd", false), ("ls", true), ("pwd", true)],
            &["pwd", "ls"],
        );
    }

    #[test]
    fn command_history_osc_only_reports_leave_other_submissions_pending() {
        assert_command_history_trace(
            &[
                ("ls", false),
                ("pwd", false),
                ("echo", true),
                ("ls", true),
                ("pwd", true),
            ],
            &["echo", "pwd", "ls"],
        );
    }

    #[test]
    fn command_history_preserves_repeated_executions_with_only_input() {
        assert_command_history_trace(
            &[("ls", false), ("ls", false), ("pwd", false)],
            &["pwd", "ls", "ls"],
        );
    }

    #[test]
    fn command_history_preserves_repeated_executions_with_only_shell_reports() {
        assert_command_history_trace(
            &[("ls", true), ("ls", true), ("pwd", true)],
            &["pwd", "ls", "ls"],
        );
    }

    #[test]
    fn command_history_delayed_report_does_not_consume_newer_sensitive_submission() {
        let dir = TestConfigDir::new("nyaterm-history-sensitive-report");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.record_submitted_command_history(&["s1"], vec!["ls".into()]);
            app.commands.mark_completion_sensitive("s1");
            app.commands.complete_completion_submission("s1");
            app.session.extend_pending_events([
                nyaterm_transport::SessionEvent::CommandAccepted {
                    session_id: "s1".into(),
                    command: "ls".into(),
                },
                nyaterm_transport::SessionEvent::CommandAccepted {
                    session_id: "s1".into(),
                    command: "synthetic-private-input".into(),
                },
            ]);
            app.drain_session_events(cx);
            assert_eq!(app.session.command_history_for("s1").unwrap(), &["ls"]);
        });
    }

    #[test]
    fn command_history_learns_each_execution_once_globally_and_in_its_shell_scope() {
        use futures::StreamExt as _;
        use nyaterm_completion_runtime::runtime::CompletionQuery;
        use nyaterm_core::completion::types::{
            CompletionMode, CompletionScope, ShellCommandContext, ShellDialect,
        };
        use nyaterm_store::StoreDomain;

        for input_has_scope in [false, true] {
            let dir = TestConfigDir::new("nyaterm-history-learning-once");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
            let context = ShellCommandContext {
                scope: CompletionScope::new(&["history-learning-test"]),
                dialect: ShellDialect::Bash,
                command_events: true,
            };
            let (store, runtime, mut events) = cx.update_entity(&app, |app, _| {
                if input_has_scope {
                    app.commands
                        .set_command_context("s1".into(), context.clone());
                }
                for _ in 0..2 {
                    app.commands.mark_completion_confirmed("s1", true);
                    app.record_submitted_command_history(&["s1"], vec!["ls".into()]);
                }
                (
                    app.store_blocking_client(),
                    app.commands.completion_runtime(),
                    app.commands.take_persistence_event_receiver().unwrap(),
                )
            });
            // Finish both input observations before checking what reports add.
            for _ in 0..2 {
                futures::executor::block_on(events.next()).expect("input history persisted");
            }
            cx.update_entity(&app, |app, cx| {
                app.commands
                    .set_command_context("s1".into(), context.clone());
                for _ in 0..2 {
                    app.session.extend_pending_events([
                        nyaterm_transport::SessionEvent::CommandAccepted {
                            session_id: "s1".into(),
                            command: "ls".into(),
                        },
                    ]);
                }
                app.drain_session_events(cx);
                assert_eq!(
                    app.session.command_history_for("s1").unwrap(),
                    &["ls", "ls"]
                );
            });
            // A search is ordered after all observations on the completion worker.
            futures::executor::block_on(runtime.search_outcome(CompletionQuery {
                context: context.clone(),
                fill_policy: None,
                input: "ls".into(),
                mode: CompletionMode::History,
                quick: std::sync::Arc::from([]),
                min: 1,
                max: 100,
            }));
            let snapshot = store
                .request_fn(StoreDomain::Commands, |db| db.completion_history_snapshot())
                .unwrap();
            assert_eq!(snapshot.global_history.len(), 1);
            assert_eq!(snapshot.global_history[0].use_count, 2);
            assert_eq!(snapshot.scoped_history.len(), 1);
            assert_eq!(snapshot.scoped_history[0].use_count, 2);
            assert_eq!(snapshot.scoped_history[0].scope, context.scope);
        }
    }

    #[test]
    fn a_background_disconnect_allows_a_fresh_binding_on_reconnect() {
        use nyaterm_core::terminal::file_context::ShellFileContext;
        let dir = TestConfigDir::new("nyaterm-background-file-context");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "active");
        cx.update_entity(&app, |app, cx| {
            let mut context = ShellFileContext {
                binding: "0123456789abcdef0123456789abcdef".into(),
                instance: 123,
                user: 1000,
                sequence: 1,
                home: "/home/test".into(),
                cwd: "/tmp".into(),
            };
            app.terminal.editing.activate("background");
            app.terminal
                .editing
                .state_mut()
                .file_context
                .observe(Some(&context));
            app.terminal
                .editing
                .state_mut()
                .file_context
                .note_input(b"sudo -i\r");
            app.terminal.editing.activate("active");
            app.mark_session_disconnected("background", cx);
            context.binding = "abcdef0123456789abcdef0123456789".into();
            let state = app.terminal.editing.sessions.get_mut("background").unwrap();
            assert!(state.file_context.current().is_none());
            state.file_context.observe(Some(&context));
            assert_eq!(state.file_context.current(), Some(&context));
        });
    }
    use nyaterm_terminal::selection::{TerminalCellSide, TerminalSelectionEndpoint};

    struct InputHost;

    #[test]
    fn half_cell_selection_deletes_and_replaces_only_the_highlighted_input() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-half-cell");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcdef", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abcdef".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            app.terminal.selection.session_id = Some("s1".into());
            for (start_col, start_side, end_col, end_side, expected) in [
                (
                    3,
                    TerminalCellSide::Left,
                    5,
                    TerminalCellSide::Left,
                    Some((1, 3)),
                ),
                (
                    5,
                    TerminalCellSide::Left,
                    3,
                    TerminalCellSide::Left,
                    Some((1, 3)),
                ),
                (
                    3,
                    TerminalCellSide::Left,
                    3,
                    TerminalCellSide::Right,
                    Some((1, 2)),
                ),
                (3, TerminalCellSide::Right, 4, TerminalCellSide::Left, None),
                (
                    1,
                    TerminalCellSide::Right,
                    4,
                    TerminalCellSide::Left,
                    Some((0, 2)),
                ),
                (1, TerminalCellSide::Left, 4, TerminalCellSide::Left, None),
            ] {
                app.terminal.selection.selection = Some(TerminalSelection {
                    anchor: TerminalSelectionEndpoint::new(
                        TerminalBufferCellPos::new(0, start_col),
                        start_side,
                    ),
                    head: TerminalSelectionEndpoint::new(
                        TerminalBufferCellPos::new(0, end_col),
                        end_side,
                    ),
                    all_buffer: false,
                    mode: nyaterm_terminal::selection::TerminalSelectionMode::Linear,
                });
                app.begin_smart_input_selection();
                app.commit_smart_input_selection(cx);
                let range = app.smart_cursor_selected_input_range();
                assert_eq!(
                    range.as_ref().map(|range| (range.start, range.end)),
                    expected
                );
                if let Some(range) = range {
                    let state = app.terminal.editing.state().unwrap();
                    let delete = plan_edit(
                        &state.model.input,
                        state.model.version,
                        EditIntent::Delete(range.start..range.end),
                    )
                    .unwrap();
                    let replace = plan_edit(
                        &state.model.input,
                        state.model.version,
                        EditIntent::Replace {
                            range: range.start..range.end,
                            text: "X",
                        },
                    )
                    .unwrap();
                    let mut deleted = "abcdef".to_string();
                    deleted.replace_range(range.start..range.end, "");
                    let mut replaced = "abcdef".to_string();
                    replaced.replace_range(range.start..range.end, "X");
                    assert_eq!(delete.predicted.value, deleted);
                    assert_eq!(replace.predicted.value, replaced);
                }
            }
        });
    }

    #[test]
    fn foreground_echo_cannot_move_delete_or_replace_shell_input() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-foreground");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"cat", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ cat".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
            app.note_shell_editing_input(b"\r", cx);
            app.note_shell_editing_input(b"abcdef", cx);
            app.terminal
                .seed_session_view("s1".into(), "abcdef".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert_eq!(
                app.terminal.editing.state().unwrap().capability,
                EditCapability::EchoMatched
            );
            assert!(!app.can_use_smart_cursor_selection());
            assert!(!app.move_smart_input_cursor(1, cx));
            let range =
                nyaterm_core::terminal::input_tracker::InputSelectionRange::new(1, 4).unwrap();
            assert!(!app.delete_smart_input_selection(range, cx));
            assert!(!app.replace_smart_input_selection(range, "X", cx));
            assert!(!app.replace_smart_input_selection_with_paste(range, "X", cx));
            app.terminal.editing.activate("other");
            assert!(
                app.terminal.editing.sessions["s1"]
                    .model
                    .input
                    .value
                    .is_empty()
            );
        });
    }

    #[test]
    fn input_is_confirmed_again_after_clear_wipes_the_screen() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-clear");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            // The view is rebuilt from the whole byte stream each time, which
            // is exactly what one persistent screen would have received.
            let mut stream = String::new();
            let mut feed = |app: &mut crate::features::NyaTermApp, text: &str| {
                stream.push_str(text);
                app.terminal
                    .seed_session_view("s1".into(), stream.clone(), "UTF-8");
            };
            feed(app, "\x1b]133;A\x07$ \x1b]133;B\x07");
            app.note_shell_editing_input(b"clear", cx);
            feed(app, "clear");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.command_suggestion_input_is_confirmed(), "before clear");
            app.note_shell_editing_input(b"\r", cx);
            // The shell has not reported the command start yet, so the marked
            // line is still on screen. It must not come back as new input.
            app.reconcile_shell_editing("s1", cx);
            assert!(app.terminal.editing.predicted_input().value.is_empty());
            feed(app, "\r\n\x1b]133;C\x07");
            app.reconcile_shell_editing("s1", cx);
            feed(
                app,
                "\x1b[H\x1b[2J\x1b[3J\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07",
            );
            app.reconcile_shell_editing("s1", cx);
            app.note_shell_editing_input(b"cd /", cx);
            feed(app, "cd /");
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state().unwrap();
            assert!(
                app.command_suggestion_input_is_confirmed(),
                "after clear: phase={:?} mapping={} desynced={} value={:?}",
                state.model.phase,
                state.mapping.is_some(),
                state.model.input.desynced,
                state.model.input.value,
            );
            assert_eq!(app.terminal.editing.predicted_input().value, "cd /");
        });
    }

    #[test]
    fn docker_line_editor_supports_custom_prompt_but_loses_permission_on_cat() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-docker-context");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"docker exec -it box sh", cx);
            app.note_shell_editing_input(b"\r", cx);
            app.note_shell_editing_input(b"cat", cx);
            app.terminal
                .seed_session_view("s1".into(), "custom> cat".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
            app.note_shell_editing_input(b"\r", cx);
            app.note_shell_editing_input(b"abcdef", cx);
            app.terminal
                .seed_session_view("s1".into(), "abcdef".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(!app.can_use_smart_cursor_selection());
        });
    }

    impl Render for InputHost {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn native_ime_ignores_disabled_legacy_setting_and_commits_selection_replacement_once() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-ime");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        let manager = cx.update_entity(&app, |app, _| app.session.manager_handle());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let info = manager
            .create_telnet_session(nyaterm_transport::TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                raw_tcp: true,
                ..nyaterm_transport::TelnetSessionConfig::default()
            })
            .unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        cx.update_entity(&app, |app, cx| {
            let metadata = app.session.metadata("s1").unwrap().clone();
            app.session.register_session_metadata(&info.id, metadata);
            app.session.select_active_session(&info.id);
            app.note_shell_editing_input(b"abcdef", cx);
            app.terminal
                .seed_session_view(info.id.clone(), "$ abcdef".into(), "UTF-8");
            app.reconcile_shell_editing(&info.id, cx);
            app.terminal.selection.session_id = Some(info.id.clone());
            app.terminal.selection.selection = Some(TerminalSelection {
                anchor: TerminalBufferCellPos::new(0, 3).into(),
                head: TerminalBufferCellPos::new(0, 6).into(),
                all_buffer: false,
                mode: nyaterm_terminal::selection::TerminalSelectionMode::Linear,
            });
            app.begin_smart_input_selection();
            app.commit_smart_input_selection(cx);
            assert!(app.smart_cursor_selected_input_range().is_some());
        });
        let (_, ref mut vcx) = cx.add_window_view(|_, _| InputHost);
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut settings = app.settings.summary().clone();
                settings.interaction_mac_ime_compatibility = false;
                app.settings.replace_summary(settings);
                let version = app.terminal.editing.state().unwrap().model.version;
                app.replace_and_mark_text_in_range(None, "zhong", None, window, cx);
                assert_eq!(app.terminal.input.ime.text(), "zhong");
                assert_eq!(
                    app.selected_text_range(false, window, cx).unwrap().range,
                    5..5
                );
                assert_eq!(app.terminal.editing.state().unwrap().model.version, version);
                let key = gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke {
                        key: "中".into(),
                        key_char: Some("中".into()),
                        modifiers: gpui::Modifiers::default(),
                    },
                    is_held: false,
                    prefer_character_input: false,
                };
                assert!(app.terminal_should_defer_key_text_to_input_handler(&key));
                app.replace_text_in_range(None, "中文", window, cx);
                assert!(app.terminal.input.ime.text().is_empty());
                assert_eq!(app.terminal.input.ime.selection(), 0..0);
                assert_eq!(app.terminal.editing.predicted_input().value, "a中文ef");
                assert_eq!(
                    app.terminal.editing.state().unwrap().model.version,
                    version + 1
                );
                assert_eq!(
                    app.terminal.editing.state().unwrap().model.phase,
                    EditPhase::Pending
                );
            })
        });
        let expected = "\x1b[D\x1b[D\x7f\x7f\x7f中文".as_bytes();
        let mut received = vec![0; expected.len()];
        peer.read_exact(&mut received).unwrap();
        assert_eq!(received, expected);
        peer.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let error = peer.read(&mut [0]).unwrap_err();
        assert!(matches!(
            error.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ));
        manager.close(&info.id).unwrap();
    }

    #[test]
    fn nested_shell_echo_enables_editing_even_with_suppressed_or_disabled_suggestions() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-nested");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            let mut settings = app.settings.summary().clone();
            settings.interaction_command_suggestions_enabled = false;
            app.settings.replace_summary(settings);
            app.terminal.assist.commands.suppression = CommandSuggestionSuppression::CommandRunning;
            app.note_shell_editing_input(b"echo abc", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ echo abc".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state().unwrap();
            assert_eq!(state.model.input.value, "echo abc");
            assert_eq!(state.model.phase, EditPhase::Ready);
            assert_eq!(state.capability, EditCapability::EchoMatched);
            assert!(app.can_use_smart_cursor_selection());
            app.clear_command_suggestion_draft(cx);
            assert_eq!(app.terminal.editing.predicted_input().value, "echo abc");
        });
    }

    #[test]
    fn submitted_marked_outer_command_does_not_poison_unmarked_child_input() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-outer-boundary");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"docker exec box sh", cx);
            app.terminal.seed_session_view(
                "s1".into(),
                "$ \x1b]133;B\x07docker exec box sh".into(),
                "UTF-8",
            );
            app.reconcile_shell_editing("s1", cx);
            app.note_shell_editing_input(b"\r", cx);
            app.terminal.assist.commands.suppression = CommandSuggestionSuppression::CommandRunning;
            // Child typing may precede delivery of the outer shell's OSC C.
            app.note_shell_editing_input(b"echo abc", cx);
            app.terminal
                .seed_session_view("s1".into(), "\x1b]133;C\x07$ e".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(!app.terminal.editing.predicted_input().desynced);
            assert_eq!(app.terminal.editing.predicted_input().value, "echo abc");
            assert!(!app.can_use_smart_cursor_selection());
            app.terminal
                .seed_session_view("s1".into(), "$ echo abc".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert_eq!(
                app.terminal.editing.state().unwrap().capability,
                EditCapability::EchoMatched
            );
            assert!(app.can_use_smart_cursor_selection());
            // The unmarked child shell never emits OSC 133; a confirmed prompt
            // echo releases the outer command's suppression instead.
            assert!(!app.terminal.assist.commands.suppression.is_suppressed());
        });
    }

    #[test]
    fn selection_is_retained_and_write_failure_keeps_input_and_selection() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-selection");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcdef", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abcdef".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            let selection = TerminalSelection::from_range(
                TerminalBufferCellPos::new(0, 3),
                TerminalBufferCellPos::new(0, 5),
            );
            app.terminal.selection.session_id = Some("s1".into());
            app.terminal.selection.selection = Some(selection);
            app.terminal.selection.dragging = true;
            app.begin_smart_input_selection();
            app.finish_terminal_selection(
                &MouseUpEvent {
                    button: MouseButton::Left,
                    ..MouseUpEvent::default()
                },
                cx,
            );
            assert_eq!(app.terminal.selection.selection, Some(selection));
            let range = app.smart_cursor_selected_input_range().unwrap();
            assert_eq!((range.start, range.end), (1, 4));
            // The fixture deliberately has no live transport; a rejected write
            // consumes the edit gesture without sending a fallback character.
            assert!(app.replace_smart_input_selection(range, "X", cx));
            assert_eq!(app.terminal.editing.predicted_input().value, "abcdef");
            assert_eq!(app.terminal.selection.selection, Some(selection));
            assert_eq!(
                app.terminal.editing.state().unwrap().model.phase,
                EditPhase::Ready
            );
        });
    }

    #[test]
    fn partial_echo_cannot_confirm_and_ordinary_input_invalidates_edit_selection() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-echo");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abc", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ ab".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert_eq!(
                app.terminal.editing.state().unwrap().model.phase,
                EditPhase::Pending
            );
            assert!(!app.can_use_smart_cursor_selection());
            app.terminal
                .seed_session_view("s1".into(), "$ abc".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            app.terminal.selection.session_id = Some("s1".into());
            app.terminal.selection.selection = Some(TerminalSelection::from_range(
                TerminalBufferCellPos::new(0, 2),
                TerminalBufferCellPos::new(0, 3),
            ));
            app.begin_smart_input_selection();
            app.commit_smart_input_selection(cx);
            assert!(app.smart_cursor_selected_input_range().is_some());
            app.note_shell_editing_input(b"d", cx);
            assert!(app.smart_cursor_selected_input_range().is_none());
            assert_eq!(app.terminal.editing.predicted_input().value, "abcd");
            app.terminal
                .seed_session_view("s1".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            app.commit_smart_input_selection(cx);
            assert!(app.smart_cursor_selected_input_range().is_none());
        });
    }

    #[test]
    fn password_and_native_mouse_modes_cannot_authorize_shell_edits() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-gates");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abc", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abc\x1b[?1000h".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(!app.can_use_smart_cursor_selection());
            app.terminal
                .seed_session_view("s1".into(), "$ abc".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
            app.sync_input.toggle_broadcast_to_all();
            assert!(!app.can_use_smart_cursor_selection());
            app.sync_input.toggle_broadcast_to_all();
            app.terminal.assist.credential_prompt_input_until_ms = u64::MAX;
            app.note_shell_editing_input(b"secret", cx);
            assert!(app.terminal.editing.predicted_input().value.is_empty());
            assert!(!app.can_use_smart_cursor_selection());
        });
    }

    #[test]
    fn free_type_draft_cancel_and_reload_retire_gestures_without_losing_input() {
        let dir = TestConfigDir::new("nyaterm-free-type-draft");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcd", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
            let selection = TerminalSelection::from_range(
                TerminalBufferCellPos::new(0, 2),
                TerminalBufferCellPos::new(0, 3),
            );
            app.terminal.selection.session_id = Some("s1".into());
            app.terminal.selection.selection = Some(selection);
            app.begin_smart_input_selection();
            app.commit_smart_input_selection(cx);
            let range = app.smart_cursor_selected_input_range().unwrap();
            app.begin_settings_draft(cx);
            app.toggle_interaction_free_type(cx);
            assert!(app.settings_draft_dirty());
            assert!(!app.can_use_smart_cursor_selection());
            assert!(app.smart_cursor_selected_input_range().is_none());
            assert!(!app.move_smart_input_cursor(0, cx));
            assert!(!app.delete_smart_input_selection(range, cx));
            assert!(!app.replace_smart_input_selection(range, "x", cx));
            assert!(!app.replace_smart_input_selection_with_paste(range, "x", cx));
            assert_eq!(app.terminal.selection.selection, Some(selection));
            assert_eq!(app.terminal.editing.assist_input().value, "abcd");
            assert!(app.command_suggestions_allowed_for_session("s1"));
            app.cancel_settings(cx);
            assert!(app.can_use_smart_cursor_selection());
            assert!(app.smart_cursor_selected_input_range().is_none());

            let state = app.terminal.editing.state_mut();
            let plan =
                plan_edit(&state.model.input, state.model.version, EditIntent::Move(2)).unwrap();
            assert!(state.model.accept_plan(plan, Instant::now()));
            let snapshot = app.terminal_snapshot_for_session(Some("s1"), 0);
            app.terminal.editing.state_mut().pending_evidence = Some(
                crate::features::terminal::editing_state::SnapshotEvidence::from_snapshot(
                    &snapshot,
                ),
            );
            app.schedule_shell_edit_confirmation_timeout(cx);
            assert!(app.move_smart_input_cursor(0, cx));
            let mut settings = app.settings.summary().clone();
            settings.interaction_free_type_enabled = false;
            app.apply_gpui_settings(settings, cx);
            let state = app.terminal.editing.state().unwrap();
            assert_eq!(state.model.phase, EditPhase::Pending);
            assert_eq!(state.model.queued_cursor, None);
            assert!(state.pending_evidence.is_some());
            assert!(state.confirmation_task.is_some());
            app.terminal
                .seed_session_view("s1".into(), "$ abcd\x1b[2D".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert_eq!(
                app.terminal.editing.state().unwrap().model.phase,
                EditPhase::Ready
            );
            assert_eq!(app.terminal.editing.predicted_input().cursor, 2);
            assert!(!app.can_use_smart_cursor_selection());
            let mut settings = app.settings.summary().clone();
            settings.interaction_free_type_enabled = true;
            app.apply_gpui_settings(settings, cx);
            assert!(app.can_use_smart_cursor_selection());
            assert!(
                app.terminal
                    .editing
                    .state()
                    .unwrap()
                    .model
                    .queued_cursor
                    .is_none()
            );
        });
    }

    #[test]
    fn free_type_apply_persists_and_reloads_into_another_window() {
        let dir = TestConfigDir::new("nyaterm-free-type-save");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.begin_settings_draft(cx);
            app.toggle_interaction_free_type(cx);
            app.apply_settings_draft(false, cx);
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if cx.read_entity(&app, |app, _| !app.settings_draft_dirty()) {
                break;
            }
            assert!(Instant::now() < deadline, "free type save did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
        let saved = cx.read_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        });
        assert!(!saved.interaction_free_type_enabled);
        let other_dir = TestConfigDir::new("nyaterm-free-type-other-window");
        let other = app_with_visible_local_session(&mut cx, other_dir.path(), "s2");
        cx.update_entity(&other, |app, cx| {
            app.note_shell_editing_input(b"abcd", cx);
            app.terminal
                .seed_session_view("s2".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s2", cx);
            assert!(app.can_use_smart_cursor_selection());
            app.terminal.editing.state_mut().model.queued_cursor = Some(0);
            app.apply_gpui_settings(saved, cx);
            assert!(!app.can_use_smart_cursor_selection());
            assert!(
                app.terminal
                    .editing
                    .state()
                    .unwrap()
                    .model
                    .queued_cursor
                    .is_none()
            );
            assert_eq!(app.terminal.editing.assist_input().value, "abcd");
        });
    }

    #[test]
    fn pending_clicks_keep_latest_target_and_timeout_cancels_it() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-queued");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcd", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state_mut();
            let plan =
                plan_edit(&state.model.input, state.model.version, EditIntent::Move(2)).unwrap();
            assert!(state.model.accept_plan(plan, Instant::now()));
            assert!(app.move_smart_input_cursor(1, cx));
            assert!(app.move_smart_input_cursor(0, cx));
            assert_eq!(
                app.terminal.editing.state().unwrap().model.queued_cursor,
                Some(0)
            );
            assert!(app.smart_cursor_selected_input_range().is_none());
            app.terminal.editing.state_mut().model.last_input_at =
                Some(Instant::now() - EDIT_CONFIRMATION_TIMEOUT);
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state().unwrap();
            assert_eq!(state.model.phase, EditPhase::Uncertain);
            assert_eq!(state.model.queued_cursor, None);
            assert!(!app.can_use_smart_cursor_selection());
        });
    }

    #[test]
    fn snapshotless_output_cannot_reauthorize_edits_from_cached_cells() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-stale-frame");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcd", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state_mut();
            state.invalidate();
            state.awaiting_snapshot = true;
            app.reconcile_shell_editing("s1", cx);
            assert!(!app.can_use_smart_cursor_selection());
            assert_eq!(
                app.terminal.editing.state().unwrap().model.phase,
                EditPhase::Uncertain
            );
            app.terminal.editing.state_mut().awaiting_snapshot = false;
            app.terminal
                .seed_session_view("s1".into(), "$ abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
        });
    }

    #[test]
    fn ending_marked_input_cancels_queued_edit_instead_of_using_unmarked_echo() {
        let dir = TestConfigDir::new("nyaterm-shell-edit-boundary");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, cx| {
            app.note_shell_editing_input(b"abcd", cx);
            app.terminal
                .seed_session_view("s1".into(), "$ \x1b]133;B\x07abcd".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            assert!(app.can_use_smart_cursor_selection());
            app.terminal.editing.state_mut().model.phase = EditPhase::Pending;
            app.terminal.editing.state_mut().model.queued_cursor = Some(0);
            app.terminal
                .seed_session_view("s1".into(), "$ abcd\x1b]133;C\x07".into(), "UTF-8");
            app.reconcile_shell_editing("s1", cx);
            let state = app.terminal.editing.state().unwrap();
            assert_eq!(state.model.queued_cursor, None);
            assert_eq!(state.model.phase, EditPhase::Uncertain);
            assert!(state.model.input.desynced);
            assert!(!app.can_use_smart_cursor_selection());
        });
    }
}
