use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use gpui::{Entity, TestAppContext};
use nyaterm_core::completion::types::{CompletionScope, ShellCommandContext, ShellDialect};
use nyaterm_core::models::sessions::ConnectionPostLogin;
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_transport::{SessionEvent, SshSessionConfig, SshSessionProfile, TelnetSessionConfig};

use super::supports_directory_inheritance;
use crate::features::NyaTermApp;
use crate::features::test_support::{app_with_visible_ssh_session, session_focus_test_window};
use crate::models::session::{SessionLaunchConfig, StartupCommandRequest};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn prepare_source(app: &mut NyaTermApp) {
    let mut settings = app.settings.summary().clone();
    settings.terminal_duplicate_inherit_cwd = true;
    settings.interaction_duplicate_session_command_delay_ms = 100;
    app.settings.replace_summary(settings);
    app.session
        .update_cwd("source", "/home/team's 目录;$x".into());
    app.commands.set_command_context(
        "source".into(),
        ShellCommandContext {
            scope: CompletionScope::new(&["inherit-cwd-test"]),
            dialect: ShellDialect::Bash,
            command_events: true,
        },
    );
    let metadata = app.session.metadata_mut("source").unwrap();
    metadata.confirmed_ssh_runtime_mode = Some(SshRuntimeMode::Standard);
    let SessionLaunchConfig::Ssh(config) = &mut metadata.launch_config else {
        panic!("SSH fixture")
    };
    // Exercise the real startup paths without contacting a remote server.
    config.host = "127.0.0.1".into();
    config.port = 0;
}

#[test]
fn directory_inheritance_requires_an_ordinary_known_shell_without_post_login_commands() {
    let mut config = SshSessionConfig::default();
    for dialect in [ShellDialect::Bash, ShellDialect::Zsh, ShellDialect::Fish] {
        assert!(supports_directory_inheritance(&config, dialect));
    }
    for dialect in [
        ShellDialect::Unknown,
        ShellDialect::PowerShell,
        ShellDialect::Cmd,
    ] {
        assert!(!supports_directory_inheritance(&config, dialect));
    }
    config.post_login = Some(ConnectionPostLogin {
        interpret_escapes: false,
        enabled: true,
        command: "tmux attach".into(),
        delay_ms: 0,
        interactive_enabled: false,
        steps: Vec::new(),
    });
    assert!(!supports_directory_inheritance(&config, ShellDialect::Bash));
    config.post_login.as_mut().unwrap().enabled = false;
    assert!(supports_directory_inheritance(&config, ShellDialect::Bash));
    config.post_login.as_mut().unwrap().enabled = true;
    config.post_login.as_mut().unwrap().command = "  ".into();
    assert!(supports_directory_inheritance(&config, ShellDialect::Bash));
    config.ssh_compatibility_mode = true;
    assert!(!supports_directory_inheritance(&config, ShellDialect::Bash));
    config.ssh_compatibility_mode = false;
    config.profile = SshSessionProfile::NetworkDevice;
    assert!(!supports_directory_inheritance(&config, ShellDialect::Bash));
    config.profile = SshSessionProfile::Standard;
    for mode in [SshRuntimeMode::Sftp, SshRuntimeMode::Terminal] {
        config.runtime_mode = mode;
        assert!(!supports_directory_inheritance(&config, ShellDialect::Bash));
    }
}

