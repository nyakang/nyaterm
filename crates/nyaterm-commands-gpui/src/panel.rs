use crate::components::{
    quick_command_icon_mark, quick_command_pin_mark, quick_command_single_line,
};
use crate::detail_card::{QuickCommandCardExecutionMode, quick_command_hover_card};
use crate::drag::{
    QuickCommandDragKind, QuickCommandDragPayload, QuickCommandDragPreview,
    QuickCommandDropPosition, QuickCommandDropTarget,
};
use crate::layout::COMMAND_BAR_CHIP_MAX_WIDTH_PX;
use crate::row_actions::{
    QuickCommandRowHandlers, QuickCommandRowPresentation, quick_command_row_actions,
};
use crate::view::QuickCommandViewMode;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, FontWeight, IntoElement, MouseButton,
    ScrollHandle, SharedString, Window, div, prelude::*, px, relative, rgb, rgba, svg,
};
use nyaterm_core::QuickCommand;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaHoverCard, NyaMenuItem, NyaPopoverAlign, NyaPopoverPlacement, NyaTooltip};
use std::{cell::RefCell, rc::Rc, time::Duration};

pub enum QuickCommandAction {
    Run(String),
    RunFromBar(String),
    RunFromOverflow(String),
    Highlight(usize, usize),
    Dismiss,
    Manage,
    Edit(String),
    Details(String, gpui::Point<gpui::Pixels>),
    Copy(String),
    CopyCurrent(String),
    Duplicate(String),
    SendToAll(String),
    Delete(String),
    TogglePin(String),
    Move(String, Option<String>),
    New,
    ClearHover(String),
    Hover(QuickCommandDropTarget),
    Drop(QuickCommandDragPayload, String),
}

pub type QuickCommandHandler = Rc<dyn Fn(QuickCommandAction, Option<&mut Window>, &mut App)>;

pub struct QuickCommandPanelProps {
    pub view_mode: QuickCommandViewMode,
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub modern: bool,
    pub drop_target: Option<QuickCommandDropTarget>,
    pub handler: QuickCommandHandler,
}

impl QuickCommandPanelProps {
    pub(crate) fn click<H: Fn(&ClickEvent) -> QuickCommandAction + 'static>(
        &self,
        action: H,
        stop: bool,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<H> {
        let handler = self.handler.clone();
        move |event, window, cx| {
            if stop {
                cx.stop_propagation();
            }
            handler(action(event), Some(window), cx);
        }
    }
    pub(crate) fn copy(&self) -> impl Fn(String, &mut App) + use<> {
        let handler = self.handler.clone();
        move |text, cx| handler(QuickCommandAction::Copy(text), None, cx)
    }

    fn drag_move(
        &self,
        id: String,
        horizontal: bool,
    ) -> impl Fn(&gpui::DragMoveEvent<QuickCommandDragPayload>, &mut Window, &mut App) + use<> {
        let handler = self.handler.clone();
        move |event, window, cx| {
            let payload = event.drag(cx);
            let action = if payload.kind != QuickCommandDragKind::Command
                || payload.id == id
                || !event.bounds.contains(&event.event.position)
            {
                QuickCommandAction::ClearHover(id.clone())
            } else {
                let after = if horizontal {
                    event.event.position.x >= event.bounds.origin.x + event.bounds.size.width / 2.
                } else {
                    event.event.position.y >= event.bounds.origin.y + event.bounds.size.height / 2.
                };
                QuickCommandAction::Hover(QuickCommandDropTarget {
                    id: id.clone(),
                    position: if after {
                        QuickCommandDropPosition::After
                    } else {
                        QuickCommandDropPosition::Before
                    },
                })
            };
            handler(action, Some(window), cx);
        }
    }

    fn drop_on(
        &self,
        id: String,
    ) -> impl Fn(&QuickCommandDragPayload, &mut Window, &mut App) + use<> {
        let handler = self.handler.clone();
        move |payload, window, cx| {
            handler(
                QuickCommandAction::Drop(payload.clone(), id.clone()),
                Some(window),
                cx,
            )
        }
    }
}

pub const QUICK_COMMAND_MENU_WIDTH: f32 = 148.;

