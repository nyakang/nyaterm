use super::{
    MacroEditor, Recording, Running,
    variables::{MacroVariablesPanel, PendingMacroRun, VariableAction},
};
use crate::features::NyaTermApp;
use crate::features::commands::automation::{AutomationPage, MacroPromptIdentity};
use crate::features::terminal::terminal_runtime::{
    StagedCommandInput, StagedQuickCommandWriteError,
};
use crate::shortcuts::{CommandShortcutTarget, validate_command_shortcut};
use gpui::{AppContext as _, Context, KeyDownEvent, Keystroke, Modifiers};
use nyaterm_core::terminal_macro::{
    MacroKey, MacroStep, TerminalMacro,
    recorder::MacroRecorder,
    runner::{MacroRunner, PauseReason, RunAction, WaitResult},
};
use nyaterm_store::{StoreDomain, store_mutation, store_request};
use nyaterm_terminal_runtime::frame::{OutputCondition, OutputObservation};
use std::time::{Duration, Instant};

impl NyaTermApp {
    pub(in crate::features) fn activate_terminal_macro_sync(&mut self, cx: &mut Context<Self>) {
        if self.cloud_sync.settings().selection != Default::default() || self.settings_draft_dirty()
        {
            return;
        }
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::CloudSync, |store| {
                store.activate_terminal_macro_sync()
            }),
            |this, event, cx| match event.outcome {
                Ok(true) => this.refresh_store_from_runtime_and_sync_theme(cx),
                Ok(false) => {}
                Err(_) => {
                    this.macro_status("macro.failed");
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(in crate::features) fn open_terminal_macros(&mut self, cx: &mut Context<Self>) {
        self.activate_terminal_macro_sync(cx);
        self.refresh_terminal_macros(cx);
        self.open_automation_window(cx);
    }
    pub(in crate::features) fn refresh_terminal_macros(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.loading {
            return;
        }
        self.commands.macros.loading = true;
        self.commands.macros.load_error = false;
        self.submit_store_request(
            0,
            store_request(StoreDomain::Commands, |store| store.load_terminal_macros()),
            |this, event, cx| {
                this.commands.macros.loading = false;
                match event.outcome {
                    Ok(catalog) => this.replace_terminal_macro_catalog(catalog),
                    Err(_) => {
                        this.commands.macros.load_error = true;
                        this.macro_status("macro.failed");
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
    fn macro_status(&mut self, key: &'static str) {
        self.commands.macros.status = nyaterm_i18n::t!(key).into_owned();
        if !self.commands.scripts.ui.busy {
            self.commands.scripts.ui.status.clear();
        }
    }
    pub(in crate::features) fn new_terminal_macro(&mut self, cx: &mut Context<Self>) {
        let document = TerminalMacro::new(
            nyaterm_core::uuid(),
            nyaterm_i18n::t!("macro.untitled").into_owned(),
        );
        self.edit_terminal_macro(document, None, cx);
    }
    pub(in crate::features) fn edit_terminal_macro(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        self.request_automation_edit(document, expected, cx);
    }
    pub(in crate::features) fn edit_terminal_macro_now(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        self.forget_text_inputs("macro.");
        self.commands.macros.status.clear();
        self.commands.scripts.ui.status.clear();
        self.activate_terminal_macro_sync(cx);
        self.commands.macros.editor = Some(MacroEditor {
            baseline: document.clone(),
            document,
            expected,
            selected: 0,
            step_draft: None,
            number: String::new(),
        });
        self.open_automation_page(AutomationPage::MacroEditor, cx);
    }
    pub(in crate::features) fn save_terminal_macro(&mut self, cx: &mut Context<Self>) {
        self.commands.scripts.ui.status.clear();
        if self.commands.macros.busy {
            return;
        }
        let Some(editor) = &self.commands.macros.editor else {
            return;
        };
        if editor.document.variables().is_err() {
            self.macro_status("macro.invalid");
            cx.notify();
            return;
        }
        let document = editor.document.clone();
        if let Some(shortcut) = document.shortcut.as_deref()
            && let Err(error) = validate_command_shortcut(
                shortcut,
                &CommandShortcutTarget::TerminalMacro(document.id.clone()),
                self.commands.quick_commands(),
                &self.commands.macros.catalog,
                &self.settings.summary().keybindings,
            )
        {
            self.macro_status("macro.invalid");
            self.commands.macros.status = error;
            cx.notify();
            return;
        }
        let submitted = document.clone();
        let expected = editor.expected.clone();
        self.commands.macros.busy = true;
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro(document, expected.as_ref())
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                match event.outcome {
                    Ok(catalog) => {
                        this.replace_terminal_macro_catalog(catalog);
                        if let Some(editor) = &mut this.commands.macros.editor
                            && editor.document.id == submitted.id
                        {
                            editor.expected = Some(submitted.clone());
                            editor.baseline = submitted.clone();
                        }
                        this.macro_status("macro.saved");
                        this.automation_save_completed(&submitted, cx);
                    }
                    Err(_) => {
                        this.macro_status("macro.saveFailed");
                        this.automation_save_failed();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }
    pub(in crate::features) fn delete_terminal_macro(
        &mut self,
        document: TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        self.commands.scripts.ui.status.clear();
        if self.commands.macros.busy {
            return;
        }
        self.commands.macros.busy = true;
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.delete_terminal_macro(&document)
            }),
            |this, event, cx| {
                this.commands.macros.busy = false;
                match event.outcome {
                    Ok(catalog) => this.replace_terminal_macro_catalog(catalog),
                    Err(_) => this.macro_status("macro.failed"),
                }
                cx.notify();
            },
            cx,
        );
    }
    fn macro_session_available(&self, session: &str) -> bool {
        use crate::models::SessionLaunchConfig;
        !self.automation_owns_terminal(session)
            && self.session.metadata(session).is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    SessionLaunchConfig::Local(_)
                        | SessionLaunchConfig::Ssh(_)
                        | SessionLaunchConfig::Et(_)
                        | SessionLaunchConfig::Telnet(_)
                        | SessionLaunchConfig::Serial(_)
                        | SessionLaunchConfig::AdbShell(_)
                )
            })
            && self.session.input_instance(session).is_some()
            && !self.security.screen_locked()
            && self.ensure_terminal_input_allowed(session).is_ok()
            && !self.terminal.macro_alternate_screen(session)
    }

    pub(in crate::features) fn stop_macros_for_session(
        &mut self,
        session: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .commands
            .macros
            .running
            .as_ref()
            .is_some_and(|run| run.session == session)
        {
            self.stop_macro_run(cx);
        }
        if self
            .commands
            .macros
            .recording
            .as_ref()
            .is_some_and(|recording| recording.session == session)
        {
            self.stop_macro_recording(cx);
        }
    }

    pub(in crate::features) fn start_macro_recording(
        &mut self,
        session: String,
        cx: &mut Context<Self>,
    ) {
        self.request_macro_recording_for_session(session, cx);
    }
    pub(in crate::features) fn start_macro_recording_now(
        &mut self,
        session: String,
        cx: &mut Context<Self>,
    ) {
        if self.commands.macros.recording.is_some() || self.commands.macros.running.is_some() {
            return;
        }
        let Some(instance) = self.session.input_instance(&session) else {
            return;
        };
        if !self.macro_session_available(&session)
            || self.commands.staged.has_owner(&session)
            || self
                .mcp
                .capabilities
                .terminal_executions
                .capturing(&session)
        {
            self.macro_status("macro.noSession");
            cx.notify();
            return;
        }
        self.commands.macros.recording = Some(Recording {
            session,
            instance,
            started: Instant::now(),
            recorder: MacroRecorder::default(),
        });
        self.close_automation_window(cx);
        self.start_macro_clock(cx);
        cx.notify();
    }
    pub(in crate::features) fn stop_macro_recording(&mut self, cx: &mut Context<Self>) {
        let Some(recording) = self.commands.macros.recording.take() else {
            return;
        };
        let mut document = TerminalMacro::new(
            nyaterm_core::uuid(),
            nyaterm_i18n::t!("macro.untitled").into_owned(),
        );
        document.steps = recording
            .recorder
            .finish()
            .into_iter()
            .map(|step| step.value())
            .collect();
        self.edit_terminal_macro(document, None, cx);
    }
    pub(in crate::features) fn record_macro_input(
        &mut self,
        session: &str,
        bytes: &[u8],
        confirmed: Option<&str>,
        sensitive: bool,
    ) {
        if self.commands.macros.suppress_capture {
            return;
        }
        let sensitive = sensitive || self.recording_input_is_sensitive(session);
        let Some(recording) = self
            .commands
            .macros
            .recording
            .as_mut()
            .filter(|recording| recording.session == session)
        else {
            return;
        };
        let now = recording.started.elapsed().as_millis() as u64;
        if let Some(key) = key_from_bytes(bytes) {
            if key == MacroKey::Enter {
                recording.recorder.text(now, "\r", sensitive, confirmed);
            } else {
                recording.recorder.key(now, key, sensitive);
            }
        } else if let Ok(text) = std::str::from_utf8(bytes) {
            if text
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\r' | '\n' | '\t'))
            {
                recording.recorder.set_paused(true);
            } else {
                recording.recorder.text(now, text, sensitive, confirmed);
            }
        } else {
            recording.recorder.set_paused(true);
        }
    }
    pub(in crate::features) fn record_macro_paste(&mut self, session: &str, bytes: &[u8]) {
        if self.commands.macros.suppress_capture {
            return;
        }
        let sensitive = self.recording_input_is_sensitive(session);
        if sensitive {
            self.commands.mark_completion_sensitive(session);
        }
        if let Some(recording) = self
            .commands
            .macros
            .recording
            .as_mut()
            .filter(|recording| recording.session == session)
        {
            if let Ok(text) = std::str::from_utf8(bytes) {
                recording.recorder.paste(
                    recording.started.elapsed().as_millis() as u64,
                    text,
                    sensitive,
                );
            } else {
                recording.recorder.set_paused(true);
            }
        }
    }

    pub(in crate::features) fn request_macro_run(
        &mut self,
        document: TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        self.commands.scripts.ui.status.clear();
        if self.commands.macros.running.is_some() || self.commands.macros.recording.is_some() {
            return;
        }
        let Some(session) = self.session.active_id_owned() else {
            self.macro_status("macro.noSession");
            return;
        };
        let Some(instance) = self.session.input_instance(&session) else {
            self.macro_status("macro.noSession");
            return;
        };
        if !self.macro_session_available(&session) {
            self.macro_status("macro.noSession");
            cx.notify();
            return;
        }
        let Ok(variables) = document.variables() else {
            self.macro_status("macro.invalid");
            cx.notify();
            return;
        };
        self.commands.macros.take_pending(cx);
        let needs_prompt = !variables.is_empty();
        let prompt = needs_prompt.then(|| {
            let panel = cx.new(|cx| {
                MacroVariablesPanel::new(
                    document.name.clone(),
                    variables,
                    self.theme_palette(),
                    self.effective_ui_metrics(),
                    cx,
                )
            });
            let subscription = cx.subscribe(&panel, |app, origin, event, cx| {
                if app.security.screen_locked()
                    || app.commands.automation.page != AutomationPage::MacroVariables
                    || app
                        .commands
                        .macros
                        .pending_run
                        .as_ref()
                        .and_then(PendingMacroRun::panel)
                        != Some(&origin)
                {
                    return;
                }
                match event {
                    VariableAction::Run => app.start_macro_run(cx),
                    VariableAction::Cancel => app.cancel_automation_prompt(cx),
                }
            });
            (panel, subscription)
        });
        self.commands.macros.pending_run = Some(PendingMacroRun {
            document,
            session,
            instance,
            prompt,
        });
        if !needs_prompt {
            self.start_macro_run(cx);
        } else {
            self.open_automation_page(AutomationPage::MacroVariables, cx);
        }
        cx.notify();
    }
    pub(in crate::features) fn start_macro_run(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(pending) = self.commands.macros.pending_run.as_ref() else {
            return;
        };
        let session = pending.session.as_str();
        let instance = pending.instance;
        if !self.macro_session_available(session)
            || self.session.input_instance(session) != Some(instance)
        {
            self.macro_status("macro.noSession");
            return;
        }
        if self.mcp.capabilities.terminal_executions.capturing(session)
            || self.commands.staged.has_owner(session)
        {
            self.macro_status("macro.occupied");
            return;
        }
        let empty = Default::default();
        let values = pending
            .panel()
            .map(|panel| &panel.read(cx).values)
            .unwrap_or(&empty);
        let Ok(runner) = MacroRunner::new(&pending.document, values) else {
            self.macro_status("macro.invalid");
            return;
        };
        let PendingMacroRun {
            document, session, ..
        } = self
            .commands
            .macros
            .take_pending(cx)
            .expect("validated run");
        let run_id = self.commands.staged.begin(std::slice::from_ref(&session));
        self.commands.macros.running = Some(Running {
            session,
            instance,
            run_id,
            started: Instant::now(),
            runner,
            name: document.name,
            arm_started: None,
            boundary: None,
            subscription: None,
            result: None,
            prompt: None,
        });
        self.close_automation_window(cx);
        self.start_macro_clock(cx);
        cx.notify();
    }
    pub(in crate::features) fn stop_macro_run(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.commands.macros.running.take() {
            self.commands.staged.end_run(run.run_id);
            self.session.resume_session_direct_output(&run.session);
        }
        zeroize::Zeroize::zeroize(&mut *self.commands.macros.input);
        self.commands.macros.input_ready = false;
        self.macro_status("macro.stopped");
        self.forget_text_inputs("macro.input");
        self.reconcile_automation_input(cx);
        cx.notify();
    }
    pub(in crate::features) fn macro_output_boundary(&mut self, session: &str, token: &str) {
        let Some(run) = self
            .commands
            .macros
            .running
            .as_mut()
            .filter(|run| run.session == session)
        else {
            return;
        };
        if !run
            .boundary
            .as_ref()
            .is_some_and(|(expected, _, _)| expected == token)
        {
            return;
        }
        let (_, step, condition) = run.boundary.take().expect("matched boundary");
        let condition = match condition {
            MacroStep::WaitText { text, .. } => OutputCondition::Text(text),
            _ if run.runner.wait_follows_input(step) => OutputCondition::RunningCommand,
            _ => OutputCondition::Command,
        };
        run.subscription = Some((
            step,
            self.terminal
                .observe_macro_output(session.into(), condition),
        ));
        self.session.resume_session_direct_output(session);
    }
    fn start_macro_clock(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.ticker.is_some() {
            return;
        }
        self.commands.macros.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                if !this
                    .update(cx, |this, cx| this.tick_terminal_macro(cx))
                    .unwrap_or(false)
                {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.commands.macros.ticker = None);
        }));
    }
    #[cfg(test)]
    pub(in crate::features) fn tick_terminal_macro_for_test(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tick_terminal_macro(cx)
    }

