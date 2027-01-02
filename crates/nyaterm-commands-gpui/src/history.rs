//! Visible rows of the per-session command history. Actions carry stable IDs only.
use gpui::{
    AnyElement, App, ClickEvent, IntoElement, SharedString, UniformListScrollHandle, Window, div,
    prelude::*, px, rgb, svg, uniform_list,
};
use nyaterm_core::{
    completion::session_history::{
        CommandHistoryFilter, CommandHistorySource, SessionHistoryEntry,
    },
    truncate_preview,
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaIconButton, NyaScrollable, NyaSearchInput, NyaTabItem, NyaTabs, NyaTooltip, ThemePalette,
};
use std::{rc::Rc, sync::Weak};

pub enum HistoryAction {
    Filter(CommandHistoryFilter),
    Activate(SharedString),
    Preview(SharedString),
    Copy(SharedString),
}

pub type HistoryHandler = Rc<dyn Fn(&str, HistoryAction, &mut Window, &mut App)>;

pub struct HistoryView {
    pub palette: ThemePalette,
    pub filter: CommandHistoryFilter,
    pub searching: bool,
    pub session: SharedString,
    pub entries: Weak<Vec<SessionHistoryEntry>>,
    pub matches: Rc<[usize]>,
    pub scroll: UniformListScrollHandle,
    pub action: HistoryHandler,
}

pub fn history_panel(
    view: HistoryView,
    mut search_input: NyaSearchInput,
    clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = view.palette;
    let filter = view.filter;
    let filters = [
        (
            CommandHistoryFilter::All,
            NyaTabItem::new(t!("panel.historyAll")),
        ),
        (
            CommandHistoryFilter::Manual,
            NyaTabItem::new(t!("panel.historyManual")),
        ),
        (
            CommandHistoryFilter::Automatic,
            NyaTabItem::new("AI").accessible_label(t!("panel.historyAutomatic")),
        ),
    ];
    let selected = filters
        .iter()
        .position(|(value, _)| *value == filter)
        .unwrap_or_default();
    let target = view.session.clone();
    let action = view.action.clone();
    let tabs = NyaTabs::new("command-history-filters")
        .selected_index(selected)
        .items(filters.iter().map(|(_, item)| item.clone()))
        .on_select(move |index: &usize, window, cx| {
            if let Some((value, _)) = filters.get(*index) {
                action(&target, HistoryAction::Filter(*value), window, cx);
            }
        });
    if view.searching {
        search_input = search_input.trailing(
            div()
                .id("command-history-search-clear")
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SMALL)
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .cursor_pointer()
                .hover(|this| {
                    this.bg(rgb(palette.surface_elevated))
                        .text_color(rgb(palette.text))
                })
                .on_click(clear)
                .child(
                    svg()
                        .size(px(13.))
                        .path("icons/window/close.svg")
                        .text_color(rgb(palette.text_muted)),
                ),
        );
    }
    let panel = div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(rgb(palette.surface))
        .child(
            div()
                .flex_none()
                .px_3()
                .pt_3()
                .child(tabs)
                .child(div().mt_2().h(px(28.)).child(search_input)),
        );
    let body = div().flex_1().min_h_0();
    if view.matches.is_empty() {
        let empty_message = if !view.searching {
            t!("panel.noCommandsYet")
        } else {
            t!("ai.noHistoryMatches")
        };
        return panel
            .child(body.child(nyaterm_ui::empty_panel_with_icon(
                empty_message,
                palette,
                "icons/history.svg",
            )))
            .into_any_element();
    }
    panel.child(history_list(view)).into_any_element()
}

fn history_list(view: HistoryView) -> impl IntoElement {
    let scroll = view.scroll.clone();
    let rows = uniform_list(
        "command-history-list",
        view.matches.len(),
        move |range, _, _| {
            let Some(entries) = view.entries.upgrade() else {
                return Vec::new();
            };
            range
                .filter_map(|index| {
                    let entry = entries.get(*view.matches.get(index)?)?;
                    Some(
                        div()
                            .h(px(40.))
                            .w_full()
                            .px_3()
                            .child(history_row(&view, entry)),
                    )
                })
                .collect::<Vec<_>>()
        },
    )
    .size_full()
    .track_scroll(&scroll);
    div()
        .flex_1()
        .min_h_0()
        .relative()
        .pt_2()
        .child(rows)
        .vertical_scrollbar(&scroll)
}

