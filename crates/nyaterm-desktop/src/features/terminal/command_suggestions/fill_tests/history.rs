use super::{Fixture, key};
use crate::features::session::state::command_history::{
    CommandHistoryFilter, CommandHistorySource,
};

fn record(fixture: &mut Fixture, command: &str) {
    fixture.update(|app, _, id| {
        app.session.record_automatic_command_history(
            id,
            "history-execution",
            command,
            "__DF_CMD_START_history-execution__",
            CommandHistorySource::Mcp,
            false,
        );
        app.terminal
            .view
            .views
            .get_mut(id)
            .unwrap()
            .protocol_state
            .bracketed_paste = true;
    });
}

#[test]
fn automatic_history_single_line_fills_without_enter_or_learning_even_with_suggestions_disabled() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo fixture");
    record(&mut f, "echo fixture");
    f.with_window(|app, window, cx, id| {
        let mut settings = app.settings.summary().clone();
        settings.interaction_command_suggestions_enabled = false;
        app.settings.replace_summary(settings);
        app.toggle_broadcast_to_all(cx);
        app.activate_history_command(id, "history-execution", window, cx);
        assert_eq!(app.terminal.editing.predicted_input().value, "echo fixture");
        assert_eq!(app.session.session_history_snapshot(id).len(), 1);
        assert!(app.commands.command_history().is_empty());
    });
    f.receive(b"\x1b[200~echo fixture\x1b[201~");
    f.assert_quiet();
}

#[test]
fn automatic_history_multiline_always_reviews_and_never_sends_line_by_line() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo first\necho second");
    record(&mut f, "echo first\necho second");
    f.with_window(|app, window, cx, id| {
        let mut settings = app.settings.summary().clone();
        settings.terminal_show_multi_line_paste_dialog = false;
        app.settings.replace_summary(settings);
        app.activate_history_command(id, "history-execution", window, cx);
        assert!(app.history_paste_review_active());
        let editor = app.terminal.paste_review_editor().unwrap();
        assert_eq!(editor.read(cx).value(cx), "echo first\necho second");
        app.send_multi_line_paste_by_line(window, cx);
        let mut shortcut = key("l");
        shortcut.keystroke.modifiers.control = true;
        assert!(app.handle_multi_line_paste_key_down(&shortcut, window, cx));
        assert!(app.history_paste_review_active());
    });
    f.assert_quiet();
    f.with_window(|app, window, cx, id| {
        app.direct_multi_line_paste(window, cx);
        assert!(!app.history_paste_review_active());
        assert_eq!(
            app.terminal.editing.predicted_input().value,
            "echo first\necho second"
        );
        assert_eq!(app.session.session_history_snapshot(id).len(), 1);
    });
    f.receive(b"\x1b[200~echo first\necho second\x1b[201~");
    f.assert_quiet();
}

#[test]
fn automatic_history_review_rejects_changed_target_input_and_unsafe_terminal_modes() {
    for change in 0..7 {
        let mut f = Fixture::new();
        f.suggest_in_shell("", "echo first\necho second");
        record(&mut f, "echo first\necho second");
        f.with_window(|app, window, cx, id| {
            app.activate_history_command(id, "history-execution", window, cx);
            match change {
                0 => {
                    app.session.select_active_session("fixture");
                }
                1 => {
                    app.terminal.editing.state_mut().model.version += 1;
                }
                2 => {
                    app.terminal
                        .view
                        .views
                        .get_mut(id)
                        .unwrap()
                        .protocol_state
                        .bracketed_paste = false;
                }
                3 => {
                    app.session.metadata_mut(id).unwrap().disconnected = true;
                }
                4 => {
                    app.security.activate_screen_lock("fixture".into());
                }
                5 => {
                    let metadata = app.session.metadata(id).unwrap().clone();
                    app.session.register_session_metadata(id, metadata);
                }
                6 => {
                    app.terminal
                        .view
                        .views
                        .get_mut(id)
                        .unwrap()
                        .protocol_state
                        .alternate_screen = true;
                }
                _ => unreachable!(),
            }
            app.direct_multi_line_paste(window, cx);
            assert!(app.history_paste_review_active());
            assert_eq!(app.session.session_history_snapshot(id).len(), 1);
        });
        f.assert_quiet();
    }
}

