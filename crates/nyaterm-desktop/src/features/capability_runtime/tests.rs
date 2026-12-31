use super::{CapabilityCaller, CapabilityRequest, CapabilityRuntimeState, mcp_grant_key};
use gpui::AppContext as _;
use gpui::TestBackgroundExecutorExt as _;
use gpui::TestForegroundExecutorExt as _;
use nyaterm_core::{AiPermissionMode, CapabilityScope};
use nyaterm_mcp_protocol::{MAX_INLINE_OUTPUT_BYTES, OutputReadArgs, tool};
use serde_json::json;

fn request(owner: &str, caller: CapabilityCaller, command: &str) -> CapabilityRequest {
    let (reply, _) = tokio::sync::oneshot::channel();
    CapabilityRequest {
        terminal_plan: None,
        extended_results: true,
        resolved_session_id: None,
        connection_id: owner.into(),
        request_id: format!("{owner}:call"),
        generation: "generation".into(),
        client: "fixture".into(),
        permission_mode: AiPermissionMode::Confirm,
        scope: CapabilityScope::AllSessions,
        tool: tool::TERMINAL_EXECUTE.into(),
        arguments: json!({"sessionId":"s","command":command}),
        cancellation: tokio_util::sync::CancellationToken::new(),
        approved: false,
        approval_decision: None,
        caller,
        reply,
    }
}

