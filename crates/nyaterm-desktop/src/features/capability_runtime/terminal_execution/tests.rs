use super::{
    TerminalExecutionPolicy, TerminalExecutionRequest, TerminalExecutionState,
    external_mcp_terminal_policy,
};
use crate::features::terminal::ai_execution::{TerminalExecutionEvent, TerminalExecutionStatus};
use gpui::AppContext as _;
use gpui::TestBackgroundExecutorExt as _;
#[cfg(windows)]
use gpui::TestForegroundExecutorExt as _;
use nyaterm_mcp_protocol::{RpcError, TerminalExecuteResult};
use nyaterm_terminal::agent_capture::AgentOutputCaptureProcessor;
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[test]
fn external_mcp_terminal_display_mode_only_changes_regular_presentation() {
    use nyaterm_core::McpTerminalDisplayMode;

    let inline = external_mcp_terminal_policy(None, McpTerminalDisplayMode::Inline, 17);
    assert_eq!(
        inline,
        TerminalExecutionPolicy {
            background: false,
            max_lines: 17
        }
    );
    let silent = external_mcp_terminal_policy(None, McpTerminalDisplayMode::Silent, 17);
    assert_eq!(
        silent,
        TerminalExecutionPolicy {
            background: false,
            max_lines: 0
        }
    );

    for integrated in [
        TerminalExecutionPolicy {
            background: false,
            max_lines: 9,
        },
        TerminalExecutionPolicy {
            background: true,
            max_lines: 3,
        },
    ] {
        for mode in [
            McpTerminalDisplayMode::Inline,
            McpTerminalDisplayMode::Silent,
        ] {
            assert_eq!(
                external_mcp_terminal_policy(Some(integrated), mode, 17),
                integrated
            );
        }
    }
}

fn execution_request(
    id: &str,
    owner: &str,
    session: &str,
    background: bool,
) -> (
    TerminalExecutionRequest,
    oneshot::Receiver<Result<Value, RpcError>>,
) {
    let (reply, receiver) = oneshot::channel();
    (
        TerminalExecutionRequest {
            mcp_owned: false,
            async_job: false,
            return_job: false,
            operation_id: None,
            id: id.into(),
            owner: owner.into(),
            source: owner.into(),
            session_id: session.into(),
            command: "pwd".into(),
            timeout: Some(Duration::from_secs(30)),
            cancellation: CancellationToken::new(),
            track_insertion: true,
            policy: TerminalExecutionPolicy {
                background,
                max_lines: 2,
            },
            reply,
        },
        receiver,
    )
}

fn result() -> TerminalExecuteResult {
    TerminalExecuteResult {
        job_id: None,
        output: "first\nsecond\nthird".into(),
        exit_code: Some(0),
        duration_ms: 0,
        timed_out: false,
        source_truncated: false,
    }
}

fn start_execution_recording(
    app: &crate::features::NyaTermApp,
    session_id: &str,
    path: &std::path::Path,
    mode: nyaterm_recording::recording::RecordingMode,
    include_input: bool,
) {
    use nyaterm_recording::recording::{
        ExistingFileBehavior, RecordingContext, RecordingProfile, RecordingRotationPolicy,
    };
    app.recording
        .writer()
        .start(
            session_id.into(),
            RecordingContext {
                session_id: session_id.into(),
                session_name: "fixture".into(),
                connection_id: None,
                connection_name: None,
                group_path: None,
                protocol: "local".into(),
                host: None,
                port: None,
                username: None,
                cols: 80,
                rows: 24,
                term_type: Some("xterm-256color".into()),
                encoding: "UTF-8".into(),
                started_at: time::OffsetDateTime::now_utc(),
            },
            RecordingProfile {
                mode,
                base_path: path.parent().unwrap().into(),
                path_template: "unused.log".into(),
                include_timestamps: false,
                include_io_labels: true,
                include_session_metadata: false,
                rotation: RecordingRotationPolicy::Session,
                existing_file_behavior: ExistingFileBehavior::Overwrite,
                include_binary_transfer_payloads: false,
                include_input,
            },
            Some(path.into()),
            1024 * 1024,
        )
        .unwrap();
}

#[gpui::test]
fn unfinished_input_blocks_all_inline_callers_until_the_user_clears_the_line(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::models::connection::AiExecutionProfile;
    use nyaterm_transport::TelnetSessionConfig;
    use std::io::Read;
    use std::net::TcpListener;

    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-draft-guard");
    let app = app_with_visible_local_session(cx, dir.path(), "other");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        raw_tcp: true,
        ..Default::default()
    };
    let (manager, id) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let info = manager.create_telnet_session(config.clone()).unwrap();
        let mut metadata = app.session.metadata("other").unwrap().clone();
        metadata.launch_config = SessionLaunchConfig::Telnet(config);
        metadata.ai_execution_profile = AiExecutionProfile::Posix;
        app.session.register_session_metadata(&info.id, metadata);
        app.terminal
            .seed_session_view(info.id.clone(), String::new(), "UTF-8");
        (manager, info.id)
    });
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    cx.update_entity(&app, |app, cx| {
        app.write_session_input_recorded(&id, b"draft").unwrap();
        app.terminal.invalidate_shell_editing_session(&id);
        assert!(app.terminal.has_unsubmitted_input(&id));
        assert!(!app.terminal.has_unsubmitted_input("other"));
        for (i, (mcp, asynchronous)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            let (mut request, mut rx) =
                execution_request(&format!("draft-{i}"), "agent", &id, false);
            request.mcp_owned = mcp;
            request.async_job = asynchronous;
            app.start_terminal_execution(request, cx);
            assert_eq!(rx.try_recv().unwrap().unwrap_err().code, "target_busy");
            assert!(!app.mcp.capabilities.terminal_executions.busy(&id));
        }
        assert!(
            app.write_automated_terminal_input(&id, b"pwd\r", None)
                .is_err()
        );
        app.write_session_input_recorded(&id, b"-more\x03").unwrap();
        assert!(!app.terminal.has_unsubmitted_input(&id));
        app.write_session_wire_input_recorded_as(&id, b"\x1b[200~a\n\x1b[201~", b"a\n")
            .unwrap();
        assert!(app.terminal.has_unsubmitted_input(&id));
        app.write_session_input_recorded(&id, b"\r").unwrap();
        assert!(!app.terminal.has_unsubmitted_input(&id));
    });
    // The test transport normalizes the pasted newline to its default Enter (CR).
    let expected = b"draft-more\x03\x1b[200~a\r\x1b[201~\r";
    let mut actual = vec![0; expected.len()];
    stream.read_exact(&mut actual).unwrap();
    assert_eq!(actual, expected);
    manager.close(&id).unwrap();
}

#[gpui::test]
fn background_ssh_preserves_draft_records_full_stream_once_and_keeps_poll_output(
    cx: &mut gpui::TestAppContext,
) {
    use super::jobs::TerminalJob;
    use crate::features::terminal::ai_execution::{AutomatedCommand, CommandDisplay};
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_recording::recording::RecordingMode;
    use nyaterm_transport::ssh_execution::streaming::SshExecEvent;
    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-background-ssh-interleaved");
    for (i, (mode, input, visible)) in [
        (RecordingMode::Transcript, false, true),
        (RecordingMode::Transcript, true, true),
        (RecordingMode::Transcript, false, false),
        (RecordingMode::Raw, false, true),
        (RecordingMode::Asciicast, false, true),
    ]
    .into_iter()
    .enumerate()
    {
        let app = app_with_visible_ssh_session(cx, dir.path(), "ssh");
        let path = dir.path().join(format!("case-{i}.log"));
        let screen = cx.update_entity(&app, |app, cx| {
            app.terminal
                .seed_session_view("ssh".into(), String::new(), "UTF-8");
            start_execution_recording(app, "ssh", &path, mode, input);
            app.observe_recording_prompt_output("ssh", "$ ");
            app.submit_terminal_decoded_output("ssh", "host$ part".into());
            let (mut request, _reply) = execution_request("ssh-job", "codex", "ssh", true);
            request.command = "pwd".into();
            let mut job = TerminalJob::from_request(&request);
            job.enable_background_presentation(u16::from(visible), 0);
            let (tx, rx) = tokio::sync::mpsc::channel(10);
            job.receiver = Some(rx);
            app.mcp
                .capabilities
                .terminal_executions
                .jobs
                .insert("ssh-job".into(), job);
            app.record_automated_terminal_command(
                "ssh",
                AutomatedCommand {
                    text: &request.command,
                    display: if visible {
                        CommandDisplay::BackgroundSsh
                    } else {
                        CommandDisplay::Silent
                    },
                },
            );
            tx.try_send(SshExecEvent::Started).unwrap();
            tx.try_send(SshExecEvent::Output {
                data: b"first\x1b]2;hide".to_vec(),
                stderr: false,
            })
            .unwrap();
            app.poll_terminal_jobs(cx);
            tx.try_send(SshExecEvent::Output {
                data: b"me\x07\nsecond".to_vec(),
                stderr: true,
            })
            .unwrap();
            tx.try_send(SshExecEvent::ExitStatus(0)).unwrap();
            tx.try_send(SshExecEvent::Finished {
                confirmed: true,
                interrupted: false,
            })
            .unwrap();
            drop(tx);
            app.poll_terminal_jobs(cx);
            app.poll_terminal_jobs(cx);
            let job = &app.mcp.capabilities.terminal_executions.jobs["ssh-job"];
            assert_eq!(job.output.read(0, 100).unwrap().data, "first\nsecond");
            app.submit_terminal_decoded_output("ssh", "ial".into());
            app.terminal.recording_output_fence()().unwrap();
            app.recording.writer().stop_complete("ssh".into()).unwrap();
            futures::executor::block_on(app.terminal.request_frame_text_for_test("ssh"))
                .unwrap()
                .unwrap()
        });
        assert!(screen.contains("host$ partial"));
        assert_eq!(
            screen.matches("Background SSH").count(),
            usize::from(visible)
        );
        if visible {
            assert!(screen.find("│ $ pwd").unwrap() < screen.find("host$ partial").unwrap());
            assert!(screen.contains("│ first"));
            assert!(screen.contains("│ …"));
            assert!(!screen.contains("second"));
        }
        let text = std::fs::read_to_string(path).unwrap();
        let recorded = visible && mode == RecordingMode::Transcript;
        for line in ["[AI:SSH] pwd", "first", "second"] {
            assert_eq!(text.matches(line).count(), usize::from(recorded));
        }
        assert!(!text.contains("hideme") && !text.contains("┌ AI"));
    }
}

#[gpui::test]
fn background_ssh_records_commands_without_stdout_in_order_even_when_redacted(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::terminal::ai_execution::{AutomatedCommand, CommandDisplay};
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::models::recording::ExecutionRecordingEvent;
    use crate::test_support::TestConfigDir;
    use nyaterm_recording::recording::RecordingMode;

    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-ssh-transcript");
    let command = "sudo -n systemctl --no-ask-password --no-block reboot";
    for (include_input, label) in [(false, "OUTPUT"), (true, "INPUT")] {
        let app = app_with_visible_ssh_session(cx, dir.path(), "ssh");
        let path = dir.path().join(format!("{label}.log"));
        cx.update_entity(&app, |app, _| {
            app.terminal
                .seed_session_view("ssh".into(), String::new(), "UTF-8");
            start_execution_recording(app, "ssh", &path, RecordingMode::Transcript, include_input);
            app.observe_recording_prompt_output("ssh", "$ ");
            app.submit_terminal_decoded_output("ssh", "host$ draft".into());
            // Exercise the recording path only. Neither command goes to a transport.
            for text in [command, "systemctl --no-ask-password --password fixture"] {
                app.record_automated_terminal_command(
                    "ssh",
                    AutomatedCommand {
                        text,
                        display: CommandDisplay::BackgroundSsh,
                    },
                );
                if text == command {
                    app.submit_terminal_decoded_output("ssh", "Broadcast message\r\n".into());
                }
                app.terminal.submit_execution_recording(
                    "ssh",
                    ExecutionRecordingEvent::Boundary { command: None },
                );
            }
            app.terminal.recording_output_fence()().unwrap();
            app.recording.writer().stop_complete("ssh".into()).unwrap();
        });
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            format!(
                "[OUTPUT] host$ draft\n\
                 [{label}] [AI:SSH] {command}\n\
                 [OUTPUT] Broadcast message\n\
                 [{label}] [AI:SSH] [REDACTED]\n"
            )
        );
    }
}