#[test]
fn history_actions_use_stable_ids_across_new_records_filters_and_deletion() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo original");
    record(&mut f, "echo original");
    f.with_window(|app, window, cx, id| {
        app.session.record_command_history(id, "echo newer");
        app.session
            .set_command_history_filter(id, CommandHistoryFilter::Manual);
        assert_eq!(app.session.session_history_snapshot(id).len(), 1);
        app.activate_history_command(id, "history-execution", window, cx);
        assert_eq!(
            app.terminal.editing.predicted_input().value,
            "echo original"
        );
        app.session.remove_command_from_all_history("echo original");
        app.activate_history_command(id, "history-execution", window, cx);
    });
    f.receive(b"\x1b[200~echo original\x1b[201~");
    f.assert_quiet();
}

#[test]
fn history_review_without_bracketed_paste_can_be_cancelled_without_sending() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo first\necho second");
    record(&mut f, "echo first\necho second");
    f.with_window(|app, window, cx, id| {
        app.terminal
            .view
            .views
            .get_mut(id)
            .unwrap()
            .protocol_state
            .bracketed_paste = false;
        app.preview_history_command(id, "history-execution", window, cx);
        assert!(app.history_paste_fill_unavailable("echo first\necho second"));
        app.direct_multi_line_paste(window, cx);
        assert!(app.history_paste_review_active());
        app.copy_paste_review(cx);
        app.close_multi_line_paste(window, cx);
        assert!(!app.history_paste_review_active());
    });
    f.assert_quiet();
}

#[test]
fn automatic_history_shell_reports_never_populate_global_or_scoped_completion_history() {
    use nyaterm_completion_runtime::runtime::CompletionQuery;
    use nyaterm_core::completion::types::{
        CompletionMode, CompletionScope, ShellCommandContext, ShellDialect,
    };
    use nyaterm_store::StoreDomain;
    use nyaterm_transport::SessionEvent;
    let mut f = Fixture::new();
    let context = ShellCommandContext {
        scope: CompletionScope::new(&["automatic-history-test"]),
        dialect: ShellDialect::Bash,
        command_events: true,
    };
    let (store, runtime) = f.update(|app, cx, id| {
        app.commands.set_command_context(id.into(), context.clone());
        for (execution, command, sensitive) in [
            ("safe-execution", "echo ordinary", false),
            ("private-execution", "echo private-fixture", true),
        ] {
            let wire = format!("__DF_CMD_START_{execution}__");
            app.session.record_automatic_command_history(
                id,
                execution,
                command,
                &wire,
                CommandHistorySource::Ai,
                sensitive,
            );
            app.session.extend_pending_events([
                SessionEvent::CommandAccepted {
                    session_id: id.into(),
                    command: command.into(),
                },
                SessionEvent::CommandAccepted {
                    session_id: id.into(),
                    command: wire,
                },
            ]);
        }
        app.drain_session_events(cx);
        assert_eq!(app.session.session_history_snapshot(id).len(), 1);
        (
            app.store_blocking_client(),
            app.commands.completion_runtime(),
        )
    });
    futures::executor::block_on(runtime.search_outcome(CompletionQuery {
        context,
        fill_policy: None,
        input: "echo".into(),
        mode: CompletionMode::History,
        quick: std::sync::Arc::from([]),
        min: 1,
        max: 100,
    }));
    let snapshot = store
        .request_fn(StoreDomain::Commands, |db| db.completion_history_snapshot())
        .unwrap();
    assert!(snapshot.global_history.is_empty());
    assert!(snapshot.scoped_history.is_empty());
}

#[test]
fn automatic_history_review_fills_edited_script_and_preserves_the_original_record() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo first\necho second");
    record(&mut f, "echo first\necho second");
    f.with_window(|app, window, cx, id| {
        app.preview_history_command(id, "history-execution", window, cx);
        let editor = app.terminal.paste_review_editor().unwrap();
        editor.update(cx, |editor, cx| {
            editor.replace_content("echo changed\necho reviewed", window, cx)
        });
        app.direct_multi_line_paste(window, cx);
        assert_eq!(
            app.session
                .session_history_entry(id, "history-execution")
                .unwrap()
                .command,
            "echo first\necho second"
        );
    });
    f.receive(b"\x1b[200~echo changed\necho reviewed\x1b[201~");
    f.assert_quiet();
}

#[test]
fn automatic_history_single_line_without_bracketed_paste_still_fills_without_enter() {
    let mut f = Fixture::new();
    f.suggest_in_shell("", "echo fixture");
    record(&mut f, "echo fixture");
    f.with_window(|app, window, cx, id| {
        app.terminal
            .view
            .views
            .get_mut(id)
            .unwrap()
            .protocol_state
            .bracketed_paste = false;
        app.activate_history_command(id, "history-execution", window, cx);
        assert_eq!(app.terminal.editing.predicted_input().value, "echo fixture");
    });
    f.receive(b"echo fixture");
    f.assert_quiet();
}