    fn tick_terminal_macro(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(recording) = &self.commands.macros.recording {
            if self.session.input_instance(&recording.session) != Some(recording.instance)
                || self.security.screen_locked()
                || recording.recorder.limited
            {
                self.stop_macro_recording(cx);
                self.macro_status("macro.recordingStopped");
            } else if self.terminal.macro_alternate_screen(&recording.session)
                && let Some(recording) = &mut self.commands.macros.recording
                && !recording.recorder.paused
            {
                recording.recorder.set_paused(true);
                cx.notify();
            }
        }
        let Some(mut run) = self.commands.macros.running.take() else {
            return self.commands.macros.recording.is_some();
        };
        let before = (
            run.runner.cursor(),
            run.runner.pause_reason.clone(),
            run.prompt.clone(),
        );
        let valid = self.session.input_instance(&run.session) == Some(run.instance)
            && !self.security.screen_locked()
            && self.commands.staged.owns(&run.session, run.run_id)
            && self.macro_session_available(&run.session)
            && !self
                .mcp
                .capabilities
                .terminal_executions
                .capturing(&run.session);
        if !valid
            || run
                .arm_started
                .is_some_and(|started| started.elapsed() >= Duration::from_secs(30))
        {
            run.runner.stop();
        }
        if let Some((step, subscription)) = &mut run.subscription {
            match subscription.ready.try_recv() {
                Ok(Some(true)) => {
                    run.arm_started = None;
                    run.runner.armed(*step);
                    let (step, subscription) = run.subscription.take().unwrap();
                    run.result = Some((step, subscription.result));
                }
                Ok(Some(false)) | Err(_) => run.runner.stop(),
                _ => {}
            }
        }
        if let Some((step, result)) = &mut run.result {
            match result.try_recv() {
                Ok(Some(value)) => {
                    let value = match value {
                        OutputObservation::Matched => WaitResult::Matched,
                        OutputObservation::CommandFinished(code) => {
                            WaitResult::CommandFinished(code)
                        }
                        OutputObservation::Lost => WaitResult::Lost,
                    };
                    if value == WaitResult::Lost {
                        run.runner.stop();
                    } else {
                        run.runner.observe(*step, value);
                    }
                    run.result = None;
                }
                Err(_) => run.runner.stop(),
                _ => {}
            }
        }
        let now = run.started.elapsed().as_millis() as u64;
        if run.boundary.is_none() && run.subscription.is_none() {
            match run.runner.poll(now) {
                RunAction::Arm { step, condition } => {
                    let token = format!("macro-{}-{step}", run.run_id);
                    if self
                        .session
                        .begin_terminal_execution_boundary(&run.session, &token)
                    {
                        run.arm_started = Some(Instant::now());
                        run.boundary = Some((token, step, condition));
                    } else {
                        run.runner.stop();
                    }
                }
                RunAction::Send(step) => {
                    let prepared = match step {
                        MacroStep::SendText {
                            mut text, enter, ..
                        } => {
                            if enter {
                                text.push('\r');
                            }
                            Some((text.into_bytes(), StagedCommandInput::Text, false))
                        }
                        MacroStep::PasteText { text, .. } => {
                            match self.wrap_terminal_paste_bytes_for_session(&run.session, &text) {
                                Ok(bytes) => Some((bytes, StagedCommandInput::Bytes, false)),
                                Err(_) => {
                                    run.runner.stop();
                                    None
                                }
                            }
                        }
                        MacroStep::SendKey { key } => {
                            let event = KeyDownEvent {
                                keystroke: Keystroke {
                                    modifiers: Modifiers {
                                        control: key.control(),
                                        ..Default::default()
                                    },
                                    key: key.key_name().into(),
                                    key_char: None,
                                },
                                is_held: false,
                                prefer_character_input: false,
                            };
                            match self.terminal_key_bytes_for_event_for_session(
                                Some(&run.session),
                                &event,
                            ) {
                                Some(bytes) => Some((bytes, StagedCommandInput::Bytes, false)),
                                None => {
                                    run.runner.stop();
                                    None
                                }
                            }
                        }
                        MacroStep::RequestInput {
                            prompt,
                            sensitive,
                            enter,
                        } => {
                            run.prompt = Some((prompt, sensitive, enter));
                            if self.commands.macros.input_ready {
                                let mut value = self.commands.macros.input.to_string();
                                if enter {
                                    value.push('\r');
                                }
                                Some((value.into_bytes(), StagedCommandInput::Literal, sensitive))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some((bytes, input, sensitive)) = prepared {
                        let bytes = zeroize::Zeroizing::new(bytes);
                        self.commands.macros.suppress_capture = true;
                        let result = if sensitive {
                            // Dedicated macro secret delivery keeps run ownership while suppressing recording.
                            self.write_macro_sensitive_input(&run.session, &bytes, run.run_id)
                        } else {
                            self.try_write_staged_quick_command_input(
                                &run.session,
                                &bytes,
                                run.run_id,
                                input,
                            )
                        };
                        self.commands.macros.suppress_capture = false;
                        match result {
                            Ok(()) => {
                                run.runner.sent();
                                run.prompt = None;
                                self.commands.macros.input_ready = false;
                                zeroize::Zeroize::zeroize(&mut *self.commands.macros.input);
                                self.forget_text_inputs("macro.input");
                            }
                            Err(StagedQuickCommandWriteError::Backpressure) => {}
                            Err(_) => run.runner.stop(),
                        }
                    }
                }
                RunAction::Finished | RunAction::Idle => {}
            }
        }
        let done = run.runner.done();
        let stopped = run.runner.stopped();
        let changed = before
            != (
                run.runner.cursor(),
                run.runner.pause_reason.clone(),
                run.prompt.clone(),
            );
        self.commands.macros.running = Some(run);
        if done {
            self.stop_macro_run(cx);
            self.macro_status(if stopped {
                "macro.stopped"
            } else {
                "macro.finished"
            });
        }
        if changed || done {
            cx.notify();
        }
        self.reconcile_automation_input(cx);
        self.commands.macros.running.is_some() || self.commands.macros.recording.is_some()
    }
    pub(in crate::features) fn toggle_macro_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(recording) = &mut self.commands.macros.recording {
            recording.recorder.set_paused(!recording.recorder.paused);
        }
        if let Some(run) = &mut self.commands.macros.running {
            let now = run.started.elapsed().as_millis() as u64;
            if run.runner.pause_reason.is_some() {
                run.runner.resume(now);
            } else {
                run.runner.pause(now, PauseReason::User);
            }
        }
        cx.notify();
    }
    pub(in crate::features) fn skip_macro_wait(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.commands.macros.running {
            let cursor = run.runner.cursor();
            run.runner
                .skip_wait(run.started.elapsed().as_millis() as u64);
            if run.runner.cursor() != cursor {
                run.result = None;
                run.subscription = None;
                run.boundary = None;
                run.arm_started = None;
                self.session.resume_session_direct_output(&run.session);
            }
        }
        cx.notify();
    }
    pub(in crate::features) fn macro_prompt_identity(&self) -> Option<MacroPromptIdentity> {
        let run = self.commands.macros.running.as_ref()?;
        run.prompt.as_ref()?;
        Some(MacroPromptIdentity {
            run: run.run_id,
            session: run.session.clone(),
            instance: run.instance,
            step: run.runner.cursor(),
        })
    }
}

fn key_from_bytes(bytes: &[u8]) -> Option<MacroKey> {
    Some(match bytes {
        b"\r" | b"\n" | b"\r\n" | b"\x1b[13u" => MacroKey::Enter,
        b"\t" => MacroKey::Tab,
        b"\x1b" => MacroKey::Escape,
        b"\x7f" | b"\x08" => MacroKey::Backspace,
        b"\x03" => MacroKey::ControlC,
        b"\x04" => MacroKey::ControlD,
        b"\x1b[A" | b"\x1bOA" => MacroKey::Up,
        b"\x1b[B" | b"\x1bOB" => MacroKey::Down,
        b"\x1b[C" | b"\x1bOC" => MacroKey::Right,
        b"\x1b[D" | b"\x1bOD" => MacroKey::Left,
        b"\x1b[H" | b"\x1bOH" => MacroKey::Home,
        b"\x1b[F" | b"\x1bOF" => MacroKey::End,
        b"\x1b[3~" => MacroKey::Delete,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext, TestAppContext};
    use nyaterm_core::terminal_macro::{MacroStep, TerminalMacro};

    #[test]
    fn macro_recording_excludes_rejected_and_automated_input_and_replaces_secrets() {
        let dir = TestConfigDir::new("nyaterm-macro-input-policy");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "macro");
        cx.update_entity(&app, |app, cx| {
            app.start_macro_recording("macro".into(), cx);
            assert!(app.commands.macros.recording.is_some());
            // Fixture sessions have no transport writer: failed writes never enter the recorder.
            assert!(
                app.write_session_input_recorded("macro", b"rejected")
                    .is_err()
            );
            app.commands.macros.suppress_capture = true;
            app.record_macro_input("macro", b"automated", None, false);
            app.commands.macros.suppress_capture = false;
            app.record_macro_input("another", b"other session", None, false);
            app.record_macro_input("macro", b"secret-fixture", None, true);
            app.record_macro_input("macro", b"\r", None, true);
            app.stop_macro_recording(cx);
            let program = app
                .commands
                .macros
                .editor
                .as_ref()
                .unwrap()
                .document
                .program()
                .unwrap();
            assert!(matches!(
                program.as_slice(),
                [MacroStep::RequestInput {
                    sensitive: true,
                    ..
                }]
            ));
        });
    }

    #[test]
    fn macro_variable_prompt_keeps_original_target_and_stale_instance_cannot_start() {
        let dir = TestConfigDir::new("nyaterm-macro-frozen-target");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "macro");
        cx.update_entity(&app, |app, cx| {
            let mut document = TerminalMacro::new("m".into(), "M".into());
            document.steps.push(
                MacroStep::SendText {
                    text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                    text: "{{value}}".into(),
                    enter: true,
                }
                .value(),
            );
            app.request_macro_run(document.clone(), cx);
            assert_eq!(
                app.commands.macros.pending_run.as_ref().unwrap().session,
                "macro"
            );
            app.session.clear_active_session();
            app.start_macro_run(cx);
            assert_eq!(
                app.commands.macros.running.as_ref().unwrap().session,
                "macro"
            );
            app.stop_macro_run(cx);
            app.session.select_active_session("macro");
            app.request_macro_run(document, cx);
            let pending = app.commands.macros.pending_run.as_mut().unwrap();
            assert!(pending.panel().is_some());
            pending.instance = u64::MAX;
            app.start_macro_run(cx);
            assert!(app.commands.macros.running.is_none());
        });
    }

    #[test]
    fn macro_variable_replacement_rejects_stale_actions_and_substitutes_the_current_value() {
        let dir = TestConfigDir::new("nyaterm-macro-parameters");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "macro");
        let open = |cx: &mut TestAppContext| {
            app.update(cx, |app, cx| {
                let mut document = TerminalMacro::new("example".into(), "Example".into());
                document.steps.push(
                    MacroStep::SendText {
                        text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                        text: "{{value}} / {{value}}".into(),
                        enter: true,
                    }
                    .value(),
                );
                app.request_macro_run(document, cx);
                app.commands
                    .macros
                    .pending_run
                    .as_ref()
                    .unwrap()
                    .panel()
                    .unwrap()
                    .clone()
            })
        };
        let old = open(&mut cx);
        let current = open(&mut cx);
        assert_ne!(old, current);
        old.update(&mut cx, |panel, cx| {
            assert!(panel.first_field().is_none());
            assert!(panel.values.is_empty());
            cx.emit(super::VariableAction::Run);
            cx.emit(super::VariableAction::Cancel);
        });
        app.read_with(&cx, |app, _| {
            assert_eq!(
                app.commands.macros.pending_run.as_ref().unwrap().panel(),
                Some(&current)
            );
            assert!(app.commands.macros.running.is_none());
        });
        let field = current.read_with(&cx, |panel, _| panel.first_field().unwrap());
        field.update(&mut cx, |_, cx| {
            cx.emit(nyaterm_ui::NyaInputEvent::Changed("one".into()))
        });
        current.update(&mut cx, |_, cx| cx.emit(super::VariableAction::Run));
        app.update(&mut cx,|app,cx|{
            assert!(app.commands.macros.pending_run.is_none());
            assert!(current.read(cx).first_field().is_none());
            let runner=&mut app.commands.macros.running.as_mut().unwrap().runner;
            assert!(matches!(runner.poll(0),super::RunAction::Send(MacroStep::SendText{text,..}) if text=="one / one"));
            app.stop_macro_run(cx);
        });
    }

    #[test]
    fn macro_manual_takeover_cancels_wait_and_session_stop_retains_recording_draft() {
        let dir = TestConfigDir::new("nyaterm-macro-cancel");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "macro");
        cx.update_entity(&app, |app, cx| {
            let mut document = TerminalMacro::new("m".into(), "M".into());
            document.steps.push(
                MacroStep::Delay {
                    milliseconds: 60_000,
                }
                .value(),
            );
            app.request_macro_run(document, cx);
            assert!(app.commands.macros.running.is_some());
            app.commands.cancel_staged_quick_command("macro");
            assert!(!app.tick_terminal_macro(cx));
            assert!(app.commands.macros.running.is_none());
            assert!(!app.commands.staged.has_owner("macro"));
            app.start_macro_recording("macro".into(), cx);
            app.record_macro_input("macro", b"draft", None, false);
            app.stop_macros_for_session("macro", cx);
            assert!(app.commands.macros.recording.is_none());
            assert!(app.commands.macros.editor.is_some());
        });
    }
}