#[gpui::test]
fn automatic_execution_records_logical_commands_and_streamed_output_without_changing_raw(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::agent_capture::build_agent_capture_command;
    use nyaterm_core::models::connection::AiExecutionProfile;
    use nyaterm_recording::recording::RecordingMode;
    use nyaterm_transport::{SessionEvent, TelnetSessionConfig};
    use std::io::Read;
    use std::net::TcpListener;
    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-execution-recording");
    let app = app_with_visible_local_session(cx, directory.path(), "fixture");
    for (index, (profile, mode, include_input, sensitive, max_lines, ending)) in [
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            false,
            5,
            "complete",
        ),
        (
            AiExecutionProfile::Powershell,
            RecordingMode::Transcript,
            true,
            false,
            0,
            "complete",
        ),
        (
            AiExecutionProfile::Cmd,
            RecordingMode::Transcript,
            true,
            false,
            0,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            false,
            false,
            5,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            true,
            5,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Raw,
            true,
            false,
            5,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            false,
            5,
            "cancel",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            false,
            0,
            "timeout",
        ),
        (
            AiExecutionProfile::SendOnly,
            RecordingMode::Transcript,
            true,
            false,
            0,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Asciicast,
            true,
            false,
            5,
            "complete",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            false,
            5,
            "manual",
        ),
        (
            AiExecutionProfile::Posix,
            RecordingMode::Transcript,
            true,
            false,
            5,
            "manual-raw",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let visible = max_lines > 0;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..Default::default()
        };
        let (manager, id) = cx.update_entity(&app, |app, _| {
            let manager = app.session.manager_handle();
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = app.session.metadata("fixture").unwrap().clone();
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            metadata.ai_execution_profile = profile;
            app.session.register_session_metadata(&info.id, metadata);
            app.terminal
                .seed_session_view(info.id.clone(), String::new(), "UTF-8");
            (manager, info.id)
        });
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let path = directory.path().join(format!("{index}.log"));
        let (mut receiver, marker, cancellation) = cx.update_entity(&app, |app, cx| {
            start_execution_recording(app, &id, &path, mode, include_input);
            if mode == RecordingMode::Transcript {
                app.submit_terminal_decoded_output(&id, "before>".into());
            }
            app.observe_recording_prompt_output(&id, if sensitive { "Password: " } else { "$ " });
            let (cancelled, mut cancelled_result) =
                execution_request("cancelled", "external", &id, false);
            cancelled.cancellation.cancel();
            app.start_terminal_execution(cancelled, cx);
            assert!(cancelled_result.try_recv().unwrap().is_err());
            assert!(app.session.session_history_snapshot(&id).is_empty());
            app.security.activate_screen_lock("fixture lock".into());
            let (locked, mut locked_result) = execution_request("locked", "external", &id, false);
            app.start_terminal_execution(locked, cx);
            assert!(locked_result.try_recv().unwrap().is_err());
            assert!(app.session.session_history_snapshot(&id).is_empty());
            app.security.deactivate_screen_lock();
            let (mut request, receiver) = execution_request("audit", "external", &id, false);
            request.command = "echo fixture".into();
            request.mcp_owned = index % 2 == 0;
            request.policy.max_lines = max_lines;
            let cancellation = request.cancellation.clone();
            app.start_terminal_execution(request, cx);
            let marker = app.mcp.capabilities.terminal_executions.tasks[&id]
                .capture_marker_id
                .clone();
            (receiver, marker, cancellation)
        });
        let input = build_agent_capture_command(profile, &marker, "echo fixture")
            .unwrap_or_else(|| "echo fixture\r".into());
        cx.update_entity(&app, |app, cx| {
            use crate::features::session::state::command_history::CommandHistorySource;
            let history = app.session.session_history_snapshot(&id);
            assert_eq!(history.len(), usize::from(!sensitive));
            if let Some(entry) = history.first() {
                assert_eq!(entry.command, "echo fixture");
                assert_eq!(
                    entry.source,
                    if index % 2 == 0 {
                        CommandHistorySource::Mcp
                    } else {
                        CommandHistorySource::Ai
                    }
                );
            }
            app.session
                .extend_pending_events([SessionEvent::CommandAccepted {
                    session_id: id.clone(),
                    command: "echo fixture".into(),
                }]);
            if profile != AiExecutionProfile::SendOnly {
                app.session
                    .extend_pending_events([SessionEvent::CommandAccepted {
                        session_id: id.clone(),
                        command: input.clone(),
                    }]);
            }
            app.drain_session_events(cx);
            assert_eq!(
                app.session.session_history_snapshot(&id).len(),
                usize::from(!sensitive)
            );
            assert!(app.commands.command_history().is_empty());
        });

        // The fixture uses CR Enter mode, including for Raw TCP text writes.
        let wire = format!(
            "{}\r",
            input
                .trim_end_matches(['\r', '\n'])
                .replace("\r\n", "\r")
                .replace('\n', "\r")
        );
        let mut sent = vec![0; wire.len()];
        stream.read_exact(&mut sent).unwrap();
        assert_eq!(sent, wire.as_bytes());
        let output = if profile == AiExecutionProfile::SendOnly {
            "echo fixture\r\nfixture\r\nRouter#".to_string()
        } else if ending == "complete" {
            format!(
                "{input}\r\n__DF_CMD_START_{marker}__\r\necho fixture\r\n\r\n__DF_CMD_END_{marker}_0__\r\nprompt>"
            )
        } else {
            format!("{input}\r\n__DF_CMD_START_{marker}__\r\npartial\r\n")
        };
        let completion = cx.update_entity(&app, |app, cx| {
            app.session.extend_pending_events([
                SessionEvent::OutputBoundary {
                    session_id: id.clone(),
                    token: marker.clone(),
                },
                SessionEvent::Output {
                    session_id: id.clone(),
                    data: output.as_bytes().to_vec(),
                },
            ]);
            app.drain_session_events(cx);
            if ending != "complete" {
                match ending {
                    "cancel" => cancellation.cancel(),
                    "manual" => app.write_session_input_recorded(&id, b"\x03").unwrap(),
                    "manual-raw" => app.write_session_raw_input_recorded(&id, b"\x03").unwrap(),
                    "timeout" => {
                        app.mcp
                            .capabilities
                            .terminal_executions
                            .tasks
                            .get_mut(&id)
                            .unwrap()
                            .started -= Duration::from_secs(31);
                    }
                    _ => unreachable!(),
                }
                assert_eq!(cancellation.is_cancelled(), ending != "timeout");
                app.poll_terminal_executions(cx);
                app.session.extend_pending_events([SessionEvent::Output {
                    session_id: id.clone(),
                    data: format!("late\r\n__DF_CMD_END_{marker}_0__\r\nprompt>").into_bytes(),
                }]);
                app.drain_session_events(cx);
            } else if profile == AiExecutionProfile::SendOnly {
                app.finish_terminal_execution(
                    &id,
                    &marker,
                    Ok(result()),
                    TerminalExecutionStatus::Completed,
                    cx,
                );
            }
            if mode == RecordingMode::Transcript {
                app.submit_terminal_decoded_output(&id, "after>".into());
            }
            app.terminal.recording_output_fence()().unwrap();
            app.recording.writer().stop_complete(id.clone()).unwrap()
        });
        let result = receiver.try_recv().unwrap();
        if matches!(ending, "cancel" | "manual" | "manual-raw") {
            assert_eq!(result.unwrap_err().code, "cancelled");
        } else {
            assert_eq!(
                result.unwrap()["timedOut"],
                ending == "timeout",
                "case {index}"
            );
        }
        if mode == RecordingMode::Raw {
            assert_eq!(std::fs::read(&path).unwrap(), output.as_bytes());
            // Raw input recording retains the encoded logical input, before
            // transport newline conversion, just as it does for Telnet.
            assert_eq!(
                std::fs::read(completion.input_file_path.unwrap()).unwrap(),
                input.as_bytes()
            );
        } else if mode == RecordingMode::Asciicast {
            let mut cast = nyaterm_recording::asciicast::AsciicastReader::open(&path).unwrap();
            let (mut sent, mut shown) = (String::new(), String::new());
            while let Some(event) = cast.next_event().unwrap() {
                match event.code.as_str() {
                    "i" => sent.push_str(&event.data),
                    "o" => shown.push_str(&event.data),
                    _ => {}
                }
            }
            assert_eq!(sent, input);
            assert_eq!(shown, output);
        } else {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!text.contains("__DF_CMD_"), "case {index}");
            assert!(!text.contains("┌ AI #"), "case {index}");
            assert!(
                text.find("before>").unwrap() < text.find("after>").unwrap(),
                "case {index}"
            );
            if profile != AiExecutionProfile::SendOnly && ending == "complete" {
                assert!(text.contains("[OUTPUT] after>\n"), "case {index}");
            }
            assert_eq!(
                text.matches("[INPUT] echo fixture").count(),
                usize::from(!visible && include_input && !sensitive),
                "case {index}"
            );
            assert_eq!(
                text.matches("[AI] echo fixture").count(),
                usize::from(visible && !sensitive)
            );
            if visible && !sensitive {
                let label = if include_input { "INPUT" } else { "OUTPUT" };
                let position = text
                    .find(&format!("[{label}] [AI] echo fixture\n"))
                    .unwrap();
                assert!(text.find("before>").unwrap() < position);
                assert!(
                    position
                        < text
                            .find(if ending == "complete" {
                                "[OUTPUT] echo fixture"
                            } else {
                                "[OUTPUT] partial"
                            })
                            .unwrap()
                );
            }
            if ending == "complete" {
                let expected = if profile == AiExecutionProfile::SendOnly {
                    "fixture"
                } else {
                    "echo fixture"
                };
                assert_eq!(
                    text.matches(&format!("[OUTPUT] {expected}\n")).count(),
                    1,
                    "case {index}: {text}"
                );
            } else {
                assert_eq!(
                    text.matches("[OUTPUT] partial\n").count(),
                    1,
                    "case {index}"
                );
                assert_eq!(text.matches("[OUTPUT] late\n").count(), 1, "case {index}");
            }
        }
        manager.close(&id).unwrap();
    }
}