#[test]
fn duplicate_and_multiplex_freeze_source_directory_and_keep_explicit_commands() {
    for multiplex in [false, true] {
        for scenario in [
            "inherit",
            "disabled",
            "explicit",
            "post-login",
            "missing-cwd",
            "invalid-cwd",
        ] {
            let root = TestConfigDir::new("nyaterm-duplicate-directory-start");
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
            let cx = session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    prepare_source(app);
                    match scenario {
                        "disabled" => app.settings.toggle_terminal_duplicate_inherit_cwd(),
                        "missing-cwd" => app.session.clear_cwd("source"),
                        "invalid-cwd" => {
                            app.session.update_cwd("source", "/tmp\nexit".into());
                        }
                        "post-login" => {
                            let SessionLaunchConfig::Ssh(config) =
                                &mut app.session.metadata_mut("source").unwrap().launch_config
                            else {
                                unreachable!()
                            };
                            config.post_login = Some(ConnectionPostLogin {
                                interpret_escapes: false,
                                enabled: true,
                                command: "sudo -i".into(),
                                delay_ms: 0,
                                interactive_enabled: false,
                                steps: Vec::new(),
                            });
                        }
                        _ => {}
                    }
                    let explicit = (scenario == "explicit")
                        .then(|| StartupCommandRequest::explicit("pwd".into(), 35));
                    if multiplex {
                        app.multiplex_active_ssh_session_with_startup(explicit, window, cx);
                    } else {
                        app.duplicate_active_session_with_startup(explicit, window, cx);
                    }
                    app.session
                        .update_cwd("source", "/changed-after-click".into());
                    let pending = app.session.start.pending_entries().next().unwrap().1;
                    match scenario {
                        "inherit" => {
                            let startup = pending.startup_command.as_ref().unwrap();
                            assert_eq!(startup.command, "cd -- '/home/team'\\''s 目录;$x'");
                            assert_eq!(startup.delay_ms, 100);
                            assert!(startup.is_directory_inheritance());
                        }
                        "explicit" => {
                            let startup = pending.startup_command.as_ref().unwrap();
                            assert_eq!(startup.command, "pwd");
                            assert_eq!(startup.delay_ms, 35);
                            assert!(!startup.is_directory_inheritance());
                        }
                        _ => assert!(pending.startup_command.is_none()),
                    }
                    // Turning the switch off and on while connecting must not
                    // resurrect an inherited command in the pending start.
                    app.toggle_terminal_duplicate_inherit_cwd(cx);
                    if scenario != "disabled" {
                        app.toggle_terminal_duplicate_inherit_cwd(cx);
                        let pending = app.session.start.pending_entries().next().unwrap().1;
                        assert_eq!(pending.startup_command.is_some(), scenario == "explicit");
                    }
                })
            });
        }
    }
}

#[test]
fn directory_inheritance_rejects_unusable_paths_and_inactive_sources() {
    let root = TestConfigDir::new("nyaterm-duplicate-directory-paths");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, _| {
        prepare_source(app);
        for path in [
            "",
            "relative/path",
            "/tmp\nexit",
            "/tmp\r",
            "/tmp\0",
            "/tmp\u{1b}",
        ] {
            app.session.update_cwd("source", path.into());
            assert!(app.inherited_directory_startup_command("source").is_none());
        }
        app.session.update_cwd("source", "/".into());
        assert!(app.inherited_directory_startup_command("source").is_some());
        app.session.metadata_mut("source").unwrap().disconnected = true;
        assert!(app.inherited_directory_startup_command("source").is_none());
        app.session.metadata_mut("source").unwrap().disconnected = false;
        app.session.metadata_mut("source").unwrap().launch_config =
            SessionLaunchConfig::Local(Default::default());
        assert!(app.inherited_directory_startup_command("source").is_none());
    });
}

/// A real queued transport writer with SSH desktop metadata; no SSH server or
/// credentials are needed to observe the exact bytes and competing input.
fn loopback_target(
    app: &Entity<NyaTermApp>,
    cx: &mut TestAppContext,
    confirmed: bool,
) -> (String, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let manager = app.read_with(cx, |app, _| app.session.manager_handle());
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..Default::default()
        })
        .unwrap();
    let (peer, _) = listener.accept().unwrap();
    app.update(cx, |app, _| {
        let mut metadata = app.session.metadata("source").unwrap().clone();
        metadata.confirmed_ssh_runtime_mode = confirmed.then_some(SshRuntimeMode::Standard);
        app.session.register_session_metadata(&info.id, metadata);
        let context = app.commands.command_context("source").unwrap().clone();
        app.commands.set_command_context(info.id.clone(), context);
    });
    (info.id, peer)
}

fn assert_bytes(peer: &mut TcpStream, expected: &[u8]) {
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut bytes = vec![0; expected.len()];
    peer.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
}

fn assert_no_bytes(peer: &mut TcpStream) {
    peer.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut byte = [0];
    match peer.read(&mut byte) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) => {}
        result => panic!("unexpected automatic directory input: {result:?}"),
    }
}

