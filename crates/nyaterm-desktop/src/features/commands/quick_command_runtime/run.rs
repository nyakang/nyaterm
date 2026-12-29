use crate::features::terminal::terminal_runtime::StagedCommandInput;
use futures::{FutureExt as _, StreamExt as _};
use gpui::Context;
use nyaterm_core::send_command::{SendCommandPlan, TextInterpretation};
use nyaterm_core::{AiCommandCard, AppendAiAuditRequest, QuickCommand, QuickCommandCategory, uuid};
use nyaterm_store::StoreDomain;
use std::time::{Duration, Instant};

use crate::features::NyaTermApp;
use crate::features::commands::staged::{
    StagedCommandDelay, StagedCommandHistory, StagedQuickCommandTarget,
};
use crate::features::commands::terminal_scripts::{ScriptBindings, ScriptTarget};
use crate::models::QuickCommandVariablePromptState;
use crate::models::{CredentialAutofillTarget, OtpPromptTarget};
use crate::send_command::{SendCommandLineEnding, SendCommandMode, target_line_ending};

use super::escapes::{
    QuickCommandChunk, plan_literal_quick_command, plan_quick_command, quick_command_needs_staging,
};
use super::helpers::{
    ai_command_card_category_name, unique_quick_command_category_id, validated_quick_command_text,
};
use nyaterm_core::quick_command_script::variables::parse_quick_command_variables;
use nyaterm_core::{ConnectionPostLogin, PostLoginCandidate, PostLoginMatchMode, PostLoginSend};

#[derive(Clone)]
pub(super) struct QuickCommandSendOptions {
    pub execute: bool,
    pub send_to_all: bool,
    pub segmented_send: Option<nyaterm_core::QuickCommandSegmentedSend>,
}

struct QuickCommandSendPlan {
    chunks: Vec<QuickCommandChunk>,
    literal: bool,
    segmented: bool,
    execute: bool,
    send_to_all: bool,
    segmented_source: Option<(String, nyaterm_core::QuickCommandSegmentedSend)>,
}

impl QuickCommandSendPlan {
    fn new(
        chunks: Vec<QuickCommandChunk>,
        literal: bool,
        segmented: bool,
        options: QuickCommandSendOptions,
    ) -> Self {
        Self {
            chunks,
            literal,
            segmented,
            execute: options.execute,
            send_to_all: options.send_to_all,
            segmented_source: None,
        }
    }
}

impl NyaTermApp {
    pub(in crate::features) fn save_ai_command_card_by_id(
        &mut self,
        card_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.find_ai_command_card(&card_id) else {
            self.ai
                .set_panel_status("AI command card is no longer available");
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        };
        self.save_ai_command_card_value(card, cx);
    }

