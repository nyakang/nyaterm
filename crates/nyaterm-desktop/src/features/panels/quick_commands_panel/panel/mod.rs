use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use std::{borrow::Cow, cell::RefCell, rc::Rc};

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent,
    MouseButton, SharedString, Window, anchored, deferred, div, point, prelude::*, px, rgb, svg,
    uniform_list,
};

use super::super::quick_command_category_options;
use crate::features::{
    NyaTermApp, text_inputs::TextInputSetup, view_widgets::APP_OVERLAY_PRIORITY,
};
use crate::models::{QuickCommandSortMode, QuickCommandViewMode};
use crate::widgets::small_button;
use nyaterm_core::quick_command_list::filtered_quick_command_indices;
use nyaterm_ui::{NyaContextMenu, NyaIconButton, NyaScrollable, NyaSearchInput};

mod command_bar;
mod rows;
mod sidebar;
mod sidebar_tree;

#[cfg(test)]
mod tests;

use nyaterm_commands_gpui::drag::{
    QuickCommandDragKind, QuickCommandDragPayload, QuickCommandDragPreview,
};

#[derive(Clone, Copy)]
struct QuickCommandToolbarContext {
    palette: crate::theme::ThemePalette,
    popover_bg: gpui::Rgba,
}

struct QuickCommandAiPopoverConfig {
    open: bool,
    prompt: String,
    prompt_input: AnyElement,
    button_label: Cow<'static, str>,
    generate_label: Cow<'static, str>,
}

