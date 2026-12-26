//! One wakeup per lifecycle batch. Never borrow a workspace from a Win32 callback.
use super::DesktopController;
use crate::features::system_shutdown::SessionActivityChanged;
use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, Context, Task};
use nyaterm_core::WorkspaceId;
use std::collections::HashSet;

pub(super) struct SystemShutdown {
    sender: mpsc::UnboundedSender<SessionActivityChanged>,
    active: HashSet<WorkspaceId>,
    ending: bool,
}

impl SystemShutdown {
    pub(super) fn new(cx: &mut Context<DesktopController>) -> Self {
        let (sender, mut receiver) = mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(SessionActivityChanged(id, pending)) = receiver.next().await {
                let mut dirty = HashSet::from([id]);
                let mut pending_flags = vec![pending];
                while let Ok(SessionActivityChanged(id, pending)) = receiver.try_recv() {
                    dirty.insert(id);
                    pending_flags.push(pending);
                }
                if this
                    .update(cx, |controller, cx| {
                        // A transfer invalidates both owners. Publish only after both
                        // catalogs are settled, using the current owner for each ID.
                        for id in dirty {
                            let active = controller
                                .windows
                                .get(&id)
                                .and_then(|entry| entry.shell.upgrade())
                                .and_then(|shell| shell.read(cx).app.clone())
                                .is_some_and(|app| app.read(cx).has_active_system_sessions());
                            controller.system_shutdown.update(id, active);
                        }
                        controller
                            .system_shutdown
                            .publish(controller.process_quitting, cx);
                        for pending in pending_flags {
                            pending.store(false, std::sync::atomic::Ordering::Release);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            sender,
            active: HashSet::new(),
            ending: false,
        }
    }

    fn update(&mut self, id: WorkspaceId, active: bool) {
        if active {
            self.active.insert(id);
        } else {
            self.active.remove(&id);
        }
    }

    pub(super) fn publish(&self, quitting: bool, cx: &App) {
        crate::platform::windows::set_system_shutdown_blocked(cx, self.blocked(quitting));
    }

    fn blocked(&self, quitting: bool) -> bool {
        !quitting && !self.ending && !self.active.is_empty()
    }

    pub(super) fn forget(&mut self, id: WorkspaceId, quitting: bool, cx: &App) {
        self.active.remove(&id);
        self.publish(quitting, cx);
    }
}

impl DesktopController {
    pub(in crate::app_shell) fn session_activity_sender(
        &self,
    ) -> mpsc::UnboundedSender<SessionActivityChanged> {
        self.system_shutdown.sender.clone()
    }

    pub(in crate::app_shell) fn forget_session_activity(&mut self, id: WorkspaceId, cx: &App) {
        self.system_shutdown.forget(id, self.process_quitting, cx);
    }

    pub(crate) fn prepare_system_shutdown(&mut self, cx: &mut Context<Self>) -> Vec<Task<()>> {
        // WM_ENDSESSION(TRUE) is irrevocable, even during update installation,
        // a pending workspace close, or an ordinary quit that could be cancelled.
        if std::mem::replace(&mut self.system_shutdown.ending, true) {
            return Vec::new();
        }
        self.process_quitting = true;
        self.hide_for_process_quit(cx);
        self.system_shutdown.publish(true, cx);
        self.idle_lock.suspend();
        self.auto_sync.operations.pause_and_cancel();
        let mut tasks = Vec::new();
        for entry in self.windows.values() {
            if let Some(app) = entry
                .shell
                .upgrade()
                .and_then(|shell| shell.read(cx).app.clone())
            {
                app.update(cx, |app, cx| {
                    app.disconnect_for_system_shutdown(&mut tasks, cx)
                });
            }
        }
        tasks
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::SystemShutdown;
    use futures::channel::mpsc;
    use nyaterm_core::WorkspaceId;
    use std::collections::HashSet;

    fn controller_state() -> SystemShutdown {
        let (sender, _receiver) = mpsc::unbounded();
        SystemShutdown {
            sender,
            active: HashSet::new(),
            ending: false,
        }
    }

    #[test]
    fn workspace_activity_controls_the_process_level_block() {
        let mut state = controller_state();
        let workspace = WorkspaceId::legacy();
        assert!(!state.blocked(false));
        state.update(workspace, true);
        assert!(state.blocked(false));
        state.update(workspace, false);
        assert!(!state.blocked(false));
    }

    #[test]
    fn confirmed_shutdown_always_clears_the_block() {
        let mut state = controller_state();
        state.update(WorkspaceId::legacy(), true);
        assert!(state.blocked(false));
        state.ending = true;
        assert!(!state.blocked(false));
        assert!(!state.blocked(true));
    }
}
