use crate::features::NyaTermApp;
use nyaterm_automation_runtime::host::{AutomationError, ErrorKind};
use nyaterm_core::automation::{SessionHandle, stream::StreamEndReason};

pub(super) fn unavailable() -> AutomationError {
    AutomationError::new(ErrorKind::Host, "The script target is unavailable")
}

impl NyaTermApp {
    pub(in crate::features) fn script_owns_terminal(&self, session: &str) -> bool {
        self.commands.scripts.owners.contains_key(session)
    }

    pub(in crate::features) fn automation_owns_terminal(&self, session: &str) -> bool {
        self.script_owns_terminal(session) || self.plugin_observes_terminal(session)
    }

    pub(in crate::features) fn script_target_available(&self, session: &str) -> bool {
        use crate::models::SessionLaunchConfig;
        self.session.input_instance(session).is_some()
            && !self.security.screen_locked()
            && self.ensure_terminal_input_allowed(session).is_ok()
            && !self.xymodem_transfer_active(session)
            && !self.trzsz_transfer_active(session)
            && !self.terminal.macro_alternate_screen(session)
            && self.session.metadata(session).is_some_and(|metadata| {
                metadata.ssh_runtime_mode()
                    != Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp)
                    && matches!(
                        metadata.launch_config,
                        SessionLaunchConfig::Local(_)
                            | SessionLaunchConfig::Ssh(_)
                            | SessionLaunchConfig::Et(_)
                            | SessionLaunchConfig::Telnet(_)
                            | SessionLaunchConfig::Serial(_)
                            | SessionLaunchConfig::AdbShell(_)
                    )
            })
    }

    pub(in crate::features) fn validate_script_lease(
        &self,
        run: u64,
        handle: &SessionHandle,
    ) -> Result<(), AutomationError> {
        if !self
            .commands
            .scripts
            .active
            .get(&run)
            .is_some_and(|active| !active.control.is_cancelled())
            || !self.script_target_available(&handle.id)
            || self.session.input_instance(&handle.id) != Some(handle.instance)
            || !self
                .commands
                .scripts
                .owners
                .get(&handle.id)
                .is_some_and(|lease| lease.run == run && lease.handle == *handle)
        {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(super) fn release_script_session(&mut self, run: u64, handle: &SessionHandle) {
        if let Some(active) = self.commands.scripts.active.get(&run) {
            active
                .deliveries
                .lock()
                .expect("script deliveries")
                .remove(handle);
        }
        if self
            .commands
            .scripts
            .owners
            .get(&handle.id)
            .is_some_and(|lease| lease.run == run && lease.handle == *handle)
        {
            let lease = self
                .commands
                .scripts
                .owners
                .remove(&handle.id)
                .expect("matched lease");
            self.terminal.detach_script_output(
                handle.id.clone(),
                lease.stream,
                StreamEndReason::Detached,
            );
            self.session.resume_session_direct_output(&handle.id);
        }
    }

    /// Manual input cancels the entire script root before any byte is admitted.
    pub(in crate::features) fn cancel_script_for_manual_input(&mut self, session: &str) {
        self.stop_plugin_observer(session, "ManualTakeover");
        // A user typing into the newly opened terminal adopts that terminal even
        // if the interpreter has not received its connection response yet.
        if let Some(delivery) = self
            .commands
            .scripts
            .owners
            .get(session)
            .and_then(|lease| lease.delivery.as_ref())
        {
            delivery
                .received
                .store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(run) = self
            .commands
            .scripts
            .owners
            .get(session)
            .map(|lease| lease.run)
        {
            self.end_script_run_inner(run, "cancelled");
            self.commands.scripts.trim_run_history();
        }
    }

    pub(super) fn end_script_run_inner(&mut self, run: u64, status: &str) {
        if let Some(active) = self.commands.scripts.active.remove(&run) {
            active.control.cancel();
            let mut logs = active.logs.lock().expect("script logs");
            logs.close();
            if let Some(view) = self
                .commands
                .scripts
                .runs
                .iter_mut()
                .find(|view| view.id == run)
            {
                for entry in logs.drain() {
                    view.append_log(entry);
                }
            }
        }
        let handles: Vec<_> = self
            .commands
            .scripts
            .owners
            .values()
            .filter(|lease| lease.run == run)
            .map(|lease| lease.handle.clone())
            .collect();
        self.commands.scripts.orphaned_sessions.extend(
            self.commands
                .scripts
                .owners
                .values()
                .filter(|lease| {
                    lease.run == run
                        && lease.created
                        && lease.delivery.as_ref().is_none_or(|delivery| {
                            !delivery.received.load(std::sync::atomic::Ordering::Acquire)
                        })
                })
                .map(|lease| lease.handle.clone()),
        );
        for handle in handles {
            self.release_script_session(run, &handle);
        }
        let operations: Vec<_> = self
            .commands
            .scripts
            .pending
            .iter()
            .filter(|(_, pending)| pending.run == run)
            .map(|(id, _)| *id)
            .collect();
        for operation in operations {
            if let Some(pending) = self.commands.scripts.pending.remove(&operation) {
                let _ = pending.reply.send(Err(AutomationError::new(
                    ErrorKind::Cancelled,
                    "Script cancelled",
                )));
            }
            self.commands
                .scripts
                .boundaries
                .retain(|_, value| *value != operation);
        }
        if let Some(view) = self
            .commands
            .scripts
            .runs
            .iter_mut()
            .find(|view| view.id == run && !view.finished)
        {
            view.finish(status);
        }
        if let Some(batch) = &mut self.commands.scripts.ui.batch {
            use nyaterm_automation_runtime::batch::Outcome;
            let outcome = match status {
                "succeeded" => Outcome::Succeeded,
                "cancelled" => Outcome::Cancelled,
                _ => Outcome::Failed,
            };
            batch.schedule.complete(run, outcome);
        }
    }
}