#[test]
fn inherited_directory_is_delayed_sent_once_and_never_broadcast() {
    let root = TestConfigDir::new("nyaterm-inherited-directory-bytes");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, _| prepare_source(app));
    let (id, mut peer) = loopback_target(&app, &mut cx, true);
    let (_, mut other) = loopback_target(&app, &mut cx, true);
    app.update(&mut cx, |app, cx| {
        app.sync_input.toggle_broadcast_to_all();
        let request = app.inherited_directory_startup_command("source").unwrap();
        app.schedule_startup_command(id.clone(), request, cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(99));
    cx.run_until_parked();
    assert_no_bytes(&mut peer);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_bytes(&mut peer, "cd -- '/home/team'\\''s 目录;$x'\r".as_bytes());
    assert_no_bytes(&mut peer);
    assert_no_bytes(&mut other);
}

#[test]
fn directory_inheritance_is_cancelled_by_input_even_before_ssh_mode_confirmation() {
    for confirmed in [false, true] {
        for input in [
            "logical",
            "raw",
            "sensitive",
            "framed",
            "literal",
            "automated",
        ] {
            let root = TestConfigDir::new("nyaterm-inherited-directory-competing-input");
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
            app.update(&mut cx, |app, _| prepare_source(app));
            let (id, mut peer) = loopback_target(&app, &mut cx, confirmed);
            app.update(&mut cx, |app, cx| {
                let request = app.inherited_directory_startup_command("source").unwrap();
                app.schedule_startup_command(id.clone(), request, cx);
                match input {
                    "logical" => app.write_session_input_recorded(&id, b"x"),
                    "raw" => app.write_session_raw_input_recorded(&id, b"x"),
                    "sensitive" => app.write_session_sensitive_input(&id, b"x"),
                    "framed" => app.write_session_wire_input_recorded_as(&id, b"x", b"x"),
                    "literal" => app.write_session_literal_input_recorded(&id, b"x"),
                    "automated" => app.write_automated_terminal_input(&id, b"x", None),
                    _ => unreachable!(),
                }
                .unwrap();
                if !confirmed {
                    let metadata = app.session.metadata_mut(&id).unwrap();
                    metadata.confirm_ssh_runtime_mode(SshRuntimeMode::Standard);
                    let pending = metadata.pending_ssh_startup_command.take().unwrap();
                    app.schedule_startup_command(id.clone(), pending, cx);
                }
            });
            assert_bytes(&mut peer, b"x");
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(200));
            cx.run_until_parked();
            assert_no_bytes(&mut peer);
        }
    }
}

#[test]
fn directory_inheritance_rechecks_settings_and_session_lifetime() {
    for change in [
        "off-on",
        "disconnected",
        "removed",
        "reconnect",
        "sftp",
        "unknown-shell",
    ] {
        let root = TestConfigDir::new("nyaterm-inherited-directory-invalidated");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
        app.update(&mut cx, |app, _| prepare_source(app));
        let (id, mut peer) = loopback_target(&app, &mut cx, true);
        let cx = session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let request = app.inherited_directory_startup_command("source").unwrap();
                app.schedule_startup_command(id.clone(), request, cx);
                match change {
                    "off-on" => {
                        app.toggle_terminal_duplicate_inherit_cwd(cx);
                        app.toggle_terminal_duplicate_inherit_cwd(cx);
                    }
                    "disconnected" => app.mark_session_disconnected(&id, cx),
                    "removed" => app.remove_session_state(&id, cx),
                    "reconnect" => app.reconnect_session(id.clone(), window, cx),
                    "sftp" => {
                        app.session
                            .metadata_mut(&id)
                            .unwrap()
                            .confirmed_ssh_runtime_mode = Some(SshRuntimeMode::Sftp)
                    }
                    "unknown-shell" => {
                        let mut context = app.commands.command_context(&id).unwrap().clone();
                        context.dialect = ShellDialect::Unknown;
                        app.commands.set_command_context(id.clone(), context);
                    }
                    _ => unreachable!(),
                }
            })
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        assert_no_bytes(&mut peer);
    }
}

