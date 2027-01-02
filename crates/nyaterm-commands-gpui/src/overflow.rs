use crate::{
    components::{quick_command_icon_mark, quick_command_pin_mark},
    detail_card::quick_command_hover_card,
    layout::COMMAND_BAR_POPUP_LIST_MAX_HEIGHT_PX,
    panel::{
        QUICK_COMMAND_MENU_WIDTH, QuickCommandAction, QuickCommandPanelProps,
        command_execution_badge_mode, quick_command_icon_slot,
    },
};
use gpui::{
    Anchor, AnyElement, App, Bounds, DispatchPhase, FontWeight, MouseButton, MouseDownEvent,
    Pixels, ScrollHandle, SharedString, anchored, canvas, deferred, div, point, prelude::*, px,
    rgb, rgba, svg,
};
use nyaterm_core::QuickCommand;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaContextMenu, NyaHoverCard, NyaMenuItem, NyaPopoverPlacement, NyaScrollable, ThemePalette,
    overlay::APP_OVERLAY_PRIORITY,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

pub struct OverflowProps<'a> {
    pub section_title: String,
    pub popup_commands: &'a [&'a QuickCommand],
    pub trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub highlight: usize,
    pub popup_scroll: ScrollHandle,
    pub palette: ThemePalette,
    pub popover_bg: gpui::Rgba,
    pub search_header: AnyElement,
}

