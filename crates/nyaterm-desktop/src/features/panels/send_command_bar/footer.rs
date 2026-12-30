use gpui::{Context, Focusable as _, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaDropdownMenu, NyaMenuItem, NyaTooltip,
};

use super::super::send_command_compact_tip;
use super::state::{SendCommandBarViewState, SendCommandDensity};
use crate::features::NyaTermApp;
use crate::send_command::SendCommandDataType;

impl NyaTermApp {
    pub(super) fn send_command_payload_menu(
        &self,
        state: &SendCommandBarViewState,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let tab_id = state.send.tab_id;
        let text_mode = state.send.data_type == SendCommandDataType::Text;
        let hex = state.send.hex.clone();
        let valid_utf8 = hex.read(cx).document().pending_nibble().is_none()
            && std::str::from_utf8(hex.read(cx).document().bytes()).is_ok();
        let conversion = if text_mode {
            NyaMenuItem::action(t!("serialSend.convertToHex"))
                .disabled(state.is_sending)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.send_command.active_id() != tab_id {
                        return;
                    }
                    if this.send_command.convert_to_hex(cx) {
                        let state = this.send_command.presentation(cx);
                        this.reset_text_input(
                            &this.send_command.input_id("interval"),
                            &state.interval_input,
                            cx,
                        );
                        window.focus(&state.hex.read(cx).focus_handle(cx), cx);
                        cx.notify();
                    }
                }))
        } else {
            NyaMenuItem::action(t!("serialSend.decodeUtf8"))
                .disabled(state.is_sending || !valid_utf8)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.send_command.active_id() != tab_id {
                        return;
                    }
                    if this.send_command.decode_utf8(cx).is_ok() {
                        let state = this.send_command.presentation(cx);
                        this.reset_text_input(
                            &this.send_command.input_id("draft"),
                            &state.draft,
                            cx,
                        );
                        this.reset_text_input(
                            &this.send_command.input_id("interval"),
                            &state.interval_input,
                            cx,
                        );
                        this.focus_text_input_if_present(
                            &this.send_command.input_id("draft"),
                            window,
                            cx,
                        );
                        cx.notify();
                    }
                }))
        };
        let mut menu = vec![conversion];
        if text_mode {
            let interpret_escapes = state.send.interpret_escapes;
            menu.push(
                NyaMenuItem::action(t!("dialog.interpretEscapes"))
                    .checked(interpret_escapes)
                    .tooltip(t!("dialog.escapeHint"))
                    .disabled(state.is_sending)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.send_command.active_id() == tab_id {
                            this.send_command.set_interpret_escapes(!interpret_escapes);
                            cx.notify();
                        }
                    })),
            );
        } else {
            menu.push(
                NyaMenuItem::action(t!("serialSend.pasteUtf8")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if this.send_command.active_id() != tab_id {
                            return;
                        }
                        if let Some(text) = cx
                            .read_clipboard(gpui::ClipboardKind::Standard)
                            .and_then(|item| item.text())
                        {
                            hex.update(cx, |hex, cx| hex.insert_bytes(text.as_bytes(), cx));
                        }
                        window.focus(&hex.read(cx).focus_handle(cx), cx);
                    },
                )),
            );
        }
        menu.push(
            NyaMenuItem::action(t!("serialSend.clearPayload"))
                .shortcut(if cfg!(target_os = "macos") {
                    "Cmd+L"
                } else {
                    "Ctrl+L"
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.send_command.active_id() != tab_id {
                        return;
                    }
                    this.send_command.clear_draft(cx);
                    if this.send_command.presentation(cx).data_type == SendCommandDataType::Text {
                        this.reset_text_input(&this.send_command.input_id("draft"), "", cx);
                    }
                    cx.notify();
                })),
        );
        menu
    }

    pub(super) fn send_command_bar_footer(
        &mut self,
        state: &SendCommandBarViewState,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tab_id = state.send.tab_id;
        let palette = state.palette;
        let active_sending = state.is_sending;
        let displayed_run = self.send_command.run_id();
        let tabs = self.send_command_tabs(state, cx);
        let compact = matches!(
            state.density,
            SendCommandDensity::Compact | SendCommandDensity::Minimal
        );
        let target_label = if compact {
            state.target_summary.clone()
        } else if state.is_sending {
            format!("{} · {}", state.target_summary, state.progress_label)
        } else if state.validation_error {
            format!("{} · {}", state.status, state.target_summary)
        } else {
            format!("{} · {}", state.target_summary, state.status)
        };
        let menu = self.send_command_payload_menu(state, cx);
        div()
            .id("send-command.footer")
            .debug_selector(|| "send-command.footer".into())
            .h(px(30.))
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .child(tabs)
            .when(
                !compact && self.send_command.tab_labels().len() > 1,
                |footer| {
                    footer.child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .flex_none()
                            .bg(rgb(palette.border)),
                    )
                },
            )
            .child(
                div()
                    .id("send-command.target-summary")
                    .debug_selector(|| "send-command.target-summary".into())
                    .min_w_0()
                    .flex_1()
                    .tooltip({
                        let tip = format!(
                            "{}\n{}",
                            state.target_tooltip,
                            if state.is_sending {
                                &state.progress_label
                            } else {
                                &state.status
                            }
                        );
                        move |window, cx| NyaTooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(
                        NyaButton::new("send-command.inspect-targets", target_label)
                            .variant(NyaButtonVariant::Ghost)
                            .text_color(rgb(if state.validation_error {
                                palette.danger
                            } else {
                                palette.text_muted
                            }))
                            .small()
                            .full_width()
                            .label_left()
                            .height(px(26.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.send_command.active_id() != tab_id {
                                    return;
                                }
                                this.send_command.set_target_picker_open(true);
                                window.focus(this.send_command.target_picker_focus(), cx);
                                cx.notify();
                            })),
                    ),
            )
            .when(
                state.is_sending && !compact && state.send.rounds > 0,
                |footer| {
                    footer.child(
                        div()
                            .w(px(64.))
                            .h(px(3.))
                            .flex_none()
                            .bg(rgb(palette.surface_elevated))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(state.progress_ratio))
                                    .bg(rgb(palette.accent)),
                            ),
                    )
                },
            )
            .child(send_command_compact_tip(
                tab_id.input_id("tools-tip"),
                t!("serialSend.payloadActions"),
                NyaDropdownMenu::new(tab_id.input_id("tools"))
                    .icon("icons/session/more.svg")
                    .items(menu),
            ))
            .child(
                div()
                    .id("send-command.clear-after-send-help")
                    .flex_none()
                    .when(compact, |el| {
                        el.tooltip(|window, cx| {
                            NyaTooltip::new(t!("serialSend.clearAfterSend"))
                                .compact()
                                .build(window, cx)
                        })
                    })
                    .child(
                        NyaCheckbox::new("send-command.clear-after-send")
                            .label(if compact {
                                "".into()
                            } else {
                                t!("serialSend.clearAfterSend")
                            })
                            .checked(self.settings.summary().ui_serial_send_clear_after_send)
                            .disabled(self.send_command.is_sending())
                            .on_click(cx.listener(move |this, enabled: &bool, _, cx| {
                                if this.send_command.active_id() != tab_id {
                                    return;
                                }
                                this.set_send_command_clear_after_send(*enabled, cx)
                            })),
                    ),
            )
            .child(
                send_command_compact_tip(
                    "bottom-command-send-tip",
                    state.action_hint.clone(),
                    NyaButton::new(
                        "bottom-command-send",
                        match (compact, active_sending) {
                            (true, _) => String::new(),
                            (false, true) => t!("serialSend.stop").to_string(),
                            (false, false) if state.is_broadcast && state.target_count > 1 => {
                                format!("{} ({})", t!("serialSend.send"), state.target_count)
                            }
                            (false, false) => t!("serialSend.send").to_string(),
                        },
                    )
                    .icon(if active_sending {
                        "icons/session/stop.svg"
                    } else {
                        "icons/send.svg"
                    })
                    .variant(if active_sending {
                        NyaButtonVariant::Danger
                    } else {
                        NyaButtonVariant::Primary
                    })
                    .small()
                    .height(px(26.))
                    .disabled(state.send_disabled)
                    .accessibility_label(state.action_hint.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.send_command.active_id() != tab_id {
                            return;
                        }
                        // A queued click on a Send button must not turn into
                        // a Stop action after a run starts on another event.
                        if let Some(run_id) = displayed_run {
                            if this.send_command.run_id() == Some(run_id) {
                                this.stop_send_command(cx);
                            }
                        } else if !this.send_command.active_is_sending() {
                            this.send_bottom_command(false, cx);
                        }
                    })),
                )
                .debug_selector(|| "bottom-command-send".into()),
            )
            .into_any_element()
    }
}
