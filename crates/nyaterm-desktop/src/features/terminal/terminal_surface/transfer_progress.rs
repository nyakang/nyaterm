use gpui::{
    App, Context, FocusHandle, IntoElement, MouseButton, RenderOnce, WeakEntity, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_transport::ZmodemDirection;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaTooltip, presentation::progress_bar};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::pages::transfers::format_browser_file_size;
use crate::features::session::ZmodemProgressPresentation;
use crate::features::terminal::{TerminalShiftTab, TerminalTab};
use crate::theme::ThemePalette;

struct ProgressFocus {
    view: FocusHandle,
    cancel: FocusHandle,
}

/// Only focus survives redraws here; the transfer queue owns all progress and status.
#[derive(IntoElement)]
struct TransferProgress {
    app: WeakEntity<NyaTermApp>,
    session_id: String,
    progress: Option<ZmodemProgressPresentation>,
    terminal_focus: FocusHandle,
    palette: ThemePalette,
}

impl NyaTermApp {
    pub(super) fn terminal_transfer_progress(
        &self,
        session_id: &str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        TransferProgress {
            app: cx.weak_entity(),
            session_id: session_id.to_owned(),
            progress: self.zmodem_progress_presentation(session_id),
            terminal_focus: self.terminal.input.focus.clone(),
            palette: self.theme_palette(),
        }
    }
}

fn byte_size(bytes: u64) -> String {
    if bytes == 0 {
        "0 B".into()
    } else {
        format_browser_file_size(Some(bytes))
    }
}

fn progress_ratio(transferred: u64, total: Option<u64>) -> Option<f64> {
    total
        .filter(|total| *total > 0)
        .map(|total| transferred.min(total) as f64 / total as f64)
}

