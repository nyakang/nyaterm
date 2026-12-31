//! Open this example on an idle device CLI. The panel always names both commands.
use nyaterm_plugin_api::{
    ActionInput, ActionResult, ErrorKind, Plugin, PluginError, Value, host,
    protocol::{
        Capability, Grant, HostRequest, PanelElement, PermissionResult, Scope, SessionHandle,
        TaskEvent, TerminalCursor, TerminalPattern, TerminalReadResult, TerminalReadStatus,
    },
};

const COMMANDS: [&[u8]; 2] = [b"show version\r", b"show interfaces\r"];

enum Phase {
    Approve,
    Observe,
    Send,
    Wait,
}

#[derive(Default)]
struct Inspector {
    session: Option<SessionHandle>,
    task: Option<(u64, Phase)>,
    cursor: Option<TerminalCursor>,
    command: usize,
    pages: usize,
    prompt: String,
    output: String,
}

fn error(message: &str) -> PluginError {
    PluginError {
        kind: ErrorKind::Failed,
        message: message.into(),
    }
}

impl Inspector {
    fn panel(&self, status: &str) {
        let instructions = "Use an idle device CLI. This sends show version, then show interfaces. Space advances --More-- pages.";
        let _ = host::submit(&HostRequest::ShowPanel {
            session: self.session.clone(),
            id: "inspection".into(),
            title: "Network inspector".into(),
            elements: vec![
                PanelElement::Text {
                    text: instructions.into(),
                },
                PanelElement::Input {
                    id: "prompt".into(),
                    label: "Exact prompt (for example switch#)".into(),
                    value: self.prompt.clone(),
                },
                PanelElement::Button {
                    action: "run".into(),
                    label: "Inspect".into(),
                },
                PanelElement::Button {
                    action: "stop".into(),
                    label: "Stop".into(),
                },
                PanelElement::Text {
                    text: status.into(),
                },
                PanelElement::Log {
                    text: self.output.clone(),
                },
            ],
        });
    }

    fn submit(&mut self, request: HostRequest, phase: Phase) -> Result<(), PluginError> {
        let id = host::submit(&request).map_err(|_| error("Host request rejected"))?;
        self.task = Some((id, phase));
        Ok(())
    }

    fn finish(&mut self, status: &str) {
        if let Some((task, _)) = self.task.take() {
            let _ = host::cancel(task);
            let _ = host::poll(task);
        }
        if let Some(cursor) = self.cursor.take() {
            let _ = host::submit(&HostRequest::TerminalCloseObserver {
                session: self.session.clone().unwrap(),
                observer_id: cursor.observer_id,
            });
        }
        self.panel(status);
    }

    fn advance(&mut self, phase: Phase, bytes: &[u8]) -> Result<(), PluginError> {
        let session = self.session.clone().unwrap();
        let invalid = || error("Unexpected response");
        let mut page = false;
        match phase {
            Phase::Approve => {
                let result: PermissionResult =
                    serde_json::from_slice(bytes).map_err(|_| invalid())?;
                if !result.denied.is_empty() {
                    return Err(error("Both terminal permissions are required"));
                }
                return self.submit(HostRequest::TerminalObserve { session }, Phase::Observe);
            }
            Phase::Observe => {
                self.cursor = Some(serde_json::from_slice(bytes).map_err(|_| invalid())?)
            }
            Phase::Send => {
                let prompt = self.prompt.replace('.', r"\.");
                return self.submit(
                    HostRequest::TerminalWait {
                        session,
                        cursor: self.cursor.clone().unwrap(),
                        pattern: TerminalPattern::Regex(format!(
                            r"(?m)(?:^{prompt}[ \t]*\z|--More--[ \t]*\z)"
                        )),
                        timeout_ms: 30_000,
                        max_bytes: 128 * 1024,
                    },
                    Phase::Wait,
                );
            }
            Phase::Wait => {
                let result: TerminalReadResult =
                    serde_json::from_slice(bytes).map_err(|_| invalid())?;
                if result.truncated || result.status != TerminalReadStatus::Matched {
                    return Err(error("Timeout or incomplete output. Inspection stopped."));
                }
                self.cursor = Some(result.cursor);
                if self.output.len() + result.text.len() > 192 * 1024 {
                    return Err(error("Panel output limit reached"));
                }
                self.output.push_str(&result.text);
                page = result
                    .matched
                    .as_deref()
                    .is_some_and(|s| s.trim() == "--More--");
                if page {
                    self.pages += 1;
                    if self.pages > 20 {
                        return Err(error("Page limit reached"));
                    }
                } else {
                    self.command += 1;
                    if self.command == COMMANDS.len() {
                        self.finish("Finished");
                        return Ok(());
                    }
                }
            }
        }
        let bytes = if page {
            b" ".to_vec()
        } else {
            COMMANDS[self.command].to_vec()
        };
        self.submit(HostRequest::TerminalWrite { session, bytes }, Phase::Send)
    }
}

impl Plugin for Inspector {
    fn invoke(&mut self, input: ActionInput) -> Result<ActionResult, PluginError> {
        let session: SessionHandle = input
            .text
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .and_then(|v| serde_json::from_value(v["session"].clone()).ok())
            .ok_or_else(|| error("Open from the device terminal menu"))?;
        if input.action == "stop" && self.session.as_ref() == Some(&session) {
            self.finish("Stopped");
        } else if self.task.is_some() {
            return Err(error("An inspection is in progress"));
        } else if input.action == "open" {
            *self = Self {
                session: Some(session),
                ..Self::default()
            };
            self.panel("Ready");
        } else if input.action == "run" && self.session.as_ref() == Some(&session) {
            let prompt = input
                .arguments
                .iter()
                .find_map(|arg| match &arg.value {
                    Value::Text(s) if arg.name == "prompt" => Some(s.trim()),
                    _ => None,
                })
                .unwrap_or("");
            if !(2..=80).contains(&prompt.len())
                || !prompt.ends_with(['#', '>'])
                || !prompt[..prompt.len() - 1]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            {
                return Err(error("Use a device name followed by # or >"));
            }
            self.prompt = prompt.into();
            self.pages = 0;
            self.command = 0;
            self.output.clear();
            let id = session.connection_id.unwrap_or(session.id);
            let grants = [Capability::TerminalRead, Capability::TerminalWrite]
                .into_iter()
                .map(|capability| Grant {
                    capability,
                    scope: Scope::Connection { id: id.clone() },
                })
                .collect();
            self.submit(HostRequest::RequestPermissions { grants }, Phase::Approve)?;
            self.panel("Inspecting…");
        } else {
            return Err(error("Open the device panel again"));
        }
        Ok(ActionResult::Text(String::new()))
    }

    fn task_ready(&mut self, id: u64) {
        let event = host::poll(id);
        if self.task.as_ref().map(|(task, _)| *task) != Some(id)
            || matches!(event, Ok(TaskEvent::Pending))
        {
            return;
        }
        let (_, phase) = self.task.take().unwrap();
        let Ok(TaskEvent::Completed { bytes, .. }) = event else {
            self.finish("Cancelled or unavailable");
            return;
        };
        if let Err(err) = self.advance(phase, &bytes) {
            self.finish(&err.message);
        }
    }
}

nyaterm_plugin_api::register_plugin!(Inspector);
