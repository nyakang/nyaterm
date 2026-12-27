#![cfg(feature = "test-support")]

use nyaterm_agent_client::acp::{AgentError, AgentEvent, AgentOperation, AgentRunResult, run};
use nyaterm_core::ai::external_agents::{ExternalAgentProfile, ExternalSessionBinding};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn profile(scenario: &str, directory: &Path) -> ExternalAgentProfile {
    let mut profile = ExternalAgentProfile::new("fixture".into(), "custom_acp");
    profile.enabled = true;
    profile.executable = env!("CARGO_BIN_EXE_nyaterm-acp-test-agent").into();
    profile.args = vec!["fixture argument with spaces".into(), scenario.into()];
    profile.working_directory = Some(directory.to_string_lossy().into_owned());
    profile.default_model = Some("fixture".into());
    profile
}
fn prompt(binding: Option<ExternalSessionBinding>) -> AgentOperation {
    AgentOperation::Prompt {
        history: Vec::new(),
        attachments: Vec::new(),
        text: "fixture".into(),
        model: None,
        effort: None,
        binding: binding.map(Box::new),
        legacy_session_id: None,
    }
}
fn execute(
    profile: &ExternalAgentProfile,
    operation: AgentOperation,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(AgentEvent) -> Result<(), String>,
) -> Result<AgentRunResult, AgentError> {
    run(
        profile,
        operation,
        Some(Path::new(&profile.executable)),
        HashMap::from([("REQUEST_TOKEN".into(), "fresh".into())]),
        cancel,
        Duration::from_secs(5),
        sink,
        &mut || {},
    )
}