impl QuickCommandPanelProps {
    pub fn overflow_popup(
        &self,
        props: OverflowProps<'_>,
        menu: impl Fn(Option<String>, &mut App) -> Vec<NyaMenuItem> + 'static,
    ) -> AnyElement {
        let OverflowProps {
            section_title,
            popup_commands,
            trigger_bounds,
            highlight,
            popup_scroll,
            palette,
            popover_bg,
            search_header,
        } = props;
        let popup_len = popup_commands.len();
        let popup_context_target = Rc::new(RefCell::new(None::<String>));
        let popup_context_for_rows = popup_context_target.clone();
        let popup_context_for_reset = popup_context_target.clone();

        let mut list_rows = Vec::with_capacity(popup_len);
        for (index, command) in popup_commands.iter().copied().enumerate() {
            let command_id = command.id.clone();
            let run_id = command.id.clone();
            let row_context_id = command.id.clone();
            let row_context_target = popup_context_for_rows.clone();
            let is_highlighted = index == highlight;
            let badge_mode = command_execution_badge_mode(command);

            // Keep every icon and label strictly left-aligned on the same vertical
            // column; pinned status sits quietly at the trailing edge, and full
            // script preview opens on hover rather than crowding the label.
            let row_trigger = div()
                .id(SharedString::from(format!(
                    "quick-command-bar-popup-row-{command_id}"
                )))
                .debug_selector({
                    let id = command_id.clone();
                    move || format!("quick-command-bar-popup-row-{id}")
                })
                .h(px(30.))
                .w_full()
                .px_2()
                .rounded(radius::CONTROL)
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .bg(if is_highlighted {
                    rgb(palette.hover)
                } else {
                    rgba(0x00000000)
                })
                .capture_any_mouse_down(move |event, _, _| {
                    if event.button == MouseButton::Right {
                        *row_context_target.borrow_mut() = Some(row_context_id.clone());
                    }
                })
                .on_hover({
                    let handler = self.handler.clone();
                    move |hovered, window, cx| {
                        if *hovered {
                            handler(
                                QuickCommandAction::Highlight(index, popup_len),
                                Some(window),
                                cx,
                            );
                        }
                    }
                })
                .on_click(self.click(
                    move |_| QuickCommandAction::RunFromOverflow(run_id.clone()),
                    false,
                ))
                .child(quick_command_icon_slot(
                    15.,
                    quick_command_icon_mark(
                        palette,
                        command.icon_tag.as_deref(),
                        command.color_tag.as_deref(),
                        12.5,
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
                        .child(command.label.clone())
                        .when(command.shortcut.is_some(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(command.shortcut.clone().unwrap_or_default()),
                            )
                        }),
                )
                .when(command.pinned.unwrap_or_default(), |this| {
                    this.child(quick_command_pin_mark(palette, 10.))
                });

            let hover_row = NyaHoverCard::new(
                format!("quick-command-bar-popup-hover-{command_id}"),
                row_trigger,
                quick_command_hover_card(palette, popover_bg, command, badge_mode, self.copy()),
            )
            .flexible_trigger()
            .placement(NyaPopoverPlacement::Left)
            .offset(px(12.))
            .open_delay(Duration::from_millis(320))
            .appearance(false)
            .into_any_element();

            list_rows.push(div().w_full().flex().child(hover_row).into_any_element());
        }

        let popup_list_area = NyaContextMenu::new_dynamic(
            div()
                .id("quick-command-bar-popup-list-pane")
                .capture_any_mouse_down(move |event, _, _| {
                    if event.button == MouseButton::Right {
                        *popup_context_for_reset.borrow_mut() = None;
                    }
                })
                .relative()
                .min_h_0()
                .vertical_scrollbar(&popup_scroll)
                .child(
                    div()
                        .id("quick-command-bar-popup-list")
                        .max_h(px(COMMAND_BAR_POPUP_LIST_MAX_HEIGHT_PX))
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&popup_scroll)
                        .px(px(6.))
                        .py(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .when(popup_len == 0, |list| {
                            list.child(
                                div()
                                    .py_4()
                                    .text_center()
                                    .text_xs()
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(t!("quickCommands.noCommandsFound")),
                            )
                        })
                        .children(list_rows),
                ),
            move |_, cx| menu(popup_context_target.borrow().clone(), cx),
        )
        .min_width(px(QUICK_COMMAND_MENU_WIDTH));

        // Dismiss on outside press during Bubble phase rather than `on_mouse_down_out`
        // (which runs in Capture phase). Higher-priority `POPUP_PRIORITY` surfaces
        // spawned from rows inside this popup—such as `NyaHoverCard` (copy button) and
        // `NyaContextMenu`—stop mouse-down propagation in Bubble phase first, so
        // clicking inside them completes `on_click` without unmounting the popup.
        let popup_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let popup_bounds_for_prepaint = popup_bounds.clone();
        let dismiss_app = self.handler.clone();
        let outside_dismiss_probe = canvas(
            move |bounds, _, _| {
                popup_bounds_for_prepaint.set(Some(bounds));
            },
            move |_, _, window, _| {
                let popup_bounds = popup_bounds.clone();
                let trigger_bounds = trigger_bounds.clone();
                let dismiss_app = dismiss_app.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && !window.has_active_prompt()
                        && popup_bounds
                            .get()
                            .is_some_and(|bounds| !bounds.contains(&event.position))
                        && trigger_bounds
                            .get()
                            .is_none_or(|bounds| !bounds.contains(&event.position))
                    {
                        dismiss_app(QuickCommandAction::Dismiss, Some(window), cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0();

        deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .offset(point(px(0.), px(-18.)))
                .snap_to_window_with_margin(px(8.))
                .child(
                    div()
                        .id("quick-command-bar-popup")
                        .debug_selector(|| "quick-command-bar-popup".to_string())
                        .relative()
                        .occlude()
                        .w(px(312.))
                        .rounded(radius::CARD)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(popover_bg)
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .on_any_mouse_down(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(outside_dismiss_probe)
                        .child(search_header)
                        .child(
                            div()
                                .px_3()
                                .pt(px(6.))
                                .pb(px(2.))
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text_dimmed))
                                .child(section_title),
                        )
                        .child(popup_list_area)
                        .child(
                            div()
                                .border_t_1()
                                .border_color(rgb(palette.border))
                                .p(px(6.))
                                .child(
                                    div()
                                        .id("quick-command-bar-manage")
                                        .debug_selector(|| "quick-command-bar-manage".to_string())
                                        .h(px(28.))
                                        .w_full()
                                        .px_2()
                                        .rounded(radius::CONTROL)
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_xs()
                                        .font_weight(FontWeight(500.))
                                        .text_color(rgb(palette.text_muted))
                                        .cursor_pointer()
                                        .hover(move |this| {
                                            this.bg(rgb(palette.hover))
                                                .text_color(rgb(palette.text))
                                        })
                                        .child(
                                            svg()
                                                .size(px(13.))
                                                .flex_none()
                                                .path("icons/view-grid.svg")
                                                .text_color(rgb(palette.text_muted)),
                                        )
                                        .child(t!("quickCommands.manageCommands"))
                                        .on_click(
                                            self.click(|_| QuickCommandAction::Manage, false),
                                        ),
                                ),
                        ),
                ),
        )
        .with_priority(APP_OVERLAY_PRIORITY)
        .into_any_element()
    }
}
