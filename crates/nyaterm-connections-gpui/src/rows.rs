//! Saved-connection row presentation. Selection, activation and drag routing are injected by the caller.
use crate::{
    details::ConnectionDetailRow, forms::connection_tree_indent_px,
    hover_card::ConnectionDetailsHoverCard,
};
use gpui::{
    AnyElement, App, Div, Entity, FontWeight, MouseButton, SharedString, Stateful, div, prelude::*,
    px, relative, rgb, rgba,
};
use nyaterm_ui::{NyaHoverCard, NyaPopoverAlign, NyaPopoverPlacement, ThemePalette};
use std::{sync::Arc, time::Duration};

use nyaterm_ui::input_chrome::{
    ORDINARY_INPUT_SHELL_PADDING_X_PX, ordinary_input_focus_ring, ordinary_input_shell_border_color,
};

use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::{NyaInput, NyaInputState};

pub fn inline_name_input(
    field: Entity<NyaInputState>,
    palette: ThemePalette,
    metrics: UiMetrics,
    has_error: bool,
    cx: &App,
) -> Stateful<Div> {
    let handle = field.read(cx).component_focus_handle(cx);
    let focused = field.read(cx).has_focus();
    div()
        .h(px(metrics.tree_input_height()))
        .min_w_0()
        .flex_1()
        .px(px(ORDINARY_INPUT_SHELL_PADDING_X_PX))
        .flex()
        .items_center()
        .rounded_sm()
        .border_1()
        .border_color(if has_error {
            rgb(palette.danger)
        } else {
            ordinary_input_shell_border_color(palette, focused)
        })
        .when(focused, |this| {
            this.shadow(ordinary_input_focus_ring(palette))
        })
        .bg(rgb(palette.input_surface()))
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.focus(&handle, cx);
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .h_full()
                .text_color(rgb(palette.text))
                .child(NyaInput::new(&field).text_size(nyaterm_ui::typography::UI_COMPACT_REMS)),
        )
        .id(("inline-connection-name", field.entity_id()))
        .on_click(|_, _, cx| cx.stop_propagation())
}

pub const CONNECTION_LIST_ROW_HEIGHT_PX: f32 = 34.;
pub const CONNECTION_ACTION_CLEARANCE_PX: f32 = 56.;
pub const CONNECTION_LIST_PADDING_PX: f32 = 6.;

pub struct ConnectionRow {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub depth: usize,
    pub palette: ThemePalette,
    pub selected: bool,
    pub keyboard_active: bool,
    pub drop_before: bool,
    pub drop_after: bool,
    pub drop_inside: bool,
    pub icon: AnyElement,
    pub details: Arc<[ConnectionDetailRow]>,
    pub share_text: String,
}

pub fn saved_connection_row(
    view: ConnectionRow,
    hover_viewport: &gpui::ScrollHandle,
) -> Stateful<Div> {
    saved_connection_row_with_metrics(
        view,
        hover_viewport,
        nyaterm_ui::sizing::UiMetrics::default(),
    )
}

pub fn saved_connection_row_with_metrics(
    view: ConnectionRow,
    hover_viewport: &gpui::ScrollHandle,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> Stateful<Div> {
    let selected = view.selected;
    let keyboard_active = view.keyboard_active;
    let show_before = view.drop_before;
    let show_after = view.drop_after;
    let show_inside = view.drop_inside;
    let palette = view.palette;
    let row_selector = format!("connection-row-{}", view.id);
    let name_selector = format!("connection-row-name-{}", view.id);
    let host_surface = palette.modern_island_surface();
    let selected_fg = palette.selection_foreground(host_surface);
    div()
        .id(SharedString::from(row_selector.clone()))
        .debug_selector(move || row_selector.clone())
        .relative()
        .h(px(metrics.connection_row_height()))
        // The list scrolls sideways, so a row is at least the panel width and
        // grows past it when the name is long.
        .min_w(relative(1.))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .pl(px(connection_tree_indent_px(view.depth)))
        .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
        .bg(if selected {
            rgba(palette.selection_bg_rgba())
        } else if keyboard_active {
            rgba(palette.selection_subtle_rgba())
        } else if show_inside {
            rgb(palette.hover)
        } else {
            rgba(0x00000000)
        })
        .when(keyboard_active && !selected, |this| {
            this.border_1().border_color(rgb(palette.primary))
        })
        .hover(move |this| {
            this.bg(if selected {
                rgba(palette.selection_hover_rgba())
            } else {
                rgb(palette.hover)
            })
        })
        .when(show_inside, |this| {
            this.border_1().border_color(rgb(palette.link))
        })
        .when(selected, |this| {
            this.child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top(px(7.))
                    .bottom(px(7.))
                    .w(px(nyaterm_ui::tokens::ROW_INDICATOR_WIDTH_PX))
                    .rounded_full()
                    .bg(rgb(palette.primary)),
            )
        })
        .cursor_default()
        // Match Tauri's hoverable TooltipContent with a real HoverCard: the
        // pointer can cross into the card and click host/port/user copy buttons.
        .child(
            NyaHoverCard::new(
                format!("connection-details-hover-card-{}", view.id),
                div()
                    .id(SharedString::from(name_selector.clone()))
                    .debug_selector(move || name_selector.clone())
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    // Match Tauri's `pr-14`: at maximum horizontal scroll the
                    // final glyph can move clear of the viewport-fixed actions.
                    .pr(px(CONNECTION_ACTION_CLEARANCE_PX))
                    .child(view.icon)
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .font_weight(if selected {
                                nyaterm_ui::typography::UI_WEIGHT_ACTIVE
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected {
                                rgb(selected_fg)
                            } else {
                                rgb(palette.text)
                            })
                            // Full name, never clipped — the list scrolls to reach it.
                            .whitespace_nowrap()
                            .child(view.name),
                    )
                    .when(!view.tags.is_empty(), |this| {
                        this.child(connection_tags(&view.id, &view.tags, palette))
                    }),
                ConnectionDetailsHoverCard::new(
                    view.id.clone(),
                    view.details,
                    view.share_text,
                    palette,
                ),
            )
            // Use the visible list edges, independent of name width, nesting
            // and horizontal scrolling. Side placement flips at window edges.
            .horizontal_viewport(hover_viewport)
            .placement(NyaPopoverPlacement::Right)
            .align(NyaPopoverAlign::Center)
            // The scroll viewport excludes the list shell padding.
            .offset(px(CONNECTION_LIST_PADDING_PX + 6.))
            .open_delay(Duration::from_millis(350))
            .close_delay(Duration::from_millis(120))
            .appearance(false),
        )
        .child(div().flex_1().min_w_0())
        .when(show_before, |this| {
            this.child(
                div()
                    .absolute()
                    .left(px(8.))
                    .right(px(8.))
                    .top_0()
                    .h(px(2.))
                    .rounded_full()
                    .bg(rgb(palette.link)),
            )
        })
        .when(show_after, |this| {
            this.child(
                div()
                    .absolute()
                    .left(px(8.))
                    .right(px(8.))
                    .bottom_0()
                    .h(px(2.))
                    .rounded_full()
                    .bg(rgb(palette.link)),
            )
        })
}