fn history_row(view: &HistoryView, entry: &SessionHistoryEntry) -> AnyElement {
    #[cfg(test)]
    tests::BUILT.with(|ids| ids.borrow_mut().push(entry.id.clone()));
    let palette = view.palette;
    let filter = view.filter;
    let target = view.session.clone();
    let entry_id = SharedString::from(entry.id.clone());
    let preview_target = target.clone();
    let preview_id = entry_id.clone();
    let copy_target = target.clone();
    let copy_id = entry_id.clone();
    let activate = view.action.clone();
    let preview = view.action.clone();
    let copy = view.action.clone();
    div()
        .id(SharedString::from(format!(
            "command-history-row-{}",
            entry.id
        )))
        .px_2()
        .h(px(34.))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface_elevated))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .hover(|this| this.bg(rgb(palette.hover)))
        .on_click(move |event: &ClickEvent, window, cx| {
            if event.click_count() >= 2 {
                activate(
                    &target,
                    HistoryAction::Activate(entry_id.clone()),
                    window,
                    cx,
                );
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .text_color(rgb(palette.text))
                .truncate()
                .child(truncate_preview(
                    &entry.command.replace(['\r', '\n', '\t'], " "),
                    120,
                )),
        )
        .when(
            filter == CommandHistoryFilter::All && entry.source == CommandHistorySource::Ai,
            |row| {
                row.child(
                    div()
                        .id("history-ai-source")
                        .flex_none()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/ai.svg")
                                .size(px(14.))
                                .text_color(rgb(palette.link)),
                        )
                        .tooltip(|window, cx| {
                            NyaTooltip::new(t!("panel.historyExecutedByAi")).build(window, cx)
                        }),
                )
            },
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    NyaIconButton::new(
                        SharedString::from(format!("history-preview-{}", entry.id)),
                        "icons/eye.svg",
                    )
                    .size(px(26.))
                    .icon_size(px(15.))
                    .tooltip(t!("panel.historyPreview"))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        preview(
                            &preview_target,
                            HistoryAction::Preview(preview_id.clone()),
                            window,
                            cx,
                        );
                    }),
                )
                .child(
                    NyaIconButton::new(
                        SharedString::from(format!("history-copy-{}", entry.id)),
                        "icons/copy.svg",
                    )
                    .size(px(26.))
                    .icon_size(px(15.))
                    .tooltip(t!("common.copyToClipboard"))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        copy(
                            &copy_target,
                            HistoryAction::Copy(copy_id.clone()),
                            window,
                            cx,
                        );
                    }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{HistoryView, history_list};
    use gpui::{
        Context, IntoElement, Render, ScrollStrategy, TestAppContext, UniformListScrollHandle,
        Window, div, prelude::*, px,
    };
    use nyaterm_core::completion::session_history::{CommandHistoryFilter, SessionCommandHistory};
    use std::{cell::RefCell, rc::Rc};

    thread_local! {
        pub(super) static BUILT: RefCell<Vec<String>> = const {RefCell::new(Vec::new())};
    }

    struct Host {
        history: SessionCommandHistory,
        scroll: UniformListScrollHandle,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(420.))
                .h(px(240.))
                .flex()
                .flex_col()
                .child(history_list(HistoryView {
                    palette: nyaterm_ui::theme_palette("github-dark"),
                    filter: CommandHistoryFilter::All,
                    searching: false,
                    session: "test".into(),
                    entries: self.history.view(),
                    matches: (0..self.history.entries().len()).collect(),
                    scroll: self.scroll.clone(),
                    action: Rc::new(|_, _, _, _| {}),
                }))
        }
    }

    #[test]
    fn history_only_builds_rows_in_the_viewport_and_measurement_sample() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            nyaterm_ui::init_components(cx);
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("Inter"),
                px(14.),
                cx,
            );
        });
        let (host, ref mut cx) = cx.add_window_view(|_, _| {
            let mut history = SessionCommandHistory::default();
            for i in 0..128 {
                history.record(&format!("entry {i}"));
            }
            Host {
                history,
                scroll: UniformListScrollHandle::new(),
            }
        });
        for i in [0, 64, 127] {
            let id = host.update(cx, |host, cx| {
                host.scroll.scroll_to_item(i, ScrollStrategy::Top);
                cx.notify();
                host.history.entries()[i].id.clone()
            });
            BUILT.with(|ids| ids.borrow_mut().clear());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            BUILT.with(|ids| {
                let ids = ids.borrow();
                assert!(ids.contains(&id));
                assert!(ids.len() < 16, "built {} of 128 rows", ids.len());
            });
        }
    }
}
