use gpui::{AnyElement, Context, IntoElement, div, prelude::*, rgb};

use nyaterm_i18n::t;
use nyaterm_ui::NyaButtonVariant;

use super::button;
use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn terminal_macro_controls(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        use nyaterm_commands_gpui::macro_controls::{self, MacroAction, Recording, Running};
        let weak = cx.weak_entity();
        let mut bar = macro_controls::controls(
            palette,
            self.commands.macros.recording.as_ref().map(|r| Recording {
                paused: r.recorder.paused,
                sensitive_next: r.recorder.sensitive_next,
                steps: r.recorder.steps.len(),
            }),
            self.commands.macros.running.as_ref().map(|r| Running {
                name: r.name.clone(),
                cursor: r.runner.cursor(),
                total: r.runner.len(),
                pause_reason: r.runner.pause_reason.clone(),
            }),
            self.commands
                .scripts
                .runs
                .iter()
                .filter(|r| !r.finished)
                .count(),
            self.commands.scripts.ui.batch.is_some(),
            std::rc::Rc::new(move |action, cx| {
                let _ = weak.update(cx, |app, cx| match action {
                    MacroAction::Pause => app.toggle_macro_pause(cx),
                    MacroAction::Sensitive => {
                        if let Some(r) = &mut app.commands.macros.recording {
                            r.recorder.sensitive_next = !r.recorder.sensitive_next;
                        }
                        cx.notify();
                    }
                    MacroAction::StopRecording => app.stop_macro_recording(cx),
                    MacroAction::Skip => app.skip_macro_wait(cx),
                    MacroAction::Stop => app.stop_macro_run(cx),
                    MacroAction::ShowRuns => app.open_terminal_scripts(cx),
                });
            }),
        );
        if let Some(active_id) = self.session.active_id_owned() {
            let summary = self.session_triggers_summary(&active_id);
            if summary.tripped || summary.muted {
                let resume_id = active_id.clone();
                let label = if summary.tripped {
                    if let Some(trip) = self.commands.triggers.tripped_sessions.get(&active_id) {
                        format!("{} · {}", t!("trigger.bannerTripped"), trip.rule_name)
                    } else {
                        t!("trigger.bannerTripped").into_owned()
                    }
                } else {
                    t!("trigger.bannerPaused").into_owned()
                };
                bar = bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_color(rgb(if summary.tripped {
                                    palette.warning
                                } else {
                                    palette.text_muted
                                }))
                                .child(label),
                        )
                        .child(
                            button("trigger-session-resume", t!("macro.resume"))
                                .variant(NyaButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reset_session_triggers_trip(&resume_id, cx);
                                })),
                        )
                        .child(
                            button("trigger-session-library", t!("automation.library"))
                                .variant(NyaButtonVariant::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_terminal_macros(cx);
                                })),
                        ),
                );
            }
        }
        bar.into_any_element()
    }
}
