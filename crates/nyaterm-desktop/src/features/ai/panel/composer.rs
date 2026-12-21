//! Prompt box, and the mode, agent, model and execution controls.

use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, SharedString, deferred, div,
    prelude::*, px, rgb, rgba,
};
use nyaterm_core::{AgentCommandExecutionMode, AiAgentKind, AiMode};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDropdownMenu, NyaInputShell, NyaMenuAnchor, NyaMenuItem,
    NyaScrollable, NyaSearchInput, NyaTabItem, NyaTabs,
};
use rust_i18n::t;

use super::components::{ai_send_button, execution_mode_label};
use super::layout::COMPOSER_HEIGHT_MAX;
use super::{
    AI_COMPOSER_RESIZE_HANDLE_ID, AiPanel, AiPanelSnapshot, ComposerPicker, ai_agent_status_badge,
};
use crate::features::view_widgets::{APP_OVERLAY_PRIORITY, horizontal_resize_handle_borderless};

const CONTROL_HEIGHT: f32 = 28.;

impl AiPanel {
    pub(super) fn ai_composer(
        &self,
        snapshot: &AiPanelSnapshot,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = snapshot.chrome.palette;
        let control_height = snapshot.chrome.metrics.text_height(CONTROL_HEIGHT, 1);
        let metrics = snapshot.chrome.metrics;
        let composer_padding = px(metrics.padding());
        let composer_gap = px(metrics.gap());
        let minimum = snapshot
            .prompt_input
            .read(cx)
            .textarea_min_height(cx)
            .unwrap_or(px(38.));
        let limits = self.composer_layout.limits_with_metrics(minimum, metrics);
        let scroll_context = limits
            .is_some_and(|limits| self.composer_layout.context_height + minimum > limits.editable);
        let paste_panel = cx.weak_entity();
        let prompt_input = NyaInputShell::new("ai.chat.prompt", &snapshot.prompt_input)
            .metrics(metrics)
            .multi_line()
            .on_paste(move |_, cx| {
                paste_panel.upgrade().is_some_and(|panel| {
                    panel.update(cx, |panel, cx| {
                        panel.with_app(cx, |app, cx| app.paste_ai_attachment(cx))
                    })
                })
            })
            .bare()
            .height_limits(
                px(snapshot.composer_min_height),
                limits.map_or(COMPOSER_HEIGHT_MAX, |limits| limits.prompt),
            )
            .gpui_context_menu([
                t!("menu.cut").into(),
                t!("menu.copy").into(),
                t!("menu.paste").into(),
                t!("menu.selectAll").into(),
            ]);
        // The multiline editor consumes movement and indentation actions before
        // the parent receives key events. Only a visible picker owns these keys.
        let picker_active = snapshot.enabled
            && !snapshot.running
            && snapshot.mention_open
            && !snapshot.mention_candidates.is_empty();
        let prompt_input = prompt_input
            .when(picker_active, |input| {
                input.on_vertical_navigation(cx.listener(|panel, down, _, cx| {
                    let key = if *down { "down" } else { "up" };
                    panel.with_app(cx, |app, cx| app.handle_ai_prompt_key(key, cx));
                }))
            })
            .when(
                picker_active && snapshot.picker != ComposerPicker::Sessions,
                |input| {
                    let panel = cx.entity();
                    input.on_completion_tab(move |_, cx| {
                        panel.update(cx, |panel, cx| {
                            panel.with_app(cx, |app, cx| app.handle_ai_prompt_key("tab", cx))
                        })
                    })
                },
            )
            .into_any_element();
        let model_search_input = snapshot.model_search_input.as_ref().map(|field| {
            NyaSearchInput::new("ai-model-search", field)
                .metrics(metrics)
                .into_any_element()
        });
        let composer_disabled = snapshot.history_pending || !snapshot.enabled;
        let send_disabled = !snapshot.running
            && (snapshot.history_pending
                || !snapshot.enabled
                || (!snapshot.external_agent && !snapshot.selected_model_exists)
                || !snapshot.attachments_ready
                || (snapshot.prompt_draft.trim().is_empty() && snapshot.attachments.is_empty()));

        let available = self
            .composer_layout
            .toolbar
            .map_or(px(0.), |bar| bar.modes.size.width);
        let mode_controls = self.ai_mode_controls(snapshot, available, window, cx);
        let model_control = if snapshot.external_agent {
            ai_agent_status_badge(snapshot).into_any_element()
        } else {
            self.ai_model_selector(snapshot, cx).into_any_element()
        };
        let attachment = NyaDropdownMenu::new("ai-add-attachment")
            .icon("icons/plus.svg")
            .tooltip(t!("ai.attachFile"))
            .disabled(composer_disabled || snapshot.running)
            .anchor(NyaMenuAnchor::BottomLeft)
            .on_trigger(cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, _| app.ai.close_transient_menus());
            }))
            .items(
                [false, true]
                    .into_iter()
                    .map(|images| {
                        NyaMenuItem::action(if images {
                            t!("ai.attachImage")
                        } else {
                            t!("ai.attachFile")
                        })
                        .disabled(composer_disabled || snapshot.running)
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| app.pick_ai_attachments(images, cx));
                        }))
                    })
                    .collect::<Vec<_>>(),
            )
            .into_any_element();
        let mention = NyaButton::new("ai-mention-session", "@")
            .small()
            .compact()
            .height(px(control_height))
            .width(px(control_height))
            .variant(NyaButtonVariant::Ghost)
            .tooltip(t!("ai.context.addTarget"))
            .disabled(composer_disabled || snapshot.running)
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    app.ai.close_transient_menus();
                    // Session completion operates on the trailing token only.
                    // Reopen a dismissed query without appending a second '@'.
                    let mut draft = app.ai.chat_prompt_draft().to_owned();
                    if draft
                        .rsplit_once('@')
                        .is_none_or(|(_, query)| query.contains(char::is_whitespace))
                    {
                        draft.push('@');
                    }
                    app.set_ai_prompt_draft(draft, cx);
                    if let Some(input) = app.existing_text_input("ai.chat.prompt") {
                        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
                    }
                });
            }));
        let actions = nyaterm_ai_gpui::composer::controls(
            attachment,
            div()
                .debug_selector(|| "ai-mention-control".to_string())
                .flex_none()
                .child(mention)
                .into_any_element(),
            model_control,
            ai_send_button(palette, snapshot.running, send_disabled, cx).into_any_element(),
        );
        let toolbar_entity = cx.weak_entity();
        let footer = nyaterm_ai_gpui::composer::footer(
            palette,
            actions.into_any_element(),
            mode_controls,
            move |toolbar, cx| {
                let Some(panel) = toolbar_entity.upgrade() else {
                    return;
                };
                if panel.read(cx).composer_layout.toolbar == Some(toolbar) {
                    return;
                }
                cx.defer(move |cx| {
                    panel.update(cx, |panel, cx| {
                        panel.composer_layout.toolbar = Some(toolbar);
                        cx.notify();
                    });
                });
            },
        );
        let footer = div()
            .relative()
            .w_full()
            .flex_none()
            .child(footer)
            .when_some(self.composer_layout.toolbar, |row, toolbar| {
                let menu = if snapshot.discovery_menu_open {
                    self.ai_model_menu(
                        snapshot,
                        snapshot.selected_model_id.clone(),
                        model_search_input,
                        cx,
                    )
                    .into_any_element()
                } else if snapshot.reasoning_menu_open {
                    self.ai_reasoning_menu(snapshot, cx)
                } else if snapshot.execution_menu_open {
                    self.ai_execution_mode_menu(snapshot, cx).into_any_element()
                } else {
                    return row;
                };
                let (left, bottom, width) = toolbar.menu_position(snapshot.execution_menu_open);
                // Keep the menu above deferred resize handles and inside the toolbar edges.
                row.child(
                    deferred(
                        div()
                            .absolute()
                            .bottom(bottom)
                            .left(left)
                            .w(width)
                            .child(menu),
                    )
                    .with_priority(APP_OVERLAY_PRIORITY),
                )
            });
        let prompt_index = usize::from(snapshot.quoted_text.is_some())
            + usize::from(!snapshot.note_refs.is_empty())
            + usize::from(!snapshot.target_sessions.is_empty())
            + usize::from(!snapshot.attachments.is_empty());
        let body_entity = cx.weak_entity();
        let editable = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(composer_gap)
            .on_children_prepainted(move |bounds, _, cx| {
                let Some(panel) = body_entity.upgrade() else {
                    return;
                };
                let prompt_height = bounds[prompt_index].size.height;
                let context_height = bounds
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != prompt_index)
                    .map(|(_, bounds)| bounds.size.height)
                    .sum::<gpui::Pixels>()
                    + composer_gap * bounds.len().saturating_sub(1) as f32;
                let layout = panel.read(cx).composer_layout;
                if (layout.context_height - context_height).abs() <= px(0.5)
                    && (layout.prompt_height - prompt_height).abs() <= px(0.5)
                {
                    return;
                }
                cx.defer(move |cx| {
                    panel.update(cx, |panel, cx| {
                        let layout = panel.composer_layout;
                        if (layout.context_height - context_height).abs() <= px(0.5)
                            && (layout.prompt_height - prompt_height).abs() <= px(0.5)
                        {
                            return;
                        }
                        panel.composer_layout.context_height = context_height;
                        panel.composer_layout.prompt_height = prompt_height;
                        cx.notify();
                    })
                });
            })
            .when(!snapshot.note_refs.is_empty(), |this| {
                this.child(div().flex().flex_wrap().gap_1().children(
                    snapshot.note_refs.iter().map(|(id, title)| {
                        let open = id.clone();
                        let remove = id.clone();
                        nyaterm_ai_gpui::knowledge::note_chip(
                            id,
                            title,
                            cx.listener(move |panel, _, _, cx| {
                                panel
                                    .with_app(cx, |app, cx| app.open_note_editor(open.clone(), cx));
                            }),
                            cx.listener(move |panel, _, _, cx| {
                                panel.with_app(cx, |app, cx| {
                                    app.ai.toggle_note_ref(remove.clone(), String::new());
                                    app.defer_ai_panel_snapshot_flush(cx);
                                });
                            }),
                        )
                    }),
                ))
            })
            .when_some(snapshot.quoted_text.clone(), |this, quoted_text| {
                this.child(self.ai_quote_bar(palette, quoted_text, cx))
            })
            .when(!snapshot.target_sessions.is_empty(), |this| {
                this.child(self.ai_extra_targets(snapshot, cx))
            })
            .when(!snapshot.attachments.is_empty(), |this| {
                this.child(
                    div().w_full().flex().flex_col().gap_1().children(
                        snapshot
                            .attachments
                            .iter()
                            .cloned()
                            .map(|item| self.attachment_card(snapshot, item, true, cx)),
                    ),
                )
            })
            .child(
                div()
                    .debug_selector(|| "ai-prompt".to_string())
                    .w_full()
                    .relative()
                    .flex_none()
                    .flex()
                    .when(composer_disabled, |this| this.opacity(0.56))
                    .on_key_down(cx.listener(|panel, event: &gpui::KeyDownEvent, _, cx| {
                        if panel.with_app(cx, |app, cx| app.handle_ai_prompt_key_down(event, cx)) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(div().min_w_0().flex_1().child(prompt_input))
                    .when(snapshot.mention_open && !scroll_context, |this| {
                        this.child(self.ai_mention_popover(snapshot, cx))
                    }),
            )
            .when(snapshot.file_action_ready, |this| {
                this.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.warning))
                        .child(t!("ai.fileActionReady")),
                )
            });
        let editable_viewport = div()
            .min_h_0()
            .min_w_0()
            .w_full()
            .when_some(limits, |this, limits| this.max_h(limits.editable))
            .child(editable);
        let editable_viewport = if scroll_context {
            editable_viewport.overflow_y_scrollbar().into_any_element()
        } else {
            editable_viewport.into_any_element()
        };
        // Keep the viewport's layout outside the wrapper's scroll-translated
        // content node; the footer and menus remain siblings of this shell.
        let editable_viewport = div()
            .debug_selector(|| "ai-composer-editable-viewport".to_string())
            .w_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .when_some(limits, |this, limits| this.max_h(limits.editable))
            .child(editable_viewport);

        div()
            .debug_selector(|| "ai-composer".to_string())
            .can_drop(|drag, _, _| drag.is::<gpui::ExternalPaths>())
            .on_drop(cx.listener(|panel, paths: &gpui::ExternalPaths, _, cx| {
                panel.with_app(cx, |app, cx| {
                    app.add_ai_attachment_paths(paths.paths().to_vec(), false, cx)
                });
            }))
            .on_key_down(
                cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape"
                        && panel.with_app(cx, |app, cx| {
                            if !app.ai.panel_execution_menu_is_open()
                                && !app.ai.discovery_menu_is_open()
                            {
                                return false;
                            }
                            app.ai.close_transient_menus();
                            app.defer_ai_panel_snapshot_flush(cx);
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                            true
                        })
                    {
                        cx.stop_propagation();
                    }
                }),
            )
            .relative()
            .flex_none()
            .p(composer_padding)
            .flex()
            .flex_col()
            .gap(composer_gap)
            .when_some(limits, |this, limits| this.max_h(limits.composer))
            .child(nyaterm_ai_gpui::composer::card(
                palette,
                snapshot
                    .prompt_input
                    .read(cx)
                    .component_focus_handle(cx)
                    .contains_focused(window, cx),
                editable_viewport.into_any_element(),
                footer.into_any_element(),
            ))
            .when(snapshot.mention_open && scroll_context, |this| {
                this.child(self.ai_mention_popover(snapshot, cx))
            })
            .into_any_element()
    }

    /// Top-edge strip that pins the prompt box taller for long drafts. It sits
    /// between the transcript and the composer like the transfer queue's
    /// divider, and the drag itself stays on the app through `with_app` for the
    /// same reason.
    pub(super) fn ai_composer_resize_handle(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = SharedString::from(AI_COMPOSER_RESIZE_HANDLE_ID);
        let hover_id = id.clone();
        let drag_id = id.clone();
        deferred(
            horizontal_resize_handle_borderless(
                snapshot.chrome.palette,
                snapshot.composer_resizing,
                snapshot.composer_handle_active,
            )
            .id(id.clone())
            .debug_selector(|| "ai-composer-resize-handle".to_string())
            .cursor_row_resize()
            .on_hover(cx.listener(move |panel, hovered: &bool, _, cx| {
                let hovered = *hovered;
                let hover_id = hover_id.clone();
                panel.with_app(cx, |app, cx| {
                    app.update_resize_handle_hover(hover_id, hovered, cx);
                });
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |panel, event: &MouseDownEvent, _, cx| {
                    let event = event.clone();
                    let drag_id = drag_id.clone();
                    let start_height = panel.composer_visible_height();
                    panel.with_app(cx, |app, cx| {
                        app.activate_resize_handle_immediately(drag_id, cx);
                        app.start_ai_composer_resize(&event, start_height, cx);
                    });
                }),
            ),
        )
    }

    fn ai_mode_controls(
        &self,
        snapshot: &AiPanelSnapshot,
        available: gpui::Pixels,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let metrics = snapshot.chrome.metrics;
        let restore = snapshot.last_agent_kind.clone();
        let tabs = NyaTabs::new("ai-work-mode-selector")
            .metrics(metrics)
            .item(NyaTabItem::new(t!("ai.modeAsk")))
            .item(NyaTabItem::new(t!("ai.modeAgent")))
            .selected_index(usize::from(snapshot.agent_mode))
            .on_select(cx.listener(move |panel, index: &usize, window, cx| {
                panel.with_app(cx, |app, cx| {
                    app.ai.close_transient_menus();
                    let (mode, kind) = if *index == 0 {
                        (AiMode::Ask, AiAgentKind::Nyaterm)
                    } else {
                        (AiMode::Agent, restore.clone())
                    };
                    if app.ai.chat_run_mode() != mode {
                        app.set_ai_run_mode(mode, kind, cx);
                    }
                    app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                });
            }));
        let label = execution_mode_label(&snapshot.command_execution_mode);
        let font_size = nyaterm_ui::typography::UI_CAPTION_REMS.to_pixels(window.rem_size());
        let run = window.text_style().to_run(label.len());
        let label_width = window
            .text_system()
            .shape_line(label.clone().into(), font_size, &[run], None)
            .width;
        let layout = nyaterm_ai_gpui::layout::ModeControls::fit(available, metrics, label_width);
        let mode = div()
            .debug_selector(|| "ai-work-mode-toggle".to_string())
            .w(layout.tabs)
            .min_w_0()
            .child(tabs.compact())
            .into_any_element();
        nyaterm_ai_gpui::composer::session_controls(
            mode,
            snapshot
                .agent_mode
                .then(|| self.ai_agent_kind_selector(snapshot, layout.runtime, cx)),
            snapshot
                .agent_mode
                .then(|| self.ai_execution_mode_chip(snapshot, label, layout.short_permission, cx)),
        )
        .into_any_element()
    }

    fn ai_agent_kind_selector(
        &self,
        snapshot: &AiPanelSnapshot,
        width: Option<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control_height = snapshot.chrome.metrics.text_height(CONTROL_HEIGHT, 1);
        let items = snapshot
            .agent_choices
            .clone()
            .into_iter()
            .map(|(kind, name, enabled)| {
                let selected =
                    nyaterm_core::ai::external_agents::same_agent(&snapshot.agent_kind, &kind);
                let label = if enabled {
                    name.to_string()
                } else {
                    format!("{name} · {}", t!("ai.agentKindDisabled"))
                };
                NyaMenuItem::action(label)
                    .checked(selected)
                    .disabled(!enabled)
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        let kind = kind.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.ai.close_transient_menus();
                            app.set_ai_run_mode(AiMode::Agent, kind, cx);
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                        });
                    }))
            })
            .collect::<Vec<_>>();
        let menu = NyaDropdownMenu::new("ai-agent-kind-selector");
        let menu = if width.is_some() {
            menu.select_trigger().label(snapshot.agent_label.clone())
        } else {
            menu.variant(NyaButtonVariant::Ghost)
                .icon("icons/chevron-down.svg")
        };
        div()
            .debug_selector(|| "ai-agent-kind-control".to_string())
            .h(px(control_height))
            .min_w_0()
            .w(width.unwrap_or(px(control_height)))
            .flex_none()
            .child(
                menu.anchor(NyaMenuAnchor::BottomLeft)
                    .on_trigger(cx.listener(|panel, _, _, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.ai.close_transient_menus();
                            app.defer_ai_panel_snapshot_flush(cx);
                        });
                    }))
                    .min_width(px(180.))
                    .tooltip(format!("{} · {}", t!("ai.agentKind"), snapshot.agent_label))
                    .items(items),
            )
            .into_any_element()
    }

    fn ai_execution_mode_chip(
        &self,
        snapshot: &AiPanelSnapshot,
        full_label: String,
        short: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = snapshot.chrome.palette;
        let control_height = snapshot.chrome.metrics.text_height(CONTROL_HEIGHT, 1);
        let mode = &snapshot.command_execution_mode;
        let icon = match mode {
            AgentCommandExecutionMode::Auto => "icons/ai/exec-auto.svg",
            AgentCommandExecutionMode::Smart => "icons/ai/exec-smart.svg",
            AgentCommandExecutionMode::ConfirmEach => "icons/ai/exec-confirm.svg",
        };
        let label = if short {
            t!(match mode {
                AgentCommandExecutionMode::ConfirmEach => "ai.executionShortConfirm",
                AgentCommandExecutionMode::Smart => "ai.executionShortSmart",
                AgentCommandExecutionMode::Auto => "ai.executionShortAuto",
            })
            .to_string()
        } else {
            full_label.clone()
        };
        let mut button = NyaButton::new("ai-execution-mode-chip", label)
            .metrics(snapshot.chrome.metrics)
            .small()
            .compact()
            .height(px(control_height))
            .icon(icon)
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .variant(NyaButtonVariant::Ghost)
            .selected(snapshot.execution_menu_open)
            .disabled(snapshot.running)
            .tooltip(format!(
                "{} · {}",
                t!("ai.agentCommandExecutionMode"),
                full_label
            ))
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    if !app.ai.toggle_execution_menu() {
                        app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                    }
                    app.defer_ai_panel_snapshot_flush(cx);
                });
            }));
        button = match mode {
            AgentCommandExecutionMode::ConfirmEach => button,
            AgentCommandExecutionMode::Smart => button.text_color(rgb(palette.link)),
            AgentCommandExecutionMode::Auto => button.text_color(rgb(palette.warning)),
        };
        div()
            .debug_selector(|| "ai-execution-mode-chip".to_string())
            .ml_auto()
            .flex_none()
            .rounded_md()
            .when(*mode == AgentCommandExecutionMode::Auto, |chip| {
                chip.bg(rgba((palette.warning << 8) | 0x20))
            })
            // The chip is part of its popover: keep its mouse-down away from
            // the outside-click handler so a second click closes the menu.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(button)
            .into_any_element()
    }
}
