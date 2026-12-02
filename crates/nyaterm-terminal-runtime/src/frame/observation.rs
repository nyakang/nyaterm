use futures::channel::oneshot;
use nyaterm_core::terminal_macro::runner::TextMatcher;
use nyaterm_terminal::{ShellLifecycleEvent, observed_text::ObservedText};

#[derive(Clone)]
pub enum OutputCondition {
    Text(String),
    Command,
    /// A reply to an interactive prompt may complete the currently running command.
    RunningCommand,
}

impl std::fmt::Debug for OutputCondition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutputCondition(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputObservation {
    Matched,
    CommandFinished(Option<i32>),
    Lost,
}

pub struct OutputSubscription {
    pub ready: oneshot::Receiver<bool>,
    pub result: oneshot::Receiver<OutputObservation>,
}

pub(super) struct OutputWatch {
    text: Option<TextMatcher>,
    started: bool,
    sender: Option<oneshot::Sender<OutputObservation>>,
}

impl OutputWatch {
    pub(super) fn new(
        condition: OutputCondition,
        sender: oneshot::Sender<OutputObservation>,
        command_running: bool,
    ) -> Self {
        let started = matches!(condition, OutputCondition::RunningCommand) && command_running;
        Self {
            text: match condition {
                OutputCondition::Text(text) => Some(TextMatcher::new(&text)),
                OutputCondition::Command | OutputCondition::RunningCommand => None,
            },
            started,
            sender: Some(sender),
        }
    }
    pub(super) fn observe(
        &mut self,
        parser: &mut ObservedText,
        text: &str,
        events: &[ShellLifecycleEvent],
        lost: bool,
        mut output: impl FnMut(&str),
    ) {
        if self
            .sender
            .as_ref()
            .is_none_or(oneshot::Sender::is_canceled)
        {
            self.sender = None;
            parser.feed(text, output);
            return;
        }
        let mut outcome = None;
        if lost || events.contains(&ShellLifecycleEvent::Lost) {
            parser.feed(text, output);
            outcome = Some(OutputObservation::Lost);
        } else if let Some(matcher) = &mut self.text {
            parser.feed(text, |part| {
                output(part);
                if matcher.push(part.as_bytes()) {
                    outcome = Some(OutputObservation::Matched);
                }
            });
        } else {
            parser.feed(text, output);
            for event in events {
                match event {
                    ShellLifecycleEvent::Started => self.started = true,
                    ShellLifecycleEvent::Finished { exit_code } if self.started => {
                        outcome = Some(OutputObservation::CommandFinished(*exit_code));
                        break;
                    }
                    _ => {}
                }
            }
        }
        if let Some(result) = outcome
            && let Some(sender) = self.sender.take()
        {
            let _ = sender.send(result);
        }
    }
}