#[test]
fn inherited_directory_waits_for_mode_confirmation_and_survives_start_retry() {
    let root = TestConfigDir::new("nyaterm-inherited-directory-ready");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
    app.update(&mut cx, |app, _| prepare_source(app));
    let (id, mut peer) = loopback_target(&app, &mut cx, false);
    app.update(&mut cx, |app, cx| {
        let request = app.inherited_directory_startup_command("source").unwrap();
        app.schedule_startup_command(id.clone(), request, cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_no_bytes(&mut peer);
    app.update(&mut cx, |app, cx| {
        let metadata = app.session.metadata_mut(&id).unwrap();
        metadata.confirm_ssh_runtime_mode(SshRuntimeMode::Standard);
        let pending = metadata.pending_ssh_startup_command.take().unwrap();
        // A repeated delivery of the same armed request still sends only once.
        app.schedule_startup_command(id.clone(), pending.clone(), cx);
        app.schedule_startup_command(id.clone(), pending, cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_bytes(&mut peer, "cd -- '/home/team'\\''s 目录;$x'\r".as_bytes());
    assert_no_bytes(&mut peer);

    let cx = session_focus_test_window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.duplicate_active_session(window, cx);
            let request_id = app
                .session
                .start
                .pending_entries()
                .next()
                .unwrap()
                .0
                .clone();
            app.session.simulate_start_failure(&request_id);
            app.session
                .update_cwd("source", "/changed-after-failure".into());
            app.retry_failed_session_start(request_id, window, cx);
            let pending = app.session.start.pending_entries().next().unwrap().1;
            let command = pending.startup_command.as_ref().unwrap();
            assert!(command.is_directory_inheritance());
            assert_eq!(command.command, "cd -- '/home/team'\\''s 目录;$x'");
        })
    });
}

#[test]
fn retry_drops_inherited_directory_when_saved_endpoint_changes() {
    let root = TestConfigDir::new("nyaterm-inherited-directory-endpoint-change");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
    let cx = session_focus_test_window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            prepare_source(app);
            app.session
                .metadata_mut("source")
                .unwrap()
                .source_connection_id = Some("saved".into());
            app.duplicate_active_session(window, cx);
            let request_id = app
                .session
                .start
                .pending_entries()
                .next()
                .unwrap()
                .0
                .clone();
            app.session.simulate_start_failure(&request_id);
            let saved = serde_json::from_value(serde_json::json!({
                "id": "saved", "name": "Changed", "type": "ssh", "host": "127.0.0.1", "port": 0,
                "username": "different-user"
            }))
            .unwrap();
            app.connection_state.replace_loaded(vec![saved], vec![]);
            app.retry_failed_session_start(request_id, window, cx);
            let pending = app.session.start.pending_entries().next().unwrap().1;
            assert!(pending.startup_command.is_none());
        })
    });
}

#[test]
fn zero_delay_inheritance_waits_for_both_mode_and_shell_context_in_either_order() {
    for mode_first in [false, true] {
        let root = TestConfigDir::new("nyaterm-inherited-directory-readiness-order");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "source");
        app.update(&mut cx, |app, _| prepare_source(app));
        let (id, mut peer) = loopback_target(&app, &mut cx, false);
        let context = app.read_with(&cx, |app, _| {
            app.commands.command_context(&id).unwrap().clone()
        });
        app.update(&mut cx, |app, cx| {
            app.commands
                .take_completion_sessions(std::slice::from_ref(&id));
            let mut request = app.inherited_directory_startup_command("source").unwrap();
            request.delay_ms = 0;
            app.schedule_startup_command(id.clone(), request, cx);
        });
        let mode = SessionEvent::SshRuntimeModeConfirmed {
            session_id: id.clone(),
            mode: SshRuntimeMode::Standard,
        };
        let context = SessionEvent::CommandContext {
            session_id: id.clone(),
            context,
        };
        let events = if mode_first {
            [mode, context]
        } else {
            [context, mode]
        };
        for (index, event) in events.into_iter().enumerate() {
            app.update(&mut cx, |app, cx| {
                app.session.extend_pending_events([event]);
                app.drain_session_events(cx);
            });
            cx.run_until_parked();
            if index == 0 {
                assert_no_bytes(&mut peer);
            }
        }
        assert_bytes(&mut peer, "cd -- '/home/team'\\''s 目录;$x'\r".as_bytes());
        assert_no_bytes(&mut peer);
    }
}
