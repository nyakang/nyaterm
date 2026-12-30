use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::terminal_macro::runner::PauseReason;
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
        let mut bar = div()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_1()
            .text_xs()
            .bg(rgb(palette.surface))
            .border_1()
            .border_color(rgb(palette.border))
            .rounded_lg()
            .shadow_md()
            .p_2();
        if let Some(recording) = &self.commands.macros.recording {
            let paused = recording.recorder.paused;
            let sensitive_next = recording.recorder.sensitive_next;
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(7.)).rounded_full().bg(rgb(palette.danger)))
                    .child(format!(
                        "{} · {}",
                        t!("automation.recording"),
                        recording.recorder.steps.len()
                    ))
                    .child(
                        button(
                            "macro-record-pause",
                            if paused {
                                t!("macro.resume")
                            } else {
                                t!("macro.pause")
                            },
                        )
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_macro_pause(cx))),
                    )
                    .child(
                        button("macro-record-sensitive", t!("macro.sensitiveNext"))
                            .variant(NyaButtonVariant::Ghost)
                            .selected(sensitive_next)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(recording) = &mut this.commands.macros.recording {
                                    recording.recorder.sensitive_next =
                                        !recording.recorder.sensitive_next;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        button("macro-record-stop", t!("macro.stop"))
                            .variant(NyaButtonVariant::Danger)
                            .on_click(cx.listener(|this, _, _, cx| this.stop_macro_recording(cx))),
                    ),
            );
        } else if let Some(run) = &self.commands.macros.running {
            let paused = run.runner.pause_reason.is_some();
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().max_w(px(250.)).truncate().child(format!(
                        "{} · {}/{}",
                        run.name,
                        run.runner.cursor() + 1,
                        run.runner.len()
                    )))
                    .child(
                        button(
                            "macro-run-pause",
                            if paused {
                                t!("macro.resume")
                            } else {
                                t!("macro.pause")
                            },
                        )
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_macro_pause(cx))),
                    )
                    .child(
                        button("macro-run-skip", t!("macro.skipWait"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.skip_macro_wait(cx))),
                    )
                    .child(
                        button("macro-run-stop", t!("macro.stop"))
                            .variant(NyaButtonVariant::Danger)
                            .on_click(cx.listener(|this, _, _, cx| this.stop_macro_run(cx))),
                    ),
            );
            if paused {
                let label = match run.runner.pause_reason {
                    Some(PauseReason::Timeout) => t!("macro.timeout").into_owned(),
                    Some(PauseReason::ExitStatus(code)) => {
                        format!("{}: {code}", t!("macro.exitStatus"))
                    }
                    _ => t!("macro.paused").into_owned(),
                };
                bar = bar.child(div().text_color(rgb(palette.warning)).child(label));
            }
        }
        let running_scripts = self
            .commands
            .scripts
            .runs
            .iter()
            .filter(|run| !run.finished)
            .count();
        if running_scripts > 0 || self.commands.scripts.ui.batch.is_some() {
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(t!("automation.activeScripts", count = running_scripts))
                    .child(
                        button("automation-active-runs", t!("script.runs"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.open_terminal_scripts(cx))),
                    ),
            );
        }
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