impl RenderOnce for TransferProgress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Keep these handles even in the first frame without a card so completion
        // can restore keyboard focus without stealing it from another control.
        let focus = window.use_keyed_state(
            format!("terminal-transfer-focus-{}", self.session_id),
            cx,
            |_, cx| ProgressFocus {
                view: cx.focus_handle(),
                cancel: cx.focus_handle(),
            },
        );
        let view_focus = focus.read(cx).view.clone();
        let cancel_focus = focus.read(cx).cancel.clone();
        let Some(progress) = self.progress else {
            if view_focus.is_focused(window) || cancel_focus.is_focused(window) {
                window.focus(&self.terminal_focus, cx);
            }
            return div().into_any_element();
        };
        if progress.cancelling && cancel_focus.is_focused(window) {
            window.focus(&self.terminal_focus, cx);
        }
        let palette = self.palette;
        let ratio = progress_ratio(progress.bytes_transferred, progress.total_bytes);
        let amount = match ratio.zip(progress.total_bytes) {
            Some((ratio, total)) => format!(
                "{} / {} · {:.0}%",
                byte_size(progress.bytes_transferred),
                byte_size(total),
                ratio * 100.
            ),
            None => format!(
                "{} · {}",
                byte_size(progress.bytes_transferred),
                t!("zmodem.unknownSize")
            ),
        };
        let speed = format!(
            "{}/s",
            byte_size(progress.speed_bytes_per_sec.max(0.) as u64)
        );
        let title = format!(
            "{} {}",
            match progress.direction {
                ZmodemDirection::Upload => "↑",
                ZmodemDirection::Download => "↓",
            },
            progress.file_name
        );
        let tooltip = progress.file_name.clone();
        let view_app = self.app.clone();
        let view_session = self.session_id.clone();
        let view_job = progress.job_id.clone();
        let view_terminal_focus = self.terminal_focus.clone();
        let cancel_app = self.app;
        let cancel_session = self.session_id.clone();
        let cancel_job = progress.job_id;
        let cancel_terminal_focus = self.terminal_focus.clone();
        let escape_focus = self.terminal_focus;
        div()
            .id(format!("terminal-zmodem-progress-{}", self.session_id))
            .debug_selector(|| format!("terminal-zmodem-progress-{}", self.session_id))
            .absolute()
            .occlude()
            .right(px(12.))
            .bottom(px(12.))
            .w(px(320.))
            .max_w(gpui::relative(0.8))
            .min_w_0()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.text))
            .shadow_lg()
            .px_3()
            .py_2()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_action(|_: &TerminalTab, window, cx| window.focus_next(cx))
            .on_action(|_: &TerminalShiftTab, window, cx| window.focus_prev(cx))
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    window.focus(&escape_focus, cx);
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id(format!("terminal-transfer-name-{}", self.session_id))
                    .w_full()
                    .truncate()
                    .text_xs()
                    .child(title)
                    .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx)),
            )
            .child(
                div()
                    .mt_1()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(amount),
            )
            .when_some(ratio, |this, ratio| {
                this.child(div().mt_2().child(progress_bar(palette, ratio)))
            })
            .child(
                div()
                    .mt_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(speed),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(
                                NyaButton::new(
                                    format!("terminal-transfer-view-{}", self.session_id),
                                    t!("zmodem.viewTransfers"),
                                )
                                .small()
                                .variant(NyaButtonVariant::Ghost)
                                .track_focus(&view_focus)
                                .on_click(move |_, window, cx| {
                                    let _ = view_app.update(cx, |app, cx| {
                                        app.reveal_transfer_panel(&view_session, &view_job, cx)
                                    });
                                    if view_focus.is_focused(window) {
                                        window.focus(&view_terminal_focus, cx);
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                NyaButton::new(
                                    format!("terminal-transfer-cancel-{}", self.session_id),
                                    if progress.cancelling {
                                        t!("zmodem.cancelling")
                                    } else {
                                        t!("zmodem.cancel")
                                    },
                                )
                                .small()
                                .variant(NyaButtonVariant::Ghost)
                                .track_focus(&cancel_focus)
                                .disabled(progress.cancelling)
                                .on_click(move |_, window, cx| {
                                    let _ = cancel_app.update(cx, |app, cx| {
                                        app.cancel_zmodem_job(&cancel_session, &cancel_job, cx)
                                    });
                                    if cancel_focus.is_focused(window) {
                                        window.focus(&cancel_terminal_focus, cx);
                                    }
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{byte_size, progress_ratio};
    use crate::features::NyaTermApp;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{TransferJobKind, TransferJobState, TransferJobStatus};
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{
        Context, Entity, IntoElement, MouseButton, Render, TestAppContext, Window, div, prelude::*,
        px,
    };
    use nyaterm_files::sftp_transfer_types::SftpTransferProgress;

    struct CardHost {
        app: Entity<NyaTermApp>,
        mouse_events: usize,
        other_focus: gpui::FocusHandle,
    }

    impl Render for CardHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let card = self.app.update(cx, |app, cx| {
                app.terminal_transfer_progress("b", cx).into_any_element()
            });
            div()
                .relative()
                .key_context(crate::features::terminal::TERMINAL_KEY_CONTEXT)
                .w(px(260.))
                .h(px(220.))
                .track_focus(self.app.read(cx).terminal.input_focus())
                .on_any_mouse_down(cx.listener(|host, _, _, _| host.mouse_events += 1))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|host, _, _, _| host.mouse_events += 1),
                )
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(|host, _, _, _| host.mouse_events += 1),
                )
                .on_mouse_up(
                    MouseButton::Middle,
                    cx.listener(|host, _, _, _| host.mouse_events += 1),
                )
                .on_scroll(cx.listener(|host, _, _, _| host.mouse_events += 1))
                .child(div().track_focus(&self.other_focus))
                .child(card)
        }
    }

    fn seed_card(app: &mut NyaTermApp, cx: &mut Context<NyaTermApp>) {
        let metadata = app.session.metadata("a").unwrap().clone();
        app.session.register_session_metadata("b", metadata);
        app.terminal
            .seed_session_view("b".into(), String::new(), "UTF-8");
        app.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: "zmodem-test".into(),
            session_id: Some("b".into()),
            kind: TransferJobKind::ZmodemDownload {
                session_id: "b".into(),
                file_name: "a-very-long-file-name-which-must-be-truncated.bin".into(),
            },
            status: TransferJobStatus::Running,
            detail: String::new(),
            created_at_ms: 1,
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: Some(SftpTransferProgress {
                phase: None,
                remote_path: String::new(),
                local_path: "file.bin".into(),
                bytes_transferred: 5,
                total_bytes: Some(10),
                item_count_completed: None,
                item_count_total: None,
            }),
            control: None,
            speed: Default::default(),
        });
        app.sync_component_theme(cx);
    }

    #[gpui::test]
    fn card_keyboard_action_reveals_source_session_and_mouse_events_do_not_escape(
        cx: &mut TestAppContext,
    ) {
        let root = TestConfigDir::new("nyaterm-zmodem-card-navigation");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        cx.update(crate::features::terminal::init_key_bindings);
        let app = app_with_visible_local_session(cx, root.path(), "a");
        app.update(cx, seed_card);
        let (host, vcx) = cx.add_window_view(|window, cx| {
            cx.observe(&app, |_, _, cx| cx.notify()).detach();
            let focus = app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
            CardHost {
                app: app.clone(),
                mouse_events: 0,
                other_focus: cx.focus_handle(),
            }
        });
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
        let bounds = vcx.debug_bounds("terminal-zmodem-progress-b").unwrap();
        assert!(f32::from(bounds.size.width) <= 260. * 0.8 + 1.);
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            vcx.simulate_mouse_down(bounds.center(), button, Default::default());
            vcx.simulate_mouse_up(bounds.center(), button, Default::default());
        }
        assert_eq!(host.read_with(vcx, |host, _| host.mouse_events), 0);
        vcx.simulate_event(gpui::ScrollEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert_eq!(host.read_with(vcx, |host, _| host.mouse_events), 0);
        for _ in 0..2 {
            let view_focus = vcx.update(|window, cx| {
                let focus = app.read(cx).terminal.input_focus().clone();
                window.focus(&focus, cx);
                window.focus_next(cx);
                window.focused(cx).unwrap()
            });
            vcx.simulate_keystrokes("tab");
            vcx.update(|window, _| assert!(!view_focus.is_focused(window)));
            vcx.simulate_keystrokes("shift-tab");
            vcx.update(|window, _| assert!(view_focus.is_focused(window)));
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            vcx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            vcx.simulate_event(gpui::KeyUpEvent { keystroke });
            vcx.run_until_parked();
            app.read_with(vcx, |app, _| {
                assert_eq!(app.session.active_id(), Some("b"));
                assert_eq!(app.transfer.selected_transfer_job_id(), Some("zmodem-test"));
                assert!(app.transfer_browser_is_visible());
            });
            vcx.update(|window, cx| {
                assert!(app.read(cx).terminal.input_focus().is_focused(window));
                window.focus_next(cx);
            });
            vcx.simulate_keystrokes("escape");
            vcx.update(|window, cx| {
                assert!(app.read(cx).terminal.input_focus().is_focused(window));
            });
        }
    }

    #[gpui::test]
    fn card_completion_restores_only_its_own_focus(cx: &mut TestAppContext) {
        let root = TestConfigDir::new("nyaterm-zmodem-card-focus");
        let _cleanup = TestAppCleanup::new(cx);
        cx.update(nyaterm_ui::init_components);
        let app = app_with_visible_local_session(cx, root.path(), "a");
        app.update(cx, seed_card);
        let (host, vcx) = cx.add_window_view(|window, cx| {
            cx.observe(&app, |_, _, cx| cx.notify()).detach();
            let focus = app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
            CardHost {
                app: app.clone(),
                mouse_events: 0,
                other_focus: cx.focus_handle(),
            }
        });
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            window.focus_next(cx);
            assert!(!app.read(cx).terminal.input_focus().is_focused(window));
            app.update(cx, |app, cx| {
                app.transfer.transfer_job_mut("zmodem-test").unwrap().status =
                    TransferJobStatus::Completed;
                cx.notify();
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
        assert!(vcx.debug_bounds("terminal-zmodem-progress-b").is_none());
        vcx.update(|window, cx| {
            let other_focus = host.read(cx).other_focus.clone();
            window.focus(&other_focus, cx);
            app.update(cx, |app, cx| {
                app.transfer.transfer_job_mut("zmodem-test").unwrap().status =
                    TransferJobStatus::Running;
                cx.notify();
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(host.read(cx).other_focus.is_focused(window));
            app.update(cx, |app, cx| {
                app.transfer.transfer_job_mut("zmodem-test").unwrap().status =
                    TransferJobStatus::Failed;
                cx.notify();
            });
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(host.read(cx).other_focus.is_focused(window));
        });
    }

    #[test]
    fn progress_handles_unknown_empty_and_overreported_sizes() {
        assert_eq!(byte_size(0), "0 B");
        assert_eq!(progress_ratio(0, Some(10)), Some(0.));
        assert_eq!(progress_ratio(5, Some(10)), Some(0.5));
        assert_eq!(progress_ratio(u64::MAX, Some(10)), Some(1.));
        assert_eq!(progress_ratio(7, None), None);
        assert_eq!(progress_ratio(0, Some(0)), None);
    }
}