#[cfg(windows)]
#[gpui::test]
#[ignore = "requires Windows ConPTY and PowerShell; explicitly run by Windows CI in isolation"]
fn shared_entry_routes_native_codex_claude_and_external_calls_on_a_hidden_terminal(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestConfigDir;
    use gpui::AppContext as _;
    use nyaterm_core::{AiExecutionProfile, AiPermissionMode, CapabilityScope};
    use nyaterm_transport::LocalSessionConfig;
    use serde_json::json;
    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-shared-terminal-execution");
    let app = app_with_visible_local_session(cx, directory.path(), "visible");
    let manager = cx.update_entity(&app, |app, _| app.session.manager_handle());
    let config = LocalSessionConfig {
        shell_path: Some("cmd.exe".into()),
        shell_args: vec!["/D".into(), "/Q".into()],
        ..LocalSessionConfig::default()
    };
    let session = manager.create_local_session(config).expect("Windows PTY");
    manager
        .write(&session.id, b"set NYATERM_CAPTURE_FIXTURE=current-pty\r")
        .unwrap();
    cx.update_entity(&app, |app, _| {
        let mut metadata = app.session.metadata("visible").unwrap().clone();
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        app.session.register_session_metadata(&session.id, metadata);
        start_execution_recording(
            app,
            &session.id,
            &directory.path().join("execution.log"),
            nyaterm_recording::recording::RecordingMode::Transcript,
            true,
        );
    });
    let mut credentials = Vec::new();
    for (source, background) in [
        ("NyaTerm Agent", false),
        ("Codex", false),
        ("Claude Code", true),
        ("external MCP", false),
    ] {
        let mut receiver = cx.update_entity(&app, |app, cx| {
            let policy = TerminalExecutionPolicy { background, max_lines: 2 };
            let native = source == "NyaTerm Agent";
            let integrated = matches!(source, "Codex" | "Claude Code");
            let mut settings = app.ai.settings_config_cloned();
            settings.agent_background_execution_enabled = background;
            settings.terminal_output_lines = 2;
            app.ai.replace_settings_config(settings, true);
            let caller = if native {
                app.ai.begin_native_run(serde_json::from_value(json!({"mode":"agent","action":"generate_command","userInput":"fixture"})).unwrap());
                CapabilityCaller::Native { run_id: "fixture".into(), ai_session_id: app.ai.chat_session_id().into(), model_risk: None }
            } else { CapabilityCaller::Mcp };
            let generation = if integrated {
                let credential = app.create_ephemeral_mcp_credential(vec![session.id.clone()], Some(session.id.clone()), AiPermissionMode::FullAccess, policy).unwrap();
                let generation = credential.environment().remove("NYATERM_MCP_GENERATION").unwrap();
                credentials.push(credential);
                generation
            } else { "external-generation".into() };
            // The visible settings and scope must not identify an integrated caller.
            let mut settings = app.ai.settings_config_cloned();
            settings.agent_background_execution_enabled = !background;
            app.ai.replace_settings_config(settings, true);
            let (reply, receiver) = oneshot::channel();
            app.dispatch_shared_terminal_execute(CapabilityRequest {
            terminal_plan: None,
            extended_results: true, resolved_session_id: None,
                connection_id: source.into(), request_id: source.into(), generation,
                client: source.into(), permission_mode: AiPermissionMode::FullAccess,
                scope: CapabilityScope::AllSessions,
                tool: nyaterm_mcp_protocol::tool::TERMINAL_EXECUTE.into(),
                arguments: json!({"sessionId":session.id,"command":if background { "echo background-value" } else { "echo %NYATERM_CAPTURE_FIXTURE%" },"timeoutMs":10000}),
                cancellation: CancellationToken::new(), approved: true, approval_decision: None, caller, reply,
            }, session.id.clone(), cx);
            assert_eq!(app.mcp.capabilities.terminal_executions.tasks[&session.id].request.policy.background, background);
            if !background {
                assert!(app.mcp.capabilities.terminal_executions.capturing(&session.id));
            }
            app.ai.switch_scope("terminal:unrelated");
            receiver
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let result = loop {
            cx.run_until_parked();
            cx.update_entity(&app, |app, cx| {
                app.drain_session_events(cx);
                app.drain_terminal_frame_events(cx);
                app.poll_terminal_executions(cx);
            });
            if let Ok(result) = receiver.try_recv() {
                break result.unwrap();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "execution did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(result["exitCode"], 0, "{source}: {result}");
        assert!(
            !result["output"].as_str().unwrap().contains("__DF_CMD_"),
            "{source}: captured an internal marker"
        );
        assert!(
            result["output"].as_str().unwrap().contains(if background {
                "background-value"
            } else {
                "current-pty"
            }),
            "{source}"
        );
        cx.update_entity(&app, |app, _| {
            assert!(!app.mcp.capabilities.terminal_executions.busy(&session.id));
            assert_eq!(
                app.mcp
                    .capabilities
                    .terminal_executions
                    .take_inserted(source),
                !background
            );
        });
    }
    cx.update_entity(&app, |app, _| {
        app.terminal.recording_output_fence()().unwrap();
        app.recording
            .writer()
            .stop_complete(session.id.clone())
            .unwrap();
    });
    let transcript = std::fs::read_to_string(directory.path().join("execution.log")).unwrap();
    assert!(!transcript.contains("__DF_CMD_"));
    assert!(!transcript.contains("┌ AI #"));
    assert_eq!(
        transcript
            .matches("[INPUT] [AI] echo %NYATERM_CAPTURE_FIXTURE%")
            .count(),
        3
    );
    assert_eq!(transcript.matches("[OUTPUT] current-pty").count(), 3);
    assert_eq!(
        transcript.matches("[INPUT] echo background-value").count(),
        1
    );
    assert_eq!(transcript.matches("[OUTPUT] background-value").count(), 1);
    let text = cx.update_entity(&app, |app, _| {
        app.terminal.request_frame_text_for_test(&session.id)
    });
    let text = futures::executor::block_on(text).unwrap().unwrap();
    assert_eq!(text.matches("┌ AI #").count(), 3);
    assert_eq!(text.matches("└").count(), 3);
    assert!(
        !text.contains("__DF_CMD_"),
        "internal marker leaked: start={}, end={}",
        text.matches("__DF_CMD_START_").count(),
        text.matches("__DF_CMD_END_").count()
    );
    assert!(!text.contains("background-value"));
    let mut send_only = cx.update_entity(&app, |app, cx| {
        app.session
            .metadata_mut(&session.id)
            .unwrap()
            .ai_execution_profile = AiExecutionProfile::SendOnly;
        let (request, receiver) = execution_request("send-only", "external", &session.id, true);
        app.start_terminal_execution(request, cx);
        assert!(!app.mcp.capabilities.terminal_executions.busy(&session.id));
        assert!(
            !app.mcp
                .capabilities
                .terminal_executions
                .take_inserted("send-only")
        );
        receiver
    });
    assert_eq!(
        send_only.try_recv().unwrap().unwrap_err().code,
        "permission_denied"
    );
    let powershell = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some("powershell.exe".into()),
            shell_args: vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NoExit".into(),
                "-Command".into(),
                // The prompt is emitted after startup, unlike process creation or
                // output from the initialization command itself.
                "$nyatermCaptureFixture = 'powershell-pty'; function global:prompt { 'nyaterm-powershell-ready> ' }".into(),
            ],
            ..LocalSessionConfig::default()
        })
        .unwrap();
    cx.update_entity(&app, |app, _| {
        let mut metadata = app.session.metadata("visible").unwrap().clone();
        // A legacy local connection must use the resolved PowerShell launcher.
        metadata.ai_execution_profile = AiExecutionProfile::Posix;
        app.session
            .register_session_metadata(&powershell.id, metadata);
    });
    let startup_deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut frame = cx.update_entity(&app, |app, _| {
        app.terminal.request_frame_text_for_test(&powershell.id)
    });
    let mut saw_output = false;
    loop {
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| {
            app.drain_session_events(cx);
            app.drain_terminal_frame_events(cx);
        });
        if let Some(text) = frame.try_recv().expect("PowerShell frame worker stopped") {
            let text = text.unwrap_or_default();
            saw_output |= !text.is_empty();
            if text.contains("nyaterm-powershell-ready>") {
                break;
            }
            frame = cx.update_entity(&app, |app, _| {
                app.terminal.request_frame_text_for_test(&powershell.id)
            });
        }
        assert!(
            std::time::Instant::now() < startup_deadline,
            "PowerShell startup timed out before its prompt (terminal output received: {saw_output})"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let execution_timeout = Duration::from_secs(30);
    let mut powershell_reply = cx.update_entity(&app, |app, cx| {
        let (mut request, receiver) =
            execution_request("powershell", "external", &powershell.id, false);
        request.command = "Write-Output $nyatermCaptureFixture".into();
        request.timeout = Some(execution_timeout);
        request.policy.max_lines = 0;
        app.start_terminal_execution(request, cx);
        receiver
    });
    // Let the execution layer report its own timeout before the test watchdog.
    let deadline = std::time::Instant::now() + execution_timeout + Duration::from_secs(5);
    let powershell_result = loop {
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| {
            app.drain_session_events(cx);
            app.drain_terminal_frame_events(cx);
            app.poll_terminal_executions(cx);
        });
        match powershell_reply.try_recv() {
            Ok(result) => break result.expect("PowerShell execution failed after readiness"),
            Err(oneshot::error::TryRecvError::Closed) => {
                panic!("PowerShell execution reply closed after readiness");
            }
            Err(oneshot::error::TryRecvError::Empty) => {}
        }
        assert!(
            std::time::Instant::now() < deadline,
            "PowerShell execution did not reply after its request timeout (startup completed)"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(
        powershell_result["timedOut"], false,
        "PowerShell execution timed out after its prompt was ready"
    );
    assert_eq!(powershell_result["exitCode"], 0);
    assert!(
        powershell_result["output"]
            .as_str()
            .unwrap()
            .contains("powershell-pty")
    );
    let text = cx.update_entity(&app, |app, _| {
        app.terminal.request_frame_text_for_test(&powershell.id)
    });
    let text = futures::executor::block_on(text)
        .unwrap()
        .unwrap_or_default();
    assert!(!text.contains("AI #") && !text.contains("__DF_CMD_"));
    manager.close(&powershell.id).unwrap();
    manager.close(&session.id).unwrap();
    drop(credentials);
    let cleanup = cx.update_entity(&app, |app, cx| app.shutdown_blocking_jobs(cx));
    cx.foreground_executor().block_test(cleanup);
    cx.run_until_parked();
}

#[test]
fn reusing_an_rpc_id_does_not_let_a_late_worker_finish_a_new_execution() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("same-rpc-id", "external", "a", true);
    assert!(state.insert(request, None).is_ok());
    state.tasks.get_mut("a").unwrap().capture_marker_id = "first-internal-id".into();
    state
        .finish(
            "a",
            "first-internal-id",
            Ok(result()),
            TerminalExecutionStatus::TimedOut,
        )
        .unwrap();
    let (request, _receiver) = execution_request("same-rpc-id", "external", "a", true);
    assert!(state.insert(request, None).is_ok());
    state.tasks.get_mut("a").unwrap().capture_marker_id = "second-internal-id".into();
    assert!(
        state
            .finish(
                "a",
                "first-internal-id",
                Ok(result()),
                TerminalExecutionStatus::Completed
            )
            .is_none()
    );
    assert!(state.busy("a"));
    assert!(
        state
            .finish(
                "a",
                "second-internal-id",
                Ok(result()),
                TerminalExecutionStatus::Completed
            )
            .is_some()
    );
}

#[test]
fn output_before_the_boundary_is_preserved_and_stale_boundaries_do_nothing() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("new", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("new".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    assert_eq!(
        state
            .process_output("a", None, "previous output\n")
            .visible_text,
        "previous output\n"
    );
    assert!(state.begin_capture("a", "old").is_none());
    assert!(state.begin_capture("a", "new").is_some());
    assert!(state.begin_capture("a", "new").is_none());
    assert!(
        state
            .process_output("a", None, "wrapper echo\n__DF_CMD_START_new__\nhello")
            .visible_text
            .is_empty()
    );
    let cancelled = state
        .finish("a", "new", Ok(result()), TerminalExecutionStatus::TimedOut)
        .unwrap();
    assert!(
        cancelled.result.unwrap()["output"]
            .as_str()
            .unwrap()
            .contains("hello")
    );
    assert!(state.begin_capture("a", "new").is_none());
}

#[test]
fn a_prompt_from_the_previous_task_cannot_overtake_the_next_start_boundary() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("old", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("old".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "old");
    state.process_output(
        "a",
        None,
        "__DF_CMD_START_old__\nok\n__DF_CMD_END_old_0__\n",
    );
    state
        .finish("a", "old", Ok(result()), TerminalExecutionStatus::Completed)
        .unwrap();
    let (request, _receiver) = execution_request("new", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("new".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    // An automated write invalidates readiness without exposing the previous
    // command's prompt before the new transport output boundary.
    state.invalidate_posix_marker_prompt("a");
    assert!(
        state
            .process_output("a", None, "PS>")
            .visible_text
            .is_empty()
    );
    assert!(state.begin_capture("a", "new").is_some());
    assert!(
        state
            .process_output("a", None, "wrapper echo")
            .visible_text
            .is_empty()
    );
}

#[test]
fn drain_timeout_waits_for_a_split_title_terminator() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("old", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("old".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "old");
    let output = state.process_output(
        "a",
        None,
        "__DF_CMD_START_old__\nok\n__DF_CMD_END_old_0__\n\x1b]0;call echo ",
    );
    assert_eq!(output.completed.len(), 1);
    state
        .finish("a", "old", Ok(result()), TerminalExecutionStatus::Completed)
        .unwrap();
    let expired = std::time::Instant::now() + Duration::from_secs(1);
    assert!(state.expire_draining(expired).is_empty());
    assert!(state.intercepting("a"));
    let tail = state.process_output("a", None, "__DF_CMD_END_old_%ERRORLEVEL%__\x07\nC:\\>");
    assert!(!tail.visible_text.contains("__DF_CMD_"));
    assert!(!state.intercepting("a"));
}

#[test]
fn a_new_capture_inherits_an_unfinished_title_from_the_previous_execution() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("old", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("old".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "old");
    state.process_output(
        "a",
        None,
        "__DF_CMD_START_old__\nok\n__DF_CMD_END_old_0__\n\x1b]0;",
    );
    state
        .finish("a", "old", Ok(result()), TerminalExecutionStatus::Completed)
        .unwrap();
    let (request, _receiver) = execution_request("new", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("new".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "new");
    let output = state.process_output(
        "a",
        None,
        "__DF_CMD_START_new__wrong__DF_CMD_END_new_9__\x07\
         __DF_CMD_START_new__\nexpected\n__DF_CMD_END_new_0__\nC:\\>",
    );
    assert!(output.visible_text.is_empty());
    assert_eq!(output.completed.len(), 1);
    assert_eq!(output.completed[0].output, "expected");
    assert_eq!(output.completed[0].exit_code, Some(0));
}

#[test]
fn retired_markers_remain_hidden_after_cancellation_and_a_new_task() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("old", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("old".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "old");
    state.process_output("a", None, "__DF_CMD_START_old__\npartial\n__DF_CMD_EN");
    state
        .finish("a", "old", Ok(result()), TerminalExecutionStatus::Cancelled)
        .unwrap();
    assert!(!state.capturing("a"));
    assert_eq!(
        state
            .process_output("a", None, "D_old_0__\nnormal")
            .visible_text,
        "\nnormal"
    );
    assert!(!state.intercepting("a"));
    let (request, _receiver) = execution_request("new", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("new".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "new");
    assert!(
        state
            .finish("a", "old", Ok(result()), TerminalExecutionStatus::Completed)
            .is_none()
    );
    assert!(state.busy("a"));
}

#[test]
fn all_callers_share_target_occupancy_and_other_targets_can_run_in_parallel() {
    let mut state = TerminalExecutionState::default();
    let (native, _native_reply) = execution_request("native", "NyaTerm", "a", false);
    let (codex, _codex_reply) = execution_request("codex", "Codex", "a", true);
    let (claude, _claude_reply) = execution_request("claude", "Claude Code", "b", false);
    assert!(state.insert(native, None).is_ok());
    assert!(state.insert(codex, None).is_err());
    assert!(state.insert(claude, None).is_ok());
    assert!(state.busy("a") && state.busy("b"));
}

#[test]
fn generations_keep_separate_counters_and_execution_policies() {
    let mut state = TerminalExecutionState::default();
    for (id, owner, session, background, expected_step) in [
        ("a1", "codex-run", "a", false, 0),
        ("b1", "claude-run", "b", true, 0),
        ("a2", "codex-run", "c", false, 1),
    ] {
        let (request, _receiver) = execution_request(id, owner, session, background);
        let event = state
            .insert(request, None)
            .unwrap_or_else(|_| panic!("free target"));
        let TerminalExecutionEvent::Started { step_index, .. } = event else {
            panic!("start event");
        };
        assert_eq!(step_index, expected_step);
        assert_eq!(state.tasks[session].request.policy.background, background);
    }
    state.forget_owner("codex-run");
    assert!(state.tasks["a"].request.cancellation.is_cancelled());
    assert!(!state.tasks["b"].request.cancellation.is_cancelled());
}

#[test]
fn unbounded_inline_jobs_are_cancelled_when_their_owner_is_lost() {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRuntimeState};

    let mut state = CapabilityRuntimeState::default();
    state.owners.insert(
        "revoked".into(),
        (CapabilityCaller::Mcp, "generation".into()),
    );
    for (session, owner, timeout) in [
        ("revoked-job", "revoked", None),
        ("expired-job", "expired", None),
        ("live-job", "live", None),
        ("bounded-job", "expired", Some(Duration::from_secs(30))),
    ] {
        let (mut request, _receiver) = execution_request(session, owner, session, false);
        request.mcp_owned = true;
        request.async_job = true;
        request.timeout = timeout;
        assert!(state.terminal_executions.insert(request, None).is_ok());
    }

    state.revoke_generation("generation");
    state.expire_mcp_owner("expired");
    for (session, cancelled) in [
        ("revoked-job", true),
        ("expired-job", true),
        ("live-job", false),
        ("bounded-job", false),
    ] {
        assert_eq!(
            state.terminal_executions.tasks[session]
                .request
                .cancellation
                .is_cancelled(),
            cancelled,
            "{session}",
        );
    }
}

#[test]
fn inline_streaming_job_previews_sanitized_output_without_consuming_the_poll_stream() {
    for (max_lines, body) in [
        (2, "first\nsecond".to_string()),
        (0, "hidden".to_string()),
        (2, "界".repeat(30_000)),
        (2, String::new()),
    ] {
        let mut state = TerminalExecutionState::default();
        let (mut request, _) = execution_request("job", "agent", "a", false);
        request.async_job = true;
        request.return_job = true;
        request.policy.max_lines = max_lines;
        let mut capture = AgentOutputCaptureProcessor::new();
        capture.register_streaming("job".into(), true);
        assert!(state.insert(request, Some(capture)).is_ok());
        state.begin_capture("a", "job").unwrap();
        state.process_output("a", None, "__DF_CMD_START_job__\n\x1b[32m");
        state.process_output("a", None, &body);
        let captured = state.process_output("a", None, "\x1b[0m\n__DF_CMD_END_job_0__\n");
        let captured = captured.completed.into_iter().next().unwrap();
        assert!(captured.output.is_empty());
        let completion = state
            .finish(
                "a",
                "job",
                Ok(TerminalExecuteResult {
                    output: captured.output,
                    exit_code: captured.exit_code,
                    ..result()
                }),
                TerminalExecutionStatus::Completed,
            )
            .unwrap();
        let Some(TerminalExecutionEvent::Finished {
            output,
            source_truncated,
            exit_code,
            max_lines: limit,
            ..
        }) = completion.event
        else {
            panic!("missing inline terminal summary");
        };
        assert_eq!(exit_code, Some(0));
        assert_eq!(limit, max_lines);
        if max_lines == 0 {
            assert!(output.is_empty());
        } else if body.len() > 64 * 1024 {
            assert!(source_truncated && !output.is_empty() && output.len() <= 64 * 1024);
            assert!(body.starts_with(&output));
        } else {
            assert!(!source_truncated);
            assert_eq!(output, body);
        }
        let job = &state.jobs["job"];
        assert_eq!(job.output.retained_bytes(), body.len());
        let page = job.output.read(0, 64 * 1024).unwrap();
        assert!(!page.source_truncated);
        let tail = job.output.read(page.next_offset, 64 * 1024).unwrap();
        assert_eq!(page.data + &tail.data, body);
        assert_eq!(completion.result.unwrap()["output"], "");
    }
}

#[test]
fn cancelled_inline_streaming_job_keeps_partial_preview_and_failure_reason() {
    let mut state = TerminalExecutionState::default();
    let (mut request, _) = execution_request("job", "agent", "a", false);
    request.async_job = true;
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register_streaming("job".into(), true);
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "job").unwrap();
    state.process_output("a", None, "__DF_CMD_START_job__\npartial\n");
    let completion = state
        .finish(
            "a",
            "job",
            Err(RpcError {
                code: "cancelled".into(),
                message: "Stopped waiting".into(),
            }),
            TerminalExecutionStatus::Cancelled,
        )
        .unwrap();
    assert!(matches!(completion.event,
        Some(TerminalExecutionEvent::Finished {output, status: TerminalExecutionStatus::Cancelled, ..})
            if output == "partial\nStopped waiting"));
    assert_eq!(
        state.jobs["job"].output.read(0, 1024).unwrap().data,
        "partial\n"
    );
}

#[test]
fn completion_replies_once_keeps_full_output_and_ignores_late_results() {
    let mut state = TerminalExecutionState::default();
    let (request, mut receiver) = execution_request("one", "external", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("one".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    assert!(state.begin_capture("a", "one").is_some());
    let captured = state.process_output(
        "a",
        None,
        "__DF_CMD_START_one__\nfirst\nsecond\nthird\n__DF_CMD_END_one_0__\nPS>",
    );
    assert_eq!(captured.completed.len(), 1);
    let completion = state
        .finish("a", "one", Ok(result()), TerminalExecutionStatus::Completed)
        .unwrap();
    assert!(matches!(
        completion.event,
        Some(TerminalExecutionEvent::Finished { max_lines: 2, .. })
    ));
    completion.reply.send(completion.result).unwrap();
    assert_eq!(
        receiver.try_recv().unwrap().unwrap()["output"],
        "first\nsecond\nthird"
    );
    assert!(
        state
            .finish("a", "one", Ok(result()), TerminalExecutionStatus::Completed)
            .is_none()
    );
    let (next, _receiver) = execution_request("two", "external", "a", false);
    assert!(state.insert(next, None).is_ok());
    assert!(
        state
            .finish("a", "one", Ok(result()), TerminalExecutionStatus::Completed)
            .is_none()
    );
    assert!(state.busy("a"));
}

#[test]
fn uncertain_terminal_outcomes_protect_occupancy_and_background_never_draws_a_block() {
    for status in [
        TerminalExecutionStatus::Failed,
        TerminalExecutionStatus::TimedOut,
        TerminalExecutionStatus::Cancelled,
        TerminalExecutionStatus::Disconnected,
    ] {
        let mut state = TerminalExecutionState::default();
        let (request, _receiver) = execution_request("task", "owner", "a", false);
        let mut capture = AgentOutputCaptureProcessor::new();
        capture.register("task".into());
        assert!(state.insert(request, Some(capture)).is_ok());
        assert!(state.begin_capture("a", "task").is_some());
        state.process_output("a", None, "__DF_CMD_START_task__\npartial");
        assert!(state.capturing("a"));
        let completed = state.finish("a", "task", Ok(result()), status).unwrap();
        assert!(
            matches!(completed.event, Some(TerminalExecutionEvent::Finished { status: ended, .. }) if ended == status)
        );
        assert!(!state.capturing("a"));
        assert_eq!(
            state.busy("a"),
            status != TerminalExecutionStatus::Disconnected
        );
        if status != TerminalExecutionStatus::Disconnected {
            assert!(state.confirm_recovered("a"));
            assert!(!state.busy("a"));
        }
        assert_eq!(
            state
                .process_output("a", None, "normal output")
                .visible_text,
            "normal output"
        );
    }
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("background", "owner", "b", true);
    assert!(state.insert(request, None).is_ok());
    assert!(
        state
            .finish(
                "b",
                "background",
                Ok(result()),
                TerminalExecutionStatus::Completed
            )
            .unwrap()
            .event
            .is_none()
    );
}

#[test]
fn cancellation_wins_a_racing_success_and_insertion_audit_is_consumed_once() {
    let mut state = TerminalExecutionState::default();
    let (request, _receiver) = execution_request("race", "owner", "a", true);
    let cancellation = request.cancellation.clone();
    assert!(state.insert(request, None).is_ok());
    cancellation.cancel();
    let completion = state
        .finish(
            "a",
            "race",
            Ok(result()),
            TerminalExecutionStatus::Completed,
        )
        .unwrap();
    assert_eq!(completion.result.unwrap_err().code, "cancelled");
    assert!(!state.take_inserted("race"));
    state.inserted_requests.insert("foreground".into());
    assert!(state.take_inserted("foreground"));
    assert!(!state.take_inserted("foreground"));
}

#[test]
fn raw_capture_respects_output_boundary_and_replies_with_unknown_exit_status() {
    use nyaterm_core::raw_cli_capture::{RawCliCapture, RawCliEnd};
    use std::time::Instant;
    let mut state = TerminalExecutionState::default();
    let (request, mut receiver) = execution_request("raw", "external", "a", false);
    assert!(state.insert(request, None).is_ok());
    state.tasks.get_mut("a").unwrap().raw_capture =
        Some(RawCliCapture::new("Router#", Instant::now()));
    assert!(state.capturing("a"));
    state.process_output("a", None, "queued-before-command\r\nRouter#");
    assert!(state.begin_capture("a", "wrong").is_none());
    assert!(state.begin_capture("a", "raw").is_some());
    state.process_output("other", None, "unrelated");
    state.process_output("a", None, "result\r\nRouter(config)#");
    let task = &state.tasks["a"];
    assert_eq!(
        task.raw_capture.as_ref().unwrap().poll(
            Instant::now() + Duration::from_secs(1),
            task.started + task.request.timeout.unwrap()
        ),
        Some(RawCliEnd::Prompt)
    );
    let completion = state
        .finish(
            "a",
            "raw",
            Ok(TerminalExecuteResult {
                job_id: None,
                output: RawCliEnd::Prompt.description().into(),
                exit_code: None,
                duration_ms: 0,
                timed_out: false,
                source_truncated: false,
            }),
            TerminalExecutionStatus::Completed,
        )
        .unwrap();
    completion.reply.send(completion.result).unwrap();
    let output = receiver.try_recv().unwrap().unwrap();
    assert!(output["exitCode"].is_null());
    assert!(
        output["output"]
            .as_str()
            .unwrap()
            .starts_with("result\nRouter(config)#")
    );
    assert!(
        !output["output"]
            .as_str()
            .unwrap()
            .contains("queued-before-command")
    );
    assert!(!state.busy("a") && !state.capturing("a"));
    // A subsequent command must not inherit the previous capture.
    let (request, _receiver) = execution_request("next", "external", "a", false);
    assert!(state.insert(request, None).is_ok());
    state.tasks.get_mut("a").unwrap().raw_capture =
        Some(RawCliCapture::new("Router#", Instant::now()));
    state.begin_capture("a", "next");
    state.process_output("a", None, "next-result\r\nRouter#");
    let completion = state
        .finish(
            "a",
            "next",
            Ok(TerminalExecuteResult {
                job_id: None,
                exit_code: None,
                ..result()
            }),
            TerminalExecutionStatus::Completed,
        )
        .unwrap();
    assert!(
        !completion.result.unwrap()["output"]
            .as_str()
            .unwrap()
            .contains("Router(config)")
    );
}

#[test]
fn raw_failures_keep_partial_output_and_require_recovery() {
    use nyaterm_core::raw_cli_capture::RawCliCapture;
    use std::time::Instant;
    for status in [
        TerminalExecutionStatus::Cancelled,
        TerminalExecutionStatus::Disconnected,
        TerminalExecutionStatus::TimedOut,
        TerminalExecutionStatus::Failed,
    ] {
        let mut state = TerminalExecutionState::default();
        let (request, _receiver) = execution_request("raw", "native", "a", false);
        assert!(state.insert(request, None).is_ok());
        state.tasks.get_mut("a").unwrap().raw_capture =
            Some(RawCliCapture::new("Router#", Instant::now()));
        state.begin_capture("a", "raw");
        state.process_output("a", None, "partial\r\n---- More ----");
        let completion = state
            .finish(
                "a",
                "raw",
                Err(super::rpc_failure(
                    "execution_incomplete",
                    "Review terminal",
                )),
                status,
            )
            .unwrap();
        assert!(completion.result.is_err());
        assert!(
            matches!(completion.event, Some(TerminalExecutionEvent::Finished { output, .. }) if output.contains("partial") && output.contains("More"))
        );
        assert!(!state.capturing("a"));
        assert_eq!(
            state.busy("a"),
            status != TerminalExecutionStatus::Disconnected
        );
        if status != TerminalExecutionStatus::Disconnected {
            assert!(state.confirm_recovered("a"));
            assert!(!state.busy("a"));
        }
    }
}

#[gpui::test]
fn raw_session_events_survive_full_degraded_ui_tail(cx: &mut gpui::TestAppContext) {
    // The frame worker and session bridge wake this test from real threads.
    cx.executor().allow_parking();
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::TERMINAL_UI_OUTPUT_TAIL_CAP;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::raw_cli_capture::{RawCliCapture, RawCliEnd};
    use nyaterm_transport::SessionEvent;
    use std::time::Instant;
    let directory = TestConfigDir::new("nyaterm-raw-session-events");
    let app = app_with_visible_local_session(cx, directory.path(), "raw");
    cx.update_entity(&app, |app, cx| {
        app.terminal.seed_session_view(
            "raw".into(),
            "x".repeat(TERMINAL_UI_OUTPUT_TAIL_CAP),
            "UTF-8",
        );
        app.terminal.enter_session_render_degraded("raw");
        app.shell.complete_terminal_windows_restore();
        let (request, _receiver) = execution_request("raw-task", "native", "raw", false);
        let state = &mut app.mcp.capabilities.terminal_executions;
        assert!(state.insert(request, None).is_ok());
        state.tasks.get_mut("raw").unwrap().raw_capture =
            Some(RawCliCapture::new("Router#", Instant::now()));
        app.sync_session_event_bridge_policy();
        app.start_runtime_data_plane_drain(cx);
        for event in [
            SessionEvent::OutputBoundary {
                session_id: "raw".into(),
                token: "raw-task".into(),
            },
            SessionEvent::Output {
                session_id: "raw".into(),
                data: b"command-result\r\nRouter#".to_vec(),
            },
        ] {
            app.session.push_event_bridge_ui_event_for_test(event);
        }
    });
    cx.run_until_parked();
    cx.update_entity(&app, |app, _| {
        let task = &app.mcp.capabilities.terminal_executions.tasks["raw"];
        assert!(task.capture_started);
        assert_eq!(
            task.raw_capture.as_ref().unwrap().poll(
                Instant::now() + Duration::from_secs(1),
                task.started + task.request.timeout.unwrap()
            ),
            Some(RawCliEnd::Prompt)
        );
    });
}

#[gpui::test]
fn sql_session_profile_tracks_entry_and_exit_and_blocks_background(cx: &mut gpui::TestAppContext) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::models::connection::AiExecutionProfile;
    use nyaterm_transport::{LocalSessionConfig, TelnetSessionConfig};

    let directory = TestConfigDir::new("nyaterm-sql-policy");
    let app = app_with_visible_local_session(cx, directory.path(), "sql");
    cx.update_entity(&app, |app, cx| {
        for launch in [
            SessionLaunchConfig::Local(LocalSessionConfig {
                shell_path: Some("bash".into()),
                ..Default::default()
            }),
            SessionLaunchConfig::Ssh(Box::default()),
            SessionLaunchConfig::Telnet(TelnetSessionConfig::default()),
        ] {
            app.session.metadata_mut("sql").unwrap().launch_config = launch;
            for profile in [
                AiExecutionProfile::Auto,
                AiExecutionProfile::Posix,
                AiExecutionProfile::Powershell,
                AiExecutionProfile::Cmd,
                AiExecutionProfile::Disabled,
            ] {
                app.session
                    .metadata_mut("sql")
                    .unwrap()
                    .ai_execution_profile = profile;
                for prompt in ["SQL>", "postgres=#", "app_db=!>", "MariaDB [app_db]>"] {
                    app.terminal
                        .seed_session_view("sql".into(), prompt.into(), "UTF-8");
                    let expected = if profile == AiExecutionProfile::Disabled {
                        profile
                    } else {
                        AiExecutionProfile::SendOnly
                    };
                    assert_eq!(app.ai_execution_profile_for_session("sql"), expected);
                    assert!(app.validate_ai_background_execution("sql").is_err());
                    let (request, mut receiver) =
                        execution_request("sql-background", "native", "sql", true);
                    app.start_terminal_execution(request, cx);
                    assert_eq!(
                        receiver.try_recv().unwrap().unwrap_err().code,
                        "permission_denied"
                    );
                    assert!(!app.mcp.capabilities.terminal_executions.busy("sql"));
                }
                app.terminal.seed_session_view(
                    "sql".into(),
                    "SQL> exit\r\nuser@host:~$ ".into(),
                    "UTF-8",
                );
                assert_eq!(
                    app.ai_execution_profile_for_session("sql"),
                    if profile == AiExecutionProfile::Auto {
                        AiExecutionProfile::Posix
                    } else {
                        profile
                    }
                );
                assert_eq!(
                    app.validate_ai_background_execution("sql").is_ok(),
                    profile != AiExecutionProfile::Disabled
                );
                assert_eq!(
                    app.session.metadata("sql").unwrap().ai_execution_profile,
                    profile
                );
            }
        }
    });
}

#[gpui::test]
fn sql_execution_sends_bare_query_and_collects_output_without_exit_code(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::models::connection::AiExecutionProfile;
    use nyaterm_core::raw_cli_capture::RawCliEnd;
    use nyaterm_transport::TelnetSessionConfig;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Instant;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-sql-wire");
    let app = app_with_visible_local_session(cx, directory.path(), "fixture");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        raw_tcp: true,
        ..Default::default()
    };
    let (manager, id) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let info = manager.create_telnet_session(config.clone()).unwrap();
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        metadata.launch_config = SessionLaunchConfig::Telnet(config);
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        app.session.register_session_metadata(&info.id, metadata);
        app.terminal
            .seed_session_view(info.id.clone(), "app_db=> ".into(), "UTF-8");
        (manager, info.id)
    });
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut receiver = cx.update_entity(&app, |app, cx| {
        let (mut request, receiver) = execution_request("sql-query", "native", &id, false);
        request.command = "select 1;".into();
        app.start_terminal_execution(request, cx);
        let state = &mut app.mcp.capabilities.terminal_executions;
        let task = &state.tasks[&id];
        assert!(task.capture.is_none());
        assert!(task.raw_capture.is_some());
        let marker = task.capture_marker_id.clone();
        state.begin_capture(&id, &marker).unwrap();
        state.process_output(&id, None, "select 1;\r\n 1\r\n(1 row)\r\napp_db=> ");
        let task = &state.tasks[&id];
        assert_eq!(
            task.raw_capture.as_ref().unwrap().poll(
                Instant::now() + Duration::from_secs(1),
                task.started + task.request.timeout.unwrap()
            ),
            Some(RawCliEnd::Prompt)
        );
        app.finish_terminal_execution(
            &id,
            &marker,
            Ok(TerminalExecuteResult {
                job_id: None,
                output: RawCliEnd::Prompt.description().into(),
                exit_code: None,
                duration_ms: 0,
                timed_out: false,
                source_truncated: false,
            }),
            TerminalExecutionStatus::Completed,
            cx,
        );
        receiver
    });
    let mut sent = [0; 10];
    stream.read_exact(&mut sent).unwrap();
    assert_eq!(&sent, b"select 1;\r");
    let reply = receiver.try_recv().unwrap().unwrap();
    assert!(reply["exitCode"].is_null());
    assert_eq!(reply["timedOut"], false);
    assert!(reply["output"].as_str().unwrap().contains("(1 row)"));
    assert!(!reply["output"].as_str().unwrap().contains("__DF_CMD_"));
    manager.close(&id).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn mcp_local_bash_waits_through_silence_and_records_automatic_history(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::{AiExecutionProfile, AiPermissionMode, CapabilityScope};
    use nyaterm_mcp_protocol::tool;
    use nyaterm_transport::LocalSessionConfig;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-mcp-bash-pty");
    std::fs::create_dir_all(directory.path()).unwrap();
    // Do not load or overwrite the developer's interactive Bash history.
    // Keep the launcher named bash so it exercises normal local integration.
    use std::os::unix::fs::PermissionsExt as _;
    let bash = directory.path().join("bash");
    std::fs::write(
        &bash,
        "#!/bin/sh\nexport HISTFILE=/dev/null\nexec /bin/bash \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&bash, std::fs::Permissions::from_mode(0o700)).unwrap();

    let app = app_with_visible_local_session(cx, directory.path(), "visible");
    let (manager, id, generation) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let config = LocalSessionConfig {
            shell_path: Some(bash.to_string_lossy().into_owned()),
            shell_args: vec!["--noprofile".into(), "--norc".into(), "-i".into()],
            working_dir: Some(directory.path().to_path_buf()),
            ..LocalSessionConfig::default()
        };
        let id = manager
            .create_local_session(config.clone())
            .expect("local Bash PTY")
            .id;
        let mut metadata = app.session.metadata("visible").unwrap().clone();
        metadata.launch_config = SessionLaunchConfig::Local(config);
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        app.session.register_session_metadata(&id, metadata);
        app.session.select_active_session(&id);
        app.terminal
            .seed_session_view(id.clone(), String::new(), "UTF-8");
        (manager, id, app.mcp.enable_public_for_test())
    });
    for (index, command) in ["pwd", "sleep 10 && uname -s", "pwd"]
        .into_iter()
        .enumerate()
    {
        let (reply, mut receiver) = tokio::sync::oneshot::channel();
        let started = Instant::now();
        cx.update_entity(&app, |app, cx| {
            app.dispatch_capability_request(CapabilityRequest {
                terminal_plan: None,
                extended_results: true,
                resolved_session_id: None,
                connection_id: "bash-pty-owner".into(),
                request_id: nyaterm_core::uuid(),
                generation: generation.clone(),
                client: "fixture".into(),
                permission_mode: AiPermissionMode::FullAccess,
                scope: CapabilityScope::AllSessions,
                tool: tool::TERMINAL_EXECUTE.into(),
                arguments: serde_json::json!({"sessionId": id, "command": command, "timeoutMs": 30000}),
                cancellation: CancellationToken::new(),
                approved: false,
                approval_decision: None,
                caller: CapabilityCaller::Mcp,
                reply,
            }, cx);
        });
        let result = loop {
            cx.run_until_parked();
            cx.update_entity(&app, |app, cx| {
                app.drain_session_events(cx);
                app.drain_terminal_frame_events(cx);
                app.poll_terminal_executions(cx);
            });
            if let Ok(result) = receiver.try_recv() {
                break result.unwrap();
            }
            assert!(
                started.elapsed() < Duration::from_secs(32),
                "{command} did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        cx.update_entity(&app, |app, _| {
            let history = app.session.session_history_snapshot(&id);
            assert_eq!(
                history.len(),
                index + 1,
                "entry classifications: {:?}",
                history
                    .iter()
                    .map(|entry| (
                        entry.source,
                        entry.command.len(),
                        entry.command == command,
                        entry.command.contains("__nya"),
                        entry.command.contains("__DF_CMD_")
                    ))
                    .collect::<Vec<_>>()
            );
            assert_eq!(history[0].command, command);
            assert!(history.iter().all(|entry| entry.source
                == crate::features::session::state::command_history::CommandHistorySource::Mcp));
            assert!(app.commands.command_history().is_empty());
        });
        assert_eq!(result["exitCode"], 0, "{command}");
        assert_eq!(result["timedOut"], false, "{command}");
        if command == "pwd" {
            let expected = directory.path().canonicalize().unwrap();
            assert_eq!(
                result["output"].as_str().unwrap(),
                expected.to_str().unwrap()
            );
        } else {
            assert!(started.elapsed() >= Duration::from_secs(10));
            let expected = if cfg!(target_os = "macos") {
                "Darwin"
            } else {
                "Linux"
            };
            assert_eq!(result["output"], expected);
        }
    }
    // Background execution has a separate task surface and must not enter the
    // interactive session's replayable history.
    let (mut background, mut receiver) =
        execution_request("background-history", "native", &id, true);
    background.command = "printf background-fixture".into();
    cx.update_entity(&app, |app, cx| app.start_terminal_execution(background, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| app.poll_terminal_executions(cx));
        if let Ok(result) = receiver.try_recv() {
            assert!(result.is_ok());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "background execution did not finish"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update_entity(&app, |app, _| {
        assert_eq!(app.session.session_history_snapshot(&id).len(), 3)
    });
    manager.close(&id).unwrap();
}

#[gpui::test]
fn mcp_consecutive_commands_keep_the_marked_shell_on_the_same_session(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::capabilities::CapabilityScope;
    use nyaterm_core::{AiExecutionProfile, AiPermissionMode};
    use nyaterm_mcp_protocol::tool;
    use nyaterm_transport::{SessionEvent, SshSessionProfile, TelnetSessionConfig};
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-mcp-consecutive-shell");
    let app = app_with_visible_ssh_session(cx, directory.path(), "fixture");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        raw_tcp: true,
        ..Default::default()
    };
    let (manager, id, generation) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let id = manager.create_telnet_session(config).unwrap().id;
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        let SessionLaunchConfig::Ssh(ssh) = &mut metadata.launch_config else {
            panic!("SSH test session");
        };
        ssh.profile = SshSessionProfile::NetworkDevice;
        app.session.register_session_metadata(&id, metadata);
        app.session.select_active_session(&id);
        app.terminal
            .seed_session_view(id.clone(), "\x1b[?2004hops@backend:~$ ".into(), "UTF-8");
        (manager, id, app.mcp.enable_public_for_test())
    });
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    for (input, output) in [
        (b"cd".as_slice(), "cd"),
        (
            b"\x03".as_slice(),
            "^C\x1b[?2004l\r\x1b[?2004h\x1b[?2004l\r\r\n\x1b[?2004h\x1b]0;fixture\x07ops@backend:~$ ",
        ),
        (
            b"\r".as_slice(),
            "\r\n\x1b[?2004l\r\x1b[?2004h\x1b]0;fixture\x07ops@backend:~$ ",
        ),
    ] {
        cx.update_entity(&app, |app, _| app.write_session_input_recorded(&id, input))
            .unwrap();
        let mut sent = vec![0; input.len()];
        stream.read_exact(&mut sent).unwrap();
        assert_eq!(sent, input);
        let previous = cx.update_entity(&app, |app, _| {
            app.terminal_session_output_tail(&id).unwrap().len()
        });
        // Replay transport splits that can bisect ESC sequences and OSC titles.
        cx.update_entity(&app, |app, _| {
            app.session
                .extend_pending_events(output.as_bytes().chunks(7).map(|chunk| {
                    SessionEvent::Output {
                        session_id: id.clone(),
                        data: chunk.to_vec(),
                    }
                }));
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            let received = cx.update_entity(&app, |app, cx| {
                // A session drain may yield at its wall-clock budget. Keep
                // pumping ingress as well as parsed frames until every split
                // reaches the view, including on slower native test runners.
                app.drain_session_events(cx);
                app.drain_terminal_frame_events(cx);
                app.terminal_session_output_tail(&id)
                    .unwrap()
                    .get(previous..)
                    == Some(output)
            });
            if received {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Bash PTY fixture output did not finish draining"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let mut repaint = None;
    for (command, expected, status, suffix) in [
        (
            "pwd",
            "/work",
            Some(0),
            "\x1b[?2004h\x1b]0;fixture\x07ops@backend:~$ ops@backend:~$ ",
        ),
        (
            "sleep 10 && uname -s",
            "Linux",
            Some(0),
            "\x1b[?2004hops@backend:~$ ",
        ),
        ("false", "", Some(1), "\x1b[?2004hChoose a destination: "),
        ("show", "menu response", None, "Choose a destination: "),
    ] {
        let (reply, mut receiver) = tokio::sync::oneshot::channel();
        cx.update_entity(&app, |app, cx| {
            app.dispatch_capability_request(CapabilityRequest {
                terminal_plan: None,
                extended_results: true,
                resolved_session_id: None,
                connection_id: "fixture-owner".into(),
                request_id: nyaterm_core::uuid(),
                generation: generation.clone(),
                client: "fixture".into(),
                permission_mode: AiPermissionMode::FullAccess,
                scope: CapabilityScope::AllSessions,
                tool: tool::TERMINAL_EXECUTE.into(),
                arguments: serde_json::json!({"sessionId": id, "command": command, "timeoutMs": 30000}),
                cancellation: CancellationToken::new(),
                approved: false,
                approval_decision: None,
                caller: CapabilityCaller::Mcp,
                reply,
            }, cx);
        });
        if let Some(prompt) = repaint.take() {
            assert!(receiver.try_recv().is_err());
            let assert_no_write = |stream: &mut std::net::TcpStream| {
                stream.set_nonblocking(true).unwrap();
                assert_eq!(
                    stream.read(&mut [0]).unwrap_err().kind(),
                    std::io::ErrorKind::WouldBlock
                );
                stream.set_nonblocking(false).unwrap();
            };
            cx.update_entity(&app, |app, _| {
                assert!(
                    !app.mcp
                        .capabilities
                        .terminal_executions
                        .tasks
                        .contains_key(&id)
                );
            });
            let after_enable = "\x1b[?2004h".len();
            let after_user = str::find(prompt, "ops@").unwrap() + "ops@".len();
            for (index, chunk) in [
                &prompt[..after_enable],
                &prompt[after_enable..after_user],
                &prompt[after_user..],
            ]
            .into_iter()
            .enumerate()
            {
                assert_no_write(&mut stream);
                cx.update_entity(&app, |app, cx| {
                    app.session.extend_pending_events([SessionEvent::Output {
                        session_id: id.clone(),
                        data: chunk.as_bytes().to_vec(),
                    }]);
                    app.drain_session_events(cx);
                    app.poll_terminal_executions(cx);
                    if index < 2 {
                        assert!(
                            !app.mcp
                                .capabilities
                                .terminal_executions
                                .tasks
                                .contains_key(&id)
                        );
                    }
                });
            }
        }
        if status.is_none() {
            cx.update_entity(&app, |app, cx| {
                app.mcp
                    .capabilities
                    .terminal_executions
                    .pending_posix_executions
                    .get_mut(&id)
                    .unwrap()
                    .deadline = Instant::now();
                app.poll_terminal_executions(cx);
                assert!(!app.mcp.capabilities.terminal_executions.busy(&id));
            });
            cx.run_until_parked();
            assert_eq!(
                receiver.try_recv().unwrap().unwrap_err().code,
                "target_not_ready"
            );
            stream.set_nonblocking(true).unwrap();
            assert_eq!(
                stream.read(&mut [0]).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            break;
        }
        let marker = cx.update_entity(&app, |app, _| {
            let task = &app.mcp.capabilities.terminal_executions.tasks[&id];
            assert_eq!(task.capture.is_some(), status.is_some(), "{command}");
            task.capture_marker_id.clone()
        });
        let wire = if status.is_some() {
            nyaterm_core::agent_capture::build_agent_capture_command(
                AiExecutionProfile::Posix,
                &marker,
                command,
            )
            .unwrap()
            .replace('\n', "\r")
        } else {
            format!("{command}\r")
        };
        let mut sent = vec![0; wire.len()];
        stream.read_exact(&mut sent).unwrap();
        assert_eq!(sent, wire.as_bytes());
        let output = if let Some(status) = status {
            format!(
                "\x1b[?2004l\r\n__DF_CMD_START_{marker}__\r\n{expected}\r\n__DF_CMD_END_{marker}_{status}__\r\n{suffix}"
            )
        } else {
            format!("{expected}\r\n{suffix}")
        };
        cx.update_entity(&app, |app, cx| {
            // Exercise the draining path as well as a prompt coalesced with END.
            let chunks = if command == "pwd" {
                repaint = Some(suffix);
                vec![&output[..output.len() - suffix.len()]]
            } else if command == "sleep 10 && uname -s" {
                let prompt_start = output.len() - suffix.len();
                vec![&output[..prompt_start], &output[prompt_start..]]
            } else {
                vec![output.as_str()]
            };
            app.session
                .extend_pending_events([SessionEvent::OutputBoundary {
                    session_id: id.clone(),
                    token: marker,
                }]);
            for chunk in chunks {
                app.session.extend_pending_events([SessionEvent::Output {
                    session_id: id.clone(),
                    data: chunk.as_bytes().to_vec(),
                }]);
                app.drain_session_events(cx);
            }
            if status.is_none() {
                app.mcp
                    .capabilities
                    .terminal_executions
                    .tasks
                    .get_mut(&id)
                    .unwrap()
                    .started -= Duration::from_secs(31);
                app.poll_terminal_executions(cx);
            }
            assert_eq!(
                app.mcp
                    .capabilities
                    .terminal_executions
                    .recovery_required(&id),
                status.is_none()
            );
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        let reply = loop {
            cx.run_until_parked();
            cx.update_entity(&app, |app, cx| {
                app.drain_session_events(cx);
                app.drain_terminal_frame_events(cx);
                app.poll_terminal_executions(cx);
            });
            match receiver.try_recv() {
                Ok(reply) => break reply,
                Err(oneshot::error::TryRecvError::Empty) => {}
                Err(oneshot::error::TryRecvError::Closed) => {
                    panic!("fixture execution reply closed")
                }
            }
            assert!(
                Instant::now() < deadline,
                "fixture execution did not complete"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        if let Some(status) = status {
            let reply = reply.unwrap();
            assert_eq!(reply["exitCode"], status);
            assert_eq!(reply["output"], expected);
            assert_eq!(reply["timedOut"], false);
        } else {
            assert_eq!(reply.unwrap_err().code, "execution_incomplete");
        }
    }
    manager.close(&id).unwrap();
}

#[gpui::test]
fn mcp_execute_uses_background_ssh_shell_evidence_and_preserves_unknown_recovery(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::capabilities::CapabilityScope;
    use nyaterm_core::{AiExecutionProfile, AiPermissionMode};
    use nyaterm_mcp_protocol::tool;
    use nyaterm_transport::{SessionEvent, TelnetSessionConfig};
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-mcp-background-ssh-evidence");
    let app = app_with_visible_ssh_session(cx, directory.path(), "active");
    for (prompt, command, exit_code, input_in_flight) in [
        ("\x1b[?2004hops@backend:~$ ", "pwd", Some(0), false),
        ("\x1b[?2004hops@backend:~$ ", "false", Some(1), false),
        (
            "\x1b]133;A\x07custom: \x1b]133;B\x07",
            "pwd",
            Some(0),
            false,
        ),
        ("\x1b[?2004hops@backend:~$ ", "pwd", None, true),
        ("ops@backend:~$ ", "pwd", None, false),
        ("\x1b[?2004hChoose a destination: ", "pwd", None, false),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..Default::default()
        };
        let (manager, id, generation) = cx.update_entity(&app, |app, _| {
            let manager = app.session.manager_handle();
            // Only the byte transport is replaced. Both app session records
            // are SSH tabs for the same saved connection.
            let id = manager.create_telnet_session(config).unwrap().id;
            let active = app.session.metadata_mut("active").unwrap();
            active.source_connection_id = Some("same-connection".into());
            active.ai_execution_profile = AiExecutionProfile::Auto;
            let mut metadata = active.clone();
            let crate::models::SessionLaunchConfig::Ssh(ssh) = &mut metadata.launch_config else {
                panic!("SSH test session");
            };
            ssh.profile = nyaterm_transport::SshSessionProfile::NetworkDevice;
            active.launch_config = metadata.launch_config.clone();
            app.session.register_session_metadata(&id, metadata);
            app.terminal.seed_session_view(
                "active".into(),
                "\x1b[?2004hadmin@gateway:~$ ".into(),
                "UTF-8",
            );
            app.terminal
                .seed_session_view(id.clone(), prompt.into(), "UTF-8");
            if prompt.ends_with("\x1b]133;B\x07") {
                use nyaterm_core::completion::types::{
                    CompletionScope, ShellCommandContext, ShellDialect,
                };
                app.commands.set_command_context(
                    id.clone(),
                    ShellCommandContext {
                        scope: CompletionScope::new(&["fixture"]),
                        dialect: ShellDialect::Bash,
                        command_events: true,
                    },
                );
            }
            assert_eq!(app.session.active_id(), Some("active"));
            let generation = app.mcp.enable_public_for_test();
            (manager, id, generation)
        });
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        if input_in_flight {
            cx.update_entity(&app, |app, _| {
                app.write_session_input_recorded(&id, b"choose\r")
            })
            .unwrap();
            let mut prior = [0; 7];
            stream.read_exact(&mut prior).unwrap();
            assert_eq!(&prior, b"choose\r");
        }
        let (reply, mut receiver) = tokio::sync::oneshot::channel();
        let marker = cx.update_entity(&app, |app, cx| {
            app.dispatch_capability_request(CapabilityRequest {
                terminal_plan: None,
                extended_results: true,
                resolved_session_id: None,
                connection_id: "fixture-owner".into(),
                request_id: nyaterm_core::uuid(),
                generation,
                client: "fixture".into(),
                permission_mode: AiPermissionMode::FullAccess,
                scope: CapabilityScope::AllSessions,
                tool: tool::TERMINAL_EXECUTE.into(),
                arguments: serde_json::json!({"sessionId": id, "command": command, "timeoutMs": 5000}),
                cancellation: CancellationToken::new(),
                approved: false,
                approval_decision: None,
                caller: CapabilityCaller::Mcp,
                reply,
            }, cx);
            assert_eq!(app.session.active_id(), Some("active"));
            let task = &app.mcp.capabilities.terminal_executions.tasks[&id];
            assert_eq!(task.capture.is_some(), exit_code.is_some(), "{prompt:?}");
            task.capture_marker_id.clone()
        });
        let expected = if exit_code.is_some() {
            format!(
                " printf '\\n__DF_CMD_''START_{marker}__\\n'; {{\r:\r{command}\r}}; _dfec=$?; printf '\\n__DF_CMD_''END_{marker}_'\"$_dfec\"'__\\n'; unset _dfec\r"
            )
        } else {
            format!("{command}\r")
        };
        let mut sent = vec![0; expected.len()];
        stream.read_exact(&mut sent).unwrap();
        assert_eq!(sent, expected.as_bytes());
        let output = if let Some(exit_code) = exit_code {
            format!(
                "\r\n__DF_CMD_START_{marker}__\r\n/work\r\n__DF_CMD_END_{marker}_{exit_code}__\r\n{prompt}"
            )
        } else {
            format!("{command}\r\n/work\r\n{prompt}")
        };
        cx.update_entity(&app, |app, cx| {
            app.session.extend_pending_events([
                SessionEvent::OutputBoundary {
                    session_id: id.clone(),
                    token: marker,
                },
                SessionEvent::Output {
                    session_id: id.clone(),
                    data: output.into_bytes(),
                },
            ]);
            app.drain_session_events(cx);
            if exit_code.is_none() {
                app.mcp
                    .capabilities
                    .terminal_executions
                    .tasks
                    .get_mut(&id)
                    .unwrap()
                    .started -= Duration::from_secs(6);
                app.poll_terminal_executions(cx);
            }
            assert_eq!(
                app.mcp
                    .capabilities
                    .terminal_executions
                    .recovery_required(&id),
                exit_code.is_none()
            );
            assert_eq!(app.session.active_id(), Some("active"));
        });
        cx.run_until_parked();
        let result = receiver.try_recv().unwrap();
        if let Some(exit_code) = exit_code {
            let result = result.unwrap();
            assert_eq!(result["exitCode"], exit_code);
            assert_eq!(result["timedOut"], false);
            assert_eq!(result["output"].as_str().unwrap().trim(), "/work");
        } else {
            assert_eq!(result.unwrap_err().code, "execution_incomplete");
        }
        manager.close(&id).unwrap();
    }
}

#[gpui::test]
fn posix_confirmation_is_scoped_to_the_session_and_preserves_recovery(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::AiExecutionProfile::{Posix, SendOnly};

    let directory = TestConfigDir::new("nyaterm-posix-confirmation");
    let app = app_with_visible_ssh_session(cx, directory.path(), "bastion");
    cx.update_entity(&app, |app, cx| {
        let id = "bastion";
        app.session.metadata_mut(id).unwrap().ai_execution_profile = SendOnly;
        app.terminal
            .seed_session_view(id.into(), "ops@backend:~$ ".into(), "UTF-8");
        assert_eq!(app.terminal_execution_profile(id, false), SendOnly);
        assert!(app.confirm_current_posix_shell(id));
        assert_eq!(app.terminal_execution_profile(id, false), Posix);
        assert_eq!(app.terminal_execution_profile(id, true), SendOnly);

        app.mcp
            .capabilities
            .terminal_executions
            .note_manual_takeover(id);
        assert_eq!(app.terminal_execution_profile(id, false), SendOnly);
        assert!(app.confirm_current_posix_shell(id));
        app.session.select_active_session("another-tab");
        assert_eq!(app.terminal_execution_profile(id, false), Posix);
        assert!(!app.current_posix_shell_is_confirmed("another-tab"));
        app.session.select_active_session(id);
        assert_eq!(app.terminal_execution_profile(id, false), Posix);

        assert!(app.confirm_current_posix_shell(id));
        app.terminal
            .seed_session_view(id.into(), "mysql> ".into(), "UTF-8");
        assert_eq!(app.terminal_execution_profile(id, false), SendOnly);
        assert!(!app.current_posix_shell_is_confirmed(id));
        assert!(!app.confirm_current_posix_shell(id));

        app.terminal
            .seed_session_view(id.into(), "ops@backend:~$ ".into(), "UTF-8");
        assert!(app.confirm_current_posix_shell(id));
        let (request, _receiver) = execution_request("incomplete", "native", id, false);
        let state = &mut app.mcp.capabilities.terminal_executions;
        assert!(state.insert(request, None).is_ok());
        app.finish_terminal_execution(
            id,
            "incomplete",
            Err(super::rpc_failure(
                "execution_incomplete",
                "No completion marker",
            )),
            TerminalExecutionStatus::TimedOut,
            cx,
        );
        assert!(!app.current_posix_shell_is_confirmed(id));
        assert!(
            app.mcp
                .capabilities
                .terminal_executions
                .recovery_required(id)
        );
        assert!(!app.confirm_current_posix_shell(id));
        let (request, mut receiver) = execution_request("next", "native", id, false);
        app.start_terminal_execution(request, cx);
        assert_eq!(
            receiver.try_recv().unwrap().unwrap_err().code,
            "target_recovery_required"
        );

        assert!(
            app.mcp
                .capabilities
                .terminal_executions
                .confirm_recovered(id)
        );
        assert!(app.confirm_current_posix_shell(id));
        app.close_terminal_executions_for_session(id, cx);
        assert!(!app.current_posix_shell_is_confirmed(id));
    });
}

#[gpui::test]
fn network_session_profile_and_background_policy_are_shared(cx: &mut gpui::TestAppContext) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::AiExecutionProfile;
    use nyaterm_transport::{SshSessionConfig, SshSessionProfile};

    let directory = TestConfigDir::new("nyaterm-network-policy");
    let app = app_with_visible_local_session(cx, directory.path(), "ssh");
    cx.update_entity(&app, |app, cx| {
        let metadata = app.session.metadata_mut("ssh").unwrap();
        metadata.launch_config = SessionLaunchConfig::Ssh(Box::new(SshSessionConfig {
            profile: SshSessionProfile::NetworkDevice,
            ..SshSessionConfig::default()
        }));
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        assert_eq!(
            app.ai_execution_profile_for_session("ssh"),
            AiExecutionProfile::SendOnly
        );
        for profile in [
            AiExecutionProfile::Auto,
            AiExecutionProfile::Posix,
            AiExecutionProfile::SendOnly,
            AiExecutionProfile::Disabled,
        ] {
            app.session
                .metadata_mut("ssh")
                .unwrap()
                .ai_execution_profile = profile;
            if profile != AiExecutionProfile::Auto {
                assert_eq!(app.ai_execution_profile_for_session("ssh"), profile);
            }
            assert!(app.validate_ai_background_execution("ssh").is_err());
            let (request, mut receiver) =
                execution_request("background", "external MCP", "ssh", true);
            app.start_terminal_execution(request, cx);
            assert_eq!(
                receiver.try_recv().unwrap().unwrap_err().code,
                "permission_denied"
            );
            assert!(!app.mcp.capabilities.terminal_executions.busy("ssh"));
        }
        let metadata = app.session.metadata_mut("ssh").unwrap();
        metadata.launch_config = SessionLaunchConfig::Ssh(Box::default());
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        app.terminal
            .seed_session_view("ssh".into(), "root#".into(), "UTF-8");
        assert_eq!(
            app.ai_execution_profile_for_session("ssh"),
            AiExecutionProfile::Posix
        );
        assert!(app.validate_ai_background_execution("ssh").is_ok());
    });
}

#[gpui::test]
fn raw_output_loss_cancellation_and_disconnect_release_the_shared_task(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::raw_cli_capture::RawCliCapture;
    use std::time::Instant;
    let directory = TestConfigDir::new("nyaterm-raw-endings");
    let app = app_with_visible_local_session(cx, directory.path(), "raw");
    for outcome in ["loss", "cancel", "disconnect", "timeout"] {
        cx.update_entity(&app, |app, cx| {
            app.session.metadata_mut("raw").unwrap().disconnected = false;
            let (request, mut receiver) = execution_request(outcome, "native", "raw", false);
            let cancellation = request.cancellation.clone();
            let state = &mut app.mcp.capabilities.terminal_executions;
            assert!(state.insert(request, None).is_ok());
            state.tasks.get_mut("raw").unwrap().raw_capture =
                Some(RawCliCapture::new("Router#", Instant::now()));
            state.begin_capture("raw", outcome);
            state.process_output("raw", None, "retained-prefix");
            match outcome {
                "loss" => app.note_terminal_execution_output_dropped("raw", cx),
                "cancel" => {
                    cancellation.cancel();
                    app.poll_terminal_executions(cx);
                }
                "disconnect" => {
                    app.session.metadata_mut("raw").unwrap().disconnected = true;
                    app.poll_terminal_executions(cx);
                }
                _ => {
                    app.mcp
                        .capabilities
                        .terminal_executions
                        .tasks
                        .get_mut("raw")
                        .unwrap()
                        .started = Instant::now() - Duration::from_secs(31);
                    app.poll_terminal_executions(cx);
                }
            }
            let result = receiver.try_recv().unwrap();
            if outcome == "loss" {
                let value = result.unwrap();
                assert_eq!(value["sourceTruncated"], true);
                assert!(
                    value["output"]
                        .as_str()
                        .unwrap()
                        .contains("retained-prefix")
                );
            } else {
                assert!(result.is_err());
            }
            if app
                .mcp
                .capabilities
                .terminal_executions
                .recovery_required("raw")
            {
                assert!(
                    app.mcp
                        .capabilities
                        .terminal_executions
                        .confirm_recovered("raw")
                );
            }
            assert!(!app.mcp.capabilities.terminal_executions.busy("raw"));
            assert!(!app.mcp.capabilities.terminal_executions.capturing("raw"));
        });
    }
}

#[test]
fn cancellation_after_end_keeps_exit_evidence_and_does_not_require_shell_recovery() {
    use nyaterm_mcp_protocol::{TerminalJobStatus, TerminalProcessState};
    let mut state = TerminalExecutionState::default();
    let (request, _) = execution_request("job", "owner", "a", false);
    let cancellation = request.cancellation.clone();
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("job".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "job");
    let captured = state
        .process_output(
            "a",
            None,
            "__DF_CMD_START_job__\nprefix\n__DF_CMD_END_job_17__\nprompt>",
        )
        .completed
        .remove(0);
    cancellation.cancel();
    let mut outcome = result();
    outcome.exit_code = captured.exit_code;
    outcome.output = captured.output;
    let completion = state
        .finish("a", "job", Ok(outcome), TerminalExecutionStatus::Completed)
        .unwrap();
    assert_eq!(completion.result.unwrap_err().code, "cancelled");
    assert!(!state.busy("a"));
    assert_eq!(state.jobs["job"].status, TerminalJobStatus::Cancelled);
    assert_eq!(
        state.jobs["job"].process_state,
        TerminalProcessState::ExitConfirmed
    );
    assert_eq!(state.jobs["job"].exit_code, Some(17));
}

#[test]
fn timeout_blocks_reexecution_until_matching_late_end_and_retains_job_outcome() {
    use nyaterm_mcp_protocol::{TerminalJobStatus, TerminalProcessState};
    let mut state = TerminalExecutionState::default();
    let (request, _) = execution_request("job", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register_streaming("job".into(), true);
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "job");
    state.process_output("a", None, "__DF_CMD_START_job__\nprefix\n");
    state
        .finish("a", "job", Ok(result()), TerminalExecutionStatus::TimedOut)
        .unwrap();
    assert!(state.recovery_required("a"));
    let (request, _) = execution_request("other", "owner", "a", false);
    assert!(state.insert(request, None).is_err());
    state.process_output("a", None, "tail\n__DF_CMD_END_other_0__");
    assert!(state.busy("a"));
    state.process_output("a", None, "\n__DF_CMD_END_job_7__\nprompt>");
    assert!(!state.busy("a"));
    let job = &state.jobs["job"];
    assert_eq!(job.status, TerminalJobStatus::TimedOut);
    assert_eq!(job.process_state, TerminalProcessState::ExitConfirmed);
    assert_eq!(job.exit_code, Some(7));
    let output = job.output.read(0, 16384).unwrap().data;
    assert!(output.contains("prefix") && output.contains("tail"));
    assert!(!output.contains("prompt>"));
}
#[test]
fn manual_takeover_and_result_expiry_do_not_release_recovery_guard() {
    let mut state = TerminalExecutionState::default();
    let (request, _) = execution_request("job", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("job".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "job");
    state.process_output("a", None, "__DF_CMD_START_job__\nprefix");
    state
        .finish("a", "job", Ok(result()), TerminalExecutionStatus::TimedOut)
        .unwrap();
    state.note_manual_takeover("a");
    state.process_output("a", None, "manual command output");
    assert!(
        !state.jobs["job"]
            .output
            .read(0, 16384)
            .unwrap()
            .data
            .contains("manual command")
    );
    state.jobs.clear();
    assert!(state.busy("a"));
    assert!(state.confirm_recovered("a"));
    assert!(!state.busy("a"));
}

#[test]
fn manual_takeover_returns_a_distinct_cancel_message() {
    let mut state = TerminalExecutionState::default();
    let (request, _) = execution_request("job", "owner", "a", false);
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register("job".into());
    assert!(state.insert(request, Some(capture)).is_ok());
    state.begin_capture("a", "job");
    state.note_manual_takeover("a");

    let completion = state
        .finish("a", "job", Ok(result()), TerminalExecutionStatus::Cancelled)
        .unwrap();
    let error = completion.result.unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(error.message.contains("taken over by the user"));
}

#[test]
fn cancelling_one_waiter_does_not_cancel_another_waiter_or_the_job() {
    let mut state = TerminalExecutionState::default();
    let cancelled = CancellationToken::new();
    let live = CancellationToken::new();
    let (a, mut ar) = oneshot::channel();
    let (b, mut br) = oneshot::channel();
    state.waiters.insert(
        "operation".into(),
        vec![
            super::TerminalExecutionWaiter {
                cancellation: cancelled.clone(),
                reply: a,
            },
            super::TerminalExecutionWaiter {
                cancellation: live.clone(),
                reply: b,
            },
        ],
    );
    cancelled.cancel();
    state.prune_waiters(std::time::Instant::now());
    assert_eq!(state.waiters["operation"].len(), 1);
    let result = Ok(serde_json::json!({"output":"once"}));
    state.complete_waiters("operation", &result);
    assert!(ar.try_recv().is_err());
    assert_eq!(br.try_recv().unwrap().unwrap()["output"], "once");
    assert!(!live.is_cancelled());
}

#[gpui::test]
fn inline_job_returns_before_completion_survives_request_cancellation_and_stops_once(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::capability_runtime::{CapabilityCaller, CapabilityRequest};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::{AiPermissionMode, CapabilityScope};
    use nyaterm_mcp_protocol::tool;
    use nyaterm_transport::{SessionEvent, TelnetSessionConfig};
    use std::io::Read;
    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-inline-job-contract");
    let app = app_with_visible_local_session(cx, directory.path(), "fixture");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        raw_tcp: true,
        ..Default::default()
    };
    let (manager, session) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let info = manager.create_telnet_session(config.clone()).unwrap();
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        metadata.launch_config = SessionLaunchConfig::Telnet(config);
        app.session.register_session_metadata(&info.id, metadata);
        app.terminal
            .seed_session_view(info.id.clone(), String::new(), "UTF-8");
        (manager, info.id)
    });
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let request = |tool: &str, arguments: Value| {
        let (reply, receiver) = oneshot::channel();
        (
            CapabilityRequest {
                terminal_plan: None,
                extended_results: true,
                resolved_session_id: None,
                connection_id: "owner".into(),
                request_id: nyaterm_core::uuid(),
                generation: "generation".into(),
                client: "fixture".into(),
                permission_mode: AiPermissionMode::FullAccess,
                scope: CapabilityScope::AllSessions,
                tool: tool.into(),
                arguments,
                cancellation: CancellationToken::new(),
                approved: true,
                approval_decision: None,
                caller: CapabilityCaller::Mcp,
                reply,
            },
            receiver,
        )
    };
    let (start, mut receiver) = request(
        tool::TERMINAL_START,
        serde_json::json!({"sessionId":session,"command":"sleep 30","idempotencyKey":"once"}),
    );
    let cancellation = start.cancellation.clone();
    let job = cx.update_entity(&app, |app, cx| {
        app.dispatch_terminal_start(start, cx);
        receiver.try_recv().unwrap().unwrap()["jobId"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    let input = nyaterm_core::agent_capture::build_agent_capture_command(
        nyaterm_core::AiExecutionProfile::Posix,
        &job,
        "sleep 30",
    )
    .unwrap();
    let wire = input.replace('\n', "\r");
    let mut bytes = vec![0; wire.len()];
    stream.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, wire.as_bytes());
    cx.update_entity(&app, |app, cx| {
        let (retry, mut receiver) = request(
            tool::TERMINAL_START,
            serde_json::json!({"sessionId":session,"command":"sleep 30","backend":"inline_pty","idempotencyKey":"once"}),
        );
        app.dispatch_terminal_start(retry, cx);
        assert_eq!(receiver.try_recv().unwrap().unwrap()["jobId"], job);
        let (conflict, mut receiver) = request(
            tool::TERMINAL_START,
            serde_json::json!({"sessionId":session,"command":"sleep 30","timeoutMs":310000,"idempotencyKey":"once"}),
        );
        app.dispatch_terminal_start(conflict, cx);
        assert_eq!(receiver.try_recv().unwrap().unwrap_err().code, "idempotency_conflict");
    });
    cancellation.cancel();
    cx.update_entity(&app, |app, cx| {
        let task = app
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get_mut(&session)
            .unwrap();
        task.started -= Duration::from_secs(301);
        app.poll_terminal_executions(cx);
        assert!(app.mcp.capabilities.terminal_executions.busy(&session));
        let (poll, mut receiver) = request(tool::TERMINAL_POLL, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_poll(poll);
        let result = receiver.try_recv().unwrap().unwrap();
        assert!(matches!(
            result["status"].as_str(),
            Some("starting" | "running")
        ));
        assert_eq!(result["terminalState"], "busy");
        app.session.extend_pending_events([
            SessionEvent::OutputBoundary {
                session_id: session.clone(),
                token: job.clone(),
            },
            SessionEvent::Output {
                session_id: session.clone(),
                data: format!("__DF_CMD_START_{job}__\nrunning\n").into_bytes(),
            },
        ]);
        app.drain_session_events(cx);
        let (stop, mut receiver) = request(tool::TERMINAL_STOP, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_stop(stop, cx);
        assert_eq!(receiver.try_recv().unwrap().unwrap()["stopState"], "sent");
    });
    let mut interrupt = [0];
    stream.read_exact(&mut interrupt).unwrap();
    assert_eq!(interrupt, [3]);
    cx.update_entity(&app, |app, cx| {
        let (stop, mut receiver) = request(tool::TERMINAL_STOP, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_stop(stop, cx);
        assert_eq!(receiver.try_recv().unwrap().unwrap()["stopState"], "sent");
        app.session.extend_pending_events([SessionEvent::Output {
            session_id: session.clone(),
            data: format!("tail\n__DF_CMD_END_{job}_130__\nprompt>").into_bytes(),
        }]);
        app.drain_session_events(cx);
        let (poll, mut receiver) = request(tool::TERMINAL_POLL, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_poll(poll);
        let result = receiver.try_recv().unwrap().unwrap();
        assert_eq!(result["status"], "cancelled");
        assert_eq!(result["processState"], "exit_confirmed");
        assert_eq!(result["terminalState"], "ready");
        assert!(result["output"].as_str().unwrap().contains("running"));
        assert!(result["output"].as_str().unwrap().contains("tail"));
        assert!(!result["output"].as_str().unwrap().contains("prompt>"));
        let (stop, mut receiver) = request(tool::TERMINAL_STOP, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_stop(stop, cx);
        let result = receiver.try_recv().unwrap().unwrap();
        assert_eq!(result["stopState"], "confirmed_ended");
        assert_eq!(result["processState"], "exit_confirmed");
    });
    let frame = cx.update_entity(&app, |app, _| {
        app.terminal.request_frame_text_for_test(&session)
    });
    let text = futures::executor::block_on(frame).unwrap().unwrap();
    assert_eq!(text.matches("│ running").count(), 1);
    assert_eq!(text.matches("│ tail").count(), 1);
    assert!(!text.contains("__DF_CMD_"));
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    assert!(stream.read(&mut interrupt).is_err());
    cx.update_entity(&app, |app, cx| {
        let args = serde_json::json!({"sessionId":session,"command":"sleep 30","idempotencyKey":"execute-once"});
        let (execute, mut receiver) = request(tool::TERMINAL_EXECUTE, args.clone());
        app.dispatch_shared_terminal_execute(execute, session.clone(), cx);
        let task = &mut app.mcp.capabilities.terminal_executions.tasks.get_mut(&session).unwrap();
        assert_eq!(task.request.timeout, None);
        let execute_job = task.capture_marker_id.clone();
        task.started -= Duration::from_millis(8500);
        app.poll_terminal_executions(cx);
        assert!(matches!(receiver.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        app.mcp.capabilities.terminal_executions.tasks.get_mut(&session).unwrap().started -=
            Duration::from_secs(30);
        app.poll_terminal_executions(cx);
        let pending = receiver.try_recv().unwrap().unwrap_err();
        assert_eq!(pending.code, "execution_pending");
        assert!(pending.message.contains(&execute_job));
        assert!(!app.mcp.capabilities.terminal_executions.recovery_required(&session));

        app.session.extend_pending_events([
            SessionEvent::OutputBoundary { session_id: session.clone(), token: execute_job.clone() },
            SessionEvent::Output {
                session_id: session.clone(),
                data: format!("__DF_CMD_START_{execute_job}__\nfinished\n__DF_CMD_END_{execute_job}_0__\nprompt>").into_bytes(),
            },
        ]);
        app.drain_session_events(cx);
        let (poll, mut receiver) = request(tool::TERMINAL_POLL, serde_json::json!({"jobId":execute_job}));
        app.dispatch_terminal_poll(poll);
        let result = receiver.try_recv().unwrap().unwrap();
        assert_eq!(result["status"], "completed");
        assert_eq!(result["exitCode"], 0);
        assert_eq!(result["terminalState"], "ready");
        let (retry, mut receiver) = request(tool::TERMINAL_EXECUTE, args);
        app.dispatch_shared_terminal_execute(retry, session.clone(), cx);
        assert_eq!(receiver.try_recv().unwrap().unwrap()["exitCode"], 0);
    });
    cx.update_entity(&app, |app, cx| {
        let (start, mut receiver) = request(
            tool::TERMINAL_START,
            serde_json::json!({"sessionId":session,"command":"sleep 30","timeoutMs":1000}),
        );
        app.dispatch_terminal_start(start, cx);
        let timed_job = receiver.try_recv().unwrap().unwrap()["jobId"].clone();
        let task = app
            .mcp
            .capabilities
            .terminal_executions
            .tasks
            .get_mut(&session)
            .unwrap();
        task.started -= Duration::from_secs(2);
        app.poll_terminal_executions(cx);
        let (poll, mut receiver) =
            request(tool::TERMINAL_POLL, serde_json::json!({"jobId":timed_job}));
        app.dispatch_terminal_poll(poll);
        let result = receiver.try_recv().unwrap().unwrap();
        assert_eq!(result["status"], "timed_out");
        assert_eq!(result["terminalState"], "recovery_required");
    });
    manager.close(&session).unwrap();
    cx.update_entity(&app, |app, cx| {
        app.session.metadata_mut(&session).unwrap().disconnected = true;
        let (stop, mut receiver) = request(tool::TERMINAL_STOP, serde_json::json!({"jobId":job}));
        app.dispatch_terminal_stop(stop, cx);
        let result = receiver.try_recv().unwrap().unwrap();
        assert_eq!(result["stopState"], "target_invalid");
        assert_eq!(result["terminalState"], "disconnected");
    });
}

#[test]
fn mcp_capture_blocks_navigation_fallback_even_with_a_visible_shell_prompt() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    let dir = TestConfigDir::new("nyaterm-navigation-mcp-capture");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, _| {
        app.terminal
            .seed_session_view("s1".into(), "$ echo visible".into(), "UTF-8");
        assert!(app.prepare_command_navigation_input(b"\r").is_some());
        let (request, _receiver) = execution_request("capture", "owner", "s1", false);
        let mut capture = AgentOutputCaptureProcessor::new();
        capture.register("capture".into());
        assert!(
            app.mcp
                .capabilities
                .terminal_executions
                .insert(request, Some(capture))
                .is_ok()
        );
        assert!(app.prepare_command_navigation_input(b"\r").is_none());
    });
}

#[gpui::test]
fn osc133_shell_supports_consecutive_commands_with_split_prompts(cx: &mut gpui::TestAppContext) {
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::AiExecutionProfile;
    use nyaterm_core::completion::types::{CompletionScope, ShellCommandContext, ShellDialect};
    use nyaterm_transport::SshSessionProfile;

    let directory = TestConfigDir::new("nyaterm-osc133-consecutive");
    let app = app_with_visible_ssh_session(cx, directory.path(), "bastion");
    cx.update_entity(&app, |app, cx| {
        let session = "bastion";
        let metadata = app.session.metadata_mut(session).unwrap();
        metadata.ai_execution_profile = AiExecutionProfile::Auto;
        let SessionLaunchConfig::Ssh(ssh) = &mut metadata.launch_config else {
            panic!("SSH fixture")
        };
        ssh.profile = SshSessionProfile::NetworkDevice;
        for dialect in [ShellDialect::Bash, ShellDialect::Zsh] {
            app.commands.set_command_context(
                session.into(),
                ShellCommandContext {
                    scope: CompletionScope::new(&["fixture"]),
                    dialect,
                    command_events: true,
                },
            );
            for split_prompt in [false, true] {
                let prompt = "\x1b]133;A\x07custom: \x1b]133;B\x07";
                app.terminal
                    .seed_session_view(session.into(), prompt.into(), "UTF-8");
                for step in 0..2 {
                    assert_eq!(
                        app.terminal_execution_profile(session, false),
                        AiExecutionProfile::Posix
                    );
                    // Model the empty fresh-output suffix after command submission.
                    app.terminal
                        .seed_session_view(session.into(), String::new(), "UTF-8");
                    let id = format!("command-{step}");
                    let (request, _receiver) = execution_request(&id, "owner", session, false);
                    let mut capture = AgentOutputCaptureProcessor::new();
                    capture.register(id.clone());
                    capture.observe_post_capture();
                    let state = &mut app.mcp.capabilities.terminal_executions;
                    state.invalidate_posix_marker_prompt(session);
                    assert!(state.insert(request, Some(capture)).is_ok());
                    state.begin_capture(session, &id).unwrap();
                    state.tasks.get_mut(session).unwrap().observe_posix_prompt = true;
                    let end = format!("__DF_CMD_START_{id}__\n/work\n__DF_CMD_END_{id}_{step}__\n");
                    let chunks = if split_prompt {
                        std::iter::once(end)
                            .chain(prompt.chars().map(|ch| ch.to_string()))
                            .collect::<Vec<_>>()
                    } else {
                        vec![format!("{end}{prompt}")]
                    };
                    let mut completions = 0;
                    for chunk in chunks {
                        let output = app.process_terminal_execution_output(session, &chunk, cx);
                        assert!(output.visible_text.is_empty());
                        for captured in output.completed {
                            completions += 1;
                            assert_eq!(captured.exit_code, Some(step));
                            assert_eq!(captured.output, "/work");
                            app.finish_terminal_execution(
                                session,
                                &id,
                                Ok(TerminalExecuteResult {
                                    output: captured.output,
                                    exit_code: captured.exit_code,
                                    ..result()
                                }),
                                TerminalExecutionStatus::Completed,
                                cx,
                            );
                        }
                    }
                    assert_eq!(completions, 1);
                    assert_eq!(
                        app.terminal_execution_profile(session, false),
                        AiExecutionProfile::Posix,
                        "the same integrated shell must support the next captured command"
                    );
                    assert!(!app.mcp.capabilities.terminal_executions.capturing(session));
                }
            }
        }
    });
}

#[test]
fn ctrl_c_takeover_releases_post_prompt_capture_and_preserves_new_evidence() {
    for split_title in [false, true] {
        let mut state = TerminalExecutionState::default();
        let (request, _receiver) = execution_request("one", "owner", "session", false);
        let mut capture = AgentOutputCaptureProcessor::new();
        capture.register("one".into());
        capture.observe_post_capture();
        assert!(state.insert(request, Some(capture)).is_ok());
        state.begin_capture("session", "one").unwrap();
        state.tasks.get_mut("session").unwrap().observe_posix_prompt = true;
        state.process_output(
            "session",
            None,
            &format!(
                "__DF_CMD_START_one__\n/work\n__DF_CMD_END_one_0__\n{}",
                if split_title { "\x1b]0;" } else { "" }
            ),
        );
        state
            .finish(
                "session",
                "one",
                Ok(result()),
                TerminalExecutionStatus::Completed,
            )
            .unwrap();
        // Ctrl+C is allowed through the input gate during post-command draining.
        state.note_manual_takeover("session");
        if split_title {
            assert!(
                state
                    .expire_draining(Instant::now() + Duration::from_secs(2))
                    .is_empty()
            );
        }
        let prompt = "^C\r\n\x1b]133;A\x07\x1b[?2004hops@backend:~$ \x1b]133;B\x07";
        let output = state.process_output(
            "session",
            None,
            &format!(
                "{}{prompt}",
                if split_title {
                    "__DF_CMD_END_one_9__\x07"
                } else {
                    ""
                }
            ),
        );
        assert_eq!(output.visible_text, prompt);
        assert!(output.completed.is_empty());
        assert!(!state.capturing("session"));
        assert!(!state.posix_shells_after_marker.contains("session"));
    }
}

#[gpui::test]
fn local_session_get_and_inline_execution_agree_on_the_target_shell(cx: &mut gpui::TestAppContext) {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::capabilities::CapabilityScopeSnapshot;
    use nyaterm_core::models::connection::AiExecutionProfile::{
        Auto, Cmd, Disabled, Posix, Powershell, SendOnly,
    };
    use nyaterm_transport::LocalSessionConfig;

    let directory = TestConfigDir::new("nyaterm-local-profile");
    let app = app_with_visible_local_session(cx, directory.path(), "visible");
    cx.update_entity(&app, |app, _| {
        let scope = CapabilityScopeSnapshot {
            session_ids: ["target".into()].into(),
            ..Default::default()
        };
        let mut metadata = app.session.metadata("visible").unwrap().clone();
        for (program, configured, expected, wire) in [
            ("pwsh.exe", Posix, Powershell, "powershell"),
            (
                r"C:\Program Files\PowerShell\7\pwsh.exe",
                Auto,
                Powershell,
                "powershell",
            ),
            ("powershell.exe", Auto, Powershell, "powershell"),
            ("cmd.exe", Posix, Cmd, "cmd"),
            ("bash", Auto, Posix, "posix"),
            ("wsl.exe", Auto, Posix, "posix"),
            ("custom", Auto, SendOnly, "send_only"),
            ("custom", Powershell, Powershell, "powershell"),
            ("pwsh.exe", Disabled, Disabled, "disabled"),
            ("pwsh.exe", SendOnly, SendOnly, "send_only"),
        ] {
            metadata.ai_execution_profile = configured;
            metadata.launch_config = SessionLaunchConfig::Local(LocalSessionConfig {
                shell_path: Some(program.into()),
                ..Default::default()
            });
            app.session
                .register_session_metadata("target", metadata.clone());
            let result = app
                .mcp_session_get(&scope, "target", "owner", true)
                .unwrap();
            assert_eq!(result["terminalExecution"], wire, "{program}");
            assert_eq!(app.terminal_execution_profile("target", false), expected);
            assert_eq!(
                app.session.metadata("target").unwrap().ai_execution_profile,
                configured
            );
        }
    });
}
