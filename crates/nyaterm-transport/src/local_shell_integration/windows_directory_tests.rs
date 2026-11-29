//! Run separately from the workspace tests to avoid competing ConPTY startups.

use std::time::{Duration, Instant};

use nyaterm_terminal::TerminalCore;

use crate::directory_command::{DirectoryShell, build_directory_change_command};
use crate::session::ManagedSession;
use crate::{LocalSessionConfig, SessionEvent, SessionManager};

fn advance_terminal(manager: &SessionManager, id: &str, terminal: &mut TerminalCore, data: &[u8]) {
    terminal.advance(data);
    for reply in terminal.take_effects().pty_write {
        manager.write_raw(id, &reply).unwrap();
    }
}

fn wait_for_cwd(
    manager: &SessionManager,
    id: &str,
    terminal: &mut TerminalCore,
    expected: &std::path::Path,
) {
    // PowerShell may expand a short TEMP path or normalize its drive casing.
    let expected = std::fs::canonicalize(expected).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut visible = Vec::new();
    let mut matched = false;
    while Instant::now() < deadline && !matched {
        for event in manager.drain_events(128).unwrap().events {
            match event {
                SessionEvent::CwdChanged { session_id, cwd } if session_id == id => {
                    matched |= std::fs::canonicalize(cwd).is_ok_and(|actual| actual == expected);
                }
                SessionEvent::CommandContext { context, .. } => {
                    assert!(
                        !context.command_events,
                        "CWD-only hooks must not claim command tracking"
                    );
                }
                SessionEvent::Output { data, .. } => {
                    advance_terminal(manager, id, terminal, &data);
                    visible.extend(data);
                }
                SessionEvent::Error { .. } | SessionEvent::CleanupFailed { .. } => {
                    panic!("controlled native shell session failed");
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matched,
        "native shell did not report the expected fixture directory"
    );
    assert!(!visible.windows(6).any(|part| part == b"\x1b]9;9;"));
}

fn directory_round_trip(program: &str, args: &[&str], dialect: DirectoryShell) {
    let root = tempfile::tempdir().unwrap();
    let initial = root.path().join("中文 空格;100% !");
    let next = initial.join("child");
    std::fs::create_dir_all(&next).unwrap();
    let manager = SessionManager::new();
    let session = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some(program.into()),
            shell_args: args.iter().map(|arg| (*arg).into()).collect(),
            working_dir: Some(initial.clone()),
            cols: 240,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(manager.local_directory_shell(&session.id), Some(dialect));
    assert_eq!(manager.local_cwd_hook_installed(&session.id), Some(true));
    let mut terminal = TerminalCore::new(240, 24);
    wait_for_cwd(&manager, &session.id, &mut terminal, &initial);
    // CMD can enter this fixture through a relative name, but cannot safely
    // accept its full path as interactive input because it contains % and !.
    let command: String = if dialect == DirectoryShell::Cmd {
        "cd child".into()
    } else {
        build_directory_change_command(next.to_str().unwrap(), dialect, false).unwrap()
    };
    manager
        .write_raw(&session.id, format!("{command}\r").as_bytes())
        .unwrap();
    wait_for_cwd(&manager, &session.id, &mut terminal, &next);
    manager.write_raw(&session.id, b"cd ..\r").unwrap();
    wait_for_cwd(&manager, &session.id, &mut terminal, &initial);
    manager.write_raw(&session.id, b"exit\r").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut exit_status = None;
    while Instant::now() < deadline && exit_status.is_none() {
        for event in manager.drain_events(128).unwrap().events {
            match event {
                SessionEvent::Output { data, .. } => {
                    advance_terminal(&manager, &session.id, &mut terminal, &data);
                }
                SessionEvent::Error { .. } | SessionEvent::CleanupFailed { .. } => {
                    panic!("controlled native shell session failed");
                }
                _ => {}
            }
        }
        // ConPTY can keep the output pipe open until the host closes the PTY.
        // Check the shell process itself before close() can terminate it.
        {
            let mut sessions = manager.sessions.lock().unwrap();
            let ManagedSession::Local(local) = sessions.get_mut(&session.id).unwrap() else {
                panic!("expected local shell session");
            };
            exit_status = local.child.try_wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    manager.close(&session.id).unwrap();
    assert!(
        exit_status.is_some_and(|status| status.success()),
        "native shell did not exit successfully"
    );
    assert!(manager.list_sessions().unwrap().is_empty());
}

#[test]
#[ignore = "real ConPTY; run in the Windows native-directory CI step"]
fn powershell_51_reports_initial_and_changed_directories() {
    directory_round_trip(
        "powershell.exe",
        &["-NoLogo", "-NoProfile"],
        DirectoryShell::PowerShell,
    );
}

#[test]
#[ignore = "real ConPTY; run in the Windows native-directory CI step"]
fn powershell_7_reports_initial_and_changed_directories() {
    directory_round_trip(
        "pwsh.exe",
        &["-NoLogo", "-NoProfile"],
        DirectoryShell::PowerShell,
    );
}

#[test]
#[ignore = "real ConPTY; run in the Windows native-directory CI step"]
fn cmd_reports_literal_paths_with_delayed_expansion_on_and_off() {
    for mode in ["/V:ON", "/V:OFF"] {
        directory_round_trip("cmd.exe", &["/D", "/Q", mode], DirectoryShell::Cmd);
    }
}

#[test]
#[ignore = "real ConPTY and Nushell; run in the Windows native-directory CI step"]
fn nushell_reports_initial_and_changed_directories() {
    let program = std::env::var("NYATERM_TEST_NU").unwrap_or_else(|_| "nu.exe".into());
    directory_round_trip(&program, &["--no-config-file"], DirectoryShell::Nushell);
}
