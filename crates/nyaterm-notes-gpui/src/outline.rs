//! Stateless heading navigation; the desktop retains selection and scroll state.
use std::rc::Rc;

use gpui::{App, FocusHandle, IntoElement, ScrollHandle, Window, div, prelude::*, px, rgb};
use nyaterm_ui::markdown::navigation::NyaMarkdownHeading;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable as _, ThemePalette};
use rust_i18n::t;

const HEADER_HEIGHT: f32 = 32.;
const ROW_HEIGHT: f32 = 28.;
const EMPTY_HEIGHT: f32 = 48.;

pub fn preferred_height(heading_count: usize) -> f32 {
    HEADER_HEIGHT
        + if heading_count == 0 {
            EMPTY_HEIGHT
        } else {
            ROW_HEIGHT * heading_count as f32
        }
}

#[derive(Clone, Copy)]
pub enum OutlineAction {
    Move(i32),
    Navigate(usize),
    Activate,
    Close,
}

pub type OutlineHandler = Rc<dyn Fn(OutlineAction, &mut Window, &mut App)>;

pub fn outline(
    headings: &[NyaMarkdownHeading],
    active: Option<usize>,
    selected: Option<usize>,
    focus: &FocusHandle,
    scroll: &ScrollHandle,
    palette: ThemePalette,
    handler: OutlineHandler,
) -> gpui::AnyElement {
    let keys = handler.clone();
    div()
        .id("note-outline")
        .track_focus(focus)
        .tab_index(0)
        .w_full()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .text_color(rgb(palette.text))
        .capture_key_down(move |event, window, cx| {
            let action = match event.keystroke.key.as_str() {
                "up" => OutlineAction::Move(-1),
                "down" => OutlineAction::Move(1),
                "enter" => OutlineAction::Activate,
                "escape" => OutlineAction::Close,
                _ => return,
            };
            keys(action, window, cx);
            cx.stop_propagation();
        })
        .child(
            div()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px_3()
                .text_size(px(12.))
                .child(t!("notes.outline").to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(
                    div()
                        .id("note-outline-headings")
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .px_1()
                        .when(headings.is_empty(), |list| {
                            list.child(
                                div()
                                    .h(px(EMPTY_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .px_2()
                                    .text_size(px(12.))
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("notes.outlineEmpty").to_string()),
                            )
                        })
                        .children(headings.iter().enumerate().map(|(index, heading)| {
                            let click = handler.clone();
                            let label = if heading.label.is_empty() {
                                t!("notes.outlineUntitled").to_string()
                            } else {
                                heading.label.to_string()
                            };
                            div()
                                .flex_shrink_0()
                                .pl(px(f32::from(heading.level.saturating_sub(1).min(5)) * 10.))
                                .child(
                                    NyaButton::new(format!("note-heading-{index}"), label.clone())
                                        .tab_stop(false)
                                        .variant(NyaButtonVariant::Ghost)
                                        .height(px(ROW_HEIGHT))
                                        .full_width()
                                        .label_left()
                                        .text_size(px(12.))
                                        .selected(selected.or(active) == Some(index))
                                        .tooltip(label)
                                        .on_click(move |_, window, cx| {
                                            click(OutlineAction::Navigate(index), window, cx)
                                        }),
                                )
                        })),
                )
                .vertical_scrollbar(scroll),
        )
        .into_any_element()
}