#[test]
fn antigravity_preset_launches_acp_for_inspection_authentication_and_prompt() {
    let directory = tempfile::tempdir().unwrap();
    let mut profile = ExternalAgentProfile::new("antigravity-fixture".into(), "antigravity");
    profile.enabled = true;
    profile.executable = env!("CARGO_BIN_EXE_nyaterm-acp-test-agent").into();
    profile.working_directory = Some(directory.path().to_string_lossy().into_owned());
    let cancel = AtomicBool::new(false);
    let mut auth_methods = Vec::new();
    execute(&profile, AgentOperation::Inspect, &cancel, &mut |event| {
        if let AgentEvent::Capabilities {
            auth_methods: methods,
            ..
        } = event
        {
            auth_methods = methods;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(auth_methods.len(), 1);
    assert_eq!(auth_methods[0].0, "login");
    execute(
        &profile,
        AgentOperation::Authenticate {
            method: auth_methods[0].0.clone(),
        },
        &cancel,
        &mut |_| Ok(()),
    )
    .unwrap();
    let result = execute(&profile, prompt(None), &cancel, &mut |_| Ok(())).unwrap();
    assert_eq!(result.text, "fresh");
    assert!(result.binding.is_some());
}

#[test]
fn handshake_optional_auth_models_and_fresh_process_resume() {
    let directory = tempfile::tempdir().unwrap();
    for scenario in ["modern-model", "legacy-model"] {
        let profile = profile(scenario, directory.path());
        let cancel = AtomicBool::new(false);
        let mut capabilities = false;
        execute(&profile, AgentOperation::Inspect, &cancel, &mut |event| {
            if let AgentEvent::Capabilities {
                auth_methods,
                logout,
            } = event
            {
                assert_eq!(auth_methods.len(), 1);
                assert!(!logout);
                capabilities = true;
            }
            Ok(())
        })
        .unwrap();
        assert!(capabilities);
        execute(
            &profile,
            AgentOperation::Authenticate {
                method: "login".into(),
            },
            &cancel,
            &mut |_| Ok(()),
        )
        .unwrap();
        let first = execute(&profile, prompt(None), &cancel, &mut |_| Ok(())).unwrap();
        assert_eq!(first.text, "fresh");
        let second = run(
            &profile,
            prompt(first.binding),
            Some(Path::new(&profile.executable)),
            HashMap::from([("REQUEST_TOKEN".into(), "second-request".into())]),
            &cancel,
            Duration::from_secs(5),
            &mut |_| Ok(()),
            &mut || {},
        )
        .unwrap();
        assert_eq!(second.text, "second-request");
    }
}

#[test]
fn permissions_do_not_block_other_requests_or_streaming() {
    let directory = tempfile::tempdir().unwrap();
    let profile = profile("permissions", directory.path());
    let mut pending = Vec::new();
    let mut streaming = false;
    let result = execute(
        &profile,
        prompt(None),
        &AtomicBool::new(false),
        &mut |event| {
            match event {
                AgentEvent::Permission(request) => pending.push(request),
                AgentEvent::Delta { text, .. } if text == "waiting;" => streaming = true,
                _ => {}
            }
            if pending.len() == 2 && streaming {
                for request in &pending {
                    if request.is_pending() {
                        assert!(request.respond(true));
                        assert!(!request.respond(true));
                    }
                }
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(result.text, "waiting;done");
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().all(|request| !request.is_pending()));
}

#[test]
fn denial_foreign_sessions_and_allow_always_do_not_authorize_tools() {
    let directory = tempfile::tempdir().unwrap();
    for scenario in ["deny", "foreign", "no-once"] {
        let profile = profile(scenario, directory.path());
        let mut count = 0;
        let result = execute(
            &profile,
            prompt(None),
            &AtomicBool::new(false),
            &mut |event| {
                if let AgentEvent::Permission(request) = event {
                    count += 1;
                    assert_ne!(scenario, "foreign");
                    if scenario == "no-once" {
                        assert!(!request.view().allow_once);
                    }
                    request.respond(scenario == "no-once");
                }
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(count, if scenario == "foreign" { 0 } else { 1 });
        assert!(result.text.ends_with("done"));
    }
}

#[test]
fn cancel_revokes_pending_permissions_and_terminates_the_peer() {
    let directory = tempfile::tempdir().unwrap();
    let profile = profile("cancel", directory.path());
    let cancel = AtomicBool::new(false);
    let mut pending = None;
    let result = execute(&profile, prompt(None), &cancel, &mut |event| {
        if let AgentEvent::Permission(request) = event {
            pending = Some(request);
            cancel.store(true, Ordering::Release);
        }
        Ok(())
    });
    assert!(matches!(result, Err(AgentError::Cancelled)));
    let pending = pending.unwrap();
    assert!(!pending.is_pending());
    assert!(!pending.respond(true));
}

#[test]
fn protocol_crash_timeout_and_unsupported_resume_fail_without_new_sessions() {
    let directory = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        execute(
            &profile("bad-version", directory.path()),
            AgentOperation::Inspect,
            &cancel,
            &mut |_| Ok(())
        ),
        Err(AgentError::Protocol(_))
    ));
    assert!(
        execute(
            &profile("crash", directory.path()),
            prompt(None),
            &cancel,
            &mut |_| Ok(())
        )
        .is_err()
    );
    let profile = profile("no-resume", directory.path());
    let first = execute(&profile, prompt(None), &cancel, &mut |_| Ok(())).unwrap();
    assert!(matches!(
        execute(&profile, prompt(first.binding), &cancel, &mut |_| Ok(())),
        Err(AgentError::Resume)
    ));
    let mut timeout = profile;
    timeout.args[1] = "timeout".into();
    assert!(matches!(
        run(
            &timeout,
            AgentOperation::Inspect,
            None,
            HashMap::new(),
            &cancel,
            Duration::from_millis(30),
            &mut |_| Ok(()),
            &mut || {}
        ),
        Err(AgentError::Timeout)
    ));
}

#[test]
fn image_prompt_reaches_capable_agent_and_is_rejected_before_incapable_agent_turn() {
    use nyaterm_core::ai::attachments::prepared;
    let directory = tempfile::tempdir().unwrap();
    for capable in [true, false] {
        let operation = AgentOperation::Prompt {
            history: Vec::new(),
            text: "question".into(),
            model: None,
            effort: None,
            binding: None,
            legacy_session_id: None,
            attachments: vec![
                prepared(
                    "text".into(),
                    "log.txt".into(),
                    "text/plain",
                    b"text-fixture".to_vec(),
                ),
                prepared(
                    "image".into(),
                    "shot.png".into(),
                    "image/png",
                    b"image-fixture".to_vec(),
                ),
            ],
        };
        let result = execute(
            &profile(
                if capable { "images" } else { "no-images" },
                directory.path(),
            ),
            operation,
            &AtomicBool::new(false),
            &mut |_| Ok(()),
        );
        if capable {
            assert_eq!(result.unwrap().text, "fresh");
        } else {
            assert!(matches!(result, Err(AgentError::UnsupportedImage)));
        }
    }
}

#[test]
fn quiet_and_streaming_turns_can_finish_after_the_setup_deadline() {
    let directory = tempfile::tempdir().unwrap();
    for scenario in ["quiet-turn", "streaming-turn"] {
        let profile = profile(scenario, directory.path());
        let mut revoked = false;
        let result = run(
            &profile,
            prompt(None),
            Some(Path::new(&profile.executable)),
            HashMap::from([("REQUEST_TOKEN".into(), "fresh".into())]),
            &AtomicBool::new(false),
            Duration::from_secs(2),
            &mut |_| Ok(()),
            &mut || revoked = true,
        )
        .unwrap();
        assert!(result.text.ends_with("fresh"), "{scenario}");
        assert!(!revoked, "{scenario}");
    }
}

#[test]
fn approval_waits_outlive_setup_deadline_and_remain_cancellable() {
    let directory = tempfile::tempdir().unwrap();
    for cancel_turn in [false, true] {
        let profile = profile("deny", directory.path());
        let cancel = AtomicBool::new(false);
        let mut revoked = false;
        std::thread::scope(|scope| {
            let mut decision = None;
            let cancel = &cancel;
            let result = run(
                &profile,
                prompt(None),
                Some(Path::new(&profile.executable)),
                HashMap::from([("REQUEST_TOKEN".into(), "fresh".into())]),
                cancel,
                Duration::from_secs(2),
                &mut |event| {
                    if let AgentEvent::Permission(request) = event {
                        decision = Some(scope.spawn(move || {
                            std::thread::sleep(Duration::from_millis(2500));
                            assert!(request.is_pending());
                            if cancel_turn {
                                cancel.store(true, Ordering::Release);
                            } else {
                                assert!(request.respond(false));
                            }
                            request
                        }));
                    }
                    Ok(())
                },
                &mut || revoked = true,
            );
            if cancel_turn {
                assert!(matches!(result, Err(AgentError::Cancelled)));
                assert!(revoked);
            } else {
                assert_eq!(result.unwrap().text, "waiting;done");
                assert!(!revoked);
            }
            let request = decision.unwrap().join().unwrap();
            assert!(!request.is_pending());
            assert!(!request.respond(true));
        });
    }
}

#[test]
fn model_selection_still_times_out_after_session_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let profile = profile("model-timeout", directory.path());
    let mut session_seen = false;
    let mut revoked = false;
    let result = run(
        &profile,
        prompt(None),
        Some(Path::new(&profile.executable)),
        HashMap::from([("REQUEST_TOKEN".into(), "fresh".into())]),
        &AtomicBool::new(false),
        Duration::from_secs(2),
        &mut |event| {
            session_seen |= matches!(event, AgentEvent::Session(_));
            Ok(())
        },
        &mut || revoked = true,
    );
    assert!(matches!(result, Err(AgentError::Timeout)));
    assert!(session_seen);
    assert!(revoked);
}
