use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    AnyElement, Bounds, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, Pixels,
    Window, canvas, div, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::QuickCommand;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaContextMenu, NyaDropdownMenu, NyaMenuItem, NyaSearchInput, NyaTooltip};

use super::super::super::{filtered_quick_commands, quick_command_category_options};

use super::rows::QUICK_COMMAND_MENU_WIDTH;
use super::{
    quick_command_toolbar_divider, quick_command_toolbar_icon_button,
    quick_command_view_menu_button_with_id,
};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

use nyaterm_commands_gpui::layout::{
    COMMAND_BAR_CHIP_GAP_PX, COMMAND_BAR_HEIGHT_PX, plan_command_bar_layout,
};

impl NyaTermApp {
    pub(in crate::features) fn quick_command_bar_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let card_surface = self.shell_surface_color(palette.surface);

        // Bar chips follow the selected category and sort mode (pinned first) without
        // applying an invisible search query; the popup search filters interactively.
        let bar_commands = filtered_quick_commands(
            self.commands.quick_commands(),
            self.commands.quick_command_categories(),
            "",
            self.commands.quick_selected_category(),
            self.commands.quick_sort_mode(),
        );
        let categories = quick_command_category_options(
            self.commands.quick_commands(),
            self.commands.quick_command_categories(),
            t!("quickCommands.allCategories"),
            t!("quickCommands.uncategorized"),
        );
        let selected_category_id = self.commands.quick_selected_category().to_string();
        let selected_category_label = categories
            .iter()
            .find(|option| option.id == selected_category_id)
            .map(|option| option.label.clone())
            .unwrap_or_else(|| t!("quickCommands.allCategories").to_string());

        let fallback_strip_width = {
            let (viewport_width, _) = self.shell.viewport_size();
            let left_w = if self.left_side_open() && !self.shell.panel_is_floating() {
                self.shell.left_panel_width()
            } else {
                0.0
            };
            let right_w = if self.right_side_open() && !self.shell.panel_is_floating() {
                self.shell.right_panel_width()
            } else {
                0.0
            };
            (viewport_width - left_w - right_w - 260.0).max(120.0)
        };
        let available_strip_width = self
            .commands
            .quick_command_bar_strip_width()
            .map(f32::from)
            .filter(|width| *width > 0.0)
            .unwrap_or(fallback_strip_width);

        let plan = plan_command_bar_layout(&bar_commands, available_strip_width);
        let visible_count = plan.visible_count;
        let overflow_count = bar_commands.len().saturating_sub(visible_count);

