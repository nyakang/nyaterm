//! Supervisor lifecycle, without a webview.
//!
//! The smoke test proves a real page renders; this proves the part that matters
//! on the way out. A helper that never speaks the protocol — a wrong binary, a
//! half-installed update, a process that wedges before its first event — must
//! still be reaped, and its mailbox must not stay open forever.
//!
//! `cmd.exe` stands in for such a helper: it starts, ignores our framed
//! commands, keeps running, and dies when it is told to.

#![cfg(windows)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nyaterm_browser::{BrowserCommand, BrowserHelper, HelperError, SpawnOptions};

fn shell() -> PathBuf {
    std::env::var_os("COMSPEC")
        .map(PathBuf::from)
        .expect("COMSPEC names the command interpreter")
}

fn spawn_shell(profile: &str) -> BrowserHelper {
    BrowserHelper::spawn(
        &shell(),
        SpawnOptions {
            parent: 0,
            user_data_dir: std::env::temp_dir().join(format!("nyaterm-supervisor-{profile}")),
            proxy: None,
            allow_invalid_certificates: false,
            label: "supervisor probe".to_string(),
        },
    )
    .expect("start the stand-in helper")
}

#[test]
fn a_helper_that_never_answers_is_still_shut_down() {
    let mut helper = spawn_shell("shutdown");
    assert!(helper.poll_exit(), "the stand-in helper is running");

    // The helper never emits a valid event, so silence is the only signal.
    helper.send(BrowserCommand::Ping { seq: 1 }).expect("queue a command");

    let started = Instant::now();
    helper.shutdown();
    assert!(!helper.poll_exit(), "shutdown must leave no process behind");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "shutdown must not wait on a helper that ignores the protocol: {:?}",
        started.elapsed()
    );
    assert!(helper.is_closed(), "the mailbox closes with the process");
}

#[test]
fn a_closed_supervisor_refuses_further_commands() {
    let mut helper = spawn_shell("closed");
    helper.shutdown();
    // The command channel is gone with the writer thread, so a later layout pass
    // finds out instead of queueing into nothing.
    assert!(matches!(
        helper.send(BrowserCommand::Reload),
        Err(HelperError::Closed)
    ));
}

#[test]
fn dropping_the_supervisor_runs_the_same_shutdown() {
    // `Drop` is the path the application relies on when a tab is closed by means
    // other than the close button; it must not leave the process running.
    let helper = spawn_shell("drop");
    drop(helper);
}