fn connection_tags(id: &str, tags: &[String], palette: ThemePalette) -> Div {
    let badge = || {
        div()
            .h(gpui::rems(1.))
            .px(px(5.))
            .rounded(px(nyaterm_ui::tokens::RADIUS_CHIP))
            .border_1()
            .border_color(rgba(palette.divider_border_rgba()))
            .bg(rgba(
                (palette.surface_elevated << 8) | if palette.is_dark() { 0x99 } else { 0xb8 },
            ))
            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
            .text_color(rgb(palette.text_muted))
            .flex()
            .items_center()
    };
    div()
        .max_w(px(192.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .children(tags.iter().take(2).enumerate().map(|(index, tag)| {
            let selector = format!("connection-row-tag-{id}-{index}");
            badge()
                .debug_selector(move || selector.clone())
                .min_w_0()
                .max_w(px(96.))
                .child(div().min_w_0().truncate().child(tag.clone()))
        }))
        .when(tags.len() > 2, |this| {
            let selector = format!("connection-row-tag-overflow-{id}");
            this.child(
                badge()
                    .debug_selector(move || selector.clone())
                    .flex_none()
                    .child(format!("+{}", tags.len() - 2)),
            )
        })
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Context, IntoElement as _, ParentElement as _, Render, ScrollHandle,
        Styled as _, TestAppContext, Window, div, px,
    };
    use nyaterm_ui::{apply_component_theme, theme_palette};

    use super::{CONNECTION_ACTION_CLEARANCE_PX, ConnectionRow, saved_connection_row};

    struct TaggedRows {
        scroll: ScrollHandle,
    }

    impl Render for TaggedRows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            let palette = theme_palette("github-dark");
            div().flex().flex_col().children((0..=4).map(|count| {
                saved_connection_row(
                    ConnectionRow {
                        id: count.to_string(),
                        name: "Production".into(),
                        tags: (0..count)
                            .map(|index| format!("very-long-production-tag-{index}"))
                            .collect(),
                        depth: 0,
                        palette,
                        selected: false,
                        keyboard_active: false,
                        drop_before: false,
                        drop_after: false,
                        drop_inside: false,
                        icon: div().size(px(16.)).into_any_element(),
                        details: Vec::new().into(),
                        share_text: String::new(),
                    },
                    &self.scroll,
                )
            }))
        }
    }

    #[gpui::test]
    fn rows_show_at_most_two_bounded_tags_and_keep_overflow_clear_of_actions(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            apply_component_theme(
                theme_palette("github-dark"),
                gpui::font("Inter"),
                px(16.),
                cx,
            )
        });
        let (_, ref mut cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| TaggedRows {
                scroll: ScrollHandle::new(),
            });
            nyaterm_ui::nya_root(view, window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        for count in 0..=4 {
            for index in 0..4 {
                let bounds = cx.debug_bounds(Box::leak(
                    format!("connection-row-tag-{count}-{index}").into_boxed_str(),
                ));
                assert_eq!(bounds.is_some(), index < count.min(2));
                if let Some(bounds) = bounds {
                    assert_eq!(bounds.size.height, px(16.));
                    assert!(bounds.size.width > px(0.) && bounds.size.width <= px(96.));
                }
            }
            let overflow = cx.debug_bounds(Box::leak(
                format!("connection-row-tag-overflow-{count}").into_boxed_str(),
            ));
            assert_eq!(overflow.is_some(), count > 2);
            if let Some(overflow) = overflow {
                let first = cx
                    .debug_bounds(Box::leak(
                        format!("connection-row-tag-{count}-0").into_boxed_str(),
                    ))
                    .unwrap();
                let second = cx
                    .debug_bounds(Box::leak(
                        format!("connection-row-tag-{count}-1").into_boxed_str(),
                    ))
                    .unwrap();
                let trigger = cx
                    .debug_bounds(Box::leak(
                        format!("connection-row-name-{count}").into_boxed_str(),
                    ))
                    .unwrap();
                assert!(first.right() < second.left());
                assert!(second.right() < overflow.left());
                assert!(overflow.size.width > px(0.));
                assert!(overflow.right() - first.left() <= px(192.));
                assert!(trigger.right() - overflow.right() >= px(CONNECTION_ACTION_CLEARANCE_PX));
            }
        }
    }
}
