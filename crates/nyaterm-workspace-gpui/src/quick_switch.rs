use gpui::{App, Entity, FontWeight, SharedString, Window, div, prelude::*, px, rgb, rgba};
use nyaterm_core::truncate_preview;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaCommand, NyaCommandItem, NyaCommandState, ThemePalette, command_row_highlight_index,
    command_row_selection_wash, status_pill,
};
#[derive(Clone, Copy)]
pub enum QuickSwitchBadge {
    None,
    Active,
    Saved,
}

pub struct QuickSwitchRow {
    pub title: String,
    pub subtitle: String,
    pub search_text: String,
    pub badge: QuickSwitchBadge,
}
pub enum QuickSwitchAction {
    Refresh,
    Confirm(usize),
    Cancel,
    NewSsh,
}
pub struct Overlay {
    pub palette: ThemePalette,
    pub viewport: (f32, f32),
    pub background: gpui::Rgba,
    pub saved_badge_bg: gpui::Rgba,
    pub catalog_empty: bool,
}
impl Overlay {
    pub fn render(
        self,
        command_state: Entity<NyaCommandState>,
        rows: impl ExactSizeIterator<Item = QuickSwitchRow>,
        cx: &App,
        dispatch: impl Fn(QuickSwitchAction, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        let Self {
            palette,
            viewport: (viewport_w, viewport_h),
            background,
            saved_badge_bg,
            catalog_empty,
        } = self;
        let (on_primary, primary_hover) =
            palette.button_colors(palette.primary, palette.primary_hover);
        // Enter opens this row. The command list's own highlight is the theme
        // accent, which is only a hover step away from the dialog surface.
        let highlight =
            command_row_highlight_index(command_state.read(cx).selected_index(cx), rows.len());
        let command_items = rows
            .enumerate()
            .map(
                |(
                    row,
                    QuickSwitchRow {
                        title,
                        subtitle,
                        badge,
                        search_text,
                    },
                )| {
                    let selected = highlight == Some(row);
                    let row_title = title.clone();
                    NyaCommandItem::new()
                        .label(title)
                        .keywords([search_text])
                        .child(move |window, _| {
                            let badge = match badge {
                                QuickSwitchBadge::None => div().into_any_element(),
                                QuickSwitchBadge::Active => status_pill(
                                    t!("sessionQuickSwitcher.active"),
                                    rgb(palette.primary),
                                    rgba((palette.primary << 8) | 0x1a),
                                )
                                .into_any_element(),
                                QuickSwitchBadge::Saved => status_pill(
                                    t!("sessionQuickSwitcher.saved"),
                                    rgb(palette.text_muted),
                                    saved_badge_bg,
                                )
                                .into_any_element(),
                            };
                            div()
                                .relative()
                                .w_full()
                                .min_w_0()
                                .when(selected, |this| {
                                    this.child(command_row_selection_wash(palette.primary, window))
                                })
                                .child(
                                    div()
                                        .min_h(px(36.))
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight(500.))
                                                        .text_color(rgb(palette.text))
                                                        .overflow_hidden()
                                                        .child(truncate_preview(&row_title, 54)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(palette.text_muted))
                                                        .overflow_hidden()
                                                        .child(truncate_preview(&subtitle, 78)),
                                                ),
                                        )
                                        .child(badge),
                                )
                        })
                },
            )
            .collect::<Vec<_>>();
        let list_max_height = (viewport_h * 0.55).clamp(160., 384.);

        let query = std::rc::Rc::new(dispatch);
        let select = query.clone();
        let confirm = query.clone();
        let cancel = query.clone();
        let footer_owner = query.clone();
        let close = query.clone();
        let empty_message = if catalog_empty {
            t!("sessionQuickSwitcher.noSessions")
        } else {
            t!("sessionQuickSwitcher.noMatches")
        };

        let command = NyaCommand::new(&command_state)
            .items(command_items)
            .filterable(false)
            .bordered(false)
            .placeholder(t!("sessionQuickSwitcher.searchPlaceholder"))
            .max_h(px(list_max_height))
            .empty(move |_, _| {
                div()
                    .h(px(120.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(empty_message.clone())
            })
            .on_query(move |_, window, cx| query(QuickSwitchAction::Refresh, window, cx))
            .on_select(move |_, window, cx| select(QuickSwitchAction::Refresh, window, cx))
            .on_confirm(move |index, window, cx| {
                if index.section != 0 {
                    return;
                }
                confirm(QuickSwitchAction::Confirm(index.row), window, cx)
            })
            .on_cancel(move |window, cx| cancel(QuickSwitchAction::Cancel, window, cx))
            .consume_cancel(true)
            .footer(move |_, _| {
                let footer_owner = footer_owner.clone();
                div()
                    .min_h(px(40.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_3()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .bg(rgba(0x00000000))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(format!(
                                "Enter {} / Esc {}",
                                t!("sessionQuickSwitcher.open"),
                                t!("sessionQuickSwitcher.close")
                            )),
                    )
                    .child(
                        div()
                            .id("quick-switch-new-ssh")
                            .min_h(px(28.))
                            .flex_none()
                            .px_3()
                            .flex()
                            .items_center()
                            .rounded_sm()
                            .bg(rgb(palette.primary))
                            .text_color(rgb(on_primary))
                            .text_xs()
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(primary_hover)))
                            .child(t!("sessionQuickSwitcher.newSsh"))
                            .on_click(move |_, window, cx| {
                                footer_owner(QuickSwitchAction::NewSsh, window, cx);
                            }),
                    )
            });

        div()
            .id(SharedString::from("quick-switch-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(viewport_h * 0.18))
            .on_click(move |_, window, cx| close(QuickSwitchAction::Cancel, window, cx))
            .child(
                div()
                    .id(SharedString::from("quick-switch-dialog"))
                    .w(px((viewport_w - 32.).clamp(1., 640.)))
                    .max_w_full()
                    .mx_4()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(background)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(command),
            )
            .into_any_element()
    }
}