#[gpui::test]
fn profile_permissions_cover_direct_tools_without_expanding_host_or_session_scope(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::mcp::AgentToolPolicy;
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::AiSettings;
    use nyaterm_core::ai::external_agents::{
        ExternalAgentProfile,
        permissions::{AgentPermissions, Rule},
    };

    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-profile-permissions");
    let app = app_with_visible_ssh_session(cx, dir.path(), "s");
    cx.update_entity(&app, |app, cx| {
        let turn = |strategy: &str, permissions| {
            let mut profile = ExternalAgentProfile::new(strategy.into(), strategy);
            profile.enabled = true;
            profile.tool_permissions = permissions;
            let kind = profile.agent_kind();
            let settings = AiSettings {
                external_agents: Some(vec![profile]),
                ..Default::default()
            };
            let credential = app
                .create_ephemeral_mcp_credential(
                    vec!["s".into()],
                    Some("s".into()),
                    AiPermissionMode::Confirm,
                    AgentToolPolicy::for_agent(&settings, &kind),
                )
                .unwrap();
            let generation = credential
                .environment()
                .remove("NYATERM_MCP_GENERATION")
                .unwrap();
            (credential, generation)
        };
        let full = AgentPermissions::preset(&AiPermissionMode::FullAccess);
        let (_full, full) = turn("codex", Some(full));
        let (_observer, observer) = turn(
            "codex",
            Some(AgentPermissions::preset(&AiPermissionMode::Observer)),
        );
        let (_smart, smart) = turn(
            "codex",
            Some(AgentPermissions::preset(&AiPermissionMode::Auto)),
        );
        let custom = AgentPermissions {
            commands: Rule::Allow,
            read_files: Rule::Allow,
            output: Rule::Deny,
            delete_files: Rule::Deny,
            ..AgentPermissions::preset(&AiPermissionMode::Confirm)
        };
        let (_custom, custom) = turn("codex", Some(custom));
        let (_claude, claude) = turn("claude", None);
        let (_generic, generic) = turn("custom_acp", None);
        let public = app.mcp.enable_public_for_test();
        let file = json!({"sessionId":"s","path":"fixture"});
        let output = json!({"sessionId":"s","lines":20});
        let write = json!({"sessionId":"s","path":"example.txt","content":"test"});
        let force = json!({"sessionId":"s","path":"example.txt","content":"test","force":true});
        let open = json!({"connectionId":"fixture"});
        let command = json!({"sessionId":"s","command":"pwd"});
        let other = json!({"sessionId":"different","path":"fixture"});
        let transfer = json!({"sessionId":"s","remotePath":"/test","localPath":"/host"});
        // Stop at authorization without dispatching operations to any host.
        for (index, (generation, name, args, expected)) in [
            (&full, tool::SFTP_LIST, &file, "allow"),
            (&full, tool::SFTP_READ_TEXT, &file, "allow"),
            (&full, tool::SFTP_WRITE_TEXT, &force, "allow"),
            (&full, tool::SFTP_DELETE, &file, "allow"),
            (&full, tool::SESSION_OPEN, &open, "allow"),
            (&full, tool::TERMINAL_RECENT_OUTPUT, &output, "allow"),
            (&full, tool::SFTP_LIST, &other, "scope_denied"),
            (&full, tool::SFTP_UPLOAD, &transfer, "scope_denied"),
            (&full, tool::SFTP_DOWNLOAD, &transfer, "scope_denied"),
            (&observer, tool::SFTP_LIST, &file, "ask"),
            (
                &observer,
                tool::SFTP_WRITE_TEXT,
                &write,
                "permission_denied",
            ),
            (&observer, tool::SESSION_OPEN, &open, "permission_denied"),
            (
                &observer,
                tool::TERMINAL_EXECUTE,
                &command,
                "permission_denied",
            ),
            (&smart, tool::SFTP_LIST, &file, "allow"),
            (&smart, tool::SFTP_READ_TEXT, &file, "allow"),
            (&smart, tool::SFTP_WRITE_TEXT, &write, "allow"),
            (&smart, tool::SFTP_WRITE_TEXT, &force, "once"),
            (&smart, tool::SFTP_DELETE, &file, "once"),
            (&custom, tool::SFTP_LIST, &file, "allow"),
            (&custom, tool::SFTP_READ_TEXT, &file, "allow"),
            (&custom, tool::SFTP_WRITE_TEXT, &write, "ask"),
            (&custom, tool::SFTP_DELETE, &file, "permission_denied"),
            (
                &custom,
                tool::TERMINAL_RECENT_OUTPUT,
                &output,
                "permission_denied",
            ),
            (&claude, tool::SFTP_LIST, &file, "ask"),
            (&generic, tool::SFTP_LIST, &file, "ask"),
            (&public, tool::SFTP_LIST, &file, "ask"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut invocation = request(&format!("profile-{index}"), CapabilityCaller::Mcp, "");
            let id = invocation.request_id.clone();
            invocation.generation = generation.clone();
            invocation.tool = name.into();
            invocation.arguments = args.clone();
            invocation.scope = CapabilityScope::explicit(vec!["s".into()], Some("s".into()));
            let (reply, mut rx) = tokio::sync::oneshot::channel();
            invocation.reply = reply;
            let granted = app.authorize_capability_request(invocation, cx);
            let approvals = app.mcp.capabilities.pending_approval_requests();
            let actual = if granted.is_some() {
                "allow".into()
            } else if let Some(approval) = approvals.iter().find(|p| p.request_id == id) {
                if approval.allow_session {
                    "ask".to_string()
                } else {
                    "once".into()
                }
            } else {
                rx.try_recv().unwrap().unwrap_err().code
            };
            assert_eq!(actual, expected, "case {index} {name}");
        }
    });
}
#[gpui::test]
fn embedded_agent_command_policy_follows_the_turn_and_only_authorizes_terminal_commands(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::mcp::AgentToolPolicy;
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::ai::external_agents::ExternalAgentProfile;
    use nyaterm_core::{AgentCommandExecutionMode as Mode, AiAgentKind, AiSettings};

    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-agent-command-policy");
    let app = app_with_visible_ssh_session(cx, dir.path(), "s");
    cx.update_entity(&app, |app, cx| {
        let kind = AiAgentKind::Acp("codex-test".into());
        let mut profile = ExternalAgentProfile::new("codex-test".into(), "codex");
        profile.enabled = true;
        let mut settings = AiSettings {
            agent_command_execution_mode: Mode::Auto,
            external_agents: Some(vec![profile]),
            ..Default::default()
        };
        let turn = |settings: &AiSettings| {
            let credential = app
                .create_ephemeral_mcp_credential(
                    vec!["s".into()],
                    Some("s".into()),
                    settings.external_agent_permission_mode.clone(),
                    AgentToolPolicy::for_agent(settings, &kind),
                )
                .unwrap();
            let generation = credential
                .environment()
                .remove("NYATERM_MCP_GENERATION")
                .unwrap();
            (credential, generation)
        };
        let (_default, default) = turn(&settings);
        settings.external_agents.as_mut().unwrap()[0].terminal_command_policy = Some(Mode::Auto);
        let (_auto, auto) = turn(&settings);
        settings.external_agents.as_mut().unwrap()[0].terminal_command_policy = Some(Mode::Smart);
        let (_smart, smart) = turn(&settings);
        settings.external_agents.as_mut().unwrap()[0].terminal_command_policy =
            Some(Mode::ConfirmEach);
        let (_confirm, confirm) = turn(&settings);
        let public = app.mcp.enable_public_for_test();
        // Stop at authorization. No terminal command or SFTP operation is dispatched.
        for (index, (generation, name, command, expected)) in [
            (&default, tool::TERMINAL_START, "pwd", None),
            (
                &auto,
                tool::TERMINAL_START,
                "sudo reboot",
                Some(AiPermissionMode::FullAccess),
            ),
            (
                &auto,
                tool::TERMINAL_EXECUTE,
                "custom-tool",
                Some(AiPermissionMode::FullAccess),
            ),
            (
                &smart,
                tool::TERMINAL_START,
                "pwd",
                Some(AiPermissionMode::Auto),
            ),
            (&smart, tool::TERMINAL_EXECUTE, "custom-tool", None),
            (&smart, tool::TERMINAL_START, "sudo reboot", None),
            (&confirm, tool::TERMINAL_EXECUTE, "pwd", None),
            (&auto, tool::SFTP_WRITE_TEXT, "", None),
            (&public, tool::TERMINAL_START, "pwd", None),
        ]
        .into_iter()
        .enumerate()
        {
            let mut invocation = request(&format!("turn-{index}"), CapabilityCaller::Mcp, command);
            let id = invocation.request_id.clone();
            invocation.generation = generation.clone();
            invocation.tool = name.into();
            if name == tool::TERMINAL_START {
                invocation.arguments["backend"] = json!("ssh_exec");
            } else if name == tool::SFTP_WRITE_TEXT {
                invocation.arguments = json!({"sessionId":"s","path":"fixture","content":"test"});
            }
            let granted = app.authorize_capability_request(invocation, cx);
            assert_eq!(
                granted.map(|auth| auth.request.permission_mode),
                expected,
                "case {index}"
            );
            if expected.is_none() {
                let approvals = app.mcp.capabilities.pending_approval_requests();
                let approval = approvals
                    .iter()
                    .find(|approval| approval.request_id == id)
                    .expect("must prompt");
                assert_eq!(
                    approval.allow_session,
                    name == tool::SFTP_WRITE_TEXT || *generation == public,
                    "case {index}"
                );
            }
        }
    });
}

#[gpui::test]
fn descriptor_copy_risk_tracks_the_executor_and_rechecks_execution_mode(
    cx: &mut gpui::TestAppContext,
) {
    use crate::features::test_support::{
        app_with_visible_local_session, app_with_visible_ssh_session,
    };
    use crate::test_support::TestConfigDir;
    use nyaterm_core::ai::RiskLevel;
    use nyaterm_core::models::connection::AiExecutionProfile;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-descriptor-copy-executor");
    let local = app_with_visible_local_session(cx, directory.path(), "local");
    let remote_directory = TestConfigDir::new("nyaterm-descriptor-copy-ssh");
    let remote = app_with_visible_ssh_session(cx, remote_directory.path(), "ssh");
    for (app, id, known_background_shell) in [(local, "local", true), (remote, "ssh", false)] {
        cx.update_entity(&app, |app, _| {
            let mut invocation = request(
                "native:fixture",
                CapabilityCaller::Native {
                    run_id: "fixture".into(),
                    ai_session_id: app.ai.chat_session_id().into(),
                    model_risk: None,
                },
                "git 2>&1 status",
            );
            invocation.arguments["sessionId"] = json!(id);
            invocation.resolved_session_id = Some(id.into());
            // Even an explicit configured profile does not identify an SSH login
            // shell or the current (possibly nested) shell in an interactive PTY.
            app.session.metadata_mut(id).unwrap().ai_execution_profile = AiExecutionProfile::Posix;
            for background in [true, false, true] {
                let mut settings = app.ai.settings_config_cloned();
                settings.agent_background_execution_enabled = background;
                app.ai.replace_settings_config(settings, true);
                let risk = app.assess_capability_request_risk(&invocation).unwrap();
                assert_eq!(risk.auto_executable, background && known_background_shell);
                if risk.auto_executable {
                    assert_eq!(risk.level, RiskLevel::Low);
                }
            }
            invocation.tool = tool::TERMINAL_START.into();
            assert!(
                !app.assess_capability_request_risk(&invocation)
                    .unwrap()
                    .auto_executable
            );
            invocation.tool = tool::TERMINAL_EXECUTE.into();
            invocation.resolved_session_id = None;
            assert!(
                !app.assess_capability_request_risk(&invocation)
                    .unwrap()
                    .auto_executable
            );
        });
    }
}

#[gpui::test]
fn approval_rechecks_live_scope_and_execution_disabled_before_dispatch(
    cx: &mut gpui::TestAppContext,
) {
    use super::CapabilityApprovalOutcome;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::ai::harness::AgentToolRegistry;
    use nyaterm_core::{AgentCommandExecutionMode, AiExecutionProfile};
    cx.executor().allow_parking();
    let directory = TestConfigDir::new("nyaterm-capability-approval-revalidation");
    let app = app_with_visible_local_session(cx, directory.path(), "s");
    let mut receiver = cx.update_entity(&app,|app,cx| {
        let mut settings = app.ai.settings_config_cloned();
        settings.agent_command_execution_mode = AgentCommandExecutionMode::ConfirmEach;
        app.ai.replace_settings_config(settings,true);
        app.ai.begin_native_run(serde_json::from_value(json!({"action":"generate_command","mode":"agent","userInput":"inspect","targets":[{"terminalSessionId":"s","label":"fixture","sessionType":"local"}]})).unwrap());
        let call = AgentToolRegistry::parse(&[],r#"{"action":"terminal_execute","arguments":{"sessionId":"s","command":"echo private-command"}}"#).unwrap();
        let call_id = call.id.clone();
        let (run_id,scope,cancellation) = app.ai.begin_native_call(call).unwrap();
        let (reply,receiver) = tokio::sync::oneshot::channel();
        let request_id = format!("native:{run_id}:{call_id}");
        let mut invocation = request(&format!("native:{run_id}"),CapabilityCaller::Native{run_id,ai_session_id:app.ai.chat_session_id().into(),model_risk:None},"echo private-command");
        invocation.request_id = request_id.clone();
        invocation.scope = scope;
        invocation.cancellation = cancellation;
        invocation.reply = reply;
        app.dispatch_capability_request(invocation,cx);
        let approvals = app.mcp.capabilities.pending_approval_requests();
        assert_eq!(approvals.len(),1);
        assert!(!approvals[0].allow_session);
        let CapabilityApprovalOutcome::Dispatch(approved) = app.mcp.capabilities.decide_approval(&request_id,nyaterm_core::capabilities::AgentApprovalDecision::AllowOnce).unwrap() else { panic!("approved invocation"); };
        app.session.metadata_mut("s").unwrap().ai_execution_profile = AiExecutionProfile::Disabled;
        app.dispatch_capability_request(approved,cx);
        assert!(app.ai.agent_loop_snapshot().is_none());
        receiver
    });
    assert_eq!(
        receiver.try_recv().unwrap().unwrap_err().code,
        "permission_denied"
    );
    let mut receiver = cx.update_entity(&app, |app, cx| {
        let native = app.ai.native_run_view().unwrap();
        let (reply, receiver) = tokio::sync::oneshot::channel();
        let mut invocation = request(
            &format!("native:{}", native.run_id),
            CapabilityCaller::Native {
                run_id: native.run_id,
                ai_session_id: app.ai.chat_session_id().into(),
                model_risk: None,
            },
            "echo private-command",
        );
        invocation.scope = CapabilityScope::explicit(["outside".into()], Some("outside".into()));
        invocation.approved = true;
        invocation.reply = reply;
        app.dispatch_capability_request(invocation, cx);
        receiver
    });
    assert_eq!(
        receiver.try_recv().unwrap().unwrap_err().code,
        "scope_denied"
    );
    let (credential, mut receiver) = cx.update_entity(&app, |app, cx| {
        let credential = app
            .create_ephemeral_mcp_credential(
                vec!["s".into()],
                Some("s".into()),
                AiPermissionMode::FullAccess,
                super::terminal_execution::TerminalExecutionPolicy {
                    background: false,
                    max_lines: 10,
                },
            )
            .unwrap();
        let generation = credential
            .environment()
            .remove("NYATERM_MCP_GENERATION")
            .unwrap();
        let (reply, receiver) = tokio::sync::oneshot::channel();
        let mut invocation = request("external", CapabilityCaller::Mcp, "echo private-command");
        invocation.generation = generation;
        invocation.permission_mode = AiPermissionMode::FullAccess;
        invocation.scope = CapabilityScope::explicit(["s".into()], Some("s".into()));
        invocation.reply = reply;
        app.dispatch_capability_request(invocation, cx);
        (credential, receiver)
    });
    assert_eq!(
        receiver.try_recv().unwrap().unwrap_err().code,
        "permission_denied"
    );
    drop(credential);
    let cleanup = cx.update_entity(&app, |app, cx| app.shutdown_blocking_jobs(cx));
    cx.foreground_executor().block_test(cleanup);
    cx.run_until_parked();
}

#[test]
fn inline_image_exceeding_text_limit_stays_in_one_response() {
    let mut state = CapabilityRuntimeState::default();
    let value =
        json!({"mimeType":"image/png","data":"AAAA".repeat(MAX_INLINE_OUTPUT_BYTES / 4 + 1)});
    let result = state
        .protect_output("mcp", tool::SFTP_READ_IMAGE, value.clone())
        .unwrap();
    assert_eq!(result, value);
    assert!(state.outputs.is_empty());
}

#[test]
fn runtime_pages_utf8_output_per_owner_and_revokes_only_expired_credentials() {
    let mut state = CapabilityRuntimeState::default();
    let value = json!({"output":"猫".repeat(MAX_INLINE_OUTPUT_BYTES),"exitCode":null,"durationMs":1,"timedOut":false,"sourceTruncated":false});
    let protected = state
        .protect_output("native:run", tool::TERMINAL_EXECUTE, value.clone())
        .unwrap();
    assert_eq!(protected["truncated"], true);
    let output_id = protected["outputId"].as_str().unwrap().to_string();
    let args = || OutputReadArgs {
        output_id: output_id.clone(),
        offset: 0,
        max_bytes: Some(7),
    };
    let chunk = state.read_output("native:run", args()).unwrap();
    assert!(chunk["data"].as_str().unwrap().len() <= 7);
    assert_eq!(
        state.read_output("other-owner", args()).unwrap_err().code,
        "output_not_found"
    );
    state.owners.insert(
        "native:run".into(),
        (
            CapabilityCaller::Native {
                run_id: "run".into(),
                ai_session_id: "chat".into(),
                model_risk: None,
            },
            String::new(),
        ),
    );
    state
        .owners
        .insert("mcp".into(), (CapabilityCaller::Mcp, "expired".into()));
    state
        .protect_output("mcp", tool::TERMINAL_EXECUTE, value)
        .unwrap();
    let active = request("mcp", CapabilityCaller::Mcp, "pwd");
    let cancellation = active.cancellation.clone();
    state.active_requests.insert(
        active.request_id.clone(),
        ("mcp".into(), cancellation.clone()),
    );
    state.revoke_generation("expired");
    assert!(cancellation.is_cancelled());
    assert!(!state.outputs.contains_key("mcp"));
    assert!(state.read_output("native:run", args()).is_ok());
    state.connection_disconnected("native:run");
    assert_eq!(
        state.read_output("native:run", args()).unwrap_err().code,
        "output_not_found"
    );
    assert!(
        state
            .protect_output("owner", tool::TERMINAL_EXECUTE, json!({"output":"invalid"}))
            .is_err()
    );
}

#[test]
fn native_grants_bind_run_target_tool_and_identical_arguments_while_mcp_retains_tool_granularity() {
    let caller = CapabilityCaller::Native {
        run_id: "run".into(),
        ai_session_id: "chat".into(),
        model_risk: None,
    };
    let first = request("native:run", caller.clone(), "pwd");
    let mut changed = request("native:run", caller.clone(), "ls");
    assert_ne!(mcp_grant_key(&first), mcp_grant_key(&changed));
    changed.arguments = first.arguments.clone();
    assert_eq!(mcp_grant_key(&first), mcp_grant_key(&changed));
    changed.arguments["sessionId"] = json!("other");
    assert_ne!(mcp_grant_key(&first), mcp_grant_key(&changed));
    assert_ne!(
        mcp_grant_key(&first),
        mcp_grant_key(&request("native:other-run", caller, "pwd"))
    );
    assert_eq!(
        mcp_grant_key(&request("mcp", CapabilityCaller::Mcp, "pwd")),
        mcp_grant_key(&request("mcp", CapabilityCaller::Mcp, "ls"))
    );
}

#[gpui::test]
fn docker_relay_mcp_sudo_needs_single_approval_and_honors_denial(cx: &mut gpui::TestAppContext) {
    use crate::features::mcp::McpApprovalDecision;
    use crate::features::test_support::app_with_visible_ssh_session;
    use crate::test_support::TestConfigDir;
    cx.executor().allow_parking();
    let dir = TestConfigDir::new("nyaterm-sudo-mcp");
    let app = app_with_visible_ssh_session(cx, dir.path(), "s");
    cx.update_entity(&app, |app, cx| {
        let generation = app.mcp.enable_public_for_test();
        for name in [tool::TERMINAL_START, tool::TERMINAL_EXECUTE] {
            let mut invocation =
                request(name, CapabilityCaller::Mcp, "sudo docker pull hello-world");
            invocation.generation = generation.clone();
            invocation.permission_mode = AiPermissionMode::FullAccess;
            invocation.tool = name.into();
            if name == tool::TERMINAL_START {
                invocation.arguments["backend"] = json!("ssh_exec");
            }
            let id = invocation.request_id.clone();
            let (tx, mut rx) = tokio::sync::oneshot::channel();
            invocation.reply = tx;
            assert!(app.authorize_capability_request(invocation, cx).is_none());
            let view = app
                .mcp
                .capabilities
                .external_approval_view(&id)
                .expect("one-time prompt");
            assert!(!view.approval.allow_session);
            assert_eq!(view.approval.risk_level, "critical");
            assert!(
                view.approval
                    .parameter_summary
                    .contains(nyaterm_core::docker_command::SUDO_NOTICE)
            );
            app.respond_to_mcp_approval(&id, McpApprovalDecision::Deny, cx);
            assert_eq!(rx.try_recv().unwrap().unwrap_err().code, "approval_denied");
            assert!(app.mcp.capabilities.external_approval_view(&id).is_none());
        }
    });
}
