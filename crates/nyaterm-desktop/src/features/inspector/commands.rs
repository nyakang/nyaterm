use nyaterm_i18n::t;

use gpui::{ClickEvent, Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{NyaIconButton, NyaScrollable, NyaSearchInput, NyaTabItem, NyaTabs, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::session::state::command_history::{
    CommandHistoryFilter, CommandHistorySource,
};
use crate::features::text_inputs::TextInputSetup;

const COMMAND_HISTORY_SEARCH_ID: &str = "command-history.search";

impl NyaTermApp {
    pub(in crate::features) fn apply_command_history_search(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.session.set_command_history_search_draft(text);
        cx.notify();
    }
}

impl NyaTermApp {
    pub(in crate::features) fn command_history_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let session_id = self.session.active_id_owned().unwrap_or_default();
        let filter = self.session.command_history_filter(&session_id);
        let search_draft = self.session.command_history_search_draft().to_string();
        self.ensure_text_input(
            COMMAND_HISTORY_SEARCH_ID,
            &search_draft,
            TextInputSetup::placeholder(t!("ai.historySearchPlaceholder")),
            cx,
        );
        let search_field = self
            .existing_text_input(COMMAND_HISTORY_SEARCH_ID)
            .expect("command history search input was just ensured");
        let history = self
            .session
            .session_history_search_snapshot(&session_id, &search_draft);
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
        let target = session_id.clone();
        let tabs = NyaTabs::new("command-history-filters")
            .selected_index(selected)
            .items(filters.iter().map(|(_, item)| item.clone()))
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                if let Some((value, _)) = filters.get(*index) {
                    this.session.set_command_history_filter(&target, *value);
                    cx.notify();
                }
            }));
        let mut search_input = NyaSearchInput::new("command-history-search", &search_field)
            .metrics(self.effective_ui_metrics());
        if !search_draft.trim().is_empty() {
            search_input = search_input.trailing(
                div()
                    .id("command-history-search-clear")
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(|this| {
                        this.bg(rgb(palette.surface_elevated))
                            .text_color(rgb(palette.text))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.set_command_history_search_draft(String::new());
                        this.reset_text_input(COMMAND_HISTORY_SEARCH_ID, "", cx);
                        cx.notify();
                    }))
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
        if history.is_empty() {
            let empty_message = if search_draft.trim().is_empty() {
                t!("panel.noCommandsYet")
            } else {
                t!("ai.noHistoryMatches")
            };
            return panel.child(body.child(crate::widgets::empty_panel_with_icon(
                empty_message,
                palette,
                "icons/history.svg",
            )));
        }
        let mut rows = div().flex().flex_col().gap_1p5().px_3().py_2();
        for entry in history {
            let target = session_id.clone();
            let entry_id = entry.id.clone();
            let preview_target = session_id.clone();
            let preview_id = entry.id.clone();
            let copy_target = session_id.clone();
            let copy_id = entry.id.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!(
                        "command-history-row-{}",
                        entry.id
                    )))
                    .px_2()
                    .h(px(34.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface_elevated))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|this| this.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            this.activate_history_command(&target, &entry_id, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(truncate_preview(
                                &entry.command.replace(['\r', '\n', '\t'], " "),
                                120,
                            )),
                    )
                    .when(
                        filter == CommandHistoryFilter::All
                            && entry.source == CommandHistorySource::Ai,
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
                                        NyaTooltip::new(t!("panel.historyExecutedByAi"))
                                            .build(window, cx)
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
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.preview_history_command(
                                            &preview_target,
                                            &preview_id,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                NyaIconButton::new(
                                    SharedString::from(format!("history-copy-{}", entry.id)),
                                    "icons/copy.svg",
                                )
                                .size(px(26.))
                                .icon_size(px(15.))
                                .tooltip(t!("common.copyToClipboard"))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy_history_command(&copy_target, &copy_id, cx);
                                    },
                                )),
                            ),
                    ),
            );
        }
        panel.child(
            body.id("command-history-list")
                .overflow_y_scrollbar()
                .child(rows),
        )
    }
}