impl NyaTermApp {
    pub(in crate::features) fn quick_commands_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let commands = self.commands.quick_commands_snapshot();
        let filtered_commands = filtered_quick_command_indices(
            &commands,
            self.commands.quick_command_categories(),
            self.commands.quick_search_draft(),
            self.commands.quick_selected_category(),
            self.commands.quick_sort_mode(),
        );
        let total_commands = self.commands.quick_commands().len();
        let visible_commands = filtered_commands.len();
        let categories = quick_command_category_options(
            self.commands.quick_commands(),
            self.commands.quick_command_categories(),
            t!("quickCommands.allCategories"),
            t!("quickCommands.uncategorized"),
        );
        let palette = self.theme_palette();
        let popover_bg = self.shell_surface_color(palette.surface);
        let toolbar_context = QuickCommandToolbarContext {
            palette,
            popover_bg,
        };
        let search_field = self.quick_command_search_input(cx);
        let is_searching = !self.commands.quick_search_draft().trim().is_empty();
        let ai_prompt_draft = self.commands.quick_ai_prompt_draft().to_owned();
        let ai_prompt_input = self
            .text_input_box(
                "quick-command.ai-prompt",
                &ai_prompt_draft,
                TextInputSetup::placeholder(t!("ai.placeholder")),
                cx,
            )
            .into_any_element();
        // Tauri shows a clear button inside the box while a query is present. It
        // clears only the query; Escape below still drops the category filter too.
        let clear_search = is_searching.then(|| {
            div()
                .id(SharedString::from("quick-command-search-clear"))
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SMALL)
                .cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
                .child(
                    svg()
                        .size(px(11.))
                        .flex_none()
                        .path("icons/close.svg")
                        .text_color(rgb(palette.text_dimmed)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.commands.clear_quick_search(cx);
                    cx.notify();
                }))
                .into_any_element()
        });

        let category_sidebar = self.quick_command_category_sidebar(categories, palette, cx);
        let view_mode = self.commands.quick_view_mode();
        let row_scroll = self.commands.quick_row_scroll().clone();
        // Row pitch for the virtualized modes: Tauri's row height plus its gap-1.5.
        let logical_row_height = match view_mode {
            QuickCommandViewMode::Compact => 38.,
            QuickCommandViewMode::List
            | QuickCommandViewMode::Tile
            | QuickCommandViewMode::CommandBar
            | QuickCommandViewMode::Sidebar => 50.,
        };
        // The pane owns one menu; capture resets its target before a row aims it.
        let context_target = Rc::new(RefCell::new(None::<String>));
        let context_target_for_rows = context_target.clone();
        let context_target_for_reset = context_target.clone();
        let menu_app = cx.entity().downgrade();
        let rows = if filtered_commands.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .mt_8()
                        .mx_auto()
                        .w_full()
                        .max_w(px(384.))
                        .rounded(radius::CONTROL)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .p_4()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .line_height(gpui::rems(1.125))
                        .opacity(0.72)
                        .child(
                            svg()
                                .size(px(24.))
                                .flex_none()
                                .text_color(rgb(palette.text_muted))
                                .path("icons/conn/terminal.svg"),
                        )
                        .child(t!("quickCommands.noCommandsFound"))
                        .child(
                            div()
                                .debug_selector(|| "quick-command-empty-add".to_string())
                                .child(small_button(
                                    palette,
                                    "quick-command-empty-add",
                                    t!("quickCommands.addCommand"),
                                    cx.listener(|this, _, window, cx| {
                                        this.open_new_quick_command_editor(window, cx);
                                    }),
                                )),
                        ),
                )
                .into_any_element()
        } else if view_mode == QuickCommandViewMode::Tile {
            // Tauri lays tiles out with `flex flex-wrap`: chips keep their content
            // width and wrap when the row fills. That cannot be expressed as
            // uniform_list rows without guessing how many chips fit, and a wrong
            // guess is exactly the ragged padding this replaces.
            let tiles = self.quick_command_items(
                &filtered_commands
                    .iter()
                    .map(|&i| &commands[i])
                    .collect::<Vec<_>>(),
                palette,
                &context_target_for_rows,
                cx,
            );
            div()
                .id(SharedString::from("quick-command-tiles-scroll"))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_wrap()
                .content_start()
                .gap(px(6.))
                .children(tiles)
                // In-flow container, so it owns its own bar; `quick_row_scroll` is a
                // UniformListScrollHandle that only uniform_list can drive.
                .overflow_y_scrollbar()
                .into_any_element()
        } else {
            let logical_row_count = filtered_commands.len();
            uniform_list(
                "quick-command-rows-scroll",
                logical_row_count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for index in range {
                        let Some(&command_index) = filtered_commands.get(index) else {
                            continue;
                        };
                        let command_items = this.quick_command_items(
                            &[&commands[command_index]],
                            palette,
                            &context_target_for_rows,
                            cx,
                        );
                        rows.push(
                            div()
                                .h(px(logical_row_height))
                                .w_full()
                                .flex_none()
                                .flex()
                                .items_start()
                                .children(command_items),
                        );
                    }
                    rows
                }),
            )
            .flex_1()
            .min_h_0()
            .track_scroll(&row_scroll)
            .into_any_element()
        };

        let modern = self.workspace_modern_chrome();
        // Tauri QuickCommands: PanelHeader-like strip with search + compact actions,
        // then category sidebar + command list (no page metrics cards).
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(self.shell_transparent_color(if modern {
                palette.modern_island_surface()
            } else {
                palette.surface
            }))
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px_2()
                    .border_b_1()
                    .border_color(if modern {
                        gpui::rgba(palette.divider_border_rgba())
                    } else {
                        rgb(palette.border)
                    })
                    .bg(self.shell_transparent_color(if modern {
                        palette.modern_island_surface()
                    } else {
                        palette.section_header
                    }))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("panel.quickCommands")),
                    )
                    .when(total_commands > 0, |this| {
                        this.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .child(if visible_commands == total_commands {
                                    total_commands.to_string()
                                } else {
                                    format!("{visible_commands}/{total_commands}")
                                }),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(px(144.))
                            .h(px(28.))
                            .rounded(radius::CONTROL)
                            .bg(rgb(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.close_quick_command_toolbar_popovers();
                                    cx.notify();
                                }),
                            )
                            .child(
                                NyaSearchInput::new("quick-command-search-input", &search_field)
                                    .compact()
                                    .bare()
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if event.keystroke.key == "escape" {
                                                cx.stop_propagation();
                                                this.commands.clear_quick_filters(cx);
                                                this.sync_quick_command_selected_category(cx);
                                                this.shell.set_status(
                                                    "quick command filters cleared".to_string(),
                                                );
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .map(|input| match clear_search {
                                        Some(clear) => input.trailing(clear),
                                        None => input,
                                    }),
                            ),
                    )
                    .child(quick_command_toolbar_divider(palette))
                    .child(quick_command_sort_menu_button_with_id(
                        "quick-command-sort",
                        self.commands.quick_sort_mode(),
                        cx,
                    ))
                    .child(quick_command_view_menu_button_with_id(
                        "quick-command-view",
                        self.commands.quick_view_mode(),
                        cx,
                    ))
                    .child(quick_command_toolbar_divider(palette))
                    .when(self.commands.staged_send_progress().is_some(), |toolbar| {
                        toolbar
                            .child(quick_command_toolbar_icon_button(
                                palette,
                                "quick-command-stop",
                                "icons/session/stop.svg",
                                false,
                                t!("serialSend.stop"),
                                cx.listener(|this, _, _, cx| this.stop_quick_command_sends(cx)),
                            ))
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .child(t!(
                                        "serialSend.shellProgressCompleted",
                                        count = self
                                            .commands
                                            .staged_send_progress()
                                            .unwrap_or_default()
                                    )),
                            )
                    })
                    .child(quick_command_toolbar_icon_button(
                        palette,
                        "quick-command-add",
                        "icons/settings/plus.svg",
                        false,
                        t!("quickCommands.addCommand"),
                        cx.listener(|this, _, window, cx| {
                            this.close_quick_command_toolbar_popovers();
                            this.open_new_quick_command_editor(window, cx);
                        }),
                    ))
                    .child(quick_command_toolbar_icon_button(
                        palette,
                        "quick-command-import",
                        "icons/import.svg",
                        self.commands.quick_import_path_prompt().is_some(),
                        t!("quickCommands.import"),
                        cx.listener(|this, _, window, cx| {
                            this.close_quick_command_toolbar_popovers();
                            this.open_quick_command_import_dialog(window, cx);
                        }),
                    ))
                    .child(quick_command_toolbar_icon_button(
                        palette,
                        "quick-command-export",
                        "icons/menu/export.svg",
                        false,
                        t!("quickCommands.export"),
                        cx.listener(|this, _, _, cx| {
                            this.close_quick_command_toolbar_popovers();
                            this.prompt_quick_command_export(cx);
                        }),
                    ))
                    .child(
                        NyaIconButton::new("quick-command-clear-all", "icons/settings/trash.svg")
                            .size(px(24.))
                            .icon_size(px(15.))
                            .color(rgb(palette.text_muted))
                            .tooltip(t!("quickCommands.clearAllTitle"))
                            .disabled(!self.commands.can_clear_quick_commands())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_clear_quick_commands_confirm(window, cx);
                            })),
                    )
                    .child(quick_command_toolbar_divider(palette))
                    .child(
                        NyaIconButton::new("terminal-macros-open", "icons/file/terminal.svg")
                            .size(px(24.))
                            .icon_size(px(15.))
                            .color(rgb(palette.text_muted))
                            .tooltip(t!("automation.title"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_quick_command_toolbar_popovers();
                                this.open_terminal_macros(cx);
                            })),
                    )
                    .child(quick_command_ai_popover_button(
                        toolbar_context,
                        QuickCommandAiPopoverConfig {
                            open: self.commands.quick_ai_popover_is_open(),
                            prompt: ai_prompt_draft,
                            prompt_input: ai_prompt_input,
                            button_label: t!("ai.generateCommand"),
                            generate_label: t!("ai.generate"),
                        },
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let changed = this.commands.close_quick_toolbar_popovers();
                            if changed {
                                cx.notify();
                            }
                        }),
                    )
                    .child(category_sidebar)
                    .child(
                        NyaContextMenu::new_dynamic(
                            div()
                                .id("quick-command-pane")
                                .debug_selector(|| "quick-command-pane".to_string())
                                .capture_any_mouse_down(move |event, _, _| {
                                    if event.button == MouseButton::Right {
                                        *context_target_for_reset.borrow_mut() = None;
                                    }
                                })
                                .min_w_0()
                                .flex_1()
                                .min_h_0()
                                .h_full()
                                .p(px(6.))
                                .relative()
                                .flex()
                                .flex_col()
                                .child(rows)
                                // Tile mode scrolls in-flow with its own bar; attaching this
                                // one too would paint a second, idle track on the same edge.
                                .when(view_mode != QuickCommandViewMode::Tile, |this| {
                                    this.vertical_scrollbar(&row_scroll)
                                }),
                            move |_, cx| {
                                menu_app
                                    .update(cx, |app, cx| {
                                        app.quick_command_context_menu_items(
                                            context_target.borrow().clone(),
                                            cx,
                                        )
                                    })
                                    .unwrap_or_default()
                            },
                        )
                        .min_width(px(rows::QUICK_COMMAND_MENU_WIDTH)),
                    ),
            )
    }
}