/// Tauri wraps every command icon in a fixed square so that a color dot and a
/// brand glyph occupy the same slot and the label does not shift between the two.
pub fn quick_command_icon_slot(slot_px: f32, icon: impl IntoElement) -> impl IntoElement {
    div()
        .size(px(slot_px))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SidebarContextTarget {
    #[default]
    Blank,
    RealCategory(String),
    PseudoCategory,
    Command(String),
}

pub fn command_execution_badge_mode(command: &QuickCommand) -> QuickCommandCardExecutionMode {
    let execution_mode = if command.segmented_send.is_some() {
        "segmented"
    } else if command.execution_mode.as_deref() == Some("append") {
        "append"
    } else {
        "execute"
    };
    let badge_label = match execution_mode {
        "segmented" => t!("quickCommands.segmentedSendBadge"),
        "append" => t!("quickCommands.appendOnlyBadge"),
        _ => t!("quickCommands.executeImmediately"),
    };
    QuickCommandCardExecutionMode {
        append: execution_mode == "append",
        segmented: execution_mode == "segmented",
        label: badge_label,
    }
}

impl QuickCommandPanelProps {
    pub fn quick_command_items(
        &self,
        commands: &[&QuickCommand],
        palette: nyaterm_ui::ThemePalette,
        context_target: &Rc<RefCell<Option<String>>>,
        card_surface: gpui::Rgba,
        mut menu: impl FnMut(String) -> Vec<NyaMenuItem>,
    ) -> Vec<AnyElement> {
        let view_mode = self.view_mode;
        // Hover cards use the same wallpaper-aware surface as the detail popover.

        let mut items = Vec::with_capacity(commands.len());
        for &command in commands {
            let command_id = command.id.clone();
            let run_command_id = command.id.clone();
            let compact_click_command_id = command.id.clone();
            let list_header_command_id = command.id.clone();
            let detail_command_id = command.id.clone();
            let menu_items = menu(command.id.clone());
            let execution_mode = if command.segmented_send.is_some() {
                "segmented"
            } else if command.execution_mode.as_deref() == Some("append") {
                "append"
            } else {
                "execute"
            };
            let badge_label = match execution_mode {
                "segmented" => t!("quickCommands.segmentedSendBadge"),
                "append" => t!("quickCommands.appendOnlyBadge"),
                _ => t!("quickCommands.executeImmediately"),
            };
            let badge_mode = QuickCommandCardExecutionMode {
                append: execution_mode == "append",
                segmented: execution_mode == "segmented",
                label: badge_label.clone(),
            };
            // Flattened once per row: the preview lines are `.truncate()`d, and GPUI
            // still splits on newlines when wrapping is off.
            let command_preview = quick_command_single_line(&command.command);
            let command_item = match view_mode {
                QuickCommandViewMode::Tile => {
                    let modern = self.modern;
                    let trigger = div()
                        .id(SharedString::from(format!(
                            "quick-command-tile-{command_id}"
                        )))
                        .relative()
                        // Content-width chip in a wrapping row, like Tauri's
                        // `max-w-full shrink-0`: it never pads out to a grid cell, and
                        // only a chip wider than the row truncates.
                        .flex_none()
                        .max_w_full()
                        .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
                        .border_1()
                        .border_color(rgba(if modern {
                            palette.divider_border_rgba()
                        } else {
                            (palette.border << 8) | 0x59
                        }))
                        .bg(rgba(if modern {
                            (palette.surface_elevated << 8)
                                | if palette.is_dark() { 0x6b } else { 0x80 }
                        } else {
                            (palette.surface_elevated << 8) | 0x33
                        }))
                        .px_2p5()
                        .py(px(4.5))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .hover(move |this| {
                            let this = this.bg(rgba(
                                (palette.surface_elevated << 8)
                                    | if palette.is_dark() { 0xb0 } else { 0xcc },
                            ));
                            if modern {
                                this.border_color(rgba(palette.modern_rim_border_rgba()))
                            } else {
                                this
                            }
                        })
                        .on_click(self.click(
                            move |_| QuickCommandAction::Run(run_command_id.clone()),
                            false,
                        ))
                        .child(quick_command_icon_slot(
                            14.,
                            quick_command_icon_mark(
                                palette,
                                command.icon_tag.as_deref(),
                                command.color_tag.as_deref(),
                                12.,
                            ),
                        ))
                        .when(command.pinned.unwrap_or_default(), |this| {
                            this.child(quick_command_pin_mark(palette, 10.))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .font_weight(FontWeight(500.))
                                .text_color(rgb(palette.text))
                                .truncate()
                                .child(command.label.clone())
                                .when(command.shortcut.is_some(), |this| {
                                    this.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(command.shortcut.clone().unwrap_or_default()),
                                    )
                                }),
                        );
                    // GPUI tooltips use a passive native overlay; interactive copy and scroll
                    // controls must live in the hover card popup instead.
                    NyaHoverCard::new(
                        format!("quick-command-hover-{command_id}"),
                        trigger,
                        quick_command_hover_card(
                            palette,
                            card_surface,
                            command,
                            badge_mode.clone(),
                            self.copy(),
                        ),
                    )
                    .placement(NyaPopoverPlacement::Top)
                    .appearance(false)
                    .into_any_element()
                }
                QuickCommandViewMode::Compact => {
                    // Compact: send + details + more.
                    let actions = quick_command_row_actions(
                        palette,
                        QuickCommandRowPresentation {
                            command_id: &command_id,
                            show_badge: false,
                            execution_mode,
                            badge_label,
                        },
                        QuickCommandRowHandlers {
                            on_run: self.click(
                                move |_| QuickCommandAction::Run(run_command_id.clone()),
                                false,
                            ),
                            on_details: self.click(
                                move |event| {
                                    QuickCommandAction::Details(
                                        detail_command_id.clone(),
                                        event.position(),
                                    )
                                },
                                false,
                            ),
                            menu_items: menu_items.clone(),
                        },
                    );

                    div()
                        .id(SharedString::from(format!(
                            "quick-command-compact-{command_id}"
                        )))
                        .relative()
                        .h(px(self.metrics.form_control_height()))
                        .w_full()
                        .rounded_sm()
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .hover(move |this| this.bg(rgba((palette.surface_elevated << 8) | 0x73)))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "quick-command-compact-run-area-{command_id}"
                                )))
                                .min_w_0()
                                .flex_1()
                                .h_full()
                                .px(px(2.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .cursor_pointer()
                                .on_click(self.click(
                                    move |_| {
                                        QuickCommandAction::Run(compact_click_command_id.clone())
                                    },
                                    false,
                                ))
                                .child(quick_command_icon_slot(
                                    16.,
                                    quick_command_icon_mark(
                                        palette,
                                        command.icon_tag.as_deref(),
                                        command.color_tag.as_deref(),
                                        12.8,
                                    ),
                                ))
                                .when(command.pinned.unwrap_or_default(), |this| {
                                    this.child(quick_command_pin_mark(palette, 10.4))
                                })
                                .child(
                                    // Tauri `min-w-[4rem] max-w-[38%]`: the label grows
                                    // with the panel instead of stopping at a fixed
                                    // width and handing the rest to the command.
                                    div()
                                        .min_w(px(64.))
                                        .max_w(relative(0.38))
                                        .text_xs()
                                        .font_weight(FontWeight(500.))
                                        .text_color(rgb(palette.text))
                                        .truncate()
                                        .child(command.label.clone())
                                        .when(command.shortcut.is_some(), |this| {
                                            this.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(
                                                        command
                                                            .shortcut
                                                            .clone()
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .truncate()
                                        .child(command_preview.clone()),
                                ),
                        )
                        .child(actions)
                        .into_any_element()
                }
                QuickCommandViewMode::List
                | QuickCommandViewMode::CommandBar
                | QuickCommandViewMode::Sidebar => {
                    // Tauri list: badge + send + details + more.
                    let actions = quick_command_row_actions(
                        palette,
                        QuickCommandRowPresentation {
                            command_id: &command_id,
                            show_badge: true,
                            execution_mode,
                            badge_label,
                        },
                        QuickCommandRowHandlers {
                            on_run: self.click(
                                move |_| QuickCommandAction::Run(run_command_id.clone()),
                                false,
                            ),
                            on_details: self.click(
                                move |event| {
                                    QuickCommandAction::Details(
                                        detail_command_id.clone(),
                                        event.position(),
                                    )
                                },
                                false,
                            ),
                            menu_items: menu_items.clone(),
                        },
                    );

                    div()
                        .id(SharedString::from(format!(
                            "quick-command-list-{command_id}"
                        )))
                        .relative()
                        .min_h(px(44.))
                        .w_full()
                        .rounded_md()
                        .border_1()
                        .border_color(rgba((palette.border << 8) | 0x59))
                        .bg(rgba((palette.surface_elevated << 8) | 0x26))
                        .px_2()
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .hover(move |this| this.bg(rgba((palette.surface_elevated << 8) | 0x73)))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "quick-command-list-run-head-{command_id}"
                                )))
                                .min_w_0()
                                .flex_1()
                                .px_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .on_click(self.click(
                                    move |_| {
                                        QuickCommandAction::Run(list_header_command_id.clone())
                                    },
                                    false,
                                ))
                                .child(quick_command_icon_slot(
                                    16.,
                                    quick_command_icon_mark(
                                        palette,
                                        command.icon_tag.as_deref(),
                                        command.color_tag.as_deref(),
                                        14.4,
                                    ),
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            // The pin sits left of the label, as in
                                            // Tauri. Trailing a `flex_1` label parked
                                            // it at the far edge of the row instead.
                                            div()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .when(command.pinned.unwrap_or_default(), |this| {
                                                    this.child(quick_command_pin_mark(
                                                        palette, 11.2,
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .font_weight(FontWeight(500.))
                                                        .text_color(rgb(palette.text))
                                                        .truncate()
                                                        .child(command.label.clone())
                                                        .when(command.shortcut.is_some(), |this| {
                                                            this.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(rgb(
                                                                        palette.text_muted
                                                                    ))
                                                                    .child(
                                                                        command
                                                                            .shortcut
                                                                            .clone()
                                                                            .unwrap_or_default(),
                                                                    ),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .font_family(
                                                    nyaterm_ui::presentation::gpui_code_font_family(
                                                    ),
                                                )
                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                .line_height(gpui::rems(0.875))
                                                .text_color(rgb(palette.text_muted))
                                                .truncate()
                                                .child(command_preview.clone()),
                                        ),
                                ),
                        )
                        .child(actions)
                        .into_any_element()
                }
            };

            let drag_command_id = command.id.clone();
            let drag_command_label = command.label.clone();
            let move_target_id = command.id.clone();
            let drop_target_id = command.id.clone();
            let row_context_target = context_target.clone();
            let row_context_command_id = command_id.clone();
            let row_selector = format!("quick-command-row-{command_id}");
            let tile = view_mode == QuickCommandViewMode::Tile;
            items.push(
                div()
                    .id(SharedString::from(format!(
                        "quick-command-drag-{command_id}"
                    )))
                    .debug_selector(move || row_selector.clone())
                    // A tile is one item in a wrapping row, so its wrapper must not claim
                    // the full width the way a list row's does.
                    .when(tile, |this| this.flex_none().min_w_0().max_w_full())
                    .when(!tile, |this| this.w_full())
                    .relative()
                    .cursor_move()
                    .capture_any_mouse_down(move |event, _, _| {
                        if event.button == MouseButton::Right {
                            *row_context_target.borrow_mut() = Some(row_context_command_id.clone());
                        }
                    })
                    .on_drag(
                        QuickCommandDragPayload {
                            kind: QuickCommandDragKind::Command,
                            id: drag_command_id,
                            label: drag_command_label,
                        },
                        |payload, position, _, cx| {
                            cx.new(|_| QuickCommandDragPreview {
                                payload: payload.clone(),
                                position,
                            })
                        },
                    )
                    .on_drag_move(self.drag_move(move_target_id, false))
                    .on_drop(self.drop_on(drop_target_id))
                    .child(command_item)
                    .into_any_element(),
            );
        }
        items
    }
}

impl QuickCommandPanelProps {
    pub fn quick_command_bar_chips(
        &self,
        commands: &[&QuickCommand],
        trailing_max_width: Option<f32>,
        palette: nyaterm_ui::ThemePalette,
        card_surface: gpui::Rgba,
        context_target: &Rc<RefCell<Option<String>>>,
    ) -> Vec<AnyElement> {
        let total = commands.len();
        let mut items = Vec::with_capacity(total);
        for (index, command) in commands.iter().copied().enumerate() {
            let is_last = index + 1 == total;
            let chip_max_width = if is_last {
                trailing_max_width.unwrap_or(COMMAND_BAR_CHIP_MAX_WIDTH_PX)
            } else {
                COMMAND_BAR_CHIP_MAX_WIDTH_PX
            };
            let command_id = command.id.clone();
            let run_command_id = command.id.clone();
            let badge_mode = command_execution_badge_mode(command);

            let drop_pos = self
                .drop_target
                .as_ref()
                .filter(|target| target.id == command_id)
                .map(|target| target.position);

            // Omit the pin glyph on bar chips: pinned items already lead the bar,
            // and keeping one icon per chip saves ~15px each while staying clean.
            let chip_trigger = div()
                .id(SharedString::from(format!(
                    "quick-command-bar-chip-{command_id}"
                )))
                .relative()
                .h(px(26.))
                .max_w(px(chip_max_width))
                .flex_none()
                .rounded_md()
                .border_1()
                .border_color(rgba((palette.border << 8) | 0x59))
                .bg(rgba((palette.surface_elevated << 8) | 0x3b))
                .px_2()
                .flex()
                .items_center()
                .gap(px(5.))
                .cursor_pointer()
                .hover(move |this| this.bg(rgba((palette.surface_elevated << 8) | 0x8c)))
                .when_some(drop_pos, |chip, pos| {
                    let before = pos == QuickCommandDropPosition::Before;
                    chip.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .bottom(px(3.))
                            .w(px(2.))
                            .bg(rgb(palette.link))
                            .when(before, |line| line.left(px(0.)))
                            .when(!before, |line| line.right(px(0.))),
                    )
                })
                .on_click(self.click(
                    move |_| QuickCommandAction::RunFromBar(run_command_id.clone()),
                    false,
                ))
                .child(quick_command_icon_slot(
                    14.,
                    quick_command_icon_mark(
                        palette,
                        command.icon_tag.as_deref(),
                        command.color_tag.as_deref(),
                        12.,
                    ),
                ))
                .child(
                    div()
                        .min_w_0()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(500.))
                        .text_color(rgb(palette.text))
                        .truncate()
                        .child(command.label.clone())
                        .when(command.shortcut.is_some(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(command.shortcut.clone().unwrap_or_default()),
                            )
                        }),
                );

            let hover_wrapped = NyaHoverCard::new(
                format!("quick-command-bar-hover-{command_id}"),
                chip_trigger,
                quick_command_hover_card(palette, card_surface, command, badge_mode, self.copy()),
            )
            .placement(NyaPopoverPlacement::Top)
            .appearance(false)
            .into_any_element();

            let drag_command_id = command.id.clone();
            let drag_command_label = command.label.clone();
            let move_target_id = command.id.clone();
            let drop_target_id = command.id.clone();
            let chip_context_target = context_target.clone();
            let chip_context_id = command_id.clone();
            let selector = format!("quick-command-bar-item-{command_id}");

            items.push(
                div()
                    .id(SharedString::from(format!(
                        "quick-command-bar-drag-{command_id}"
                    )))
                    .debug_selector(move || selector.clone())
                    .flex_none()
                    .min_w_0()
                    .max_w(px(chip_max_width))
                    .relative()
                    .capture_any_mouse_down(move |event, _, _| {
                        if event.button == MouseButton::Right {
                            *chip_context_target.borrow_mut() = Some(chip_context_id.clone());
                        }
                    })
                    .on_drag(
                        QuickCommandDragPayload {
                            kind: QuickCommandDragKind::Command,
                            id: drag_command_id,
                            label: drag_command_label,
                        },
                        |payload, position, _, cx| {
                            cx.new(|_| QuickCommandDragPreview {
                                payload: payload.clone(),
                                position,
                            })
                        },
                    )
                    .on_drag_move(self.drag_move(move_target_id, true))
                    .on_drop(self.drop_on(drop_target_id))
                    .child(hover_wrapped)
                    .into_any_element(),
            );
        }
        items
    }
}

impl QuickCommandPanelProps {
    #[allow(clippy::too_many_arguments)]
    pub fn render_sidebar_command_row(
        &self,
        command: &QuickCommand,
        section_prefix: &str,
        left_indent_px: f32,
        guide_x_px: f32,
        palette: nyaterm_ui::ThemePalette,
        card_surface: gpui::Rgba,
        hover_placement: NyaPopoverPlacement,
        sidebar_scroll: &ScrollHandle,
        context_target: &Rc<RefCell<SidebarContextTarget>>,
    ) -> AnyElement {
        let command_id = command.id.clone();
        let run_id = command.id.clone();
        let action_run_id = command.id.clone();
        let edit_id = command.id.clone();
        let row_group = SharedString::from(format!(
            "quick-command-sidebar-row-group-{section_prefix}-{command_id}"
        ));

        let execution_mode = if command.segmented_send.is_some() {
            "segmented"
        } else if command.execution_mode.as_deref() == Some("append") {
            "append"
        } else {
            "execute"
        };
        let badge_label = match execution_mode {
            "segmented" => t!("quickCommands.segmentedSendBadge"),
            "append" => t!("quickCommands.appendOnlyBadge"),
            _ => t!("quickCommands.executeImmediately"),
        };
        let badge_mode = QuickCommandCardExecutionMode {
            append: execution_mode == "append",
            segmented: execution_mode == "segmented",
            label: badge_label,
        };

        let run_tooltip = t!("quickCommands.run").to_string();
        let edit_tooltip = t!("quickCommands.edit").to_string();

        let inner_row = div()
            .id(SharedString::from(format!(
                "quick-command-sidebar-item-{section_prefix}-{command_id}"
            )))
            .relative()
            .group(row_group.clone())
            .h(px(self.metrics.menu_row_height()))
            .w_full()
            .pl(px(left_indent_px))
            .pr(px(4.))
            .rounded_sm()
            .flex()
            .items_center()
            .gap(px(6.))
            .hover(move |this| this.bg(rgb(palette.hover)))
            .child(
                div()
                    .absolute()
                    .left(px(guide_x_px))
                    .top_0()
                    .bottom_0()
                    .w(px(1.))
                    .bg(rgba((palette.border << 8) | 0x59)),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "quick-command-sidebar-run-area-{section_prefix}-{command_id}"
                    )))
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .on_click(self.click(move |_| QuickCommandAction::Run(run_id.clone()), false))
                    .child(quick_command_icon_slot(
                        15.,
                        quick_command_icon_mark(
                            palette,
                            command.icon_tag.as_deref(),
                            command.color_tag.as_deref(),
                            13.,
                        ),
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .font_weight(FontWeight(500.))
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(command.label.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .opacity(0.)
                    .group_hover(row_group, |style| style.opacity(1.))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "quick-command-sidebar-run-btn-{section_prefix}-{command_id}"
                            )))
                            .size(px(20.))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |this| this.bg(rgb(palette.surface_elevated)))
                            .tooltip(move |window, cx| {
                                NyaTooltip::new(run_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                svg()
                                    .size(px(12.))
                                    .path("icons/send.svg")
                                    .text_color(rgb(palette.text_muted)),
                            )
                            .on_click(self.click(
                                move |_| QuickCommandAction::Run(action_run_id.clone()),
                                true,
                            )),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "quick-command-sidebar-edit-btn-{section_prefix}-{command_id}"
                            )))
                            .size(px(20.))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |this| this.bg(rgb(palette.surface_elevated)))
                            .tooltip(move |window, cx| {
                                NyaTooltip::new(edit_tooltip.clone()).build(window, cx)
                            })
                            .child(
                                svg()
                                    .size(px(12.))
                                    .path("icons/net/edit.svg")
                                    .text_color(rgb(palette.text_muted)),
                            )
                            .on_click(
                                self.click(
                                    move |_| QuickCommandAction::Edit(edit_id.clone()),
                                    true,
                                ),
                            ),
                    ),
            );

        let hover_wrapped = NyaHoverCard::new(
            format!("quick-command-sidebar-hover-{section_prefix}-{command_id}"),
            inner_row,
            quick_command_hover_card(palette, card_surface, command, badge_mode, self.copy()),
        )
        .flexible_trigger()
        .horizontal_viewport(sidebar_scroll)
        .placement(hover_placement)
        .align(NyaPopoverAlign::Center)
        .offset(px(10.))
        .open_delay(Duration::from_millis(350))
        .close_delay(Duration::from_millis(120))
        .appearance(false)
        .into_any_element();

        let drag_command_id = command.id.clone();
        let drag_command_label = command.label.clone();
        let move_target_id = command.id.clone();
        let drop_target_id = command.id.clone();
        let row_context_target = context_target.clone();
        let row_context_id = command_id.clone();
        let selector = format!("quick-command-sidebar-row-{section_prefix}-{command_id}");

        div()
            .id(SharedString::from(format!(
                "quick-command-sidebar-drag-{section_prefix}-{command_id}"
            )))
            .debug_selector(move || selector.clone())
            .w_full()
            .relative()
            .capture_any_mouse_down(move |event, _, _| {
                if event.button == MouseButton::Right {
                    *row_context_target.borrow_mut() =
                        SidebarContextTarget::Command(row_context_id.clone());
                }
            })
            .on_drag(
                QuickCommandDragPayload {
                    kind: QuickCommandDragKind::Command,
                    id: drag_command_id,
                    label: drag_command_label,
                },
                |payload, position, _, cx| {
                    cx.new(|_| QuickCommandDragPreview {
                        payload: payload.clone(),
                        position,
                    })
                },
            )
            .on_drag_move(self.drag_move(move_target_id, false))
            .on_drop(self.drop_on(drop_target_id))
            .child(hover_wrapped)
            .into_any_element()
    }
}