    pub(in crate::features) fn save_ai_command_card_value(
        &mut self,
        card: AiCommandCard,
        cx: &mut Context<Self>,
    ) {
        let command_text = card.command.trim().to_string();
        if command_text.is_empty() {
            self.ai.set_panel_status("AI command card has no command");
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        }

        let connection_id = self.session.active_id_owned();
        let response_preview = self.ai.chat_response_preview().to_string();
        self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                let config = store.load_quick_commands()?;
                let category_name = ai_command_card_category_name(&card);
                let existing_category = config
                    .categories
                    .iter()
                    .find(|category| category.name == category_name)
                    .cloned();
                let (category_id, new_category) = match existing_category {
                    Some(category) => (category.id, None),
                    None => {
                        let id =
                            unique_quick_command_category_id(&config.categories, &category_name);
                        (
                            id.clone(),
                            Some(QuickCommandCategory {
                                id,
                                name: category_name,
                                parent_id: None,
                                sort_order: config
                                    .categories
                                    .iter()
                                    .filter(|category| category.parent_id.is_none())
                                    .map(|category| category.sort_order)
                                    .max()
                                    .unwrap_or(-1)
                                    .saturating_add(1),
                            }),
                        )
                    }
                };
                let label = if card.title.trim().is_empty() {
                    "AI Command".to_string()
                } else {
                    card.title.trim().to_string()
                };
                let description = if card.explanation.trim().is_empty() {
                    None
                } else {
                    Some(card.explanation.trim().to_string())
                };
                store.upsert_quick_command(
                    QuickCommand {
                        id: format!("ai-{}", uuid()),
                        label: label.clone(),
                        command: command_text,
                        shortcut: None,
                        category_id: Some(category_id),
                        description,
                        color_tag: Some("blue".to_string()),
                        icon_tag: Some("terminal".to_string()),
                        pinned: Some(false),
                        execution_mode: Some("append".to_string()),
                        segmented_send: None,
                        raw_send: None,
                        source: Some("ai".to_string()),
                        risk_level: card.risk_level.clone(),
                        updated_at: None,
                        created_at: None,
                        use_count: None,
                        sort_order: None,
                        extra: Default::default(),
                    },
                    new_category,
                )?;
                store
                    .append_ai_audit(AppendAiAuditRequest {
                        connection_id,
                        action: "ai.save_quick_command".to_string(),
                        user_input: Some(response_preview),
                        generated_command: Some(card.command.clone()),
                        risk_level: card.risk_level.clone(),
                        inserted_to_terminal: false,
                        executed: false,
                        blocked: false,
                        ..Default::default()
                    })
                    .map(|_| label)
            }),
            |this, event, cx| {
                match event.outcome {
                    Ok(label) => {
                        this.refresh_ai_usage_counts(cx);
                        this.refresh_quick_commands(cx);
                        this.ai.set_panel_status(format!(
                            "Saved AI command card '{}' to Quick Commands",
                            label
                        ));
                        this.settings
                            .update_store_status(this.ai.panel_status().to_string(), true);
                    }
                    Err(error) => {
                        this.ai
                            .set_panel_status(format!("Quick command save failed: {error}"));
                        this.settings
                            .update_store_status(this.ai.panel_status().to_string(), false);
                    }
                }
                this.request_settings_panel_refresh(cx);
                this.defer_ai_panel_snapshot_flush(cx);
            },
            cx,
        );
    }

    pub(in crate::features) fn run_quick_command_by_id(
        &mut self,
        command_id: String,
        cx: &mut Context<Self>,
    ) {
        self.apply_quick_command_by_id(&command_id, false, cx);
    }

    pub(in crate::features) fn send_quick_command_to_all_by_id(
        &mut self,
        command_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = self
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.id == command_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command is no longer available".to_string());
            cx.notify();
            return;
        };
        self.apply_quick_command_by_id(&command.id, true, cx);
    }

    pub(in crate::features) fn apply_quick_command_by_id(
        &mut self,
        command_id: &str,
        send_to_all: bool,
        cx: &mut Context<Self>,
    ) {
        if send_to_all {
            if self.session.live_session_count() == 0 {
                self.shell.set_status(
                    "start a terminal session before using a quick command".to_string(),
                );
                cx.notify();
                return;
            }
        } else if self.session.active_id().is_none() {
            self.shell
                .set_status("start a terminal session before using a quick command".to_string());
            cx.notify();
            return;
        }
        let Some(command) = self
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.id == command_id)
            .cloned()
        else {
            self.shell
                .set_status("quick command is no longer available".to_string());
            cx.notify();
            return;
        };
        let Some(command_text) = validated_quick_command_text(&command.command) else {
            self.shell
                .set_status("quick command has no command text".to_string());
            cx.notify();
            return;
        };
        let options = QuickCommandSendOptions {
            execute: quick_command_executes(&command),
            send_to_all,
            segmented_send: command.segmented_send.clone(),
        };
        if let Some(send) = options.segmented_send.as_ref()
            && let Err(error) = send.validate()
        {
            self.shell.set_status(error);
            cx.notify();
            return;
        }
        if command.raw_send.unwrap_or_default() {
            if options.segmented_send.is_some() {
                self.send_segmented_quick_command(
                    command.id,
                    command.label,
                    command_text,
                    true,
                    options,
                    cx,
                );
            } else {
                let chunks = plan_literal_quick_command(&command_text, options.execute);
                self.send_quick_command_plan(
                    command.id,
                    command.label,
                    QuickCommandSendPlan::new(chunks, true, false, options),
                    cx,
                );
            }
            return;
        }
        let variables = parse_quick_command_variables(&command_text);
        if !variables.is_empty() {
            self.commands
                .request_quick_variable_prompt(QuickCommandVariablePromptState {
                    command_id: command.id,
                    label: command.label,
                    command: command_text,
                    execute: options.execute,
                    send_to_all: options.send_to_all,
                    segmented_send: options.segmented_send,
                    variables,
                });
            // The dialog reuses its retained input fields, so their text must
            // become prompt state before preview and submission read it.
            self.adopt_retained_quick_command_variable_values(cx);
            self.shell
                .set_status("fill quick command variables".to_string());
            cx.notify();
            return;
        }
        self.send_resolved_quick_command_with_segmented(
            command.id,
            command.label,
            command_text,
            options,
            cx,
        );
    }

    #[cfg(test)]
    pub(in crate::features) fn send_resolved_quick_command(
        &mut self,
        command_id: String,
        label: String,
        command_text: String,
        execute: bool,
        send_to_all: bool,
        cx: &mut Context<Self>,
    ) {
        self.send_resolved_quick_command_with_segmented(
            command_id,
            label,
            command_text,
            QuickCommandSendOptions {
                execute,
                send_to_all,
                segmented_send: None,
            },
            cx,
        );
    }

    pub(super) fn send_resolved_quick_command_with_segmented(
        &mut self,
        command_id: String,
        label: String,
        command_text: String,
        options: QuickCommandSendOptions,
        cx: &mut Context<Self>,
    ) {
        if options.segmented_send.is_some() {
            self.send_segmented_quick_command(command_id, label, command_text, false, options, cx);
            return;
        }
        let chunks = plan_quick_command(&command_text, options.execute);
        self.send_quick_command_plan(
            command_id,
            label,
            QuickCommandSendPlan::new(chunks, false, false, options),
            cx,
        );
    }

    fn send_segmented_quick_command(
        &mut self,
        command_id: String,
        label: String,
        text: String,
        literal: bool,
        options: QuickCommandSendOptions,
        cx: &mut Context<Self>,
    ) {
        let send = options.segmented_send.clone().expect("segmented options");
        if let Err(error) = send.validate() {
            self.shell.set_status(error);
            cx.notify();
            return;
        }
        self.queue_quick_command_use_count(command_id);
        let mut plan = QuickCommandSendPlan::new(Vec::new(), literal, true, options);
        plan.segmented_source = Some((text, send));
        self.send_staged_quick_command(label, plan, cx);
    }

    fn send_quick_command_plan(
        &mut self,
        command_id: String,
        label: String,
        plan: QuickCommandSendPlan,
        cx: &mut Context<Self>,
    ) {
        self.queue_quick_command_use_count(command_id);

        if quick_command_needs_staging(&plan.chunks) {
            self.send_staged_quick_command(label, plan, cx);
            return;
        }
        let QuickCommandSendPlan {
            mut chunks,
            literal,
            segmented,
            execute,
            send_to_all,
            segmented_source: _,
        } = plan;

        // The common case is one chunk, which goes through the ordinary input
        // path exactly as before. The staging gate above already excluded any
        // plan that carries a pause, so this chunk's delay is zero.
        let Some(chunk) = chunks.pop() else {
            return;
        };
        let command_bytes = chunk.bytes;

        if send_to_all {
            let sessions = self
                .session
                .ordered_sessions()
                .into_iter()
                .filter(|session| self.sync_target_allowed(&session.id))
                .collect::<Vec<_>>();
            if sessions.is_empty() {
                self.shell.set_status(
                    "start a terminal session before using a quick command".to_string(),
                );
                cx.notify();
                return;
            }
            let mut sent = 0usize;
            let mut failed = 0usize;
            let mut ok_sessions = Vec::new();
            for session in sessions {
                if self.script_owns_terminal(&session.id) {
                    failed += 1;
                    continue;
                }
                let result = if literal {
                    self.write_session_literal_input_recorded(&session.id, &command_bytes)
                } else {
                    self.write_session_input_recorded(&session.id, &command_bytes)
                };
                match result {
                    Ok(()) => {
                        sent += 1;
                        ok_sessions.push(session.id);
                    }
                    Err(_) => failed += 1,
                }
            }
            let session_refs: Vec<&str> = ok_sessions.iter().map(String::as_str).collect();
            self.record_command_history_for_sessions(&session_refs, &command_bytes);
            self.shell.set_status(if failed == 0 {
                format!("sent quick command '{label}' to {sent} session(s)")
            } else {
                format!("sent quick command '{label}' to {sent} session(s), {failed} failed")
            });
            cx.notify();
            return;
        }

        if self
            .session
            .active_id()
            .is_some_and(|id| self.script_owns_terminal(id))
        {
            self.shell.set_status("A script owns this terminal");
            cx.notify();
            return;
        }
        let sent = if literal {
            self.send_terminal_literal_input(command_bytes, cx)
        } else {
            self.send_terminal_input(command_bytes, cx)
        };
        if sent {
            self.shell.set_status(if segmented {
                format!("sent quick command '{label}' in segments")
            } else if execute {
                format!("ran quick command '{label}'")
            } else {
                format!("inserted quick command '{label}'")
            });
            cx.notify();
        }
    }

    /// Send a script split into timed writes.
    ///
    /// The target sessions are pinned once, here, when the user runs the
    /// command: the rest of the script must keep arriving at what was clicked
    /// on rather than following the focus during the pauses.
    fn send_staged_quick_command(
        &mut self,
        label: String,
        plan: QuickCommandSendPlan,
        cx: &mut Context<Self>,
    ) {
        let send_to_all = plan.send_to_all;
        if !send_to_all && self.active_terminal_input_blocked() {
            return;
        }
        let source_session_id = (!send_to_all)
            .then(|| self.session.active_id_owned())
            .flatten();
        let targets = if send_to_all {
            self.session
                .ordered_sessions()
                .into_iter()
                .filter(|session| self.sync_target_allowed(&session.id))
                .map(|session| session.id)
                .collect::<Vec<_>>()
        } else {
            let primary = self.session.active_id_owned().filter(|session_id| {
                !self.session.is_disconnected(session_id) && self.terminal_sync_session(session_id)
            });
            match primary {
                Some(session_id) => {
                    let peers = self.sync_peer_session_ids(&session_id);
                    std::iter::once(session_id).chain(peers).collect()
                }
                None => Vec::new(),
            }
        };
        if targets.is_empty() {
            self.shell
                .set_status("start a terminal session before using a quick command".to_string());
            cx.notify();
            return;
        }

        self.run_staged_command(Some(label), plan, source_session_id, targets, cx);
    }

    pub(in crate::features) fn schedule_session_start_input(
        &mut self,
        session_id: String,
        startup: Option<crate::models::StartupCommandRequest>,
        cx: &mut Context<Self>,
    ) {
        // A one-off command replaces the saved command for this launch only.
        if let Some(startup) = startup {
            self.schedule_startup_command(session_id, startup, cx);
            return;
        }
        let Some(metadata) = self.session.metadata(&session_id) else {
            return;
        };
        if let Some(config) = metadata
            .launch_config
            .post_login()
            .filter(|config| config.interactive_enabled)
            .cloned()
        {
            if !metadata.disconnected {
                self.start_interactive_post_login(session_id, config, cx);
            }
            return;
        }
        let crate::models::SessionLaunchConfig::Local(config) = &metadata.launch_config else {
            return;
        };
        let Some(command) = &config.post_login else {
            return;
        };
        let chunks = nyaterm_core::quick_command_script::plan_post_login(command);
        if chunks.is_empty() || metadata.disconnected {
            return;
        }
        // Pin automatic input to this PTY even when focus or sync groups change.
        self.run_staged_command(
            None,
            QuickCommandSendPlan {
                chunks,
                literal: true,
                segmented: false,
                execute: true,
                send_to_all: false,
                segmented_source: None,
            },
            Some(session_id.clone()),
            vec![session_id],
            cx,
        );
    }

    fn start_interactive_post_login(
        &mut self,
        session_id: String,
        config: ConnectionPostLogin,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.session.input_instance(&session_id) else {
            return;
        };
        let mut bindings = ScriptBindings::default();
        bindings.targets.insert(
            "target".into(),
            ScriptTarget::Existing {
                session_id: session_id.clone(),
                instance,
            },
        );
        let Ok(source) = self.post_login_script_source(&config, &mut bindings) else {
            self.shell
                .set_status("invalid interactive login rules".to_string());
            cx.notify();
            return;
        };
        let document = nyaterm_core::terminal_macro::TerminalMacro::new_script(
            format!("post-login-{}", uuid()),
            "Post-login rules".into(),
            source,
        );
        if self.run_terminal_script(document, bindings, cx).is_err() {
            self.shell
                .set_status("interactive login rules could not start".to_string());
            cx.notify();
        }
    }

    fn post_login_script_source(
        &self,
        config: &ConnectionPostLogin,
        bindings: &mut ScriptBindings,
    ) -> Result<String, ()> {
        if config.steps.is_empty() {
            return Err(());
        }
        let mut source = String::from("let s = attach(\"target\");\n");
        if config.delay_ms > 0 {
            source.push_str(&format!("sleep({});\n", config.delay_ms.min(86_400_000)));
        }
        let mut secret_index = 0usize;
        for step in &config.steps {
            if step.candidates.is_empty() {
                return Err(());
            }
            let immediate = step
                .candidates
                .iter()
                .filter(|candidate| candidate.match_mode == PostLoginMatchMode::Immediate)
                .count();
            if immediate > 0 {
                if immediate != 1 || step.candidates.len() != 1 {
                    return Err(());
                }
                append_post_login_send(
                    self,
                    &mut source,
                    &step.candidates[0],
                    bindings,
                    &mut secret_index,
                )?;
                continue;
            }
            source.push_str(if step.optional {
                "try {\n"
            } else {
                "if true {\n"
            });
            source.push_str("let matched = wait_any(s, [");
            for (index, candidate) in step.candidates.iter().enumerate() {
                if index > 0 {
                    source.push_str(", ");
                }
                let value = encode_nyascript_string(&candidate.pattern)?;
                match candidate.match_mode {
                    PostLoginMatchMode::Text => {
                        source.push_str("text(");
                        source.push_str(&value);
                        source.push(')');
                    }
                    PostLoginMatchMode::Regex => {
                        source.push_str("regex(");
                        source.push_str(&value);
                        source.push(')');
                    }
                    PostLoginMatchMode::Immediate => return Err(()),
                }
            }
            source.push_str(&format!("], {});\n", step.timeout_ms.min(86_400_000)));
            for (index, candidate) in step.candidates.iter().enumerate() {
                source.push_str(if index == 0 { "if " } else { " else if " });
                source.push_str(&format!("matched.index == {index} {{\n"));
                append_post_login_send(self, &mut source, candidate, bindings, &mut secret_index)?;
                source.push_str("}\n");
            }
            source.push_str(if step.optional {
                // An optional prompt is allowed to expire, but failures such as an
                // invalid send or a host error must still stop the script.
                "} catch error { if error.kind != \"Timeout\" { fail(error.message); } }\n"
            } else {
                "}\n"
            });
        }
        Ok(source)
    }

    fn run_staged_command(
        &mut self,
        label: Option<String>,
        plan: QuickCommandSendPlan,
        source_session_id: Option<String>,
        targets: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let QuickCommandSendPlan {
            chunks,
            literal,
            segmented,
            execute,
            send_to_all,
            segmented_source,
        } = plan;
        let run_id = self.commands.staged.begin(&targets);
        for id in &targets {
            if source_session_id.as_deref() != Some(id.as_str()) {
                self.commands.staged.mark_receiver(id, run_id);
            }
        }
        let mut wake = self.commands.staged.take_wake_receiver(run_id);
        let targets = targets
            .into_iter()
            .map(|session_id| {
                let kind = self
                    .session
                    .session_info(&session_id)
                    .map(|session| session.kind);
                (session_id, kind)
            })
            .collect::<Vec<_>>();
        if let Some(label) = &label {
            self.shell
                .set_status(format!("sending quick command '{label}'"));
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let mut targets = cx
                .background_executor()
                .spawn(async move {
                    let shared_legacy = SendCommandPlan::from_chunks(chunks);
                    let mut cache: Vec<(SendCommandLineEnding, SendCommandPlan)> = Vec::new();
                    targets
                        .into_iter()
                        .map(|(session_id, kind)| {
                            let mut plan = if let Some((text, send)) = &segmented_source {
                                let ending = target_line_ending(kind, SendCommandLineEnding::Crlf);
                                if let Some((_, plan)) =
                                    cache.iter().find(|(cached, _)| *cached == ending)
                                {
                                    plan.clone()
                                } else {
                                    let plan =
                                        segmented_quick_command_plan(text, send, kind, literal);
                                    cache.push((ending, plan.clone()));
                                    plan
                                }
                            } else {
                                shared_legacy.clone()
                            };
                            let pending = plan.next_batch(16 * 1024);
                            StagedQuickCommandTarget {
                                source_session_id: source_session_id.clone(),
                                session_id,
                                history: StagedCommandHistory::default(),
                                plan,
                                pending,
                                delay: StagedCommandDelay::new(Instant::now(), Duration::ZERO),
                                finished: false,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let now = cx.background_executor().now();
            for target in &mut targets {
                target.delay = StagedCommandDelay::new(
                    now,
                    target
                        .pending
                        .as_ref()
                        .map_or(Duration::ZERO, |batch| batch.delay),
                );
            }
            let total = targets.len();
            let mut cancelled = false;
            loop {
                let Ok((done, interrupted, wait, _)) = this.update(cx, |this, cx| {
                    this.poll_quick_command_targets(
                        &mut targets,
                        run_id,
                        if literal {
                            StagedCommandInput::Literal
                        } else {
                            StagedCommandInput::Text
                        },
                        true,
                        cx,
                    )
                }) else {
                    return;
                };
                cancelled |= interrupted;
                if done {
                    break;
                }
                // A nonzero timer yields even when every configured interval is zero.
                let timer = cx
                    .background_executor()
                    .timer(wait.max(Duration::from_millis(1)))
                    .fuse();
                let notification = wake.next().fuse();
                futures::pin_mut!(timer, notification);
                futures::select_biased! { _ = notification => {}, _ = timer => {} }
            }
            let delivered = targets
                .iter()
                .filter(|target| target.finished && target.pending.is_none())
                .count();
            let _ = this.update(cx, |this, cx| {
                for target in &targets {
                    this.commands.staged.finish(&target.session_id, run_id);
                }
                this.commands.staged.end_run(run_id);
                if !cancelled && let Some(label) = label {
                    this.shell.set_status(quick_command_delivery_status(
                        &label,
                        execute,
                        segmented,
                        send_to_all,
                        delivered,
                        total - delivered,
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::features) fn stop_quick_command_sends(&mut self, cx: &mut Context<Self>) {
        self.commands.stop_staged_sends();
        self.shell.set_status("quick command send stopped");
        cx.notify();
    }

    pub(in crate::features) fn poll_quick_command_targets(
        &mut self,
        targets: &mut [StagedQuickCommandTarget],
        run_id: u64,
        input: StagedCommandInput,
        release_completed: bool,
        cx: &mut Context<Self>,
    ) -> (bool, bool, Duration, u64) {
        let started = Instant::now();
        let mut bytes_left = 16 * 1024;
        let mut cancelled = false;
        let mut progress = 0;
        let mut active = false;
        let mut wait = Duration::from_secs(60);
        for target in targets.iter_mut().filter(|target| !target.finished) {
            let session_id = &target.session_id;
            let allowed = match target.source_session_id.as_deref() {
                Some(source) if source == session_id => {
                    self.terminal_sync_session(session_id)
                        && !self.session.is_disconnected(session_id)
                }
                Some(source) => self.sync_peer_session_ids(source).contains(session_id),
                None => self.sync_target_allowed(session_id),
            };
            if !self.commands.staged.owns(session_id, run_id)
                || !allowed
                || self.security.screen_locked()
            {
                self.commands.staged.finish(session_id, run_id);
                target.finished = true;
                cancelled = true;
                continue;
            }
            let Some(batch) = target.pending.as_ref() else {
                target.finished = true;
                if release_completed {
                    self.commands.staged.finish(session_id, run_id);
                }
                continue;
            };
            let now = cx.background_executor().now();
            let remaining = target.delay.remaining(now);
            if !remaining.is_zero() {
                active = true;
                wait = wait.min(remaining);
                continue;
            }
            if batch.bytes.len() > bytes_left
                || (bytes_left < 16 * 1024 && started.elapsed() >= Duration::from_millis(2))
            {
                active = true;
                wait = Duration::from_millis(1);
                continue;
            }
            let sensitive = self.recording_input_is_sensitive(session_id);
            match self.try_write_staged_quick_command_input(session_id, &batch.bytes, run_id, input) {
                Ok(()) => {},
                Err(crate::features::terminal::terminal_runtime::StagedQuickCommandWriteError::Backpressure) => {
                    target.delay = StagedCommandDelay::new(now, Duration::from_millis(5)); active = true; wait = wait.min(Duration::from_millis(5)); continue;
                }
                Err(_) => { self.commands.staged.finish(session_id, run_id); target.finished = true; continue; }
            }
            bytes_left -= batch.bytes.len();
            progress += batch.units;
            let submitted = if input == StagedCommandInput::Bytes {
                Vec::new()
            } else {
                target.history.push(&batch.bytes, sensitive)
            };
            if !submitted.is_empty() {
                self.record_submitted_command_history(&[session_id.as_str()], submitted);
            }
            target.pending = target.plan.next_batch(16 * 1024);
            if let Some(next) = &target.pending {
                target.delay = StagedCommandDelay::new(cx.background_executor().now(), next.delay);
                active = true;
                wait = wait.min(next.delay);
            } else {
                target.finished = true;
                if release_completed {
                    self.commands.staged.finish(session_id, run_id);
                }
            }
        }
        targets.rotate_left(usize::from(!targets.is_empty()));
        if bytes_left < 16 * 1024 {
            self.commands.staged.note_progress(run_id, progress);
            self.arm_terminal_input_wake(cx);
            cx.notify();
        }
        (!active, cancelled, wait, progress)
    }
}

fn append_post_login_send(
    app: &NyaTermApp,
    source: &mut String,
    candidate: &PostLoginCandidate,
    bindings: &mut ScriptBindings,
    secret_index: &mut usize,
) -> Result<(), ()> {
    match &candidate.send {
        PostLoginSend::Literal(text) => {
            let chunks = if candidate.interpret_escapes {
                nyaterm_core::quick_command_script::plan_quick_command(text, false)
            } else {
                vec![nyaterm_core::quick_command_script::QuickCommandChunk {
                    delay: Duration::ZERO,
                    bytes: text.as_bytes().to_vec(),
                }]
            };
            if chunks.is_empty() && candidate.append_enter {
                source.push_str("sendln(s, \"\");\n");
                return Ok(());
            }
            for (index, chunk) in chunks.iter().enumerate() {
                if !chunk.delay.is_zero() {
                    source.push_str(&format!(
                        "sleep({});\n",
                        chunk.delay.as_millis().min(86_400_000u128)
                    ));
                }
                if chunk.bytes.is_empty() {
                    continue;
                }
                let value = String::from_utf8(chunk.bytes.clone()).map_err(|_| ())?;
                let value = encode_nyascript_string(&value)?;
                let last = index + 1 == chunks.len();
                source.push_str(if candidate.append_enter && last {
                    "sendln(s, "
                } else {
                    "send(s, "
                });
                source.push_str(&value);
                source.push_str(");\n");
            }
        }
        PostLoginSend::Password {
            credential_id,
            account_id,
        } => {
            let target = app
                .security
                .credentials()
                .iter()
                .flat_map(|entry| entry.prompt_candidates(app.security.passwords()))
                .find(|candidate| {
                    candidate.id == *credential_id
                        && candidate.account_id.as_deref() == account_id.as_deref()
                        && candidate.enabled
                        && candidate.has_password
                })
                .map(CredentialAutofillTarget::Vault)
                .ok_or(())?;
            let alias = format!("post_login_secret_{}", *secret_index);
            *secret_index = secret_index.saturating_add(1);
            bindings.secrets.insert(alias.clone(), target);
            source.push_str(if candidate.append_enter {
                "sendln(s, secret("
            } else {
                "send(s, secret("
            });
            source.push_str(&encode_nyascript_string(&alias)?);
            source.push_str("));\n");
        }
        PostLoginSend::Otp { otp_id } => {
            let entry = app
                .security
                .otp_entries()
                .iter()
                .find(|entry| entry.id == *otp_id && entry.has_secret)
                .ok_or(())?;
            let target = CredentialAutofillTarget::Otp(OtpPromptTarget {
                id: entry.id.clone(),
                issuer: entry.issuer.clone(),
                username: entry.username.clone(),
                prompt_regex: entry.prompt_regex.clone().unwrap_or_default(),
            });
            let alias = format!("post_login_secret_{}", *secret_index);
            *secret_index = secret_index.saturating_add(1);
            bindings.secrets.insert(alias.clone(), target);
            source.push_str(if candidate.append_enter {
                "sendln(s, secret("
            } else {
                "send(s, secret("
            });
            source.push_str(&encode_nyascript_string(&alias)?);
            source.push_str("));\n");
        }
    }
    Ok(())
}

fn encode_nyascript_string(value: &str) -> Result<String, ()> {
    let mut encoded = String::from("\"");
    for character in value.chars() {
        match character {
            '\n' => encoded.push_str("\\n"),
            '\r' => encoded.push_str("\\r"),
            '\t' => encoded.push_str("\\t"),
            '\\' => encoded.push_str("\\\\"),
            '"' => encoded.push_str("\\\""),
            character if character.is_control() => return Err(()),
            character => encoded.push(character),
        }
    }
    encoded.push('"');
    Ok(encoded)
}

fn segmented_quick_command_plan(
    text: &str,
    send: &nyaterm_core::QuickCommandSegmentedSend,
    session_kind: Option<nyaterm_transport::SessionKind>,
    literal: bool,
) -> SendCommandPlan {
    let mode = match send.mode {
        nyaterm_core::QuickCommandSegmentedSendMode::Line => SendCommandMode::Line,
        nyaterm_core::QuickCommandSegmentedSendMode::Character => SendCommandMode::Character,
    };
    SendCommandPlan::text(
        text,
        mode,
        target_line_ending(session_kind, SendCommandLineEnding::Crlf),
        if literal {
            TextInterpretation::Literal
        } else {
            TextInterpretation::Script
        },
        Duration::from_millis(send.interval_ms),
    )
}

#[cfg(test)]
fn plan_segmented_quick_command(
    text: &str,
    send: nyaterm_core::QuickCommandSegmentedSend,
    session_kind: Option<nyaterm_transport::SessionKind>,
    literal: bool,
) -> Result<Vec<QuickCommandChunk>, String> {
    send.validate()?;
    Ok(segmented_quick_command_plan(text, &send, session_kind, literal).collect())
}

fn quick_command_delivery_status(
    label: &str,
    execute: bool,
    segmented: bool,
    send_to_all: bool,
    delivered: usize,
    failed: usize,
) -> String {
    if send_to_all {
        return if failed == 0 {
            format!("sent quick command '{label}' to {delivered} session(s)")
        } else {
            format!("sent quick command '{label}' to {delivered} session(s), {failed} failed")
        };
    }
    if failed > 0 {
        return format!("quick command '{label}' failed on {failed} session(s)");
    }
    if segmented {
        format!("sent quick command '{label}' in segments")
    } else if execute {
        format!("ran quick command '{label}'")
    } else {
        format!("inserted quick command '{label}'")
    }
}

fn quick_command_executes(command: &QuickCommand) -> bool {
    command.segmented_send.is_none() && command.execution_mode.as_deref() != Some("append")
}

#[cfg(test)]
mod tests;
