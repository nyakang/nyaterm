//! Read-only adapter handshake. Prints observations, never credentials or protocol payloads.
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use nyaterm_agent_client::acp::{AgentEvent, AgentOperation, run};
use nyaterm_core::ai::external_agents::ExternalAgentProfile;

fn answer_fixture(questions: &nyaterm_agent_client::acp::questions::AgentQuestions) {
    let [choice, custom] = questions.questions() else {
        return;
    };
    let answered = questions.submit(&[
        (choice.name.clone(), "Selected".into()),
        (custom.name.clone(), "Fixture text".into()),
    ]);
    println!("questions_answered={answered}");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let strategy = args.get(1).ok_or(
        "usage: acp_probe <codex|claude|gemini|antigravity|opencode|custom_acp> <adapter>",
    )?;
    let mut profile = ExternalAgentProfile::new("probe".into(), strategy);
    profile.executable = args.get(2).ok_or("adapter path is required")?.clone();
    let check_models = args.get(5).is_some_and(|s| s == "--model-controls");
    let operation = if let Some(config) = args.get(3) {
        // A fixture config is explicit. Never dump its contents or peer messages.
        profile = serde_json::from_str(&std::fs::read_to_string(config)?)?;
        if check_models {
            let catalog =
                nyaterm_agent_client::acp::codex_models(&profile, &AtomicBool::new(false))?;
            let model = catalog
                .model("gpt-6.2-astra")
                .ok_or("missing fixture model")?;
            assert!(model.efforts.iter().any(|e| e == "high"));
            assert!(model.efforts.iter().any(|e| e == "xhigh"));
            println!("catalog=true");
        }
        AgentOperation::Prompt {
            history: Vec::new(),
            attachments: Vec::new(),
            text: "Call the acceptance_ping MCP tool once, then reply OK.".into(),
            model: check_models.then(|| "gpt-6.2-astra".into()),
            effort: check_models.then(|| "high".into()),
            binding: None,
            legacy_session_id: None,
        }
    } else {
        AgentOperation::Inspect
    };
    let helper = args.get(4).map(std::path::Path::new);
    let prompt = matches!(operation, AgentOperation::Prompt { .. });
    let test_questions = args.iter().any(|arg| arg == "--questions");
    let mut pending = None;
    let first = run(
        &profile,
        operation,
        helper,
        std::collections::HashMap::from([("ACCEPTANCE_REQUEST_ID".into(), "first".into())]),
        &AtomicBool::new(false),
        Duration::from_secs(50),
        &mut |event| {
            match event {
                AgentEvent::Capabilities {
                    auth_methods,
                    logout,
                } => println!(
                    "handshake=true auth_methods={} logout={logout}",
                    auth_methods.len()
                ),
                AgentEvent::Authentication { authenticated } => {
                    println!("authenticated={authenticated:?}")
                }
                AgentEvent::Questions(questions) if test_questions => {
                    if questions.asynchronous() {
                        pending = Some(questions);
                    } else {
                        answer_fixture(&questions);
                    }
                }
                AgentEvent::Session(_) => println!("session=true"),
                AgentEvent::Models(models) => println!("models={}", models.len()),
                AgentEvent::Tool { status, .. } => {
                    println!("tool_status={status}");
                    if let Some(questions) = pending.take() {
                        println!("tool_during_question={}", questions.is_pending());
                        answer_fixture(&questions);
                    }
                }
                _ => {}
            }
            Ok(())
        },
        &mut || {},
    )?;
    if prompt {
        let second = run(
            &profile,
            AgentOperation::Prompt {
                history: Vec::new(),
                attachments: Vec::new(),
                text: "NYATERM_ACCEPTANCE_SECOND: Call acceptance_ping again, then reply OK."
                    .into(),
                model: check_models.then(|| "gpt-6.2-astra".into()),
                effort: check_models.then(|| "xhigh".into()),
                binding: first.binding.map(Box::new),
                legacy_session_id: None,
            },
            helper,
            std::collections::HashMap::from([("ACCEPTANCE_REQUEST_ID".into(), "second".into())]),
            &AtomicBool::new(false),
            Duration::from_secs(30),
            &mut |event| {
                if test_questions && let AgentEvent::Questions(questions) = event {
                    pending = Some(questions);
                }
                Ok(())
            },
            &mut || {},
        )?;
        println!("resumed={}", second.binding.is_some());
        if let Some(expired) = pending {
            println!(
                "late_answer_rejected={}",
                !expired.is_pending() && !expired.skip()
            );
        }
    }
    Ok(())
}