        let category_app = cx.entity().downgrade();
        let category_filtered = selected_category_id != "all";
        let category_trigger_content = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(
                svg()
                    .size(px(12.5))
                    .flex_none()
                    .path("icons/conn/folder.svg")
                    .text_color(if category_filtered {
                        rgb(palette.link)
                    } else {
                        rgb(palette.text_muted)
                    }),
            )
            .child(
                div()
                    .max_w(px(108.))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight(500.))
                    .text_color(if category_filtered {
                        rgb(palette.link)
                    } else {
                        rgb(palette.text)
                    })
                    .truncate()
                    .child(selected_category_label.clone()),
            )
            .child(
                svg()
                    .size(px(11.))
                    .flex_none()
                    .path("icons/chevron-down.svg")
                    .text_color(rgb(palette.text_dimmed)),
            );

        let category_dropdown = div().flex_none().child(
            NyaDropdownMenu::new("quick-command-bar-category")
                .content(category_trigger_content)
                .selected(category_filtered)
                .tooltip(selected_category_label)
                .min_width(px(200.))
                .max_height(px(320.))
                .scrollable(true)
                .items_dynamic(move |_, cx| {
                    category_app
                        .update(cx, |app, cx| {
                            let palette = app.theme_palette();
                            let selected_id = app.commands.quick_selected_category().to_string();
                            let options = quick_command_category_options(
                                app.commands.quick_commands(),
                                app.commands.quick_command_categories(),
                                t!("quickCommands.allCategories"),
                                t!("quickCommands.uncategorized"),
                            );
                            options
                                .into_iter()
                                .map(|option| {
                                    let id = option.id.clone();
                                    let checked = option.id == selected_id;
                                    NyaMenuItem::action(option.label)
                                        .checked(checked)
                                        .label_indent(px(option.depth as f32 * 12.))
                                        .status(option.count.to_string(), palette.text_dimmed)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_quick_command_category(id.clone(), cx);
                                        }))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                }),
        );

        let context_target = Rc::new(RefCell::new(None::<String>));
        let context_target_for_chips = context_target.clone();
        let context_target_for_reset = context_target.clone();
        let bar_menu_app = cx.entity().downgrade();

        let chips = self.command_panel_props(cx).quick_command_bar_chips(
            &bar_commands[..visible_count],
            plan.trailing_max_width,
            palette,
            card_surface,
            &context_target_for_chips,
        );

        let measure_app = cx.weak_entity();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let width = bounds.size.width;
                let app = measure_app.clone();
                cx.defer(move |cx| {
                    let _ = app.update(cx, |this, cx| {
                        if this.commands.set_quick_command_bar_strip_width(width) {
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        let popup_open = self.commands.quick_command_bar_popup_is_open();
        let trigger_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let trigger_bounds_for_probe = trigger_bounds.clone();
        let popup_element = popup_open.then(|| {
            self.quick_command_bar_overflow_popup(
                &bar_commands[visible_count..],
                overflow_count,
                trigger_bounds,
                palette,
                card_surface,
                cx,
            )
        });

        let overflow_or_search_trigger = if overflow_count > 0 {
            let tooltip_text = t!("quickCommands.moreCommands", count = overflow_count).to_string();
            div()
                .id("quick-command-bar-overflow")
                .debug_selector(|| "quick-command-bar-overflow".to_string())
                .h(px(26.))
                .px_2()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(if popup_open {
                    rgb(palette.link)
                } else {
                    rgba((palette.border << 8) | 0x66)
                })
                .bg(if popup_open {
                    rgba((palette.primary << 8) | 0x24)
                } else {
                    rgba((palette.surface_elevated << 8) | 0x4d)
                })
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(600.))
                .text_color(if popup_open {
                    rgb(palette.link)
                } else {
                    rgb(palette.text_muted)
                })
                .cursor_pointer()
                .hover(move |this| this.bg(rgb(palette.hover)).text_color(rgb(palette.text)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .tooltip(move |window, cx| NyaTooltip::new(tooltip_text.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_quick_command_bar_overflow_popup(window, cx);
                }))
                .child("»")
                .child(overflow_count.to_string())
                .into_any_element()
        } else {
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(quick_command_toolbar_icon_button(
                    palette,
                    "quick-command-bar-search",
                    "icons/fe/search.svg",
                    popup_open,
                    t!("quickCommands.search"),
                    cx.listener(|this, _, window, cx| {
                        this.toggle_quick_command_bar_overflow_popup(window, cx);
                    }),
                ))
                .into_any_element()
        };

        let bar_row = div()
            .id("quick-command-bar")
            .debug_selector(|| "quick-command-bar".to_string())
            .capture_any_mouse_down(move |event, _, _| {
                if event.button == MouseButton::Right {
                    *context_target_for_reset.borrow_mut() = None;
                }
            })
            .h(px(COMMAND_BAR_HEIGHT_PX))
            .w_full()
            .flex_none()
            .px_2()
            .border_t_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.section_header))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(category_dropdown)
            .child(quick_command_toolbar_divider(palette))
            .child(
                div()
                    .id("quick-command-bar-strip")
                    .debug_selector(|| "quick-command-bar-strip".to_string())
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(COMMAND_BAR_CHIP_GAP_PX))
                    .child(width_probe)
                    .when(bar_commands.is_empty(), |strip| {
                        strip.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .truncate()
                                .child(t!("quickCommands.noCommandsFound")),
                        )
                    })
                    .children(chips),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                trigger_bounds_for_probe.set(Some(bounds));
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(overflow_or_search_trigger)
                    .when_some(popup_element, |anchor_host, popup| {
                        // Zero-width anchor at the right edge of the trigger so
                        // `Anchor::BottomRight` always aligns with the trigger's right edge.
                        anchor_host.child(div().relative().w_0().h_0().child(popup))
                    }),
            )
            .child(quick_command_toolbar_divider(palette))
            .when(self.commands.staged_send_progress().is_some(), |bar| {
                bar.child(quick_command_toolbar_icon_button(
                    palette,
                    "quick-command-bar-stop",
                    "icons/session/stop.svg",
                    false,
                    t!("serialSend.stop"),
                    cx.listener(|this, _, _, cx| this.stop_quick_command_sends(cx)),
                ))
                .child(
                    div()
                        .flex_none()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!(
                            "serialSend.shellProgressCompleted",
                            count = self.commands.staged_send_progress().unwrap_or_default()
                        )),
                )
            })
            .child(quick_command_toolbar_icon_button(
                palette,
                "quick-command-bar-add",
                "icons/settings/plus.svg",
                false,
                t!("quickCommands.addCommand"),
                cx.listener(|this, _, window, cx| {
                    this.close_quick_command_toolbar_popovers();
                    this.open_new_quick_command_editor(window, cx);
                }),
            ))
            .child(quick_command_view_menu_button_with_id(
                "quick-command-bar-view",
                self.commands.quick_view_mode(),
                cx,
            ))
            .child(quick_command_toolbar_icon_button(
                palette,
                "quick-command-bar-close",
                "icons/window/close.svg",
                false,
                t!("common.close"),
                cx.listener(|this, _, window, cx| {
                    this.close_quick_command_bar(window, cx);
                }),
            ));

        NyaContextMenu::new_dynamic(bar_row, move |_, cx| {
            bar_menu_app
                .update(cx, |app, cx| {
                    app.quick_command_extended_context_menu_items(
                        context_target.borrow().clone(),
                        cx,
                    )
                })
                .unwrap_or_default()
        })
        .min_width(px(QUICK_COMMAND_MENU_WIDTH))
    }

    pub(in crate::features) fn toggle_quick_command_bar_overflow_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = self.commands.toggle_quick_command_bar_popup();
        if opened {
            self.focus_quick_command_search(window, cx);
        } else {
            self.focus_active_workspace_surface(window, cx);
        }
        cx.notify();
    }

    fn quick_command_bar_popup_commands(
        &self,
        overflow_slice: &[QuickCommand],
        overflow_count: usize,
    ) -> (String, Vec<QuickCommand>) {
        let search_draft = self.commands.quick_search_draft().trim();
        if search_draft.is_empty() && overflow_count > 0 {
            (
                t!("quickCommands.moreCommands", count = overflow_count).to_string(),
                overflow_slice.to_vec(),
            )
        } else {
            let matched = filtered_quick_commands(
                self.commands.quick_commands(),
                self.commands.quick_command_categories(),
                search_draft,
                self.commands.quick_selected_category(),
                self.commands.quick_sort_mode(),
            );
            let title = if search_draft.is_empty() {
                format!("{} · {}", t!("quickCommands.title"), matched.len())
            } else {
                format!(
                    "{} · {}/{}",
                    t!("quickCommands.title"),
                    matched.len(),
                    self.commands.quick_commands().len()
                )
            };
            (title, matched)
        }
    }

    fn quick_command_bar_overflow_popup(
        &mut self,
        overflow_slice: &[QuickCommand],
        overflow_count: usize,
        trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        palette: crate::theme::ThemePalette,
        popover_bg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (section_title, popup_commands) =
            self.quick_command_bar_popup_commands(overflow_slice, overflow_count);
        let popup_len = popup_commands.len();
        let highlight = self.commands.quick_command_bar_popup_highlight(popup_len);
        let highlighted_id = popup_commands.get(highlight).map(|cmd| cmd.id.clone());
        let popup_scroll = self.commands.quick_command_bar_popup_scroll().clone();

        let search_draft = self.commands.quick_search_draft().to_string();
        let search_field = self.text_input(
            "quick-command.search",
            &search_draft,
            TextInputSetup::placeholder(t!("quickCommands.search")),
            cx,
        );
        let clear_search = (!search_draft.trim().is_empty()).then(|| {
            div()
                .id("quick-command-bar-search-clear")
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |this| this.bg(rgb(palette.hover)))
                .child(
                    svg()
                        .size(px(11.))
                        .flex_none()
                        .path("icons/close.svg")
                        .text_color(rgb(palette.text_dimmed)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.commands.set_quick_search_draft(String::new());
                    this.reset_text_input("quick-command.search", "", cx);
                    cx.notify();
                }))
                .into_any_element()
        });

        let search_header = div()
            .p_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .child(
                div()
                    .h(px(28.))
                    .w_full()
                    .rounded_md()
                    .bg(rgb(palette.surface_elevated))
                    .flex()
                    .items_center()
                    .child(
                        NyaSearchInput::new("quick-command-bar-popup-search", &search_field)
                            .compact()
                            .bare()
                            .on_key_down(cx.listener(
                                move |this, event: &KeyDownEvent, window, cx| {
                                    this.handle_quick_command_bar_popup_key_down(
                                        event,
                                        popup_len,
                                        highlighted_id.as_deref(),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                            .map(|input| match clear_search {
                                Some(clear) => input.trailing(clear),
                                None => input,
                            }),
                    ),
            );

        let app = cx.weak_entity();
        self.command_panel_props(cx).overflow_popup(
            nyaterm_commands_gpui::overflow::OverflowProps {
                section_title,
                popup_commands,
                trigger_bounds,
                highlight,
                popup_scroll,
                palette,
                popover_bg,
                search_header: search_header.into_any_element(),
            },
            move |target, cx| {
                app.update(cx, |app, cx| {
                    app.quick_command_extended_context_menu_items(target, cx)
                })
                .unwrap_or_default()
            },
        )
    }
    fn handle_quick_command_bar_popup_key_down(
        &mut self,
        event: &KeyDownEvent,
        popup_len: usize,
        highlighted_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        match key {
            "down" | "up" => {
                cx.stop_propagation();
                if self
                    .commands
                    .move_quick_command_bar_popup_highlight(key == "down", popup_len)
                {
                    cx.notify();
                }
            }
            "enter" => {
                cx.stop_propagation();
                if let Some(id) = highlighted_id {
                    self.commands.close_quick_command_bar_popup();
                    self.run_quick_command_by_id(id.to_string(), cx);
                    self.focus_active_workspace_surface(window, cx);
                    cx.notify();
                }
            }
            "escape" => {
                cx.stop_propagation();
                if !self.commands.quick_search_draft().trim().is_empty() {
                    self.commands.set_quick_search_draft(String::new());
                    self.reset_text_input("quick-command.search", "", cx);
                } else {
                    self.commands.close_quick_command_bar_popup();
                    self.focus_active_workspace_surface(window, cx);
                }
                cx.notify();
            }
            _ => {}
        }
    }
}
