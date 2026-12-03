//! Bounded commands with a latest-state presentation suffix at both IPC hops.
use crate::protocol::{BrowserCommand, PhysicalRect};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};

const LIMIT: usize = 64;

pub(crate) enum CommandBatch {
    Ordered(BrowserCommand),
    Presentation {
        bounds: Option<PhysicalRect>,
        visible: Option<bool>,
    },
}

impl From<BrowserCommand> for CommandBatch {
    fn from(command: BrowserCommand) -> Self {
        match command {
            BrowserCommand::SetBounds { rect } => Self::Presentation {
                bounds: Some(rect),
                visible: None,
            },
            BrowserCommand::SetVisible { visible } => Self::Presentation {
                bounds: None,
                visible: Some(visible),
            },
            command => Self::Ordered(command),
        }
    }
}

impl CommandBatch {
    pub(crate) fn into_commands(self) -> impl Iterator<Item = BrowserCommand> {
        let commands = match self {
            Self::Ordered(command) => [Some(command), None],
            Self::Presentation { bounds, visible } => {
                let bounds = bounds.map(|rect| BrowserCommand::SetBounds { rect });
                let visibility = visible.map(|visible| BrowserCommand::SetVisible { visible });
                // Hide before moving an obscured child; place before showing it.
                if visible == Some(false) {
                    [visibility, bounds]
                } else {
                    [bounds, visibility]
                }
            }
        };
        commands.into_iter().flatten()
    }
}

#[derive(Default)]
pub(crate) struct CommandQueue(VecDeque<CommandBatch>);

impl CommandQueue {
    pub(crate) fn push(&mut self, batch: CommandBatch) -> Result<(), ()> {
        if let CommandBatch::Presentation { bounds, visible } = &batch
            && let Some(CommandBatch::Presentation {
                bounds: last_bounds,
                visible: last_visible,
            }) = self.0.back_mut()
        {
            if bounds.is_some() {
                *last_bounds = *bounds;
            }
            if visible.is_some() {
                *last_visible = *visible;
            }
            return Ok(());
        }
        if self.0.len() >= LIMIT {
            return Err(());
        }
        self.0.push_back(batch);
        Ok(())
    }

    pub(crate) fn pop(&mut self) -> Option<CommandBatch> {
        self.0.pop_front()
    }
}

#[derive(Default)]
pub(crate) struct CommandMailbox {
    state: Mutex<(CommandQueue, bool)>,
    wake: Condvar,
}

impl CommandMailbox {
    pub(crate) fn send(&self, batch: CommandBatch) -> Result<(), ()> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.1 {
            return Err(());
        }
        state.0.push(batch)?;
        self.wake.notify_one();
        Ok(())
    }

    pub(crate) fn recv(&self) -> Option<CommandBatch> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(batch) = state.0.pop() {
                return Some(batch);
            }
            if state.1 {
                return None;
            }
            state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(crate) fn close(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use crate::commands::{CommandBatch, CommandMailbox, CommandQueue};
    use crate::protocol::{BrowserCommand, PhysicalRect};

    #[test]
    fn stalled_writer_keeps_latest_geometry_across_alternating_visibility_commands() {
        let mailbox = CommandMailbox::default();
        for x in 0..10_000 {
            mailbox
                .send(
                    BrowserCommand::SetBounds {
                        rect: PhysicalRect::new(x, 0, 800, 600),
                    }
                    .into(),
                )
                .unwrap();
            mailbox
                .send(BrowserCommand::SetVisible { visible: true }.into())
                .unwrap();
        }
        mailbox.close();
        assert_eq!(
            mailbox.recv().unwrap().into_commands().collect::<Vec<_>>(),
            vec![
                BrowserCommand::SetBounds {
                    rect: PhysicalRect::new(9_999, 0, 800, 600)
                },
                BrowserCommand::SetVisible { visible: true },
            ]
        );
        assert!(mailbox.recv().is_none());
    }

    #[test]
    fn navigation_is_a_barrier_and_hiding_precedes_the_final_geometry() {
        let mut queue = CommandQueue::default();
        let first = BrowserCommand::SetBounds {
            rect: PhysicalRect::new(1, 0, 800, 600),
        };
        let last = BrowserCommand::SetBounds {
            rect: PhysicalRect::new(2, 0, 800, 600),
        };
        let navigate = BrowserCommand::Navigate {
            url: "https://example.invalid/".into(),
        };
        for command in [
            first.clone(),
            navigate.clone(),
            last.clone(),
            BrowserCommand::SetVisible { visible: false },
        ] {
            queue.push(command.into()).unwrap();
        }
        let mut result = Vec::new();
        while let Some(batch) = queue.pop() {
            result.extend(batch.into_commands());
        }
        assert_eq!(
            result,
            vec![
                first,
                navigate,
                BrowserCommand::SetVisible { visible: false },
                last
            ]
        );
    }

    #[test]
    fn ordered_commands_stay_bounded_and_closed_writer_rejects_new_work() {
        let mailbox = CommandMailbox::default();
        for _ in 0..64 {
            mailbox
                .send(CommandBatch::Ordered(BrowserCommand::Reload))
                .unwrap();
        }
        assert!(mailbox.send(BrowserCommand::Reload.into()).is_err());
        mailbox.close();
        assert!(
            mailbox
                .send(BrowserCommand::SetVisible { visible: false }.into())
                .is_err()
        );
        for _ in 0..64 {
            assert!(mailbox.recv().is_some());
        }
        assert!(mailbox.recv().is_none());
    }
}
