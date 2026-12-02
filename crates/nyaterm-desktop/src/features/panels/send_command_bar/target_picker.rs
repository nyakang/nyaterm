use gpui::{Context, FontWeight, IntoElement, KeyDownEvent, div, prelude::*, px, rgb, rgba};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement,
    NyaScrollable, NyaTooltip,
};
use rust_i18n::t;

use super::state::SendCommandBarViewState;
use crate::features::NyaTermApp;
use crate::send_command::{SendCommandSelection, SendCommandTarget};

impl NyaTermApp {
    pub(super) fn send_command_target_picker(
        &mut self,
        state: &SendCommandBarViewState,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tab_id = state.send.tab_id;
        let palette = state.palette;
        let selection = match &state.send.target {
            SendCommandTarget::Sessions(selection) => Some(selection),
            _ => None,
        };
        let rows = &state.targets.rows;
        let empty_manual_selection = selection.is_some_and(|selected| selected.ids().is_empty());
        let label = state.target_summary.clone();
        let tooltip = state.target_tooltip.clone();

        let mut modes = vec![
            (
                SendCommandTarget::Current,
                t!("serialSend.currentSession").to_string(),
            ),
            (
                SendCommandTarget::AllSessions,
                t!("serialSend.allSessions").to_string(),
            ),
        ];
        modes.extend(state.group_targets.iter().map(|(id, name, count)| {
            (
                SendCommandTarget::Group(id.clone()),
                t!("serialSend.groupSession", name = name, count = count).to_string(),
            )
        }));

        let mut content = div()
            .id("send-command.target-content")
            .debug_selector(|| "send-command.target-content".into())
            .w(px(if state.send.viewport_width > 0. {
                (state.send.viewport_width - 16.).clamp(240., 352.)
            } else {
                352.
            }))
            .p(px(6.))
            .bg(rgb(palette.surface_elevated))
            .border_1()
            .border_color(rgb(palette.border))
            .rounded_md()
            .shadow_md()
            .text_color(rgb(palette.text))
            .flex()
            .flex_col()
            .gap(px(2.))
            .tab_group()
            .track_focus(self.send_command.target_picker_focus())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if this.send_command.active_id() != tab_id {
                    return;
                }
                if event.keystroke.key == "escape" {
                    this.send_command.set_target_picker_open(false);
                    window.focus(this.send_command.target_trigger_focus(), cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));

        for (index, (target, name)) in modes.into_iter().enumerate() {
            let is_active = state.send.target == target;
            let mut button = NyaButton::new(format!("send-command.target-mode-{index}"), name)
                .variant(NyaButtonVariant::Ghost)
                .height(px(28.))
                .text_size(px(12.))
                .full_width()
                .label_left()
                .selected(is_active)
                .disabled(state.is_sending)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.send_command.active_id() != tab_id {
                        return;
                    }
                    this.set_send_command_target(target.clone(), cx);
                    this.send_command.set_target_picker_open(false);
                    window.focus(this.send_command.target_trigger_focus(), cx);
                }));
            if is_active {
                button = button.content(nyaterm_ui::icons::mono_icon(
                    "icons/check.svg",
                    rgb(palette.primary).into(),
                    14.,
                ));
            }
            content = content.child(
                div()
                    .id(format!("send-command.target-mode-row-{index}"))
                    .child(button),
            );
        }

        content = content.child(div().h(px(1.)).mx_1().my(px(4.)).bg(rgb(palette.border)));

        let empty_selection = SendCommandSelection::default();
        let selection_value = selection.unwrap_or(&empty_selection);
        let selected_count =
            selection.map_or(state.target_count, |selection| selection.ids().len());
        let any_available = rows
            .iter()
            .any(|row| !row.closed && self.send_command_session_available(&row.id));

        content = content.child(
            div()
                .id("send-command.target-actions")
                .debug_selector(|| "send-command.target-actions".into())
                .h(px(24.))
                .w_full()
                .min_w_0()
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text_muted))
                                .child(t!("serialSend.chooseSessions")),
                        )
                        .when(selected_count > 0, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .px_1p5()
                                    .rounded(px(99.))
                                    .bg(rgb(palette.surface))
                                    .text_size(px(10.))
                                    .font_weight(FontWeight(600.))
                                    .text_color(rgb(palette.primary))
                                    .child(selected_count.to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            div()
                                .debug_selector(|| "send-command.target-all-action".into())
                                .child(
                                    NyaButton::new(
                                        "send-command.target-all",
                                        t!("serialSend.selectAllTargets"),
                                    )
                                    .variant(NyaButtonVariant::Ghost)
                                    .small()
                                    .compact()
                                    .height(px(22.))
                                    .disabled(state.is_sending || !any_available)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if this.send_command.active_id() != tab_id {
                                                return;
                                            }
                                            let mut selected = SendCommandSelection::default();
                                            for session in this.session.ordered_sessions() {
                                                if this.send_command_session_available(&session.id)
                                                {
                                                    selected.toggle(session.id, session.kind);
                                                }
                                            }
                                            this.set_send_command_target(
                                                SendCommandTarget::Sessions(selected),
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(|| "send-command.target-clear-action".into())
                                .child(
                                    NyaButton::new(
                                        "send-command.target-clear",
                                        t!("serialSend.clearTargets"),
                                    )
                                    .variant(NyaButtonVariant::Ghost)
                                    .small()
                                    .compact()
                                    .height(px(22.))
                                    .disabled(state.is_sending || selected_count == 0)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if this.send_command.active_id() != tab_id {
                                                return;
                                            }
                                            this.set_send_command_target(
                                                SendCommandTarget::Sessions(
                                                    SendCommandSelection::default(),
                                                ),
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        ),
                ),
        );

        let mut list = div()
            .id("send-command.target-list")
            .debug_selector(|| "send-command.target-list".into())
            .max_h(px(216.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt(px(2.));
        if rows.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .text_size(px(12.))
                    .child(t!("serialSend.noTarget")),
            );
        }
        let mut previous_group = None;
        for row in rows {
            if previous_group != Some(&row.group) {
                list = list.child(
                    div()
                        .px_2()
                        .pt_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text_muted))
                        .child(row.group.clone()),
                );
                previous_group = Some(&row.group);
            }
            let checked = if state.is_sending {
                row.selected
            } else if selection.is_some() {
                selection_value.contains(&row.id)
            } else {
                row.selected && row.available
            };
            let id = row.id.clone();
            let focus_id = id.clone();
            let hover_id = id.clone();
            let locate_id = id.clone();
            let kind = row.kind;
            let row_id = format!("send-command.target-row-{id}");
            let row_tip = format!("{}\n{}", row.label(), row.detail());
            let checkbox = NyaCheckbox::new(format!("send-command.target-{id}"))
                .menu_row()
                .label(row.label())
                .accessibility_label(row_tip.clone())
                .checked(checked)
                .disabled(state.is_sending || (!checked && !self.send_command_session_available(&id)))
                .on_focus_change(cx.listener(move |this, focused, _, cx| {
                    if this.send_command.active_id() == tab_id {
                        this.preview_send_command_target(&focus_id, *focused, true, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.send_command.active_id() != tab_id {
                        return;
                    }
                    let selected = matches!(this.send_command.target(), SendCommandTarget::Sessions(s) if s.contains(&id));
                    if selected || this.send_command_session_available(&id) {
                        // Editing a dynamic mode creates an explicit selection of
                        // its actual recipients, never its paused/excluded members.
                        if !matches!(this.send_command.target(), SendCommandTarget::Sessions(_)) {
                            let mut selection = SendCommandSelection::default();
                            for row in this.resolve_send_command_targets().rows {
                                if row.selected && row.available {
                                    selection.toggle(row.id, row.kind);
                                }
                            }
                            this.send_command.set_target(SendCommandTarget::Sessions(selection));
                        }
                        this.send_command.toggle_target_session(id.clone(), kind);
                        this.remember_send_command_targets();
                        cx.notify();
                    }
                }));
            let detail = row.detail();
            list = list.child(
                div()
                    .id(format!("send-command.target-container-{}", row.id))
                    .min_w_0()
                    .flex_none()
                    .tooltip(move |window, cx| NyaTooltip::new(row_tip.clone()).build(window, cx))
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        if this.send_command.active_id() == tab_id {
                            this.preview_send_command_target(&hover_id, *hovered, false, cx);
                        }
                    }))
                    .child(div().debug_selector(move || row_id.clone()).child(checkbox))
                    .child(
                        div()
                            .pl(px(30.))
                            .pr_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .text_size(px(10.))
                                    .text_color(rgb(palette.text_muted))
                                    .child(detail),
                            )
                            .when(!row.closed, |el| {
                                el.child(
                                    NyaButton::new(
                                        format!("send-command.locate-{}", row.id),
                                        t!("serialSend.targets.locate"),
                                    )
                                    .variant(NyaButtonVariant::Ghost)
                                    .small()
                                    .compact()
                                    .height(px(22.))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            if this.send_command.active_id() != tab_id
                                                || !this.session.has_session(&locate_id)
                                            {
                                                return;
                                            }
                                            // Only this explicit operation activates a session. Keep the keyboard in the picker.
                                            this.activate_workspace_pane(locate_id.clone(), cx);
                                            window
                                                .focus(this.send_command.target_picker_focus(), cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    ),
            );
        }
        content = content.child(list.overflow_y_scrollbar());

        let is_broadcast = state.is_broadcast;
        let broadcast_active = is_broadcast && state.target_count > 0;
        let trailing = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .when(broadcast_active, |row| {
                row.child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .rounded(px(99.))
                        .bg(rgba((palette.warning << 8) | 0x24))
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.warning))
                        .child(format!("×{}", state.target_count)),
                )
            })
            .child(nyaterm_ui::icons::mono_icon(
                "icons/chevron-down.svg",
                rgb(if broadcast_active {
                    palette.warning
                } else {
                    palette.text_muted
                })
                .into(),
                12.,
            ));
        let slot_width = if state.send.viewport_width > 0. && state.send.viewport_width < 520. {
            140.
        } else {
            match &state.send.target {
                SendCommandTarget::Current => 148.,
                SendCommandTarget::AllSessions => 168.,
                _ => 188.,
            }
        };
        let accessible_label = label.clone();
        let mut trigger_button = NyaButton::new("send-command.target-trigger", label)
            .icon(if is_broadcast {
                "icons/session/sync-input.svg"
            } else {
                "icons/settings/terminal.svg"
            })
            .input_surface()
            .full_width()
            .label_left()
            .content(trailing)
            .height(px(32.))
            .accessibility_label(accessible_label)
            .track_focus(self.send_command.target_trigger_focus())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.send_command.active_id() != tab_id {
                    return;
                }
                let open = !this.send_command.target_picker_open();
                this.send_command.set_target_picker_open(open);
                window.focus(
                    if open {
                        this.send_command.target_picker_focus()
                    } else {
                        this.send_command.target_trigger_focus()
                    },
                    cx,
                );
                cx.notify();
            }));
        if empty_manual_selection {
            trigger_button = trigger_button.text_color(rgb(palette.text_muted));
        } else if broadcast_active {
            trigger_button = trigger_button.text_color(rgb(palette.warning));
        }

        let trigger_tip: gpui::SharedString = tooltip.into();
        NyaPopover::new(
            tab_id.input_id("target-popover"),
            div()
                .id("send-command.target-trigger-slot")
                .debug_selector(|| "send-command.target-trigger-slot".into())
                .w(px(slot_width))
                .h(px(32.))
                .flex_none()
                .rounded(px(6.))
                .when(broadcast_active, |slot| {
                    slot.border_1()
                        .border_color(rgba((palette.warning << 8) | 0x80))
                })
                .tooltip(move |window, cx| {
                    NyaTooltip::new(trigger_tip.clone())
                        .compact()
                        .build(window, cx)
                })
                .child(trigger_button),
            content,
        )
        .appearance(false)
        .placement(NyaPopoverPlacement::Top)
        .align(NyaPopoverAlign::Start)
        .offset(px(4.))
        .trigger_click(false)
        .open(self.send_command.target_picker_open())
        .on_open_change(cx.listener(move |this, open, window, cx| {
            if this.send_command.active_id() != tab_id {
                return;
            }
            this.send_command.set_target_picker_open(*open);
            if !open {
                window.focus(this.send_command.target_trigger_focus(), cx);
            }
            cx.notify();
        }))
        .into_any_element()
    }
}