pub(super) fn quick_command_sort_menu_button_with_id(
    id: &'static str,
    current: QuickCommandSortMode,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let app = cx.weak_entity();
    nyaterm_commands_gpui::menus::sort_menu(id, current, move |mode, _, cx| {
        app.update(cx, |app, cx| app.set_quick_command_sort_mode(mode, cx))
            .ok();
    })
}
pub(super) fn quick_command_view_menu_button_with_id(
    id: &'static str,
    current: QuickCommandViewMode,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let app = cx.weak_entity();
    nyaterm_commands_gpui::menus::view_menu(id, current, move |mode, window, cx| {
        app.update(cx, |app, cx| {
            app.set_quick_command_view_mode_in_window(mode, window, cx)
        })
        .ok();
    })
}
fn quick_command_ai_popover_button(
    context: QuickCommandToolbarContext,
    config: QuickCommandAiPopoverConfig,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let QuickCommandToolbarContext {
        palette,
        popover_bg,
    } = context;
    let QuickCommandAiPopoverConfig {
        open,
        prompt,
        prompt_input,
        button_label,
        generate_label,
    } = config;
    let can_generate = !prompt.trim().is_empty();
    div()
        .relative()
        .child(quick_command_toolbar_icon_button(
            palette,
            "quick-command-ai",
            "icons/ai.svg",
            open,
            button_label.clone(),
            cx.listener(|this, _, window, cx| {
                this.toggle_quick_command_ai_popover(window, cx);
            }),
        ))
        .when(open, |this| {
            // Deferred so the rows, which are the panel body and therefore paint
            // after this header, cannot cover the form; deferring also drops the
            // panel's `overflow_hidden` mask, so a short panel no longer clips it.
            // `anchored()` with no position anchors to this element's own layout
            // origin, and the offset restates the old `top: 28px; right: 0`
            // against the 24px-square trigger.
            this.child(
                deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .offset(point(px(24.), px(28.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .id(SharedString::from("quick-command-ai-popover"))
                                .occlude()
                                .w(px(320.))
                                .rounded(radius::CONTROL)
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(popover_bg)
                                .shadow_lg()
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .font_weight(FontWeight(600.))
                                        .text_color(rgb(palette.text))
                                        .child(button_label),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from("quick-command-ai-input"))
                                        .on_key_down(cx.listener(
                                            |this, event: &KeyDownEvent, window, cx| {
                                                if this.handle_quick_command_ai_prompt_key_down(
                                                    event, window, cx,
                                                ) {
                                                    cx.stop_propagation();
                                                }
                                            },
                                        ))
                                        .child(prompt_input),
                                )
                                .child(
                                    div().flex().justify_end().child(
                                        div()
                                            .id(SharedString::from("quick-command-ai-submit"))
                                            .h(px(24.))
                                            .px_2()
                                            .rounded(radius::CONTROL)
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .font_weight(FontWeight(600.))
                                            .text_color(if prompt.trim().is_empty() {
                                                rgb(palette.text_dimmed)
                                            } else {
                                                rgb(palette.text)
                                            })
                                            .bg(if prompt.trim().is_empty() {
                                                rgb(palette.input)
                                            } else {
                                                rgb(palette.hover)
                                            })
                                            .when(can_generate, |this| {
                                                this.cursor_pointer().hover(|this| {
                                                    this.bg(rgb(palette.surface_elevated))
                                                        .text_color(rgb(palette.text))
                                                })
                                            })
                                            .child(
                                                svg()
                                                    .size(px(13.))
                                                    .flex_none()
                                                    .path("icons/ai.svg")
                                                    .text_color(if prompt.trim().is_empty() {
                                                        rgb(palette.text_dimmed)
                                                    } else {
                                                        rgb(palette.text)
                                                    }),
                                            )
                                            .child(generate_label)
                                            .when(can_generate, |this| {
                                                this.on_click(cx.listener(|this, _, window, cx| {
                                                    this.submit_quick_command_ai_prompt(window, cx);
                                                }))
                                            }),
                                    ),
                                ),
                        ),
                )
                .with_priority(APP_OVERLAY_PRIORITY),
            )
        })
}

pub(super) fn quick_command_toolbar_icon_button(
    palette: crate::theme::ThemePalette,
    id: &'static str,
    icon_path: &'static str,
    active: bool,
    tooltip: impl Into<String>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::quick_command_toolbar_button(
        palette,
        id,
        icon_path,
        active,
        tooltip.into(),
    )
    .on_click(on_click)
}

pub(super) fn quick_command_toolbar_divider(
    palette: crate::theme::ThemePalette,
) -> impl IntoElement {
    div()
        .mx_1()
        .h(px(16.))
        .w(px(1.))
        .flex_none()
        .bg(rgb(palette.border))
}
